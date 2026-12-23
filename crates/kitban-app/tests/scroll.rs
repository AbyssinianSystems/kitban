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
        let board = cx.new(|_| BoardView::new(sample_workspace(today), true));
        let shell = cx.new(|_| Shell::new(board, Source::Sample, today));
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

    // It opens at the unfinished items, so there is room above.
    let up = point(0., 1.);
    let bar = scroll(cx, window, "timeline", up, "bar-photos");
    assert_eq!(bar.x, px(0.));
    assert!(bar.y > px(0.));
    let dates = scroll(cx, window, "timeline", up, "timeline-dates");
    assert_eq!(dates, point(px(0.), px(0.)));
}
