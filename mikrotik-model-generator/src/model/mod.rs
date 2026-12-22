use convert_case::{Case, Casing};
use proc_macro2::{Ident, Literal, Span, TokenStream};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use syn::{
    __private::ToTokens,
    parse_quote,
    punctuated::Punctuated,
    token::{Colon, Comma},
    Block, Expr, ExprArray, ExprField, ExprMatch, ExprStruct, FieldValue, FieldsNamed, FnArg,
    ImplItem, Item, ItemFn, ItemImpl, Member, Path, PathSegment, Stmt, Token, Type, TypePath,
};

#[derive(Serialize, Deserialize, Debug, Clone, Eq, PartialEq)]
pub struct Model {
    pub entities: Vec<Entity>,
}
#[derive(Serialize, Deserialize, Debug, Clone, Eq, PartialEq)]
pub struct Entity {
    pub path: Box<[Box<str>]>,
    pub key_field: Option<Box<str>>,
    pub fields: Vec<Field>,
    pub is_single: bool,
    pub can_add: bool,
    pub no_default: bool,
    /// RouterOS refuses to remove an entry of its own (the first of `/ipv6/nd`), whose key
    /// may have been changed: an entry the target no longer has takes one the target adds
    /// (a `set` of its key) instead of being removed
    pub reuse: bool,
    /// the name its types take instead of the path's (`as=<path>`): a second definition of a
    /// path whose menu has another shape on other boards (the CRS1xx's single switch beside the
    /// switches a CRS3xx lists by name)
    pub type_path: Option<Box<[Box<str>]>>,
}

pub struct RosTypeEntry {
    pub type_name: Ident,
    pub field_name: Ident,
    pub builder: Type,
    pub data: Type,
    pub can_update: bool,
    pub can_add: bool,
    pub is_single: bool,
}
pub struct ReferenceEntry {
    pub name: Ident,
    pub field_name: Box<str>,
    pub field_ident: Ident,
    pub incoming: bool,
    pub data: Type,
}

impl Entity {
    pub fn parse_lines<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<Self> {
        let mut collected_entities = Vec::new();
        let mut current_entity = None;
        for line in lines {
            let line = line.split('#').next().unwrap();
            if let Some(name) = line.strip_prefix("/") {
                let entity = if let Some((path, params)) = name.split_once(':') {
                    let path = parse_path(path);
                    let mut entity = Entity {
                        path,
                        key_field: None,
                        fields: vec![],
                        is_single: false,
                        can_add: false,
                        no_default: false,
                        reuse: false,
                        type_path: None,
                    };
                    for param in params.split(';') {
                        if let Some((key, value)) = param.split_once('=') {
                            match key.trim() {
                                "id" => entity.key_field = Some(value.trim().into()),
                                "as" => entity.type_path = Some(parse_path(value.trim())),
                                &_ => {
                                    panic!("Unknown param: {param}")
                                }
                            }
                        } else {
                            match param.trim() {
                                "can-add" => entity.can_add = true,
                                "is-single" => entity.is_single = true,
                                "no-default" => entity.no_default = true,
                                "reuse" => entity.reuse = true,
                                "" => {}
                                _ => panic!("Unknown param: {param}"),
                            }
                        }
                    }
                    entity
                } else {
                    let path = parse_path(name);
                    Entity {
                        path,
                        key_field: None,
                        fields: vec![],
                        is_single: false,
                        can_add: false,
                        no_default: false,
                        reuse: false,
                        type_path: None,
                    }
                };
                if let Some(entity) = current_entity.replace(entity) {
                    collected_entities.push(entity);
                }
            } else if let Some(name) = line.strip_prefix("1/") {
                let path = parse_path(name);
                if let Some(entity) = current_entity.replace(Entity {
                    path,
                    key_field: None,
                    fields: vec![],
                    is_single: true,
                    can_add: false,
                    no_default: false,
                    reuse: false,
                    type_path: None,
                }) {
                    collected_entities.push(entity);
                }
            } else if let Some(name) = line.strip_prefix("*/") {
                let path = parse_path(name);
                if let Some(entity) = current_entity.replace(Entity {
                    path,
                    key_field: None,
                    fields: vec![],
                    is_single: false,
                    can_add: true,
                    no_default: false,
                    reuse: false,
                    type_path: None,
                }) {
                    collected_entities.push(entity);
                }
            } else if let Some(entity) = current_entity.as_mut() {
                if let Some(field) = Field::parse_field_line(line) {
                    entity.fields.push(field);
                }
            }
        }
        if let Some(entity) = current_entity.take() {
            collected_entities.push(entity);
        }
        collected_entities
    }
    pub fn write_entity_lines<W: std::fmt::Write>(&self, writer: &mut W) -> std::fmt::Result {
        write!(writer, "/{}:", self.path.join("/"))?;
        if let Some(key) = &self.key_field {
            write!(writer, "id={key};")?;
        }
        if self.can_add {
            write!(writer, "can-add;")?;
        }
        if self.is_single {
            write!(writer, "is-single;")?;
        }
        if self.no_default {
            write!(writer, "no-default;")?;
        }
        if self.reuse {
            write!(writer, "reuse;")?;
        }
        if let Some(type_path) = &self.type_path {
            write!(writer, "as={};", type_path.join("/"))?;
        }
        writer.write_char('\n')?;
        for field in &self.fields {
            field.write_field_line(writer)?;
        }
        writer.write_char('\n')?;
        Ok(())
    }
    pub fn generate_code(
        &self,
    ) -> (
        impl IntoIterator<Item = Item>,
        impl IntoIterator<Item = RosTypeEntry>,
        impl IntoIterator<Item = ReferenceEntry>,
    ) {
        let mut items: Vec<Item> = Vec::with_capacity(50);
        let mut enum_entries: Vec<RosTypeEntry> = Vec::with_capacity(10);
        let references = self.collect_references();

        let has_cfg_struct = self.modifiable_fields_iterator().next().is_some();
        let has_readonly_fields = self.read_only_fields_iterator().next().is_some();
        let has_monitor_fields = self.monitor_fields_iterator().next().is_some();

        if has_cfg_struct {
            items.push(self.create_cfg_struct());
            items.push(self.create_cfg_builder_struct());
            enum_entries.push(self.create_cfg_enum_entry());
            items.push(self.generate_has_reference_for_cfg_struct());
            items.push(self.generate_deserialize_for_cfg_struct());
            items.push(self.generate_ros_resource_for_cfg());
            items.push(self.create_deserialize_builder_for_cfg());
            items.push(self.create_cfg_resource());
            if !self.no_default {
                //items.push(self.generate_default_for_cfg());
            }
            let mut cfg_struct_items = Vec::new();
            if self.is_single {
                items.push(self.single_resource_cfg());
                items.push(self.updateable_cfg());
            } else {
                if self.can_add {
                    cfg_struct_items.push(self.create_constructor());
                    items.push(self.create_createable_impl());
                }
                for id_field in self.fields.iter().filter(|f| f.is_key) {
                    items.push(self.generate_has_reference_for_id(id_field));
                    items.push(self.generate_deserialize_for_id(id_field));
                    items.push(self.generate_ros_resource_for_id(id_field));
                    enum_entries.push(self.create_id_enum_entry(id_field));
                    if id_field.is_read_only {
                        items.push(self.generate_id_struct_external(id_field));
                        items.push(self.generate_id_builder_external(id_field));
                        items.push(self.generate_deserialize_builder_for_id_external(id_field));
                        items.push(self.generate_keyed_for_id_external(id_field));
                        items.push(self.generate_cfg_for_id_external(id_field));
                        items.push(self.generate_set_for_id_external(id_field));
                        items.push(self.generate_updateable_id_external(id_field));
                        items.push(self.generate_updateable_for_cfg_by_id_external(id_field));
                    } else {
                        items.push(self.generate_id_struct_internal(id_field));
                        items.push(self.generate_id_builder_internal(id_field));
                        items.push(self.generate_deserialize_builder_for_id_internal(id_field));
                        items.push(self.generate_keyed_for_id_internal(id_field));
                        items.push(self.generate_cfg_for_id_internal(id_field));
                        items.push(self.generate_updateable_id_internal(id_field));
                        if self.can_add {
                            items.push(self.generate_creatable_id_internal(id_field));
                        }
                    }
                    if has_readonly_fields {
                        items.push(self.generate_has_reference_for_id_combined(id_field));
                        items.push(self.generate_deserialize_for_id_combined(id_field));
                        items.push(self.generate_ros_for_id_combined(id_field));
                        items.push(self.generate_deserialize_builder_for_id_combined(id_field));
                        items.push(self.generate_keyed_for_id_combined(id_field));
                        enum_entries.push(self.create_id_enum_entry_combined(id_field));
                    }
                }
            }
            if !cfg_struct_items.is_empty() {
                let struct_ident_cfg = self.struct_type_cfg();
                let mut impl_item: ItemImpl = parse_quote! {impl #struct_ident_cfg{}};
                impl_item.items.extend(cfg_struct_items);
                items.push(Item::Impl(impl_item));
            }
        };
        if has_readonly_fields {
            items.push(self.create_status_struct());
            items.push(self.create_status_builder_struct());
            items.push(self.generate_has_reference_for_status_struct());
            items.push(self.generate_deserialize_for_status_struct());
            items.push(self.create_ros_resource_for_status());
            items.push(self.create_deserialize_builder_for_status());
            enum_entries.push(self.create_status_enum_entry());
            if self.is_single {
                items.push(self.create_state_single_impl());
            }
        }
        if has_monitor_fields {
            items.push(self.create_monitor_struct());
            items.push(self.create_monitor_builder_struct());
            items.push(self.generate_has_reference_for_monitor_struct());
            items.push(self.generate_deserialize_for_monitor_struct());
            items.push(self.create_ros_resource_for_monitor());
            items.push(self.create_deserialize_builder_for_monitor());
            enum_entries.push(self.create_monitor_enum_entry());
        }
        if has_cfg_struct && has_readonly_fields {
            enum_entries.push(self.create_enum_entry());
            items.push(self.generate_combined_struct());
            items.push(self.generate_combined_builder_struct());
            items.push(self.generate_has_reference_for_combined_struct());
            items.push(self.generate_deserialize_for_combined_struct());
            items.push(self.generate_combined_deserialize_builder());
            items.push(self.generate_ros_for_combined_struct());
            if self.is_single {
                items.push(self.create_combined_single_impl());
            }
        }
        (
            crate::generate_enums(self.collect_enum_field_types())
                .chain(items)
                .collect::<Vec<_>>(),
            enum_entries,
            references,
        )
    }

    fn collect_enum_field_types(&self) -> impl Iterator<Item = (Ident, Box<[Box<str>]>)> + use<'_> {
        self.fields
            .iter()
            .filter_map(|field| self.enum_field_type(field))
    }

    fn collect_references(&self) -> Box<[ReferenceEntry]> {
        self.referencing_fields()
            .map(|(name, incoming, field)| ReferenceEntry {
                name,
                field_name: field.name.clone(),
                field_ident: field.generate_field_name(),
                incoming,
                data: self.base_field_type(field),
            })
            .collect()
    }

    fn referencing_fields(&self) -> impl Iterator<Item = (Ident, bool, &Field)> {
        self.fields
            .iter()
            .filter_map(|field| match &field.reference {
                Reference::None => None,
                Reference::IsReference(r) => Some((crate::name2ident(r.as_ref()), false, field)),
                Reference::RefereesTo(r) => Some((crate::name2ident(r.as_ref()), true, field)),
            })
    }

    fn create_cfg_builder_struct(&self) -> Item {
        let struct_name = self.struct_ident_cfg_builder();
        let fields = self.modifiable_field_declarations(|f| self.builder_field_type(f));
        parse_quote! {
            #[derive(Debug, Clone, PartialEq, Default)]
            pub struct #struct_name #fields
        }
    }

    fn create_cfg_struct(&self) -> Item {
        let struct_name = self.struct_type_cfg();
        let fields = self.modifiable_field_declarations(|f| self.struct_field_type(f));
        parse_quote! {
            #[derive(Debug, Clone, PartialEq)]
            pub struct #struct_name #fields
        }
    }

    fn generate_ros_for_combined_struct(&self) -> Item {
        let struct_type = self.struct_type();
        let struct_ident = self.struct_ident();
        let path = self.generate_path();
        parse_quote! {
            impl resource::RosResource for #struct_type {
                fn path()->&'static [u8]{
                    #path
                }
                fn create_resource_ref(&self)->ResourceRef<'_>{
                    ResourceRef::#struct_ident(self)
                }

                fn provides_reference(&self)->impl Iterator<Item=(ReferenceType, std::borrow::Cow<'_, [u8]>)>{
                    self.cfg.provides_reference().chain(self.status.provides_reference())
                }
                fn consumes_reference(&self)->impl Iterator<Item=(ReferenceType, std::borrow::Cow<'_, [u8]>)>{
                    self.cfg.consumes_reference().chain(self.status.consumes_reference())
                }
                fn unique_values(&self)->impl Iterator<Item=(&'static [u8], std::borrow::Cow<'_, [u8]>)>{
                    self.cfg.unique_values()
                }
                fn removal_blocking_references(&self)->impl Iterator<Item=(ReferenceType, std::borrow::Cow<'_, [u8]>)>{
                    self.cfg.removal_blocking_references()
                }
            }
        }
    }

    fn generate_deserialize_for_combined_struct(&self) -> Item {
        Self::generate_deserialize(
            self.struct_type(),
            self.struct_builder(),
            self.struct_ident(),
            None,
        )
    }
    fn generate_has_reference_for_combined_struct(&self) -> Item {
        Self::generate_has_reference(
            self.struct_type(),
            Some(parse_quote! {
                fn update_reference<V: value::RosValue>(&mut self,ref_type: ReferenceType,old_value: &V,new_value: &V) -> bool {
                    self.cfg.update_reference(ref_type, old_value, new_value)|
                    self.status.update_reference(ref_type, old_value, new_value)
                }
            }),
        )
    }

    fn generate_combined_struct(&self) -> Item {
        let struct_ident = self.struct_type();
        let struct_ident_cfg = self.struct_type_cfg();
        let struct_ident_status = self.struct_status_type();
        parse_quote! {
            #[derive(Debug, Clone, PartialEq)]
            pub struct #struct_ident {
                pub cfg: #struct_ident_cfg,
                pub status: #struct_ident_status,
            }
        }
    }

    fn generate_keyed_for_id_combined(&self, id_field: &Field) -> Item {
        let id_field_type = self.struct_field_type(id_field);
        let field_name = id_field.attribute_name();
        let struct_ident_status = self.struct_status_type();
        let struct_ident_cfg = self.struct_ident_cfg();
        let id_struct_ident = self.id_struct_type(id_field);
        let filter = self.dynamic_filter();

        let key_reference = Self::key_reference(id_field);
        let item = parse_quote! {
            impl resource::KeyedResource for (#id_struct_ident, #struct_ident_status) {
                type Key = #id_field_type;
                type Value = #struct_ident_cfg;

                fn key_name() -> &'static [u8] {
                    #field_name
                }
                #key_reference

                fn key_value(&self) -> &#id_field_type {
                    self.0.key_value()
                }
                fn value(&self) -> &Self::Value{
                    self.0.value()
                }
                #filter
            }
        };
        item
    }

    fn generate_deserialize_for_id_combined(&self, id_field: &Field) -> Item {
        Self::generate_deserialize(
            self.data_tuples_for_id_combined(id_field),
            self.builder_tuples_for_id_combined(id_field),
            self.id_struct_ident_combined(id_field),
            None,
        )
    }
    fn generate_has_reference_for_id_combined(&self, id_field: &Field) -> Item {
        Self::generate_has_reference(
            self.data_tuples_for_id_combined(id_field),
            Some(parse_quote! {
                fn update_reference<V: value::RosValue>(&mut self,ref_type: ReferenceType,old_value: &V,new_value: &V) -> bool {
                    self.0.update_reference(ref_type, old_value, new_value)|
                    self.1.update_reference(ref_type, old_value, new_value)
                }
            }),
        )
    }

    fn generate_deserialize(
        data_type: Type,
        builder_type: Type,
        variant_name: Ident,
        generate_derived_updates: Option<ItemFn>,
    ) -> Item {
        parse_quote! {
            impl resource::DeserializeRosResource for #data_type {
                type Builder=#builder_type;
                fn unwrap_resource(value: Resource) -> Option<#data_type> {
                    if let Resource::#variant_name(value)=value{
                        Some(value)
                    }else{
                        None
                    }
                }
                fn resource_type()->ResourceType{
                    ResourceType::#variant_name
                }
                #generate_derived_updates
            }
        }
    }
    fn generate_has_reference(data_type: Type, update_reference_fn: Option<ItemFn>) -> Item {
        parse_quote! {
            impl resource::FieldUpdateHandler for #data_type {
                #update_reference_fn
            }
        }
    }

    fn builder_tuples_for_id_combined(&self, id_field: &Field) -> Type {
        let struct_ident_status_builder = self.struct_ident_builder_status();
        let id_struct_ident_builder = self.id_struct_builder_ident(id_field);
        parse_quote! {(#id_struct_ident_builder, #struct_ident_status_builder)}
    }

    fn data_tuples_for_id_combined(&self, id_field: &Field) -> Type {
        let struct_ident_status = self.struct_status_type();
        let id_struct_ident = self.id_struct_type(id_field);
        parse_quote! {(#id_struct_ident, #struct_ident_status)}
    }

    pub fn generate_cfg_for_id_internal(&self, id_field: &Field) -> Item {
        let id_struct_ident = self.id_struct_type(id_field);
        parse_quote! {
            impl resource::CfgResource for #id_struct_ident {
                #[allow(clippy::needless_lifetimes)]
                fn changed_values<'a, 'b>(
                    &'a self,
                    before: &'b Self,
                ) -> impl Iterator<Item = value::KeyValuePair<'a>> {
                    self.0.changed_values(&before.0)
                }
            }
        }
    }
    fn generate_updateable_id_internal(&self, id_field: &Field) -> Item {
        let id_struct_ident = self.id_struct_type(id_field);
        let field_name = id_field.attribute_name();
        let id_field_name = id_field.generate_field_name();

        let path = self.generate_path();
        parse_quote! {
            impl resource::Updatable<#id_struct_ident> for #id_struct_ident {
                fn calculate_update<'a>(&'a self, from: &'a Self) -> resource::ResourceMutation<'a> {
                    let fields = resource::CfgResource::changed_values(self,from).collect::<Box<[_]>>();
                    resource::ResourceMutation {
                        resource: #path,
                        operation: resource::ResourceMutationOperation::UpdateByKey(value::KeyValuePair {
                            key: #field_name,
                            value: value::RosValue::encode_ros(&from.0.#id_field_name),
                        }),
                        before: resource::values_before(&fields, resource::CfgResource::changed_values(from,self)),
                        fields,
                        depends: resource::written_references(self, from),
                        provides: <#id_struct_ident as resource::RosResource>::provides_reference(self).filter(|(_,value)|!value.is_empty()).collect(),
                        ordering: resource::MutationOrdering::update(self, from),
                    }
                }
            }
        }
    }
    fn generate_creatable_id_internal(&self, id_field: &Field) -> Item {
        let id_struct_ident = self.id_struct_type(id_field);
        if !self.fields.iter().any(|field| field.after_add) {
            return parse_quote! {
                impl resource::Creatable for #id_struct_ident {
                    fn calculate_create<'a>(&'a self) -> resource::ResourceMutation<'a> {
                        self.0.calculate_create()
                    }
                }
            };
        }
        let field_name = id_field.attribute_name();
        let id_field_name = id_field.generate_field_name();
        let after_add_values = self.modifiable_field_creators(true, parse_quote!(self.0));
        parse_quote! {
            impl resource::Creatable for #id_struct_ident {
                fn calculate_create<'a>(&'a self) -> resource::ResourceMutation<'a> {
                    let mut mutation = self.0.calculate_create();
                    let fields: Box<[value::KeyValuePair<'a>]> = #after_add_values
                        .into_iter()
                        .filter(|value::KeyValuePair { key: _, value }| !value.is_empty())
                        .collect();
                    if !fields.is_empty() {
                        mutation.operation = resource::ResourceMutationOperation::AddThenSet {
                            key: value::KeyValuePair {
                                key: #field_name,
                                value: value::RosValue::encode_ros(&self.0.#id_field_name),
                            },
                            fields,
                        };
                    }
                    mutation
                }
            }
        }
    }
    fn generate_keyed_for_id_internal(&self, id_field: &Field) -> Item {
        let id_field_type = self.struct_field_type(id_field);
        let id_struct_ident = self.id_struct_type(id_field);
        let struct_ident = self.struct_ident_cfg();
        let field_name = id_field.attribute_name();
        let id_field_name = id_field.generate_field_name();
        let filter = self.dynamic_filter();

        let key_reference = Self::key_reference(id_field);
        let item = parse_quote! {
            impl resource::KeyedResource for #id_struct_ident {
                type Key = #id_field_type;
                type Value=#struct_ident;

                fn key_name() -> &'static [u8] {
                    #field_name
                }
                #key_reference

                fn key_value(&self) -> &#id_field_type {
                    &self.0.#id_field_name
                }

                fn value(&self) -> &Self::Value{
                    &self.0
                }
                #filter
            }
        };
        item
    }

    fn generate_id_struct_internal(&self, id_field: &Field) -> Item {
        let id_struct_ident = self.id_struct_type(id_field);
        let struct_ident_cfg = self.struct_type_cfg();

        parse_quote! {
            #[derive(Debug, Clone, PartialEq)]
            pub struct #id_struct_ident(pub #struct_ident_cfg);
        }
    }

    pub fn generate_cfg_for_id_external(&self, id_field: &Field) -> Item {
        let id_struct_ident = self.id_struct_type(id_field);
        parse_quote! {
            impl resource::CfgResource for #id_struct_ident {
                #[allow(clippy::needless_lifetimes)]
                fn changed_values<'a, 'b>(
                    &'a self,
                    before: &'b Self,
                ) -> impl Iterator<Item = value::KeyValuePair<'a>> {
                    self.data.changed_values(&before.data)
                }
            }
        }
    }
    fn generate_set_for_id_external(&self, id_field: &Field) -> Item {
        let id_struct_ident = self.id_struct_type(id_field);
        let struct_ident = self.struct_ident_cfg();
        let changed_values_array = self.modifiable_field_updaters(&Some(parse_quote!(data)));

        parse_quote! {
            impl resource::SetResource<#id_struct_ident> for #struct_ident {
                #[allow(clippy::needless_lifetimes)]
                fn changed_values<'a, 'b>(
                    &'a self,
                    before: &'b #id_struct_ident,
                ) -> impl Iterator<Item = value::KeyValuePair<'a>> {
                    #changed_values_array.into_iter().flatten()
                }
            }
        }
    }
    fn generate_updateable_id_external(&self, id_field: &Field) -> Item {
        let id_struct_ident = self.id_struct_type(id_field);
        let path = self.generate_path();
        let key = id_field.attribute_name();
        let key_name = id_field.generate_field_name();
        parse_quote! {
            impl resource::Updatable<#id_struct_ident> for #id_struct_ident {
                fn calculate_update<'a>(&'a self, from: &'a #id_struct_ident) -> resource::ResourceMutation<'a> {
                    let fields = resource::CfgResource::changed_values(self,from).collect::<Box<[_]>>();
                    resource::ResourceMutation {
                        resource: #path,
                        operation: resource::ResourceMutationOperation::UpdateByKey(value::KeyValuePair {
                            key: #key,
                            value: value::RosValue::encode_ros(&self.#key_name),
                        }),
                        before: resource::values_before(&fields, resource::CfgResource::changed_values(from,self)),
                        fields,
                        depends: resource::written_references(self, from),
                        provides: <#id_struct_ident as resource::RosResource>::provides_reference(self).filter(|(_,value)|!value.is_empty()).collect(),
                        ordering: resource::MutationOrdering::update(self, from),
                    }
                }
            }
        }
    }
    fn generate_updateable_for_cfg_by_id_external(&self, id_field: &Field) -> Item {
        let id_struct_ident = self.id_struct_type(id_field);
        let cfg_ident = self.struct_ident_cfg();
        let path = self.generate_path();
        let key = id_field.attribute_name();
        let key_name = id_field.generate_field_name();
        parse_quote! {
            impl resource::Updatable<#id_struct_ident> for #cfg_ident {
                fn calculate_update<'a>(&'a self, from: &'a #id_struct_ident) -> resource::ResourceMutation<'a> {
                    let fields = resource::SetResource::changed_values(self,from).collect::<Box<[_]>>();
                    resource::ResourceMutation {
                        resource: #path,
                        operation: resource::ResourceMutationOperation::UpdateByKey(value::KeyValuePair {
                            key: #key,
                            value: value::RosValue::encode_ros(&from.#key_name),
                        }),
                        before: resource::values_before(&fields, resource::CfgResource::changed_values(&from.data,self)),
                        fields,
                        depends: resource::written_references(self, from),
                        provides: <#cfg_ident as resource::RosResource>::provides_reference(self).filter(|(_,value)|!value.is_empty()).collect(),
                        ordering: resource::MutationOrdering::update(self, from),
                    }
                }
            }
        }
    }

    fn generate_keyed_for_id_external(&self, id_field: &Field) -> Item {
        let id_field_type = self.struct_field_type(id_field);
        let field_name = id_field.attribute_name();
        let id_field_name = id_field.generate_field_name();
        let id_struct_ident = self.id_struct_type(id_field);
        let struct_ident = self.struct_ident_cfg();
        let filter = self.dynamic_filter();
        let key_reference = Self::key_reference(id_field);

        parse_quote! {
            impl resource::KeyedResource for #id_struct_ident {
                type Key = #id_field_type;
                type Value = #struct_ident;

                fn key_name() -> &'static [u8] {
                    #field_name
                }
                #key_reference

                fn key_value(&self) -> &#id_field_type {
                    &self.#id_field_name
                }

                fn value(&self) -> &Self::Value{
                    &self.data
                }

                #filter
            }
        }
    }

    /// Whether its dynamic entries are left out when reading it ([`Self::dynamic_filter`]): not
    /// where the key is hardware (`id=` in the header), whose entries are read even when dynamic.
    /// The names of its secret fields (`secret`).
    pub fn secret_fields(&self) -> impl Iterator<Item = &str> {
        self.fields
            .iter()
            .filter(|field| field.is_secret)
            .map(|field| field.name.as_ref())
    }
    pub fn finds_static_only(&self) -> bool {
        let has_dynamic = self.fields.iter().any(|f| {
            f.name.as_ref() == "dynamic"
                && f.field_type.as_deref() == Some("bool")
                && f.is_read_only
        });
        let hardware_key = self.key_field.as_deref().is_some_and(|key| {
            self.fields
                .iter()
                .any(|f| f.name.as_ref() == key && f.is_read_only)
        });
        let has_builtin = self.fields.iter().any(|f| {
            f.name.as_ref() == "builtin"
                && f.field_type.as_deref() == Some("bool")
                && f.is_read_only
        });
        has_dynamic && (has_builtin || !hardware_key)
    }
    fn dynamic_filter(&self) -> Option<Stmt> {
        let has_dynamic = self.fields.iter().any(|f| {
            f.name.as_ref() == "dynamic"
                && f.field_type.as_deref() == Some("bool")
                && f.is_read_only
        });
        let has_builtin = self.fields.iter().any(|f| {
            f.name.as_ref() == "builtin"
                && f.field_type.as_deref() == Some("bool")
                && f.is_read_only
        });

        let hardware_key = self.key_field.as_deref().filter(|key| {
            self.fields
                .iter()
                .any(|f| f.name.as_ref() == *key && f.is_read_only)
        });

        match (has_dynamic, has_builtin) {
            (true, true) => Some(parse_quote! {
                fn entries() -> resource::EntryFilter {
                    resource::EntryFilter::NotDynamicNorBuiltin
                }
            }),
            // hardware (a read-only key like `default-name`) is read even when RouterOS calls
            // it dynamic: the radios of a CAP that CAPsMAN manages are (`wifi1`, 7.23.7)
            (true, false) if hardware_key.is_some() => {
                let key = syn::LitByteStr::new(
                    hardware_key.unwrap_or_default().as_bytes(),
                    proc_macro2::Span::call_site(),
                );
                Some(parse_quote! {
                    fn entries() -> resource::EntryFilter {
                        resource::EntryFilter::NotDynamicOrHardware(#key)
                    }
                })
            }
            (true, false) => Some(parse_quote! {
                fn entries() -> resource::EntryFilter {
                    resource::EntryFilter::NotDynamic
                }
            }),
            (false, true) => Some(parse_quote! {
                fn entries() -> resource::EntryFilter {
                    resource::EntryFilter::NotBuiltin
                }
            }),
            (false, false) => None,
        }
    }

    fn generate_deserialize_for_id(&self, id_field: &Field) -> Item {
        let id_struct_ident = self.id_struct_type(id_field);
        let builder_name = self.id_struct_builder_ident(id_field);
        let ident = self.id_struct_ident(id_field);
        let update_fn = if id_field.is_read_only {
            self.generate_derived_updates_body(|f| f == id_field)
                .map(|block| {
                    parse_quote! {
                        fn generate_derived_updates<V: resource::FieldUpdateHandler>(&self,before_value: &Self,handler: &mut V)  {
                            self.data.generate_derived_updates(&before_value.data,handler);
                            #block
                        }
                    }
                }).unwrap_or_else(||
                parse_quote! {
                        fn generate_derived_updates<V: resource::FieldUpdateHandler>(&self,before_value: &Self,handler: &mut V)  {
                            self.data.generate_derived_updates(&before_value.data,handler);
                        }
                    })
        } else {
            parse_quote! {
                fn generate_derived_updates<V: resource::FieldUpdateHandler>(&self,before_value: &Self,handler: &mut V)  {
                    self.0.generate_derived_updates(&before_value.0,handler);
                }
            }
        };
        Self::generate_deserialize(id_struct_ident, builder_name, ident, Some(update_fn))
    }
    fn generate_has_reference_for_id(&self, id_field: &Field) -> Item {
        let id_struct_ident = self.id_struct_type(id_field);
        let update_ref_fn = if id_field.is_read_only {
            self
                .update_reference_match_expr(|f| f == id_field)
                .map(|update_reference_match|
                    parse_quote! {
                        fn update_reference<V: value::RosValue>(&mut self, ref_type: ReferenceType, old_value: &V, new_value: &V)->bool{
                            let old_value_any=old_value as &dyn core::any::Any;
                            let new_value_any=new_value as &dyn core::any::Any;
                            let modified = {#update_reference_match};
                            modified | self.data.update_reference(ref_type, old_value, new_value)
                        }
                    }
                ).unwrap_or_else(||
                parse_quote! {
                        fn update_reference<V: value::RosValue>(&mut self,ref_type: ReferenceType,old_value: &V,new_value: &V) -> bool {
                            self.data.update_reference(ref_type, old_value, new_value)
                        }
                    })
        } else {
            parse_quote! {
                fn update_reference<V: value::RosValue>(&mut self,ref_type: ReferenceType,old_value: &V,new_value: &V) -> bool {
                    self.0.update_reference(ref_type, old_value, new_value)
                }
            }
        };
        Self::generate_has_reference(id_struct_ident, Some(update_ref_fn))
    }

    fn generate_id_struct_external(&self, id_field: &Field) -> Item {
        let id_field_type = self.struct_field_type(id_field);
        let struct_ident_cfg = self.struct_type_cfg();
        let id_struct_ident = self.id_struct_type(id_field);
        let id_field_name = id_field.generate_field_name();
        parse_quote! {
            #[derive(Debug, Clone, PartialEq)]
            pub struct #id_struct_ident {
                pub #id_field_name: #id_field_type,
                pub data: #struct_ident_cfg,
            }
        }
    }

    pub fn id_struct_type(&self, id_field: &Field) -> Type {
        ident2type(self.id_struct_ident(id_field))
    }

    fn id_struct_ident(&self, id_field: &Field) -> Ident {
        let struct_name = self.struct_name();
        crate::name2ident(&format!("{struct_name}By_{}", id_field.name))
    }
    fn id_struct_ident_field(&self, id_field: &Field) -> Ident {
        let struct_name = self.struct_name();
        crate::name2field_ident(&format!("{struct_name}By_{}", id_field.name))
    }

    fn id_struct_builder_ident(&self, id_field: &Field) -> Type {
        let struct_name = self.struct_name();
        name2type(
            crate::cleanup_field_name(&format!("{struct_name}By_{}_Builder", id_field.name))
                .to_case(Case::UpperCamel)
                .as_str(),
        )
    }

    fn generate_deserialize_for_status_struct(&self) -> Item {
        Self::generate_deserialize(
            self.struct_status_type(),
            self.struct_ident_builder_status(),
            self.struct_status_ident(),
            self.generate_derived_updates(|f| {
                f.is_read_only && f.monitor != MonitorVariant::Exclusive
            }),
        )
    }
    fn generate_deserialize_for_monitor_struct(&self) -> Item {
        Self::generate_deserialize(
            self.struct_monitor_type(),
            self.struct_ident_builder_monitor(),
            self.struct_monitor_ident(),
            self.generate_derived_updates(|f| f.monitor != MonitorVariant::No),
        )
    }
    fn generate_has_reference_for_status_struct(&self) -> Item {
        Self::generate_has_reference(
            self.struct_status_type(),
            self.update_reference_fn(|f| f.is_read_only && f.monitor != MonitorVariant::Exclusive),
        )
    }
    fn generate_has_reference_for_monitor_struct(&self) -> Item {
        Self::generate_has_reference(
            self.struct_monitor_type(),
            self.update_reference_fn(|f| f.monitor != MonitorVariant::No),
        )
    }

    fn create_status_struct(&self) -> Item {
        let fields_named_status = self.create_status_fields(|f| self.struct_field_type(f));
        let struct_ident_status = self.struct_status_type();
        parse_quote! {
            #[derive(Debug, Clone, PartialEq)]
            pub struct #struct_ident_status #fields_named_status
        }
    }
    fn create_monitor_struct(&self) -> Item {
        let fields_named_status = self.create_monitor_fields(|f| self.struct_field_type(f));
        let struct_ident_status = self.struct_monitor_type();
        parse_quote! {
            #[derive(Debug, Clone, PartialEq)]
            pub struct #struct_ident_status #fields_named_status
        }
    }

    fn create_createable_impl(&self) -> Item {
        let struct_ident_cfg = self.struct_type_cfg();
        let create_values_array = self.modifiable_field_creators(false, parse_quote!(self));
        // an empty value is left out of an add, but a set `empty` field's empty set: RouterOS
        // takes `field=""` for it, and its default otherwise (an ESP proposal's
        // `auth-algorithms` beside GCM)
        let empty_sets = self
            .modifiable_fields_iterator()
            .filter(|field| field.empty_is_value && !field.after_add)
            .map(|field| {
                let field_key = Literal::byte_string(field.name.as_bytes());
                let field_name = field.generate_field_name();
                let push: syn::Stmt = parse_quote! {
                    if self.#field_name.as_ref().is_some_and(|set| set.is_empty()) {
                        fields.push(value::KeyValuePair {
                            key: #field_key,
                            value: std::borrow::Cow::Borrowed(b""),
                        });
                    }
                };
                push
            })
            .collect::<Vec<_>>();
        let item = parse_quote! {
            impl resource::Creatable for #struct_ident_cfg{
                fn calculate_create(&self) -> resource::ResourceMutation<'_> {
                    #[allow(unused_mut)]
                    let mut fields: Vec<value::KeyValuePair<'_>> = #create_values_array.into_iter().filter(|value::KeyValuePair{key:_,value}|!value.is_empty()).collect();
                    #(#empty_sets)*
                    resource::ResourceMutation {
                        resource: <#struct_ident_cfg as resource::RosResource>::path(),
                        operation: resource::ResourceMutationOperation::Add,
                        fields: fields.into(),
                        before: Box::new([]),
                        depends: <#struct_ident_cfg as resource::RosResource>::consumes_reference(self).filter(|(_,value)|!value.is_empty()).collect(),
                        provides: <#struct_ident_cfg as resource::RosResource>::provides_reference(self).filter(|(_,value)|!value.is_empty()).collect(),
                        ordering: resource::MutationOrdering::create(self),
                    }
                }
            }
        };
        item
    }

    fn create_constructor(&self) -> ImplItem {
        let mut params: Punctuated<FnArg, Comma> = Default::default();
        let mut fields_named: Punctuated<FieldValue, Token![,]> = Punctuated::new();

        for field in self.modifiable_fields_iterator() {
            let field_name = field.generate_field_name();
            let field_type = self.struct_field_type(field);
            if field.is_optional || field.is_multiple {
                fields_named.push(FieldValue {
                    attrs: vec![],
                    member: Member::Named(field_name),
                    colon_token: Some(Colon::default()),
                    expr: parse_quote!(Default::default()),
                });
            } else {
                params.push(parse_quote!(#field_name: #field_type));
                fields_named.push(parse_quote!(#field_name));
            }
        }
        parse_quote! {
            // one parameter per field without a default
            #[allow(clippy::too_many_arguments)]
            pub fn new(#params)->Self{
                Self{
                    #fields_named
                }
            }
        }
    }

    fn updateable_cfg(&self) -> Item {
        let struct_ident_cfg = self.struct_type_cfg();
        parse_quote! {
            impl resource::Updatable<#struct_ident_cfg> for #struct_ident_cfg {
                fn calculate_update<'a>(&'a self, from: &'a Self) -> resource::ResourceMutation<'a> {
                    let fields = resource::CfgResource::changed_values(self,from).collect::<Box<[_]>>();
                    resource::ResourceMutation {
                        resource: <#struct_ident_cfg as resource::RosResource>::path(),
                        operation: resource::ResourceMutationOperation::UpdateSingle,
                        before: resource::values_before(&fields, resource::CfgResource::changed_values(from,self)),
                        fields,
                        depends: resource::written_references(self, from),
                        provides: <#struct_ident_cfg as resource::RosResource>::provides_reference(self).filter(|(_,value)|!value.is_empty()).collect(),
                        ordering: resource::MutationOrdering::update_single(self, from, None),
                    }
                }
            }
        }
    }

    fn single_resource_cfg(&self) -> Item {
        let struct_ident_cfg = self.struct_type_cfg();
        parse_quote! {
            impl resource::SingleResource for #struct_ident_cfg {}
        }
    }

    fn create_cfg_resource(&self) -> Item {
        let struct_ident_cfg = self.struct_type_cfg();
        let changed_values_array = self.modifiable_field_updaters(&None);
        let values_array = self.modifiable_field_creators(false, parse_quote!(self));
        let after_add_values_array = self.modifiable_field_creators(true, parse_quote!(self));
        parse_quote! {
            impl resource::CfgResource for #struct_ident_cfg {
                #[allow(clippy::needless_lifetimes)]
                fn changed_values<'a, 'b>(
                    &'a self,
                    before: &'b Self,
                ) -> impl Iterator<Item = value::KeyValuePair<'a>> {
                    #changed_values_array.into_iter().flatten()
                }
                fn values(&self) -> impl Iterator<Item = value::KeyValuePair<'_>> {
                    #values_array.into_iter().chain(#after_add_values_array)
                }
            }
        }
    }

    fn generate_ros_resource_for_cfg(&self) -> Item {
        self.generate_ros_resource(
            self.struct_type_cfg(),
            self.struct_ident_cfg(),
            self.generate_path(),
            |field| {
                if field.is_read_only {
                    None
                } else {
                    let ident = field.generate_field_name();
                    Some(parse_quote!(&self.#ident))
                }
            },
        )
    }

    fn generate_ros_resource<FG: Fn(&Field) -> Option<Expr>>(
        &self,
        struct_ident_cfg: Type,
        resource_enum_ident: Ident,
        path: Literal,
        field_gen: FG,
    ) -> Item {
        let unique_values = self.unique_values(&field_gen);
        let (provides, consumes, blocking) = self.reference_iterators(field_gen);
        let blocking = blocking.map(|blocking| -> ImplItem {
            parse_quote! {
                fn removal_blocking_references(&self)->impl Iterator<Item=(ReferenceType, std::borrow::Cow<'_, [u8]>)>{
                    #blocking
                }
            }
        });
        parse_quote! {
            impl resource::RosResource for #struct_ident_cfg {
                fn path()->&'static [u8]{
                    #path
                }
                fn create_resource_ref(&self)->ResourceRef<'_>{
                    ResourceRef::#resource_enum_ident(self)
                }

                fn provides_reference(&self)->impl Iterator<Item=(ReferenceType, std::borrow::Cow<'_, [u8]>)>{
                    #provides
                }
                fn consumes_reference(&self)->impl Iterator<Item=(ReferenceType, std::borrow::Cow<'_, [u8]>)>{
                    #consumes
                }
                #unique_values
                #blocking
            }
        }
    }

    /// `RosResource::unique_values` over the `unique` fields `field_gen` reaches, if any.
    fn unique_values<FG: Fn(&Field) -> Option<Expr>>(&self, field_gen: &FG) -> Option<ImplItem> {
        let mut values_expr: Option<Expr> = None;
        for field in self.fields.iter().filter(|f| f.is_unique) {
            let Some(field_access) = field_gen(field) else {
                continue;
            };
            let name = field.attribute_name();
            let expr: Expr = if field.is_optional {
                let field_access = receiver(&field_access);
                parse_quote! {#field_access.iter()
                .map(|value| (#name.as_slice(), value::RosValue::encode_ros(value)))}
            } else {
                parse_quote! {Some(#field_access).into_iter()
                .map(|value| (#name.as_slice(), value::RosValue::encode_ros(value)))}
            };
            values_expr = Some(match values_expr.take() {
                Some(previous) => parse_quote!(#previous.chain(#expr)),
                None => expr,
            });
        }
        values_expr.map(|values| {
            parse_quote! {
                fn unique_values(&self)->impl Iterator<Item=(&'static [u8], std::borrow::Cow<'_, [u8]>)>{
                    #values
                }
            }
        })
    }

    /// `KeyedResource::key_reference` when the key refers to another entry.
    fn key_reference(id_field: &Field) -> Option<ImplItem> {
        match &id_field.reference {
            Reference::RefereesTo(target) => {
                let name = crate::name2ident(target.as_ref());
                Some(parse_quote! {
                    fn key_reference() -> Option<ReferenceType> {
                        Some(ReferenceType::#name)
                    }
                })
            }
            _ => None,
        }
    }

    fn consume_and_provides<FG: Fn(&Field) -> Option<Expr>>(&self, field_gen: FG) -> (Expr, Expr) {
        let (provides, consumes, _) = self.reference_iterators(field_gen);
        (provides, consumes)
    }

    /// The iterators over the references it provides, consumes, and of those the ones marked
    /// `blocks-removal` (if any).
    fn reference_iterators<FG: Fn(&Field) -> Option<Expr>>(
        &self,
        field_gen: FG,
    ) -> (Expr, Expr, Option<Expr>) {
        let mut provides_expr = None;
        let mut consumes_expr = None;
        let mut blocking_expr: Option<Expr> = None;
        for (name, incoming, field) in self.referencing_fields() {
            if let Some(field_access) = field_gen(field) {
                let place = receiver(&field_access);
                // `none` refers to nothing
                let expr: Expr = if field.has_none && !field.is_multiple {
                    if field.is_optional {
                        parse_quote! {#place.iter()
                        .filter_map(value::HasNone::value)
                        .filter_map(value::RosValue::referenced)
                        .map(|value| (ReferenceType::#name, value))}
                    } else {
                        parse_quote! {#place.value().into_iter()
                        .filter_map(value::RosValue::referenced)
                        .map(|value| (ReferenceType::#name, value))}
                    }
                } else if field.is_multiple && field.is_optional {
                    // each element of the list, not the whole list as one value
                    parse_quote! {#place.iter().flatten()
                    .filter_map(value::RosValue::referenced)
                    .map(|value| (ReferenceType::#name, value))}
                } else if field.is_multiple || field.is_optional {
                    parse_quote! {#place.iter()
                    .filter_map(value::RosValue::referenced)
                    .map(|value| (ReferenceType::#name, value))}
                } else {
                    parse_quote! {Some(#field_access).into_iter()
                    .filter_map(value::RosValue::referenced)
                    .map(|value| (ReferenceType::#name, value))}
                };
                if incoming && field.blocks_removal {
                    let blocking = expr.clone();
                    blocking_expr = Some(match blocking_expr.take() {
                        Some(previous_expr) => parse_quote!(#previous_expr.chain(#blocking)),
                        None => blocking,
                    });
                }
                if incoming {
                    consumes_expr = Some(if let Some(previous_expr) = consumes_expr.take() {
                        parse_quote!(#previous_expr.chain(#expr))
                    } else {
                        expr
                    });
                } else {
                    provides_expr = Some(if let Some(previous_expr) = provides_expr.take() {
                        parse_quote!(#previous_expr.chain(#expr))
                    } else {
                        expr
                    });
                }
            }
        }
        (
            provides_expr.unwrap_or(parse_quote!(None.into_iter())),
            consumes_expr.unwrap_or(parse_quote!(None.into_iter())),
            blocking_expr,
        )
    }

    pub fn generate_path(&self) -> Literal {
        Literal::byte_string(self.path.join("/").as_bytes())
    }

    fn generate_deserialize_for_cfg_struct(&self) -> Item {
        Self::generate_deserialize(
            self.struct_type_cfg(),
            self.struct_ident_cfg_builder(),
            self.struct_ident_cfg(),
            self.generate_derived_updates(|f| !f.is_read_only),
        )
    }

    fn update_reference_fn(&self, field_filter: impl Fn(&Field) -> bool) -> Option<ItemFn> {
        self.update_reference_match_expr(field_filter).map(|update_reference_match|
            parse_quote! {
                fn update_reference<V: value::RosValue>(&mut self, ref_type: ReferenceType, old_value: &V, new_value: &V)->bool{
                    let old_value_any=old_value as &dyn core::any::Any;
                    let new_value_any=new_value as &dyn core::any::Any;
                    #update_reference_match
                }
            }
        )
    }
    fn generate_derived_updates(&self, field_filter: impl Fn(&Field) -> bool) -> Option<ItemFn> {
        self.generate_derived_updates_body(field_filter).map(|body|
            parse_quote! {
                fn generate_derived_updates<V: resource::FieldUpdateHandler>(&self, before_value: &Self, handler: &mut V) #body
            }
        )
    }
    fn generate_derived_updates_body(
        &self,
        field_filter: impl Fn(&Field) -> bool + Sized,
    ) -> Option<Block> {
        let mut body: Block = parse_quote!({});
        for (reference_name, field) in
            self.referencing_fields()
                .filter_map(|(reference_ident, incoming, field)| {
                    if !incoming && field_filter(field) {
                        Some((reference_ident, field))
                    } else {
                        None
                    }
                })
        {
            let field_name = field.generate_field_name();
            body.stmts.push(parse_quote! {
                if self.#field_name != before_value.#field_name{
                    handler.update_reference(ReferenceType::#reference_name, &before_value.#field_name, &self.#field_name);
                }
            });
        }
        Some(body).filter(|b| !b.stmts.is_empty())
    }

    fn update_reference_match_expr(
        &self,
        field_filter: impl Fn(&Field) -> bool + Sized,
    ) -> Option<ExprMatch> {
        let mut fields_of_type = BTreeMap::new();
        for (reference_ident, _, field) in self
            .referencing_fields()
            .filter(|(_, _, f)| field_filter(f))
        {
            let base_type = self.base_field_type(field);
            fields_of_type
                .entry(reference_ident)
                .or_insert_with(BTreeMap::new)
                .entry(base_type.to_token_stream().to_string())
                .or_insert_with(|| (base_type, Vec::new()))
                .1
                .push(field);
        }
        let update_reference_fn: Option<ExprMatch> = if fields_of_type.is_empty() {
            None
        } else {
            let mut update_reference_match: ExprMatch = parse_quote! {match ref_type{}};
            for (reference_type, entries_of_type) in fields_of_type {
                let mut reference_block: Block = parse_quote!({
                    let mut modified = false;
                });
                for (base_type, fields_of_type) in entries_of_type.values() {
                    // each field: when it holds the old value, and how it takes the new one
                    let updates: Vec<(TokenStream, TokenStream)> = fields_of_type.iter().map(|field| {
                        let field_name = field.generate_field_name();
                        match (field.is_multiple, field.is_optional) {
                            (true, true) => (
                                parse_quote! {let Some(values)=self.#field_name.as_mut() && values.remove(old_value)},
                                parse_quote! {{values.insert(new_value.to_owned()); modified = true;}},
                            ),
                            (true, false) => (
                                parse_quote! {self.#field_name.remove(old_value)},
                                parse_quote! {{self.#field_name.insert(new_value.to_owned()); modified = true;}},
                            ),
                            (false, true) => (
                                parse_quote! {Some(old_value)== self.#field_name.as_ref()},
                                parse_quote! {{self.#field_name = Some(new_value.to_owned()); modified = true;}},
                            ),
                            (false, false) => (
                                parse_quote! {old_value== &self.#field_name},
                                parse_quote! {{self.#field_name = new_value.to_owned(); modified = true;}},
                            ),
                        }
                    }).collect();
                    let values: TokenStream = parse_quote! {
                        let (Some(old_value),Some(new_value)) = (old_value_any.downcast_ref::<#base_type>(),new_value_any.downcast_ref::<#base_type>())
                    };
                    // one field in one `if` (clippy: collapsible_if), several each in their own
                    reference_block
                        .stmts
                        .push(if let [(condition, update)] = &updates[..] {
                            parse_quote! {if #values && #condition #update}
                        } else {
                            let updates =
                                updates.iter().map(|(condition, update)| -> TokenStream {
                                    parse_quote! {if #condition #update}
                                });
                            parse_quote! {if #values {#(#updates)*}}
                        });
                }
                let return_statement = Stmt::Expr(parse_quote!(modified), None);
                reference_block.stmts.push(return_statement);
                update_reference_match
                    .arms
                    .push(parse_quote!(ReferenceType::#reference_type => #reference_block));
            }
            update_reference_match.arms.push(parse_quote!(_ => false));
            Some(update_reference_match)
        };
        update_reference_fn
    }

    fn create_cfg_enum_entry(&self) -> RosTypeEntry {
        let type_name = self.struct_ident_cfg();
        let builder = self.struct_ident_cfg_builder();
        let data = self.struct_type_cfg();
        let field_name = self.struct_ident_cfg_field();

        RosTypeEntry {
            type_name,
            builder,
            data,
            can_update: false,
            can_add: self.can_add,
            is_single: self.is_single,
            field_name,
        }
    }
    fn create_status_enum_entry(&self) -> RosTypeEntry {
        let type_name = self.struct_status_ident();
        let builder = self.struct_ident_builder_status();
        let data = self.struct_status_type();
        let field_name = self.struct_status_ident_field();
        RosTypeEntry {
            type_name,
            field_name,
            builder,
            data,
            can_update: false,
            can_add: false,
            is_single: false,
        }
    }
    fn create_monitor_enum_entry(&self) -> RosTypeEntry {
        let type_name = self.struct_monitor_ident();
        let builder = self.struct_ident_builder_monitor();
        let data = self.struct_monitor_type();
        let field_name = self.struct_monitor_ident_field();
        RosTypeEntry {
            type_name,
            field_name,
            builder,
            data,
            can_update: false,
            can_add: false,
            is_single: false,
        }
    }

    fn create_enum_entry(&self) -> RosTypeEntry {
        let type_name = self.struct_ident();
        let builder = self.struct_builder();
        let data = self.struct_type();
        RosTypeEntry {
            type_name,
            field_name: crate::name2field_ident(&self.struct_name()),
            builder,
            data,
            can_update: false,
            can_add: false,
            is_single: false,
        }
    }

    /// The values of an `add`: the modifiable fields with `after_add` as given, the ones going
    /// in the `set` after it or the others, of the configuration `cfg` (`self`, `self.0`).
    fn modifiable_field_creators(&self, after_add: bool, cfg: Expr) -> ExprArray {
        let mut create_values_array = ExprArray {
            attrs: vec![],
            bracket_token: Default::default(),
            elems: Default::default(),
        };
        for field in self
            .modifiable_fields_iterator()
            .filter(|field| field.after_add == after_add)
        {
            let field_key = Literal::byte_string(field.name.as_bytes());
            let field_name = field.generate_field_name();
            let field_type = self.struct_field_type(field);
            create_values_array.elems.push(parse_quote! {
                value::KeyValuePair {
                    key: #field_key,
                    value: <#field_type as value::RosValue>::encode_ros(&#cfg.#field_name),
                }
            });
        }
        create_values_array
    }

    fn modifiable_field_updaters(&self, sub_field: &Option<Ident>) -> ExprArray {
        let mut changed_values_array = ExprArray {
            attrs: vec![],
            bracket_token: Default::default(),
            elems: Default::default(),
        };
        for field in self.modifiable_fields_iterator() {
            changed_values_array
                .elems
                .push(field.compare_and_set_snippet(sub_field));
        }
        changed_values_array
    }

    fn modifiable_field_declarations(&self, type_builder: impl Fn(&Field) -> Type) -> FieldsNamed {
        self.create_struct_fields(self.modifiable_fields_iterator(), type_builder)
    }

    fn modifiable_fields_iterator(&self) -> impl Iterator<Item = &Field> {
        self.fields
            .iter()
            .filter(|f| !f.is_read_only && MonitorVariant::Exclusive != f.monitor)
    }

    fn create_struct_fields<'a>(
        &self,
        fields: impl Iterator<Item = &'a Field>,
        type_builder: impl Fn(&Field) -> Type,
    ) -> FieldsNamed {
        let mut fields_named_status = FieldsNamed {
            brace_token: Default::default(),
            named: Default::default(),
        };
        for field in fields {
            let field_name = field.generate_field_name();
            let field_type = type_builder(field);
            let field_def = parse_quote!(
                pub #field_name: #field_type
            );
            fields_named_status.named.push(field_def);
        }
        fields_named_status
    }

    fn create_status_fields(&self, type_builder: impl Fn(&Field) -> Type) -> FieldsNamed {
        self.create_struct_fields(self.read_only_fields_iterator(), type_builder)
    }
    fn create_monitor_fields(&self, type_builder: impl Fn(&Field) -> Type) -> FieldsNamed {
        self.create_struct_fields(self.monitor_fields_iterator(), type_builder)
    }

    fn read_only_fields_iterator(&self) -> impl Iterator<Item = &Field> {
        self.fields
            .iter()
            .filter(|f| f.is_read_only && MonitorVariant::Exclusive != f.monitor)
    }
    fn monitor_fields_iterator(&self) -> impl Iterator<Item = &Field> {
        self.fields
            .iter()
            .filter(|f| MonitorVariant::No != f.monitor)
    }

    fn builder_field_type(&self, field: &Field) -> Type {
        field.generate_builder_type(self.enum_field_type(field).map(|(ty, _)| ident2type(ty)))
    }

    pub fn struct_field_type(&self, field: &Field) -> Type {
        field.generate_struct_field_type(self.enum_field_type(field).map(|(ty, _)| ident2type(ty)))
    }
    fn base_field_type(&self, field: &Field) -> Type {
        field.generate_base_field_type(self.enum_field_type(field).map(|(ty, _)| ident2type(ty)))
    }

    fn enum_field_type(&self, field: &Field) -> Option<(Ident, Box<[Box<str>]>)> {
        if let Some(enum_values) = field.inline_enum.as_ref() {
            let struct_name = self.struct_name();
            let enum_name = format!("{struct_name}_{}", field.name);
            let enum_type = crate::name2ident(&enum_name);
            Some((enum_type, enum_values.clone()))
        } else {
            None
        }
    }

    pub fn struct_type_cfg(&self) -> Type {
        ident2type(self.struct_ident_cfg())
    }

    fn struct_ident_cfg(&self) -> Ident {
        let struct_name = self.struct_name();
        crate::name2ident(&format!("{struct_name}Cfg"))
    }
    fn struct_ident_cfg_field(&self) -> Ident {
        let struct_name = self.struct_name();
        crate::name2field_ident(&format!("{struct_name}Cfg"))
    }

    fn struct_ident_cfg_builder(&self) -> Type {
        let struct_name = self.struct_name();
        let ident = Ident::new(&format!("{struct_name}CfgBuilder"), Span::call_site());
        ident2type(ident)
    }

    fn struct_status_type(&self) -> Type {
        ident2type(self.struct_status_ident())
    }

    fn struct_status_ident(&self) -> Ident {
        let struct_name = self.struct_name();
        crate::name2ident(&format!("{struct_name}State"))
    }
    fn struct_status_ident_field(&self) -> Ident {
        let struct_name = self.struct_name();
        crate::name2field_ident(&format!("{struct_name}State"))
    }

    fn struct_ident_builder_status(&self) -> Type {
        let struct_name = self.struct_name();
        name2type(&format!("{struct_name}StateBuilder"))
    }
    fn struct_ident_builder_monitor(&self) -> Type {
        let struct_name = self.struct_name();
        name2type(&format!("{struct_name}MonitorBuilder"))
    }
    fn struct_monitor_ident_field(&self) -> Ident {
        let struct_name = self.struct_name();
        crate::name2field_ident(&format!("{struct_name}Monitor"))
    }

    fn struct_type(&self) -> Type {
        ident2type(self.struct_ident())
    }

    fn struct_ident(&self) -> Ident {
        crate::name2ident(&self.struct_name())
    }

    fn struct_builder(&self) -> Type {
        let struct_name = self.struct_name();
        name2type(&format!("{struct_name}Builder"))
    }

    fn struct_name(&self) -> Box<str> {
        self.type_path
            .as_deref()
            .unwrap_or(&self.path)
            .iter()
            .map(|c| c.as_ref().to_case(Case::UpperCamel))
            .collect()
    }
    fn struct_monitor_ident(&self) -> Ident {
        let struct_name = self.struct_name();
        crate::name2ident(&format!("{struct_name}Monitor"))
    }
    fn struct_monitor_type(&self) -> Type {
        ident2type(self.struct_monitor_ident())
    }

    fn create_deserialize_builder_for_cfg(&self) -> Item {
        Self::generate_deserialize_for_builder(
            self.struct_ident_cfg_builder(),
            self.struct_type_cfg(),
            || self.modifiable_fields_iterator(),
        )
    }

    fn generate_deserialize_for_builder<'a, F: Fn() -> I, I: Iterator<Item = &'a Field>>(
        builder_type: Type,
        ty: Type,
        fields: F,
    ) -> Item {
        let mut append_field_match: ExprMatch = parse_quote! {
            match (key, value.as_ref()){
            }
        };
        for field in fields() {
            let field_name = field.generate_field_name();
            let attribute_name = field.attribute_name();
            let ok_expression: Expr = if field.is_optional || field.is_multiple {
                parse_quote!(v)
            } else {
                parse_quote!(Some(v))
            };
            if field.empty_is_value {
                assert!(
                    field.is_optional && field.is_multiple,
                    "{}: `empty` needs `o; mu`",
                    field.name
                );
                append_field_match.arms.push(parse_quote! {
                    (#attribute_name, Some(&b"")) => {
                        self.#field_name = Some(Default::default());
                        resource::AppendFieldResult::Appended
                    }
                });
            }
            append_field_match.arms.push(parse_quote! {
                (#attribute_name, Some(&value)) => match value::RosValue::parse_ros(value) {
                    value::ParseRosValueResult::None =>  {
                        self.#field_name = Default::default();
                        resource::AppendFieldResult::Appended
                    }
                    value::ParseRosValueResult::Value(v) => {
                        self.#field_name = #ok_expression;
                        resource::AppendFieldResult::Appended
                    }
                    value::ParseRosValueResult::Invalid => {
                        resource::AppendFieldResult::InvalidValue(#attribute_name)
                    }
                }
            })
        }
        append_field_match
            .arms
            .push(parse_quote!(_ => resource::AppendFieldResult::UnknownField));

        let mut init_struct: ExprStruct = parse_quote!(#ty{});
        for field in fields() {
            let field_name = field.generate_field_name();
            if field.is_optional || field.is_multiple {
                init_struct
                    .fields
                    .push(parse_quote!(#field_name: self.#field_name));
            } else if let Some(default) = &field.default {
                // RouterOS leaves some fields out at their default (`disabled` of a firewall
                // rule that was added without it)
                let attribute_name = field.attribute_name();
                let default = Literal::byte_string(default.as_bytes());
                init_struct
                    .fields
                    .push(parse_quote!(#field_name: match self.#field_name {
                        Some(value) => value,
                        None => match crate::value::RosValue::parse_ros(#default) {
                            crate::value::ParseRosValueResult::Value(value) => value,
                            _ => return Err(#attribute_name as &[u8]),
                        },
                    }));
            } else {
                let attribute_name = field.attribute_name();
                init_struct.fields.push(
                    parse_quote!(#field_name: self.#field_name.ok_or(#attribute_name as &[u8])?),
                );
            }
        }
        parse_quote! {
            impl resource::DeserializeRosBuilder<#ty> for #builder_type {
                type Context=();
                fn init(_ctx: &Self::Context)->Self{
                    Self::default()
                }
                fn append_field(&mut self, key: &[u8], value: Option<&[u8]>) -> resource::AppendFieldResult {
                    #append_field_match
                }
                fn build(self)->Result<#ty,&'static [u8]>{
                    Ok(#init_struct)
                }
            }
        }
    }

    fn generate_id_builder_external(&self, id_field: &Field) -> Item {
        let id_builder_type = self.builder_field_type(id_field);
        let field_name = id_field.generate_field_name();
        let builder_name = self.id_struct_builder_ident(id_field);
        let data_name = self.struct_ident_cfg_builder();
        parse_quote! {
            #[derive(Debug, Clone, PartialEq, Default)]
            pub struct #builder_name{
                pub #field_name: #id_builder_type,
                pub data: #data_name,
            }
        }
    }

    fn generate_deserialize_builder_for_id_external(&self, id_field: &Field) -> Item {
        let field_name = id_field.generate_field_name();
        let attribute_name = id_field.attribute_name();
        let builder_name = self.id_struct_builder_ident(id_field);
        let struct_name = self.id_struct_type(id_field);
        let ok_expression: Expr = if id_field.is_optional || id_field.is_multiple {
            parse_quote!(v)
        } else {
            parse_quote!(Some(v))
        };
        let id_builder_value: Expr = if id_field.is_optional || id_field.is_multiple {
            parse_quote!(self.#field_name)
        } else {
            parse_quote!(self.#field_name.ok_or(#attribute_name as &[u8])?)
        };

        parse_quote! {
            impl resource::DeserializeRosBuilder<#struct_name> for #builder_name {
                type Context=();
                fn init(_ctx: &Self::Context)->Self{
                    Self::default()
                }
                fn append_field(&mut self, key: &[u8], value: Option<&[u8]>) -> resource::AppendFieldResult {
                     match (key, value.as_ref()) {
                        (#attribute_name, Some(&value)) => match value::RosValue::parse_ros(value) {
                            value::ParseRosValueResult::None => {
                                resource::AppendFieldResult::InvalidValue(#attribute_name)
                            }
                            value::ParseRosValueResult::Value(v) => {
                                self.#field_name = #ok_expression;
                                resource::AppendFieldResult::Appended
                            }
                            value::ParseRosValueResult::Invalid => {
                                resource::AppendFieldResult::InvalidValue(#attribute_name)
                            }
                        },
                        (key, value) => self.data.append_field(key, value.copied()),
                    }
                }
                fn build(self)->Result<#struct_name,&'static [u8]>{
                    Ok(#struct_name{
                        #field_name: #id_builder_value,
                        data: self.data.build()?
                    })
                }

            }
        }
    }

    fn generate_deserialize_builder_for_id_internal(&self, id_field: &Field) -> Item {
        let builder_name = self.id_struct_builder_ident(id_field);
        let struct_name = self.id_struct_type(id_field);
        parse_quote! {
            impl resource::DeserializeRosBuilder<#struct_name> for #builder_name {
                type Context=();
                fn init(_ctx: &Self::Context)->Self{
                    Self::default()
                }
                fn append_field(&mut self, key: &[u8], value: Option<&[u8]>) -> resource::AppendFieldResult {
                    self.0.append_field(key, value)
                }
                fn build(self)->Result<#struct_name,&'static [u8]>{
                    Ok(#struct_name(self.0.build()?))
                }

            }
        }
    }

    fn generate_id_builder_internal(&self, id_field: &Field) -> Item {
        let builder_name = self.id_struct_builder_ident(id_field);
        let data_name = self.struct_ident_cfg_builder();
        parse_quote! {
            #[derive(Debug, Clone, PartialEq, Default)]
            pub struct #builder_name(pub #data_name);
        }
    }

    fn create_status_builder_struct(&self) -> Item {
        let struct_name = self.struct_ident_builder_status();
        let fields = self.create_status_fields(|f| self.builder_field_type(f));
        parse_quote! {
            #[derive(Debug, Clone, PartialEq, Default)]
            pub struct #struct_name #fields
        }
    }
    fn create_monitor_builder_struct(&self) -> Item {
        let struct_name = self.struct_ident_builder_monitor();
        let fields = self.create_monitor_fields(|f| self.builder_field_type(f));
        parse_quote! {
            #[derive(Debug, Clone, PartialEq, Default)]
            pub struct #struct_name #fields
        }
    }

    fn create_ros_resource_for_status(&self) -> Item {
        let struct_ident_status = self.struct_status_type();
        let ident = self.struct_status_ident();
        let path = self.generate_path();
        let (provides_array, consumes_array) = self.consume_and_provides(|field| {
            if field.is_read_only {
                let name = field.generate_field_name();
                Some(parse_quote! {&self.#name})
            } else {
                None
            }
        });
        parse_quote! {
            impl resource::RosResource for #struct_ident_status {
                fn path()->&'static [u8]{
                    #path
                }
                fn create_resource_ref(&self)->ResourceRef<'_>{
                    ResourceRef::#ident(self)
                }
                fn provides_reference(&self)->impl Iterator<Item=(ReferenceType, std::borrow::Cow<'_, [u8]>)>{
                    #provides_array
                }
                fn consumes_reference(&self)->impl Iterator<Item=(ReferenceType, std::borrow::Cow<'_, [u8]>)>{
                    #consumes_array
                }

            }
        }
    }
    fn create_ros_resource_for_monitor(&self) -> Item {
        let struct_ident_status = self.struct_monitor_type();
        let ident = self.struct_monitor_ident();
        let path = self.generate_path();
        let (provides_array, consumes_array) = self.consume_and_provides(|field| {
            if field.monitor != MonitorVariant::No {
                let name = field.generate_field_name();
                Some(parse_quote! {&self.#name})
            } else {
                None
            }
        });
        parse_quote! {
            impl resource::RosResource for #struct_ident_status {
                fn path()->&'static [u8]{
                    #path
                }
                fn create_resource_ref(&self)->ResourceRef<'_>{
                    ResourceRef::#ident(self)
                }
                fn provides_reference(&self)->impl Iterator<Item=(ReferenceType, std::borrow::Cow<'_, [u8]>)>{
                    #provides_array
                }
                fn consumes_reference(&self)->impl Iterator<Item=(ReferenceType, std::borrow::Cow<'_, [u8]>)>{
                    #consumes_array
                }

            }
        }
    }

    fn create_deserialize_builder_for_status(&self) -> Item {
        Self::generate_deserialize_for_builder(
            self.struct_ident_builder_status(),
            self.struct_status_type(),
            || self.read_only_fields_iterator(),
        )
    }
    fn create_deserialize_builder_for_monitor(&self) -> Item {
        Self::generate_deserialize_for_builder(
            self.struct_ident_builder_monitor(),
            self.struct_monitor_type(),
            || self.monitor_fields_iterator(),
        )
    }

    fn generate_deserialize_builder_for_id_combined(&self, id_field: &Field) -> Item {
        let builder_type = self.builder_tuples_for_id_combined(id_field);
        let data_type = self.data_tuples_for_id_combined(id_field);
        parse_quote! {
            impl resource::DeserializeRosBuilder<#data_type> for #builder_type {
                type Context=();
                fn init(_ctx: &Self::Context)->Self{
                    Self::default()
                }
                fn append_field(&mut self, key: &[u8], value: Option<&[u8]>) -> resource::AppendFieldResult {
                    match (self.0.append_field(key, value),self.1.append_field(key, value)) {
                       (resource::AppendFieldResult::InvalidValue(v),_)|(_,resource::AppendFieldResult::InvalidValue(v))=>resource::AppendFieldResult::InvalidValue(v),
                       (resource::AppendFieldResult::Appended,_)|(_,resource::AppendFieldResult::Appended)=>resource::AppendFieldResult::Appended,
                        _ => resource::AppendFieldResult::UnknownField,
                    }
                }
                fn build(self)->Result<#data_type,&'static [u8]>{
                    Ok((self.0.build()?, self.1.build()?))
                }
            }
        }
    }

    fn generate_ros_resource_for_id(&self, id_field: &Field) -> Item {
        let read_only_id = id_field.is_read_only;
        self.generate_ros_resource(
            self.id_struct_type(id_field),
            self.id_struct_ident(id_field),
            self.generate_path(),
            |field| {
                let ident = field.generate_field_name();
                if read_only_id {
                    if field == id_field {
                        // the key is a field of its own beside `data`
                        Some(parse_quote!(&self.#ident))
                    } else {
                        if field.is_read_only {
                            None
                        } else {
                            Some(parse_quote!(&self.data.#ident))
                        }
                    }
                } else {
                    if field.is_read_only {
                        None
                    } else {
                        Some(parse_quote!(&self.0.#ident))
                    }
                }
            },
        )
    }

    fn generate_ros_for_id_combined(&self, id_field: &Field) -> Item {
        let read_only_id = id_field.is_read_only;
        let data_type = self.data_tuples_for_id_combined(id_field);
        self.generate_ros_resource(
            data_type,
            self.id_struct_ident_combined(id_field),
            self.generate_path(),
            |field| {
                let ident = field.generate_field_name();
                if field.is_read_only {
                    Some(parse_quote!(&self.1.#ident))
                } else {
                    if read_only_id {
                        Some(parse_quote!(&self.0.data.#ident))
                    } else {
                        Some(parse_quote!(&self.0.0.#ident))
                    }
                }
            },
        )
    }

    fn generate_combined_builder_struct(&self) -> Item {
        let struct_name = self.struct_builder();
        let cfg_type = self.struct_ident_cfg_builder();
        let status_type = self.struct_ident_builder_status();
        parse_quote! {
            #[derive(Debug, Clone, PartialEq, Default)]
            pub struct #struct_name{
                pub cfg: #cfg_type,
                pub status: #status_type,
            }
        }
    }
    fn generate_combined_deserialize_builder(&self) -> Item {
        let builder_name = self.struct_builder();
        let struct_name = self.struct_type();
        parse_quote! {
            impl resource::DeserializeRosBuilder<#struct_name> for #builder_name {
                type Context=();
                fn init(_ctx: &Self::Context)->Self{
                    Self::default()
                }
                fn append_field(&mut self, key: &[u8], value: Option<&[u8]>) -> resource::AppendFieldResult {
                    match (self.cfg.append_field(key, value),self.status.append_field(key, value)) {
                       (resource::AppendFieldResult::InvalidValue(v),_)|(_,resource::AppendFieldResult::InvalidValue(v))=>resource::AppendFieldResult::InvalidValue(v),
                       (resource::AppendFieldResult::Appended,_)|(_,resource::AppendFieldResult::Appended)=>resource::AppendFieldResult::Appended,
                        _ => resource::AppendFieldResult::UnknownField,
                    }
                }
                fn build(self)->Result<#struct_name,&'static [u8]>{
                    Ok(#struct_name{cfg: self.cfg.build()?, status:self.status.build()?,})
                }
            }
        }
    }

    fn create_id_enum_entry(&self, id_field: &Field) -> RosTypeEntry {
        RosTypeEntry {
            type_name: self.id_struct_ident(id_field),
            field_name: self.id_struct_ident_field(id_field),
            builder: self.id_struct_builder_ident(id_field),
            data: self.id_struct_type(id_field),
            can_update: true,
            can_add: false,
            is_single: false,
        }
    }

    fn create_id_enum_entry_combined(&self, id_field: &Field) -> RosTypeEntry {
        RosTypeEntry {
            type_name: self.id_struct_ident_combined(id_field),
            field_name: self.id_struct_ident_combined_field(id_field),
            builder: self.builder_tuples_for_id_combined(id_field),
            data: self.data_tuples_for_id_combined(id_field),
            can_update: false,
            can_add: false,
            is_single: false,
        }
    }

    fn id_struct_ident_combined(&self, id_field: &Field) -> Ident {
        let struct_name = self.struct_name();
        crate::name2ident(&format!("{struct_name}By_{}WithState", id_field.name))
    }
    fn id_struct_ident_combined_field(&self, id_field: &Field) -> Ident {
        let struct_name = self.struct_name();
        crate::name2field_ident(&format!("{struct_name}By_{}WithState", id_field.name))
    }

    fn generate_has_reference_for_cfg_struct(&self) -> Item {
        Self::generate_has_reference(
            self.struct_type_cfg(),
            self.update_reference_fn(|f| !f.is_read_only),
        )
    }

    fn create_combined_single_impl(&self) -> Item {
        let struct_ident = self.struct_type();
        parse_quote! {
            impl resource::SingleResource for #struct_ident {}
        }
    }
    fn create_state_single_impl(&self) -> Item {
        let struct_ident = self.struct_status_type();
        parse_quote! {
            impl resource::SingleResource for #struct_ident {}
        }
    }
}

fn name2type(name: &str) -> Type {
    ident2type(crate::name2ident(name))
}

fn ident2type(ident: Ident) -> Type {
    parse_quote!(#ident)
}

#[derive(Serialize, Deserialize, Debug, Clone, Eq, PartialEq, Default)]
pub struct Field {
    pub name: Box<str>,
    pub field_type: Option<Box<str>>,
    pub inline_enum: Option<Box<[Box<str>]>>,
    pub is_key: bool,
    pub has_auto: bool,
    pub is_set: bool,
    pub is_range_dot: bool,
    pub is_range_dash: bool,
    pub is_optional: bool,
    pub is_read_only: bool,
    pub is_multiple: bool,
    /// a `mu` field whose order counts (`dns-server`: the first is asked first)
    pub is_ordered: bool,
    pub is_hex: bool,
    pub reference: Reference,
    pub has_none: bool,
    pub has_unlimited: bool,
    pub has_disabled: bool,
    pub has_never: bool,
    pub is_rxtx_pair: bool,
    pub is_stats_pair: bool,
    pub keep_if_none: bool,
    pub unset_if_none: bool,
    /// `o; mu` only: a reported `field=""` is an empty set, not `None` (absent); RouterOS tells
    /// the two apart (an interface template's `networks=""` matches no network)
    pub empty_is_value: bool,
    /// no two entries of the table may hold the same value (`vni`): entries are also paired by
    /// it, and a mutation claiming a value runs after the one freeing it
    pub is_unique: bool,
    /// the entry this reference names must not be removed while it is set: RouterOS refuses it
    /// (a radio's `datapath`) or removes this entry with it (a vtep's `interface`); the removal
    /// runs after the mutation that drops the reference
    pub blocks_removal: bool,
    /// RouterOS takes it in an `add` but doesn't act on it: it goes in a `set` of the new
    /// entry right after (`ResourceMutationOperation::AddThenSet`); only in a table with a key
    pub after_add: bool,
    /// a secret (a key, a passphrase, a password): only those allowed to see it get its value
    /// (`crate::model::is_secret`, the generator's masked copy of a script)
    pub is_secret: bool,
    pub default: Option<Box<str>>,
    pub monitor: MonitorVariant,
}
#[derive(Default, Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub enum MonitorVariant {
    #[default]
    No,
    Enabled,
    Exclusive,
}

impl Field {
    fn parse_field_line(line: &str) -> Option<Field> {
        if let Some((name, definition)) = line.split_once(':') {
            let mut field = Field {
                name: name.into(),
                ..Field::default()
            };
            for comp in definition.split(';').map(str::trim) {
                if let Some((key, value)) = comp.split_once('=') {
                    let value = value.trim();
                    match key.trim() {
                        "enum" => {
                            field.inline_enum =
                                Some(value.split(',').map(|s| s.trim().into()).collect())
                        }

                        "ref" => {
                            if let Some(name) = value.strip_prefix(">") {
                                field.reference = Reference::RefereesTo(name.trim().into());
                            } else {
                                field.reference = Reference::IsReference(value.into());
                            }
                        }
                        "default" => field.default = Some(value.trim().into()),
                        _ => panic!("Invalid field definition: {definition}"),
                    }
                } else {
                    match comp {
                        "" => {}
                        "id" => field.is_key = true,
                        "ro" => field.is_read_only = true,
                        "auto" => field.has_auto = true,
                        "mu" => field.is_multiple = true,
                        "ordered" => field.is_ordered = true,
                        "range" => field.is_range_dash = true,
                        "range-dot" => field.is_range_dot = true,
                        "o" => field.is_optional = true,
                        "hex" => field.is_hex = true,
                        "none" => field.has_none = true,
                        "unlimited" => field.has_unlimited = true,
                        "never" => field.has_never = true,
                        "rxtxpair" => field.is_rxtx_pair = true,
                        "statspair" => field.is_stats_pair = true,
                        "disabled" => field.has_disabled = true,
                        "k" => field.keep_if_none = true,
                        "unset" => field.unset_if_none = true,
                        "empty" => field.empty_is_value = true,
                        "unique" => field.is_unique = true,
                        "blocks-removal" => field.blocks_removal = true,
                        "after-add" => field.after_add = true,
                        "secret" => field.is_secret = true,
                        "monitor" => field.monitor = MonitorVariant::Enabled,
                        "monitor-only" => field.monitor = MonitorVariant::Exclusive,
                        name => {
                            field.field_type = Some(name.trim())
                                .filter(|t| !t.is_empty())
                                .map(|t| t.into())
                        }
                    }
                }
            }
            Some(field)
        } else {
            Some(line.trim())
                .filter(|s| !s.is_empty())
                .map(|name| Field {
                    name: name.into(),
                    ..Field::default()
                })
        }
    }

    fn write_field_line<W: std::fmt::Write>(&self, writer: &mut W) -> std::fmt::Result {
        write!(writer, "{}: ", self.name)?;
        if self.is_key {
            write!(writer, "id; ")?;
        }
        if self.is_read_only {
            write!(writer, "ro; ")?;
        }
        if self.is_multiple {
            write!(writer, "mu; ")?;
        }
        if self.is_ordered {
            write!(writer, "ordered; ")?;
        }
        if self.is_range_dash {
            write!(writer, "range; ")?;
        }
        if self.is_range_dot {
            write!(writer, "range-dot; ")?;
        }
        if self.is_optional {
            write!(writer, "o; ")?;
        }
        if self.is_hex {
            write!(writer, "hex; ")?;
        }
        if self.has_none {
            write!(writer, "none; ")?;
        }
        if self.has_unlimited {
            write!(writer, "unlimited; ")?;
        }
        if self.has_never {
            write!(writer, "never; ")?;
        }
        if self.is_rxtx_pair {
            write!(writer, "rxtxpair; ")?;
        }
        if self.is_stats_pair {
            write!(writer, "statspair; ")?;
        }
        if self.has_disabled {
            write!(writer, "disabled; ")?;
        }
        if self.keep_if_none {
            write!(writer, "k; ")?;
        }
        if self.unset_if_none {
            write!(writer, "unset; ")?;
        }
        if self.empty_is_value {
            write!(writer, "empty; ")?;
        }
        if self.is_unique {
            write!(writer, "unique; ")?;
        }
        if self.blocks_removal {
            write!(writer, "blocks-removal; ")?;
        }
        if self.after_add {
            write!(writer, "after-add; ")?;
        }
        if self.is_secret {
            write!(writer, "secret; ")?;
        }
        if self.has_auto {
            write!(writer, "auto; ")?;
        }
        match self.monitor {
            MonitorVariant::No => {}
            MonitorVariant::Enabled => write!(writer, "monitor; ")?,
            MonitorVariant::Exclusive => write!(writer, "monitor-only; ")?,
        }
        if let Some(default) = &self.default {
            write!(writer, "default={default}; ")?;
        }
        match &self.reference {
            Reference::None => {}
            Reference::IsReference(target) => {
                write!(writer, "ref={}; ", target)?;
            }
            Reference::RefereesTo(target) => {
                write!(writer, "ref=>{}; ", target)?;
            }
        }
        if let Some(enum_values) = &self.inline_enum {
            write!(writer, "enum= ")?;
            for (idx, value) in enum_values.iter().enumerate() {
                if idx > 0 {
                    write!(writer, ", {}", value)?;
                } else {
                    write!(writer, "{}", value)?;
                }
            }
            write!(writer, "; ")?;
        }
        if let Some(field_type) = &self.field_type {
            write!(writer, "{}", field_type)?;
        }
        writer.write_char('\n')?;
        Ok(())
    }

    fn compare_and_set_snippet(&self, sub_field: &Option<Ident>) -> Expr {
        let field_name = self.generate_field_name();
        let attribute_name = self.attribute_name();
        let keep_if_none = self.is_optional && self.keep_if_none;
        let field_ref: ExprField = if let Some(field) = sub_field {
            parse_quote!(before.#field.#field_name)
        } else {
            parse_quote!(before.#field_name)
        };
        let cmp: Expr = if keep_if_none {
            parse_quote!(self.#field_name == #field_ref || self.#field_name.is_none())
        } else {
            parse_quote!(self.#field_name == #field_ref)
        };
        // a field that `field=""` doesn't clear (a reference: `datapath=""` is ignored,
        // `datapath.bridge=""` refused as ambiguous) is cleared by `!field`
        let value: Expr = if self.is_optional && self.unset_if_none {
            let unset_name = Literal::byte_string(format!("!{}", self.name).as_bytes());
            parse_quote! {
                if self.#field_name.is_none() {
                    value::KeyValuePair {
                        key: #unset_name,
                        value: std::borrow::Cow::Borrowed(b""),
                    }
                } else {
                    value::KeyValuePair {
                        key: #attribute_name,
                        value: value::RosValue::encode_ros(&self.#field_name),
                    }
                }
            }
        } else {
            parse_quote! {
                value::KeyValuePair {
                    key: #attribute_name,
                    value: value::RosValue::encode_ros(&self.#field_name),
                }
            }
        };
        let compare_and_set_snippet = parse_quote! {
           if #cmp {
                None
            } else {
                Some(#value)
            }
        };
        compare_and_set_snippet
    }

    pub fn generate_struct_field_type(&self, enum_field_type: Option<Type>) -> Type {
        let field_type = self.generate_base_field_type(enum_field_type);
        let field_type = if self.is_range_dash {
            parse_quote!(value::PossibleRangeDash<#field_type>)
        } else {
            field_type
        };
        let field_type = if self.is_range_dot {
            parse_quote!(value::PossibleRangeDot<#field_type>)
        } else {
            field_type
        };
        let field_type = if self.is_multiple && self.is_ordered {
            assert!(
                matches!(self.reference, Reference::None),
                "{}: an ordered reference can't be renamed",
                self.name
            );
            parse_quote!(Box<[#field_type]>)
        } else if self.is_multiple {
            parse_quote!(std::collections::BTreeSet<#field_type>)
        } else {
            field_type
        };
        if self.is_optional {
            parse_quote!(Option<#field_type>)
        } else {
            field_type
        }
    }
    pub fn generate_builder_type(&self, enum_field_type: Option<Type>) -> Type {
        let field_type = self.generate_struct_field_type(enum_field_type);
        if self.is_optional || self.is_multiple {
            field_type
        } else {
            parse_quote!(Option<#field_type>)
        }
        /*let field_type = self.generate_base_field_type(enum_field_type);
        let field_type = if self.is_range {
            parse_quote!(value::PossibleRange<#field_type>)
        } else {
            field_type
        };
        if self.is_multiple {
            parse_quote!(std::collections::BTreeSet<#field_type>)
        } else {
            parse_quote!(Option<#field_type>)
        }*/
    }

    fn generate_base_field_type(&self, enum_field_type: Option<Type>) -> Type {
        let field_type = self
            .field_type
            .as_ref()
            .map(|field_type| {
                let ident = Ident::new(field_type, Span::mixed_site());
                let mut segments: Punctuated<PathSegment, Token![::]> = Default::default();
                segments.push(PathSegment::from(ident));
                Type::Path(TypePath {
                    attrs: vec![],
                    qself: None,
                    path: Path {
                        leading_colon: None,
                        segments,
                    },
                })
            })
            .or(enum_field_type)
            .unwrap_or(parse_quote!(ascii::AsciiString));
        let field_type = if self.is_hex {
            parse_quote!(value::Hex<#field_type>)
        } else {
            field_type
        };

        let field_type = if self.has_auto {
            parse_quote!(value::Auto<#field_type>)
        } else {
            field_type
        };
        let field_type = if self.has_unlimited {
            parse_quote!(value::HasUnlimited<#field_type>)
        } else {
            field_type
        };
        let field_type = if self.has_none {
            parse_quote!(value::HasNone<#field_type>)
        } else {
            field_type
        };
        let field_type = if self.has_disabled {
            parse_quote!(value::HasDisabled<#field_type>)
        } else {
            field_type
        };
        let field_type = if self.has_never {
            parse_quote!(value::HasNever<#field_type>)
        } else {
            field_type
        };
        let field_type = if self.is_rxtx_pair {
            parse_quote!(value::RxTxPair<#field_type>)
        } else {
            field_type
        };
        if self.is_stats_pair {
            parse_quote!(value::StatsPair<#field_type>)
        } else {
            field_type
        }
    }

    fn attribute_name(&self) -> Literal {
        Literal::byte_string(self.name.as_bytes())
    }

    pub fn generate_field_name(&self) -> Ident {
        let field_name = crate::snake_field_name(self.name.as_ref());

        let field_name = if crate::KEYWORDS.contains(field_name.as_str())
            || field_name
                .chars()
                .next()
                .map(|ch| ch.is_numeric())
                .unwrap_or(true)
        {
            format!("_{field_name}")
        } else {
            field_name
        };
        Ident::new(&field_name, Span::mixed_site())
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Eq, PartialEq, Default)]
pub struct EnumDescriptions(pub BTreeMap<Box<str>, Box<[Box<str>]>>);

#[derive(Serialize, Deserialize, Debug, Clone, Eq, PartialEq, Default)]
pub enum Reference {
    #[default]
    None,
    IsReference(Box<str>),
    RefereesTo(Box<str>),
}

fn parse_path(name: &str) -> Box<[Box<str>]> {
    let path: Box<[Box<str>]> = name
        .trim()
        .split('/')
        .map(|s| s.to_string().into_boxed_str())
        .collect();
    path
}

/// The place a field accessor `&self.x` borrows, as the receiver of a method call: `self.x.iter()`
/// rather than `(&self.x).iter()`, which clippy calls a needless borrow. Anything else stays as
/// it is, in parentheses.
fn receiver(field_access: &Expr) -> Expr {
    match field_access {
        Expr::Reference(reference) if reference.mutability.is_none() => (*reference.expr).clone(),
        other => parse_quote!((#other)),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_entity_parser() {
        let data = include_str!("../../ros_model/system.txt");
        let lines = data.lines();
        let collected_entities = Entity::parse_lines(lines);
        println!("{:#?}", collected_entities);
    }
}
