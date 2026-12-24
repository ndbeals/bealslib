//! The crate's own layouts: a column of sections, and the list or tabs of them around it.

mod collapsible;
mod drill_down;
mod tabs;

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{
    ActiveTheme, Side, Sizable, h_flex, h_resizable, resizable_panel, v_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    Styled, Window, container_query, div, px,
};

pub(super) use self::collapsible::{problem_icon, spoken};
use super::filter::Found;
use super::row::{extra_row, next_row};
use super::view::{find, top_index};
use super::{Depth, Layout, Page, Section, SettingsView};

impl SettingsView {
    /// The sections that are on the page now, in the order they are drawn, each without those inside it.
    pub(super) fn on_page<'a>(&self, sections: &'a [Section]) -> Vec<&'a Section> {
        let depth = match self.options().layout {
            Layout::Pages { depth } => depth,
            Layout::Tabs => Depth::Section,
            Layout::Collapsible { .. } => {
                let mut all = Vec::new();
                for top in sections {
                    match self.is_open(&top.id) {
                        true => all.extend(flat(std::slice::from_ref(top))),
                        false => all.push(top),
                    }
                }
                return all;
            }
            Layout::DrillDown => return find(sections, &self.at).into_iter().collect(),
            Layout::Scroll | Layout::Custom(_) => return flat(sections),
        };
        let top = top_index(sections, &self.at).unwrap_or_default();
        let Some(top) = sections.get(top) else {
            return Vec::new();
        };
        match depth {
            Depth::Section => flat(std::slice::from_ref(top)),
            Depth::Subsection => vec![find(sections, &self.at).unwrap_or(top)],
        }
    }

    /// The sections that are on the page, in one column that scrolls, with the list and the app's pane beside it.
    pub(super) fn column(
        &mut self,
        sections: Rc<Vec<Section>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if matches!(self.options().layout, Layout::DrillDown) {
            return self.drill_down(&sections, window, cx);
        }
        self.mark(&sections);
        let shown = self.on_page(&sections);
        let page = self.page(sections.clone(), cx);
        let last = shown.len().saturating_sub(1);
        let width = page.options.content_width;
        let folds = matches!(page.options.layout, Layout::Collapsible { .. });
        let mut children = Vec::new();
        let mut is_after_closed = false;
        for (index, section) in shown.into_iter().enumerate() {
            let folds = folds && sections.iter().any(|top| top.id == section.id);
            let is_open = !folds || self.is_open(&section.id);
            let section = match folds {
                true => collapsible::section(&page, section, is_open, window, cx),
                false => page.section(section, false, window, cx),
            };
            let section = div().w_full().max_w(width).mx_auto().child(section);
            let child = div().w_full().px_6().child(section);
            let child = match std::mem::replace(&mut is_after_closed, !is_open) {
                true => child.pt_2(),
                false => child.pt_6(),
            };
            // Room under the last one, so that it can come to the top as well.
            let needs_room = index == last && index > 0 && is_open;
            let child = child.when(needs_room, |child| child.min_h_full());
            children.push(child.flex_none());
        }
        let column = scrolled(&page, children, window, cx);
        let content = with_pane(&page, None, column, window, cx);
        match page.options.layout {
            Layout::Tabs => tabs::above(&page, &self.tabs, content, cx),
            Layout::Collapsible { .. } => content,
            _ => beside_nav(&page, content, window, cx),
        }
    }

    /// Makes the section at the top of the page the current one.
    fn mark(&mut self, sections: &[Section]) {
        if matches!(
            self.options().layout,
            Layout::Pages {
                depth: Depth::Subsection
            }
        ) {
            // One with nothing of its own opens its first. If that is for a search or a switch, the user gets back
            // afterwards.
            let narrowed = self.is_narrowed();
            while let Some(section) = find(sections, &self.at)
                && section.groups.is_empty()
                && !self.has_rows(section)
                && let Some(first) = section.sections.first()
            {
                if narrowed {
                    self.remember();
                }
                self.at.clone_from(&first.id);
            }
            return;
        }
        // There it is the one that was opened last.
        if matches!(self.options().layout, Layout::Collapsible { .. }) {
            return;
        }
        // Asked for in any case: reading the offset is what draws the view again when it is scrolled.
        let offset = self.scroll.offset();
        if std::mem::take(&mut self.jumped) {
            return;
        }
        let shown = self.on_page(sections);
        let tops: Option<Vec<f32>> = (0..shown.len())
            .map(|index| Some(self.scroll.bounds_for_item(index)?.top().as_f32()))
            .collect();
        if let Some(tops) = tops.filter(|tops| !tops.is_empty()) {
            let top = self.scroll.bounds().top() - offset.y;
            let at = &shown[marked(&tops, top.as_f32())].id;
            if *at != self.at {
                self.at = at.clone();
                self.scrolled_away();
            }
        }
    }
}

impl SettingsView {
    /// What the search finds, in one list. Above each is where it is: a click ends the search and goes there.
    pub(super) fn list(
        &mut self,
        sections: Rc<Vec<Section>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.jumped = false;
        let page = self.page(sections.clone(), cx);
        let mut children = Vec::new();
        for Found { titles, item } in &*self.results {
            let path = self.target(item, cx);
            let place = Button::new(ElementId::Name(format!("place:{}", item.path).into()))
                .label(titles.join(" › "))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.set_query("", window, cx);
                    view.show(&path, window, cx);
                }));
            children.push((place, page.row(item, window, cx)));
        }
        for section in flat(&sections) {
            for row in page.rows(section) {
                let (id, row_id) = (section.id.clone(), row.id);
                let place = Button::new(ElementId::Name(
                    format!("place:row:{}:{}", section.id, row.id).into(),
                ))
                .label(section.title.clone())
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.set_query("", window, cx);
                    view.go_to(&id, window, cx);
                    // In a list still: to the row, not to where its section starts.
                    view.scroll_in_list(|at, row| at == id && row == Some(row_id));
                }));
                children.push((place, extra_row(&row, &page.controls, window, cx)));
            }
        }
        let width = page.options.content_width;
        let muted = cx.theme().muted_foreground;
        let mut is_after_row = false;
        let children = children.into_iter().map(|(place, setting)| {
            let is_first = !is_after_row;
            // Its text is in line with the row.
            let place = place.ghost().xsmall().ml_neg_1().text_color(muted);
            let row = v_flex().w_full().pt_2().child(h_flex().child(place));
            let row = next_row(row.child(setting).into_any_element(), &mut is_after_row, cx);
            let row = div().w_full().max_w(width).mx_auto().child(row);
            let child = div().w_full().flex_none().px_6().child(row);
            child.when(is_first, |child| child.pt_4())
        });
        let children: Vec<_> = children.collect();
        scrolled(&page, children, window, cx).into_any_element()
    }
}

/// The part of the page that scrolls.
fn scrolled(
    page: &Page,
    children: impl IntoIterator<Item = Div>,
    #[cfg_attr(not(feature = "widgets"), expect(unused))] window: &mut Window,
    #[cfg_attr(not(feature = "widgets"), expect(unused))] cx: &mut App,
) -> Div {
    let scroll = page.scroll_handle();
    let area = v_flex().id("settings:page").size_full().children(children);
    #[cfg(feature = "widgets")]
    let area = beals_widgets::with_middle_scroll(area, scroll, window, cx);
    #[cfg(not(feature = "widgets"))]
    let area = {
        use gpui_kit::StatefulInteractiveElement;
        area.overflow_y_scroll().track_scroll(scroll)
    };
    div()
        .relative()
        .size_full()
        .child(area)
        .vertical_scrollbar(scroll)
}

/// The column with the app's pane for the current section, if it has one. `above` stays in place over the column.
fn with_pane(
    page: &Page,
    above: Option<AnyElement>,
    column: Div,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let pane = page.current().and_then(|at| page.beside(at, window, cx));
    let column = div().flex_1().min_h_0().w_full().child(column);
    let all = v_flex().size_full();
    let Some(pane) = pane else {
        return all.children(above).child(column).into_any_element();
    };
    let width = page.options.content_width;
    container_query(move |size, _, cx| {
        let around = div().flex_none().p_6().border_color(cx.theme().border);
        if size.width < px(900.) {
            let pane = div().w_full().max_w(width).mx_auto().child(pane);
            let pane = around.w_full().border_b_1().child(pane);
            all.children(above).child(pane).child(column)
        } else {
            let column = v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .children(above)
                .child(column);
            let pane = around.h_full().border_l_1().child(pane);
            h_flex().size_full().child(column).child(pane)
        }
    })
    .into_any_element()
}

/// The content with the list of sections beside it. The user can drag its width.
fn beside_nav(page: &Page, content: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
    let nav = resizable_panel()
        .size(px(220.))
        .size_range(px(160.)..px(360.))
        .fixed()
        // The handle beside it draws the line.
        .child(page.bare_nav(window, cx));
    let content = resizable_panel().child(content);
    let panes = h_resizable("settings:panes");
    let panes = match page.options.sidebar {
        Side::Left => panes.child(nav).child(content),
        Side::Right => panes.child(content).child(nav),
    };
    panes.into_any_element()
}

/// Every section, each before those inside it.
pub(super) fn flat(sections: &[Section]) -> Vec<&Section> {
    let mut all = Vec::new();
    for section in sections {
        all.push(section);
        all.extend(flat(&section.sections));
    }
    all
}

/// The last one that starts at the top of the view or above it.
fn marked(tops: &[f32], view_top: f32) -> usize {
    // Scrolling to one can miss it by a fraction of a pixel.
    let above = tops.iter().rposition(|top| *top <= view_top + 1.);
    above.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::marked;

    #[test]
    fn the_section_at_the_top_is_marked() {
        let tops = [0., 100., 300.];
        assert_eq!(marked(&tops, 0.), 0);
        assert_eq!(marked(&tops, 98.), 0);
        assert_eq!(marked(&tops, 99.5), 1);
        assert_eq!(marked(&tops, 250.), 1);
        assert_eq!(marked(&tops, 900.), 2);
        assert_eq!(marked(&[40.], 0.), 0);
    }
}
