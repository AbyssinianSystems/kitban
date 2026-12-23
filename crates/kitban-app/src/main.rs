// Release builds on Windows open without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui_kit::{AppContext, TaskExt, TitlebarOptions, WindowOptions};
use jiff::Zoned;
use kitban_app::{BoardView, Shell, sample_workspace};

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
                let today = Zoned::now().date();
                let board = cx.new(|_| BoardView::new(sample_workspace(today)));
                cx.new(|_| Shell::new(board, today))
            })
            .detach_and_log_err(cx);
        });
}
