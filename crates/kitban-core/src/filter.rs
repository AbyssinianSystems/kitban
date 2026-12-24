use std::collections::BTreeMap;

use crate::board::ColumnKey;
use crate::columns::normalized;
use crate::{Card, ItemKind, ProjectId, Workspace};

/// Something cards can be narrowed down by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Facet {
    /// The board column, so statuses sharing one are chosen together.
    Status,
    Assignee,
    Label,
    Kind,
}

impl Facet {
    pub const ALL: [Self; 4] = [Self::Status, Self::Assignee, Self::Label, Self::Kind];
}

/// One value of a facet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FacetOption {
    /// Tells it apart from the facet's other values. Empty for having none.
    pub key: String,
    pub name: String,
}

impl FacetOption {
    fn new(key: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
        }
    }
}

/// Which cards to show. A card must be of a project that is not hidden, contain
/// every word of `text` and match every facet that has values chosen, by having
/// at least one of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub text: String,
    /// Keys of the chosen options. A facet without any lets every card through.
    chosen: BTreeMap<Facet, Vec<String>>,
    /// Kept as the hidden ones, so a project that loads later starts out shown.
    hidden_projects: Vec<ProjectId>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.chosen.is_empty() && self.hidden_projects.is_empty()
    }

    /// Lets through only the options with these keys, or all if there are none.
    pub fn choose(&mut self, facet: Facet, keys: Vec<String>) {
        if keys.is_empty() {
            self.chosen.remove(&facet);
        } else {
            self.chosen.insert(facet, keys);
        }
    }

    pub fn chosen(&self, facet: Facet) -> &[String] {
        self.chosen.get(&facet).map_or(&[], Vec::as_slice)
    }

    pub fn shows_project(&self, project: &ProjectId) -> bool {
        !self.hidden_projects.contains(project)
    }

    pub fn toggle_project(&mut self, project: &ProjectId) {
        if self.shows_project(project) {
            self.hidden_projects.push(project.clone());
        } else {
            self.hidden_projects.retain(|hidden| hidden != project);
        }
    }

    pub fn show_all_projects(&mut self) {
        self.hidden_projects.clear();
    }

    fn allows(&self, facet: Facet, keys: &[&str]) -> bool {
        let chosen = self.chosen(facet);
        chosen.is_empty() || chosen.iter().any(|key| keys.contains(&key.as_str()))
    }

    fn matches_text(&self, card: &Card) -> bool {
        let reference = card.item.reference.as_deref().unwrap_or_default();
        let text = format!("{} {reference}", card.item.title).to_lowercase();
        self.text
            .to_lowercase()
            .split_whitespace()
            .all(|word| text.contains(word))
    }
}

fn kind_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Draft => "Draft",
        ItemKind::Issue => "Issue",
        ItemKind::PullRequest => "Pull request",
    }
}

fn column_key(key: &ColumnKey) -> &str {
    match key {
        ColumnKey::NoStatus => "",
        ColumnKey::Status(name) => name,
    }
}

impl Workspace {
    pub(crate) fn matches(&self, card: &Card) -> bool {
        let filter = &self.filter;
        if filter.is_empty() {
            return true;
        }
        let one_or_none = |values: &[String]| {
            if values.is_empty() {
                vec![String::new()]
            } else {
                values.iter().map(|value| normalized(value)).collect()
            }
        };
        let keys = |facet| match facet {
            Facet::Status => vec![column_key(&ColumnKey::of(card, &self.columns)).into()],
            Facet::Assignee => one_or_none(&card.item.assignees),
            Facet::Label => one_or_none(&card.item.labels),
            Facet::Kind => vec![kind_name(card.item.kind).into()],
        };
        filter.shows_project(&card.project.id)
            && filter.matches_text(card)
            && filter.chosen.keys().all(|facet| {
                let keys: Vec<String> = keys(*facet);
                filter.allows(*facet, &keys.iter().map(String::as_str).collect::<Vec<_>>())
            })
    }

    pub(crate) fn shows_column(&self, key: &ColumnKey) -> bool {
        self.filter.allows(Facet::Status, &[column_key(key)])
    }

    /// The values that occur in the open projects, whatever the filter hides.
    pub fn options(&self, facet: Facet) -> Vec<FacetOption> {
        let items = || self.projects.iter().flat_map(|project| &project.items);
        // Sorted by name, after the option for having none.
        let named = |none: &str, values: Vec<&String>| {
            let mut names = BTreeMap::new();
            for name in values {
                names.entry(normalized(name)).or_insert(name.trim());
            }
            let none = FacetOption::new("", none);
            let names = names
                .into_iter()
                .map(|(key, name)| FacetOption::new(key, name));
            std::iter::once(none).chain(names).collect()
        };
        match facet {
            Facet::Status => self
                .all_columns()
                .iter()
                .map(|(key, name)| FacetOption::new(column_key(key), *name))
                .collect(),
            Facet::Assignee => named(
                "No assignee",
                items().flat_map(|item| &item.assignees).collect(),
            ),
            Facet::Label => named("No label", items().flat_map(|item| &item.labels).collect()),
            Facet::Kind => [ItemKind::Draft, ItemKind::Issue, ItemKind::PullRequest]
                .map(|kind| FacetOption::new(kind_name(kind), kind_name(kind)))
                .into(),
        }
    }

    /// Drops chosen options and hidden projects that no longer occur, which would hide every card
    /// with nothing on screen to undo it.
    pub fn prune_filter(&mut self) {
        let projects = &self.projects;
        let is_open = |id: &ProjectId| projects.iter().any(|project| project.id == *id);
        self.filter.hidden_projects.retain(is_open);
        for facet in Facet::ALL {
            let options = self.options(facet);
            let mut keys = self.filter.chosen(facet).to_vec();
            keys.retain(|key| options.iter().any(|option| option.key == *key));
            self.filter.choose(facet, keys);
        }
    }

    /// How many items the filter lets through, and how many there are.
    pub fn count(&self) -> (usize, usize) {
        let all = self.projects.iter().map(|project| project.items.len());
        (self.cards().count(), all.sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Item, ItemId, Project, ProjectId, Status, StatusId};

    fn item(title: &str, kind: ItemKind, assignees: &[&str], labels: &[&str]) -> Item {
        let owned = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        Item {
            id: ItemId(title.into()),
            kind,
            title: title.into(),
            reference: (kind != ItemKind::Draft).then(|| "me/app#7".into()),
            status: None,
            dates: None,
            assignees: owned(assignees),
            labels: owned(labels),
        }
    }

    fn workspace() -> Workspace {
        let mut started = item("Fix login", ItemKind::Issue, &["ada", "Bo"], &["bug"]);
        started.status = Some(StatusId("doing".into()));
        Workspace {
            projects: vec![
                Project {
                    id: ProjectId("one".into()),
                    title: "One".into(),
                    statuses: vec![Status {
                        id: StatusId("doing".into()),
                        name: "Doing".into(),
                    }],
                    items: vec![started, item("Login page", ItemKind::Draft, &[], &[])],
                },
                Project {
                    id: ProjectId("two".into()),
                    title: "Two".into(),
                    statuses: vec![],
                    items: vec![item("Docs", ItemKind::PullRequest, &["ada"], &["Bug"])],
                },
            ],
            ..Workspace::default()
        }
    }

    fn shown(choices: &[(Facet, &[&str])], text: &str) -> Vec<String> {
        let mut workspace = workspace();
        workspace.filter.text = text.into();
        for (facet, keys) in choices {
            let keys = keys.iter().map(|key| key.to_string()).collect();
            workspace.filter.choose(*facet, keys);
        }
        let cards = workspace.cards().map(|card| card.item.title.clone());
        cards.collect()
    }

    #[test]
    fn text_needs_every_word_in_the_title_or_reference() {
        assert_eq!(shown(&[], " LOGIN "), ["Fix login", "Login page"]);
        assert_eq!(shown(&[], "login #7"), ["Fix login"]);
    }

    #[test]
    fn a_facet_takes_any_of_its_values_and_every_facet_must_match() {
        let both: &[&str] = &["bo", ""];
        assert_eq!(
            shown(&[(Facet::Assignee, both)], ""),
            ["Fix login", "Login page"]
        );
        assert_eq!(
            shown(&[(Facet::Label, &["bug"]), (Facet::Assignee, &["bo"])], ""),
            ["Fix login"]
        );
        assert_eq!(shown(&[(Facet::Kind, &["Draft"])], ""), ["Login page"]);
    }

    #[test]
    fn a_status_filter_hides_the_other_columns() {
        let mut workspace = workspace();
        workspace.filter.choose(Facet::Status, vec!["doing".into()]);
        let names: Vec<_> = workspace.board().iter().map(|column| column.name).collect();
        assert_eq!(names, ["Doing"]);
        assert_eq!(workspace.count(), (1, 3));
    }

    #[test]
    fn options_ignore_the_filter_and_differences_in_case() {
        let mut workspace = workspace();
        workspace.filter.text = "nothing has this".into();
        let names = |facet| -> Vec<String> {
            let options = workspace.options(facet).into_iter();
            options.map(|option| option.name).collect()
        };
        assert_eq!(names(Facet::Assignee), ["No assignee", "ada", "Bo"]);
        assert_eq!(names(Facet::Label), ["No label", "bug"]);
        assert_eq!(names(Facet::Status), ["No status", "Doing"]);
    }

    #[test]
    fn hiding_every_project_hides_every_card() {
        let mut workspace = workspace();
        let (one, two) = (ProjectId("one".into()), ProjectId("two".into()));
        workspace.filter.toggle_project(&one);
        assert_eq!(workspace.count(), (1, 3));
        workspace.filter.toggle_project(&two);
        assert_eq!(workspace.count(), (0, 3));
        workspace.filter.toggle_project(&one);
        assert_eq!(workspace.count(), (2, 3));
        workspace.filter.show_all_projects();
        assert!(workspace.filter.is_empty());
    }

    #[test]
    fn choices_that_are_gone_leave_the_filter() {
        let mut workspace = workspace();
        let keys = vec!["bo".into(), "ada".into()];
        workspace.filter.choose(Facet::Assignee, keys);
        workspace.filter.toggle_project(&ProjectId("one".into()));
        workspace.projects.remove(0);
        workspace.prune_filter();
        assert_eq!(workspace.filter.chosen(Facet::Assignee), ["ada"]);
        assert_eq!(workspace.count(), (1, 1));
        workspace.projects.clear();
        workspace.prune_filter();
        assert!(workspace.filter.is_empty());
    }
}
