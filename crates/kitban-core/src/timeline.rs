use crate::{Card, Workspace};

#[derive(Debug, PartialEq, Eq)]
pub struct Timeline<'a> {
    /// Earliest start first, then earliest end.
    pub dated: Vec<Card<'a>>,
    pub undated: Vec<Card<'a>>,
}

impl Workspace {
    pub fn timeline(&self) -> Timeline<'_> {
        let (mut dated, undated): (Vec<_>, Vec<_>) =
            self.cards().partition(|card| card.item.dates.is_some());
        dated.sort_by_key(|card| card.item.dates.map(|dates| (dates.start, dates.end)));
        Timeline { dated, undated }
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
                })
                .collect(),
        }
    }

    #[test]
    fn projects_interleave_by_date_and_undated_items_stay_apart() {
        let workspace = Workspace {
            projects: vec![
                project("one", &[("late", Some((20, 25))), ("someday", None)]),
                project("two", &[("long", Some((5, 30))), ("short", Some((5, 6)))]),
            ],
            ..Workspace::default()
        };
        let timeline = workspace.timeline();
        let ids = |cards: &[crate::Card]| -> Vec<String> {
            cards.iter().map(|card| card.item.id.0.clone()).collect()
        };
        assert_eq!(ids(&timeline.dated), ["short", "long", "late"]);
        assert_eq!(ids(&timeline.undated), ["someday"]);
    }
}
