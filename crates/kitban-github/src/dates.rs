use jiff::{ToSpan as _, civil::Date};
use kitban_core::{DateSource, DateSpan};

/// The dates GitHub holds for one item, from every place it can hold them.
#[derive(Default)]
pub(crate) struct ItemDates {
    /// The project's date fields, by field name.
    pub project: Vec<(String, Date)>,
    /// The first iteration field's start and length in days.
    pub iteration: Option<(Date, i64)>,
    /// The issue's own date fields, by field name.
    pub issue: Vec<(String, Date)>,
}

impl ItemDates {
    /// Picks one span. The project's own dates win over its iteration, and
    /// both win over dates the issue carries into every project.
    pub fn span(&self) -> Option<DateSpan> {
        let iteration = || {
            let (start, days) = self.iteration?;
            let end = start.checked_add((days - 1).max(0).days()).ok()?;
            Some((start, end, DateSource::ProjectIteration))
        };
        let (start, end, source) = from_fields(&self.project, DateSource::ProjectDates)
            .or_else(iteration)
            .or_else(|| from_fields(&self.issue, DateSource::IssueFields))?;
        Some(DateSpan {
            start: start.min(end),
            end: start.max(end),
            source,
        })
    }
}

/// Finds the start and end among date fields. GitHub does not say which field
/// is which, so this goes by name. With only one date, the item lasts a day.
fn from_fields(fields: &[(String, Date)], source: DateSource) -> Option<(Date, Date, DateSource)> {
    let named = |words: &[&str]| {
        fields.iter().find_map(|(name, date)| {
            name.split(|c: char| !c.is_alphanumeric())
                .any(|word| words.contains(&word.to_lowercase().as_str()))
                .then_some(*date)
        })
    };
    let start = named(&["start", "starts", "begin", "begins", "from"]);
    let end = named(&[
        "target", "due", "end", "ends", "finish", "deadline", "until",
    ]);
    let only = || match fields {
        [(_, date)] => Some(*date),
        _ => None,
    };
    let start = start.or(end).or_else(only)?;
    Some((start, end.unwrap_or(start), source))
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn fields(values: &[(&str, i8)]) -> Vec<(String, Date)> {
        values
            .iter()
            .map(|(name, day)| ((*name).into(), date(2027, 1, *day)))
            .collect()
    }

    fn span(dates: &ItemDates) -> Option<(i8, i8, DateSource)> {
        dates
            .span()
            .map(|span| (span.start.day(), span.end.day(), span.source))
    }

    #[test]
    fn project_dates_win_then_iteration_then_issue_dates() {
        let mut dates = ItemDates {
            project: fields(&[("Target date", 9), ("Start date", 4)]),
            iteration: Some((date(2027, 1, 11), 14)),
            issue: fields(&[("Start date", 20), ("Target date", 22)]),
        };
        assert_eq!(span(&dates), Some((4, 9, DateSource::ProjectDates)));
        dates.project.clear();
        assert_eq!(span(&dates), Some((11, 24, DateSource::ProjectIteration)));
        dates.iteration = None;
        assert_eq!(span(&dates), Some((20, 22, DateSource::IssueFields)));
        dates.issue.clear();
        assert_eq!(span(&dates), None);
    }

    #[test]
    fn a_single_date_lasts_one_day_whatever_its_name() {
        for name in ["Start", "Due", "Launch"] {
            let dates = ItemDates {
                project: fields(&[(name, 7)]),
                ..Default::default()
            };
            assert_eq!(span(&dates), Some((7, 7, DateSource::ProjectDates)));
        }
    }

    #[test]
    fn unrecognized_names_are_not_guessed_between() {
        let dates = ItemDates {
            // "Weekend" must not count as an end date.
            project: fields(&[("Weekend", 7), ("Launch", 8)]),
            ..Default::default()
        };
        assert_eq!(span(&dates), None);
    }

    #[test]
    fn reversed_dates_are_put_in_order() {
        let dates = ItemDates {
            project: fields(&[("Start", 9), ("End", 4)]),
            ..Default::default()
        };
        assert_eq!(span(&dates), Some((4, 9, DateSource::ProjectDates)));
    }
}
