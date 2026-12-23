use kitban_core::{Item, ItemId, ItemKind, Project, ProjectId, Status, StatusId, Workspace};

type SampleItem = (
    &'static str,
    ItemKind,
    &'static str,
    Option<u32>,
    &'static str,
);

/// Made-up data, used until the GitHub client exists.
pub fn sample_workspace() -> Workspace {
    use ItemKind::{Draft, Issue, PullRequest};
    Workspace {
        projects: vec![
            project(
                "Desktop app",
                "example/app",
                &["Todo", "In progress", "In review", "Done"],
                &[
                    (
                        "sign-in",
                        Issue,
                        "Sign in with a device code",
                        Some(4),
                        "Todo",
                    ),
                    (
                        "picker",
                        Issue,
                        "Pick personal and organization projects",
                        Some(5),
                        "Todo",
                    ),
                    (
                        "cache",
                        Issue,
                        "Open the last synced board offline",
                        Some(6),
                        "Todo",
                    ),
                    (
                        "drag",
                        PullRequest,
                        "Drag cards between columns",
                        Some(3),
                        "In progress",
                    ),
                    (
                        "schema",
                        Issue,
                        "Type queries from the GitHub schema",
                        Some(2),
                        "In progress",
                    ),
                    ("plan", Issue, "Write the build plan", Some(1), "Done"),
                ],
            ),
            project(
                "Website",
                "example/site",
                &["Todo", "In progress", "Done"],
                &[
                    ("outline", Draft, "Outline the landing page", None, "Todo"),
                    (
                        "photos",
                        Issue,
                        "Replace the header photo",
                        Some(12),
                        "In progress",
                    ),
                    ("hosting", Issue, "Move to the new host", Some(9), "Done"),
                ],
            ),
        ],
    }
}

fn project(title: &str, repository: &str, statuses: &[&str], items: &[SampleItem]) -> Project {
    let status_id = |name: &str| StatusId(format!("{title}/{name}"));
    Project {
        id: ProjectId(title.into()),
        title: title.into(),
        statuses: statuses
            .iter()
            .map(|name| Status {
                id: status_id(name),
                name: (*name).into(),
            })
            .collect(),
        items: items
            .iter()
            .map(|(id, kind, title, number, status)| Item {
                id: ItemId((*id).into()),
                kind: *kind,
                title: (*title).into(),
                reference: number.map(|number| format!("{repository}#{number}")),
                status: Some(status_id(status)),
                dates: None,
            })
            .collect(),
    }
}
