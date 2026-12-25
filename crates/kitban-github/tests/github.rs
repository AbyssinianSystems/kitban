//! Runs the client against a stand-in GitHub on a local port.

mod stand_in;

use jiff::{SignedDuration, Timestamp, civil::date};
use kitban_core::{
    DateSource, DateSpan, ItemId, ItemKind, Move, ProjectId, StatusChange, StatusId,
};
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
    let mut code = server.github.start_sign_in(Access::default()).unwrap();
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
    let mut code = server.github.start_sign_in(Access::default()).unwrap();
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
fn a_sign_in_asks_for_and_reports_the_access_it_needs() {
    for (private_items, move_items, scopes, granted) in [
        (
            false,
            false,
            "read:project read:org offline_access",
            "read:project,read:org",
        ),
        (
            true,
            false,
            "read:project read:org offline_access repo",
            "read:project,repo",
        ),
        (
            false,
            true,
            "project read:org offline_access",
            "project,read:org",
        ),
        (
            true,
            true,
            "project read:org offline_access repo",
            "project,repo",
        ),
    ] {
        let access = Access {
            private_items,
            move_items,
        };
        let server = stand_in(vec![
            (200, "", code()),
            (200, "", json!({"access_token": "a", "scope": granted})),
        ]);
        let mut code = server.github.start_sign_in(access).unwrap();
        let asked = server
            .request(0)
            .replace("%3A", ":")
            .replace('+', " ")
            .replace("%20", " ");
        assert!(asked.ends_with(&format!("scope={scopes}")), "{asked}");
        let Ok(Poll::Approved(token)) = server.github.poll_sign_in(&mut code) else {
            panic!("the poll grants a token");
        };
        assert_eq!(token.access(), access);
    }
}

#[test]
fn a_sign_in_kept_from_before_moves_cannot_move() {
    assert_eq!(token().access(), Access::default());
}

#[test]
fn a_refresh_keeps_the_access_unless_github_names_another() {
    let access = Access {
        private_items: true,
        move_items: true,
    };
    let mut kept = serde_json::to_value(token()).unwrap();
    kept["private_items"] = true.into();
    kept["move_items"] = true.into();
    let kept: Token = serde_json::from_value(kept).unwrap();
    let server = stand_in(vec![
        (200, "", json!({"access_token": "b", "scope": ""})),
        (
            200,
            "",
            json!({"access_token": "c", "scope": "read:project"}),
        ),
    ]);
    assert_eq!(server.github.refresh(&kept).unwrap().access(), access);
    assert_eq!(
        server.github.refresh(&kept).unwrap().access(),
        Access::default()
    );
}

fn change(status: Option<StatusChange>, after: Option<&str>) -> Move {
    Move {
        project: ProjectId("P1".into()),
        item: ItemId("i1".into()),
        status,
        after: after.map(|after| ItemId(after.into())),
    }
}

#[test]
fn a_move_sends_the_status_and_the_place_together() {
    let done = || (200, "", json!({"data": {}}));
    let server = stand_in(vec![done(), done(), done()]);
    let status = StatusChange::Set(StatusId("s2".into()));
    for (change, field) in [
        (change(Some(status), Some("i2")), Some("F1")),
        (change(Some(StatusChange::Clear), None), Some("F1")),
        (change(None, Some("i2")), None),
    ] {
        server.github.move_item(&token(), &change, field).unwrap();
    }
    let sent = |index: usize| -> Value {
        let request = server.request(index);
        serde_json::from_str(&request[request.find('{').unwrap()..]).unwrap()
    };
    assert_eq!(sent(0)["operationName"], "SetStatus");
    assert_eq!(
        sent(0)["variables"],
        json!({"project": "P1", "item": "i1", "after": "i2", "field": "F1", "status": "s2"})
    );
    assert_eq!(sent(1)["operationName"], "ClearStatus");
    assert_eq!(
        sent(1)["variables"],
        json!({"project": "P1", "item": "i1", "after": null, "field": "F1"})
    );
    assert_eq!(sent(2)["operationName"], "PlaceItem");
    assert_eq!(
        sent(2)["variables"],
        json!({"project": "P1", "item": "i1", "after": "i2"})
    );
}

#[test]
fn a_move_that_github_only_half_made_is_a_failure() {
    let server = stand_in(vec![(
        200,
        "",
        json!({
            "data": {
                "updateProjectV2ItemFieldValue": {"clientMutationId": null},
                "updateProjectV2ItemPosition": null,
            },
            "errors": [{"message": "No such item"}],
        }),
    )]);
    let status = Some(StatusChange::Set(StatusId("s2".into())));
    let error = server
        .github
        .move_item(&token(), &change(status, Some("gone")), Some("F1"))
        .unwrap_err();
    assert!(matches!(error, Error::Refused(message) if message == "No such item"));
}

#[test]
fn a_status_cannot_change_before_its_field_has_loaded() {
    let server = stand_in(vec![]);
    let clear = change(Some(StatusChange::Clear), None);
    let error = server.github.move_item(&token(), &clear, None).unwrap_err();
    assert!(matches!(error, Error::NoStatusField));
    assert_eq!(server.count(), 0);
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
            "id": "F1",
            "options": [{"id": "s1", "name": "Todo"}, {"id": "s2", "name": "Done"}],
        },
        "items": {
            "totalCount": nodes.len(),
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
            "state": "CLOSED",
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
    assert_eq!(loaded.status_field.as_deref(), Some("F1"));

    let [issue, draft] = loaded.project.items.as_slice() else {
        panic!("both visible items load");
    };
    assert_eq!(issue.kind, ItemKind::Issue);
    assert_eq!(issue.reference.as_deref(), Some("me/app#7"));
    assert_eq!(issue.assignees, ["ada"]);
    assert_eq!(issue.labels, ["bug"]);
    assert!(issue.closed && !draft.closed);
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

fn hidden_item(id: &str) -> Value {
    json!({"id": id, "status": null, "fieldValues": {"nodes": []}, "content": null})
}

#[test]
fn a_page_github_could_not_finish_fails_the_load() {
    let mut partial = page(None, vec![Value::Null, hidden_item("i2"), Value::Null]);
    partial["errors"] = json!([{"message": "Something went wrong while executing your query."}]);
    // The whole list of items left out, not only some of them.
    let mut no_list = page(None, vec![]);
    no_list["data"]["node"]["items"]["nodes"] = Value::Null;
    no_list["errors"] = partial["errors"].clone();
    let server = stand_in(vec![
        (200, "", page(Some("next-page"), vec![hidden_item("i1")])),
        (200, "", partial),
        (200, "", no_list),
    ]);

    for _ in 0..2 {
        let error = server
            .github
            .load_project(&token(), &ProjectId("P1".into()))
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Refused(message) if message == "Something went wrong while executing your query."
        ));
    }
}

#[test]
fn a_page_that_does_not_say_where_the_next_one_starts_fails_the_load() {
    let mut lost = page(Some("next-page"), vec![hidden_item("i1")]);
    lost["data"]["node"]["items"]["pageInfo"]["endCursor"] = Value::Null;
    let server = stand_in(vec![(200, "", lost)]);

    let error = server
        .github
        .load_project(&token(), &ProjectId("P1".into()))
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "GitHub sent an answer Kitban does not understand: \
         the project has more items, but not where they start"
    );
}

#[test]
fn a_page_that_leads_back_to_one_already_loaded_fails_the_load() {
    // The next page each answer names: the one just asked for, or an earlier one.
    for cursors in [vec!["a", "a"], vec!["a", "b", "a"]] {
        let answers = cursors
            .iter()
            .map(|next| (200, "", page(Some(next), vec![hidden_item("i1")])))
            .collect();
        let server = stand_in(answers);

        let error = server
            .github
            .load_project(&token(), &ProjectId("P1".into()))
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "GitHub sent an answer Kitban does not understand: \
             the project has more items, but the next page is one it already sent",
            "{cursors:?}"
        );
    }
}

#[test]
fn an_item_on_two_pages_loads_once_as_the_later_page_has_it() {
    let draft = |id: &str, status: &str| {
        json!({
            "id": id,
            "status": {"__typename": "ProjectV2ItemFieldSingleSelectValue", "optionId": status},
            "fieldValues": {"nodes": []},
            "content": {"__typename": "DraftIssue", "title": id, "assignees": {"nodes": []}},
        })
    };
    let first = vec![draft("i1", "s1"), hidden_item("h1"), draft("i2", "s1")];
    let second = vec![draft("i3", "s1"), draft("i1", "s2"), hidden_item("h1")];
    let server = stand_in(vec![
        (200, "", page(Some("next-page"), first)),
        (200, "", page(None, second)),
    ]);

    let loaded = server
        .github
        .load_project(&token(), &ProjectId("P1".into()))
        .unwrap();
    let items: Vec<_> = loaded
        .project
        .items
        .iter()
        .map(|item| (item.id.0.as_str(), item.status.as_ref().unwrap().0.as_str()))
        .collect();
    assert_eq!(items, [("i2", "s1"), ("i3", "s1"), ("i1", "s2")]);
    assert_eq!(loaded.hidden_items, 1);
}

#[test]
fn an_item_that_moves_to_an_earlier_page_while_loading_is_said_to_be_missing() {
    // How many items GitHub says there are with each page, and whether one of
    // them may be on neither.
    let cases = [
        ([3, 3], false),
        ([4, 4], true),
        // One was added at the top after the first page.
        ([3, 4], true),
        // One that the first page has was deleted after it.
        ([4, 3], true),
    ];
    for (totals, may_miss_items) in cases {
        let mut first = page(
            Some("next-page"),
            vec![hidden_item("i1"), hidden_item("i2")],
        );
        let mut second = page(None, vec![hidden_item("i3")]);
        first["data"]["node"]["items"]["totalCount"] = json!(totals[0]);
        second["data"]["node"]["items"]["totalCount"] = json!(totals[1]);
        let server = stand_in(vec![(200, "", first), (200, "", second)]);
        let loaded = server
            .github
            .load_project(&token(), &ProjectId("P1".into()))
            .unwrap();
        assert!(server.request(0).contains("totalCount"));
        assert_eq!(loaded.may_miss_items, may_miss_items, "{totals:?}");
        assert_eq!(loaded.hidden_items, 3);
    }
}

#[test]
fn an_error_that_nulls_part_of_a_project_fails_the_load() {
    let draft = json!({
        "id": "i1",
        "status": {"__typename": "ProjectV2ItemFieldSingleSelectValue", "optionId": "s2"},
        "fieldValues": {"nodes": []},
        "content": {"__typename": "DraftIssue", "title": "Idea", "assignees": {"nodes": []}},
    });
    let whole = page(None, vec![draft]);
    let item = "/data/node/items/nodes/0";
    let failed = "Something went wrong while executing your query.";
    // What is null, and the type and path GitHub gives for it, if any.
    let cases = [
        (vec![format!("{item}/status")], None, json!(null)),
        (vec![format!("{item}/fieldValues/nodes")], None, json!(null)),
        (vec!["/data/node/field".into()], None, json!(null)),
        (vec![format!("{item}/content")], None, json!(null)),
        // The path alone does not make it on purpose.
        (
            vec![format!("{item}/content")],
            Some("RESOURCE_LIMITS_EXCEEDED"),
            json!(["node", "items", "nodes", 0, "content"]),
        ),
        // Nor does the type alone, for what is not an item's content.
        (
            vec![format!("{item}/status")],
            Some("FORBIDDEN"),
            json!(["node", "items", "nodes", 0, "status"]),
        ),
        (
            vec!["/data/node/field".into()],
            Some("FORBIDDEN"),
            json!(["node", "field"]),
        ),
        // The content is withheld, but the status is a failure.
        (
            vec![format!("{item}/content"), format!("{item}/status")],
            None,
            json!(["node", "items", "nodes", 0, "status"]),
        ),
    ];
    for (nulls, kind, path) in cases {
        let mut partial = whole.clone();
        for null in &nulls {
            *partial.pointer_mut(null).unwrap() = Value::Null;
        }
        let mut error = json!({"message": failed});
        if let Some(kind) = kind {
            error["type"] = json!(kind);
        }
        if !path.is_null() {
            error["path"] = path;
        }
        let mut errors = vec![error];
        if nulls.len() > 1 {
            errors.push(json!({
                "type": "FORBIDDEN",
                "path": ["node", "items", "nodes", 0, "content"],
                "message": "Resource not accessible",
            }));
        }
        partial["errors"] = json!(errors);
        let server = stand_in(vec![(200, "", partial)]);
        let result = server
            .github
            .load_project(&token(), &ProjectId("P1".into()));
        assert!(
            matches!(&result, Err(Error::Refused(message)) if message == failed),
            "{nulls:?} {kind:?}: {result:?}"
        );
    }
}

#[test]
fn items_github_withholds_are_hidden_even_when_it_says_why() {
    // One item without its content, and one left out whole.
    let mut withheld = page(None, vec![hidden_item("i1"), Value::Null]);
    withheld["errors"] = json!([
        {
            "type": "FORBIDDEN",
            "path": ["node", "items", "nodes", 0, "content"],
            "extensions": {"saml_failure": true},
            "message": "Resource protected by organization SAML enforcement.",
        },
        {
            "type": "NOT_FOUND",
            "path": ["node", "items", "nodes", 1],
            "message": "Could not resolve to a node.",
        },
    ]);
    // A gap GitHub gives no reason for is counted too, not dropped.
    let gap = page(None, vec![Value::Null, hidden_item("i1")]);
    let server = stand_in(vec![(200, "", withheld), (200, "", gap)]);

    for _ in 0..2 {
        let loaded = server
            .github
            .load_project(&token(), &ProjectId("P1".into()))
            .unwrap();
        assert_eq!(loaded.hidden_items, 2);
        assert!(loaded.project.items.is_empty());
    }
}

#[test]
fn an_item_github_withholds_a_part_of_loads_and_is_counted() {
    let mut content = content("Issue", "OPEN");
    content["labels"] = json!({"nodes": [{"name": "bug"}]});
    content["issueFieldValues"] = json!({"nodes": [{
        "__typename": "IssueFieldDateValue",
        "value": "2027-02-01",
        "field": {"__typename": "IssueFieldDate", "name": "Start date"},
    }]});
    let issue = json!({
        "id": "i1", "status": null, "fieldValues": {"nodes": []}, "content": content,
    });
    let whole = page(None, vec![hidden_item("h1"), issue]);
    let part = |name: &str| json!(["node", "items", "nodes", 1, "content", name]);
    let load = |answers: Vec<Value>| {
        let answers = answers.into_iter().map(|page| (200, "", page)).collect();
        let server = stand_in(answers);
        server
            .github
            .load_project(&token(), &ProjectId("P1".into()))
    };

    let loaded = load(vec![whole.clone()]).unwrap();
    assert_eq!((loaded.hidden_items, loaded.incomplete_items), (1, 0));

    for kind in ["FORBIDDEN", "NOT_FOUND"] {
        for parts in [
            vec!["issueFieldValues"],
            vec!["labels"],
            vec!["issueFieldValues", "labels"],
        ] {
            let mut partial = whole.clone();
            let mut errors = vec![json!({
                "type": kind,
                "path": ["node", "items", "nodes", 0, "content"],
                "message": "Resource not accessible",
            })];
            for name in &parts {
                partial["data"]["node"]["items"]["nodes"][1]["content"][name] = Value::Null;
                errors.push(json!({
                    "type": kind, "path": part(name), "message": "Resource not accessible",
                }));
            }
            partial["errors"] = json!(errors);

            let loaded = load(vec![partial.clone()]).unwrap();
            // The item withheld whole is hidden, and the other one counts once.
            assert_eq!(
                (loaded.hidden_items, loaded.incomplete_items),
                (1, 1),
                "{kind} {parts:?}"
            );
            let [item] = loaded.project.items.as_slice() else {
                panic!("the issue loads: {kind} {parts:?}");
            };
            let gone = |name| parts.contains(&name);
            assert_eq!(item.dates.is_none(), gone("issueFieldValues"));
            assert_eq!(item.labels.is_empty(), gone("labels"));

            // Of an item on two pages, only the later answer counts.
            for (first, second, incomplete) in [(&partial, &whole, 0), (&whole, &partial, 1)] {
                let mut first = first.clone();
                first["data"]["node"]["items"]["pageInfo"] =
                    json!({"hasNextPage": true, "endCursor": "next-page"});
                let loaded = load(vec![first, second.clone()]).unwrap();
                assert_eq!(
                    (loaded.hidden_items, loaded.incomplete_items),
                    (1, incomplete)
                );
            }
        }
    }

    // At the same place, an error GitHub does not make on purpose is a failure.
    for name in ["issueFieldValues", "labels"] {
        let mut failed = whole.clone();
        failed["data"]["node"]["items"]["nodes"][1]["content"][name] = Value::Null;
        failed["errors"] = json!([{"path": part(name), "message": "Something went wrong"}]);
        let error = load(vec![failed]).unwrap_err();
        assert!(matches!(error, Error::Refused(message) if message == "Something went wrong"));
    }
}

fn content(kind: &str, state: &str) -> Value {
    json!({
        "__typename": kind,
        "title": "One",
        "state": state,
        "number": 1,
        "repository": {"nameWithOwner": "me/app"},
        "assignees": {"nodes": []},
        "labels": null,
        "issueFieldValues": null,
    })
}

#[test]
fn a_merged_pull_request_counts_as_closed() {
    let cases = [
        ("Issue", "OPEN", false),
        ("Issue", "CLOSED", true),
        ("PullRequest", "OPEN", false),
        ("PullRequest", "CLOSED", true),
        ("PullRequest", "MERGED", true),
    ];
    for (kind, state, closed) in cases {
        let content = content(kind, state);
        let node = json!({
            "id": "i1", "status": null, "fieldValues": {"nodes": []}, "content": content,
        });
        let item = json!({"__typename": "ProjectV2Item", "content": content});
        let server = stand_in(vec![
            (200, "", page(None, vec![node])),
            (200, "", json!({"data": {"node": item}})),
        ]);
        let project = ProjectId("P1".into());
        let loaded = server.github.load_project(&token(), &project).unwrap();
        assert_eq!(loaded.project.items[0].closed, closed, "{kind} {state}");
        let now = server.github.item_closed(&token(), &ItemId("i1".into()));
        assert_eq!(now.unwrap(), Some(closed), "{kind} {state}");
        assert!(server.request(1).contains("i1"));
    }
}

#[test]
fn an_item_without_an_issue_in_sight_is_neither_open_nor_closed() {
    let draft = json!({"__typename": "DraftIssue"});
    for node in [
        json!({"__typename": "ProjectV2Item", "content": draft}),
        json!({"__typename": "ProjectV2Item", "content": null}),
        Value::Null,
    ] {
        let server = stand_in(vec![(200, "", json!({"data": {"node": node}}))]);
        let closed = server.github.item_closed(&token(), &ItemId("i1".into()));
        assert_eq!(closed.unwrap(), None, "{node}");
    }
}

#[test]
fn an_item_says_its_title_description_and_page() {
    let page = "https://github.com/me/app/issues/1";
    let cases = [
        (
            json!({"__typename": "Issue", "title": "One", "body": "Text", "url": page}),
            Some(page),
        ),
        (
            json!({"__typename": "PullRequest", "title": "One", "body": "Text", "url": page}),
            Some(page),
        ),
        (
            json!({"__typename": "DraftIssue", "title": "One", "body": "Text"}),
            None,
        ),
    ];
    for (content, link) in cases {
        let node = json!({"__typename": "ProjectV2Item", "content": content});
        let server = stand_in(vec![(200, "", json!({"data": {"node": node}}))]);
        let text = server.github.item_text(&token(), &ItemId("i1".into()));
        let text = text.unwrap().unwrap();
        assert_eq!((text.title.as_str(), text.body.as_str()), ("One", "Text"));
        assert_eq!(text.link.as_deref(), link);
        assert!(server.request(0).contains("i1"));
    }
}

#[test]
fn an_item_out_of_sight_says_nothing() {
    for node in [
        json!({"__typename": "ProjectV2Item", "content": null}),
        Value::Null,
    ] {
        let server = stand_in(vec![(200, "", json!({"data": {"node": node}}))]);
        let text = server.github.item_text(&token(), &ItemId("i1".into()));
        assert_eq!(text.unwrap(), None, "{node}");
    }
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
