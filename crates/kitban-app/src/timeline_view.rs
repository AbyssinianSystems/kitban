use gpui_kit::component::scroll::{ScrollableElement as _, ScrollbarAxis};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Div, Pixels, Point, ScrollHandle, SharedString, Size, TestSupportExt as _, Window, div,
    point, px,
};
use jiff::{ToSpan as _, civil::Date};
use kitban_core::{Card, DateSpan, Timeline};

const DAY_WIDTH: f32 = 24.;
const ROW_HEIGHT: f32 = 48.;
const AXIS_HEIGHT: f32 = 28.;
const LABEL_WIDTH: f32 = 316.;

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

/// One line of the timeline: a card, or the heading above those without dates.
enum Row<'a> {
    Card(&'a Card<'a>),
    NoDates,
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
        timeline: &Timeline,
        today: Date,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let view = window.viewport_size();
        let axis = Axis::new(timeline, today, (view.width / px(DAY_WIDTH)) as i32);
        let mut rows: Vec<_> = timeline.dated.iter().map(Row::Card).collect();
        if !timeline.undated.is_empty() {
            rows.push(Row::NoDates);
            rows.extend(timeline.undated.iter().map(Row::Card));
        }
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

        let background = cx.theme().background;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let mondays: Vec<_> = axis.mondays().map(|day| (axis.x(day), day)).collect();
        let lines = mondays.iter().map(|(x, _)| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(*x)
                .border_l_1()
                .border_color(border)
        });
        let shown_rows = visible().map(|(row, content)| match content {
            Row::Card(card) => card_row(card, row, &axis, -offset.x, cx).into_any_element(),
            Row::NoDates => row_at(row)
                .child(
                    pinned(-offset.x, cx)
                        .pt_4()
                        .text_sm()
                        .font_semibold()
                        .child("No dates"),
                )
                .into_any_element(),
        });
        let dates = mondays.iter().map(|(x, day)| {
            div()
                .absolute()
                .left(*x)
                .pl_1()
                .child(day.strftime("%b %-d").to_string())
        });

        let sheet = div()
            .relative()
            .flex_none()
            .w(px(LABEL_WIDTH) + width(axis.days))
            .h(height)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(LABEL_WIDTH))
                    .w(width(axis.days))
                    .h(height)
                    .children(lines)
                    .child(
                        div()
                            .id("timeline-today")
                            .test_support()
                            .absolute()
                            .top(px(AXIS_HEIGHT))
                            .bottom_0()
                            .left(axis.x(today))
                            .w(px(DAY_WIDTH))
                            .bg(cx.theme().drop_target),
                    ),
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
                    .bg(background)
                    .border_b_1()
                    .border_color(border)
                    .text_xs()
                    .text_color(muted)
                    .children(dates),
            )
            // Covers the titles and dates where they would cross.
            .child(
                div()
                    .absolute()
                    .top(-offset.y)
                    .left(-offset.x)
                    .w(px(LABEL_WIDTH))
                    .h(px(AXIS_HEIGHT))
                    .bg(background),
            );

        div()
            .relative()
            .size_full()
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

/// The part of a line that stays at the left, hiding bars that scroll under it.
fn pinned(left: Pixels, cx: &App) -> Div {
    div()
        .absolute()
        .top_0()
        .left(left)
        .w(px(LABEL_WIDTH))
        .h_full()
        .bg(cx.theme().background)
        .border_r_1()
        .border_color(cx.theme().border)
}

/// A card's title and bar on one band, so the eye can follow it across.
fn card_row(
    card: &Card,
    row: usize,
    axis: &Axis,
    left: Pixels,
    cx: &App,
) -> impl IntoElement + use<> {
    let id: SharedString = format!("row-{}", card.item.id.0).into();
    let title_id: SharedString = format!("title-{}", card.item.id.0).into();
    // See-through, so the week lines and today still show in the band.
    let band = cx.theme().foreground.opacity(0.04);
    let hovered = cx.theme().foreground.opacity(0.1);
    let striped = row % 2 == 1;
    row_at(row)
        .id(id.clone())
        .test_support()
        .group(id.clone())
        .when(striped, |this| this.bg(band))
        .hover(|style| style.bg(hovered))
        .children(card.item.dates.map(|dates| bar(card, dates, axis, cx)))
        .child(
            pinned(left, cx).child(
                label(card, cx)
                    .id(title_id)
                    .test_support()
                    .when(striped, |this| this.bg(band))
                    .group_hover(id, |style| style.bg(hovered)),
            ),
        )
}

fn label(card: &Card, cx: &App) -> Div {
    v_flex()
        .size_full()
        .pl_4()
        .pr_3()
        .justify_center()
        // Tight, so the two lines read as one card and not as separate rows.
        .child(
            div()
                .text_sm()
                .line_height(px(20.))
                .truncate()
                .child(card.item.title.clone()),
        )
        .child(
            div()
                .text_xs()
                .line_height(px(16.))
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(card.project.title.clone()),
        )
}

fn bar(card: &Card, dates: DateSpan, axis: &Axis, cx: &App) -> impl IntoElement + use<> {
    let id: SharedString = format!("bar-{}", card.item.id.0).into();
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
        .rounded(cx.theme().radius)
        .bg(cx.theme().primary)
}
