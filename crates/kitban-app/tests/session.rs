//! Signs in and opens a project against a stand-in GitHub.

#[path = "../../kitban-github/tests/stand_in/mod.rs"]
mod stand_in;

use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, WindowHandle, px, size};
use jiff::civil::date;
use kitban_app::Session;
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
                item("draft", json!({"__typename": "DraftIssue", "title": "Idea"})),
                item("secret", Value::Null),
            ],
        },
    }}})
}

fn open(cx: &mut TestAppContext, server: &StandIn) -> WindowHandle<Root> {
    cx.update(gpui_kit::init);
    let github = server.github.clone();
    let window = cx.open_window(size(px(1280.), px(720.)), |window, cx| {
        let session = cx.new(|cx| Session::new(github, date(2027, 3, 10), cx));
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
    assert!(shows(cx, window, "failed-projects"));
}
