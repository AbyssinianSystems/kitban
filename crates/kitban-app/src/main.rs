// Release builds on Windows open without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui_kit::{AppContext, TaskExt, TitlebarOptions, WindowOptions};
use jiff::Zoned;
use kitban_app::{Session, SettingsFile};
use kitban_github::GitHub;

/// Kitban's OAuth App on GitHub. Public by design: device sign-in has no secret.
const CLIENT_ID: &str = "Ov23li3puwuO7zeOroRe";

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Kitban".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |_, cx| {
                let github = GitHub::new(CLIENT_ID);
                let settings = SettingsFile::for_user();
                cx.new(|cx| Session::new(github, settings, Zoned::now().date(), cx))
            })
            .detach_and_log_err(cx);
        });
}
