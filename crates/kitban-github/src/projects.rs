use graphql_client::GraphQLQuery;
use jiff::{Timestamp, civil::Date};
use kitban_core::{Item, ItemId, ItemKind, Project, ProjectId, Status, StatusId};
use serde::{Deserialize, Serialize};

use crate::client::Answer;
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
    pub loaded_at: Timestamp,
}

impl GitHub {
    pub fn list_projects(&self, token: &Token) -> Result<ProjectList> {
        let Answer { data, mut warnings } =
            self.query::<ListProjects>(token, list_projects::Variables)?;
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
        let mut hidden_items = 0;
        let mut after = None;
        loop {
            let variables = load_project::Variables {
                id: id.0.clone(),
                after,
            };
            let Answer { data, warnings } = self.query::<LoadProject>(token, variables)?;
            let Some(load_project::LoadProjectNode::ProjectV2(page)) = data.node else {
                return Err(Error::Refused(if warnings.is_empty() {
                    "the project is gone or not visible".into()
                } else {
                    warnings.join("; ")
                }));
            };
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
            for node in page.items.nodes.into_iter().flatten().flatten() {
                match item(node) {
                    Some(item) => project.items.push(item),
                    None => hidden_items += 1,
                }
            }
            match page.items.page_info {
                info if info.has_next_page && info.end_cursor.is_some() => after = info.end_cursor,
                _ => break,
            }
        }
        Ok(LoadedProject {
            project,
            status_field,
            hidden_items,
            loaded_at: Timestamp::now(),
        })
    }
}

/// Converts an item, or returns `None` for one whose content GitHub withheld.
fn item(node: load_project::LoadProjectNodeOnProjectV2ItemsNodes) -> Option<Item> {
    use load_project::{
        LoadProjectNodeOnProjectV2ItemsNodesContent as Content,
        LoadProjectNodeOnProjectV2ItemsNodesContentOnIssueIssueFieldValuesNodes as IssueValue,
        LoadProjectNodeOnProjectV2ItemsNodesContentOnIssueIssueFieldValuesNodesOnIssueFieldDateValueField as IssueField,
        LoadProjectNodeOnProjectV2ItemsNodesFieldValuesNodes as Value,
        LoadProjectNodeOnProjectV2ItemsNodesFieldValuesNodesOnProjectV2ItemFieldDateValueField as Field,
        LoadProjectNodeOnProjectV2ItemsNodesStatus as StatusValue,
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

    let (kind, title, reference, assignees, labels) = match node.content? {
        Content::DraftIssue(draft) => (
            ItemKind::Draft,
            draft.title,
            None,
            names(draft.assignees.nodes, |user| user.login),
            vec![],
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
    })
}

/// The names in a connection's nodes, which GitHub may leave gaps in.
fn names<T>(nodes: Option<Vec<Option<T>>>, name: impl Fn(T) -> String) -> Vec<String> {
    nodes.into_iter().flatten().flatten().map(name).collect()
}
