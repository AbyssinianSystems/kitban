//! What a board card says when its icon is hovered.

use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, px, size};
use jiff::civil::date;
use kitban_app::{BoardView, sample_workspace};

#[gpui_kit::test]
fn hovering_a_cards_icon_says_what_it_is_and_whether_it_is_closed(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut workspace = sample_workspace(date(2027, 3, 10));
    for project in &mut workspace.projects {
        for item in &mut project.items {
            // "plan" is in the finished column, which has no "Closed" mark.
            item.closed = item.id.0 == "plan";
        }
    }
    let window = cx.open_window(size(px(1600.), px(900.)), |window, cx| {
        let board = cx.new(|_| BoardView::new(workspace));
        Root::new(board, window, cx)
    });

    for (icon, name) in [
        ("kind-plan", "Closed issue"),
        ("kind-drag", "Open pull request"),
    ] {
        cx.update_window(window.into(), |_, window, cx| window.hover(icon, cx))
            .unwrap();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(name).is_some(), "{icon} did not say {name}");
        })
        .unwrap();
    }
}
