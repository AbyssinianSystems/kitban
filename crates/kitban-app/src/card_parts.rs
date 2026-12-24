//! What the board and timeline both show about a card.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Rgba, SharedString, Svg, Window, div, px, svg};
use kitban_core::{Card, DateSpan, ItemKind};

use crate::theme;

/// How far along a status is. GitHub does not say, so its name has to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Waiting,
    Ready,
    Started,
    Review,
    Done,
}

impl Phase {
    /// Any name without a known word counts as ready to start.
    pub fn of(status: &str) -> Self {
        // In this order, so "Ready for review" is in review and "Not started"
        // is waiting.
        const WORDS: [(Phase, &[&str]); 4] = [
            (Phase::Review, &["review", "qa", "test", "testing"]),
            (
                Phase::Waiting,
                &[
                    "backlog", "icebox", "ideas", "later", "someday", "blocked", "hold", "triage",
                    "no", "not",
                ],
            ),
            (
                Phase::Done,
                &[
                    "done",
                    "complete",
                    "completed",
                    "closed",
                    "shipped",
                    "released",
                    "merged",
                    "canceled",
                    "cancelled",
                ],
            ),
            (
                Phase::Started,
                &["progress", "doing", "started", "active", "working", "wip"],
            ),
        ];
        let status = status.to_lowercase();
        let words: Vec<_> = status
            .split(|letter: char| !letter.is_alphanumeric())
            .collect();
        WORDS
            .iter()
            .find(|(_, known)| known.iter().any(|word| words.contains(word)))
            .map_or(Self::Ready, |(phase, _)| *phase)
    }

    /// The fill and edge of a timeline bar.
    pub fn bar(self) -> (Rgba, Rgba) {
        const FAINT_EDGE: u32 = 0x52525b;
        match self {
            Self::Waiting => (gpui_kit::rgba(0), gpui_kit::rgb(FAINT_EDGE)),
            Self::Ready => (theme::LINE, gpui_kit::rgb(FAINT_EDGE)),
            Self::Started => (theme::TEAL, theme::TEAL),
            Self::Review => (gpui_kit::rgb(0x17564f), theme::TEAL),
            Self::Done => (theme::ELEVATED, theme::LINE),
        }
    }

    /// The color of a card's title.
    pub fn ink(self) -> Rgba {
        match self {
            Self::Done => theme::TEXT_MUTED,
            _ => theme::TEXT,
        }
    }
}

/// A ring that fills up as work moves along.
pub fn status_glyph(phase: Phase) -> Svg {
    let (path, color) = match phase {
        Phase::Waiting => ("glyph/waiting.svg", theme::TEXT_MUTED),
        Phase::Ready => ("glyph/ready.svg", theme::TEXT_MUTED),
        Phase::Started => ("glyph/started.svg", theme::TEAL_BRIGHT),
        Phase::Review => ("glyph/review.svg", theme::TEAL_BRIGHT),
        Phase::Done => ("glyph/done.svg", theme::FAINT),
    };
    svg().path(path).flex_none().size(px(14.)).text_color(color)
}

pub fn kind_icon(kind: ItemKind) -> Icon {
    let icon = match kind {
        ItemKind::Draft => IconName::File,
        ItemKind::Issue => IconName::CircleDot,
        ItemKind::PullRequest => IconName::GitPullRequest,
    };
    Icon::new(icon).size(px(14.)).flex_none()
}

/// The item's number, such as "#7", when it has one.
pub fn number(card: &Card) -> Option<Div> {
    let (_, number) = card.item.reference.as_deref()?.rsplit_once('#')?;
    let number: SharedString = format!("#{number}").into();
    Some(div().flex_none().font_family(theme::MONO).child(number))
}

/// The days in words, such as "Dec 21 to 26".
pub fn days(dates: DateSpan) -> String {
    let DateSpan { start, end, .. } = dates;
    let first = start.strftime("%b %-d");
    if start == end {
        first.to_string()
    } else if (start.year(), start.month()) == (end.year(), end.month()) {
        format!("{first} to {}", end.day())
    } else {
        format!("{first} to {}", end.strftime("%b %-d"))
    }
}

/// Everyone assigned, as initials: two people, then how many more.
pub fn assignees(names: &[String]) -> impl IntoElement + use<> {
    const SHOWN: usize = 2;
    let more = names.len().saturating_sub(SHOWN);
    let badges: Vec<_> = names
        .iter()
        .take(SHOWN)
        .map(|name| {
            let initials: String = name.chars().take(2).collect();
            badge(initials.to_uppercase())
        })
        .collect();
    div()
        .flex()
        .flex_none()
        .gap(px(2.))
        .children(badges)
        .when(more > 0, |this| this.child(badge(format!("+{more}"))))
}

fn badge(text: String) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(22.))
        .rounded_full()
        .bg(theme::LINE)
        .text_color(theme::TEXT_SOFT)
        .text_size(px(10.))
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .child(text)
}

/// A small bordered label.
#[derive(IntoElement)]
pub struct Chip(pub SharedString);

impl RenderOnce for Chip {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .min_w_0()
            .truncate()
            .px(px(7.))
            .py(px(2.))
            .rounded(px(6.))
            .border_1()
            .border_color(theme::LINE)
            .bg(theme::ELEVATED)
            .text_color(theme::TEXT_SOFT)
            .child(self.0)
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use kitban_core::DateSource;

    use super::*;

    #[test]
    fn a_status_name_tells_how_far_along_it_is() {
        for (name, phase) in [
            ("Backlog", Phase::Waiting),
            ("No status", Phase::Waiting),
            ("Not started", Phase::Waiting),
            ("Todo", Phase::Ready),
            ("To do", Phase::Ready),
            ("Up next", Phase::Ready),
            ("Kitchen", Phase::Ready),
            ("🏗 In progress", Phase::Started),
            ("Ready for review", Phase::Review),
            ("✅ DONE", Phase::Done),
        ] {
            assert_eq!(Phase::of(name), phase, "{name}");
        }
    }

    #[test]
    fn days_name_the_month_again_only_when_it_changes() {
        let days = |start, end| {
            super::days(DateSpan {
                start,
                end,
                source: DateSource::ProjectDates,
            })
        };
        assert_eq!(days(date(2027, 1, 5), date(2027, 1, 5)), "Jan 5");
        assert_eq!(days(date(2027, 1, 5), date(2027, 1, 9)), "Jan 5 to 9");
        assert_eq!(days(date(2027, 1, 5), date(2028, 1, 9)), "Jan 5 to Jan 9");
    }
}
