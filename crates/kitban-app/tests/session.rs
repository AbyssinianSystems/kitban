//! Signs in and opens a project against a stand-in GitHub.

#[path = "../../kitban-github/tests/stand_in/mod.rs"]
mod stand_in;

use std::path::Path;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, SharedString, TestAppContext, WindowHandle, px, size};
use jiff::civil::date;
use kitban_app::{Files, OpenProjects, ProjectsFile, Session, SettingsFile};
use serde_json::{Value, json};
use stand_in::{StandIn, stand_in};

fn code() -> Value {
    json!({
        "device_code": "device-1",
        "user_code": "ABCD-1234",
        "verification_uri": "https://github.com/login/device",
        "interval": 5,
    })
}

fn projects() -> Value {
    projects_named(&["P1"])
}

fn projects_named(ids: &[&str]) -> Value {
    let projects: Vec<_> = ids
        .iter()
        .map(|id| json!({"id": id, "title": id, "closed": false}))
        .collect();
    let connection = |nodes: Value| json!({"pageInfo": {"hasNextPage": false}, "nodes": nodes});
    json!({"data": {"viewer": {
        "login": "me",
        "projectsV2": connection(json!(projects)),
        "organizations": connection(json!([])),
    }}})
}

fn project() -> Value {
    let item = |id: &str, content: Value| {
        json!({
            "id": id, "status": null, "fieldValues": {"nodes": []}, "content": content,
        })
    };
    json!({"data": {"node": {
        "__typename": "ProjectV2",
        "id": "P1",
        "title": "Plan",
        "field": null,
        "items": {
            "pageInfo": {"hasNextPage": false, "endCursor": null},
            "nodes": [
                item("draft", json!({"__typename": "DraftIssue", "title": "Idea", "assignees": {"nodes": []}})),
                item("secret", Value::Null),
            ],
        },
    }}})
}

fn open(cx: &mut TestAppContext, server: &StandIn) -> WindowHandle<Root> {
    open_with(cx, server, Files::default())
}

fn with_settings(settings: SettingsFile) -> Files {
    Files {
        settings: Some(settings),
        ..Files::default()
    }
}

fn open_with(cx: &mut TestAppContext, server: &StandIn, files: Files) -> WindowHandle<Root> {
    cx.update(gpui_kit::init);
    let github = server.github.clone();
    let window = cx.open_window(size(px(1280.), px(720.)), |window, cx| {
        let session = cx.new(|cx| Session::new(github, files, date(2027, 3, 10), cx));
        Root::new(session, window, cx)
    });
    cx.run_until_parked();
    window
}

fn click(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn shows(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) -> bool {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

#[gpui_kit::test]
fn signing_in_leads_to_a_chosen_project_on_the_board(cx: &mut TestAppContext) {
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"error": "authorization_pending"})),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects()),
        (200, "", project()),
        (200, "", code()),
    ]);
    let window = open(cx, &server);
    click(cx, window, "sign-in");
    assert!(shows(cx, window, "open-github"));

    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert!(
        shows(cx, window, "open-github"),
        "still waiting for approval"
    );
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();

    click(cx, window, "project-P1");
    click(cx, window, "open-projects");
    assert!(shows(cx, window, "card-draft"));
    assert!(server.request(4).contains("P1"));

    // One item was withheld, so the header offers to ask for more access.
    assert!(!server.request(0).contains("repo"));
    click(cx, window, "show-private");
    assert!(server.request(5).contains("repo"));
}

#[gpui_kit::test]
fn a_revoked_sign_in_returns_to_the_sign_in_screen(cx: &mut TestAppContext) {
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (401, "", json!({"message": "Bad credentials"})),
    ]);
    let window = open(cx, &server);
    click(cx, window, "sign-in");
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert!(shows(cx, window, "sign-in"));
}

#[gpui_kit::test]
fn an_outage_offers_another_try_without_signing_out(cx: &mut TestAppContext) {
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (502, "", json!({})),
        (200, "", projects()),
    ]);
    let window = open(cx, &server);
    click(cx, window, "sign-in");
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    click(cx, window, "retry");
    assert!(shows(cx, window, "open-projects"));
}

#[gpui_kit::test]
fn a_project_that_fails_does_not_hold_back_the_others(cx: &mut TestAppContext) {
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects_named(&["P1", "P2"])),
        // Projects load alongside each other, so either may get the failure.
        (200, "", project()),
        (502, "", json!({})),
    ]);
    let window = open(cx, &server);
    click(cx, window, "sign-in");
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    click(cx, window, "project-P1");
    click(cx, window, "project-P2");
    click(cx, window, "open-projects");
    assert!(shows(cx, window, "card-draft"));
    assert!(shows(cx, window, "problems"));
}

/// Picks a column on the settings screen of the sample data.
fn send_in_review_to_in_progress(cx: &mut TestAppContext, window: WindowHandle<Root>) {
    click(cx, window, "column-for-In review");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        // Todo, In progress, In review, Done.
        window.within("popup-menu").click(1usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[gpui_kit::test]
fn a_status_sent_to_another_column_stays_there_after_a_restart(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let settings = SettingsFile::new(folder.path().join("kitban/settings.json"));
    let server = stand_in(vec![]);

    let window = open_with(cx, &server, with_settings(settings.clone()));
    click(cx, window, "sample");
    assert!(shows(cx, window, "column-In review"));
    click(cx, window, "show-settings");
    send_in_review_to_in_progress(cx, window);
    click(cx, window, "show-board");
    assert!(!shows(cx, window, "column-In review"));

    let window = open_with(cx, &server, with_settings(settings));
    click(cx, window, "sample");
    assert!(shows(cx, window, "column-In progress"));
    assert!(!shows(cx, window, "column-In review"));
}

#[gpui_kit::test]
fn picked_icons_show_at_once_and_after_a_restart(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    // As saved before there were icon sets.
    std::fs::write(&path, r#"{"columns": {"In review": "In progress"}}"#).unwrap();
    let files = with_settings(SettingsFile::new(&path));
    let server = stand_in(vec![]);
    let board_uses = |cx: &mut TestAppContext, window: WindowHandle<Root>, set: &str| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("column-In review").is_none());
            for (parent, glyph) in [
                ("show-board", "board"),
                ("column-Todo", "ready"),
                ("card-drag", "pull-request"),
            ] {
                let path = SharedString::from(format!("glyph/{set}/{glyph}.svg"));
                let found = window.within(parent).try_find(path.clone()).is_some();
                assert!(found, "{path} in {parent}");
            }
        })
        .unwrap();
    };

    let window = open_with(cx, &server, files.clone());
    click(cx, window, "sample");
    board_uses(cx, window, "cat");
    click(cx, window, "show-settings");
    click(cx, window, "Color");
    click(cx, window, "show-board");
    board_uses(cx, window, "color");

    // Another session without a file goes back to cats, so what comes next can
    // only be from the file.
    let window = open(cx, &server);
    click(cx, window, "sample");
    assert!(shows(cx, window, "glyph/cat/board.svg"));

    let window = open_with(cx, &server, files);
    click(cx, window, "sample");
    board_uses(cx, window, "color");
}

#[gpui_kit::test]
fn changing_a_setting_keeps_what_was_saved_since_launch(cx: &mut TestAppContext) {
    let written = r#"{"columns": {"Backlog": "Todo"}, "icons": "solid"}"#;
    for at_launch in [None, Some(r#"{"columns": {}}"#)] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        if let Some(text) = at_launch {
            std::fs::write(&path, text).unwrap();
        }
        let files = with_settings(SettingsFile::new(&path));
        let window = open_with(cx, &stand_in(vec![]), files);
        click(cx, window, "sample");
        click(cx, window, "show-settings");

        std::fs::write(&path, written).unwrap();
        click(cx, window, "Color");
        let columns = json!({"Backlog": "Todo"});
        assert_eq!(
            read_json(&path),
            json!({"columns": columns, "icons": "color"})
        );

        // A column leaves the icons and the other columns alone.
        // Picking the column already on screen counts as a choice too.
        for _ in 0..2 {
            std::fs::write(&path, written).unwrap();
            send_in_review_to_in_progress(cx, window);
            let columns = json!({"backlog": "Todo", "in review": "In progress"});
            assert_eq!(
                read_json(&path),
                json!({"columns": columns, "icons": "solid"})
            );
        }
    }
}

#[gpui_kit::test]
fn changing_a_setting_keeps_what_a_newer_kitban_saved(cx: &mut TestAppContext) {
    let filters = json!({"mine": true, "labels": ["bug", null], "limit": 2.5});
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    let written = json!({"columns": {"Backlog": "Todo"}, "icons": "neon", "filters": filters});
    std::fs::write(&path, written.to_string()).unwrap();
    let files = with_settings(SettingsFile::new(&path));
    let window = open_with(cx, &stand_in(vec![]), files);
    click(cx, window, "sample");
    assert!(!shows(cx, window, "problems"));
    assert!(shows(cx, window, "glyph/cat/board.svg"));
    click(cx, window, "show-settings");

    // The icon set stays too until another one is picked.
    send_in_review_to_in_progress(cx, window);
    let columns = json!({"backlog": "Todo", "in review": "In progress"});
    assert_eq!(
        read_json(&path),
        json!({"columns": columns, "icons": "neon", "filters": filters})
    );
    click(cx, window, "Color");
    assert_eq!(
        read_json(&path),
        json!({"columns": columns, "icons": "color", "filters": filters})
    );
}

#[gpui_kit::test]
fn two_open_copies_keep_each_others_settings(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    let files = with_settings(SettingsFile::new(&path));
    let server = stand_in(vec![]);
    let first = open_with(cx, &server, files.clone());
    let second = open_with(cx, &server, files);
    for window in [first, second] {
        click(cx, window, "sample");
        click(cx, window, "show-settings");
    }
    send_in_review_to_in_progress(cx, second);
    click(cx, first, "Solid");
    let columns = json!({"in review": "In progress"});
    assert_eq!(
        read_json(&path),
        json!({"columns": columns, "icons": "solid"})
    );
}

#[gpui_kit::test]
fn settings_lost_while_open_are_saved_again(cx: &mut TestAppContext) {
    // The last is JSON, but not settings.
    for now in [None, Some("{ oops"), Some("null")] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        std::fs::write(&path, r#"{"columns": {"Backlog": "Todo"}}"#).unwrap();
        let files = with_settings(SettingsFile::new(&path));
        let window = open_with(cx, &stand_in(vec![]), files);
        click(cx, window, "sample");
        click(cx, window, "show-settings");
        match now {
            Some(text) => std::fs::write(&path, text).unwrap(),
            None => std::fs::remove_file(&path).unwrap(),
        }
        click(cx, window, "Color");
        let columns = json!({"backlog": "Todo"});
        assert_eq!(
            read_json(&path),
            json!({"columns": columns, "icons": "color"})
        );
        let backup = std::fs::read_to_string(folder.path().join("settings.json.bad")).ok();
        assert_eq!(backup.as_deref(), now);
    }
}

#[gpui_kit::test]
fn unreadable_settings_are_reported_and_left_alone(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    std::fs::write(&path, "{ oops").unwrap();
    let window = open_with(
        cx,
        &stand_in(vec![]),
        with_settings(SettingsFile::new(&path)),
    );
    click(cx, window, "sample");
    assert!(shows(cx, window, "problems"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ oops");
}

#[gpui_kit::test]
fn changing_a_setting_keeps_a_copy_of_unreadable_settings(cx: &mut TestAppContext) {
    let broken = r#"{"columns": {"Backlog": "Todo"}"#;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    std::fs::write(&path, broken).unwrap();
    let files = with_settings(SettingsFile::new(&path));
    let window = open_with(cx, &stand_in(vec![]), files);
    click(cx, window, "sample");
    click(cx, window, "show-settings");
    click(cx, window, "Color");
    click(cx, window, "Solid");

    let backup = folder.path().join("settings.json.bad");
    assert_eq!(std::fs::read_to_string(backup).unwrap(), broken);
    assert_eq!(read_json(&path)["icons"], "solid");
    assert!(!shows(cx, window, "problems"));
    // Only the first change makes a copy.
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
}

#[gpui_kit::test]
fn settings_mended_after_a_failed_save_are_kept(cx: &mut TestAppContext) {
    let broken = r#"{"columns": {"Backlog": "Todo"}"#;
    let mended = r#"{"columns": {"Backlog": "Todo"}}"#;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    std::fs::write(&path, broken).unwrap();
    let files = with_settings(SettingsFile::new(&path));
    let window = open_with(cx, &stand_in(vec![]), files);
    click(cx, window, "sample");
    click(cx, window, "show-settings");

    // A folder where a save writes its draft makes the save fail.
    let draft = folder.path().join("settings.json.new");
    std::fs::create_dir(&draft).unwrap();
    click(cx, window, "Color");
    assert!(shows(cx, window, "problems"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    let backup = folder.path().join("settings.json.bad");
    assert_eq!(std::fs::read_to_string(backup).unwrap(), broken);

    std::fs::remove_dir(&draft).unwrap();
    std::fs::write(&path, mended).unwrap();
    send_in_review_to_in_progress(cx, window);
    assert!(!shows(cx, window, "problems"));
    // With the icons that could not be saved before.
    let columns = json!({"backlog": "Todo", "in review": "In progress"});
    assert_eq!(
        read_json(&path),
        json!({"columns": columns, "icons": "color"})
    );
}

#[gpui_kit::test]
fn unreadable_settings_that_cannot_be_copied_are_not_replaced(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    // Names end at 255 characters, so this one has no room for ".bad". The draft
    // that a save writes has a short name and would work.
    let path = folder.path().join(format!("s.{}", "x".repeat(250)));
    std::fs::write(&path, "{ oops").unwrap();
    let files = with_settings(SettingsFile::new(&path));
    let window = open_with(cx, &stand_in(vec![]), files);
    click(cx, window, "sample");
    click(cx, window, "show-settings");
    for icons in ["Color", "Solid"] {
        click(cx, window, icons);
        let warning = cx
            .update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window.find("problems").label().unwrap().to_owned()
            })
            .unwrap();
        let reason = "were not saved: the unreadable file could not be backed up: ";
        assert!(warning.contains(reason), "{warning}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ oops");
    }
}

/// Signs in, waiting the one interval GitHub asks for.
fn sign_in(cx: &mut TestAppContext, window: WindowHandle<Root>) {
    click(cx, window, "sign-in");
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn projects_come_back_after_a_restart_even_offline(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let file = ProjectsFile::new(folder.path().join("kitban/projects.json"));
    let files = Files {
        projects: Some(file.clone()),
        ..Files::default()
    };
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects()),
        (200, "", project()),
    ]);
    let window = open_with(cx, &server, files.clone());
    sign_in(cx, window);
    click(cx, window, "project-P1");
    click(cx, window, "open-projects");
    assert!(shows(cx, window, "card-draft"));

    // The stand-in has no answers left, so it refuses connections from here on.
    let token = serde_json::from_value(json!({
        "access_token": "token-1",
        "refresh_token": null,
        "expires_at": null,
        "private_items": false,
    }))
    .unwrap();
    let github = server.github.clone();
    let window = cx.open_window(size(px(1280.), px(720.)), |window, cx| {
        let session = cx.new(|cx| {
            let mut session = Session::new(github, files, date(2027, 3, 10), cx);
            session.resume(token, cx);
            session
        });
        Root::new(session, window, cx)
    });
    cx.run_until_parked();
    assert!(shows(cx, window, "card-draft"));
    assert!(shows(cx, window, "problems"), "says the board is old");

    // Choosing needs a connection, but failing to must not lose the board.
    click(cx, window, "choose");
    click(cx, window, "back");
    assert!(shows(cx, window, "card-draft"));

    click(cx, window, "choose");
    click(cx, window, "sign-out");
    assert_eq!(file.load(), OpenProjects::default());
}

#[gpui_kit::test]
fn signing_in_again_reopens_the_chosen_projects(cx: &mut TestAppContext) {
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects()),
        (401, "", json!({"message": "Bad credentials"})),
        (200, "", code()),
        (200, "", json!({"access_token": "token-2"})),
        (200, "", project()),
    ]);
    let window = open(cx, &server);
    sign_in(cx, window);
    click(cx, window, "project-P1");
    click(cx, window, "open-projects");
    sign_in(cx, window);
    assert!(shows(cx, window, "card-draft"));
}
