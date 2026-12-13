//! Right-click menus shaped like Windows 11's (an optional row of icon buttons on top, then
//! icon + label + shortcut rows split by thin separators), drawn with the command palette's
//! card, radii and colours so they belong to PeekMD.

use crate::icons::icon_path;
use crate::theme::Theme;
use gpui::{AnyElement, App, ElementId, Pixels, Point, SharedString, Window, anchored, deferred, div, prelude::*, px, svg};
use std::rc::Rc;

pub type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct IconButton {
    pub icon: &'static str,
    pub enabled: bool,
    pub on: Handler,
}

pub enum Entry {
    /// Cut / Copy / Paste / Select all / Delete, as icons in one row
    Icons(Vec<IconButton>),
    Item { icon: &'static str, label: SharedString, hint: SharedString, enabled: bool, on: Handler },
    Separator,
}

pub fn item(icon: &'static str, label: impl Into<SharedString>, hint: impl Into<SharedString>, enabled: bool, on: impl Fn(&mut Window, &mut App) + 'static) -> Entry {
    let hint: SharedString = hint.into();
    Entry::Item { icon, label: label.into(), hint: crate::keys::hint(&hint).into(), enabled, on: Rc::new(on) }
}

pub fn icon_button(icon: &'static str, enabled: bool, on: impl Fn(&mut Window, &mut App) + 'static) -> IconButton {
    IconButton { icon, enabled, on: Rc::new(on) }
}

/// The menu at window position `pos`, kept inside the window. `dismiss` runs after any
/// choice and when the user clicks elsewhere.
pub fn render(id: &'static str, t: &Theme, pos: Point<Pixels>, width: f32, entries: Vec<Entry>, dismiss: Handler) -> AnyElement {
    let mut card = div()
        .id(id)
        .occlude()
        .w(px(width))
        .flex()
        .flex_col()
        .rounded(px(10.))
        .bg(t.card_bg)
        .border_1()
        .border_color(t.tab_border)
        .shadow_lg()
        .p(px(5.))
        .text_size(px(14.))
        .text_color(t.text);
    let d0 = dismiss.clone();
    card = card.on_mouse_down_out(move |_, w, cx| d0(w, cx));
    for (n, e) in entries.into_iter().enumerate() {
        card = match e {
            Entry::Icons(buttons) => {
                let mut row = div().flex().flex_row().justify_between().px(px(2.)).py(px(1.));
                for (k, b) in buttons.into_iter().enumerate() {
                    let d = dismiss.clone();
                    let on = b.on.clone();
                    row = row.child(
                        div()
                            .id(ElementId::NamedInteger("menu-icon".into(), (n * 16 + k) as u64))
                            .w(px(40.))
                            .h(px(36.))
                            .rounded(px(7.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(b.enabled, |el| {
                                el.hover(|s| s.bg(t.chrome_hover)).active(|s| s.bg(t.sel_item_bg)).on_click(move |_, w, cx| {
                                    on(w, cx);
                                    d(w, cx);
                                })
                            })
                            .child(svg().path(icon_path(b.icon)).size(px(17.)).text_color(if b.enabled { t.icon } else { t.text_faint })),
                    );
                }
                card.child(row)
            }
            Entry::Separator => card.child(div().h(px(1.)).mx(px(-5.)).my(px(4.)).bg(t.tab_border)),
            Entry::Item { icon, label, hint, enabled, on } => {
                let d = dismiss.clone();
                card.child(
                    div()
                        .id(ElementId::NamedInteger("menu-item".into(), n as u64))
                        .h(px(34.))
                        .px(px(10.))
                        .rounded(px(7.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.))
                        .when(enabled, |el| {
                            el.hover(|s| s.bg(t.chrome_hover)).active(|s| s.bg(t.sel_item_bg)).on_click(move |_, w, cx| {
                                on(w, cx);
                                d(w, cx);
                            })
                        })
                        .when(!enabled, |el| el.text_color(t.text_faint))
                        .child(svg().path(icon_path(icon)).size(px(16.)).text_color(if enabled { t.icon } else { t.text_faint }))
                        .child(div().flex_1().whitespace_nowrap().overflow_hidden().text_ellipsis().child(label))
                        .when(!hint.is_empty(), |el| el.child(div().text_size(px(12.5)).text_color(t.text_faint).child(hint))),
                )
            }
        };
    }
    deferred(anchored().position(pos).snap_to_window_with_margin(px(8.)).child(card)).with_priority(20).into_any_element()
}
