use jiff::civil::Date;
use serde::{Deserialize, Serialize};

/// A project's GraphQL node id.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub struct ProjectId(pub String);

/// A project item's GraphQL node id, unique across projects.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub struct ItemId(pub String);

/// The id of an option in one project's status field.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub struct StatusId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Status {
    pub id: StatusId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Project {
    pub id: ProjectId,
    pub title: String,
    pub statuses: Vec<Status>,
    /// In project order, which GitHub keeps across all statuses.
    pub items: Vec<Item>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ItemKind {
    Draft,
    Issue,
    PullRequest,
}

/// The days an item covers, both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct DateSpan {
    pub start: Date,
    pub end: Date,
    pub source: DateSource,
}

/// Which GitHub fields hold an item's dates, and so where to write a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum DateSource {
    ProjectDates,
    ProjectIteration,
    /// The account-wide fields on the issue itself, shared by all its projects.
    IssueFields,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Item {
    pub id: ItemId,
    pub kind: ItemKind,
    pub title: String,
    /// `owner/repo#number`. Drafts have none.
    pub reference: Option<String>,
    pub status: Option<StatusId>,
    pub dates: Option<DateSpan>,
    /// GitHub logins. Files kept by versions before filters lack these two.
    #[serde(default)]
    pub assignees: Vec<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    /// Whether the issue or pull request is closed, which a merge also does.
    /// Drafts never are. Files kept by versions that did not show it lack it.
    #[serde(default)]
    pub closed: bool,
}

impl Project {
    /// Notes whether the issue or pull request `reference` is closed. Returns
    /// whether that is news.
    pub fn set_closed(&mut self, reference: &str, closed: bool) -> bool {
        let mut changed = false;
        for item in &mut self.items {
            if item.reference.as_deref() == Some(reference) && item.closed != closed {
                item.closed = closed;
                changed = true;
            }
        }
        changed
    }
}

/// An item together with the project it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card<'a> {
    pub project: &'a Project,
    pub item: &'a Item,
}
