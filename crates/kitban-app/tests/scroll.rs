//! Scrolls with the wheel and checks that only the intended direction moves.

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Pixels, Point, ScrollDelta, TestAppContext, WindowHandle, point, px, size,
};
use jiff::civil::date;
use kitban_app::{BoardView, Shell, Source, sample_workspace};

/// Opens the sample in a window too small to show all of it.
fn open(cx: &mut TestAppContext) -> WindowHandle<Root> {
    cx.update(gpui_kit::init);
    let today = date(2027, 3, 10);
    cx.open_window(size(px(640.), px(240.)), |window, cx| {
        let board = cx.new(|_| BoardView::new(sample_workspace(today)));
        let shell = cx.new(|cx| Shell::new(board, Source::Sample, today, cx));
        Root::new(shell, window, cx)
    })
}

/// Turns the wheel over `target` and returns how far `watched` moved.
fn scroll(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    target: &'static str,
    lines: Point<f32>,
    watched: &'static str,
) -> Point<Pixels> {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let before = window.find(watched).bounds().origin;
        window.scroll(target, ScrollDelta::Lines(lines), cx);
        window.render_frame(cx);
        window.find(watched).bounds().origin - before
    })
    .unwrap()
}

#[gpui_kit::test]
fn the_wheel_moves_a_column_and_not_the_board(cx: &mut TestAppContext) {
    let window = open(cx);
    let down = point(0., -2.);
    let moved = scroll(cx, window, "column-Todo", down, "column-Todo");
    assert_eq!(moved, point(px(0.), px(0.)));

    let sideways = point(-2., 0.);
    let moved = scroll(cx, window, "column-Todo", sideways, "column-Todo");
    assert!(moved.x < px(0.), "shift and the wheel move the board");
}

#[gpui_kit::test]
fn the_timeline_scrolls_vertically_with_its_dates_in_place(cx: &mut TestAppContext) {
    let window = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("show-timeline", cx);
    })
    .unwrap();

    let down = point(0., -1.);
    let bar = scroll(cx, window, "timeline", down, "bar-schema");
    assert_eq!(bar.x, px(0.));
    assert!(bar.y < px(0.));
    let dates = scroll(cx, window, "timeline", down, "timeline-dates");
    assert_eq!(dates, point(px(0.), px(0.)));
}

#[gpui_kit::test]
fn a_title_stays_level_with_its_bar_as_the_timeline_scrolls(cx: &mut TestAppContext) {
    let window = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("show-timeline", cx);
    })
    .unwrap();

    let sideways = point(-2., 0.);
    let title = scroll(cx, window, "timeline", sideways, "title-schema");
    assert_eq!(title, point(px(0.), px(0.)));
    let bar = scroll(cx, window, "timeline", point(2., 0.), "bar-schema");
    assert!(bar.x > px(0.));

    scroll(cx, window, "timeline", point(0., 1.), "timeline");
    cx.update_window(window.into(), |_, window, _| {
        let row = window.find("row-schema").bounds();
        let title = window.find("title-schema").bounds();
        let bar = window.find("bar-schema").bounds();
        assert_eq!(title.origin.y, row.origin.y);
        assert_eq!(title.size.height, row.size.height);
        assert_eq!(bar.center().y, row.center().y);
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_project_keeps_its_heading_under_the_dates_until_its_rows_end(cx: &mut TestAppContext) {
    let window = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("show-timeline", cx);
    })
    .unwrap();

    let down = point(0., -2.);
    let heading = scroll(cx, window, "timeline", down, "group-Desktop app");
    assert_eq!(heading, point(px(0.), px(0.)));

    scroll(cx, window, "timeline", point(0., -100.), "timeline");
    cx.update_window(window.into(), |_, window, _| {
        let dates = window.find("timeline-dates").bounds();
        let heading = window.find("group-Website").bounds();
        assert_eq!(heading.origin.y, dates.bottom());
        assert!(window.try_find("group-Desktop app").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_today_button_goes_back_without_moving_up_or_down(cx: &mut TestAppContext) {
    let window = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("show-timeline", cx);
        window.render_frame(cx);
    })
    .unwrap();
    let places = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let today = window.find("timeline-today").bounds().origin.x;
            (today, window.find("row-schema").bounds().origin.y)
        })
        .unwrap()
    };
    let (opened, _) = places(cx);

    scroll(cx, window, "timeline", point(0., -1.), "timeline");
    scroll(cx, window, "timeline", point(-10., 0.), "timeline");
    let (away, row) = places(cx);
    assert!(away < opened);

    cx.update_window(window.into(), |_, window, cx| {
        window.click("go-to-today", cx);
    })
    .unwrap();
    assert_eq!(places(cx), (opened, row));
}

#[gpui_kit::test]
fn the_wheel_moves_the_cards_of_the_column_under_it(cx: &mut TestAppContext) {
    let window = open(cx);
    let down = point(0., -2.);
    let moved = scroll(cx, window, "column-Todo", down, "card-sign-in");
    // As far as anything else scrolls: two lines of 26 pixels.
    assert_eq!(moved, point(px(0.), px(-52.)));
    let others = scroll(cx, window, "column-Todo", down, "card-drag");
    assert_eq!(others, point(px(0.), px(0.)));
}
