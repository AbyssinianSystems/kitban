use std::collections::BTreeMap;

use crate::Workspace;

/// Whether two names mean the same status: case and surrounding space do not
/// count.
pub(crate) fn normalized(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Which board column each status name goes in, for those that do not go in a
/// column of their own name. It applies to every project using the name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnMap(BTreeMap<String, String>);

impl ColumnMap {
    /// Sends `status` to `column`. Its own name takes it out of the map.
    pub fn set(&mut self, status: &str, column: &str) {
        let status = normalized(status);
        if status == normalized(column) {
            self.0.remove(&status);
        } else {
            self.0.insert(status, column.trim().into());
        }
    }

    /// The column for `status`. A column is not itself looked up again, so
    /// "Ready" can go in "Todo" while "Todo" goes in "Doing".
    pub fn column<'a>(&'a self, status: &'a str) -> &'a str {
        self.0
            .get(&normalized(status))
            .map_or(status.trim(), String::as_str)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .map(|(status, column)| (status.as_str(), column.as_str()))
    }
}

impl<S: AsRef<str>> FromIterator<(S, S)> for ColumnMap {
    fn from_iter<I: IntoIterator<Item = (S, S)>>(entries: I) -> Self {
        let mut map = Self::default();
        for (status, column) in entries {
            map.set(status.as_ref(), column.as_ref());
        }
        map
    }
}

/// A status name in use, and the column it goes in.
#[derive(Debug, PartialEq, Eq)]
pub struct StatusName<'a> {
    pub name: &'a str,
    pub column: &'a str,
    /// Titles of the projects that have it.
    pub projects: Vec<&'a str>,
}

impl Workspace {
    /// Every distinct status name, in the order projects first use them.
    pub fn status_names(&self) -> Vec<StatusName<'_>> {
        let mut names: Vec<StatusName> = vec![];
        for project in &self.projects {
            for status in &project.statuses {
                let same =
                    |known: &&mut StatusName| normalized(known.name) == normalized(&status.name);
                match names.iter_mut().find(same) {
                    Some(known) => known.projects.push(&project.title),
                    None => names.push(StatusName {
                        name: status.name.trim(),
                        column: self.columns.column(&status.name),
                        projects: vec![&project.title],
                    }),
                }
            }
        }
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_whatever_their_case_and_spacing() {
        let map = ColumnMap::from_iter([("Backlog ", "Todo")]);
        assert_eq!(map.column(" BACKLOG"), "Todo");
        assert_eq!(map.column(" Ready "), "Ready");
    }

    #[test]
    fn a_status_sent_back_to_its_own_name_leaves_the_map() {
        let mut map = ColumnMap::from_iter([("Backlog", "Todo")]);
        map.set("Backlog", "backlog");
        assert_eq!(map, ColumnMap::default());
    }

    #[test]
    fn a_column_is_not_looked_up_again() {
        let map = ColumnMap::from_iter([("Ready", "Todo"), ("Todo", "Doing")]);
        assert_eq!(map.column("Ready"), "Todo");
        assert_eq!(map.column("Todo"), "Doing");
    }
}
