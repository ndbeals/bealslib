//! The tooltip.

use gpui_kit::base::Tooltip as Base;
use gpui_kit::{
    AnyView, App, AppContext, Context, IntoElement, ParentElement, Render, SharedString, Styled,
    Window, div, rems,
};

use crate::style;
use crate::style::Drawn;

struct Tooltip(SharedString);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Away from the pointer, as the kit's is.
        div().child(
            Base::new("tooltip")
                .m(rems(0.75))
                .draw_surface(&style(cx).tooltip)
                .child(self.0.clone()),
        )
    }
}

/// For `.tooltip(tooltip("Remove"))` on any element. Its look is [`Style::tooltip`](crate::Style::tooltip).
pub fn tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tooltip(text.clone())).into()
}
