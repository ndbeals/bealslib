//! What the derive's map, list and choice options use. Not part of the API.

use crate::file_type::unknown_key;
use crate::{Node, NodeKind, ReadCx, Seg, Shape, Values, VariantMatch};

/// The derive's `fixed`, `edit_variants`, `match_by`, `missing_is_default`, `order`, `exactly_one`, `all_keys` and `ignore_case`:
/// a field's values with these set in its own copy of their shape. Reading checks `exactly_one` and
/// `all_keys`, and takes a choice in any ASCII case with `ignore_case`. Not part of the API.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one bool per derive attribute, built field by field by the derive"
)]
pub struct Tuned<V> {
    /// The type and field, for the message when an option doesn't fit.
    pub field: &'static str,
    pub values: V,
    pub fixed: bool,
    pub variants: Option<VariantMatch>,
    pub missing_is_default: bool,
    pub order: Option<fn(&str) -> Option<u64>>,
    pub exactly_one: bool,
    pub all_keys: Option<fn() -> Vec<String>>,
    pub ignore_case: bool,
}

impl<T, C, V: Values<T, C>> Values<T, C> for Tuned<V> {
    /// Panics, naming the field and the option, if an option doesn't fit the shape: the field's
    /// type is wrong for it.
    fn shape(&self) -> Shape {
        let mut shape = match self.values.shape() {
            Shape::Named(_, make) => make(),
            shape => shape,
        };
        let found = match &shape {
            Shape::List { .. } => "a list",
            Shape::Map { .. } => "a map",
            Shape::Choice { .. } => "a choice",
            _ => "something else",
        };
        let options = [
            ("fixed", self.fixed, "a list"),
            (
                "edit_variants` or `match_by",
                self.variants.is_some(),
                "a list",
            ),
            ("missing_is_default", self.missing_is_default, "a map"),
            ("order", self.order.is_some(), "a map"),
            ("exactly_one", self.exactly_one, "a map"),
            ("all_keys", self.all_keys.is_some(), "a map"),
            ("ignore_case", self.ignore_case, "a choice"),
        ];
        for (name, set, fits) in options {
            assert!(
                !set || fits == found,
                "{}: `{name}` is for {fits}, but this field's shape is {found}",
                self.field
            );
        }
        match &mut shape {
            Shape::List {
                fixed, variants, ..
            } => {
                *fixed |= self.fixed;
                *variants = self.variants.or(*variants);
            }
            Shape::Map { options, .. } => {
                options.missing_is_default |= self.missing_is_default;
                options.order = self.order.or(options.order);
                options.exactly_one |= self.exactly_one;
                options.all_keys = self.all_keys.or(options.all_keys);
            }
            Shape::Choice { ignore_case, .. } => *ignore_case |= self.ignore_case,
            _ => {}
        }
        shape
    }

    fn read(&self, node: &Node, cx: &mut ReadCx) -> Option<T> {
        let canonical;
        let mut node = node;
        if self.ignore_case
            && let NodeKind::Str(text) = &node.kind
            && let Shape::Choice { choices, .. } = self.shape()
            && !choices.iter().any(|(name, _)| name == text)
            && let Some((name, _)) = choices
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(text))
        {
            let kind = NodeKind::Str((*name).to_owned());
            canonical = Node {
                span: node.span.clone(),
                kind,
            };
            node = &canonical;
        }
        let listed = self.all_listed(node, cx);
        let value = self.values.read(node, cx).filter(|_| listed)?;
        if self.exactly_one
            && let NodeKind::Table(entries) = &node.kind
            && entries.len() != 1
        {
            cx.error(&node.span, crate::file_type::NOT_EXACTLY_ONE);
            return None;
        }
        Some(value)
    }
}

impl<V> Tuned<V> {
    /// Whether each key of the map is in `all_keys`, after reporting those that aren't. The values'
    /// own reader reports the ones that their own rule refuses.
    fn all_listed<T, C>(&self, node: &Node, cx: &mut ReadCx) -> bool
    where
        V: Values<T, C>,
    {
        let (Some(all), NodeKind::Table(entries)) = (self.all_keys, &node.kind) else {
            return true;
        };
        let (all, shape) = (all(), self.values.shape());
        let mut listed = true;
        for (key, _) in entries {
            if !all.contains(&key.name) && shape.map_value(&key.name).is_some() {
                cx.within(Seg::Key(key.name.clone()), |cx| {
                    cx.error(&key.span, unknown_key(&key.name, &all));
                });
                listed = false;
            }
        }
        listed
    }
}
