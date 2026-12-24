//! Looks shared by several screens.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Div, div, px};

use crate::theme;

/// The one thing a screen is for.
pub fn main_button(id: &'static str) -> Button {
    Button::new(id)
        .primary()
        .large()
        .h(px(44.))
        .px_5()
        .font_semibold()
}

/// What else a screen offers, next to its main button.
pub fn other_button(id: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .large()
        .h(px(44.))
        .px_4()
        .font_medium()
        .border_1()
        .border_color(theme::LINE_STRONG)
}

/// An amber box for what went wrong or is missing.
pub fn warning_box() -> Div {
    h_flex()
        .items_start()
        .gap_3()
        .px(px(14.))
        .py_2()
        .rounded(px(12.))
        .border_1()
        .border_color(theme::WARNING_LINE)
        .bg(theme::WARNING_PANEL)
        .text_sm()
        .text_color(theme::TEXT_SOFT)
        .child(
            div().flex_none().pt(px(2.)).child(
                Icon::new(IconName::TriangleAlert)
                    .small()
                    .text_color(theme::WARNING),
            ),
        )
}

/// A bordered box for the rows of a setting.
pub fn panel() -> Div {
    v_flex()
        .rounded(px(12.))
        .border_1()
        .border_color(theme::LINE)
        .bg(theme::CARD)
}
