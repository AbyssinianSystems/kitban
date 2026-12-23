use crate::{Card, Item, ItemId, Project, ProjectId, StatusId, Workspace};

/// What makes statuses from different projects share a column: the same name,
/// ignoring case and surrounding space.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ColumnKey {
    NoStatus,
    Status(String),
}

impl ColumnKey {
    fn named(name: &str) -> Self {
        Self::Status(name.trim().to_lowercase())
    }

    fn of(project: &Project, item: &Item) -> Self {
        item.status
            .as_ref()
            .and_then(|id| project.statuses.iter().find(|status| status.id == *id))
            .map_or(Self::NoStatus, |status| Self::named(&status.name))
    }

    /// The status this column stands for in `project`, or `None` when the
    /// project has no such status.
    fn status_in(&self, project: &Project) -> Option<StatusChange> {
        match self {
            Self::NoStatus => Some(StatusChange::Clear),
            Self::Status(_) => project
                .statuses
                .iter()
                .find(|status| Self::named(&status.name) == *self)
                .map(|status| StatusChange::Set(status.id.clone())),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Column<'a> {
    pub key: ColumnKey,
    pub name: &'a str,
    /// Grouped by project, each group in its project's order. Projects have no
    /// order relative to each other that GitHub could store.
    pub cards: Vec<Card<'a>>,
}

/// Where to put an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    Before(ItemId),
    After(ItemId),
    EndOf(ColumnKey),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusChange {
    Set(StatusId),
    Clear,
}

/// A completed move, in the terms GitHub's mutations take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub project: ProjectId,
    pub item: ItemId,
    /// `None` when the item only changed position.
    pub status: Option<StatusChange>,
    /// `afterId` for `updateProjectV2ItemPosition`. `None` means the top of the
    /// project, which also puts the item at the top of its column.
    pub after: Option<ItemId>,
}

impl Workspace {
    /// All projects on one board. Columns appear in the order projects first
    /// name them, after a column for items without a status if there are any.
    pub fn board(&self) -> Vec<Column<'_>> {
        let mut columns = vec![Column {
            key: ColumnKey::NoStatus,
            name: "No status",
            cards: vec![],
        }];
        for status in self.projects.iter().flat_map(|project| &project.statuses) {
            let key = ColumnKey::named(&status.name);
            if columns.iter().all(|column| column.key != key) {
                columns.push(Column {
                    key,
                    name: status.name.trim(),
                    cards: vec![],
                });
            }
        }
        for card in self.cards() {
            let key = ColumnKey::of(card.project, card.item);
            if let Some(column) = columns.iter_mut().find(|column| column.key == key) {
                column.cards.push(card);
            }
        }
        if columns[0].cards.is_empty() {
            columns.remove(0);
        }
        columns
    }

    /// The columns whose status exists in the item's own project.
    pub fn columns_accepting(&self, item: &ItemId) -> Vec<ColumnKey> {
        let Some((project, _)) = self.locate(item) else {
            return vec![];
        };
        self.board()
            .into_iter()
            .map(|column| column.key)
            .filter(|key| key.status_in(&self.projects[project]).is_some())
            .collect()
    }

    /// Moves an item and reports what changed. An item dropped among another
    /// project's cards goes to the nearest spot in its own project's group.
    ///
    /// Returns `None`, leaving everything untouched, when the item or target is
    /// unknown, the item's project lacks the status, or nothing would change.
    pub fn move_item(&mut self, item: &ItemId, placement: &Placement) -> Option<Move> {
        let (project_index, item_index) = self.locate(item)?;
        let project = &self.projects[project_index];
        let board = self.board();

        let position =
            |column: &Column, id: &ItemId| column.cards.iter().position(|card| card.item.id == *id);
        let find = |id: &ItemId| {
            board
                .iter()
                .find_map(|column| Some((column, position(column, id)?)))
        };
        let above = |column: &Column, index: usize| {
            column.cards[..index]
                .iter()
                .rev()
                .find(|card| card.project.id == project.id && card.item.id != *item)
                .map(|card| card.item.id.clone())
        };

        let (from, from_index) = find(item)?;
        let (to, to_index) = match placement {
            Placement::Before(anchor) => find(anchor)?,
            Placement::After(anchor) => {
                let (column, index) = find(anchor)?;
                (column, index + 1)
            }
            Placement::EndOf(key) => {
                let column = board.iter().find(|column| column.key == *key)?;
                (column, column.cards.len())
            }
        };

        let status = to.key.status_in(project)?;
        let after = above(to, to_index);
        let same_column = from.key == to.key;
        if same_column && after == above(from, from_index) {
            return None;
        }

        let items = &mut self.projects[project_index].items;
        let mut moved = items.remove(item_index);
        if !same_column {
            moved.status = match &status {
                StatusChange::Set(id) => Some(id.clone()),
                StatusChange::Clear => None,
            };
        }
        let index = after
            .as_ref()
            .and_then(|after| items.iter().position(|other| other.id == *after))
            .map_or(0, |index| index + 1);
        items.insert(index, moved);

        Some(Move {
            project: self.projects[project_index].id.clone(),
            item: item.clone(),
            status: (!same_column).then_some(status),
            after,
        })
    }

    fn locate(&self, item: &ItemId) -> Option<(usize, usize)> {
        self.projects
            .iter()
            .enumerate()
            .find_map(|(project, value)| {
                let index = value.items.iter().position(|other| other.id == *item)?;
                Some((project, index))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ItemKind, Status};

    fn project(id: &str, statuses: &[&str], items: &[(&str, Option<&str>)]) -> Project {
        let status_id = |name: &str| StatusId(format!("{id}:{name}"));
        Project {
            id: ProjectId(id.into()),
            title: id.into(),
            statuses: statuses
                .iter()
                .map(|name| Status {
                    id: status_id(name),
                    name: (*name).into(),
                })
                .collect(),
            items: items
                .iter()
                .map(|(id, status)| Item {
                    id: item(id),
                    kind: ItemKind::Draft,
                    title: (*id).into(),
                    reference: None,
                    status: status.map(status_id),
                    dates: None,
                })
                .collect(),
        }
    }

    /// Todo: a, b, c, x. Doing: d. Done: nothing. Blocked: y, only in `two`.
    fn workspace() -> Workspace {
        Workspace {
            projects: vec![
                project(
                    "one",
                    &["Todo", "Doing", "Done"],
                    &[
                        ("a", Some("Todo")),
                        ("d", Some("Doing")),
                        ("b", Some("Todo")),
                        ("c", Some("Todo")),
                    ],
                ),
                project(
                    "two",
                    &[" todo", "Blocked", "Done"],
                    &[("x", Some(" todo")), ("y", Some("Blocked"))],
                ),
            ],
        }
    }

    fn item(id: &str) -> ItemId {
        ItemId(id.into())
    }

    fn end_of(name: &str) -> Placement {
        Placement::EndOf(ColumnKey::named(name))
    }

    fn set(id: &str) -> Option<StatusChange> {
        Some(StatusChange::Set(StatusId(id.into())))
    }

    fn column(workspace: &Workspace, name: &str) -> Vec<String> {
        workspace
            .board()
            .iter()
            .find(|column| column.name == name)
            .unwrap()
            .cards
            .iter()
            .map(|card| card.item.id.0.clone())
            .collect()
    }

    #[test]
    fn statuses_with_the_same_name_share_a_column() {
        let workspace = workspace();
        let names: Vec<_> = workspace.board().iter().map(|column| column.name).collect();
        assert_eq!(names, ["Todo", "Doing", "Done", "Blocked"]);
        assert_eq!(column(&workspace, "Todo"), ["a", "b", "c", "x"]);
    }

    #[test]
    fn items_without_a_known_status_get_their_own_column() {
        let mut workspace = workspace();
        workspace.projects[0].items[0].status = None;
        workspace.projects[1].items[0].status = Some(StatusId("deleted".into()));
        assert_eq!(column(&workspace, "No status"), ["a", "x"]);

        let change = workspace.move_item(&item("b"), &Placement::EndOf(ColumnKey::NoStatus));
        assert_eq!(change.unwrap().status, Some(StatusChange::Clear));
        assert_eq!(column(&workspace, "No status"), ["a", "b", "x"]);
    }

    #[test]
    fn moving_down_within_a_column_reports_only_the_position() {
        let mut workspace = workspace();
        let change = workspace.move_item(&item("a"), &Placement::After(item("b")));
        assert_eq!(column(&workspace, "Todo"), ["b", "a", "c", "x"]);
        assert_eq!(
            change,
            Some(Move {
                project: ProjectId("one".into()),
                item: item("a"),
                status: None,
                after: Some(item("b")),
            })
        );
    }

    #[test]
    fn moving_to_the_top_has_no_item_above() {
        let mut workspace = workspace();
        let change = workspace.move_item(&item("c"), &Placement::Before(item("a")));
        assert_eq!(column(&workspace, "Todo"), ["c", "a", "b", "x"]);
        assert_eq!(change.unwrap().after, None);
    }

    #[test]
    fn moving_across_columns_sets_the_items_own_project_status() {
        let mut workspace = workspace();
        let change = workspace
            .move_item(&item("b"), &Placement::After(item("d")))
            .unwrap();
        assert_eq!(column(&workspace, "Doing"), ["d", "b"]);
        assert_eq!(change.status, set("one:Doing"));
        assert_eq!(change.after, Some(item("d")));

        let change = workspace.move_item(&item("x"), &end_of("Done")).unwrap();
        assert_eq!(change.project, ProjectId("two".into()));
        assert_eq!(change.status, set("two:Done"));
        assert_eq!(change.after, None);
    }

    #[test]
    fn dropping_among_another_projects_cards_stays_in_the_own_group() {
        let mut workspace = workspace();
        let change = workspace
            .move_item(&item("y"), &Placement::Before(item("b")))
            .unwrap();
        assert_eq!(column(&workspace, "Todo"), ["a", "b", "c", "y", "x"]);
        assert_eq!(change.status, set("two: todo"));
        assert_eq!(change.after, None);
    }

    #[test]
    fn a_column_the_project_lacks_refuses_the_item() {
        let mut workspace = workspace();
        let accepted = workspace.columns_accepting(&item("a"));
        assert_eq!(accepted, ["Todo", "Doing", "Done"].map(ColumnKey::named));

        let original = workspace.clone();
        assert_eq!(workspace.move_item(&item("a"), &end_of("Blocked")), None);
        assert_eq!(workspace, original);
    }

    #[test]
    fn placements_that_change_nothing_are_not_moves() {
        let original = workspace();
        for (id, placement) in [
            ("a", Placement::Before(item("a"))),
            ("a", Placement::After(item("a"))),
            ("a", Placement::Before(item("b"))),
            ("b", Placement::After(item("a"))),
            ("c", end_of("Todo")),
            ("x", Placement::Before(item("a"))),
        ] {
            let mut workspace = original.clone();
            assert_eq!(workspace.move_item(&item(id), &placement), None);
            assert_eq!(workspace, original);
        }
    }

    #[test]
    fn unknown_ids_leave_everything_untouched() {
        let original = workspace();
        for (id, placement) in [
            ("missing", end_of("Done")),
            ("a", Placement::Before(item("missing"))),
            ("a", end_of("missing")),
        ] {
            let mut workspace = original.clone();
            assert_eq!(workspace.move_item(&item(id), &placement), None);
            assert_eq!(workspace, original);
        }
    }
}
