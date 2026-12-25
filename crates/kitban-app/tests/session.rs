//! Signs in and opens a project against a stand-in GitHub.

#[path = "../../kitban-github/tests/stand_in/mod.rs"]
mod stand_in;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    App, AppContext as _, Entity, ScrollDelta, SharedString, Task, TestAppContext, Window,
    WindowHandle, point, px, size,
};
use jiff::civil::date;
use kitban_app::instance::{self, Launch};
use kitban_app::{
    Claude, Elsewhere, Files, OpenProjects, ProjectsFile, RoutineStore, Session, SessionWindow,
    SettingsFile, SignInStore,
};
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
            "totalCount": 2,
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
        Root::new(cx.new(|cx| SessionWindow::new(session, cx)), window, cx)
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
fn dates_and_labels_github_withholds_are_said_to_be_missing(cx: &mut TestAppContext) {
    let mut partial = project();
    // The issue is there, but not its dates and labels.
    partial["data"]["node"]["items"]["nodes"] = json!([{
        "id": "issue", "status": null, "fieldValues": {"nodes": []},
        "content": {
            "__typename": "Issue",
            "title": "Fix it",
            "state": "OPEN",
            "number": 7,
            "repository": {"nameWithOwner": "me/app"},
            "assignees": {"nodes": []},
            "labels": null,
            "issueFieldValues": null,
        },
    }]);
    let whole = partial.clone();
    partial["errors"] = json!(["labels", "issueFieldValues"].map(|part| json!({
        "type": "FORBIDDEN",
        "path": ["node", "items", "nodes", 0, "content", part],
        "message": "Resource not accessible",
    })));
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects()),
        (200, "", partial),
        (200, "", whole),
    ]);
    let window = open(cx, &server);
    click(cx, window, "sign-in");
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    click(cx, window, "project-P1");
    click(cx, window, "open-projects");
    assert!(shows(cx, window, "card-issue"));
    assert!(!shows(cx, window, "problems"));
    assert_eq!(
        label(cx, window, "hidden-items"),
        "Some dates, labels or assignees of 1 item hidden by GitHub"
    );
    // Nothing says that more access to private items would bring them back.
    assert!(!shows(cx, window, "show-private"));

    click(cx, window, "refresh");
    assert!(!shows(cx, window, "hidden-items"));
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
fn the_selected_icons_can_be_saved_over_another_choice(cx: &mut TestAppContext) {
    // The icons at launch, those saved since, and the selected ones to click.
    for (at_launch, since, selected, saved) in [
        ("solid", "color", "Solid", "solid"),
        // From a newer Kitban, and shown as cats.
        ("neon", "neon", "Cat", "cat"),
    ] {
        for keyboard in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("settings.json");
            let write = |icons: &str| {
                let settings = json!({"columns": {"Backlog": "Todo"}, "icons": icons});
                std::fs::write(&path, settings.to_string()).unwrap();
            };
            write(at_launch);
            let files = with_settings(SettingsFile::new(&path));
            let window = open_with(cx, &stand_in(vec![]), files);
            click(cx, window, "sample");
            click(cx, window, "show-settings");
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                for icons in ["Cat", "Solid", "Color"] {
                    let is_selected = window.find(icons).selected();
                    assert_eq!(is_selected, Some(icons == selected), "{icons}");
                }
            })
            .unwrap();

            write(since);
            if keyboard {
                cx.update_window(window.into(), |_, window, cx| {
                    window.render_frame(cx);
                    // Tab stops at the selected icons, not at the others.
                    for _ in 0..20 {
                        if window.find(selected).focused() != Some(true) {
                            window.press("tab", cx);
                        }
                    }
                    assert_eq!(window.find(selected).focused(), Some(true));
                    window.press("space", cx);
                })
                .unwrap();
                cx.run_until_parked();
            } else {
                click(cx, window, selected);
            }
            assert_eq!(
                read_json(&path),
                json!({"columns": {"Backlog": "Todo"}, "icons": saved})
            );
        }
    }
}

/// Drags `header` to the left half of the column `before`.
fn drag_column(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    header: &'static str,
    before: &'static str,
) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let from = window.find(header).bounds().center();
        let target = window.find(before).bounds();
        window.drag(from, target.origin + point(px(10.), px(100.)), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// The sample's columns from left to right.
fn sample_columns(cx: &mut TestAppContext, window: WindowHandle<Root>) -> Vec<&'static str> {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let mut columns = [
            "column-Todo",
            "column-In progress",
            "column-In review",
            "column-Done",
        ];
        columns.sort_by_key(|column| window.find(*column).bounds().left());
        columns.map(|column| &column["column-".len()..]).to_vec()
    })
    .unwrap()
}

#[gpui_kit::test]
fn dragged_columns_stay_in_place_after_a_restart(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    // As saved before columns could be moved.
    let written = json!({"columns": {"Backlog": "Todo"}, "icons": "solid"});
    std::fs::write(&path, written.to_string()).unwrap();
    let files = with_settings(SettingsFile::new(&path));
    let server = stand_in(vec![]);

    let window = open_with(cx, &server, files.clone());
    click(cx, window, "sample");
    assert!(!shows(cx, window, "problems"));
    assert!(shows(cx, window, "glyph/solid/board.svg"));
    assert_eq!(
        sample_columns(cx, window),
        ["Todo", "In progress", "In review", "Done"]
    );
    drag_column(cx, window, "column-header-Done", "column-Todo");
    drag_column(cx, window, "column-header-In review", "column-In progress");
    let order = ["Done", "Todo", "In review", "In progress"];
    assert_eq!(sample_columns(cx, window), order);
    let saved = json!({
        "columns": {"Backlog": "Todo"},
        "column_order": ["", "done", "todo", "in review", "in progress"],
        "icons": "solid",
    });
    assert_eq!(read_json(&path), saved);

    // Other settings leave the order alone.
    click(cx, window, "show-settings");
    click(cx, window, "Color");
    send_in_review_to_in_progress(cx, window);
    assert_eq!(read_json(&path)["column_order"], saved["column_order"]);

    std::fs::write(&path, saved.to_string()).unwrap();
    let window = open_with(cx, &server, files);
    click(cx, window, "sample");
    assert_eq!(sample_columns(cx, window), order);
}

#[gpui_kit::test]
fn moving_a_column_keeps_the_places_another_copy_saved(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    let files = with_settings(SettingsFile::new(&path));
    let window = open_with(cx, &stand_in(vec![]), files);
    click(cx, window, "sample");

    let written = json!({"columns": {}, "column_order": ["todo", "ready", "done"], "icons": "cat"});
    std::fs::write(&path, written.to_string()).unwrap();
    drag_column(cx, window, "column-header-Done", "column-Todo");
    assert_eq!(
        read_json(&path)["column_order"],
        json!(["done", "todo", "ready", "", "in progress", "in review"])
    );
}

#[gpui_kit::test]
fn columns_moved_in_two_open_copies_are_both_there_after_a_restart(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    let files = with_settings(SettingsFile::new(&path));
    let server = stand_in(vec![]);
    let first = open_with(cx, &server, files.clone());
    let second = open_with(cx, &server, files.clone());
    for window in [first, second] {
        click(cx, window, "sample");
    }
    drag_column(cx, second, "column-header-Done", "column-Todo");
    drag_column(cx, first, "column-header-In review", "column-In progress");
    let both = ["Done", "Todo", "In review", "In progress"];
    // The copy that saved last shows the other's move too.
    assert_eq!(sample_columns(cx, first), both);
    assert!(!shows(cx, first, "problems"));

    let restarted = open_with(cx, &server, files);
    click(cx, restarted, "sample");
    assert_eq!(sample_columns(cx, restarted), both);
}

#[gpui_kit::test]
fn columns_moved_while_saving_fails_are_saved_with_the_next_move(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    let files = with_settings(SettingsFile::new(&path));
    let server = stand_in(vec![]);
    let window = open_with(cx, &server, files.clone());
    click(cx, window, "sample");

    // A folder where a save writes its draft makes the save fail.
    let draft = folder.path().join("settings.json.new");
    std::fs::create_dir(&draft).unwrap();
    drag_column(cx, window, "column-header-Done", "column-Todo");
    drag_column(cx, window, "column-header-In review", "column-In progress");
    assert!(problems(cx, window).starts_with("Your settings were not saved: "));
    assert!(!path.exists());
    std::fs::remove_dir(&draft).unwrap();

    drag_column(cx, window, "column-header-Todo", "column-Done");
    let order = ["Todo", "Done", "In review", "In progress"];
    assert_eq!(sample_columns(cx, window), order);
    assert!(!shows(cx, window, "problems"));
    let restarted = open_with(cx, &server, files);
    click(cx, restarted, "sample");
    assert_eq!(sample_columns(cx, restarted), order);
}

#[gpui_kit::test]
fn a_move_another_copy_also_made_is_not_reported_as_lost(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    let files = with_settings(SettingsFile::new(&path));
    let window = open_with(cx, &stand_in(vec![]), files);
    click(cx, window, "sample");

    let draft = folder.path().join("settings.json.new");
    std::fs::create_dir(&draft).unwrap();
    drag_column(cx, window, "column-header-Done", "column-Todo");
    assert!(problems(cx, window).starts_with("Your settings were not saved: "));
    std::fs::remove_dir(&draft).unwrap();

    // Another copy made the same move, and placed a column only it has seen.
    let order = json!(["", "done", "ready", "todo", "in progress", "in review"]);
    let written = json!({"columns": {}, "column_order": order, "icons": "cat"});
    std::fs::write(&path, written.to_string()).unwrap();
    click(cx, window, "show-settings");
    click(cx, window, "Color");
    assert!(!shows(cx, window, "problems"));
    assert_eq!(read_json(&path)["column_order"], order);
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
        let mut saved = read_json(&path);
        let old = saved.as_object_mut().unwrap().remove("old_settings");
        let copy = old.map(|old| old["copy"].clone());
        assert_eq!(copy, now.map(|_| "settings.json.bad".into()));
        let columns = json!({"backlog": "Todo"});
        assert_eq!(saved, json!({"columns": columns, "icons": "color"}));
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

/// What the window says once an unreadable settings file is gone.
fn kept_in(backup: &Path) -> String {
    let place = backup.display();
    format!("Your old settings could not be read. They were kept in {place}")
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
    let backup = folder.path().join("settings.json.bad");
    assert_eq!(problems(cx, window), kept_in(&backup));

    click(cx, window, "Solid");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), broken);
    assert_eq!(read_json(&path)["icons"], "solid");
    // Only the first change makes a copy, and its name stays on screen.
    let files = std::fs::read_dir(folder.path()).unwrap().count();
    assert_eq!(files, 3, "the settings, their lock and one copy");
    assert_eq!(problems(cx, window), kept_in(&backup));

    // A second copy does not hide the first.
    std::fs::write(&path, "{ oops").unwrap();
    click(cx, window, "Color");
    let second = folder.path().join("settings.json.bad2");
    assert_eq!(std::fs::read_to_string(&second).unwrap(), "{ oops");
    assert_eq!(
        problems(cx, window),
        [kept_in(&backup), kept_in(&second)].join("\n")
    );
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
    let backup = folder.path().join("settings.json.bad");
    let problem = problems(cx, window);
    assert!(problem.starts_with("Your settings were not saved: "));
    assert!(problem.ends_with(&format!("with a copy in {}", backup.display())));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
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
fn a_pick_over_unreadable_settings_outlives_an_older_choice(cx: &mut TestAppContext) {
    let solid = r#"{"columns": {}, "icons": "solid"}"#;
    // Whether the file became unreadable while Kitban was open, or was at launch.
    for at_launch in [r#"{"columns": {}, "icons": "cat"}"#, "{ oops"] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        std::fs::write(&path, at_launch).unwrap();
        let files = with_settings(SettingsFile::new(&path));
        let window = open_with(cx, &stand_in(vec![]), files);
        click(cx, window, "sample");
        click(cx, window, "show-settings");

        // Another copy had saved Solid before the file became unreadable.
        std::fs::write(&path, "{ oops").unwrap();
        // A folder where a save writes its draft makes the save fail.
        let draft = folder.path().join("settings.json.new");
        std::fs::create_dir(&draft).unwrap();
        click(cx, window, "Color");
        assert!(problems(cx, window).starts_with("Your settings were not saved: "));
        std::fs::remove_dir(&draft).unwrap();

        std::fs::write(&path, solid).unwrap();
        send_in_review_to_in_progress(cx, window);
        let now = read_json(&path);
        assert_eq!(now["icons"], "color", "{at_launch}");
        assert_eq!(now["columns"]["in review"], "In progress");
        assert!(!shows(cx, window, "problems"));

        // What another copy picks from here on is newer.
        std::fs::write(&path, solid).unwrap();
        send_in_review_to_in_progress(cx, window);
        assert_eq!(read_json(&path)["icons"], "solid", "{at_launch}");
    }
}

#[gpui_kit::test]
fn a_copy_from_a_failed_save_is_named_after_the_original_is_deleted(cx: &mut TestAppContext) {
    let broken = r#"{"columns": {"Backlog": "Todo"}"#;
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
    std::fs::remove_file(&path).unwrap();
    // The copy is all there is now, so another failure names it too.
    click(cx, window, "Solid");
    let backup = folder.path().join("settings.json.bad");
    let problem = problems(cx, window);
    assert!(problem.starts_with("Your settings were not saved: "));
    assert!(problem.ends_with(&kept_in(&backup)), "{problem}");
    std::fs::remove_dir(&draft).unwrap();

    for icons in ["Color", "Solid"] {
        click(cx, window, icons);
        assert_eq!(problems(cx, window), kept_in(&backup));
    }
    assert_eq!(read_json(&path)["icons"], "solid");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), broken);
}

#[gpui_kit::test]
fn a_copy_is_named_after_a_kitban_that_does_not_know_it_saved(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    std::fs::write(&path, "{ oops").unwrap();
    let files = with_settings(SettingsFile::new(&path));
    let server = stand_in(vec![]);
    let window = open_with(cx, &server, files.clone());
    click(cx, window, "sample");
    click(cx, window, "show-settings");
    let draft = folder.path().join("settings.json.new");
    std::fs::create_dir(&draft).unwrap();
    click(cx, window, "Color");
    std::fs::remove_dir(&draft).unwrap();
    std::fs::remove_file(&path).unwrap();

    // This one opens without a file, so it never saw the old settings.
    let later = open_with(cx, &server, files);
    click(cx, later, "sample");
    click(cx, later, "show-settings");
    click(cx, later, "Solid");
    assert!(!shows(cx, later, "problems"));

    send_in_review_to_in_progress(cx, window);
    let backup = folder.path().join("settings.json.bad");
    assert_eq!(problems(cx, window), kept_in(&backup));
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "{ oops");
}

#[gpui_kit::test]
fn every_open_copy_names_where_unreadable_settings_went(cx: &mut TestAppContext) {
    // Whether a save in the second window failed before the first one saved.
    for failed_before in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        std::fs::write(&path, r#"{"columns": {"Backlog": "Todo"}"#).unwrap();
        let files = with_settings(SettingsFile::new(&path));
        let server = stand_in(vec![]);
        let [first, second] = [(); 2].map(|()| {
            let window = open_with(cx, &server, files.clone());
            click(cx, window, "sample");
            click(cx, window, "show-settings");
            window
        });
        if failed_before {
            let draft = folder.path().join("settings.json.new");
            std::fs::create_dir(&draft).unwrap();
            send_in_review_to_in_progress(cx, second);
            assert!(problems(cx, second).starts_with("Your settings were not saved: "));
            std::fs::remove_dir(&draft).unwrap();
        }

        let backup = folder.path().join("settings.json.bad");
        click(cx, first, "Color");
        assert_eq!(problems(cx, first), kept_in(&backup));
        send_in_review_to_in_progress(cx, second);
        assert_eq!(problems(cx, second), kept_in(&backup));
        let saved = read_json(&path);
        assert_eq!(saved["icons"], "color");
        assert_eq!(saved["columns"]["in review"], "In progress");

        // One that opens later has nothing to be told.
        let third = open_with(cx, &server, files);
        click(cx, third, "sample");
        assert!(!shows(cx, third, "problems"));
    }
}

#[gpui_kit::test]
fn a_change_that_was_not_saved_gives_way_only_to_a_newer_choice(cx: &mut TestAppContext) {
    // What another copy of Kitban saves in between, and the icons to end up with.
    for (saved, icons) in [
        (json!({"columns": {}, "icons": "solid"}), "solid"),
        (json!({"columns": {"Backlog": "Todo"}}), "color"),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        std::fs::write(&path, r#"{"columns": {}}"#).unwrap();
        let files = with_settings(SettingsFile::new(&path));
        let window = open_with(cx, &stand_in(vec![]), files);
        click(cx, window, "sample");
        click(cx, window, "show-settings");

        // A folder where a save writes its draft makes the save fail.
        let draft = folder.path().join("settings.json.new");
        std::fs::create_dir(&draft).unwrap();
        click(cx, window, "Color");
        assert!(problems(cx, window).starts_with("Your settings were not saved: "));
        std::fs::remove_dir(&draft).unwrap();

        std::fs::write(&path, saved.to_string()).unwrap();
        send_in_review_to_in_progress(cx, window);
        let now = read_json(&path);
        assert_eq!(now["icons"], icons);
        assert_eq!(now["columns"]["in review"], "In progress");
        if icons == "color" {
            assert!(!shows(cx, window, "problems"));
            continue;
        }

        // The window still shows Color, so the user is told until they pick again.
        let told = "The Color icons were not saved, because another copy of Kitban changed \
                    that setting since. To use your choice anyway, click Color again.";
        assert_eq!(problems(cx, window), told);
        send_in_review_to_in_progress(cx, window);
        assert_eq!(problems(cx, window), told);
        click(cx, window, "Color");
        assert!(!shows(cx, window, "problems"));
        assert_eq!(read_json(&path)["icons"], "color");
    }
}

#[gpui_kit::test]
fn a_newer_choice_outlives_the_settings_file(cx: &mut TestAppContext) {
    for lost in [None, Some("{ oops")] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        std::fs::write(&path, r#"{"columns": {}}"#).unwrap();
        let files = with_settings(SettingsFile::new(&path));
        let window = open_with(cx, &stand_in(vec![]), files);
        click(cx, window, "sample");
        click(cx, window, "show-settings");

        // A folder where a save writes its draft makes the save fail.
        let draft = folder.path().join("settings.json.new");
        std::fs::create_dir(&draft).unwrap();
        click(cx, window, "Color");
        // Another copy of Kitban picks Solid, and the next save fails too.
        std::fs::write(&path, r#"{"columns": {}, "icons": "solid"}"#).unwrap();
        send_in_review_to_in_progress(cx, window);
        std::fs::remove_dir(&draft).unwrap();

        match lost {
            Some(text) => std::fs::write(&path, text).unwrap(),
            None => std::fs::remove_file(&path).unwrap(),
        }
        click(cx, window, "show-board");
        drag_column(cx, window, "column-header-Done", "column-Todo");
        let saved = read_json(&path);
        assert_eq!(saved["icons"], "solid", "{lost:?}");
        assert_eq!(saved["columns"]["in review"], "In progress");
        // The window still shows Color, so the user is still told.
        let told = "The Color icons were not saved, because another copy of Kitban";
        assert!(problems(cx, window).starts_with(told), "{lost:?}");
        click(cx, window, "show-settings");
        click(cx, window, "Color");
        assert_eq!(read_json(&path)["icons"], "color");
    }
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
    // One item is withheld whole, and a part of the other one.
    let mut partial = project();
    partial["errors"] = json!([{
        "type": "FORBIDDEN",
        "path": ["node", "items", "nodes", 0, "content", "assignees", "nodes", 0],
        "message": "Resource not accessible",
    }]);
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects()),
        (200, "", partial),
    ]);
    let window = open_with(cx, &server, files.clone());
    sign_in(cx, window);
    click(cx, window, "project-P1");
    click(cx, window, "open-projects");
    assert!(shows(cx, window, "card-draft"));
    let hidden = "1 item hidden by GitHub\n\
                  Some dates, labels or assignees of 1 item hidden by GitHub";
    assert_eq!(label(cx, window, "hidden-items"), hidden);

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
        Root::new(cx.new(|cx| SessionWindow::new(session, cx)), window, cx)
    });
    cx.run_until_parked();
    assert!(shows(cx, window, "card-draft"));
    assert!(shows(cx, window, "problems"), "says the board is old");
    assert_eq!(label(cx, window, "hidden-items"), hidden);

    // Choosing needs a connection, but failing to must not lose the board.
    click(cx, window, "choose");
    click(cx, window, "back");
    assert!(shows(cx, window, "card-draft"));

    click(cx, window, "choose");
    click(cx, window, "sign-out");
    assert_eq!(file.load(), OpenProjects::default());
}

/// Signs in and opens a project, then signs out with `draft` where a save that
/// failed after writing its draft leaves one. Gives the kept projects' path.
fn sign_out_with_draft(
    cx: &mut TestAppContext,
    folder: &Path,
    draft: impl FnOnce(&Path, &[u8]),
) -> (WindowHandle<Root>, PathBuf) {
    let path = folder.join("kitban/projects.json");
    let files = Files {
        projects: Some(ProjectsFile::new(&path)),
        ..Files::default()
    };
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects()),
        (200, "", project()),
    ]);
    let window = open_with(cx, &server, files);
    sign_in(cx, window);
    click(cx, window, "project-P1");
    click(cx, window, "open-projects");
    assert!(shows(cx, window, "card-draft"));
    let kept = std::fs::read(&path).unwrap();
    assert!(String::from_utf8_lossy(&kept).contains("P1"));

    draft(&folder.join("kitban/projects.json.new"), &kept);
    click(cx, window, "choose");
    click(cx, window, "sign-out");
    (window, path)
}

#[gpui_kit::test]
fn signing_out_removes_the_draft_a_failed_save_left(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (window, path) = sign_out_with_draft(cx, folder.path(), |draft, kept| {
        std::fs::write(draft, kept).unwrap();
    });
    assert!(!path.exists());
    assert!(!folder.path().join("kitban/projects.json.new").exists());
    assert!(!shows(cx, window, "sign-in-problem"));
}

#[gpui_kit::test]
fn signing_out_says_when_a_leftover_draft_stays(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    // A folder cannot be removed as a file.
    let (window, path) = sign_out_with_draft(cx, folder.path(), |draft, _| {
        std::fs::create_dir(draft).unwrap();
    });
    assert!(!path.exists());
    let problem = label(cx, window, "sign-in-problem");
    assert!(
        problem.starts_with("Your projects could not be removed from this computer: "),
        "{problem}"
    );
    assert!(problem.contains("projects.json.new"), "{problem}");
}

#[gpui_kit::test]
fn a_second_open_copy_keeps_no_projects_after_a_sign_out_in_the_first(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kitban/projects.json");
    let files = Files {
        projects: Some(ProjectsFile::new(&path)),
        ..Files::default()
    };
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects()),
        (200, "", project()),
        // The second copy loads the project.
        (200, "", project()),
        (200, "", projects()),
        // It signs in again.
        (200, "", code()),
        (200, "", json!({"access_token": "token-2"})),
        (200, "", projects()),
        (200, "", project()),
    ]);
    let first = open_with(cx, &server, files.clone());
    sign_in(cx, first);
    click(cx, first, "project-P1");
    click(cx, first, "open-projects");
    assert!(shows(cx, first, "card-draft"));

    // As a copy that was open and signed in all along.
    let token = serde_json::from_value(json!({
        "access_token": "token-1",
        "refresh_token": null,
        "expires_at": null,
        "private_items": false,
    }))
    .unwrap();
    let github = server.github.clone();
    let second = cx.open_window(size(px(1280.), px(720.)), |window, cx| {
        let session = cx.new(|cx| {
            let mut session = Session::new(github, files, date(2027, 3, 10), cx);
            session.resume(token, cx);
            session
        });
        Root::new(cx.new(|cx| SessionWindow::new(session, cx)), window, cx)
    });
    cx.run_until_parked();
    assert!(shows(cx, second, "card-draft"));
    assert!(path.exists());

    click(cx, first, "choose");
    click(cx, first, "sign-out");
    assert!(!path.exists());
    assert!(!shows(cx, first, "sign-in-problem"));

    // The second copy still has the projects, and a refresh would keep them.
    assert!(shows(cx, second, "card-draft"));
    let asked = server.count();
    click(cx, second, "refresh");
    assert_eq!(server.count(), asked, "loads nothing more for that account");
    assert!(!path.exists());
    assert!(!folder.path().join("kitban/projects.json.new").exists());
    assert!(!shows(cx, second, "card-draft"));
    assert_eq!(
        label(cx, second, "sign-in-problem"),
        "You signed out in another copy of Kitban, so this one is signed out too."
    );

    // Signing in there again is a new sign-in, which keeps its projects.
    sign_in(cx, second);
    click(cx, second, "project-P1");
    click(cx, second, "open-projects");
    assert!(shows(cx, second, "card-draft"));
    let kept = std::fs::read_to_string(&path).unwrap();
    assert!(kept.contains("P1"), "{kept}");
}

#[gpui_kit::test]
fn a_sign_out_count_that_went_missing_is_not_called_a_sign_out(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kitban/projects.json");
    let files = Files {
        projects: Some(ProjectsFile::new(&path)),
        ..Files::default()
    };
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects()),
        // After a sign-out, which leaves a count behind.
        (200, "", code()),
        (200, "", json!({"access_token": "token-2"})),
        (200, "", projects()),
        (200, "", project()),
    ]);
    let window = open_with(cx, &server, files);
    sign_in(cx, window);
    click(cx, window, "sign-out");
    let count = folder.path().join("kitban/projects.sign-outs");
    assert!(count.exists());
    sign_in(cx, window);
    click(cx, window, "project-P1");
    click(cx, window, "open-projects");
    assert!(shows(cx, window, "card-draft"));
    assert!(path.exists());

    // Nobody signed out: the count is deleted, and so are the kept projects.
    std::fs::remove_file(&count).unwrap();
    std::fs::remove_file(&path).unwrap();
    let asked = server.count();
    click(cx, window, "refresh");
    let problem = label(cx, window, "sign-in-problem");
    assert!(
        problem.starts_with("Kitban could not check whether you signed out in another copy ("),
        "{problem}"
    );
    assert!(problem.contains("projects.sign-outs"), "{problem}");
    assert!(
        problem.ends_with("so this one is signed out to be safe."),
        "{problem}"
    );
    // Whether someone signed out is unknown, so nothing is kept or loaded.
    assert_eq!(server.count(), asked);
    assert!(!path.exists());
    assert!(!folder.path().join("kitban/projects.json.new").exists());
    assert!(!shows(cx, window, "card-draft"));
}

#[gpui_kit::test]
fn more_access_in_a_second_copy_keeps_no_projects_after_a_sign_out(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kitban/projects.json");
    let files = Files {
        projects: Some(ProjectsFile::new(&path)),
        ..Files::default()
    };
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects()),
        (200, "", project()),
        // The second copy loads the project.
        (200, "", project()),
        (200, "", projects()),
        // It asks for more access, and GitHub gives it.
        (200, "", code()),
        (200, "", json!({"access_token": "token-2"})),
    ]);
    let first = open_with(cx, &server, files.clone());
    sign_in(cx, first);
    click(cx, first, "project-P1");
    click(cx, first, "open-projects");
    assert!(shows(cx, first, "card-draft"));

    let token = serde_json::from_value(json!({
        "access_token": "token-1",
        "refresh_token": null,
        "expires_at": null,
        "private_items": false,
    }))
    .unwrap();
    let github = server.github.clone();
    let second = cx.open_window(size(px(1280.), px(720.)), |window, cx| {
        let session = cx.new(|cx| {
            let mut session = Session::new(github, files, date(2027, 3, 10), cx);
            session.resume(token, cx);
            session
        });
        Root::new(cx.new(|cx| SessionWindow::new(session, cx)), window, cx)
    });
    cx.run_until_parked();
    assert!(shows(cx, second, "card-draft"));

    click(cx, first, "choose");
    click(cx, first, "sign-out");
    assert!(!path.exists());

    click(cx, second, "show-private");
    assert!(shows(cx, second, "open-github"));
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(server.count(), 8, "GitHub gave the access");
    assert_eq!(
        label(cx, second, "sign-in-problem"),
        "You signed out in another copy of Kitban, so this one is signed out too."
    );
    assert!(!shows(cx, second, "card-draft"));
    assert!(!path.exists());
    assert!(!folder.path().join("kitban/projects.json.new").exists());
}

#[gpui_kit::test]
fn more_access_after_the_sign_out_count_went_missing_is_not_called_a_sign_out(
    cx: &mut TestAppContext,
) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kitban/projects.json");
    let files = Files {
        projects: Some(ProjectsFile::new(&path)),
        ..Files::default()
    };
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects()),
        // After a sign-out, which leaves a count behind.
        (200, "", code()),
        (200, "", json!({"access_token": "token-2"})),
        (200, "", projects()),
        (200, "", project()),
        // It asks for more access, and GitHub gives it.
        (200, "", code()),
        (200, "", json!({"access_token": "token-3"})),
    ]);
    let window = open_with(cx, &server, files);
    sign_in(cx, window);
    click(cx, window, "sign-out");
    sign_in(cx, window);
    click(cx, window, "project-P1");
    click(cx, window, "open-projects");
    assert!(shows(cx, window, "card-draft"));

    // Nobody signed out: the count is deleted, and so are the kept projects.
    std::fs::remove_file(folder.path().join("kitban/projects.sign-outs")).unwrap();
    std::fs::remove_file(&path).unwrap();
    click(cx, window, "show-private");
    assert!(shows(cx, window, "open-github"));
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(server.count(), 9, "GitHub gave the access");
    let problem = label(cx, window, "sign-in-problem");
    assert!(
        problem.starts_with("Kitban could not check whether you signed out in another copy ("),
        "{problem}"
    );
    assert!(problem.contains("projects.sign-outs"), "{problem}");
    assert!(!shows(cx, window, "card-draft"));
    assert!(!path.exists());
    assert!(!folder.path().join("kitban/projects.json.new").exists());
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

/// A project with a status field and these cards, each with its status.
fn plan(cards: &[(&str, &str)]) -> Value {
    plan_with(&[("todo", "Todo"), ("done", "Done")], cards)
}

/// [`plan`] with these statuses, each an id and a name.
fn plan_with(statuses: &[(&str, &str)], cards: &[(&str, &str)]) -> Value {
    let statuses: Vec<_> = statuses
        .iter()
        .map(|(id, name)| json!({"id": id, "name": name}))
        .collect();
    let cards: Vec<_> = cards
        .iter()
        .map(|(id, status)| {
            json!({
                "id": id,
                "status": {"__typename": "ProjectV2ItemFieldSingleSelectValue", "optionId": status},
                "fieldValues": {"nodes": []},
                "content": {"__typename": "DraftIssue", "title": id, "assignees": {"nodes": []}},
            })
        })
        .collect();
    json!({"data": {"node": {
        "__typename": "ProjectV2",
        "id": "P1",
        "title": "Plan",
        "field": {
            "__typename": "ProjectV2SingleSelectField",
            "id": "F1",
            "options": statuses,
        },
        "items": {
            "totalCount": cards.len(),
            "pageInfo": {"hasNextPage": false, "endCursor": null},
            "nodes": cards,
        },
    }}})
}

/// `a` and `b` in Todo, `c` in Done.
fn before() -> Value {
    plan(&[("a", "todo"), ("b", "todo"), ("c", "done")])
}

type Answers = Vec<(u16, &'static str, Value)>;

fn moved() -> (u16, &'static str, Value) {
    (200, "", json!({"data": {}}))
}

fn refused() -> (u16, &'static str, Value) {
    let body = json!({"data": null, "errors": [{"message": "Resource not accessible"}]});
    (200, "", body)
}

/// Signs in with these scopes and opens [`before`], which takes four requests.
/// The stand-in then gives `answers` and refuses connections after those.
fn open_plan(
    cx: &mut TestAppContext,
    scope: &str,
    answers: Answers,
) -> (StandIn, WindowHandle<Root>) {
    let mut all = vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1", "scope": scope})),
        (200, "", projects()),
        (200, "", before()),
    ];
    all.extend(answers);
    let server = stand_in(all);
    let window = open(cx, &server);
    sign_in(cx, window);
    click(cx, window, "project-P1");
    click(cx, window, "open-projects");
    assert_eq!(board(cx, window), ["Todo: a b", "Done: c"]);
    (server, window)
}

const MAY_MOVE: &str = "project,read:org";

/// Drags `card` onto the upper or lower part of `target`, without waiting for
/// what follows.
fn drag(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    card: &'static str,
    target: &'static str,
    at: f32,
) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let from = window.find(card).bounds().center();
        let bounds = window.find(target).bounds();
        let to = point(bounds.center().x, bounds.origin.y + bounds.size.height * at);
        window.drag(from, to, cx);
    })
    .unwrap();
}

/// The columns on screen and their cards from top to bottom.
fn board(cx: &mut TestAppContext, window: WindowHandle<Root>) -> Vec<String> {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        [("Todo", "column-Todo"), ("Done", "column-Done")]
            .map(|(name, column)| {
                let mut cards: Vec<_> = [("a", "card-a"), ("b", "card-b"), ("c", "card-c")]
                    .into_iter()
                    .filter_map(|(id, card)| {
                        let card = window.within(column).try_find(card)?;
                        Some((card.bounds().origin.y, id))
                    })
                    .collect();
                cards.sort_by(|one, other| one.0.partial_cmp(&other.0).unwrap());
                let cards: Vec<_> = cards.into_iter().map(|(_, id)| id).collect();
                format!("{name}: {}", cards.join(" "))
            })
            .to_vec()
    })
    .unwrap()
}

fn problems(cx: &mut TestAppContext, window: WindowHandle<Root>) -> String {
    label(cx, window, "problems")
}

/// What an alert says, or nothing if it is not on screen.
fn label(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) -> String {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let alert = window.try_find(id);
        alert.map_or(String::new(), |found| found.label().unwrap().to_owned())
    })
    .unwrap()
}

fn sent(server: &StandIn, index: usize) -> Value {
    let request = server.request(index);
    serde_json::from_str(&request[request.find('{').unwrap()..]).unwrap()
}

#[gpui_kit::test]
fn the_first_drag_asks_for_permission_and_the_next_one_reaches_github(cx: &mut TestAppContext) {
    let (server, window) = open_plan(
        cx,
        "read:project,read:org",
        vec![
            (200, "", code()),
            (
                200,
                "",
                json!({"access_token": "token-2", "scope": MAY_MOVE}),
            ),
            (200, "", before()),
            moved(),
        ],
    );
    assert!(server.request(0).contains("read%3Aproject"));

    drag(cx, window, "card-a", "card-c", 0.8);
    cx.run_until_parked();
    assert_eq!(board(cx, window), ["Todo: a b", "Done: c"]);
    assert_eq!(server.count(), 4, "nothing is sent without permission");
    click(cx, window, "stay-read-only");
    assert!(!shows(cx, window, "permission"));

    drag(cx, window, "card-a", "card-c", 0.8);
    click(cx, window, "allow-moves");
    assert!(!server.request(4).contains("read%3Aproject"));
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert!(!shows(cx, window, "permission"));

    drag(cx, window, "card-a", "card-c", 0.8);
    cx.run_until_parked();
    assert_eq!(board(cx, window), ["Todo: b", "Done: c a"]);
    assert_eq!(problems(cx, window), "");
    assert!(server.request(7).contains("token-2"));
    assert_eq!(
        sent(&server, 7)["variables"],
        json!({"project": "P1", "item": "a", "after": "c", "field": "F1", "status": "done"})
    );
}

#[gpui_kit::test]
fn refusing_the_permission_keeps_the_board(cx: &mut TestAppContext) {
    let (_, window) = open_plan(
        cx,
        "read:project",
        vec![
            (200, "", code()),
            (200, "", json!({"error": "access_denied"})),
            (200, "", before()),
        ],
    );
    drag(cx, window, "card-a", "card-c", 0.8);
    click(cx, window, "allow-moves");
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(board(cx, window), ["Todo: a b", "Done: c"]);
    assert!(problems(cx, window).contains("cancelled on GitHub"));
}

#[gpui_kit::test]
fn a_new_place_in_a_column_is_kept_on_github(cx: &mut TestAppContext) {
    let (server, window) = open_plan(cx, MAY_MOVE, vec![moved()]);
    drag(cx, window, "card-b", "card-a", 0.2);
    cx.run_until_parked();
    assert_eq!(board(cx, window), ["Todo: b a", "Done: c"]);
    assert_eq!(
        sent(&server, 4)["variables"],
        json!({"project": "P1", "item": "b", "after": null})
    );
}

#[gpui_kit::test]
fn a_move_github_refuses_goes_back_and_says_why(cx: &mut TestAppContext) {
    let (server, window) = open_plan(cx, MAY_MOVE, vec![refused(), (200, "", before()), moved()]);
    drag(cx, window, "card-a", "card-c", 0.8);
    assert_eq!(board(cx, window), ["Todo: b", "Done: c a"], "shown at once");
    cx.run_until_parked();
    assert_eq!(board(cx, window), ["Todo: a b", "Done: c"]);
    let problem = problems(cx, window);
    assert!(problem.contains("\u{201c}a\u{201d} went back"), "{problem}");
    assert!(problem.contains("Resource not accessible"), "{problem}");
    // Part of the move may have happened, so it looks again.
    assert_eq!(server.count(), 6);

    drag(cx, window, "card-a", "card-c", 0.8);
    cx.run_until_parked();
    assert_eq!(board(cx, window), ["Todo: b", "Done: c a"]);
    assert_eq!(problems(cx, window), "");
}

#[gpui_kit::test]
fn a_move_made_offline_goes_back_and_says_why(cx: &mut TestAppContext) {
    let (_, window) = open_plan(cx, MAY_MOVE, vec![]);
    drag(cx, window, "card-a", "card-c", 0.8);
    cx.run_until_parked();
    assert_eq!(board(cx, window), ["Todo: a b", "Done: c"]);
    let problem = problems(cx, window);
    assert!(
        problem.contains("went back. Could not reach GitHub"),
        "{problem}"
    );
}

#[gpui_kit::test]
fn a_refused_move_does_not_take_a_later_one_with_it(cx: &mut TestAppContext) {
    let after = plan(&[("a", "todo"), ("c", "done"), ("b", "done")]);
    let (server, window) = open_plan(cx, MAY_MOVE, vec![refused(), moved(), (200, "", after)]);
    drag(cx, window, "card-a", "card-c", 0.8);
    drag(cx, window, "card-b", "card-c", 0.8);
    assert_eq!(board(cx, window), ["Todo: ", "Done: c b a"]);
    cx.run_until_parked();
    assert_eq!(board(cx, window), ["Todo: a", "Done: c b"]);
    assert_eq!(sent(&server, 4)["variables"]["item"], "a");
    assert_eq!(sent(&server, 5)["variables"]["item"], "b");
}

#[gpui_kit::test(iterations = 10)]
fn a_refresh_during_a_move_waits_for_it(cx: &mut TestAppContext) {
    let after = plan(&[("b", "todo"), ("c", "done"), ("a", "done")]);
    let (server, window) = open_plan(cx, MAY_MOVE, vec![moved(), (200, "", after)]);
    drag(cx, window, "card-a", "card-c", 0.8);
    click(cx, window, "refresh");
    assert_eq!(board(cx, window), ["Todo: b", "Done: c a"]);
    assert_eq!(server.count(), 6);
}

#[gpui_kit::test(iterations = 10)]
fn a_move_during_a_refresh_makes_it_load_again(cx: &mut TestAppContext) {
    let after = plan(&[("b", "todo"), ("c", "done"), ("a", "done")]);
    // The card in both places, as when it moves between two pages of a load.
    let torn = plan(&[("a", "todo"), ("b", "todo"), ("c", "done"), ("a", "done")]);
    let (server, window) = open_plan(
        cx,
        MAY_MOVE,
        vec![(200, "", torn), moved(), (200, "", after)],
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("refresh", cx);
    })
    .unwrap();
    // Until GitHub has answered but the answer has not arrived.
    while server.count() < 5 {
        assert!(cx.executor().tick());
    }
    drag(cx, window, "card-a", "card-c", 0.8);
    while cx.executor().tick() {
        assert_eq!(board(cx, window), ["Todo: b", "Done: c a"]);
    }
    assert_eq!(server.count(), 7);
}

#[gpui_kit::test]
fn a_moved_column_stays_in_place_after_a_refresh(cx: &mut TestAppContext) {
    let (server, window) = open_plan(cx, MAY_MOVE, vec![(200, "", before())]);
    let done_is_first = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let left = |window: &mut Window, id: &'static str| window.find(id).bounds().left();
            left(window, "column-Done") < left(window, "column-Todo")
        })
        .unwrap()
    };
    assert!(!done_is_first(cx));
    drag_column(cx, window, "column-header-Done", "column-Todo");
    assert!(done_is_first(cx));
    assert_eq!(server.count(), 4, "GitHub is not told");

    click(cx, window, "refresh");
    assert_eq!(server.count(), 5);
    assert!(done_is_first(cx));
    assert_eq!(board(cx, window), ["Todo: a b", "Done: c"]);
}

#[gpui_kit::test]
fn a_refresh_github_only_half_answers_keeps_the_cards_and_says_so(cx: &mut TestAppContext) {
    let nulls: [&[&str]; 4] = [
        &["/items/nodes/0", "/items/nodes/1"],
        &["/items/nodes/0/status", "/items/nodes/0/fieldValues/nodes"],
        &["/items/nodes/0/content"],
        &["/field"],
    ];
    let answers = nulls.iter().enumerate().map(|(index, nulls)| {
        let mut partial = before();
        for null in *nulls {
            let part = partial.pointer_mut(&format!("/data/node{null}"));
            *part.unwrap() = Value::Null;
        }
        partial["errors"] = json!([{"message": format!("Something went wrong {index}")}]);
        (200, "", partial)
    });
    let (server, window) = open_plan(cx, MAY_MOVE, answers.collect());

    for index in 0..nulls.len() {
        click(cx, window, "refresh");
        assert_eq!(server.count(), 5 + index);
        assert_eq!(board(cx, window), ["Todo: a b", "Done: c"]);
        assert!(problems(cx, window).contains(&format!("Something went wrong {index}")));
    }
}

#[gpui_kit::test]
fn a_refresh_that_loses_the_next_page_keeps_the_cards_and_says_so(cx: &mut TestAppContext) {
    let mut lost = plan(&[("a", "done")]);
    lost["data"]["node"]["items"]["pageInfo"]["hasNextPage"] = json!(true);
    let (server, window) = open_plan(cx, MAY_MOVE, vec![(200, "", lost)]);

    click(cx, window, "refresh");
    assert_eq!(server.count(), 5);
    assert_eq!(board(cx, window), ["Todo: a b", "Done: c"]);
    let problem = problems(cx, window);
    assert!(problem.contains("the project has more items"), "{problem}");
}

#[gpui_kit::test]
fn a_refresh_that_gets_the_same_page_again_keeps_the_cards_and_says_so(cx: &mut TestAppContext) {
    let mut same = plan(&[("a", "done")]);
    same["data"]["node"]["items"]["pageInfo"] =
        json!({"hasNextPage": true, "endCursor": "same-page"});
    let answers = vec![(200, "", same.clone()), (200, "", same)];
    let (server, window) = open_plan(cx, MAY_MOVE, answers);

    click(cx, window, "refresh");
    assert_eq!(server.count(), 6);
    assert_eq!(board(cx, window), ["Todo: a b", "Done: c"]);
    let problem = problems(cx, window);
    assert!(problem.contains("one it already sent"), "{problem}");
}

#[gpui_kit::test]
fn a_card_missed_while_its_project_loaded_is_said_and_comes_with_a_retry(cx: &mut TestAppContext) {
    // `b` moves from the second page to the first between the two answers.
    let mut first = plan(&[("a", "todo")]);
    first["data"]["node"]["items"]["totalCount"] = json!(3);
    first["data"]["node"]["items"]["pageInfo"] =
        json!({"hasNextPage": true, "endCursor": "next-page"});
    let mut second = plan(&[("c", "done")]);
    second["data"]["node"]["items"]["totalCount"] = json!(3);
    let folder = tempfile::tempdir().unwrap();
    let files = Files {
        projects: Some(ProjectsFile::new(folder.path().join("projects.json"))),
        ..Files::default()
    };
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects()),
        (200, "", first),
        (200, "", second),
        (200, "", before()),
    ]);
    let window = open_with(cx, &server, files);
    sign_in(cx, window);
    click(cx, window, "project-P1");
    click(cx, window, "open-projects");
    assert_eq!(board(cx, window), ["Todo: a", "Done: c"]);
    assert_eq!(
        problems(cx, window),
        "Plan changed while it loaded, so some cards may be missing."
    );
    // The next launch shows this version first, so it has to say so too.
    let kept = std::fs::read_to_string(folder.path().join("projects.json")).unwrap();
    let kept: Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(kept["loaded"][0]["may_miss_items"], true);

    click(cx, window, "try-again");
    assert_eq!(board(cx, window), ["Todo: a b", "Done: c"]);
    assert!(!shows(cx, window, "problems"));
}

#[gpui_kit::test]
fn a_column_another_copy_placed_shows_there_once_a_project_has_it(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    let statuses = [("todo", "Todo"), ("done", "Done"), ("ready", "Ready")];
    let with_ready = plan_with(&statuses, &[("a", "todo"), ("c", "done")]);
    let server = stand_in(vec![
        (200, "", code()),
        (
            200,
            "",
            json!({"access_token": "token-1", "scope": MAY_MOVE}),
        ),
        (200, "", projects()),
        (200, "", before()),
        (200, "", with_ready),
    ]);
    let window = open_with(cx, &server, with_settings(SettingsFile::new(&path)));
    sign_in(cx, window);
    click(cx, window, "project-P1");
    click(cx, window, "open-projects");
    let columns = |cx: &mut TestAppContext, ids: &[&'static str]| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let mut columns = ids.to_vec();
            columns.sort_by_key(|column| window.find(*column).bounds().left());
            columns
        })
        .unwrap()
    };

    // Another copy, with a project that has Ready, put that column first.
    let written = json!({"columns": {}, "column_order": ["ready", "todo", "done"]});
    std::fs::write(&path, written.to_string()).unwrap();
    drag_column(cx, window, "column-header-Done", "column-Todo");
    assert_eq!(
        columns(cx, &["column-Todo", "column-Done"]),
        ["column-Done", "column-Todo"]
    );
    assert_eq!(
        read_json(&path)["column_order"],
        json!(["ready", "done", "todo", ""])
    );

    click(cx, window, "refresh");
    assert_eq!(
        columns(cx, &["column-Todo", "column-Done", "column-Ready"]),
        ["column-Ready", "column-Done", "column-Todo"]
    );
}

/// Starts Kitban with a kept project, `a` in Todo, and a sign-in that has to be
/// refreshed first. Returns before anything has run.
fn resume_expired(
    cx: &mut TestAppContext,
    server: &StandIn,
) -> (WindowHandle<Root>, Entity<Session>, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let files = Files {
        projects: Some(ProjectsFile::new(folder.path().join("projects.json"))),
        ..Files::default()
    };
    let project: Value = json!({
        "chosen": [{"id": "P1", "title": "Plan", "owner": "me"}],
        "loaded": [{
            "project": {
                "id": "P1",
                "title": "Plan",
                "statuses": [{"id": "todo", "name": "Todo"}, {"id": "done", "name": "Done"}],
                "items": [{"id": "a", "kind": "Draft", "title": "a", "status": "todo"}],
            },
            "status_field": "F1",
            "hidden_items": 0,
            "loaded_at": "2027-03-10T08:00:00Z",
        }],
    });
    std::fs::write(folder.path().join("projects.json"), project.to_string()).unwrap();
    let token = serde_json::from_value(json!({
        "access_token": "expired",
        "refresh_token": "once",
        "expires_at": "2020-01-01T00:00:00Z",
        "private_items": false,
        "move_items": true,
    }))
    .unwrap();
    cx.update(gpui_kit::init);
    let github = server.github.clone();
    let mut opened = None;
    let window = cx.open_window(size(px(1280.), px(720.)), |window, cx| {
        let session = cx.new(|cx| {
            let mut session = Session::new(github, files, date(2027, 3, 10), cx);
            session.resume(token, cx);
            session
        });
        opened = Some(session.clone());
        Root::new(cx.new(|cx| SessionWindow::new(session, cx)), window, cx)
    });
    (window, opened.unwrap(), folder)
}

#[gpui_kit::test(iterations = 10)]
fn a_move_and_a_load_share_one_refreshed_sign_in(cx: &mut TestAppContext) {
    // A refresh token works once, so a second refresh would end the sign-in.
    let server = stand_in(vec![
        (200, "", json!({"access_token": "fresh"})),
        moved(),
        (200, "", plan(&[("a", "done")])),
    ]);
    let (window, _, _folder) = resume_expired(cx, &server);
    drag(cx, window, "card-a", "column-Done", 0.5);
    cx.run_until_parked();
    assert_eq!(board(cx, window), ["Todo: ", "Done: a"]);
    assert_eq!(problems(cx, window), "");
    assert!(server.request(0).contains("refresh_token=once"));
    assert!(server.request(1).contains("Bearer fresh"));
    assert_eq!(server.count(), 3);
}

#[gpui_kit::test(iterations = 10)]
fn a_refreshed_sign_in_is_kept_when_its_call_is_cancelled(cx: &mut TestAppContext) {
    let server = stand_in(vec![
        (200, "", json!({"access_token": "fresh"})),
        (200, "", projects()),
    ]);
    let (window, session, _folder) = resume_expired(cx, &server);
    let old = session.read_with(cx, |session, _| session.token().cloned());
    // Until GitHub has refreshed it but nothing has been told.
    while server.count() < 1 {
        assert!(cx.executor().tick());
    }
    click(cx, window, "choose");
    let new = session.read_with(cx, |session, _| session.token().cloned());
    assert!(new.is_some() && new != old);
    assert!(server.request(1).contains("Bearer fresh"));
}

#[gpui_kit::test]
fn a_sign_in_that_ends_during_moves_names_them(cx: &mut TestAppContext) {
    let (server, window) = open_plan(cx, MAY_MOVE, vec![(401, "", json!({}))]);
    drag(cx, window, "card-a", "card-c", 0.8);
    drag(cx, window, "card-b", "card-c", 0.8);
    cx.run_until_parked();
    assert!(shows(cx, window, "sign-in"));
    let problem = label(cx, window, "sign-in-problem");
    let moves = "may not have reached GitHub: \u{201c}a\u{201d}, \u{201c}b\u{201d}";
    assert!(problem.contains(moves), "{problem}");
    assert_eq!(server.count(), 5);
}

/// [`before`], with `a` an issue in this state instead of a draft.
fn with_issue(state: &str) -> Value {
    let mut plan = before();
    plan["data"]["node"]["items"]["nodes"][0]["content"] = json!({
        "__typename": "Issue",
        "title": "a",
        "state": state,
        "number": 4,
        "repository": {"nameWithOwner": "me/app"},
        "assignees": {"nodes": []},
        "labels": {"nodes": []},
        "issueFieldValues": {"nodes": []},
    });
    plan
}

/// What GitHub answers when asked only for the issue's state.
fn now(state: &str) -> (u16, &'static str, Value) {
    let content = json!({"__typename": "Issue", "state": state});
    let item = json!({"__typename": "ProjectV2Item", "content": content});
    (200, "", json!({"data": {"node": item}}))
}

fn wait(cx: &mut TestAppContext, seconds: u64) {
    cx.executor().advance_clock(Duration::from_secs(seconds));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_closed_issue_is_marked_until_it_is_open_again(cx: &mut TestAppContext) {
    let answers = vec![
        (200, "", with_issue("CLOSED")),
        (200, "", with_issue("OPEN")),
    ];
    let (_, window) = open_plan(cx, MAY_MOVE, answers);
    assert!(!shows(cx, window, "closed-a"));
    click(cx, window, "refresh");
    assert!(shows(cx, window, "closed-a"));
    assert!(!shows(cx, window, "closed-b"), "a draft has no issue");
    click(cx, window, "refresh");
    assert!(!shows(cx, window, "closed-a"));
}

#[gpui_kit::test]
fn an_issue_closed_by_a_move_to_done_is_marked_when_it_is_back(cx: &mut TestAppContext) {
    let answers = vec![
        (200, "", with_issue("OPEN")),
        moved(),
        now("CLOSED"),
        now("CLOSED"),
        moved(),
        // GitHub is slow this time, and out of reach at the first look.
        (502, "", json!({})),
        now("CLOSED"),
    ];
    let (server, window) = open_plan(cx, MAY_MOVE, answers);
    click(cx, window, "refresh");
    drag(cx, window, "card-a", "card-c", 0.8);
    cx.run_until_parked();
    wait(cx, 2);
    assert_eq!(server.count(), 7);
    assert_eq!(sent(&server, 6)["variables"]["id"], "a");
    wait(cx, 8);
    assert_eq!(board(cx, window), ["Todo: b", "Done: c a"]);
    assert!(!shows(cx, window, "closed-a"), "not in Done");

    drag(cx, window, "card-a", "card-b", 0.2);
    cx.run_until_parked();
    assert_eq!(board(cx, window), ["Todo: a b", "Done: c"]);
    assert!(shows(cx, window, "closed-a"));
    wait(cx, 2);
    wait(cx, 8);
    assert!(shows(cx, window, "closed-a"));
    assert_eq!(problems(cx, window), "");
    assert_eq!(server.count(), 11);
    wait(cx, 60);
    assert_eq!(server.count(), 11, "it stops looking");
}

#[gpui_kit::test]
fn a_card_moved_straight_back_is_marked_once_its_issue_closes(cx: &mut TestAppContext) {
    let answers = vec![
        (200, "", with_issue("OPEN")),
        moved(),
        moved(),
        now("OPEN"),
        now("CLOSED"),
    ];
    let (server, window) = open_plan(cx, MAY_MOVE, answers);
    click(cx, window, "refresh");
    drag(cx, window, "card-a", "card-c", 0.8);
    cx.run_until_parked();
    drag(cx, window, "card-a", "card-b", 0.2);
    cx.run_until_parked();
    wait(cx, 2);
    assert_eq!(server.count(), 8, "one look for both moves");
    assert!(!shows(cx, window, "closed-a"));
    wait(cx, 8);
    assert!(shows(cx, window, "closed-a"));
    assert_eq!(server.count(), 9);
}

#[gpui_kit::test]
fn moving_a_draft_does_not_look_for_an_issue(cx: &mut TestAppContext) {
    let (server, window) = open_plan(cx, MAY_MOVE, vec![moved()]);
    drag(cx, window, "card-b", "card-c", 0.8);
    cx.run_until_parked();
    wait(cx, 10);
    assert_eq!(server.count(), 5);
}

#[gpui_kit::test]
fn a_closed_issue_is_marked_in_every_open_project(cx: &mut TestAppContext) {
    let mut other = with_issue("OPEN");
    let cards = &mut other["data"]["node"]["items"]["nodes"];
    cards[0]["id"] = json!("x");
    cards.as_array_mut().unwrap().truncate(1);
    let server = stand_in(vec![
        (200, "", code()),
        (
            200,
            "",
            json!({"access_token": "token-1", "scope": MAY_MOVE}),
        ),
        (200, "", projects_named(&["P1", "P2"])),
        // Either project may get either answer.
        (200, "", with_issue("OPEN")),
        (200, "", other),
        moved(),
        now("CLOSED"),
    ]);
    let window = open(cx, &server);
    sign_in(cx, window);
    click(cx, window, "project-P1");
    click(cx, window, "project-P2");
    click(cx, window, "open-projects");
    drag(cx, window, "card-a", "card-c", 0.8);
    cx.run_until_parked();
    assert!(!shows(cx, window, "closed-x"));
    wait(cx, 2);
    assert!(shows(cx, window, "closed-x"));
    assert!(!shows(cx, window, "closed-a"), "in Done");
}

#[gpui_kit::test]
fn a_sign_in_that_ends_before_the_look_at_an_issue_is_noticed(cx: &mut TestAppContext) {
    let answers = vec![
        (200, "", with_issue("OPEN")),
        moved(),
        (401, "", json!({"message": "Bad credentials"})),
    ];
    let (server, window) = open_plan(cx, MAY_MOVE, answers);
    click(cx, window, "refresh");
    drag(cx, window, "card-a", "card-c", 0.8);
    cx.run_until_parked();
    assert!(!shows(cx, window, "sign-in"));
    wait(cx, 2);
    assert!(shows(cx, window, "sign-in"));
    wait(cx, 60);
    assert_eq!(server.count(), 7);
}

/// Opens the first window of a Kitban, with the session every window shares.
fn open_shared(
    cx: &mut TestAppContext,
    server: &StandIn,
    files: Files,
) -> (Entity<Session>, WindowHandle<Root>) {
    cx.update(gpui_kit::init);
    let github = server.github.clone();
    let session = cx.update(|cx| cx.new(|cx| Session::new(github, files, date(2027, 3, 10), cx)));
    let window = another_window(cx, &session);
    (session, window)
}

/// Opens one more window, as a second launch of Kitban does.
fn another_window(cx: &mut TestAppContext, session: &Entity<Session>) -> WindowHandle<Root> {
    let before = cx.windows();
    let session = session.clone();
    cx.update(|cx| SessionWindow::open(session, cx).detach());
    cx.run_until_parked();
    newest_window(cx, &before)
}

fn newest_window(
    cx: &mut TestAppContext,
    before: &[gpui_kit::AnyWindowHandle],
) -> WindowHandle<Root> {
    let windows = cx.windows();
    let new: Vec<_> = windows.iter().filter(|new| !before.contains(new)).collect();
    assert_eq!(new.len(), 1, "one window opened");
    new[0].downcast().unwrap()
}

/// Starts Kitban once more, as another process would. It ends when the
/// running one has opened its window.
fn launch_again(cx: &mut TestAppContext, folder: &Path) -> Launch {
    launch_again_from(cx, folder, instance::desktop())
}

/// As `launch_again`, from the desktop of that name.
fn launch_again_from(cx: &mut TestAppContext, folder: &Path, desktop: Option<String>) -> Launch {
    // The running Kitban hears of it on a thread of its own, which the test
    // scheduler would otherwise take for a mistake.
    cx.executor().allow_parking();
    let folder = folder.to_owned();
    let patience = Duration::from_secs(20);
    let launch =
        std::thread::spawn(move || instance::launch_from(&folder, patience, desktop.as_deref()));
    while !launch.is_finished() {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
    launch.join().unwrap()
}

fn close(cx: &mut TestAppContext, window: WindowHandle<Root>) {
    cx.update_window(window.into(), |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_launch_from_another_desktop_is_told_where_its_window_opened(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().join("kitban");
    let server = stand_in(vec![]);
    let at_the_computer = Some("X display :0");
    let Launch::First(running) = instance::launch_from(&folder, Duration::ZERO, at_the_computer)
    else {
        panic!("no Kitban runs in a new folder");
    };
    let (session, _first) = open_shared(cx, &server, Files::default());
    cx.update(|cx| SessionWindow::open_for_launches(running.launches(), session.clone(), cx));

    // The window opens where Kitban runs, which is all it can do.
    let before = cx.windows();
    let remote = Some("X display localhost:10".to_string());
    let Launch::HandedElsewhere(place) = launch_again_from(cx, &folder, remote) else {
        panic!("the launch was not told of the other desktop");
    };
    newest_window(cx, &before);

    // The launch shows this where it was started, and ends when it closes.
    let notice = cx.open_window(size(px(640.), px(420.)), |window, cx| {
        Root::new(cx.new(|_| Elsewhere::new(&place)), window, cx)
    });
    cx.run_until_parked();
    let said = label(cx, notice, "elsewhere");
    assert!(said.contains("running for you on X display :0"), "{said}");
    assert_eq!(said, Elsewhere::message("X display :0"));
    let open = cx.windows().len();
    click(cx, notice, "elsewhere-close");
    assert_eq!(cx.windows().len(), open - 1);

    // A launch beside the running Kitban gets its window and no notice.
    let before = cx.windows();
    let beside = launch_again_from(cx, &folder, at_the_computer.map(str::to_string));
    assert!(matches!(beside, Launch::Handed));
    newest_window(cx, &before);
}

#[gpui_kit::test]
fn a_second_launch_opens_a_window_on_the_same_sign_in(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kitban/projects.json");
    let files = Files {
        projects: Some(ProjectsFile::new(&path)),
        ..Files::default()
    };
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"access_token": "token-1"})),
        (200, "", projects()),
        (200, "", project()),
        // A refresh, asked for in one window.
        (200, "", project()),
    ]);
    let Launch::First(running) = instance::launch(&folder.path().join("kitban"), Duration::ZERO)
    else {
        panic!("no Kitban runs in a new folder");
    };
    let (session, first) = open_shared(cx, &server, files);
    cx.update(|cx| SessionWindow::open_for_launches(running.launches(), session.clone(), cx));
    sign_in(cx, first);
    click(cx, first, "project-P1");
    click(cx, first, "open-projects");
    assert!(shows(cx, first, "card-draft"));
    assert_eq!(server.count(), 4);

    // The second launch ends there. Its window is one of the first Kitban.
    let before = cx.windows();
    let again = launch_again(cx, &folder.path().join("kitban"));
    assert!(matches!(again, Launch::Handed));
    let second = newest_window(cx, &before);
    assert!(shows(cx, second, "card-draft"));
    assert_eq!(server.count(), 4, "the new window asks GitHub for nothing");

    // Each window has its own screen.
    click(cx, second, "show-timeline");
    assert!(!shows(cx, second, "column-No status"));
    assert!(shows(cx, first, "column-No status"));

    click(cx, second, "refresh");
    assert_eq!(server.count(), 5, "one load serves both windows");
    assert!(shows(cx, first, "card-draft"));

    // A window that closes takes nothing from the other.
    let third = another_window(cx, &session);
    close(cx, second);
    assert!(shows(cx, third, "card-draft"));

    click(cx, third, "choose");
    assert!(shows(cx, first, "sign-out"), "both choose projects");
    click(cx, third, "sign-out");
    assert!(shows(cx, first, "sign-in"));
    assert!(shows(cx, third, "sign-in"));
    assert!(!path.exists());
    assert!(!shows(cx, first, "sign-in-problem"));
}

#[gpui_kit::test]
fn a_card_moved_in_one_window_moves_in_the_others(cx: &mut TestAppContext) {
    let server = stand_in(vec![
        (200, "", code()),
        (
            200,
            "",
            json!({"access_token": "token-1", "scope": MAY_MOVE}),
        ),
        (200, "", projects()),
        (200, "", before()),
        moved(),
        refused(),
        (200, "", before()),
    ]);
    let (session, first) = open_shared(cx, &server, Files::default());
    let second = another_window(cx, &session);
    sign_in(cx, second);
    assert!(shows(cx, first, "project-P1"), "signed in there too");
    click(cx, first, "project-P1");
    click(cx, second, "open-projects");
    assert_eq!(board(cx, first), ["Todo: a b", "Done: c"]);
    assert_eq!(board(cx, second), ["Todo: a b", "Done: c"]);
    assert_eq!(server.count(), 4);

    // Shown in the other window at once, before GitHub has answered.
    drag(cx, first, "card-a", "card-c", 0.8);
    assert_eq!(board(cx, second), ["Todo: b", "Done: c a"]);
    cx.run_until_parked();
    assert_eq!(server.count(), 5, "the move is sent once");
    assert_eq!(board(cx, first), ["Todo: b", "Done: c a"]);
    assert_eq!(board(cx, second), ["Todo: b", "Done: c a"]);

    // A move GitHub refuses goes back in both, and both say why.
    drag(cx, second, "card-b", "card-c", 0.2);
    cx.run_until_parked();
    assert_eq!(board(cx, first), ["Todo: a b", "Done: c"]);
    assert_eq!(board(cx, second), ["Todo: a b", "Done: c"]);
    assert!(problems(cx, first).contains("went back"));
    assert_eq!(problems(cx, first), problems(cx, second));
}

#[gpui_kit::test]
fn settings_changed_in_one_window_show_in_the_others(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    let server = stand_in(vec![]);
    let (session, first) = open_shared(cx, &server, with_settings(SettingsFile::new(&path)));
    click(cx, first, "sample");
    // Opened while the sample data is on screen.
    let second = another_window(cx, &session);
    let order = ["Todo", "In progress", "In review", "Done"];
    assert_eq!(sample_columns(cx, second), order);

    drag_column(cx, second, "column-header-Done", "column-Todo");
    let order = ["Done", "Todo", "In progress", "In review"];
    assert_eq!(sample_columns(cx, first), order);

    click(cx, first, "show-settings");
    click(cx, first, "Color");
    assert!(shows(cx, second, "glyph/color/board.svg"));
    send_in_review_to_in_progress(cx, first);
    assert!(!shows(cx, second, "column-In review"));
    assert!(
        shows(cx, second, "column-In progress"),
        "still on its board"
    );

    // Saved once for all of them, so the next drag builds on those.
    drag_column(cx, second, "column-header-In progress", "column-Done");
    let saved = json!({
        "columns": {"in review": "In progress"},
        "column_order": ["", "in progress", "done", "todo", "in review"],
        "icons": "color",
    });
    assert_eq!(read_json(&path), saved);
    assert!(!shows(cx, first, "problems"));
    assert!(!shows(cx, second, "problems"));

    // A card of the sample data moves in every window too.
    click(cx, first, "show-board");
    let column_of = |cx: &mut TestAppContext, window: WindowHandle<Root>| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            ["column-Todo", "column-Done"]
                .into_iter()
                .find(|column| window.within(*column).try_find("card-sign-in").is_some())
        })
        .unwrap()
    };
    assert_eq!(column_of(cx, second), Some("column-Todo"));
    drag(cx, first, "card-sign-in", "column-Done", 0.9);
    cx.run_until_parked();
    assert_eq!(column_of(cx, first), Some("column-Done"));
    assert_eq!(column_of(cx, second), Some("column-Done"));

    // Leaving the sample data in one window leaves it in all.
    click(cx, second, "choose");
    assert!(shows(cx, first, "sign-in"));
}

#[gpui_kit::test]
fn settings_reach_the_other_windows_without_a_file_to_keep_them(cx: &mut TestAppContext) {
    let server = stand_in(vec![]);
    let (session, first) = open_shared(cx, &server, Files::default());
    let second = another_window(cx, &session);
    click(cx, first, "sample");
    drag_column(cx, first, "column-header-Done", "column-Todo");
    let order = ["Done", "Todo", "In progress", "In review"];
    assert_eq!(sample_columns(cx, second), order);
}

/// Opens [`before`] with routines called at the stand-in, which gives `answers`
/// after the four requests that takes.
fn open_plan_with_claude(
    cx: &mut TestAppContext,
    answers: Answers,
) -> (StandIn, Entity<Session>, WindowHandle<Root>) {
    let mut all = vec![
        (200, "", code()),
        (
            200,
            "",
            json!({"access_token": "token-1", "scope": MAY_MOVE}),
        ),
        (200, "", projects()),
        (200, "", before()),
    ];
    all.extend(answers);
    let server = stand_in(all);
    let (session, window) = open_shared(cx, &server, Files::default());
    let claude = Claude::at(format!("{}/routines/", server.url));
    session.update(cx, |session, _| session.use_claude(claude));
    sign_in(cx, window);
    click(cx, window, "project-P1");
    click(cx, window, "open-projects");
    (server, session, window)
}

fn type_into(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str, text: &str) {
    click(cx, window, id);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.input(text, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Scrolls to what is last on a screen, as the part about Claude is.
fn scroll_to_end(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let down = ScrollDelta::Pixels(point(px(0.), px(-4000.)));
        window.scroll(id, down, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Pastes a routine's trigger into the settings and goes back to the board.
fn set_up_routine(cx: &mut TestAppContext, window: WindowHandle<Root>, url: &str) {
    click(cx, window, "show-settings");
    scroll_to_end(cx, window, "settings");
    type_into(cx, window, "claude-url", url);
    type_into(cx, window, "claude-token", "sk-ant-oat01-secret");
    click(cx, window, "claude-connect");
    click(cx, window, "show-board");
}

fn card_text() -> (u16, &'static str, Value) {
    let issue = json!({
        "__typename": "Issue",
        "title": "Fix it",
        "body": "Details.\n\nMore.",
        "url": "https://github.com/me/app/issues/7",
    });
    let item = json!({"__typename": "ProjectV2Item", "content": issue});
    (200, "", json!({"data": {"node": item}}))
}

#[gpui_kit::test]
fn a_card_goes_to_claude_once_the_user_has_read_it(cx: &mut TestAppContext) {
    let run = json!({
        "type": "routine_fire",
        "claude_code_session_url": "https://claude.ai/code/session_01",
    });
    let (server, session, window) =
        open_plan_with_claude(cx, vec![card_text(), (200, "", run), card_text()]);
    assert!(!shows(cx, window, "send-a"), "no routine yet");

    set_up_routine(cx, window, &format!("{}/routines/trig_1/fire", server.url));
    click(cx, window, "send-a");
    assert_eq!(
        label(cx, window, "claude-draft-text"),
        "Fix it\nhttps://github.com/me/app/issues/7\n\nDetails.\n\nMore."
    );
    assert_eq!(sent(&server, 4)["variables"]["id"], "a");
    assert_eq!(server.count(), 5, "nothing went to Claude yet");
    assert!(!shows(cx, window, "sent-a"));

    click(cx, window, "claude-send");
    assert!(!shows(cx, window, "claude-draft"));
    assert!(shows(cx, window, "sent-a"));
    assert!(!shows(cx, window, "sent-b"));
    let request = server.request(5);
    assert!(request.starts_with("POST /routines/trig_1/fire "));
    assert!(
        request
            .to_lowercase()
            .contains("authorization: bearer sk-ant-oat01-secret\r\n")
    );
    let text = "Fix it\nhttps://github.com/me/app/issues/7\n\nDetails.\n\nMore.";
    assert_eq!(sent(&server, 5), json!({"text": text}));

    // Every window knows, and a card opened and closed again goes nowhere.
    let second = another_window(cx, &session);
    assert!(shows(cx, second, "sent-a"));
    click(cx, second, "send-b");
    assert!(shows(cx, second, "claude-draft-text"));
    click(cx, second, "claude-cancel");
    assert!(!shows(cx, second, "claude-draft"));
    assert_eq!(server.count(), 7);
    assert!(!shows(cx, second, "sent-b"));

    // Without the routine no card offers to go.
    click(cx, window, "show-settings");
    click(cx, window, "claude-remove");
    assert!(shows(cx, window, "claude-url"));
    assert!(!shows(cx, second, "send-b"));
}

#[gpui_kit::test]
fn a_card_claude_does_not_take_says_why_and_is_not_marked(cx: &mut TestAppContext) {
    let run = json!({"type": "routine_fire"});
    let (server, _session, window) =
        open_plan_with_claude(cx, vec![card_text(), (401, "", json!({})), (200, "", run)]);
    set_up_routine(cx, window, &format!("{}/routines/trig_1/fire", server.url));
    click(cx, window, "send-a");
    click(cx, window, "claude-send");
    let why = label(cx, window, "claude-problem");
    assert!(why.contains("did not accept the token"), "{why}");
    assert!(
        shows(cx, window, "claude-draft-text"),
        "still there to read"
    );
    assert_eq!(server.count(), 6, "not tried again unasked");

    click(cx, window, "claude-cancel");
    assert!(!shows(cx, window, "sent-a"));

    // The same text goes when the user asks again.
    click(cx, window, "send-a");
    assert!(label(cx, window, "claude-problem").contains("did not load"));
    assert!(!shows(cx, window, "claude-send"), "nothing to send");
    assert_eq!(server.count(), 7);
}

#[gpui_kit::test]
fn a_send_without_an_answer_warns_before_it_is_sent_a_second_time(cx: &mut TestAppContext) {
    let run = json!({"type": "routine_fire"});
    let (server, _session, window) =
        open_plan_with_claude(cx, vec![card_text(), (503, "", json!({})), (200, "", run)]);
    set_up_routine(cx, window, &format!("{}/routines/trig_1/fire", server.url));
    click(cx, window, "send-a");
    click(cx, window, "claude-send");
    let why = label(cx, window, "claude-problem");
    assert!(why.contains("a run may have started"), "{why}");
    assert!(why.contains("claude.ai/code"), "{why}");
    assert!(!shows(cx, window, "claude-send"), "no plain retry");
    assert!(!shows(cx, window, "sent-a"), "not known to have gone");
    assert_eq!(server.count(), 6);

    click(cx, window, "claude-send-again");
    assert!(!shows(cx, window, "claude-draft"));
    assert!(shows(cx, window, "sent-a"));
    assert_eq!(sent(&server, 5), sent(&server, 6));
}

#[gpui_kit::test]
fn a_card_closed_after_no_answer_warns_in_every_window_that_opens_it(cx: &mut TestAppContext) {
    let run = json!({"type": "routine_fire"});
    let answers = vec![
        card_text(),
        (503, "", json!({})),
        card_text(),
        card_text(),
        (200, "", run),
    ];
    let (server, session, window) = open_plan_with_claude(cx, answers);
    set_up_routine(cx, window, &format!("{}/routines/trig_1/fire", server.url));
    click(cx, window, "send-a");
    click(cx, window, "claude-send");
    click(cx, window, "claude-cancel");
    assert!(!shows(cx, window, "claude-draft"));

    // Opened again, here and in another window, the card still says that a
    // run may have started, and has no plain send.
    let second = another_window(cx, &session);
    for window in [window, second] {
        click(cx, window, "send-a");
        assert!(shows(cx, window, "claude-draft-text"));
        let why = label(cx, window, "claude-problem");
        assert!(why.contains("a run may have started"), "{why}");
        assert!(!shows(cx, window, "claude-send"), "no plain send");
        assert!(shows(cx, window, "claude-send-again"));
    }
    assert_eq!(server.count(), 8, "nothing went a second time unasked");

    // Sent a second time from one window, it leaves the dialog of the other
    // with nothing to press.
    click(cx, second, "claude-send-again");
    assert!(!shows(cx, second, "claude-draft"));
    assert!(!shows(cx, window, "claude-draft"));
    assert!(shows(cx, window, "sent-a"));
    assert_eq!(server.count(), 9);
    assert_eq!(sent(&server, 5), sent(&server, 8));
}

#[gpui_kit::test]
fn a_refused_send_can_be_tried_again_from_the_same_card(cx: &mut TestAppContext) {
    let run = json!({"type": "routine_fire"});
    let (server, _session, window) =
        open_plan_with_claude(cx, vec![card_text(), (429, "", json!({})), (200, "", run)]);
    set_up_routine(cx, window, &format!("{}/routines/trig_1/fire", server.url));
    click(cx, window, "send-a");
    click(cx, window, "claude-send");
    let why = label(cx, window, "claude-problem");
    assert!(why.contains("too often this hour"), "{why}");
    assert!(!why.contains("may have started"), "{why}");
    assert!(!shows(cx, window, "claude-send-again"));
    click(cx, window, "claude-send");
    assert!(!shows(cx, window, "claude-draft"));
    assert!(shows(cx, window, "sent-a"));
    assert_eq!(sent(&server, 5), sent(&server, 6));
}

#[gpui_kit::test]
fn a_trigger_anywhere_but_at_claude_is_not_taken(cx: &mut TestAppContext) {
    let (server, _session, window) = open_plan_with_claude(cx, vec![]);
    set_up_routine(cx, window, "https://example.com/routines/trig_1/fire");
    assert!(!shows(cx, window, "send-a"));
    click(cx, window, "show-settings");
    let why = label(cx, window, "claude-settings-problem");
    assert!(why.contains("not a routine's trigger URL"), "{why}");
    assert_eq!(server.count(), 4, "nothing was called");
}

#[gpui_kit::test]
fn the_sample_cards_do_not_offer_to_go_to_claude(cx: &mut TestAppContext) {
    let server = stand_in(vec![]);
    let (session, window) = open_shared(cx, &server, Files::default());
    let claude = Claude::at(format!("{}/routines/", server.url));
    session.update(cx, |session, _| session.use_claude(claude));
    click(cx, window, "sample");
    set_up_routine(cx, window, &format!("{}/routines/trig_1/fire", server.url));
    assert!(shows(cx, window, "card-sign-in"));
    assert!(!shows(cx, window, "send-sign-in"));
    click(cx, window, "show-settings");
    scroll_to_end(cx, window, "settings");
    assert!(shows(cx, window, "claude-connected"));
}

/// A stand-in for the system's credential store, which can refuse what it is
/// asked and can take five seconds to answer.
#[derive(Clone, Default)]
struct Keyring(Rc<KeyringState>);

#[derive(Default)]
struct KeyringState {
    /// The trigger URL or the sign-in it keeps.
    kept: RefCell<Option<String>>,
    refuses: Cell<bool>,
    slow: Cell<bool>,
    /// What it was asked, in the order the asks reached it.
    asked: RefCell<Vec<&'static str>>,
}

impl Keyring {
    /// Keeps a routine's trigger for `session` from now on.
    fn serve(cx: &mut TestAppContext, session: &Entity<Session>) -> Self {
        let keyring = Self::default();
        let store = Rc::new(keyring.clone());
        session.update(cx, |session, _| session.use_routine_store(store));
        keyring
    }

    /// Keeps the sign-in of `session` from now on.
    fn serve_sign_in(cx: &mut TestAppContext, session: &Entity<Session>) -> Self {
        let keyring = Self::default();
        let store = Rc::new(keyring.clone());
        session.update(cx, |session, _| session.use_sign_in_store(store));
        keyring
    }

    fn kept(&self) -> Option<String> {
        self.0.kept.borrow().clone()
    }

    fn asked(&self) -> Vec<&'static str> {
        self.0.asked.borrow().clone()
    }

    fn answer(&self, keep: Option<String>, cx: &mut App) -> Task<Result<(), String>> {
        let state = self.0.clone();
        let ask = if keep.is_some() { "write" } else { "delete" };
        state.asked.borrow_mut().push(ask);
        let wait = state
            .slow
            .get()
            .then(|| cx.background_executor().timer(Duration::from_secs(5)));
        cx.spawn(async move |_| {
            if let Some(wait) = wait {
                wait.await;
            }
            if state.refuses.get() {
                return Err("The keyring is locked.".to_string());
            }
            *state.kept.borrow_mut() = keep;
            Ok(())
        })
    }
}

impl RoutineStore for Keyring {
    fn write(&self, url: &str, _token: &[u8], cx: &mut App) -> Task<Result<(), String>> {
        self.answer(Some(url.to_string()), cx)
    }

    fn delete(&self, cx: &mut App) -> Task<Result<(), String>> {
        self.answer(None, cx)
    }
}

impl SignInStore for Keyring {
    fn read(&self, _: &mut App) -> Task<Result<Option<Vec<u8>>, String>> {
        self.0.asked.borrow_mut().push("read");
        Task::ready(Ok(self.kept().map(String::into_bytes)))
    }

    fn write(&self, secret: &[u8], cx: &mut App) -> Task<Result<(), String>> {
        self.answer(Some(String::from_utf8(secret.to_vec()).unwrap()), cx)
    }

    fn delete(&self, cx: &mut App) -> Task<Result<(), String>> {
        self.answer(None, cx)
    }
}

/// The answers GitHub gives to one sign-in, up to the list of projects.
fn one_sign_in(token: &str) -> Vec<(u16, &'static str, Value)> {
    vec![
        (200, "", code()),
        (200, "", json!({"access_token": token})),
        (200, "", projects()),
    ]
}

#[gpui_kit::test]
fn signing_out_says_when_the_stored_sign_in_stays(cx: &mut TestAppContext) {
    let server = stand_in([one_sign_in("token-1"), one_sign_in("token-2")].concat());
    let (session, window) = open_shared(cx, &server, Files::default());
    let keyring = Keyring::serve_sign_in(cx, &session);
    sign_in(cx, window);
    assert!(keyring.kept().unwrap().contains("token-1"));

    keyring.0.refuses.set(true);
    click(cx, window, "sign-out");
    let problem = label(cx, window, "sign-in-problem");
    assert!(
        problem.starts_with("Your sign-in could not be removed from your system's"),
        "{problem}"
    );
    assert!(problem.contains("The keyring is locked."), "{problem}");
    assert!(keyring.kept().unwrap().contains("token-1"));
    let second = another_window(cx, &session);
    assert_eq!(label(cx, second, "sign-in-problem"), problem);

    // The next sign-in replaces what stayed, and its sign-out removes it.
    keyring.0.refuses.set(false);
    sign_in(cx, window);
    assert!(keyring.kept().unwrap().contains("token-2"));
    click(cx, window, "sign-out");
    assert_eq!(keyring.kept(), None);
    assert!(!shows(cx, window, "sign-in-problem"));
}

#[gpui_kit::test]
fn a_sign_in_still_being_stored_at_sign_out_is_removed_after_it(cx: &mut TestAppContext) {
    let server = stand_in(one_sign_in("token-1"));
    let (session, window) = open_shared(cx, &server, Files::default());
    let keyring = Keyring::serve_sign_in(cx, &session);
    keyring.0.slow.set(true);
    sign_in(cx, window);
    click(cx, window, "sign-out");
    assert!(shows(cx, window, "sign-in"));
    assert_eq!(keyring.asked(), ["write"], "the removal waits its turn");
    assert_eq!(keyring.kept(), None, "not stored yet");

    wait(cx, 5);
    assert_eq!(keyring.asked(), ["write", "delete"]);
    assert!(keyring.kept().unwrap().contains("token-1"));

    wait(cx, 5);
    assert_eq!(keyring.kept(), None, "the removal came last");
    assert!(!shows(cx, window, "sign-in-problem"));
}

/// Starts Kitban with its sign-in in `keyring`, before it asks for anything.
fn launch_with(
    cx: &mut TestAppContext,
    server: &StandIn,
    files: &Files,
    keyring: &Keyring,
) -> (Entity<Session>, WindowHandle<Root>) {
    cx.update(gpui_kit::init);
    let (github, files) = (server.github.clone(), files.clone());
    let store = Rc::new(keyring.clone());
    let session = cx.update(|cx| {
        cx.new(|cx| {
            let mut session = Session::new(github, files, date(2027, 3, 10), cx);
            session.use_sign_in_store(store);
            session
        })
    });
    let window = another_window(cx, &session);
    (session, window)
}

/// Closes the last window and ends the session with all it waits for, as the
/// end of the process does.
fn quit(cx: &mut TestAppContext, session: Entity<Session>, window: WindowHandle<Root>) {
    let ended = session.downgrade();
    drop(session);
    close(cx, window);
    assert!(ended.upgrade().is_none(), "nothing keeps the session");
}

fn with_projects(folder: &Path) -> Files {
    Files {
        projects: Some(ProjectsFile::new(folder.join("kitban/projects.json"))),
        ..Files::default()
    }
}

#[gpui_kit::test]
fn a_sign_out_that_kitban_closed_on_is_told_and_finished_at_the_next_launch(
    cx: &mut TestAppContext,
) {
    const UNFINISHED: &str = "Kitban closed before it had fully signed you out.";
    let folder = tempfile::tempdir().unwrap();
    let files = with_projects(folder.path());
    let server = stand_in(one_sign_in("token-1"));
    let keyring = Keyring::default();
    let (session, window) = launch_with(cx, &server, &files, &keyring);
    sign_in(cx, window);
    keyring.0.slow.set(true);
    click(cx, window, "sign-out");
    quit(cx, session, window);
    wait(cx, 5);
    let kept = keyring.kept().unwrap();
    assert!(kept.contains("token-1"), "the removal ended with Kitban");

    // The next launch says so too if this one closes as early. Neither uses
    // the sign-in, although it is there.
    keyring.0.asked.borrow_mut().clear();
    for _ in 0..2 {
        let (session, window) = launch_with(cx, &server, &files, &keyring);
        assert!(shows(cx, window, "sign-in"));
        let problem = label(cx, window, "sign-in-problem");
        assert!(problem.starts_with(UNFINISHED), "{problem}");
        assert!(keyring.kept().is_some());
        assert!(!keyring.asked().contains(&"read"));
        quit(cx, session, window);
    }

    let (session, window) = launch_with(cx, &server, &files, &keyring);
    wait(cx, 5);
    assert_eq!(keyring.kept(), None);
    quit(cx, session, window);
    let (_session, window) = launch_with(cx, &server, &files, &keyring);
    assert!(shows(cx, window, "sign-in"));
    assert!(!shows(cx, window, "sign-in-problem"), "all is done");
}

const UNNOTED: &str = "Your system has not removed your stored sign-in yet.";

#[gpui_kit::test]
fn a_sign_out_the_next_launch_cannot_learn_of_says_so_until_the_store_answers(
    cx: &mut TestAppContext,
) {
    let folder = tempfile::tempdir().unwrap();
    let files = with_projects(folder.path());
    let server = stand_in([one_sign_in("token-1"), one_sign_in("token-2")].concat());
    let keyring = Keyring::default();
    let (session, window) = launch_with(cx, &server, &files, &keyring);
    sign_in(cx, window);

    // A file where the folder belongs keeps the note from being written.
    let kitban = folder.path().join("kitban");
    let block = || {
        if kitban.exists() {
            std::fs::remove_dir_all(&kitban).unwrap();
        }
        std::fs::write(&kitban, "").unwrap();
    };
    block();
    keyring.0.slow.set(true);
    click(cx, window, "sign-out");
    let problem = label(cx, window, "sign-in-problem");
    let (others, unnoted) = problem.split_once(UNNOTED).expect(&problem);
    assert!(
        others.contains("Another open copy of Kitban may keep your projects"),
        "beside the other problems: {problem}"
    );
    assert!(unnoted.contains("projects.removing-sign-in: "), "{problem}");
    let second = another_window(cx, &session);
    assert_eq!(label(cx, second, "sign-in-problem"), problem);

    wait(cx, 5);
    assert_eq!(keyring.kept(), None);
    assert_eq!(label(cx, window, "sign-in-problem"), others.trim_end());

    // It goes with a refusal too, and when the file can be written again.
    std::fs::remove_file(&kitban).unwrap();
    keyring.0.slow.set(false);
    sign_in(cx, window);
    block();
    keyring.0.slow.set(true);
    keyring.0.refuses.set(true);
    click(cx, window, "sign-out");
    assert!(label(cx, window, "sign-in-problem").contains(UNNOTED));
    std::fs::remove_file(&kitban).unwrap();
    wait(cx, 5);
    let problem = label(cx, window, "sign-in-problem");
    assert!(!problem.contains(UNNOTED), "{problem}");
    assert!(problem.contains("The keyring is locked."), "{problem}");
}

#[gpui_kit::test]
fn a_sign_out_the_next_launch_learns_of_anyway_does_not_warn(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let files = with_projects(folder.path());
    let server = stand_in(one_sign_in("token-1"));
    let keyring = Keyring::default();
    let (session, window) = launch_with(cx, &server, &files, &keyring);
    sign_in(cx, window);
    // Not a file that can be written, but the next launch only looks for it.
    std::fs::create_dir_all(folder.path().join("kitban/projects.removing-sign-in")).unwrap();
    keyring.0.slow.set(true);
    click(cx, window, "sign-out");
    assert!(shows(cx, window, "sign-in"));
    assert!(!shows(cx, window, "sign-in-problem"));
    quit(cx, session, window);

    let (_session, window) = launch_with(cx, &server, &files, &keyring);
    let problem = label(cx, window, "sign-in-problem");
    assert!(problem.starts_with("Kitban closed before"), "{problem}");
    assert!(!problem.contains(UNNOTED), "{problem}");
}

#[gpui_kit::test]
fn an_earlier_answer_does_not_hide_a_removal_that_still_waits(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let files = with_projects(folder.path());
    let server = stand_in([one_sign_in("token-1"), one_sign_in("token-2")].concat());
    let keyring = Keyring::default();
    let (session, window) = launch_with(cx, &server, &files, &keyring);
    keyring.0.slow.set(true);
    // Each sign-in takes the five seconds that the store takes for one answer.
    sign_in(cx, window);
    click(cx, window, "sign-out");
    sign_in(cx, window);
    click(cx, window, "sign-out");
    wait(cx, 5);
    wait(cx, 5);
    assert_eq!(
        keyring.asked(),
        ["read", "write", "delete", "write", "delete"]
    );
    assert!(keyring.kept().unwrap().contains("token-2"));
    quit(cx, session, window);

    let (_session, window) = launch_with(cx, &server, &files, &keyring);
    assert!(shows(cx, window, "sign-in-problem"));
    wait(cx, 5);
    assert_eq!(keyring.kept(), None);
}

#[gpui_kit::test]
fn a_refused_removal_is_told_once_and_not_again_at_the_next_launch(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let files = with_projects(folder.path());
    let answers = [one_sign_in("token-1"), vec![(200, "", projects())]];
    let server = stand_in(answers.concat());
    let keyring = Keyring::default();
    let (session, window) = launch_with(cx, &server, &files, &keyring);
    sign_in(cx, window);
    keyring.0.refuses.set(true);
    click(cx, window, "sign-out");
    assert!(shows(cx, window, "sign-in-problem"));
    quit(cx, session, window);

    // It was told that it may be signed in, and is.
    let (_session, window) = launch_with(cx, &server, &files, &keyring);
    assert!(!shows(cx, window, "sign-in-problem"));
    assert!(shows(cx, window, "project-P1"));
}

#[gpui_kit::test]
fn a_note_of_a_sign_out_that_stayed_does_not_end_a_later_sign_in(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let files = with_projects(folder.path());
    let note = folder.path().join("kitban/projects.removing-sign-in");
    let answers = [
        one_sign_in("token-1"),
        one_sign_in("token-2"),
        vec![(200, "", projects())],
    ];
    let server = stand_in(answers.concat());
    let keyring = Keyring::default();
    let (session, window) = launch_with(cx, &server, &files, &keyring);
    sign_in(cx, window);
    keyring.0.slow.set(true);
    click(cx, window, "sign-out");
    // A folder cannot be removed as a file, so the note stays at first.
    std::fs::remove_file(&note).unwrap();
    std::fs::create_dir(&note).unwrap();
    wait(cx, 5);
    assert_eq!(keyring.kept(), None);
    assert!(note.exists());
    std::fs::remove_dir(&note).unwrap();
    std::fs::write(&note, "").unwrap();

    keyring.0.slow.set(false);
    sign_in(cx, window);
    assert!(!note.exists());
    quit(cx, session, window);
    let (_session, window) = launch_with(cx, &server, &files, &keyring);
    assert!(shows(cx, window, "project-P1"), "still signed in");
    assert!(keyring.kept().unwrap().contains("token-2"));
}

#[gpui_kit::test]
fn a_routine_the_store_does_not_delete_is_not_shown_as_removed(cx: &mut TestAppContext) {
    let (server, session, window) = open_plan_with_claude(cx, vec![]);
    let keyring = Keyring::serve(cx, &session);
    let url = format!("{}/routines/trig_1/fire", server.url);
    set_up_routine(cx, window, &url);
    assert_eq!(keyring.kept(), Some(url.clone()));
    click(cx, window, "show-settings");
    assert!(!shows(cx, window, "claude-store-problem"));

    keyring.0.refuses.set(true);
    click(cx, window, "claude-remove");
    assert!(shows(cx, window, "claude-connected"), "still set up");
    let why = label(cx, window, "claude-store-problem");
    assert!(why.contains("was not removed"), "{why}");
    assert!(why.contains("The keyring is locked."), "{why}");
    assert_eq!(keyring.kept(), Some(url));
    let second = another_window(cx, &session);
    assert!(shows(cx, second, "send-a"), "cards still go to it");

    // The same button removes it once the store lets it.
    keyring.0.refuses.set(false);
    click(cx, window, "claude-remove");
    assert!(shows(cx, window, "claude-url"));
    assert!(!shows(cx, window, "claude-store-problem"));
    assert_eq!(keyring.kept(), None);
    assert!(!shows(cx, second, "send-a"));
}

#[gpui_kit::test]
fn a_routine_the_store_does_not_keep_says_how_long_it_lasts(cx: &mut TestAppContext) {
    let (server, session, window) = open_plan_with_claude(cx, vec![]);
    let keyring = Keyring::serve(cx, &session);
    keyring.0.refuses.set(true);
    set_up_routine(cx, window, &format!("{}/routines/trig_1/fire", server.url));
    assert_eq!(keyring.kept(), None);
    assert!(shows(cx, window, "send-a"), "it works until Kitban closes");

    click(cx, window, "show-settings");
    assert!(shows(cx, window, "claude-connected"));
    let why = label(cx, window, "claude-store-problem");
    assert!(why.contains("lasts only until Kitban closes"), "{why}");
    assert!(why.contains("The keyring is locked."), "{why}");
}

#[gpui_kit::test]
fn a_routine_is_saved_or_removed_only_once_the_store_has_answered(cx: &mut TestAppContext) {
    let (server, session, window) = open_plan_with_claude(cx, vec![]);
    let keyring = Keyring::serve(cx, &session);
    keyring.0.slow.set(true);
    set_up_routine(cx, window, &format!("{}/routines/trig_1/fire", server.url));
    assert!(!shows(cx, window, "send-a"), "not saved yet");
    click(cx, window, "show-settings");
    assert!(shows(cx, window, "claude-url"));
    // A second press while the store is busy asks for nothing more.
    click(cx, window, "claude-connect");
    wait(cx, 5);
    assert!(shows(cx, window, "claude-connected"));
    assert!(keyring.kept().is_some());

    click(cx, window, "claude-remove");
    click(cx, window, "claude-remove");
    assert!(shows(cx, window, "claude-connected"), "not removed yet");
    assert!(keyring.kept().is_some());
    wait(cx, 5);
    assert!(shows(cx, window, "claude-url"));
    assert_eq!(keyring.kept(), None);
    wait(cx, 5);
    assert!(
        shows(cx, window, "claude-url"),
        "the second press did nothing"
    );
    assert!(!shows(cx, window, "claude-store-problem"));
}

#[gpui_kit::test]
fn a_refusal_that_arrives_after_the_dialog_was_closed_is_still_told(cx: &mut TestAppContext) {
    let (server, _session, window) =
        open_plan_with_claude(cx, vec![card_text(), (401, "", json!({}))]);
    set_up_routine(cx, window, &format!("{}/routines/trig_1/fire", server.url));
    click(cx, window, "send-a");
    // Both presses before anything runs, so the answer is still on its way.
    for id in ["claude-send", "claude-cancel"] {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
    }
    cx.run_until_parked();

    assert!(!shows(cx, window, "claude-draft"));
    assert!(!shows(cx, window, "sent-a"));
    let why = label(cx, window, "claude-unsent");
    assert!(why.contains("was not sent to Claude"), "{why}");
    assert!(why.contains("did not accept the token"), "{why}");
    click(cx, window, "claude-unsent-dismiss");
    assert!(!shows(cx, window, "claude-unsent"));
}

#[gpui_kit::test]
fn the_timeline_moves_on_to_a_new_day(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let server = stand_in(vec![]);
    let github = server.github.clone();
    let today = Rc::new(Cell::new(date(2027, 3, 10)));
    let session = cx.new(|cx| Session::new(github, Files::default(), today.get(), cx));
    let clock = today.clone();
    session.update(cx, |session, cx| {
        session.follow_clock(move || clock.get(), cx)
    });
    let open = |cx: &mut TestAppContext| {
        let session = session.clone();
        cx.open_window(size(px(1280.), px(720.)), |window, cx| {
            Root::new(cx.new(|cx| SessionWindow::new(session, cx)), window, cx)
        })
    };
    // How far the start of a sample card is from the today marker, in days.
    let from_today = |cx: &mut TestAppContext, window: WindowHandle<Root>| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let day = window.find("timeline-today").bounds();
            (window.find("bar-drag").bounds().left() - day.left()) / day.size.width
        })
        .unwrap()
    };
    let window = open(cx);
    cx.run_until_parked();
    click(cx, window, "sample");
    click(cx, window, "show-timeline");
    assert_eq!(from_today(cx, window), -3.);

    today.set(date(2027, 3, 11));
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(from_today(cx, window), -4.);

    // A window opened before the next look at the clock has the new day too.
    today.set(date(2027, 3, 12));
    let second = open(cx);
    click(cx, second, "show-timeline");
    assert_eq!(from_today(cx, second), -5.);
    assert_eq!(from_today(cx, window), -5.);
}
