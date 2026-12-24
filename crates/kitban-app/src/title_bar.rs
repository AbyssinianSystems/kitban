use gpui_kit::component::{StyledExt as _, TitleBar, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Div, div, px};

use crate::{assets, theme};

/// The bar the window is moved by. The library adds the window's buttons, where
/// the system does not draw its own.
pub fn title_bar() -> TitleBar {
    TitleBar::new()
        .h(px(48.))
        .pl_4()
        .bg(theme::BACKGROUND)
        .text_sm()
}

/// "Abyssinian | Kitban", as the brand guide sets a product's name.
pub fn lockup() -> Div {
    h_flex()
        .flex_none()
        .gap(px(10.))
        .text_size(px(15.))
        .child(assets::company_mark())
        .child(
            div()
                .font_semibold()
                .text_color(theme::GOLD)
                .child("Abyssinian"),
        )
        .child(div().w(px(1.)).h(px(16.)).bg(theme::LINE_STRONG))
        .child(div().text_color(theme::TEXT_SOFT).child("Kitban"))
}
