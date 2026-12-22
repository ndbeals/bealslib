//! Config values in their file form, without positions.

/// A config value in its file form. Comparing two ignores the order of table keys, but not of
/// list items. A NaN is equal to itself, so a file with one isn't always changed.
#[derive(Clone, Debug)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    /// A date, a time or both, compared by its parts (`1979-05-27T07:32:00Z` is
    /// `1979-05-27 07:32:00Z`), not by the moment it names: the offsets `Z` and `+00:00` differ.
    /// It's written in its RFC 3339 form.
    Datetime(toml_edit::Datetime),
    List(Vec<Value>),
    /// The keys are unique and in Rust field order.
    Table(Vec<(String, Value)>),
}

impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b || (a.is_nan() && b.is_nan()),
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Datetime(a), Value::Datetime(b)) => a == b,
            (Value::List(a), Value::List(b)) => a == b,
            (Value::Table(a), Value::Table(b)) => {
                a.len() == b.len() && a.iter().all(|entry| b.contains(entry))
            }
            _ => false,
        }
    }
}
