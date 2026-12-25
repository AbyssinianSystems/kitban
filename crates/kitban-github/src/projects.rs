use std::collections::HashSet;

use graphql_client::{GraphQLQuery, PathFragment};
use jiff::{Timestamp, civil::Date};
use kitban_core::{Item, ItemId, ItemKind, Project, ProjectId, Status, StatusId};
use serde::{Deserialize, Serialize};

use crate::client::{Answer, QueryError, messages};
use crate::dates::ItemDates;
use crate::{Error, GitHub, Result, Token};

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "graphql/schema.graphql",
    query_path = "graphql/list_projects.graphql"
)]
struct ListProjects;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "graphql/schema.graphql",
    query_path = "graphql/load_project.graphql"
)]
struct LoadProject;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "graphql/schema.graphql",
    query_path = "graphql/item_state.graphql"
)]
struct LoadItemState;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct ProjectSummary {
    pub id: ProjectId,
    pub title: String,
    /// The user or organization that owns the project.
    pub owner: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectList {
    pub login: String,
    /// Open projects, the user's own first.
    pub projects: Vec<ProjectSummary>,
    /// Why some projects may be missing, in words for the user.
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct LoadedProject {
    pub project: Project,
    /// The id of the field that holds the statuses, which moving an item takes.
    /// Files kept by versions that could not move items lack it.
    #[serde(default)]
    pub status_field: Option<String>,
    /// Items GitHub withheld because this sign-in may not see them.
    pub hidden_items: usize,
    /// Items here that GitHub withheld a part of, such as an issue's dates or
    /// labels. Files kept by versions that did not count them lack it.
    #[serde(default)]
    pub incomplete_items: usize,
    /// Whether the project changed while its pages loaded in a way that may have
    /// left items out. Files kept by versions that did not check lack it.
    #[serde(default)]
    pub may_miss_items: bool,
    pub loaded_at: Timestamp,
}

impl GitHub {
    pub fn list_projects(&self, token: &Token) -> Result<ProjectList> {
        let Answer { data, errors } =
            self.query::<ListProjects>(token, list_projects::Variables)?;
        let mut warnings = messages(errors);
        let viewer = data.viewer;
        let mut truncated = viewer.projects_v2.page_info.has_next_page
            || viewer.organizations.page_info.has_next_page;

        let mut projects: Vec<_> = viewer
            .projects_v2
            .nodes
            .into_iter()
            .flatten()
            .flatten()
            .filter(|project| !project.closed)
            .map(|project| ProjectSummary {
                id: ProjectId(project.id),
                title: project.title,
                owner: viewer.login.clone(),
            })
            .collect();
        for organization in viewer.organizations.nodes.into_iter().flatten().flatten() {
            truncated |= organization.projects_v2.page_info.has_next_page;
            projects.extend(
                organization
                    .projects_v2
                    .nodes
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|project| !project.closed)
                    .map(|project| ProjectSummary {
                        id: ProjectId(project.id),
                        title: project.title,
                        owner: organization.login.clone(),
                    }),
            );
        }
        if truncated {
            warnings.push("You have more projects than Kitban can list.".into());
        }
        Ok(ProjectList {
            login: viewer.login,
            projects,
            warnings,
        })
    }

    /// Loads a project with all its items, a page of 100 at a time.
    pub fn load_project(&self, token: &Token, id: &ProjectId) -> Result<LoadedProject> {
        let mut project = Project {
            id: id.clone(),
            title: String::new(),
            statuses: vec![],
            items: vec![],
        };
        let mut status_field = None;
        let mut nodes = vec![];
        let mut after = None;
        let mut asked = HashSet::new();
        let mut pages = 0;
        let mut total = 0;
        loop {
            let variables = load_project::Variables {
                id: id.0.clone(),
                after,
            };
            let Answer { data, errors } = self.query::<LoadProject>(token, variables)?;
            let Some(load_project::LoadProjectNode::ProjectV2(page)) = data.node else {
                return Err(Error::Refused(if errors.is_empty() {
                    "the project is gone or not visible".into()
                } else {
                    messages(errors).join("; ")
                }));
            };
            // Showing a page GitHub could not finish would drop cards, or their
            // status and dates, unsaid.
            let mut withheld = HashSet::new();
            let mut failures = vec![];
            for error in errors {
                match withheld_from(&error) {
                    Some(index) => {
                        withheld.insert(index);
                    }
                    None => failures.push(error),
                }
            }
            let failures = messages(failures);
            if !failures.is_empty() {
                return Err(Error::Refused(failures.join("; ")));
            }
            pages += 1;
            total = total.max(page.items.total_count);
            project.title = page.title;
            if let Some(
                load_project::LoadProjectNodeOnProjectV2Field::ProjectV2SingleSelectField(field),
            ) = page.field
            {
                status_field = Some(field.id);
                project.statuses = field
                    .options
                    .into_iter()
                    .map(|option| Status {
                        id: StatusId(option.id),
                        name: option.name,
                    })
                    .collect();
            }
            let page_nodes = page.items.nodes.into_iter().flatten().enumerate();
            nodes.extend(page_nodes.map(|(index, node)| (node, withheld.contains(&index))));
            let info = page.items.page_info;
            if !info.has_next_page {
                break;
            }
            let Some(next) = info.end_cursor else {
                return Err(Error::Unexpected(
                    "the project has more items, but not where they start".into(),
                ));
            };
            // Asking for a page a second time could go on forever.
            if !asked.insert(next.clone()) {
                return Err(Error::Unexpected(
                    "the project has more items, but the next page is one it already sent".into(),
                ));
            }
            after = Some(next);
        }

        // An item that moves down while the pages load is on two of them. The
        // later page is the newer answer.
        let mut seen = HashSet::new();
        nodes.reverse();
        nodes.retain(|(node, _)| {
            node.as_ref()
                .is_none_or(|node| seen.insert(node.id.clone()))
        });
        nodes.reverse();

        // An item that moves up while the pages load can be on none of them.
        // Pages say how many items there are, so then some are left over. The
        // highest count is used because a deleted item could hide a missed one.
        let may_miss_items =
            pages > 1 && usize::try_from(total).is_ok_and(|total| nodes.len() < total);

        let mut hidden_items = 0;
        let mut incomplete_items = 0;
        for (node, withheld) in nodes {
            match node.and_then(item) {
                Some(item) => {
                    project.items.push(item);
                    incomplete_items += usize::from(withheld);
                }
                None => hidden_items += 1,
            }
        }
        Ok(LoadedProject {
            project,
            status_field,
            hidden_items,
            incomplete_items,
            may_miss_items,
            loaded_at: Timestamp::now(),
        })
    }

    /// Whether an item's issue or pull request is closed now. `None` for a
    /// draft, and for an item that is gone or that this sign-in may not see.
    pub fn item_closed(&self, token: &Token, id: &ItemId) -> Result<Option<bool>> {
        use load_item_state::{
            IssueState, LoadItemStateNode as Node,
            LoadItemStateNodeOnProjectV2ItemContent as Content, PullRequestState,
        };

        let variables = load_item_state::Variables { id: id.0.clone() };
        let Answer { data, .. } = self.query::<LoadItemState>(token, variables)?;
        let Some(Node::ProjectV2Item(item)) = data.node else {
            return Ok(None);
        };
        Ok(match item.content {
            Some(Content::Issue(issue)) => Some(matches!(issue.state, IssueState::CLOSED)),
            Some(Content::PullRequest(pull)) => Some(matches!(
                pull.state,
                PullRequestState::CLOSED | PullRequestState::MERGED
            )),
            Some(Content::DraftIssue) | None => None,
        })
    }
}

/// The place on its page of the item that an error says this sign-in may not see,
/// or not all of. GitHub does that on purpose, so it is no failure. Any other
/// error is one, also when it is about an item's status or field values.
fn withheld_from(error: &QueryError) -> Option<usize> {
    use PathFragment::{Index, Key};

    if !matches!(error.kind.as_deref(), Some("FORBIDDEN" | "NOT_FOUND")) {
        return None;
    }
    let [Key(node), Key(items), Key(nodes), Index(index), rest @ ..] = error.path.as_deref()?
    else {
        return None;
    };
    let in_item = [node, items, nodes] == ["node", "items", "nodes"]
        && rest
            .first()
            .is_none_or(|part| matches!(part, Key(part) if part == "content"));
    in_item.then(|| usize::try_from(*index).ok())?
}

/// Converts an item, or returns `None` for one whose content GitHub withheld.
fn item(node: load_project::LoadProjectNodeOnProjectV2ItemsNodes) -> Option<Item> {
    use load_project::{
        IssueState, LoadProjectNodeOnProjectV2ItemsNodesContent as Content,
        LoadProjectNodeOnProjectV2ItemsNodesContentOnIssueIssueFieldValuesNodes as IssueValue,
        LoadProjectNodeOnProjectV2ItemsNodesContentOnIssueIssueFieldValuesNodesOnIssueFieldDateValueField as IssueField,
        LoadProjectNodeOnProjectV2ItemsNodesFieldValuesNodes as Value,
        LoadProjectNodeOnProjectV2ItemsNodesFieldValuesNodesOnProjectV2ItemFieldDateValueField as Field,
        LoadProjectNodeOnProjectV2ItemsNodesStatus as StatusValue, PullRequestState,
    };

    let mut dates = ItemDates::default();
    for value in node.field_values.nodes.into_iter().flatten().flatten() {
        match value {
            Value::ProjectV2ItemFieldDateValue(value) => {
                if let (Some(date), Field::ProjectV2Field(field)) = (value.date, value.field) {
                    dates.project.push((field.name, date));
                }
            }
            Value::ProjectV2ItemFieldIterationValue(value) => {
                dates
                    .iteration
                    .get_or_insert((value.start_date, value.duration));
            }
            _ => {}
        }
    }

    let (kind, title, reference, assignees, labels, closed) = match node.content? {
        Content::DraftIssue(draft) => (
            ItemKind::Draft,
            draft.title,
            None,
            names(draft.assignees.nodes, |user| user.login),
            vec![],
            false,
        ),
        Content::PullRequest(pull) => (
            ItemKind::PullRequest,
            pull.title,
            Some(format!(
                "{}#{}",
                pull.repository.name_with_owner, pull.number
            )),
            names(pull.assignees.nodes, |user| user.login),
            names(pull.labels.and_then(|labels| labels.nodes), |label| {
                label.name
            }),
            matches!(
                pull.state,
                PullRequestState::CLOSED | PullRequestState::MERGED
            ),
        ),
        Content::Issue(issue) => {
            let values = issue.issue_field_values.and_then(|values| values.nodes);
            for value in values.into_iter().flatten().flatten() {
                if let IssueValue::IssueFieldDateValue(value) = value
                    && let Some(IssueField::IssueFieldDate(field)) = value.field
                    && let Ok(date) = value.value.parse()
                {
                    dates.issue.push((field.name, date));
                }
            }
            (
                ItemKind::Issue,
                issue.title,
                Some(format!(
                    "{}#{}",
                    issue.repository.name_with_owner, issue.number
                )),
                names(issue.assignees.nodes, |user| user.login),
                names(issue.labels.and_then(|labels| labels.nodes), |label| {
                    label.name
                }),
                matches!(issue.state, IssueState::CLOSED),
            )
        }
    };

    Some(Item {
        id: ItemId(node.id),
        kind,
        title,
        reference,
        status: match node.status {
            Some(StatusValue::ProjectV2ItemFieldSingleSelectValue(value)) => {
                value.option_id.map(StatusId)
            }
            _ => None,
        },
        dates: dates.span(),
        assignees,
        labels,
        closed,
    })
}

/// The names in a connection's nodes, which GitHub may leave gaps in.
fn names<T>(nodes: Option<Vec<Option<T>>>, name: impl Fn(T) -> String) -> Vec<String> {
    nodes.into_iter().flatten().flatten().map(name).collect()
}
