use crate::columns::{ColumnMap, normalized};
use crate::{Card, ItemId, Project, ProjectId, Status, StatusId, Workspace};

const NO_STATUS: &str = "No status";

/// What makes statuses from different projects share a column: the name of the
/// column the user's `ColumnMap` gives them, ignoring case and surrounding space.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ColumnKey {
    NoStatus,
    Status(String),
}

impl ColumnKey {
    fn named(name: &str) -> Self {
        Self::Status(normalized(name))
    }

    /// Tells the column apart from the others. Empty for the one of items
    /// without a status.
    pub fn name(&self) -> &str {
        match self {
            Self::NoStatus => "",
            Self::Status(name) => name,
        }
    }

    /// The column that has this [`Self::name`].
    pub(crate) fn from_name(name: &str) -> Self {
        match name {
            "" => Self::NoStatus,
            name => Self::named(name),
        }
    }

    pub(crate) fn of(card: &Card, columns: &ColumnMap) -> Self {
        card.status().map_or(Self::NoStatus, |status| {
            Self::named(columns.column(&status.name))
        })
    }

    /// The status an item of `project` gets in this column, or `None` when none
    /// of the project's statuses go here. Of several, the one with the column's
    /// own name wins, then the project's first.
    fn status_in(&self, project: &Project, columns: &ColumnMap) -> Option<StatusChange> {
        if *self == Self::NoStatus {
            return Some(StatusChange::Clear);
        }
        let here = || {
            project
                .statuses
                .iter()
                .filter(|status| Self::named(columns.column(&status.name)) == *self)
        };
        here()
            .find(|status| Self::named(&status.name) == *self)
            .or_else(|| here().next())
            .map(|status| StatusChange::Set(status.id.clone()))
    }
}

impl<'a> Card<'a> {
    /// The item's status, if its project still has it.
    fn status(&self) -> Option<&'a Status> {
        let id = self.item.status.as_ref()?;
        self.project.statuses.iter().find(|status| status.id == *id)
    }

    /// The item's status name when `column` goes by another one.
    pub fn status_unlike(&self, column: &ColumnKey) -> Option<&'a str> {
        self.status()
            .map(|status| status.name.trim())
            .filter(|name| ColumnKey::named(name) != *column)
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

impl Project {
    /// Makes a move that was worked out earlier, perhaps before this project was
    /// loaded again. Does nothing if the item is gone.
    pub fn apply(&mut self, change: &Move) {
        let Some(index) = self.items.iter().position(|item| item.id == change.item) else {
            return;
        };
        let mut moved = self.items.remove(index);
        match &change.status {
            Some(StatusChange::Set(id)) => moved.status = Some(id.clone()),
            Some(StatusChange::Clear) => moved.status = None,
            None => {}
        }
        let index = change
            .after
            .as_ref()
            .and_then(|after| self.items.iter().position(|item| item.id == *after))
            .map_or(0, |index| index + 1);
        self.items.insert(index, moved);
    }
}

impl Workspace {
    /// Every column and its name, in the user's order. Those not in it follow:
    /// first the one for items without a status, then the others in the order
    /// projects first name them.
    pub(crate) fn all_columns(&self) -> Vec<(ColumnKey, &str)> {
        let mut columns = vec![(ColumnKey::NoStatus, NO_STATUS)];
        for status in self.projects.iter().flat_map(|project| &project.statuses) {
            let name = self.columns.column(&status.name);
            let key = ColumnKey::named(name);
            if columns.iter().all(|(known, _)| *known != key) {
                columns.push((key, name));
            }
        }
        columns.sort_by_key(|(key, _)| self.column_order.position(key).unwrap_or(usize::MAX));
        columns
    }

    /// The name of the column `card` is in.
    pub fn column_name<'a>(&'a self, card: &Card<'a>) -> &'a str {
        card.status()
            .map_or(NO_STATUS, |status| self.columns.column(&status.name))
    }

    /// All projects on one board. The column for items without a status is left
    /// out when it is empty, and so are columns the filter hides.
    pub fn board(&self) -> Vec<Column<'_>> {
        let mut columns: Vec<_> = self
            .all_columns()
            .into_iter()
            .filter(|(key, _)| self.shows_column(key))
            .map(|(key, name)| Column {
                key,
                name,
                cards: vec![],
            })
            .collect();
        for card in self.cards() {
            let key = ColumnKey::of(&card, &self.columns);
            if let Some(column) = columns.iter_mut().find(|column| column.key == key) {
                column.cards.push(card);
            }
        }
        columns.retain(|column| column.key != ColumnKey::NoStatus || !column.cards.is_empty());
        columns
    }

    /// The columns that take a status of the item's own project.
    pub fn columns_accepting(&self, item: &ItemId) -> Vec<ColumnKey> {
        let Some((project, _)) = self.locate(item) else {
            return vec![];
        };
        self.board()
            .into_iter()
            .map(|column| column.key)
            .filter(|key| {
                key.status_in(&self.projects[project], &self.columns)
                    .is_some()
            })
            .collect()
    }

    /// Moves an item and reports what changed. An item dropped among another
    /// project's cards goes to the nearest spot in its own project's group.
    ///
    /// Returns `None`, leaving everything untouched, when the item or target is
    /// unknown, the item's project lacks the status, or nothing would change.
    pub fn move_item(&mut self, item: &ItemId, placement: &Placement) -> Option<Move> {
        let (project_index, _) = self.locate(item)?;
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

        let status = to.key.status_in(project, &self.columns)?;
        let after = above(to, to_index);
        let same_column = from.key == to.key;
        if same_column && after == above(from, from_index) {
            return None;
        }

        let change = Move {
            project: project.id.clone(),
            item: item.clone(),
            status: (!same_column).then_some(status),
            after,
        };
        self.projects[project_index].apply(&change);
        Some(change)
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
    use crate::{Item, ItemKind};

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
                    assignees: vec![],
                    labels: vec![],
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
            ..Workspace::default()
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
    fn a_mapped_status_joins_the_column_it_is_sent_to() {
        let mut workspace = workspace();
        workspace.columns.set("Blocked", "Todo");
        let names: Vec<_> = workspace.board().iter().map(|column| column.name).collect();
        assert_eq!(names, ["Todo", "Doing", "Done"]);
        assert_eq!(column(&workspace, "Todo"), ["a", "b", "c", "x", "y"]);

        let board = workspace.board();
        let unlike = |index: usize| board[0].cards[index].status_unlike(&board[0].key);
        assert_eq!(unlike(3), None);
        assert_eq!(unlike(4), Some("Blocked"));
    }

    #[test]
    fn moving_within_a_shared_column_keeps_the_status() {
        let mut workspace = workspace();
        workspace.columns.set("Blocked", "Todo");
        let change = workspace.move_item(&item("y"), &Placement::Before(item("x")));
        assert_eq!(change.unwrap().status, None);
        assert_eq!(column(&workspace, "Todo"), ["a", "b", "c", "y", "x"]);
    }

    #[test]
    fn a_shared_column_sets_its_own_name_or_else_the_first_status_sent_there() {
        let mut workspace = workspace();
        workspace.columns.set("Blocked", "Doing");
        let change = workspace.move_item(&item("x"), &end_of("Doing"));
        assert_eq!(change.unwrap().status, set("two:Blocked"));

        workspace.columns.set("Todo", "Doing");
        let change = workspace.move_item(&item("a"), &end_of("Done"));
        assert_eq!(change.unwrap().status, set("one:Done"));
        let change = workspace.move_item(&item("a"), &end_of("Doing"));
        assert_eq!(change.unwrap().status, set("one:Doing"));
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
    fn a_move_can_be_made_again_on_a_fresh_copy() {
        let mut moved = workspace();
        let mut copy = moved.projects[0].clone();
        let change = moved.move_item(&item("b"), &end_of("Doing")).unwrap();
        copy.apply(&change);
        assert_eq!(copy, moved.projects[0]);
        copy.apply(&change);
        assert_eq!(copy, moved.projects[0], "twice is the same as once");

        copy.items.retain(|other| other.id != item("b"));
        let without = copy.clone();
        copy.apply(&change);
        assert_eq!(copy, without);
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
