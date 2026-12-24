//! Projects, and the board and timeline that combine them. No UI, network or
//! storage dependency, but the app can serialize projects to keep them.

mod board;
mod columns;
mod filter;
mod order;
mod project;
mod timeline;

pub use board::{Column, ColumnKey, Move, Placement, StatusChange};
pub use columns::{ColumnMap, StatusName};
pub use filter::{Facet, FacetOption, Filter};
pub use order::{ColumnOrder, ColumnPlacement};
pub use project::{
    Card, DateSource, DateSpan, Item, ItemId, ItemKind, Project, ProjectId, Status, StatusId,
};
pub use timeline::{Timeline, TimelineGroup};

/// Every project the user is looking at, shown together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Workspace {
    pub projects: Vec<Project>,
    pub columns: ColumnMap,
    pub column_order: ColumnOrder,
    /// Which cards the board and timeline show.
    pub filter: Filter,
}

impl Workspace {
    /// The cards the filter lets through.
    fn cards(&self) -> impl Iterator<Item = Card<'_>> {
        self.projects
            .iter()
            .flat_map(|project| project.items.iter().map(move |item| Card { project, item }))
            .filter(|card| self.matches(card))
    }
}
