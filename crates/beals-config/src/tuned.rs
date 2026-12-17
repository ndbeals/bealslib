//! What the derive's map, list and choice options use. Not part of the API.

use crate::{Node, NodeKind, ReadCx, Shape, Values};

/// The derive's `fixed`, `missing_is_default`, `order`, `exactly_one` and `ignore_case`: a
/// field's values with these set in its own copy of their shape. Reading checks `exactly_one`,
/// and takes a choice in any ASCII case with `ignore_case`. Not part of the API.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one bool per derive attribute, built field by field by the derive"
)]
pub struct Tuned<V> {
    pub values: V,
    pub fixed: bool,
    pub missing_is_default: bool,
    pub order: Option<fn(&str) -> Option<u64>>,
    pub exactly_one: bool,
    pub ignore_case: bool,
}

impl<T, C, V: Values<T, C>> Values<T, C> for Tuned<V> {
    /// Panics if an option doesn't fit the shape: the field's type is wrong for it.
    fn shape(&self) -> Shape {
        let mut shape = match self.values.shape() {
            Shape::Named(_, make) => make(),
            shape => shape,
        };
        let list = self.fixed;
        let map = self.missing_is_default || self.order.is_some() || self.exactly_one;
        let choice = self.ignore_case;
        let fits = match &mut shape {
            Shape::List { fixed, .. } if !map && !choice => {
                *fixed = true;
                true
            }
            Shape::Map { options, .. } if !list && !choice => {
                options.missing_is_default |= self.missing_is_default;
                options.order = self.order.or(options.order);
                options.exactly_one |= self.exactly_one;
                true
            }
            Shape::Choice { ignore_case, .. } if !list && !map => {
                *ignore_case = true;
                true
            }
            _ => false,
        };
        assert!(
            fits,
            "`fixed` is for a list, `missing_is_default`, `order` and `exactly_one` for a map, \
             and `ignore_case` for a choice"
        );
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
        let value = self.values.read(node, cx)?;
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
