use gpui_kit::component::scroll::{ScrollableElement as _, ScrollbarAxis};
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    Div, Pixels, Point, ScrollHandle, SharedString, Size, TestSupportExt as _, Window, div, point,
    px,
};
use jiff::{ToSpan as _, civil::Date};
use kitban_core::{Card, DateSpan, Timeline, Workspace};

use crate::card_parts::{Phase, days, number, status_glyph};
use crate::theme;

const DAY_WIDTH: f32 = 24.;
const ROW_HEIGHT: f32 = 48.;
const AXIS_HEIGHT: f32 = 48.;
const LABEL_WIDTH: f32 = 320.;

/// The whole weeks the timeline spans, starting on a Monday.
struct Axis {
    start: Date,
    days: i32,
}

impl Axis {
    /// Covers every item and `today`, and at least `min_days`.
    fn new(timeline: &Timeline, today: Date, min_days: i32) -> Self {
        let spans = || timeline.dated.iter().filter_map(|card| card.item.dates);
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
    /// Draws the rows in view. Titles stay at the left and dates at the top
    /// while the bars scroll both ways.
    pub fn render(
        &mut self,
        workspace: &Workspace,
        today: Date,
        window: &Window,
    ) -> impl IntoElement + use<> {
        let timeline = &workspace.timeline();
        let view = window.viewport_size();
        let axis = Axis::new(timeline, today, (view.width / px(DAY_WIDTH)) as i32);
        let rows: Vec<_> = timeline.dated.iter().chain(&timeline.undated).collect();
        let height = px(AXIS_HEIGHT + rows.len() as f32 * ROW_HEIGHT);
        // Unknown until first drawn, when the window is close enough.
        let shown = match self.scroll.bounds().size {
            size if size == Size::default() => view,
            size => size,
        };
        let end = point(
            (px(LABEL_WIDTH) + width(axis.days) - shown.width).max(px(0.)),
            (height - shown.height).max(px(0.)),
        );
        let offset = self.follow(timeline, &axis, today, end);
        let first = (-offset.y / px(ROW_HEIGHT)).max(0.) as usize;
        let count = (view.height / px(ROW_HEIGHT)) as usize + 2;
        let visible = || rows.iter().enumerate().skip(first).take(count);

        let mondays: Vec<_> = axis.mondays().map(|day| (axis.x(day), day)).collect();
        let weeks = mondays.iter().flat_map(|(x, _)| {
            let band = || div().absolute().top_0().bottom_0();
            let start = band().left(*x).border_l_1().border_color(theme::ELEVATED);
            let weekend = band().left(*x + width(5)).w(width(2)).bg(theme::WEEKEND);
            [start, weekend]
        });
        let shown_rows = visible().map(|(row, card)| {
            let phase = Phase::of(workspace.column_name(card));
            card_row(card, phase, row, &axis, -offset.x)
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
                            .bg(theme::TEAL_TINT),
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
                div()
                    .absolute()
                    .top(-offset.y)
                    .left(-offset.x)
                    .w(px(LABEL_WIDTH))
                    .h(px(AXIS_HEIGHT))
                    .bg(theme::BACKGROUND)
                    .border_b_1()
                    .border_r_1()
                    .border_color(theme::LINE),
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

    /// Shows the first unfinished item and the week before today, until the
    /// user scrolls. From then on it keeps the same dates in view when a project
    /// that loads later moves the start of the axis.
    ///
    /// `end` is as far as the content scrolls.
    fn follow(
        &mut self,
        timeline: &Timeline,
        axis: &Axis,
        today: Date,
        end: Point<Pixels>,
    ) -> Point<Pixels> {
        let mut offset = self.scroll.offset();
        let untouched = self.opened_at.is_none_or(|at| offset == at);
        let start = self.start.replace(axis.start);
        if untouched {
            let row = timeline
                .dated
                .iter()
                .position(|card| card.item.dates.is_some_and(|dates| dates.end >= today))
                .unwrap_or(0);
            let week_ago = axis.x(today - 7.days()).max(px(0.));
            // The titles and dates are placed by this offset, so it must not
            // run past the end of a short timeline.
            offset = point(
                (-week_ago).max(-end.x),
                px(row as f32 * -ROW_HEIGHT).max(-end.y),
            );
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

fn row_top(row: usize) -> Pixels {
    px(AXIS_HEIGHT + row as f32 * ROW_HEIGHT)
}

/// An empty line across both the titles and the bars.
fn row_at(row: usize) -> Div {
    div()
        .absolute()
        .top(row_top(row))
        .left_0()
        .w_full()
        .h(px(ROW_HEIGHT))
}

/// A card's title and bar on one line, so the eye can follow it across.
fn card_row(
    card: &Card,
    phase: Phase,
    row: usize,
    axis: &Axis,
    left: Pixels,
) -> impl IntoElement + use<> {
    let id: SharedString = format!("row-{}", card.item.id.0).into();
    let line = div()
        .absolute()
        .bottom_0()
        .left_0()
        .w_full()
        .h(px(1.))
        .bg(theme::ELEVATED);
    row_at(row)
        .id(id.clone())
        .test_support()
        .group(id.clone())
        .hover(|style| style.bg(theme::CARD))
        .map(|this| match card.item.dates {
            Some(dates) => this
                .child(bar(card, phase, dates, axis))
                .child(note(days(dates)).left(px(LABEL_WIDTH) + axis.x(dates.end) + width(1))),
            // Stays in view, since it belongs to no day.
            None => this.child(note("No dates".into()).left(left + px(LABEL_WIDTH + 4.))),
        })
        .child(label(card, phase, left).group_hover(id, |style| style.bg(theme::CARD)))
        .child(line)
}

/// Text beside a bar.
fn note(text: String) -> Div {
    div()
        .absolute()
        .top(px(14.))
        .pl_2()
        .whitespace_nowrap()
        .text_xs()
        .line_height(px(20.))
        .text_color(theme::TEXT_MUTED)
        .child(text)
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
        .child(status_glyph(phase))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                // Tight, so the two lines read as one card and not as separate rows.
                .child(
                    div()
                        .text_sm()
                        .line_height(px(20.))
                        .font_medium()
                        .text_color(phase.ink())
                        .truncate()
                        .child(card.item.title.clone()),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .line_height(px(16.))
                        .text_color(theme::TEXT_MUTED)
                        .child(div().min_w_0().truncate().child(card.project.title.clone()))
                        .children(number(card)),
                ),
        )
}

fn bar(card: &Card, phase: Phase, dates: DateSpan, axis: &Axis) -> impl IntoElement + use<> {
    let id: SharedString = format!("bar-{}", card.item.id.0).into();
    let (fill, edge) = phase.bar();
    // Both ends are whole days, so a one-day item is one day wide.
    let days = days_between(dates.start, dates.end) + 1;
    div()
        .id(id)
        .test_support()
        .absolute()
        .top(px(12.))
        .left(px(LABEL_WIDTH) + axis.x(dates.start))
        .w(width(days))
        .h(px(ROW_HEIGHT - 24.))
        .rounded(px(7.))
        .border_1()
        .border_color(edge)
        .bg(fill)
}
