use crate::{known_entities, name2ident, snake_field_name};
use convert_case::{Case, Casing};
use darling::{
    ast::NestedMeta,
    util::{PathList, SpannedValue},
    Error, FromMeta,
};
use proc_macro2::{Ident, TokenStream};
use std::collections::HashMap;
use syn::{
    __private::ToTokens, parse_quote, spanned::Spanned, Block, Expr, ExprStruct, Fields, ItemImpl,
    ItemStruct, PatTuple, Stmt, TypeTuple,
};

#[cfg(test)]
mod test;

pub fn mikrotik_model(item: TokenStream) -> Result<TokenStream, Error> {
    let mut known_structs = HashMap::new();
    for entity in known_entities() {
        // a second definition of a path (`as=`) is known by its own name, the commands keep
        // the path
        let path = entity
            .type_path
            .as_deref()
            .unwrap_or(&entity.path)
            .iter()
            .map(|s| s.as_ref())
            .collect::<Vec<&str>>()
            .join("/");
        known_structs.insert(path, entity);
    }
    //println!("attr: {}", item);
    let parameters = NestedMeta::parse_meta_list(item).map_err(Error::from)?;

    //println!("parameters: {:#?}", parameters);
    let params = match MikrotikModelParams::from_list(&parameters) {
        Ok(params) => params,
        Err(e) => return Ok(syn::Error::new(e.span(), e).to_compile_error()),
    };

    let current_struct_name = name2ident(&format!("{}_current", params.name));
    let target_struct_name = name2ident(&format!("{}_target", params.name));

    let mut current_struct: ItemStruct = parse_quote! {
        #[derive(Clone, Debug, PartialEq)]
        struct #current_struct_name{}
    };
    let mut current_fetch_init: ExprStruct = parse_quote! {Self{}};
    let mut target_struct: ItemStruct = parse_quote! {
        #[derive(Clone, Debug, PartialEq)]
        struct #target_struct_name{}
    };
    let mut accumulator = Error::accumulator();
    let mut generate_mutations_expr: Option<Expr> = None;
    match (&mut current_struct.fields, &mut target_struct.fields) {
        (Fields::Named(current_struct_fields), Fields::Named(target_struct_fields)) => {
            for (field, f_type) in params.fields {
                let field_name = Ident::new(
                    snake_field_name(field.to_string().as_str()).as_str(),
                    field.span(),
                );
                match f_type {
                    TypeEntry::Single(single_type) => {
                        match known_structs.get(single_type.as_str()) {
                            None => {
                                accumulator.push(
                                    Error::custom("mikrotik path not found")
                                        .with_span(&single_type.span()),
                                );
                            }
                            Some(entry) => {
                                let field_type = entry.struct_type_cfg();
                                if entry.is_single {
                                    current_struct_fields
                                        .named
                                        .push(parse_quote!(#field_name:mikrotik_model::model::#field_type));
                                    let not_found_error_msg = format!(
                                        "single value at {} not found",
                                        entry.path.join("/")
                                    );
                                    current_fetch_init.fields.push(parse_quote! {#field_name: <mikrotik_model::model::#field_type as mikrotik_model::resource::SingleResource>::fetch(device).await?.expect(#not_found_error_msg)});
                                    generate_mutations_expr = chain(
                                        generate_mutations_expr,
                                        parse_quote! {Some(mikrotik_model::resource::generate_single_update(&from.#field_name,&self.#field_name)).into_iter()},
                                    );
                                    target_struct_fields
                                        .named
                                        .push(parse_quote!(#field_name:mikrotik_model::model::#field_type));
                                } else {
                                    accumulator.push(
                                        Error::custom("type is not single")
                                            .with_span(&single_type.span()),
                                    );
                                }
                            }
                        }
                    }
                    TypeEntry::ById {
                        path,
                        keys,
                        owned,
                        ordered,
                    } => match known_structs.get(path.as_str()) {
                        None => {
                            accumulator.push(
                                Error::custom("mikrotik path not found").with_span(&path.span()),
                            );
                        }
                        Some(entry) => {
                            let field_type = entry.struct_type_cfg();
                            if let Some(id_field) = entry
                                .fields
                                .iter()
                                .find(|f| f.is_key && f.name.as_ref() == ".id")
                            {
                                let mut key_fields = Vec::new();

                                for key_path in keys.iter() {
                                    if let Some(key) = key_path.get_ident() {
                                        let key_name = derive_key_name(key);
                                        if let Some(key_field) = entry
                                            .fields
                                            .iter()
                                            .find(|f| f.name.as_ref() == key_name.as_str())
                                        {
                                            key_fields.push(key_field);
                                        } else {
                                            accumulator.push(
                                                Error::custom(format!(
                                                    "field {} not found",
                                                    key_name.as_str()
                                                ))
                                                .with_span(&key.span()),
                                            );
                                        }
                                    } else {
                                        accumulator.push(
                                            Error::custom("Cannot parse key")
                                                .with_span(&key_path.span()),
                                        );
                                    }
                                }

                                let current_field_type = entry.id_struct_type(id_field);
                                current_struct_fields
                                    .named
                                    .push(parse_quote! {#field_name: Box<[mikrotik_model::model::#current_field_type]>});
                                current_fetch_init.fields.push(parse_quote! {#field_name: <mikrotik_model::model::#current_field_type as mikrotik_model::resource::KeyedResource>::fetch_all(device).await?});
                                if key_fields.is_empty() {
                                    target_struct_fields
                                        .named
                                        .push(parse_quote!(#field_name:Vec<mikrotik_model::model::#field_type>));
                                    generate_mutations_expr = chain(
                                        generate_mutations_expr,
                                        reconcile_by_id(
                                            &field_name,
                                            &field_type,
                                            &owned,
                                            ordered,
                                            parse_quote! {
                                                self.#field_name.iter().map(std::borrow::Cow::<mikrotik_model::model::#field_type>::Borrowed)
                                            },
                                        ),
                                    );
                                } else {
                                    let mut key_type: TypeTuple = parse_quote!(());
                                    let mut key_values: PatTuple = PatTuple {
                                        attrs: vec![],
                                        paren_token: Default::default(),
                                        elems: Default::default(),
                                    };
                                    let mut generate_block: Block = parse_quote! {{
                                       let mut entry=entry.clone();
                                    }};

                                    for field in key_fields {
                                        let ty = entry.struct_field_type(field);
                                        key_type.elems.push(ty);
                                        let name = field.generate_field_name();
                                        key_values.elems.push(parse_quote! {#name});
                                        generate_block
                                            .stmts
                                            .push(parse_quote! {entry.#name = #name.clone();});
                                    }
                                    generate_block
                                        .stmts
                                        .push(Stmt::Expr(parse_quote! {entry}, None));

                                    target_struct_fields.named.push(
                                        parse_quote!(#field_name:std::collections::BTreeMap<#key_type,mikrotik_model::model::#field_type>),
                                    );
                                    generate_mutations_expr = chain(
                                        generate_mutations_expr,
                                        reconcile_by_id(
                                            &field_name,
                                            &field_type,
                                            &owned,
                                            ordered,
                                            parse_quote! {
                                                self.#field_name.iter().map(|(#key_values,entry)|#generate_block).map(std::borrow::Cow::<mikrotik_model::model::#field_type>::Owned)
                                            },
                                        ),
                                    );
                                }
                            } else {
                                accumulator.push(
                                    Error::custom("type has no .id field").with_span(&path.span()),
                                );
                            }
                        }
                    },
                    TypeEntry::ByKey { path, key } => match known_structs.get(path.as_str()) {
                        None => {
                            accumulator.push(
                                Error::custom("mikrotik path not found").with_span(&path.span()),
                            );
                        }
                        Some(entry) => {
                            let key_name = derive_key_name(&key);
                            if let Some(key_field) = entry
                                .fields
                                .iter()
                                .find(|f| f.is_key && f.name.as_ref() == key_name.as_str())
                            {
                                let field_type = entry.id_struct_type(key_field);
                                current_struct_fields
                                    .named
                                    .push(parse_quote! {#field_name: Box<[mikrotik_model::model::#field_type]>});
                                current_fetch_init.fields.push(parse_quote! {#field_name: <mikrotik_model::model::#field_type as mikrotik_model::resource::KeyedResource>::fetch_all(device).await?});
                                let key_type = entry.struct_field_type(key_field);
                                let cfg_type = entry.struct_type_cfg();
                                let key_field_name = key_field.generate_field_name();
                                if key_field.is_read_only {
                                    target_struct_fields.named.push(parse_quote!(#field_name:std::collections::BTreeMap<#key_type,mikrotik_model::model::#cfg_type>));
                                } else {
                                    target_struct_fields.named.push(
                                        parse_quote!(#field_name:std::collections::BTreeMap<#key_type,mikrotik_model::model::#field_type>),
                                    );
                                }
                                let iter_expr: Expr = if key_field.is_read_only {
                                    parse_quote! {
                                        self.#field_name.iter().map(|(key,entry)|{
                                            mikrotik_model::model::#field_type{
                                                #key_field_name: key.clone(),
                                                data: entry.clone(),
                                            }
                                        }).map(std::borrow::Cow::<mikrotik_model::model::#field_type>::Owned)
                                    }
                                } else {
                                    parse_quote! {
                                        self.#field_name.iter().map(|(key,entry)|{
                                            let mut entry=entry.clone();
                                            entry.0.#key_field_name = key.clone();
                                            entry
                                        }).map(std::borrow::Cow::<mikrotik_model::model::#field_type>::Owned)
                                    }
                                };

                                generate_mutations_expr = chain(
                                    generate_mutations_expr,
                                    // a read-only key (`default-name`) is the hardware's:
                                    // what has it can't be added or removed, even where the
                                    // table adds other entries (virtual `/interface/wifi`)
                                    if entry.can_add && !key_field.is_read_only && entry.reuse {
                                        parse_quote! {
                                            mikrotik_model::resource::generate_add_update_remove_by_key_reusing(&from.#field_name,#iter_expr)
                                        }
                                    } else if entry.can_add && !key_field.is_read_only {
                                        parse_quote! {
                                            mikrotik_model::resource::generate_add_update_remove_by_key(&from.#field_name,#iter_expr)
                                        }
                                    } else {
                                        parse_quote! {
                                            mikrotik_model::resource::generate_update_by_key(&from.#field_name,#iter_expr)?
                                        }
                                    },
                                );
                            } else {
                                accumulator.push(
                                    Error::custom(format!("type has no field \"{key_name}\""))
                                        .with_span(&key.span()),
                                );
                            }
                        }
                    },
                }
            }
        }
        _ => panic!("Should not be possible"),
    }
    let mut stream = TokenStream::new();

    let current_impl: ItemImpl = parse_quote! {
        impl #current_struct_name {
            async fn fetch(device: &impl mikrotik_model::command::Reads) -> Result<Self, mikrotik_model::resource::Error> {
                Ok(#current_fetch_init)
            }
        }
    };

    stream.extend(current_struct.to_token_stream());
    stream.extend(current_impl.to_token_stream());
    if let Some(mutations) = generate_mutations_expr {
        stream.extend(target_struct.to_token_stream());
        let target_impl: ItemImpl = parse_quote! {
            impl #target_struct_name {
                fn generate_mutations<'a>(&'a self, from: &'a #current_struct_name)->Result<Box<[mikrotik_model::resource::ResourceMutation<'a>]>, mikrotik_model::resource::ResourceMutationError> {
                    Ok(#mutations.collect())
                }
            }
        };
        stream.extend(target_impl.to_token_stream());
    }
    if let Some(detect_method) = params.detect {
        let target_impl: ItemImpl = parse_quote! {
            impl #target_struct_name {
                 pub async fn detect_device(device: &impl mikrotik_model::command::Reads) -> Result<Self, mikrotik_model::resource::Error> {
                    let routerboard = <mikrotik_model::model::SystemRouterboardState as mikrotik_model::resource::SingleResource>::fetch(device)
                        .await?
                        .expect("System routerboard not found");
                    Ok(Self::#detect_method(&routerboard.model.0))
                }
            }
        };
        stream.extend(target_impl.to_token_stream());
    }
    accumulator.finish_with(stream)
}

fn derive_key_name(key: &Ident) -> String {
    key.to_string().to_case(Case::Train).to_ascii_lowercase()
}

fn chain(chain: Option<Expr>, item: Expr) -> Option<Expr> {
    if let Some(expr_before) = chain {
        Some(parse_quote! {#expr_before.chain(#item)})
    } else {
        Some(parse_quote! {#item})
    }
}
#[derive(FromMeta, Debug)]
struct MikrotikModelParams {
    name: Ident,
    detect: Option<Ident>,
    fields: HashMap<Ident, TypeEntry>,
}

/// The mutations of a `by_id` field from its `targets`: all entries are the target's, or with
/// `owned` only those with the prefix in their comment.
fn reconcile_by_id(
    field_name: &Ident,
    field_type: &syn::Type,
    owned: &Option<String>,
    ordered: bool,
    targets: TokenStream,
) -> Expr {
    match owned {
        None => parse_quote! {
            mikrotik_model::resource::generate_add_update_remove_by_id(&from.#field_name, #targets)
        },
        Some(prefix) => {
            let prefix = syn::LitByteStr::new(prefix.as_bytes(), field_name.span());
            parse_quote! {
                mikrotik_model::resource::generate_owned_by_id(&from.#field_name, #targets, #prefix, #ordered,
                    |entry: &mikrotik_model::model::#field_type| entry.comment.as_deref())
            }
        }
    }
}

#[derive(FromMeta, Debug)]
enum TypeEntry {
    Single(SpannedValue<String>),
    ById {
        path: SpannedValue<String>,
        keys: PathList,
        /// only the entries whose `comment` starts with it are the target's
        /// (`generate_owned_by_id`)
        #[darling(default)]
        owned: Option<String>,
        /// with `owned`: the own entries come first, in the target's order
        #[darling(default)]
        ordered: bool,
    },
    ByKey {
        path: SpannedValue<String>,
        key: Ident,
    },
}
