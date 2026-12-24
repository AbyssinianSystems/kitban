use jiff::{ToSpan as _, civil::Date};
use kitban_core::{
    DateSource, DateSpan, Item, ItemId, ItemKind, Project, ProjectId, Status, StatusId, Workspace,
};

type SampleItem = (
    &'static str,
    ItemKind,
    &'static str,
    Option<u32>,
    &'static str,
    Option<(i64, i64)>,
);

/// Made-up data, used until the GitHub client exists. Dates are days from `today`.
pub fn sample_workspace(today: Date) -> Workspace {
    use ItemKind::{Draft, Issue, PullRequest};
    Workspace {
        projects: vec![
            project(
                today,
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
                        Some((2, 8)),
                    ),
                    (
                        "picker",
                        Issue,
                        "Pick personal and organization projects",
                        Some(5),
                        "Todo",
                        Some((7, 12)),
                    ),
                    (
                        "cache",
                        Issue,
                        "Open the last synced board offline",
                        Some(6),
                        "Todo",
                        None,
                    ),
                    (
                        "drag",
                        PullRequest,
                        "Drag cards between columns",
                        Some(3),
                        "In progress",
                        Some((-3, 1)),
                    ),
                    (
                        "schema",
                        Issue,
                        "Type queries from the GitHub schema",
                        Some(2),
                        "In progress",
                        Some((-1, 5)),
                    ),
                    (
                        "plan",
                        Issue,
                        "Write the build plan",
                        Some(1),
                        "Done",
                        Some((-9, -4)),
                    ),
                ],
            ),
            project(
                today,
                "Website",
                "example/site",
                &["Todo", "In progress", "Done"],
                &[
                    (
                        "outline",
                        Draft,
                        "Outline the landing page",
                        None,
                        "Todo",
                        Some((3, 14)),
                    ),
                    (
                        "photos",
                        Issue,
                        "Replace the header photo",
                        Some(12),
                        "In progress",
                        Some((-2, 3)),
                    ),
                    (
                        "hosting",
                        Issue,
                        "Move to the new host",
                        Some(9),
                        "Done",
                        Some((-14, -7)),
                    ),
                ],
            ),
        ],
        ..Workspace::default()
    }
}

fn project(
    today: Date,
    title: &str,
    repository: &str,
    statuses: &[&str],
    items: &[SampleItem],
) -> Project {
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
            .map(|(id, kind, title, number, status, days)| Item {
                id: ItemId((*id).into()),
                kind: *kind,
                title: (*title).into(),
                reference: number.map(|number| format!("{repository}#{number}")),
                status: Some(status_id(status)),
                dates: days.map(|(start, end)| DateSpan {
                    start: today + start.days(),
                    end: today + end.days(),
                    source: DateSource::ProjectDates,
                }),
                assignees: vec![],
                labels: vec![],
            })
            .collect(),
    }
}
