//! Runs the client against a stand-in GitHub on a local port.

mod stand_in;

use jiff::{SignedDuration, Timestamp, civil::date};
use kitban_core::{DateSource, DateSpan, ItemKind, ProjectId, StatusId};
use kitban_github::{Access, Error, Poll, Token};
use serde_json::{Value, json};
use stand_in::stand_in;

fn token() -> Token {
    serde_json::from_value(json!({
        "access_token": "secret-access",
        "refresh_token": "secret-refresh",
        "expires_at": null,
        "private_items": false,
    }))
    .unwrap()
}

fn code() -> Value {
    json!({
        "device_code": "device-1",
        "user_code": "ABCD-1234",
        "verification_uri": "https://github.com/login/device",
        "expires_in": 900,
        "interval": 5,
    })
}

#[test]
fn sign_in_waits_slows_down_and_then_returns_an_expiring_token() {
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"error": "authorization_pending"})),
        (200, "", json!({"error": "slow_down", "interval": 10})),
        (
            200,
            "",
            json!({"access_token": "a", "refresh_token": "r", "expires_in": 28800, "token_type": "bearer"}),
        ),
    ]);
    let mut code = server.github.start_sign_in(Access::Boards).unwrap();
    assert_eq!(code.user_code, "ABCD-1234");
    assert!(server.request(0).contains("client_id=client-1"));
    assert!(
        !server.request(0).contains("repo"),
        "asks for no code access"
    );

    assert!(matches!(
        server.github.poll_sign_in(&mut code),
        Ok(Poll::Pending)
    ));
    assert_eq!(code.interval().as_secs(), 5);
    assert!(matches!(
        server.github.poll_sign_in(&mut code),
        Ok(Poll::Pending)
    ));
    assert_eq!(code.interval().as_secs(), 10);

    let Ok(Poll::Approved(token)) = server.github.poll_sign_in(&mut code) else {
        panic!("the third poll grants a token");
    };
    let now = Timestamp::now();
    assert!(!token.needs_refresh(now));
    assert!(token.needs_refresh(now + SignedDuration::from_hours(8)));
}

#[test]
fn sign_in_reports_a_refusal_and_an_expired_code() {
    let server = stand_in(vec![
        (200, "", code()),
        (200, "", json!({"error": "access_denied"})),
        (200, "", json!({"error": "expired_token"})),
    ]);
    let mut code = server.github.start_sign_in(Access::PrivateItems).unwrap();
    let mut poll = || server.github.poll_sign_in(&mut code).err().unwrap();
    assert!(matches!(poll(), Error::AccessDenied));
    assert!(matches!(poll(), Error::CodeExpired));
}

#[test]
fn a_dead_refresh_token_means_signing_in_again() {
    let server = stand_in(vec![(200, "", json!({"error": "bad_refresh_token"}))]);
    let error = server.github.refresh(&token()).unwrap_err();
    assert!(matches!(error, Error::Unauthorized));
    assert!(server.request(0).contains("refresh_token=secret-refresh"));
}

#[test]
fn a_token_does_not_print_its_secrets() {
    assert!(!format!("{:?}", token()).contains("secret"));
}

fn summary(id: &str, closed: bool) -> Value {
    json!({"id": id, "title": id, "closed": closed})
}

fn connection(nodes: Vec<Value>) -> Value {
    json!({"pageInfo": {"hasNextPage": false}, "nodes": nodes})
}

#[test]
fn a_blocked_organization_does_not_hide_the_other_projects() {
    let server = stand_in(vec![(
        200,
        "",
        json!({
            "data": {"viewer": {
                "login": "me",
                "projectsV2": connection(vec![summary("mine", false), summary("old", true)]),
                "organizations": connection(vec![
                    Value::Null,
                    json!({"login": "open-org", "projectsV2": connection(vec![summary("ours", false)])}),
                ]),
            }},
            "errors": [{"message": "the `strict` organization has enabled OAuth App access restrictions"}],
        }),
    )]);
    let list = server.github.list_projects(&token()).unwrap();
    let projects: Vec<_> = list
        .projects
        .iter()
        .map(|project| (project.owner.as_str(), project.title.as_str()))
        .collect();
    assert_eq!(projects, [("me", "mine"), ("open-org", "ours")]);
    assert_eq!(list.warnings.len(), 1);
    assert!(list.warnings[0].contains("strict"));
    assert!(
        server
            .request(0)
            .to_lowercase()
            .contains("authorization: bearer secret-access")
    );
}

fn page(next: Option<&str>, nodes: Vec<Value>) -> Value {
    json!({"data": {"node": {
        "__typename": "ProjectV2",
        "id": "P1",
        "title": "Plan",
        "field": {
            "__typename": "ProjectV2SingleSelectField",
            "options": [{"id": "s1", "name": "Todo"}, {"id": "s2", "name": "Done"}],
        },
        "items": {
            "pageInfo": {"hasNextPage": next.is_some(), "endCursor": next},
            "nodes": nodes,
        },
    }}})
}

#[test]
fn a_project_loads_across_pages_with_dates_and_hidden_items() {
    let issue = json!({
        "id": "i1",
        "status": {"__typename": "ProjectV2ItemFieldSingleSelectValue", "optionId": "s2"},
        "fieldValues": {"nodes": [
            {"__typename": "ProjectV2ItemFieldTextValue"},
            {"__typename": "ProjectV2ItemFieldIterationValue", "startDate": "2027-01-04", "duration": 7},
        ]},
        "content": {
            "__typename": "Issue",
            "title": "Fix it",
            "number": 7,
            "repository": {"nameWithOwner": "me/app"},
            "assignees": {"nodes": [{"login": "ada"}, null]},
            "labels": {"nodes": [{"name": "bug"}]},
            "issueFieldValues": {"nodes": [{
                "__typename": "IssueFieldDateValue",
                "value": "2027-02-01",
                "field": {"__typename": "IssueFieldDate", "name": "Start date"},
            }]},
        },
    });
    let hidden = json!({"id": "i2", "status": null, "fieldValues": {"nodes": []}, "content": null});
    let draft = json!({
        "id": "i3",
        "status": null,
        "fieldValues": {"nodes": []},
        "content": {"__typename": "DraftIssue", "title": "Idea", "assignees": {"nodes": []}},
    });
    let server = stand_in(vec![
        (200, "", page(Some("next-page"), vec![issue, hidden])),
        (200, "", page(None, vec![draft])),
    ]);

    let loaded = server
        .github
        .load_project(&token(), &ProjectId("P1".into()))
        .unwrap();
    assert!(server.request(1).contains("next-page"));
    assert_eq!(loaded.hidden_items, 1);
    assert_eq!(loaded.project.statuses.len(), 2);

    let [issue, draft] = loaded.project.items.as_slice() else {
        panic!("both visible items load");
    };
    assert_eq!(issue.kind, ItemKind::Issue);
    assert_eq!(issue.reference.as_deref(), Some("me/app#7"));
    assert_eq!(issue.assignees, ["ada"]);
    assert_eq!(issue.labels, ["bug"]);
    assert_eq!(issue.status, Some(StatusId("s2".into())));
    assert_eq!(
        issue.dates,
        Some(DateSpan {
            start: date(2027, 1, 4),
            end: date(2027, 1, 10),
            source: DateSource::ProjectIteration,
        })
    );
    assert_eq!(
        (draft.kind, draft.status.as_ref(), draft.dates),
        (ItemKind::Draft, None, None)
    );
}

#[test]
fn failures_say_what_went_wrong() {
    let server = stand_in(vec![
        (401, "", json!({"message": "Bad credentials"})),
        (403, "X-RateLimit-Remaining: 0\r\n", json!({})),
        (
            200,
            "",
            json!({"data": null, "errors": [{"message": "slow", "extensions": {"code": "RATE_LIMITED"}}]}),
        ),
        (502, "", json!({})),
        (
            200,
            "",
            json!({"data": {"node": null}, "errors": [{"message": "Could not resolve"}]}),
        ),
    ]);
    let load = || {
        server
            .github
            .load_project(&token(), &ProjectId("P1".into()))
            .unwrap_err()
    };
    assert!(matches!(load(), Error::Unauthorized));
    assert!(matches!(load(), Error::RateLimited));
    assert!(matches!(load(), Error::RateLimited));
    assert!(matches!(load(), Error::Status(502)));
    assert!(matches!(load(), Error::Refused(message) if message == "Could not resolve"));
}
