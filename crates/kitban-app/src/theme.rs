//! The AbyssinianSystems brand as Kitban's dark theme, the only one so far.

use std::borrow::Cow;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Rgba, px};

pub const BACKGROUND: Rgba = rgb(0x09090b);
/// Cards, panels and fields.
pub const CARD: Rgba = rgb(0x101014);
/// What is hovered or lies above the page, such as menus.
pub const ELEVATED: Rgba = rgb(0x1b1b1d);
/// Saturdays and Sundays on the timeline.
pub const WEEKEND: Rgba = rgb(0x0d0d10);
pub const LINE: Rgba = rgb(0x27272a);
/// Edges of controls, and of cards under the pointer.
pub const LINE_STRONG: Rgba = rgb(0x3f3f46);
/// Too faint to read, so for shapes and never for text.
pub const FAINT: Rgba = rgb(0x71717a);

pub const TEXT: Rgba = rgb(0xfafafa);
pub const TEXT_SOFT: Rgba = rgb(0xd4d4d8);
pub const TEXT_MUTED: Rgba = rgb(0xa1a1aa);

/// Filled controls, with `BACKGROUND` as their text color.
pub const TEAL: Rgba = rgb(0x29a397);
/// Active text, links and focus.
pub const TEAL_BRIGHT: Rgba = rgb(0x3ee0cf);
/// Behind whatever is selected.
pub const TEAL_TINT: Rgba = Rgba { a: 0.14, ..TEAL };
/// Only for "Abyssinian" in the title bar.
pub const GOLD: Rgba = rgb(0xe2c583);

/// Only in the Color icon set.
pub const BLUE: Rgba = rgb(0x6ba3fb);
pub const PURPLE: Rgba = rgb(0xb49af9);

pub const WARNING: Rgba = rgb(0xf59f0a);
pub const WARNING_PANEL: Rgba = rgb(0x1f1710);
pub const WARNING_LINE: Rgba = rgb(0x5c3d0b);

/// For numbers and codes.
pub const MONO: &str = "JetBrains Mono";

const fn rgb(hex: u32) -> Rgba {
    let [_, r, g, b] = hex.to_be_bytes();
    Rgba {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a: 1.,
    }
}

/// Loads the brand fonts and colors the library's controls. Call it once, after
/// `gpui_kit::init`.
pub fn install(cx: &mut App) {
    let fonts: [&'static [u8]; 5] = [
        include_bytes!("../../../assets/fonts/Inter-Regular.ttf"),
        include_bytes!("../../../assets/fonts/Inter-Medium.ttf"),
        include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf"),
        include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf"),
        include_bytes!("../../../assets/fonts/JetBrainsMono-Medium.ttf"),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts.map(Cow::Borrowed).into()) {
        eprintln!("The fonts did not load, so the system's are used: {error}");
    }

    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.font_family = "Inter".into();
        theme.mono_font_family = MONO.into();
        theme.radius = px(10.);
        theme.radius_lg = px(12.);

        theme.background = BACKGROUND.into();
        theme.foreground = TEXT.into();
        theme.muted = LINE.into();
        theme.muted_foreground = TEXT_MUTED.into();
        theme.border = LINE.into();
        theme.input = FAINT.into();
        theme.ring = TEAL_BRIGHT.into();
        theme.caret = TEAL_BRIGHT.into();
        theme.selection = Rgba { a: 0.35, ..TEAL }.into();
        theme.title_bar = BACKGROUND.into();
        theme.title_bar_border = LINE.into();

        theme.primary = TEAL.into();
        theme.primary_hover = TEAL_BRIGHT.into();
        theme.primary_active = TEAL.into();
        theme.primary_foreground = BACKGROUND.into();
        theme.button_primary = TEAL.into();
        theme.button_primary_hover = TEAL_BRIGHT.into();
        theme.button_primary_active = TEAL.into();
        theme.button_primary_foreground = BACKGROUND.into();

        theme.secondary = ELEVATED.into();
        theme.secondary_hover = LINE.into();
        theme.secondary_active = LINE.into();
        theme.secondary_foreground = TEXT_SOFT.into();
        theme.button_foreground = TEXT.into();
        theme.accent = LINE.into();
        theme.accent_foreground = TEXT.into();

        theme.danger_foreground = BACKGROUND.into();

        theme.popover = ELEVATED.into();
        theme.popover_foreground = TEXT.into();
        theme.colors.list = ELEVATED.into();
        theme.list_hover = LINE.into();
        theme.list_active = TEAL_TINT.into();
        theme.list_active_border = TEAL.into();
        theme.list_highlight_foreground = TEAL_BRIGHT.into();

        theme.drag_border = TEAL_BRIGHT.into();
        theme.drop_target = TEAL_TINT.into();
        theme.scrollbar_thumb = LINE_STRONG.into();
        theme.scrollbar_thumb_hover = FAINT.into();
    });
}

/// How well two solid colors can be told apart, from 1 to 21, as WCAG has it.
#[cfg(test)]
pub(crate) fn contrast(one: Rgba, other: Rgba) -> f32 {
    let linear = |part: f32| match part {
        part if part <= 0.04045 => part / 12.92,
        part => ((part + 0.055) / 1.055).powf(2.4),
    };
    let light = |color: Rgba| {
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b) + 0.05
    };
    let (one, other) = (light(one), light(other));
    one.max(other) / one.min(other)
}

/// What a see-through color looks like on a solid one.
#[cfg(test)]
pub(crate) fn over(top: Rgba, behind: Rgba) -> Rgba {
    let mix = |top_part, behind_part| top_part * top.a + behind_part * (1. - top.a);
    Rgba {
        r: mix(top.r, behind.r),
        g: mix(top.g, behind.g),
        b: mix(top.b, behind.b),
        a: 1.,
    }
}
