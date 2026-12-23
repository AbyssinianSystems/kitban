use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Pixels, SharedString, TestSupportExt as _, div, px};
use jiff::{ToSpan as _, civil::Date};
use kitban_core::{Card, DateSpan, Timeline};

const DAY_WIDTH: f32 = 24.;
const ROW_HEIGHT: f32 = 48.;
const AXIS_HEIGHT: f32 = 28.;
const LABEL_WIDTH: f32 = 300.;

/// The whole weeks the timeline spans, starting on a Monday.
struct Axis {
    start: Date,
    days: i32,
}

impl Axis {
    /// Covers every item and `today`.
    fn new(timeline: &Timeline, today: Date) -> Self {
        let spans = || timeline.dated.iter().filter_map(|card| card.item.dates);
        let first = spans().map(|dates| dates.start).fold(today, Date::min);
        let last = spans().map(|dates| dates.end).fold(today, Date::max);
        let start = first - i64::from(first.weekday().to_monday_zero_offset()).days();
        let days = days_between(start, last) + 1;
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

pub fn render_timeline(timeline: &Timeline, today: Date, cx: &App) -> impl IntoElement + use<> {
    let axis = Axis::new(timeline, today);
    let rows = timeline.dated.len() as f32;

    let labels = v_flex()
        .flex_none()
        .w(px(LABEL_WIDTH))
        .pt(px(AXIS_HEIGHT))
        .children(timeline.dated.iter().map(|card| label(card, cx)));

    let weeks = axis.mondays().map(|monday| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(axis.x(monday))
            .pl_1()
            .border_l_1()
            .border_color(cx.theme().border)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(monday.strftime("%b %-d").to_string())
    });
    let bars = timeline.dated.iter().enumerate().filter_map(|(row, card)| {
        let dates = card.item.dates?;
        Some(bar(card, dates, row, &axis, cx))
    });
    let chart = div()
        .id("timeline-chart")
        .flex_1()
        .min_w_0()
        .overflow_x_scroll()
        .child(
            div()
                .relative()
                .w(width(axis.days))
                .h(px(AXIS_HEIGHT + rows * ROW_HEIGHT))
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
                        .bg(cx.theme().drop_target),
                )
                .children(bars),
        );

    v_flex()
        .id("timeline")
        .size_full()
        .px_4()
        .pb_4()
        .gap_4()
        .overflow_y_scroll()
        .child(
            h_flex()
                .flex_none()
                .items_start()
                .child(labels)
                .child(chart),
        )
        .when(!timeline.undated.is_empty(), |this| {
            this.child(
                v_flex()
                    .flex_none()
                    .child(div().text_sm().font_semibold().child("No dates"))
                    .children(timeline.undated.iter().map(|card| label(card, cx))),
            )
        })
}

fn label(card: &Card, cx: &App) -> impl IntoElement + use<> {
    v_flex()
        .flex_none()
        .h(px(ROW_HEIGHT))
        .pr_3()
        .justify_center()
        .child(div().text_sm().truncate().child(card.item.title.clone()))
        .child(
            div()
                .text_xs()
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(card.project.title.clone()),
        )
}

fn bar(
    card: &Card,
    dates: DateSpan,
    row: usize,
    axis: &Axis,
    cx: &App,
) -> impl IntoElement + use<> {
    let id: SharedString = format!("bar-{}", card.item.id.0).into();
    // Both ends are whole days, so a one-day item is one day wide.
    let days = days_between(dates.start, dates.end) + 1;
    div()
        .id(id)
        .test_support()
        .absolute()
        .top(px(AXIS_HEIGHT + row as f32 * ROW_HEIGHT + 12.))
        .left(axis.x(dates.start))
        .w(width(days))
        .h(px(ROW_HEIGHT - 24.))
        .rounded(cx.theme().radius)
        .bg(cx.theme().primary)
}
