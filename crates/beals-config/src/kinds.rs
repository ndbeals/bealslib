//! Field kinds beyond the basic ones, such as [`Secret`].

use crate::{Field, FieldKind, ReadCx, Severity, TableReader, Value};

/// A field that isn't in the file: it always has its default. For a secret that's kept somewhere
/// else. The text says where it goes instead, naming the key in a general form with no real ids,
/// and the file, as in `` `server.password` in secrets.toml ``. A key with the field's name in a
/// file is an error that says so, and not an unknown key. The value is never read, and never in a
/// message.
pub struct Secret(pub &'static str);

impl<T> FieldKind<T> for Secret {
    fn describe(&self, _key: &'static str, _doc: &str, _default: &T, _out: &mut Vec<Field>) {}

    fn write(&self, _key: &'static str, _value: &T, _out: &mut Vec<(String, Value)>) {}

    fn read(
        &self,
        key: &'static str,
        default: T,
        table: &mut TableReader<'_>,
        cx: &mut ReadCx,
    ) -> Option<T> {
        let message = format!(
            "secrets don't go in this file: move this to {} (it isn't used here)",
            self.0
        );
        let found = table.misplaced(key, cx, Severity::Error, &message);
        (!found).then_some(default)
    }
}
