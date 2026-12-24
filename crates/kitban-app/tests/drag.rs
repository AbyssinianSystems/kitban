//! Drives real drag events through a headless window.

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Entity, Pixels, Point, TestAppContext, Window, WindowHandle, point, px, size,
};
use jiff::civil::{Date, date};
use kitban_app::{BoardView, sample_workspace};

const TODAY: Date = date(2027, 3, 10);

fn open(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<BoardView>) {
    cx.update(gpui_kit::init);
    let mut view = None;
    let window = cx.open_window(size(px(1280.), px(720.)), |window, cx| {
        let board = cx.new(|_| BoardView::new(sample_workspace(TODAY), true));
        view = Some(board.clone());
        Root::new(board, window, cx)
    });
    (window, view.expect("the window ran its builder"))
}

/// Drags `card` to a point inside `target`, given as fractions of its size.
fn drag(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    card: &'static str,
    target: &'static str,
    at: (f32, f32),
) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let from = window.find(card).bounds().center();
        let to = inside(window, target, at);
        window.drag(from, to, cx);
    })
    .unwrap();
}

fn inside(window: &mut Window, target: &'static str, at: (f32, f32)) -> Point<Pixels> {
    let bounds = window.find(target).bounds();
    point(
        bounds.origin.x + bounds.size.width * at.0,
        bounds.origin.y + bounds.size.height * at.1,
    )
}

fn column(cx: &TestAppContext, view: &Entity<BoardView>, name: &str) -> Vec<String> {
    view.read_with(cx, |view, _| {
        view.workspace()
            .board()
            .iter()
            .find(|column| column.name == name)
            .unwrap()
            .cards
            .iter()
            .map(|card| card.item.id.0.clone())
            .collect()
    })
}

#[gpui_kit::test]
fn dropping_on_a_cards_lower_half_places_it_below(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    drag(cx, window, "card-sign-in", "card-drag", (0.5, 0.8));
    assert_eq!(column(cx, &view, "Todo"), ["picker", "cache", "outline"]);
    assert_eq!(
        column(cx, &view, "In progress"),
        ["drag", "sign-in", "schema", "photos"]
    );
}

#[gpui_kit::test]
fn dropping_on_a_cards_upper_half_places_it_above(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    drag(cx, window, "card-cache", "card-sign-in", (0.5, 0.2));
    assert_eq!(
        column(cx, &view, "Todo"),
        ["cache", "sign-in", "picker", "outline"]
    );
}

#[gpui_kit::test]
fn dropping_on_empty_column_space_moves_the_card_there(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    drag(cx, window, "card-drag", "column-In review", (0.5, 0.5));
    assert_eq!(column(cx, &view, "In review"), ["drag"]);
}

#[gpui_kit::test]
fn a_column_the_project_lacks_refuses_the_card(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    drag(cx, window, "card-outline", "column-In review", (0.5, 0.5));
    view.read_with(cx, |view, _| {
        assert_eq!(view.workspace(), &sample_workspace(TODAY))
    });
}

#[gpui_kit::test]
fn dropping_outside_every_column_changes_nothing(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let from = window.find("card-drag").bounds().center();
        window.drag(from, point(px(4.), px(4.)), cx);
    })
    .unwrap();
    view.read_with(cx, |view, _| {
        assert_eq!(view.workspace(), &sample_workspace(TODAY))
    });
}
