// Release builds on Windows open without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext, TaskExt, TitlebarOptions, WindowDecorations, WindowOptions, px, size};
use jiff::Zoned;
use kitban_app::{Assets, Files, Session, theme};
use kitban_github::GitHub;

/// Kitban's OAuth App on GitHub. Public by design: device sign-in has no secret.
const CLIENT_ID: &str = "Ov23li3puwuO7zeOroRe";

fn main() {
    gpui_kit::application().with_assets(Assets).run(|cx| {
        gpui_kit::init(cx);
        theme::install(cx);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Kitban".into()),
                ..TitleBar::title_bar_options()
            }),
            // Linux would otherwise put its own title bar above Kitban's.
            window_decorations: Some(WindowDecorations::Client),
            window_min_size: Some(size(px(640.), px(420.))),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, |_, cx| {
            let github = GitHub::new(CLIENT_ID);
            cx.new(|cx| Session::new(github, Files::for_user(), Zoned::now().date(), cx))
        })
        .detach_and_log_err(cx);
    });
}
