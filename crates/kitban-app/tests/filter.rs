//! Filters the sample the way a user does.

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, WindowHandle, px, size};
use jiff::civil::date;
use kitban_app::{BoardView, Shell, Source, sample_workspace};

fn open(cx: &mut TestAppContext) -> WindowHandle<Root> {
    cx.update(gpui_kit::init);
    let today = date(2027, 3, 10);
    cx.open_window(size(px(1280.), px(720.)), |window, cx| {
        let board = cx.new(|_| BoardView::new(sample_workspace(today), true));
        let shell = cx.new(|_| Shell::new(board, Source::Sample, today));
        Root::new(shell, window, cx)
    })
}

fn click(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn shows(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) -> bool {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

#[gpui_kit::test]
fn a_search_narrows_both_views_until_cleared(cx: &mut TestAppContext) {
    let window = open(cx);
    click(cx, window, "filter-text");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.input("header photo", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(shows(cx, window, "card-photos"));
    assert!(!shows(cx, window, "card-outline"));

    click(cx, window, "show-timeline");
    assert!(shows(cx, window, "bar-photos"));
    assert!(!shows(cx, window, "bar-outline"));

    click(cx, window, "clear-filters");
    assert!(shows(cx, window, "bar-outline"));
    assert!(!shows(cx, window, "clear-filters"));
}

#[gpui_kit::test]
fn a_type_chosen_from_its_list_hides_the_others(cx: &mut TestAppContext) {
    let window = open(cx);
    click(cx, window, "filter-Type");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(shows(cx, window, "clear-filters"));
    assert!(
        shows(cx, window, "card-outline") != shows(cx, window, "card-photos"),
        "one is a draft and the other an issue"
    );
}

#[gpui_kit::test]
fn projects_turned_off_leave_until_all_are_shown_again(cx: &mut TestAppContext) {
    let window = open(cx);
    click(cx, window, "toggle-Website");
    assert!(shows(cx, window, "card-drag"));
    assert!(!shows(cx, window, "card-photos"));

    click(cx, window, "toggle-Desktop app");
    assert!(shows(cx, window, "no-cards"));
    click(cx, window, "show-timeline");
    assert!(shows(cx, window, "no-cards"));

    click(cx, window, "show-all-projects");
    assert!(shows(cx, window, "bar-photos"));
    click(cx, window, "toggle-Website");
    click(cx, window, "toggle-Desktop app");
    click(cx, window, "show-every-card");
    assert!(shows(cx, window, "bar-drag"));
    assert!(!shows(cx, window, "clear-filters"));
}
