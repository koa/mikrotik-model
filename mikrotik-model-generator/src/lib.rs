use crate::model::{Entity, EnumDescriptions};
use convert_case::{Case, Casing};
use include_dir::{include_dir, Dir};
use proc_macro2::{Ident, Literal, Span};
use std::{
    collections::HashSet,
    collections::{BTreeMap, BTreeSet, HashMap},
    hash::{DefaultHasher, Hash, Hasher},
    sync::LazyLock,
    vec,
};
use syn::{
    __private::ToTokens, parse_quote, punctuated::Punctuated, token::Comma, Attribute, ExprMatch,
    FieldValue, FieldsNamed, Item, Variant,
};

pub mod macros;
pub mod model;
static KEYWORDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move",
        "mut", "pub", "ref", "return", "Self", "self", "static", "struct", "super", "trait",
        "true", "type", "union", "unsafe", "use", "where", "while", "abstract", "become", "box",
        "do", "final", "macro", "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
    ])
});

//static ROS_MODEL_DIR: Dir = include_dir!("mikrotik-model-generator/ros_model");
static ROS_MODEL_DIR: Dir = include_dir!("$CARGO_MANIFEST_DIR/ros_model");

pub fn known_entities() -> impl Iterator<Item = Entity> {
    let mut entities = Vec::new();
    collect_entities(&ROS_MODEL_DIR, &mut entities);
    entities.into_iter()
}
fn collect_entities(dir: &Dir, target: &mut Vec<Entity>) {
    target.extend(
        dir.files()
            .filter(|f| f.path().extension().is_some_and(|ext| ext == "txt"))
            .filter_map(|f| f.contents_utf8())
            .flat_map(|content| Entity::parse_lines(content.lines())),
    );
    for subdir in dir.dirs() {
        collect_entities(subdir, target);
    }
}

#[derive(Debug, PartialEq, Eq, Clone)]
struct HashableSet<V: Eq + Hash>(HashSet<V>);
impl<V: Eq + Hash> Hash for HashableSet<V> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let mut value = 0;
        for entry in self.0.iter() {
            let hasher = DefaultHasher::new();
            entry.hash(state);
            value ^= hasher.finish();
        }
        state.write_u64(value);
    }
}

pub fn generator() -> syn::File {
    let mut items = vec![
        parse_quote!(
            use crate::{
                resource,
                value::{
                    self, IpOrInterface, ClockDate, DhcpAddressPool, ClockFrequency, Id, LogTime,
                    SubjectAltName, TimeOfDay,
                },
                ascii::{self, AsciiString},
            };
        ),
        parse_quote!(
            use std::{
                time::Duration,
                net::{IpAddr, Ipv4Addr, Ipv6Addr},
            };
        ),
        parse_quote!(
            use mac_address::MacAddress;
        ),
        parse_quote!(
            use ipnet::{IpNet, Ipv4Net, Ipv6Net};
        ),
    ];
    let enums: EnumDescriptions =
        serde_yaml::from_str(include_str!("../ros_model/enums.yaml")).unwrap();

    for item in generate_enums(
        enums
            .0
            .into_iter()
            .map(|(key, values)| (name2ident(key.as_ref()), values)),
    ) {
        items.push(item);
    }

    let mut known_references = BTreeMap::new();

    let mut all_generated_types = Vec::new();
    let mut outgoing_chain_edges = HashMap::new();
    let mut entries_by_incoming_references = HashMap::new();

    let mut static_only_paths = Vec::new();
    let mut secret_fields = BTreeSet::new();
    for entity in known_entities() {
        if entity.finds_static_only() {
            static_only_paths.push(entity.path.join("/"));
        }
        for field in entity.secret_fields() {
            secret_fields.insert((entity.path.join("/"), field.to_string()));
        }
        let (entity_items, enum_fields, references) = entity.generate_code();
        for item in entity_items {
            items.push(item);
        }
        let mut incoming_references = HashSet::new();
        let mut outgoing_references = HashSet::new();
        for entry in references {
            if entry.incoming {
                incoming_references.insert(entry.name.clone());
            } else {
                outgoing_references.insert(entry.name.clone());
            }
            known_references.insert(entry.name, entry.data);
        }

        //incoming_references.retain(|e| !outgoing_references.contains(e));
        for outgoing_ref in outgoing_references.iter() {
            for incoming_ref in incoming_references.iter() {
                outgoing_chain_edges
                    .entry(outgoing_ref.clone())
                    .or_insert_with(Vec::new)
                    .push(incoming_ref.clone());
            }
        }
        for field in enum_fields {
            all_generated_types.push((
                field,
                incoming_references.clone(),
                outgoing_references.clone(),
            ));
        }
        entries_by_incoming_references
            .entry(HashableSet(incoming_references))
            .or_insert_with(Vec::new)
            .push(entity.path.clone());
    }
    for (references, paths) in entries_by_incoming_references {
        let deps = references
            .0
            .iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        println!("{deps}");
        for path in paths {
            println!(" - {path:?}");
        }
    }

    let path_lengths_of_key = outgoing_chain_edges
        .keys()
        .map(|reference| {
            (
                reference,
                calculate_path_length(reference, &outgoing_chain_edges, &[]),
            )
        })
        .collect::<HashMap<_, _>>();
    all_generated_types.sort_by_key(|(_, refs, _)| {
        refs.iter()
            .map(|r| path_lengths_of_key.get(r).copied().unwrap_or_default() + 1)
            .max()
            .unwrap_or_default()
    });

    let mut resource_enum_variants: Punctuated<Variant, Comma> = Punctuated::new();
    let mut resource_result_enum_variants: Punctuated<Variant, Comma> = Punctuated::new();
    let mut resource_ref_result_enum_variants: Punctuated<Variant, Comma> = Punctuated::new();
    let mut resource_builder_enum_variants: Punctuated<Variant, Comma> = Punctuated::new();
    let mut resource_init_match: ExprMatch = parse_quote! {match self{}};
    let mut append_field_match: ExprMatch = parse_quote! {match self{}};
    let mut build_match: ExprMatch = parse_quote! {match &self{}};
    // one method per type behind `build`: see there
    let mut build_methods: Vec<syn::ImplItemFn> = Vec::new();
    let mut resource2type_match: ExprMatch = parse_quote! {match self{}};
    let mut resource_ref_cloned_type_match: ExprMatch = parse_quote! {match *self{}};
    let mut data_fields = FieldsNamed {
        brace_token: Default::default(),
        named: Default::default(),
    };
    let mut data_loader_fields: Punctuated<FieldValue, Comma> = Punctuated::new();

    for (field, _, _) in all_generated_types {
        /*let length = incoming_references
        .iter()
        .map(|r| path_lengths_of_key.get(r).copied().unwrap_or_default() + 1)
        .max()
        .unwrap_or_default();*/
        let name = field.type_name;
        /*println!(
            "{name}: {}",
            incoming_references
                .iter()
                .map(|r| r.to_token_stream().to_string())
                .collect::<Vec<String>>()
                .join(", ")
        );
        println!("{name}: {length}");*/
        let data_type = field.data;
        let builder_type = field.builder;
        resource_enum_variants.push(parse_quote!(#name));
        resource_result_enum_variants.push(parse_quote!(#name(#data_type)));
        resource_ref_result_enum_variants.push(parse_quote!(#name(&'r #data_type)));
        resource_builder_enum_variants.push(parse_quote!(#name(#builder_type)));
        resource_init_match
            .arms
            .push(parse_quote! {ResourceType::#name=>ResourceBuilder::#name(Default::default())});
        append_field_match
            .arms
            .push(parse_quote! {Self::#name(builder)=><#builder_type as resource::DeserializeRosBuilder<#data_type>>::append_field(builder, key, value)});
        let build_method = syn::Ident::new(
            &format!("build_{}", field.field_name),
            proc_macro2::Span::call_site(),
        );
        build_match
            .arms
            .push(parse_quote! {Self::#name(_)=>Self::#build_method});
        build_methods.push(parse_quote! {
            fn #build_method(self) -> Result<Resource, &'static [u8]> {
                let Self::#name(builder) = self else {
                    unreachable!("called for its own variant only")
                };
                Ok(Resource::#name(<#builder_type as resource::DeserializeRosBuilder<#data_type>>::build(builder)?))
            }
        });
        resource2type_match
            .arms
            .push(parse_quote! {Self::#name(_)=>ResourceType::#name});
        resource_ref_cloned_type_match
            .arms
            .push(parse_quote! {Self::#name(r)=>Resource::#name(r.clone())});
        if field.can_update {
            let name = field.field_name;
            data_fields
                .named
                .push(parse_quote!(pub #name: Vec<#data_type>));
            data_loader_fields.push(parse_quote! {#name:crate::util::default_if_missing(<#data_type as resource::KeyedResource>::fetch_all(device).await)?});
        } else if field.can_add {
            let name = field.field_name;
            data_fields
                .named
                .push(parse_quote!(pub #name: Vec<#data_type>));
            data_loader_fields.push(parse_quote! {#name:Default::default()});
        } else if field.is_single {
            let name = field.field_name;
            data_fields.named.push(parse_quote!(pub #name: #data_type));
            data_loader_fields.push(
                parse_quote! {#name:<#data_type as resource::SingleResource>::fetch(device).await?.ok_or(resource::Error::ErrorFetchingSingleItem)?},
            );
        }
    }

    items.push(parse_quote!(
        #[derive(Copy,Debug,Clone,PartialEq, Hash, Eq, enum_iterator::Sequence)]
        pub enum ResourceType {#resource_enum_variants}
    ));
    items.push(parse_quote!(
        #[derive(Debug,Clone,PartialEq)]
        pub enum Resource {#resource_result_enum_variants}
    ));
    items.push(parse_quote!(
        #[derive(Debug,Clone,PartialEq)]
        pub enum ResourceRef<'r> {#resource_ref_result_enum_variants}
    ));
    items.push(parse_quote!(
        #[derive(Debug,Clone,PartialEq)]
        pub enum ResourceBuilder {#resource_builder_enum_variants}
    ));
    items.push(parse_quote! {
        impl ResourceType {
            pub fn create_builder(&self)->ResourceBuilder{
                #resource_init_match
            }
        }
    });
    items.push(parse_quote!(
        impl ResourceRef<'_>{
            pub fn cloned(&self)->Resource{#resource_ref_cloned_type_match}
        }
    ));
    items.push(parse_quote! {
        impl Resource {
            pub fn type_of(&self)->ResourceType{#resource2type_match}
        }
    });
    items.push(parse_quote!(
        impl ResourceBuilder {
            //type Context=ResourceType;
            pub fn append_field(
                &mut self,
                key: &[u8],
                value: Option<&[u8]>,
            ) -> resource::AppendFieldResult {
                #append_field_match
            }
            /// The resource of the fields appended. Each type is built in a method of its own,
            /// which the `match` only picks: unoptimized, every arm of a `match` keeps its own
            /// stack slots, and with the building (or only the call with `self` and its result)
            /// in the arms this function took about 500 KiB of stack, for every row read.
            pub fn build(self) -> Result<Resource, &'static [u8]> {
                let build: fn(Self) -> Result<Resource, &'static [u8]> = #build_match;
                build(self)
            }
            #(#build_methods)*
        }
    ));

    static_only_paths.sort();
    // a path read under two type names (`as=`) once
    static_only_paths.dedup();
    let static_only_paths = static_only_paths
        .iter()
        .map(|path| syn::LitByteStr::new(path.as_bytes(), proc_macro2::Span::call_site()));
    items.push(parse_quote!(
        /// Whether the table at `path` is read without its dynamic entries: a `[find ...]` there
        /// looks only at the static ones too, or it finds an open connection as well (`/ip/service`
        /// `api`), which RouterOS refuses to change ("this is configured elsewhere").
        pub fn finds_static_only(path: &[u8]) -> bool {
            matches!(path, #(#static_only_paths)|*)
        }
    ));

    let secret_fields = secret_fields.iter().map(|(path, field)| {
        let path = syn::LitByteStr::new(path.as_bytes(), proc_macro2::Span::call_site());
        let field = syn::LitByteStr::new(field.as_bytes(), proc_macro2::Span::call_site());
        let pattern: syn::Pat = parse_quote!((#path, #field));
        pattern
    });
    items.push(parse_quote!(
        /// Whether `field` of the table at `path` is a secret (`secret` in its definition: a key,
        /// a passphrase, a password), which only those allowed to see it get, and which the
        /// generator's masked copy of a script leaves out.
        pub fn is_secret(path: &[u8], field: &[u8]) -> bool {
            matches!((path, field), #(#secret_fields)|*)
        }
    ));

    let mut reference_enum_variants: Punctuated<Variant, Comma> = Punctuated::new();
    for (name, _) in known_references {
        reference_enum_variants.push(parse_quote!(#name));
    }
    items.push(parse_quote!(
        #[derive(Copy,Debug,Clone,PartialEq, Hash, Eq)]
        pub enum ReferenceType {#reference_enum_variants}
    ));

    items.push(parse_quote!(
        #[derive(Debug,Clone,PartialEq, Default)]
        pub struct Data #data_fields
    ));
    items.push(parse_quote!(

        impl Data {
            pub async fn fetch_from_device(device: &impl crate::command::Reads)->Result<Self,resource::Error>{
                Ok(Self{
                    #data_loader_fields
                })
            }
        }
    ));

    /*let module = vec![Item::Mod(ItemMod {
        attrs: vec![],
        vis: Visibility::Public(Default::default()),
        unsafety: None,
        mod_token: Default::default(),
        ident: format_ident!("model"),
        content: Some((Default::default(), items)),
        semi: None,
    })];*/

    syn::File {
        shebang: None,
        frontmatter: None,
        attrs: vec![],
        items,
    }
}

fn calculate_path_length(
    key: &Ident,
    chain_links: &HashMap<Ident, Vec<Ident>>,
    current_path: &[&Ident],
) -> usize {
    if current_path.contains(&key) {
        let stream = key.to_token_stream();
        println!(
            "Loop2: {} -> {}",
            current_path
                .iter()
                .map(|v| v.to_token_stream().to_string())
                .collect::<Vec<String>>()
                .join(", "),
            stream
        );
        0
    } else {
        let next_path = [current_path, &[key]].concat();
        let mut current_max = 0;
        if let Some(next_keys) = chain_links.get(key) {
            for next_key in next_keys.iter() {
                let candidate = calculate_path_length(next_key, chain_links, &next_path) + 1;
                if candidate > current_max {
                    current_max = candidate;
                }
            }
        }
        current_max
    }
}

fn generate_enums<'a, T: Iterator<Item = (Ident, Box<[Box<str>]>)>>(
    enums: T,
) -> impl Iterator<Item = Item> + use<'a, T> {
    enums.flat_map(|(name, values)| {
        let mut enum_variants: Punctuated<Variant, Comma> = Punctuated::new();
        let mut parse_match: ExprMatch = parse_quote!(match value {});
        let mut encode_match: ExprMatch = parse_quote!(match self {});
        let mut default_arm =
            parse_quote!(&_ => crate::value::ParseRosValueResult::Invalid,);
        // `Copy` unless a value of its own (`(AsciiString)`) isn't
        let mut copy = true;
        for value in values {
            if let Some(found_type_alias) =
                value.strip_prefix('(').and_then(|v| v.strip_suffix(')'))
            {
                let value_type = Ident::new(found_type_alias, Span::call_site());
                copy &= found_type_alias != "AsciiString";
                enum_variants.push(parse_quote!(Value(#value_type)));
                default_arm =
                    parse_quote!(value=>#value_type::parse_ros(value).map(#name::Value));
                encode_match
                    .arms
                    .push(parse_quote!(#name::Value(v) => v.encode_ros()))
            } else {
                let ident = Ident::new(&derive_ident(value.as_ref()), Span::call_site());
                let value = Literal::byte_string(value.as_bytes());
                enum_variants.push(parse_quote!(#ident));
                parse_match.arms.push(parse_quote!(#value => crate::value::ParseRosValueResult::Value(#name::#ident),));
                encode_match
                    .arms
                    .push(parse_quote!(#name::#ident => std::borrow::Cow::Borrowed(#value)));
            }
        }
        parse_match.arms.push(default_arm);
        let derives: Attribute = if copy {
            parse_quote!(#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash, PartialOrd, Ord)])
        } else {
            parse_quote!(#[derive(Debug, Clone, Eq, PartialEq, Hash, PartialOrd, Ord)])
        };
        [
            parse_quote! {
                #derives
                pub enum #name {
                    #enum_variants
                }
            },
            parse_quote! {
                    impl crate::value::RosValue for #name {
                        fn parse_ros(value: &[u8]) -> crate::value::ParseRosValueResult<Self> {
                            #parse_match
                        }
                        fn encode_ros(&self) -> std::borrow::Cow<'_, [u8]> {
                            #encode_match
                        }
                    }
                }].into_iter()
    }
    )
}
fn cleanup_field_name(name: &str) -> String {
    name.replace(['.', '/', '+', ':'], "_")
}

/// The snake case field name of a RouterOS name: `.id` becomes `id` and `By_.id` `by_id`, as
/// convert_case keeps empty words around a `_` since 0.7
fn snake_field_name(name: &str) -> String {
    cleanup_field_name(name)
        .to_case(Case::Snake)
        .split('_')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

fn derive_ident(value: &str) -> String {
    let base = cleanup_field_name(value).to_case(Case::UpperCamel);
    if let Some(first_char) = base.chars().next() {
        if first_char.is_numeric() {
            format!("_{base}")
        } else {
            base
        }
    } else {
        base
    }
}

fn name2ident(name: &str) -> Ident {
    Ident::new(
        cleanup_field_name(name).to_case(Case::UpperCamel).as_str(),
        Span::call_site(),
    )
}
fn name2field_ident(name: &str) -> Ident {
    Ident::new(snake_field_name(name).as_str(), Span::call_site())
}

#[cfg(test)]
mod test {
    use crate::model::{Entity, EnumDescriptions};
    use crate::{generate_enums, generator, known_entities, name2ident};
    use std::fs::File;
    use std::io::read_to_string;
    use syn::__private::ToTokens;

    /// The same model generates the same file: a map iterated in its random order made every
    /// build's `mikrotik-model.rs` a different one.
    #[test]
    fn generates_the_same_code_each_time() {
        let first = prettyplease::unparse(&generator());
        let second = prettyplease::unparse(&generator());
        if first != second {
            let at = first
                .lines()
                .zip(second.lines())
                .position(|(a, b)| a != b)
                .unwrap_or_default();
            panic!(
                "differs at line {at}: {:?} / {:?}",
                first.lines().nth(at),
                second.lines().nth(at)
            );
        }
    }
    #[test]
    fn test_read_enums() {
        let file = File::open("ros_model/enums.yaml").unwrap();
        let enums: EnumDescriptions = serde_yaml::from_reader(&file).unwrap();
        for x in generate_enums(
            enums
                .0
                .into_iter()
                .map(|(key, values)| (name2ident(key.as_ref()), values)),
        ) {
            println!("{}", x.to_token_stream());
        }
    }
    #[test]
    fn test_read_structs() {
        let file = File::open("ros_model/interface.txt").unwrap();
        let content = read_to_string(file).unwrap();
        let entiries = Entity::parse_lines(content.lines());
        let items = entiries.iter().flat_map(|e| e.generate_code().0).collect();
        let f = syn::File {
            shebang: None,
            frontmatter: None,
            attrs: vec![],
            items,
        };
        println!("File: \n{}", f.to_token_stream());
    }
    #[test]
    fn test_call_generate() {
        generator();
    }

    #[test]
    fn test_serialize_deserialize() {
        let all_entities: Vec<_> = known_entities().collect();
        let mut temp_content = String::new();
        for entity in all_entities.iter() {
            entity
                .write_entity_lines(&mut temp_content)
                .expect("Cannot write file");
        }
        let parsed_content = Entity::parse_lines(temp_content.lines());

        /*for (all, parsed) in all_entities.iter().zip(parsed_content.iter()) {
            assert_eq!(all, parsed);
        }*/
        assert_eq!(all_entities, parsed_content);
    }
}
