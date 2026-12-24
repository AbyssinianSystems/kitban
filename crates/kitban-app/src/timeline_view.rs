use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::{ScrollableElement as _, ScrollbarAxis};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    Div, Pixels, Point, ScrollHandle, SharedString, Size, TestSupportExt as _, Window, div, point,
    px,
};
use jiff::{ToSpan as _, civil::Date};
use kitban_core::{Card, DateSpan, Project, Timeline, Workspace};

use crate::card_parts::{Phase, days, number};
use crate::icons::StatusIcon;
use crate::theme;

const DAY_WIDTH: f32 = 24.;
const ROW_HEIGHT: f32 = 48.;
const HEADING_HEIGHT: f32 = 36.;
const AXIS_HEIGHT: f32 = 48.;
const LABEL_WIDTH: f32 = 320.;
/// Room for the longest dates, such as "Dec 21 to Jan 15", and the check mark.
const DATES_WIDTH: f32 = 128.;

/// The whole weeks the timeline spans, starting on a Monday.
struct Axis {
    start: Date,
    days: i32,
}

impl Axis {
    /// Covers every item and `today`, and at least `min_days`.
    fn new(timeline: &Timeline, today: Date, min_days: i32) -> Self {
        let spans = || {
            let cards = timeline.groups.iter().flat_map(|group| &group.cards);
            cards.filter_map(|card| card.item.dates)
        };
        let first = spans().map(|dates| dates.start).fold(today, Date::min);
        let last = spans().map(|dates| dates.end).fold(today, Date::max);
        let start = first - i64::from(first.weekday().to_monday_zero_offset()).days();
        let days = (days_between(start, last) + 1).max(min_days);
        Self {
            start,
            days: (days + 6) / 7 * 7,
        }
    }

    fn x(&self, day: Date) -> Pixels {
        width(days_between(self.start, day))
    }

    /// The days in view, given how far the axis is scrolled and how wide it is.
    fn days(&self, left: Pixels, view: Pixels) -> impl Iterator<Item = Date> {
        let start = self.start;
        let first = (left / px(DAY_WIDTH)) as i32;
        let count = (view / px(DAY_WIDTH)) as i32 + 2;
        (first..self.days.min(first + count)).map(move |day| start + i64::from(day).days())
    }

    fn mondays(&self) -> impl Iterator<Item = Date> {
        let start = self.start;
        (0..self.days)
            .step_by(7)
            .map(move |day| start + i64::from(day).days())
    }
}

fn days_between(from: Date, to: Date) -> i32 {
    from.duration_until(to).as_hours() as i32 / 24
}

fn width(days: i32) -> Pixels {
    px(days as f32 * DAY_WIDTH)
}

/// The days on screen beside the titles, as distances from the start of the axis.
#[derive(Clone, Copy)]
struct View {
    left: Pixels,
    right: Pixels,
}

/// A project's heading and rows, and how far down they are.
struct Section<'a> {
    project: &'a Project,
    top: Pixels,
    /// Unfinished cards first.
    cards: Vec<(Card<'a>, Phase)>,
}

impl Section<'_> {
    fn row_top(&self, row: usize) -> Pixels {
        self.top + px(HEADING_HEIGHT + row as f32 * ROW_HEIGHT)
    }

    fn bottom(&self) -> Pixels {
        self.row_top(self.cards.len())
    }
}

fn sections<'a>(workspace: &'a Workspace, timeline: Timeline<'a>) -> Vec<Section<'a>> {
    let mut top = px(AXIS_HEIGHT);
    let groups = timeline.groups.into_iter();
    groups
        .map(|group| {
            let phase = |card: &Card| Phase::of(workspace.column_name(card));
            let cards = group.cards.into_iter();
            let mut cards: Vec<_> = cards.map(|card| (card, phase(&card))).collect();
            // Stable, so each half keeps its order by date.
            cards.sort_by_key(|(_, phase)| *phase == Phase::Done);
            let section = Section {
                project: group.project,
                top,
                cards,
            };
            top = section.bottom();
            section
        })
        .collect()
}

/// The timeline and where it is scrolled to.
#[derive(Default)]
pub struct TimelineView {
    scroll: ScrollHandle,
    /// The first day on the axis when last drawn.
    start: Option<Date>,
    /// Where it was put before the user scrolled.
    opened_at: Option<Point<Pixels>>,
}

impl TimelineView {
    /// Draws the rows in view. Titles stay at the left, and the dates and the
    /// project's heading at the top, while the bars scroll both ways.
    pub fn render(
        &mut self,
        workspace: &Workspace,
        today: Date,
        window: &Window,
    ) -> impl IntoElement + use<> {
        let timeline = workspace.timeline();
        let view = window.viewport_size();
        let axis = Axis::new(&timeline, today, (view.width / px(DAY_WIDTH)) as i32);
        let sections = sections(workspace, timeline);
        let height = sections.last().map_or(px(AXIS_HEIGHT), Section::bottom);
        // Unknown until first drawn, when the window is close enough.
        let shown = match self.scroll.bounds().size {
            size if size == Size::default() => view,
            size => size,
        };
        let end = point(
            (px(LABEL_WIDTH) + width(axis.days) - shown.width).max(px(0.)),
            (height - shown.height).max(px(0.)),
        );
        // The titles and dates are placed by the scroll offset, so it must not
        // run past the end of a short timeline.
        let today_x = -(axis.x(today - 7.days()).max(px(0.)).min(end.x));
        let offset = self.follow(&axis, today_x, end);
        let days_shown = View {
            left: -offset.x,
            right: -offset.x + shown.width - px(LABEL_WIDTH),
        };
        let (top, bottom) = (-offset.y, -offset.y + view.height);

        let mondays: Vec<_> = axis.mondays().map(|day| (axis.x(day), day)).collect();
        let weeks = mondays.iter().flat_map(|(x, _)| {
            let band = || div().absolute().top_0().bottom_0();
            let start = band().left(*x).border_l_1().border_color(theme::ELEVATED);
            let weekend = band().left(*x + width(5)).w(width(2)).bg(theme::WEEKEND);
            [start, weekend]
        });
        let shown_rows = sections.iter().flat_map(|section| {
            let rows = section.cards.iter().enumerate();
            rows.map(|(row, card)| (section.row_top(row), card))
                .filter(|(y, _)| *y + px(ROW_HEIGHT) > top && *y < bottom)
                .map(|(y, (card, phase))| {
                    let status = workspace.column_name(card);
                    card_row(card, *phase, status, y, &axis, days_shown)
                })
        });
        let headings = sections
            .iter()
            .filter(|section| section.bottom() > top && section.top < bottom)
            .map(|section| {
                // Stays under the dates until the project's last row pushes it out.
                let pinned = top + px(AXIS_HEIGHT);
                let last = section.bottom() - px(HEADING_HEIGHT);
                heading(section, section.top.max(pinned.min(last)), -offset.x)
            });
        let week_names = mondays.iter().map(|(x, day)| {
            div()
                .absolute()
                .top(px(4.))
                .left(*x)
                .pl_2()
                .text_size(px(13.))
                .font_medium()
                .text_color(theme::TEXT_SOFT)
                .child(day.strftime("%b %-d").to_string())
        });
        let day_numbers = axis.days(-offset.x, view.width).map(|day| {
            let number = div()
                .min_w(px(20.))
                .rounded(px(6.))
                .text_center()
                .text_size(px(11.))
                .line_height(px(18.))
                .child(day.day().to_string());
            h_flex()
                .absolute()
                .bottom(px(4.))
                .left(axis.x(day))
                .w(px(DAY_WIDTH))
                .justify_center()
                .child(if day == today {
                    number
                        .bg(theme::TEAL)
                        .text_color(theme::BACKGROUND)
                        .font_semibold()
                } else {
                    number.text_color(theme::TEXT_MUTED)
                })
        });

        let sheet = div()
            .relative()
            .flex_none()
            .w(px(LABEL_WIDTH) + width(axis.days))
            .h(height)
            .min_h_full()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(LABEL_WIDTH))
                    .w(width(axis.days))
                    .bottom_0()
                    .children(weeks)
                    .child(
                        div()
                            .id("timeline-today")
                            .test_support()
                            .absolute()
                            .top(px(AXIS_HEIGHT))
                            .bottom_0()
                            .left(axis.x(today))
                            .w(px(DAY_WIDTH))
                            .bg(theme::TEAL_TINT)
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(px(DAY_WIDTH / 2. - 1.))
                                    .w(px(2.))
                                    .bg(theme::TEAL_BRIGHT),
                            ),
                    ),
            )
            // Hides the weeks beside the titles, also below the last one.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(-offset.x)
                    .w(px(LABEL_WIDTH))
                    .bg(theme::BACKGROUND)
                    .border_r_1()
                    .border_color(theme::LINE),
            )
            .children(shown_rows)
            .children(headings)
            .child(
                div()
                    .id("timeline-dates")
                    .test_support()
                    .absolute()
                    .top(-offset.y)
                    .left(px(LABEL_WIDTH))
                    .w(width(axis.days))
                    .h(px(AXIS_HEIGHT))
                    .bg(theme::BACKGROUND)
                    .border_b_1()
                    .border_color(theme::LINE)
                    .children(week_names)
                    .children(day_numbers),
            )
            // Covers the titles and dates where they would cross.
            .child(
                h_flex()
                    .absolute()
                    .top(-offset.y)
                    .left(-offset.x)
                    .w(px(LABEL_WIDTH))
                    .h(px(AXIS_HEIGHT))
                    .justify_end()
                    .pr_3()
                    .bg(theme::BACKGROUND)
                    .border_b_1()
                    .border_r_1()
                    .border_color(theme::LINE)
                    .child(self.today_button(today_x)),
            );

        div()
            .relative()
            .size_full()
            .border_t_1()
            .border_color(theme::LINE)
            .child(
                div()
                    .id("timeline")
                    .test_support()
                    .size_full()
                    .overflow_scroll()
                    // Otherwise the wheel alone could move it sideways.
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.scroll)
                    .child(sheet),
            )
            .scrollbar(&self.scroll, ScrollbarAxis::Both)
    }

    /// Brings today back without moving up or down.
    fn today_button(&self, today_x: Pixels) -> Button {
        let scroll = self.scroll.clone();
        Button::new("go-to-today")
            .ghost()
            .small()
            .border_1()
            .border_color(theme::LINE_STRONG)
            .label("Today")
            .on_click(move |_, window, _| {
                scroll.set_offset(point(today_x, scroll.offset().y));
                window.refresh();
            })
    }

    /// Shows the first project and the week before today, until the user
    /// scrolls. From then on it keeps the same dates in view when a project that
    /// loads later moves the start of the axis.
    ///
    /// `end` is as far as the content scrolls.
    fn follow(&mut self, axis: &Axis, today_x: Pixels, end: Point<Pixels>) -> Point<Pixels> {
        let mut offset = self.scroll.offset();
        let untouched = self.opened_at.is_none_or(|at| offset == at);
        let start = self.start.replace(axis.start);
        if untouched {
            offset = point(today_x, px(0.));
            self.opened_at = Some(offset);
        } else if let Some(start) = start {
            offset.x = (offset.x - axis.x(start)).min(px(0.));
            // A filter can leave less than was scrolled past.
            offset = point(offset.x.max(-end.x), offset.y.max(-end.y));
        }
        self.scroll.set_offset(offset);
        offset
    }
}

/// A project's name and how many of its cards are shown, across the whole width.
fn heading(section: &Section, top: Pixels, left: Pixels) -> impl IntoElement + use<> {
    let id: SharedString = format!("group-{}", section.project.id.0).into();
    let count = section.cards.len();
    let cards = if count == 1 { "card" } else { "cards" };
    div()
        .id(id)
        .test_support()
        .absolute()
        .top(top)
        .left_0()
        .w_full()
        .h(px(HEADING_HEIGHT))
        .bg(theme::ELEVATED)
        .border_b_1()
        .border_color(theme::LINE)
        .child(
            h_flex()
                .absolute()
                .top_0()
                .left(left)
                .w(px(LABEL_WIDTH))
                .h_full()
                .gap_3()
                .pl_5()
                .pr_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_semibold()
                        .child(section.project.title.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme::TEXT_MUTED)
                        .child(format!("{count} {cards}")),
                ),
        )
}

/// A card's title and bar on one line, so the eye can follow it across.
fn card_row(
    card: &Card,
    phase: Phase,
    status: &str,
    top: Pixels,
    axis: &Axis,
    view: View,
) -> impl IntoElement + use<> {
    let id: SharedString = format!("row-{}", card.item.id.0).into();
    let title: SharedString = card.item.title.clone().into();
    let when = card.item.dates.map_or("No dates".into(), days);
    let details: SharedString = format!("{status}, {when}").into();
    let line = div()
        .absolute()
        .bottom_0()
        .left_0()
        .w_full()
        .h(px(1.))
        .bg(theme::ELEVATED);
    div()
        .absolute()
        .top(top)
        .left_0()
        .w_full()
        .h(px(ROW_HEIGHT))
        .id(id.clone())
        .test_support()
        .group(id.clone())
        .hover(|style| style.bg(theme::CARD))
        .tooltip(move |window, cx| {
            let (title, details) = (title.clone(), details.clone());
            Tooltip::element(move |_, _| {
                v_flex()
                    .max_w(px(360.))
                    .child(title.clone())
                    .child(div().text_color(theme::TEXT_MUTED).child(details.clone()))
            })
            .build(window, cx)
        })
        .map(|this| match card.item.dates {
            Some(dates) => this.children(bar(card, phase, dates, axis, view)),
            // Stays in view, since it belongs to no day.
            None => this.child(note("No dates".into()).left(view.left + px(LABEL_WIDTH + 4.))),
        })
        .child(label(card, phase, view.left).group_hover(id, |style| style.bg(theme::CARD)))
        .child(line)
}

/// Text on a row, outside its bar.
fn note(text: String) -> Div {
    div()
        .absolute()
        .top(px(14.))
        .px_2()
        .whitespace_nowrap()
        .text_xs()
        .line_height(px(20.))
        .text_color(theme::TEXT_MUTED)
        // Keeps today's line from running through the words.
        .child(div().bg(theme::BACKGROUND).rounded(px(4.)).child(text))
}

/// The part of a line that stays at the left, hiding bars that scroll under it.
fn label(card: &Card, phase: Phase, left: Pixels) -> impl InteractiveElement + IntoElement + use<> {
    let id: SharedString = format!("title-{}", card.item.id.0).into();
    h_flex()
        .id(id)
        .test_support()
        .absolute()
        .top_0()
        .left(left)
        .w(px(LABEL_WIDTH))
        .h_full()
        .gap_3()
        .pl_5()
        .pr_3()
        .bg(theme::BACKGROUND)
        .border_r_1()
        .border_color(theme::LINE)
        .child(StatusIcon(phase))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .line_height(px(18.))
                .font_medium()
                .text_color(phase.ink())
                .line_clamp(2)
                .text_ellipsis()
                .child(card.item.title.clone()),
        )
        .children(number(card).map(|number| number.text_xs().text_color(theme::TEXT_MUTED)))
}

/// Where a bar's dates go, so that they show whenever part of the bar does.
#[derive(Debug, PartialEq)]
enum DatesAt {
    After,
    Inside,
    Before,
}

impl DatesAt {
    fn of(left: Pixels, right: Pixels, view: View) -> Self {
        let room = px(DATES_WIDTH);
        let in_view = right.min(view.right) - left.max(view.left);
        if right + room <= view.right || in_view <= px(0.) {
            Self::After
        } else if in_view >= room {
            Self::Inside
        } else {
            Self::Before
        }
    }
}

/// The bar and, unless they fit only inside it, its dates beside it.
fn bar(
    card: &Card,
    phase: Phase,
    dates: DateSpan,
    axis: &Axis,
    view: View,
) -> Vec<gpui_kit::AnyElement> {
    let id: SharedString = format!("bar-{}", card.item.id.0).into();
    let look = phase.bar();
    let left = axis.x(dates.start);
    // Both ends are whole days, so a one-day item is one day wide.
    let right = axis.x(dates.end) + width(1);
    let dates_at = DatesAt::of(left, right, view);
    let content = h_flex()
        .absolute()
        .top_0()
        .bottom_0()
        // Follows the part of the bar in view.
        .left((view.left - left).max(px(0.)))
        .pl(px(5.))
        .gap(px(5.))
        .whitespace_nowrap()
        .text_xs()
        .text_color(look.text)
        .when(phase == Phase::Done, |this| {
            this.child(Icon::new(IconName::Check).size(px(12.)).flex_none())
        })
        .when(dates_at == DatesAt::Inside, |this| this.child(days(dates)));
    let bar = div()
        .id(id)
        .test_support()
        .absolute()
        .top(px(12.))
        .left(px(LABEL_WIDTH) + left)
        .w(right - left)
        .h(px(ROW_HEIGHT - 24.))
        .overflow_hidden()
        .rounded(px(7.))
        .border_1()
        .when(phase == Phase::Waiting, |this| this.border_dashed())
        .border_color(look.edge)
        .bg(look.fill)
        .child(content);
    let beside = match dates_at {
        DatesAt::After => Some(note(days(dates)).left(px(LABEL_WIDTH) + right)),
        DatesAt::Before => Some(
            note(days(dates))
                .left(px(LABEL_WIDTH) + left - px(DATES_WIDTH))
                .w(px(DATES_WIDTH))
                .text_right(),
        ),
        DatesAt::Inside => None,
    };
    let beside = beside.map(IntoElement::into_any_element);
    [bar.into_any_element()].into_iter().chain(beside).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_go_where_they_can_be_read() {
        let view = View {
            left: px(1000.),
            right: px(2000.),
        };
        for (left, right, at) in [
            (1100., 1300., DatesAt::After),
            (900., 1010., DatesAt::After),
            (1100., 2500., DatesAt::Inside),
            (500., 2500., DatesAt::Inside),
            (1950., 2500., DatesAt::Before),
            (1960., 1990., DatesAt::Before),
        ] {
            assert_eq!(
                DatesAt::of(px(left), px(right), view),
                at,
                "{left} to {right}"
            );
        }
    }
}
