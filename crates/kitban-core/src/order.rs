use crate::{ColumnKey, Workspace};

/// The order the user gave the board's columns, by dragging them. Empty until
/// then. It keeps the places of columns that no open project has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnOrder(Vec<ColumnKey>);

impl ColumnOrder {
    pub(crate) fn position(&self, column: &ColumnKey) -> Option<usize> {
        self.0.iter().position(|known| known == column)
    }

    /// Adds the columns only `other` has after this one's, in the order they
    /// have there. That is where the board shows a column without a place.
    pub fn add_missing(&mut self, other: &Self) {
        for column in &other.0 {
            if self.position(column).is_none() {
                self.0.push(column.clone());
            }
        }
    }

    /// Moves `column` there, or adds it there. Says whether it could, which takes
    /// the other column that `placement` names.
    pub fn place(&mut self, column: &ColumnKey, placement: &ColumnPlacement) -> bool {
        let (ColumnPlacement::Before(anchor) | ColumnPlacement::After(anchor)) = placement;
        if anchor == column || self.position(anchor).is_none() {
            return false;
        }
        self.0.retain(|other| other != column);
        let after = usize::from(matches!(placement, ColumnPlacement::After(_)));
        let index = self
            .position(anchor)
            .map_or(self.0.len(), |index| index + after);
        self.0.insert(index, column.clone());
        true
    }

    /// The columns that `other` has too, in this order.
    #[must_use]
    pub fn shared_with(&self, other: &Self) -> Self {
        let shared = self
            .0
            .iter()
            .filter(|column| other.position(column).is_some());
        Self(shared.cloned().collect())
    }

    /// This order with `column` left out.
    #[must_use]
    pub fn without(&self, column: &ColumnKey) -> Self {
        Self(
            self.0
                .iter()
                .filter(|other| *other != column)
                .cloned()
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The columns' names as [`ColumnKey::name`] has them, to make the same
    /// order from later.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(ColumnKey::name)
    }
}

impl<S: AsRef<str>> FromIterator<S> for ColumnOrder {
    fn from_iter<I: IntoIterator<Item = S>>(names: I) -> Self {
        let mut order = Self::default();
        for name in names {
            let column = ColumnKey::from_name(name.as_ref());
            if order.position(&column).is_none() {
                order.0.push(column);
            }
        }
        order
    }
}

/// Where to put a column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnPlacement {
    Before(ColumnKey),
    After(ColumnKey),
}

impl Workspace {
    /// Moves a column and says whether that changed the board. If not, the order
    /// stays as it was.
    pub fn move_column(&mut self, column: &ColumnKey, placement: &ColumnPlacement) -> bool {
        let shown = |workspace: &Self| -> Vec<_> {
            let board = workspace.board().into_iter();
            board.map(|column| column.key).collect()
        };
        let before = shown(self);

        // With the columns that are not on the board, so they keep their places.
        let mut order = self.column_order.clone();
        for (key, _) in self.all_columns() {
            if order.position(&key).is_none() {
                order.0.push(key);
            }
        }
        if !order.place(column, placement) {
            return false;
        }

        let earlier = std::mem::replace(&mut self.column_order, order);
        let moved = shown(self) != before;
        if !moved {
            self.column_order = earlier;
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Facet, Item, ItemId, ItemKind, Project, ProjectId, Status, StatusId};

    fn project(id: &str, statuses: &[&str]) -> Project {
        Project {
            id: ProjectId(id.into()),
            title: id.into(),
            statuses: statuses
                .iter()
                .map(|name| Status {
                    id: StatusId(format!("{id}:{name}")),
                    name: (*name).into(),
                })
                .collect(),
            items: vec![],
        }
    }

    fn workspace() -> Workspace {
        Workspace {
            projects: vec![
                project("one", &["Todo", "Doing", "Done"]),
                project("two", &["Backlog", "Done", "Ready"]),
            ],
            ..Workspace::default()
        }
    }

    fn names(workspace: &Workspace) -> Vec<&str> {
        workspace.board().iter().map(|column| column.name).collect()
    }

    fn key(name: &str) -> ColumnKey {
        ColumnKey::from_name(name)
    }

    fn before(name: &str) -> ColumnPlacement {
        ColumnPlacement::Before(key(name))
    }

    fn after(name: &str) -> ColumnPlacement {
        ColumnPlacement::After(key(name))
    }

    #[test]
    fn a_column_moves_before_or_after_another() {
        let mut workspace = workspace();
        assert_eq!(
            names(&workspace),
            ["Todo", "Doing", "Done", "Backlog", "Ready"]
        );
        assert!(workspace.move_column(&key("Backlog"), &before("Todo")));
        assert!(workspace.move_column(&key("Done"), &after("Ready")));
        assert_eq!(
            names(&workspace),
            ["Backlog", "Todo", "Doing", "Ready", "Done"]
        );
    }

    #[test]
    fn moves_that_change_nothing_leave_the_order_alone() {
        let mut workspace = workspace();
        workspace
            .filter
            .choose(Facet::Status, vec!["todo".into(), "done".into()]);
        let original = workspace.clone();
        for (column, placement) in [
            ("Todo", before("Todo")),
            ("Todo", after("Todo")),
            // Only the hidden "Doing" is between them.
            ("Todo", before("Done")),
            ("Done", after("Todo")),
            ("Todo", after("missing")),
            ("missing", after("Todo")),
        ] {
            assert!(!workspace.move_column(&key(column), &placement));
            assert_eq!(workspace, original);
        }
    }

    #[test]
    fn a_column_not_in_the_order_comes_after_the_ordered_ones() {
        let mut workspace = workspace();
        workspace.column_order = ["done", "todo"].into_iter().collect();
        assert_eq!(
            names(&workspace),
            ["Done", "Todo", "Doing", "Backlog", "Ready"]
        );
    }

    #[test]
    fn a_filtered_out_column_keeps_its_place() {
        let mut workspace = workspace();
        workspace.move_column(&key("Ready"), &before("Doing"));
        workspace
            .filter
            .choose(Facet::Status, vec!["todo".into(), "done".into()]);
        assert!(workspace.move_column(&key("Done"), &before("Todo")));
        assert_eq!(names(&workspace), ["Done", "Todo"]);
        workspace.filter.choose(Facet::Status, vec![]);
        assert_eq!(
            names(&workspace),
            ["Done", "Todo", "Ready", "Doing", "Backlog"]
        );
    }

    #[test]
    fn a_column_of_a_closed_project_keeps_its_place() {
        let mut workspace = workspace();
        workspace.move_column(&key("Backlog"), &before("Doing"));
        let closed = workspace.projects.pop().unwrap();
        assert!(workspace.move_column(&key("Done"), &before("Todo")));
        assert_eq!(names(&workspace), ["Done", "Todo", "Doing"]);
        workspace.projects.push(closed);
        assert_eq!(
            names(&workspace),
            ["Done", "Todo", "Backlog", "Doing", "Ready"]
        );
    }

    #[test]
    fn the_column_without_a_status_moves_like_the_others() {
        let mut workspace = workspace();
        workspace.projects[0].items.push(Item {
            id: ItemId("a".into()),
            kind: ItemKind::Draft,
            title: "a".into(),
            reference: None,
            status: None,
            dates: None,
            assignees: vec![],
            labels: vec![],
            closed: false,
        });
        assert!(workspace.move_column(&ColumnKey::NoStatus, &after("Todo")));
        assert_eq!(names(&workspace)[..3], ["Todo", "No status", "Doing"]);
    }

    #[test]
    fn an_order_made_from_its_own_names_is_the_same() {
        let mut workspace = workspace();
        workspace.move_column(&key("Done"), &before("Todo"));
        let order = &workspace.column_order;
        assert_eq!(order.iter().next(), Some(""), "the one for no status");
        assert_eq!(&order.iter().collect::<ColumnOrder>(), order);
        // A file edited by hand may have these.
        let edited: ColumnOrder = [" Done", "todo", "done"].into_iter().collect();
        assert_eq!(edited, ["done", "todo"].into_iter().collect());
    }

    #[test]
    fn an_order_takes_a_move_made_in_another() {
        let order = |names: &[&str]| names.iter().collect::<ColumnOrder>();
        let mut saved = order(&["idea", "todo", "done"]);
        saved.add_missing(&order(&["doing", "done", "todo", "shipped"]));
        assert_eq!(saved, order(&["idea", "todo", "done", "doing", "shipped"]));

        assert!(saved.place(&key("done"), &before("todo")));
        assert!(saved.place(&key("idea"), &after("shipped")));
        assert!(saved.place(&key("new"), &after("done")));
        let moved = order(&["done", "new", "todo", "doing", "shipped", "idea"]);
        assert_eq!(saved, moved);
        assert!(!saved.place(&key("done"), &before("missing")));
        assert!(!saved.place(&key("done"), &after("done")));
        assert_eq!(saved, moved);

        let known = order(&["todo", "idea", "done", "blocked"]);
        assert_eq!(saved.shared_with(&known), order(&["done", "todo", "idea"]));
        assert_eq!(
            known.without(&key("idea")),
            order(&["todo", "done", "blocked"])
        );
    }
}
