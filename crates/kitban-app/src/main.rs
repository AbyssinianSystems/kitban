// Release builds on Windows open without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

use gpui_kit::{AppContext, TaskExt};
use jiff::Zoned;
use kitban_app::instance::{self, Launch};
use kitban_app::{Assets, Elsewhere, Files, Session, SessionWindow, theme};
use kitban_github::GitHub;

/// Kitban's OAuth App on GitHub. Public by design: device sign-in has no secret.
const CLIENT_ID: &str = "Ov23li3puwuO7zeOroRe";

fn main() -> ExitCode {
    // Without a folder to look in, Kitban cannot tell and starts anyway.
    let folder = instance::folder_for_user();
    let launch = folder.map(|folder| instance::launch(&folder, instance::PATIENCE));
    let running = match launch {
        Some(Launch::Handed) => return ExitCode::SUCCESS,
        // The window is on a desktop the user is not at, so this launch says so
        // where they are.
        Some(Launch::HandedElsewhere(place)) => return tell_elsewhere(&place),
        Some(Launch::NoAnswer) => {
            eprintln!("Kitban is already running, but it did not answer. Close it and try again.");
            return ExitCode::FAILURE;
        }
        Some(Launch::First(running)) => Some(running),
        Some(Launch::Unknown) | None => None,
    };
    // The lock is held until Kitban ends, which is when the last window closes.
    let launches = running.as_ref().map(instance::Running::launches);
    gpui_kit::application().with_assets(Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::install(cx);
        let github = GitHub::new(CLIENT_ID);
        let today = || Zoned::now().date();
        let session = cx.new(|cx| Session::new(github, Files::for_user(), today(), cx));
        session.update(cx, |session, cx| session.follow_clock(today, cx));
        SessionWindow::open(session.clone(), cx).detach_and_log_err(cx);
        if let Some(launches) = launches {
            SessionWindow::open_for_launches(launches, session, cx);
        }
    });
    drop(running);
    ExitCode::SUCCESS
}

/// Shows where the window of this launch opened, until the notice is closed.
fn tell_elsewhere(place: &str) -> ExitCode {
    eprintln!("{}", Elsewhere::message(place));
    let place = place.to_owned();
    gpui_kit::application().with_assets(Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::install(cx);
        Elsewhere::open(&place, cx).detach_and_log_err(cx);
    });
    ExitCode::SUCCESS
}
