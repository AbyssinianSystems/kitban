//! What a launch shows instead of Kitban when its window opened out of sight.

use gpui_kit::component::{StyledExt as _, TitleBar, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, App, Context, Entity, Role, SharedString, Task, TestSupportExt as _,
    TitlebarOptions, Window, WindowDecorations, WindowOptions, div, px, size,
};

use crate::controls::main_button;
use crate::theme;
use crate::title_bar::{lockup, title_bar};

/// Says that Kitban runs on another desktop of this user, and that the window
/// this launch asked for opened there.
pub struct Elsewhere {
    message: SharedString,
}

impl Elsewhere {
    /// `place` is the other desktop, as [`crate::instance::desktop`] names it.
    pub fn new(place: &str) -> Self {
        Self {
            message: Self::message(place).into(),
        }
    }

    /// The whole notice in a line, also for a launch from a terminal.
    pub fn message(place: &str) -> String {
        format!(
            "Kitban is already running for you on {place}, and its new window opened there. \
             To use Kitban here, close it there first."
        )
    }

    /// Opens the notice in a window of its own. Closing it ends this launch.
    pub fn open(
        place: &str,
        cx: &mut App,
    ) -> Task<gpui_kit::Result<(AnyWindowHandle, Entity<Self>)>> {
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Kitban".into()),
                ..TitleBar::title_bar_options()
            }),
            // Linux would otherwise put its own title bar above Kitban's.
            window_decorations: Some(WindowDecorations::Client),
            window_min_size: Some(size(px(480.), px(300.))),
            ..TitleBar::window_options()
        };
        let notice = Self::new(place);
        gpui_kit::open_window(options, cx, |window, cx| {
            window.activate_window();
            cx.new(|_| notice)
        })
    }
}

impl Render for Elsewhere {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let notice = v_flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap_5()
            .p_8()
            .child(
                div()
                    .text_size(px(22.))
                    .font_semibold()
                    .child("Kitban is open on another screen"),
            )
            .child(
                div()
                    .id("elsewhere")
                    .role(Role::Alert)
                    .aria_label(self.message.clone())
                    .test_support()
                    .max_w(px(460.))
                    .text_size(px(15.))
                    .line_height(px(24.))
                    .text_center()
                    .text_color(theme::TEXT_SOFT)
                    .child(self.message.clone()),
            )
            .child(
                main_button("elsewhere-close")
                    .label("Close")
                    .on_click(|_, window, _| window.remove_window()),
            );
        v_flex()
            .size_full()
            .bg(theme::BACKGROUND)
            .text_color(theme::TEXT)
            .text_sm()
            .child(title_bar().child(lockup()))
            .child(notice)
    }
}
