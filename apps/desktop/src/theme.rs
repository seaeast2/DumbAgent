//! A small set of stroke icons and shared metrics for the three panes.
use gpui::{Div, FontWeight, Stateful, Svg, div, prelude::*, px, svg};

pub const CANVAS: u32 = 0x17191e;
pub const RAIL: u32 = 0x121419;
pub const PANEL: u32 = 0x1f2229;
pub const CONTROL: u32 = 0x292d36;
pub const HOVER: u32 = 0x333844;
pub const BORDER: u32 = 0x30343d;
pub const TEXT: u32 = 0xe9edf4;
pub const SUB: u32 = 0xb7becb;
pub const MUTED: u32 = 0x929aaa;
pub const MINT: u32 = 0x80e3cd;
pub const TINT: u32 = 0x1d3838;
pub const BLUE: u32 = 0xaac6ff;
pub const GOLD: u32 = 0xf1c889;
pub const RED: u32 = 0xf7a09a;

thread_local! {
    static LIGHT: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
}

pub fn light() -> bool {
    LIGHT.get()
}
pub fn toggle_light() {
    LIGHT.set(!light());
}

pub fn rgb(color: u32) -> gpui::Rgba {
    gpui::rgb(if light() {
        match color {
            CANVAS => 0xf7f9fc,
            RAIL => 0xecf0f5,
            PANEL => 0xffffff,
            CONTROL => 0xe1e8f2,
            HOVER => 0xcddae9,
            BORDER => 0xc0ccda,
            TEXT => 0x142036,
            SUB => 0x33455c,
            MUTED => 0x536781,
            MINT => 0x00665a,
            TINT => 0xd8f3e9,
            BLUE => 0x184f9f,
            GOLD => 0x835400,
            RED => 0x9b2633,
            0x4a2c32 | 0x412a30 => 0xffe7e4,
            0xaff4e4 => 0x005249,
            0x3c424d => 0xb9c4d2,
            0x858a94 => 0x637389,
            0x324d6a => 0xc2dbff,
            0xa4c4ff => 0x184f9f,
            _ => color,
        }
    } else {
        color
    })
}

pub const MARK: &str = "M4 4h7a8 8 0 0 1 0 16H4M4 8l4 4-4 4M11 15h3";
pub const ADD: &str = "M12 5v14M5 12h14";
pub const FOLDER: &str =
    "M3 6a2 2 0 0 1 2-2h5l3 3h6a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2ZM3 10h18";
pub const REFRESH: &str = "M20 10a8 8 0 1 0-2 7M20 4v6h-6";
pub const CHAT: &str =
    "M4 18V7a3 3 0 0 1 3-3h10a3 3 0 0 1 3 3v8a3 3 0 0 1-3 3H9l-5 3ZM8 9h8M8 13h5";
pub const SLIDERS: &str = "M3 8h4m5 0h9M3 16h9m5 0h4M7 8a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0M12 16a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0";
pub const CODE: &str = "M7 7l-5 5 5 5M17 7l5 5-5 5M14 4l-4 16";
pub const SEARCH: &str = "M4 10.5a6.5 6.5 0 1 0 13 0 6.5 6.5 0 1 0-13 0M15 15l5 5";
pub const TOOL: &str = "M4 4h6v6H4ZM14 4h6v6h-6ZM4 14h6v6H4ZM17 14v6m-3-3h6";
pub const UP: &str = "M12 20V4M5 11l7-7 7 7";
pub const STOP: &str = "M6 6h12v12H6Z";
pub const ATTACH: &str = "M19 11l-8 8a5 5 0 0 1-7-7l9-9a4 4 0 0 1 6 6l-9 9a2 2 0 0 1-3-3l8-8";
pub const CLOSE: &str = "M6 6l12 12M6 18 18 6";
pub const RIGHT: &str = "M9 6l6 6-6 6";
pub const DOWN: &str = "M6 9l6 6 6-6";
pub const COPY: &str = "M9 9h11v11H9ZM5 15H4V4h11v1";
pub const CHECK: &str = "M4 12l5 5L20 6";
pub const HISTORY: &str = "M4 4v6h6M4 10a8 8 0 1 1 2 7M12 7v5l3 2";
pub const PANEL_ICON: &str = "M4 4h16v16H4ZM14 4v16";
pub const CHIP: &str =
    "M5 5h14v14H5ZM9 9h6v6H9ZM9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3";
pub const BRANCH: &str = "M6 4v11M6 18a2 2 0 1 0 .01 0M6 15c0-7 12-1 12-9M18 3a2 2 0 1 0 .01 0";

pub fn icon(path: &str, side: f32, color: u32) -> Svg {
    let source = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d="{path}"/></svg>"#
    );
    svg()
        .data(source.as_bytes())
        .size(px(side))
        .flex_shrink_0()
        .text_color(rgb(color))
}

pub fn row() -> Div {
    div().flex().flex_row().items_center().gap(px(8.))
}

pub fn column() -> Div {
    div().flex().flex_col()
}

pub fn label(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(MUTED))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

fn button_base(id: impl Into<gpui::ElementId>, text: &'static str) -> Stateful<Div> {
    row()
        .id(id)
        .focusable()
        .tab_stop(true)
        .focus_visible(|s| s.border_1().border_color(rgb(BLUE)))
        .justify_center()
        .h(px(32.))
        .px(px(11.))
        .gap(px(6.))
        .rounded(px(8.))
        .flex_shrink_0()
        .text_size(px(13.))
        .text_color(rgb(SUB))
        .cursor_pointer()
        .when(!text.is_empty(), |b| b.child(text))
}

pub fn button(id: impl Into<gpui::ElementId>, text: &'static str) -> Stateful<Div> {
    button_base(id, text).hover(|s| s.bg(rgb(HOVER)).text_color(rgb(TEXT)))
}

pub fn primary(id: &'static str, text: &'static str) -> Stateful<Div> {
    button_base(id, text)
        .bg(rgb(MINT))
        .text_color(rgb(RAIL))
        .font_weight(FontWeight::SEMIBOLD)
        .hover(|s| s.bg(rgb(0xaff4e4)).text_color(rgb(RAIL)))
}

pub fn badge(text: impl Into<gpui::SharedString>, fg: u32, bg: u32) -> Div {
    div()
        .flex_shrink_0()
        .px(px(7.))
        .py(px(2.))
        .rounded(px(5.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(fg))
        .bg(rgb(bg))
        .child(text.into())
}

pub fn ellipsis(value: &str, limit: usize) -> String {
    let mut chars = value.chars();
    let mut s: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        s.push('…');
    }
    s.replace(['\r', '\n'], " ")
}
