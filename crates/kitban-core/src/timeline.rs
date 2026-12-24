use crate::{Card, Project, Workspace};

/// Every card shown, grouped by project.
#[derive(Debug, PartialEq, Eq)]
pub struct Timeline<'a> {
    /// In workspace order. Projects with no cards to show are left out.
    pub groups: Vec<TimelineGroup<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TimelineGroup<'a> {
    pub project: &'a Project,
    /// Earliest start first, then earliest end, then those without dates.
    pub cards: Vec<Card<'a>>,
}

impl Workspace {
    pub fn timeline(&self) -> Timeline<'_> {
        let mut groups: Vec<TimelineGroup> = vec![];
        for card in self.cards() {
            match groups.last_mut() {
                Some(group) if group.project.id == card.project.id => group.cards.push(card),
                _ => groups.push(TimelineGroup {
                    project: card.project,
                    cards: vec![card],
                }),
            }
        }
        for group in &mut groups {
            group.cards.sort_by_key(|card| {
                let dates = card.item.dates.map(|dates| (dates.start, dates.end));
                (dates.is_none(), dates)
            });
        }
        Timeline { groups }
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use crate::{DateSource, DateSpan, Item, ItemId, ItemKind, Project, ProjectId, Workspace};

    fn project(id: &str, items: &[(&str, Option<(i8, i8)>)]) -> Project {
        Project {
            id: ProjectId(id.into()),
            title: id.into(),
            statuses: vec![],
            items: items
                .iter()
                .map(|(id, days)| Item {
                    id: ItemId((*id).into()),
                    kind: ItemKind::Draft,
                    title: (*id).into(),
                    reference: None,
                    status: None,
                    dates: days.map(|(start, end)| DateSpan {
                        start: date(2027, 1, start),
                        end: date(2027, 1, end),
                        source: DateSource::ProjectDates,
                    }),
                    assignees: vec![],
                    labels: vec![],
                    closed: false,
                })
                .collect(),
        }
    }

    #[test]
    fn cards_stay_with_their_project_in_date_order_with_undated_ones_last() {
        let workspace = Workspace {
            projects: vec![
                project("one", &[("someday", None), ("late", Some((20, 25)))]),
                project("empty", &[]),
                project("two", &[("long", Some((5, 30))), ("short", Some((5, 6)))]),
            ],
            ..Workspace::default()
        };
        let timeline = workspace.timeline();
        let groups: Vec<(&str, Vec<&str>)> = timeline
            .groups
            .iter()
            .map(|group| {
                let ids = group.cards.iter().map(|card| card.item.id.0.as_str());
                (group.project.title.as_str(), ids.collect())
            })
            .collect();
        assert_eq!(
            groups,
            [
                ("one", vec!["late", "someday"]),
                ("two", vec!["short", "long"])
            ]
        );
    }
}
