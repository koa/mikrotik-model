use crate::resource::{Creatable, CreateHandler, ResourceMutation, ResourceMutationOperation};
use crate::value::{KeyValuePair, write_script_string};
use encoding_rs::mem::decode_latin1;
use std::fmt::Write;

#[derive(Debug)]
pub struct Generator<'a, W: Write> {
    target: &'a mut W,
    current_path: Option<&'static [u8]>,
    /// writes [`MASKED`] for the value of every secret field (`crate::model::is_secret`)
    masked: bool,
}

/// What a masked script has for a secret's value: a copy for a log, never run.
pub const MASKED: &str = "<secret>";

impl<'a, W: Write> CreateHandler<()> for &mut Generator<'a, W> {
    fn handle_creatable<T: Creatable>(self, value: &T) {
        Creatable::create(value, self);
    }
}

impl<'a, W: Write> Generator<'a, W> {
    pub fn new(target: &'a mut W) -> Self {
        Self {
            target,
            current_path: None,
            masked: false,
        }
    }
    /// A generator writing [`MASKED`] for the value of every secret field: a copy of the
    /// script for a log, which never runs.
    pub fn masked(target: &'a mut W) -> Self {
        Self {
            masked: true,
            ..Self::new(target)
        }
    }
    pub fn append_mutation(&mut self, mutation: &ResourceMutation) -> std::fmt::Result {
        match &mutation.operation {
            ResourceMutationOperation::RemoveByKey(_) | ResourceMutationOperation::Move { .. } => {}
            _ => {
                if mutation.fields.is_empty() {
                    return Ok(());
                }
            }
        }
        self.enter(mutation.resource)?;
        match &mutation.operation {
            ResourceMutationOperation::Add => {
                write!(self.target, "add ")?;
                self.append_fields(&mutation.fields)?;
                writeln!(self.target)?;
            }
            ResourceMutationOperation::AddThenSet { fields, .. } => {
                write!(self.target, "set [add ")?;
                self.append_fields(&mutation.fields)?;
                write!(self.target, "] ")?;
                self.append_fields(fields)?;
                writeln!(self.target)?;
            }
            ResourceMutationOperation::RemoveByKey(id_key) => {
                self.target.write_str("remove [find ")?;
                self.append_field(id_key)?;
                self.target.write_str(static_only(mutation))?;
                self.target.write_str("]\n")?;
            }
            ResourceMutationOperation::UpdateSingle => {
                self.target.write_str("set ")?;
                self.append_fields(&mutation.fields)?;
                writeln!(self.target)?;
            }
            ResourceMutationOperation::UpdateByKey(id_key) => {
                self.target.write_str("set [ find ")?;
                self.append_field(id_key)?;
                self.target.write_str(static_only(mutation))?;
                self.target.write_str("] ")?;
                self.append_fields(&mutation.fields)?;
                writeln!(self.target)?;
            }
            ResourceMutationOperation::Move {
                entries, before, ..
            } => {
                for entry in entries {
                    self.target.write_str("move [find ")?;
                    self.append_field(entry)?;
                    self.target.write_str(static_only(mutation))?;
                    self.target.write_str("]")?;
                    if let Some(before) = before {
                        write!(self.target, " destination={}", decode_latin1(before))?;
                    }
                    writeln!(self.target)?;
                }
            }
        }
        Ok(())
    }
    /// Removes the entries of `resource` with all of `fields`: the way back of an `add`, whose
    /// entry has no key of its own in the mutation.
    pub fn append_remove_where(
        &mut self,
        resource: &'static [u8],
        fields: &[KeyValuePair],
    ) -> std::fmt::Result {
        if fields.is_empty() {
            return Ok(());
        }
        self.enter(resource)?;
        self.target.write_str("remove [find ")?;
        self.append_fields(fields)?;
        if crate::model::finds_static_only(resource) {
            self.target.write_str("dynamic!=yes")?;
        }
        self.target.write_str("]\n")
    }
    /// A comment line in the table of `resource` (what a script can't do, said where it
    /// would be).
    pub fn append_comment(&mut self, resource: &'static [u8], text: &str) -> std::fmt::Result {
        self.enter(resource)?;
        writeln!(self.target, "# {text}")
    }
    fn enter(&mut self, resource: &'static [u8]) -> std::fmt::Result {
        if Some(resource) != self.current_path {
            writeln!(self.target, "/{}", decode_latin1(resource))?;
            self.current_path = Some(resource);
        }
        Ok(())
    }
    fn append_fields(&mut self, mutation: &[KeyValuePair]) -> std::fmt::Result {
        for kv in mutation {
            self.append_field(kv)?;
            self.target.write_char(' ')?
        }
        Ok(())
    }
    fn append_field(&mut self, kv: &KeyValuePair) -> std::fmt::Result {
        // `!field` clears the field, it has no value
        if kv.key.starts_with(b"!") {
            return write!(self.target, "{}", decode_latin1(kv.key));
        }
        write!(self.target, "{}=", decode_latin1(kv.key))?;
        if self.masked
            && self
                .current_path
                .is_some_and(|path| crate::model::is_secret(path, kv.key))
        {
            return self.target.write_str(MASKED);
        }
        if !kv.value.is_empty()
            && kv.value.iter().copied().all(|ch| {
                ch.is_ascii_alphanumeric() || ch == b'_' || ch == b'-' || ch == b',' || ch == b'*'
            })
        {
            write!(self.target, "{}", decode_latin1(kv.value.as_ref()))?;
        } else {
            write_script_string(self.target, &kv.value)?;
        }
        Ok(())
    }
}

/// What a `[find ...]` adds in a table read without its dynamic entries
/// ([`crate::model::finds_static_only`]): an open connection of `/ip/service` has the name
/// `api` too, and RouterOS refuses a `set` that finds it. `dynamic!=yes`, not `dynamic=no`: an
/// OSPF area has no `dynamic` at all, `dynamic=no` found none and the `set` did nothing
/// (sat-switch 7.23.8, CHR 7.24.5); `!dynamic` is a syntax error in `/ipv6/address`.
fn static_only(mutation: &ResourceMutation) -> &'static str {
    if crate::model::finds_static_only(mutation.resource) {
        " dynamic!=yes"
    } else {
        ""
    }
}

pub fn generate_cfg(target: &mut impl Write, mutations: &[ResourceMutation]) -> std::fmt::Result {
    let mut current_path = None;
    for mutation in mutations {
        if Some(mutation.resource) != current_path {
            writeln!(target, "/{},", decode_latin1(mutation.resource))?;
            current_path = Some(mutation.resource);
        }
        match &mutation.operation {
            ResourceMutationOperation::Add => {
                write!(target, "add ")?;
                append_fields(target, mutation)?;
                writeln!(target)?;
            }
            ResourceMutationOperation::AddThenSet { fields, .. } => {
                write!(target, "set [add ")?;
                append_fields(target, mutation)?;
                write!(target, "] ")?;
                for kv in fields {
                    append_field(target, kv)?;
                    target.write_char(' ')?
                }
                writeln!(target)?;
            }
            ResourceMutationOperation::RemoveByKey(id_key) => {
                target.write_str("remove [find ")?;
                append_field(target, id_key)?;
                target.write_str(static_only(mutation))?;
                target.write_str("]\n")?;
            }
            ResourceMutationOperation::UpdateSingle => {
                target.write_str("set ")?;
                append_fields(target, mutation)?;
                writeln!(target)?;
            }
            ResourceMutationOperation::UpdateByKey(id_key) => {
                target.write_str("set [ find ")?;
                append_field(target, id_key)?;
                target.write_str(static_only(mutation))?;
                target.write_str("] ")?;
                append_fields(target, mutation)?;
                writeln!(target)?;
            }
            ResourceMutationOperation::Move {
                entries, before, ..
            } => {
                for entry in entries {
                    target.write_str("move [find ")?;
                    append_field(target, entry)?;
                    target.write_str(static_only(mutation))?;
                    target.write_str("]")?;
                    if let Some(before) = before {
                        write!(target, " destination={}", decode_latin1(before))?;
                    }
                    writeln!(target)?;
                }
            }
        }
    }
    Ok(())
}

fn append_fields<W: Write>(target: &mut W, mutation: &ResourceMutation) -> std::fmt::Result {
    for kv in &mutation.fields {
        append_field(target, kv)?;
        target.write_char(' ')?
    }
    Ok(())
}

fn append_field(target: &mut impl Write, kv: &KeyValuePair) -> std::fmt::Result {
    write!(target, "{}=", decode_latin1(kv.key))?;
    if !kv.value.is_empty()
        && kv
            .value
            .iter()
            .copied()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == b'_' || ch == b'-' || ch == b',')
    {
        write!(target, "{}", decode_latin1(&kv.value))?;
    } else {
        write_script_string(target, &kv.value)?;
    }
    Ok(())
}

#[cfg(test)]
mod test {
    use super::Generator;
    use crate::value::KeyValuePair;
    use std::borrow::Cow;

    /// The way back of an add finds the entry by all its fields (static only where the table has
    /// dynamic entries), after one header per table;
    /// a comment goes in the table it is about.
    #[test]
    fn removes_where_all_fields_match() {
        let mut script = String::new();
        let mut generator = Generator::new(&mut script);
        let fields = [
            KeyValuePair {
                key: b"interface",
                value: Cow::Borrowed(b"ether1"),
            },
            KeyValuePair {
                key: b"comment",
                value: Cow::Borrowed(b"a b"),
            },
        ];
        generator
            .append_remove_where(b"interface/bridge/port", &fields)
            .unwrap();
        generator
            .append_comment(b"interface/bridge/port", "order not restored")
            .unwrap();
        assert_eq!(
            script,
            "/interface/bridge/port\nremove [find interface=ether1 comment=\"a b\" dynamic!=yes]\n\
             # order not restored\n"
        );
    }

    /// The masked copy has `<secret>` for a secret's value (an OSPF key), every other value as
    /// the script has it; a field of the same name in another table is none.
    #[test]
    fn a_masked_script_hides_the_secrets_only() {
        use crate::resource::{ResourceMutation, ResourceMutationOperation};
        let field = |key: &'static [u8], value: &'static [u8]| KeyValuePair {
            key,
            value: Cow::Borrowed(value),
        };
        let mutation = ResourceMutation {
            resource: b"routing/ospf/interface-template",
            operation: ResourceMutationOperation::Add,
            fields: Box::new([
                field(b"auth", b"sha256"),
                field(b"auth-key", b"0123abcd"),
                field(b"comment", b"a b"),
            ]),
            before: Box::new([]),
            depends: Box::new([]),
            provides: Box::new([]),
            ordering: Default::default(),
        };
        let script = |masked: bool| {
            let mut script = String::new();
            let mut generator = if masked {
                Generator::masked(&mut script)
            } else {
                Generator::new(&mut script)
            };
            generator.append_mutation(&mutation).unwrap();
            script
        };
        assert_eq!(
            script(false),
            "/routing/ospf/interface-template\nadd auth=sha256 auth-key=0123abcd comment=\"a b\" \n"
        );
        assert_eq!(
            script(true),
            "/routing/ospf/interface-template\nadd auth=sha256 auth-key=<secret> comment=\"a b\" \n"
        );
        assert!(crate::model::is_secret(
            b"interface/wifi/security",
            b"passphrase"
        ));
        assert!(!crate::model::is_secret(b"interface/wifi", b"name"));
        assert!(!crate::model::is_secret(
            b"routing/ospf/instance",
            b"auth-key"
        ));
    }
}
