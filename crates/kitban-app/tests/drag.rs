//! Drives real drag events through a headless window.

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    App, AppContext as _, Entity, InputEvent as _, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollDelta, TestAppContext, Window, WindowHandle, point, px,
    size,
};
use jiff::civil::{Date, date};
use kitban_app::{BoardView, sample_workspace};
use kitban_core::{ItemId, Workspace};

const TODAY: Date = date(2027, 3, 10);

fn open(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<BoardView>) {
    open_with(sample_workspace(TODAY), cx)
}

fn open_with(
    workspace: Workspace,
    cx: &mut TestAppContext,
) -> (WindowHandle<Root>, Entity<BoardView>) {
    cx.update(gpui_kit::init);
    let mut view = None;
    let window = cx.open_window(size(px(1280.), px(720.)), |window, cx| {
        let board = cx.new(|_| BoardView::new(workspace));
        view = Some(board.clone());
        Root::new(board, window, cx)
    });
    (window, view.expect("the window ran its builder"))
}

/// Drags `dragged` to a point inside `target`, given as fractions of its size.
fn drag(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    dragged: &'static str,
    target: &'static str,
    at: (f32, f32),
) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let from = window.find(dragged).bounds().center();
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

fn columns(cx: &TestAppContext, view: &Entity<BoardView>) -> Vec<String> {
    view.read_with(cx, |view, _| {
        let board = view.workspace().board().into_iter();
        board.map(|column| column.name.to_string()).collect()
    })
}

#[gpui_kit::test]
fn dragging_a_header_moves_the_column_and_no_card(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    // Onto a card, which must leave the drop to its column.
    drag(cx, window, "column-header-Done", "card-sign-in", (0.2, 0.5));
    assert_eq!(
        columns(cx, &view),
        ["Done", "Todo", "In progress", "In review"]
    );
    // In the gap after the column.
    drag(
        cx,
        window,
        "column-header-Todo",
        "column-In progress",
        (1.01, 0.5),
    );
    assert_eq!(
        columns(cx, &view),
        ["Done", "In progress", "Todo", "In review"]
    );
    view.read_with(cx, |view, _| {
        let projects = &view.workspace().projects;
        assert_eq!(projects, &sample_workspace(TODAY).projects);
    });

    drag(cx, window, "card-drag", "column-In review", (0.5, 0.5));
    assert_eq!(column(cx, &view, "In review"), ["drag"]);
}

#[gpui_kit::test]
fn dropping_a_column_on_itself_or_outside_changes_nothing(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    drag(cx, window, "column-header-Todo", "column-Todo", (0.9, 0.5));
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let from = window.find("column-header-Done").bounds().center();
        window.drag(from, point(px(2.), px(4.)), cx);
    })
    .unwrap();
    view.read_with(cx, |view, _| {
        assert_eq!(view.workspace(), &sample_workspace(TODAY))
    });
}

#[gpui_kit::test]
fn the_landing_mark_is_in_the_gap_where_the_column_will_go(cx: &mut TestAppContext) {
    let (window, _) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let from = window.find("column-header-Todo").bounds().center();
        press(window, from, cx);
        let done = window.find("column-Done").bounds();
        for (at, gap) in [(0.2, done.left() - px(4.)), (0.8, done.right() + px(4.))] {
            // The first move only starts the drag.
            for _ in 0..2 {
                let position = inside(window, "column-Done", (at, 0.5));
                move_held(window, position, cx);
            }
            let mark = window.find("column-landing-Done").bounds();
            assert_eq!(mark.center().x, gap);
        }
    })
    .unwrap();
}

fn press(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    let event = MouseDownEvent {
        position,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    };
    window.dispatch_event(event.to_platform_input(), cx);
    window.render_frame(cx);
}

fn move_held(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    let event = MouseMoveEvent {
        position,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    };
    window.dispatch_event(event.to_platform_input(), cx);
    window.render_frame(cx);
}

fn release(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    let event = MouseUpEvent {
        position,
        button: MouseButton::Left,
        ..Default::default()
    };
    window.dispatch_event(event.to_platform_input(), cx);
    window.render_frame(cx);
}

#[gpui_kit::test]
fn a_column_that_cannot_take_the_card_says_why_while_it_is_dragged(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let from = window.find("card-outline").bounds().center();
        let to = window.find("column-In review").bounds().center();
        assert!(window.try_find("column-refusal-In review").is_none());

        press(window, from, cx);
        move_held(window, to, cx);
        let why = window.find("column-refusal-In review");
        assert_eq!(why.label(), Some("Website has no status for this column"));
        for taking in ["Todo", "In progress", "Done"] {
            let id = format!("column-refusal-{taking}");
            assert!(window.try_find(id).is_none(), "{taking} takes the card");
        }

        release(window, to, cx);
        assert!(window.try_find("column-refusal-In review").is_none());
    })
    .unwrap();
    view.read_with(cx, |view, _| {
        assert_eq!(view.workspace(), &sample_workspace(TODAY))
    });
}

#[gpui_kit::test]
fn a_header_shows_that_it_is_held_until_it_is_let_go(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let held = |window: &mut Window| window.try_find("column-held-Todo").is_some();
        let header = window.find("column-header-Todo").bounds();
        assert!(!held(window));

        press(window, header.center(), cx);
        assert!(held(window), "before the pointer moves");
        assert_eq!(window.find("column-held-Todo").bounds(), header);
        assert!(window.try_find("column-held-Done").is_none());
        release(window, header.center(), cx);
        assert!(!held(window), "let go without a drag");

        // Dropped on another column, and outside every column.
        let done = window.find("column-Done").bounds().center();
        for end in [done, point(px(2.), px(2.))] {
            let start = window.find("column-header-Todo").bounds().center();
            press(window, start, cx);
            move_held(window, end, cx);
            assert!(held(window), "while it is dragged");
            release(window, end, cx);
            assert!(!held(window), "dropped");
        }
    })
    .unwrap();
    assert_eq!(
        columns(cx, &view),
        ["In progress", "In review", "Todo", "Done"]
    );
}

/// The sample with 200 more cards in its first project's Todo, "many-0" first.
fn many_cards() -> Workspace {
    let mut workspace = sample_workspace(TODAY);
    let items = &mut workspace.projects[0].items;
    let card = items[0].clone();
    items.extend((0..200).map(|index| {
        let mut card = card.clone();
        card.id = ItemId(format!("many-{index}"));
        card
    }));
    workspace
}

#[gpui_kit::test]
fn a_drag_draws_only_the_cards_in_view(cx: &mut TestAppContext) {
    let (window, view) = open_with(many_cards(), cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let done = window.find("column-Done").bounds().center();
        for dragged in ["column-header-Todo", "card-sign-in"] {
            let start = window.find(dragged).bounds().center();
            press(window, start, cx);
            move_held(window, done, cx);
            assert!(cx.has_active_drag());
            assert!(window.try_find("card-sign-in").is_some());
            assert!(window.try_find("card-many-100").is_none());
            // Outside every column.
            release(window, point(px(2.), px(2.)), cx);
        }
    })
    .unwrap();

    drag(cx, window, "column-header-Todo", "column-Done", (0.8, 0.5));
    assert_eq!(
        columns(cx, &view),
        ["In progress", "In review", "Done", "Todo"]
    );
}

#[gpui_kit::test]
fn a_long_column_scrolls_to_its_end_and_takes_a_card_there(cx: &mut TestAppContext) {
    let (window, view) = open_with(many_cards(), cx);
    cx.update_window(window.into(), |_, window, cx| {
        for _ in 0..200 {
            window.scroll("column-Todo", ScrollDelta::Lines(point(0., -10.)), cx);
        }
    })
    .unwrap();
    // The other project's card is the last.
    drag(cx, window, "card-drag", "card-many-199", (0.5, 0.8));
    let todo = column(cx, &view, "Todo");
    assert_eq!(todo[todo.len() - 3..], ["many-199", "drag", "outline"]);

    // The column stayed where it was.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("card-many-199").is_some());
        assert!(window.try_find("card-sign-in").is_none());
    })
    .unwrap();
}
