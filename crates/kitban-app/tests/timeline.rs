//! Opens the timeline the way a user does and checks where the bars land.

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, px, size};
use jiff::civil::date;
use kitban_app::{BoardView, Screen, Shell, Source, sample_workspace};

#[gpui_kit::test]
fn bars_line_up_with_their_dates_across_projects(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let today = date(2027, 3, 10);
    let mut shell = None;
    let window = cx.open_window(size(px(1280.), px(720.)), |window, cx| {
        let board = cx.new(|_| BoardView::new(sample_workspace(today), true));
        let view = cx.new(|_| Shell::new(board, Source::Sample, today));
        shell = Some(view.clone());
        Root::new(view, window, cx)
    });
    let shell = shell.expect("the window ran its builder");

    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("show-timeline", cx);
        window.render_frame(cx);

        let day = window.find("timeline-today").bounds();
        // "drag" runs from three days ago to tomorrow, "photos" starts a day later.
        let drag = window.find("bar-drag").bounds();
        let photos = window.find("bar-photos").bounds();
        assert_eq!(drag.origin.x, day.origin.x - day.size.width * 3.);
        assert_eq!(drag.size.width, day.size.width * 5.);
        assert_eq!(photos.origin.x, drag.origin.x + day.size.width);
        assert!(photos.origin.y > drag.origin.y);
        let timeline = window.find("timeline").bounds();
        assert!(day.left() > window.find("title-drag").bounds().right());
        assert!(day.right() < timeline.right());

        // Unfinished by date, then without dates, then finished. "plan" is the
        // earliest but done.
        let y = |id| window.find(id).bounds().origin.y;
        let down = [
            "group-Desktop app",
            "row-drag",
            "row-schema",
            "row-sign-in",
            "row-picker",
            "row-cache",
            "row-plan",
            "group-Website",
            "row-photos",
            "row-outline",
            "row-hosting",
        ];
        assert!(down.map(y).is_sorted());
        assert!(window.try_find("bar-cache").is_none(), "cache has no dates");
    })
    .unwrap();
    shell.read_with(cx, |shell, _| assert_eq!(shell.screen(), Screen::Timeline));
}
