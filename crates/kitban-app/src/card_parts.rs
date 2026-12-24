//! What the board and timeline both show about a card.

use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Rgba, SharedString, Window, div, px};
use kitban_core::{Card, DateSpan, ItemKind};

use crate::assets::Glyph;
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

/// The colors of a timeline bar.
pub struct BarLook {
    pub fill: Rgba,
    pub edge: Rgba,
    /// What is written inside.
    pub text: Rgba,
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

    /// How a timeline bar looks. The fill or the edge stands out from the page by
    /// at least 3:1.
    pub fn bar(self) -> BarLook {
        let (fill, edge, text) = match self {
            Self::Waiting => (gpui_kit::rgba(0), theme::TEXT_MUTED, theme::TEXT_SOFT),
            Self::Ready => (theme::LINE_STRONG, theme::TEXT_MUTED, theme::TEXT),
            Self::Started => (theme::TEAL, theme::TEAL_BRIGHT, theme::BACKGROUND),
            Self::Review => (gpui_kit::rgb(0x17564f), theme::TEAL, theme::TEXT),
            Self::Done => (theme::ELEVATED, theme::FAINT, theme::TEXT_MUTED),
        };
        BarLook { fill, edge, text }
    }

    /// The color of a card's title.
    pub fn ink(self) -> Rgba {
        match self {
            Self::Done => theme::TEXT_MUTED,
            _ => theme::TEXT,
        }
    }
}

/// A cat that sleeps, waits, works, looks closely, then leaves a paw print.
pub fn status_glyph(phase: Phase) -> Icon {
    let (shape, color) = status_look(phase);
    Icon::new(shape).size(px(18.)).flex_none().text_color(color)
}

fn status_look(phase: Phase) -> (Glyph, Rgba) {
    match phase {
        Phase::Waiting => (Glyph::Waiting, theme::TEXT_MUTED),
        Phase::Ready => (Glyph::Ready, theme::TEXT_MUTED),
        Phase::Started => (Glyph::Started, theme::TEAL_BRIGHT),
        Phase::Review => (Glyph::Review, theme::TEAL_BRIGHT),
        Phase::Done => (Glyph::Done, theme::FAINT),
    }
}

pub fn kind_icon(kind: ItemKind) -> Icon {
    Icon::new(kind_glyph(kind)).size(px(16.)).flex_none()
}

fn kind_glyph(kind: ItemKind) -> Glyph {
    match kind {
        ItemKind::Draft => Glyph::Draft,
        ItemKind::Issue => Glyph::Issue,
        ItemKind::PullRequest => Glyph::PullRequest,
    }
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

    const PHASES: [Phase; 5] = [
        Phase::Waiting,
        Phase::Ready,
        Phase::Started,
        Phase::Review,
        Phase::Done,
    ];

    fn luminance(color: Rgba) -> f32 {
        let linear = |part: f32| match part {
            part if part <= 0.04045 => part / 12.92,
            part => ((part + 0.055) / 1.055).powf(2.4),
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    fn contrast(one: Rgba, other: Rgba) -> f32 {
        let (one, other) = (luminance(one) + 0.05, luminance(other) + 0.05);
        one.max(other) / one.min(other)
    }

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
    fn every_bar_stands_out_from_the_page_and_its_text_from_the_bar() {
        for phase in PHASES {
            let look = phase.bar();
            // An empty bar shows the page through it.
            let fill = if look.fill.a == 0. {
                theme::BACKGROUND
            } else {
                look.fill
            };
            let outline = contrast(look.edge, theme::BACKGROUND);
            assert!(outline >= 3., "{phase:?} edge: {outline}");
            let text = contrast(look.text, fill);
            assert!(text >= 4.5, "{phase:?} text: {text}");
        }
    }

    #[test]
    fn every_status_and_card_type_has_its_own_glyph() {
        let kinds = [ItemKind::Draft, ItemKind::Issue, ItemKind::PullRequest];
        let glyphs: Vec<_> = PHASES
            .map(|phase| status_look(phase).0)
            .into_iter()
            .chain(kinds.map(kind_glyph))
            .collect();
        for (n, glyph) in glyphs.iter().enumerate() {
            assert!(!glyphs[..n].contains(glyph), "{glyph:?} is used twice");
        }
    }

    #[test]
    fn every_status_glyph_stands_out_from_the_page_and_a_hovered_row() {
        for phase in PHASES {
            let (_, color) = status_look(phase);
            for behind in [theme::BACKGROUND, theme::ELEVATED] {
                let contrast = contrast(color, behind);
                assert!(contrast >= 3., "{phase:?}: {contrast}");
            }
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
