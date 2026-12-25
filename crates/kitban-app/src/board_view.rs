use std::any::Any;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, DragMoveEvent, EventEmitter, ListAlignment, ListState,
    MouseButton, MouseUpEvent, Pixels, Role, ScrollDelta, ScrollEvent, ScrollHandle, SharedString,
    Window, div, list, px,
};
use kitban_core::{
    Card, ColumnKey, ColumnMap, ColumnOrder, ColumnPlacement, Filter, ItemId, ItemKind, Move,
    Placement, Workspace,
};

use crate::card_parts::{Chip, Phase, assignees, closed_mark, days, number, sent_mark};
use crate::claude::Handoffs;
use crate::icons::{KindIcon, StatusIcon};
use crate::theme;

/// Columns share the window's width down to this, then scroll sideways. Five fit
/// in a window 1280 wide.
const COLUMN_MIN_WIDTH: f32 = 196.;

/// How far beyond the visible part of a column its cards are measured. The wheel
/// cannot go further than this at once.
const MEASURED_AHEAD: Pixels = px(600.);

/// What travels with the pointer while a card is dragged.
#[derive(Clone)]
struct DraggedCard {
    id: ItemId,
    title: SharedString,
    project: SharedString,
    accepted_by: Rc<[ColumnKey]>,
}

/// What travels with the pointer while a column is dragged.
#[derive(Clone)]
struct DraggedColumn {
    key: ColumnKey,
    name: SharedString,
}

/// A drop predicate for `column`, which may lack a status the project needs.
fn accepted_by(column: &ColumnKey) -> impl Fn(&dyn Any, &mut Window, &mut App) -> bool + 'static {
    let column = column.clone();
    move |dragged, _, _| {
        dragged
            .downcast_ref::<DraggedCard>()
            .is_some_and(|dragged| dragged.accepted_by.contains(&column))
    }
}

impl Render for DraggedCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        under_pointer(cx).w(px(240.)).child(self.title.clone())
    }
}

/// A drop predicate for `column`, which takes every column but itself.
fn takes_other_columns(
    column: &ColumnKey,
) -> impl Fn(&dyn Any, &mut Window, &mut App) -> bool + 'static {
    let column = column.clone();
    move |dragged, _, _| {
        dragged
            .downcast_ref::<DraggedColumn>()
            .is_some_and(|dragged| dragged.key != column)
    }
}

impl Render for DraggedColumn {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let icon = StatusIcon(Phase::of(&self.name));
        under_pointer(cx)
            .w(px(COLUMN_MIN_WIDTH))
            .flex()
            .items_center()
            .gap_2()
            .child(icon)
            .child(div().min_w_0().truncate().child(self.name.clone()))
    }
}

/// The box around whatever is dragged.
fn under_pointer(cx: &App) -> Div {
    div()
        // Drawn outside the window's content, so it does not inherit the font.
        .font_family(cx.theme().font_family.clone())
        .p_3()
        .rounded(px(12.))
        .border_1()
        .border_color(theme::TEAL)
        .bg(theme::ELEVATED)
        .text_color(theme::TEXT)
        .text_sm()
        .font_medium()
        .shadow_lg()
}

/// The user moved a column, which changed the workspace's column order.
pub struct ColumnMoved {
    pub column: ColumnKey,
    pub placement: ColumnPlacement,
}

/// The user asked to send a card to Claude.
pub struct SendToClaude(pub ItemId);

/// A column as it was last arranged, so that drawing a frame does not go through
/// every card.
struct ArrangedColumn {
    key: ColumnKey,
    name: SharedString,
    phase: Phase,
    /// Where each card is: the index of its project and its index in there.
    cards: Vec<(usize, usize)>,
    /// How far the column is scrolled, and how tall its cards are.
    list: ListState,
}

/// Shows the cards and lets the user drag them and the columns. Emits each
/// [`Move`] of a card it made, [`ColumnMoved`] and [`SendToClaude`].
pub struct BoardView {
    /// Call [`Self::arrange`] after every change to this.
    workspace: Workspace,
    columns: Vec<ArrangedColumn>,
    /// For each project, the columns that take its cards.
    accepting: Vec<Rc<[ColumnKey]>>,
    /// Whether cards can go to Claude, and which went.
    handoffs: Handoffs,
    /// The column whose header is held down.
    held: Option<ColumnKey>,
    /// The card being dragged, so that a column that cannot take it says why.
    dragged: Option<DraggedCard>,
    /// Whether more projects are on their way.
    loading: bool,
    /// Whether a drop on the hovered card lands below it instead of above.
    drop_below: bool,
    /// Whether a drop on the hovered column lands after it instead of before.
    drop_after: bool,
    /// How far the row of columns is scrolled sideways.
    scroll: ScrollHandle,
}

impl EventEmitter<Move> for BoardView {}
impl EventEmitter<ColumnMoved> for BoardView {}
impl EventEmitter<SendToClaude> for BoardView {}

impl BoardView {
    pub fn new(workspace: Workspace) -> Self {
        let mut this = Self {
            workspace,
            columns: vec![],
            accepting: vec![],
            handoffs: Handoffs::default(),
            held: None,
            dragged: None,
            loading: false,
            drop_below: false,
            drop_after: false,
            scroll: ScrollHandle::new(),
        };
        this.arrange();
        this
    }

    /// Works out the columns again, each scrolled as far as it was.
    fn arrange(&mut self) {
        let projects = &self.workspace.projects;
        self.accepting = projects
            .iter()
            .map(|project| self.workspace.columns_accepting(project).into())
            .collect();
        let places: HashMap<_, _> = projects
            .iter()
            .enumerate()
            .flat_map(|(project, value)| {
                let items = value.items.iter().enumerate();
                items.map(move |(item, value)| (&value.id, (project, item)))
            })
            .collect();

        let mut before = std::mem::take(&mut self.columns);
        self.columns = self
            .workspace
            .board()
            .into_iter()
            .map(|column| {
                let known = before.iter().position(|known| known.key == column.key);
                let list = known.map_or_else(
                    || ListState::new(0, ListAlignment::Top, MEASURED_AHEAD),
                    |index| before.swap_remove(index).list,
                );
                let top = list.logical_scroll_top();
                // The last one stands in for cards that are still loading.
                let count = column.cards.len() + usize::from(self.loading);
                list.splice(0..list.item_count(), count);
                list.scroll_to(top);
                ArrangedColumn {
                    phase: Phase::of(column.name),
                    name: column.name.to_string().into(),
                    cards: column
                        .cards
                        .iter()
                        .map(|card| places[&card.item.id])
                        .collect(),
                    key: column.key,
                    list,
                }
            })
            .collect();
        self.held
            .take_if(|held| self.columns.iter().all(|column| column.key != *held));
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    /// Replaces the projects, keeping the filter and scroll positions.
    pub fn set_workspace(&mut self, workspace: Workspace, loading: bool, cx: &mut Context<Self>) {
        self.loading = loading;
        let filter = std::mem::take(&mut self.workspace.filter);
        self.workspace = Workspace {
            filter,
            ..workspace
        };
        self.workspace.prune_filter();
        self.arrange();
        cx.notify();
    }

    pub fn set_column(&mut self, status: &str, column: &str, cx: &mut Context<Self>) {
        self.workspace.columns.set(status, column);
        self.workspace.prune_filter();
        self.arrange();
        cx.notify();
    }

    pub(crate) fn set_columns(
        &mut self,
        columns: ColumnMap,
        order: ColumnOrder,
        cx: &mut Context<Self>,
    ) {
        self.workspace.columns = columns;
        self.workspace.column_order = order;
        self.workspace.prune_filter();
        self.arrange();
        cx.notify();
    }

    pub(crate) fn set_column_order(&mut self, order: ColumnOrder, cx: &mut Context<Self>) {
        self.workspace.column_order = order;
        self.arrange();
        cx.notify();
    }

    pub(crate) fn set_handoffs(&mut self, handoffs: Handoffs, cx: &mut Context<Self>) {
        if self.handoffs != handoffs {
            self.handoffs = handoffs;
            cx.notify();
        }
    }

    pub(crate) fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.workspace.filter = filter;
        self.arrange();
        cx.notify();
    }

    fn drop_card(&mut self, item: &ItemId, placement: &Placement, cx: &mut Context<Self>) {
        if let Some(change) = self.workspace.move_item(item, placement) {
            self.arrange();
            cx.emit(change);
            cx.notify();
        }
    }

    fn drop_column(&mut self, dragged: &ColumnKey, onto: ColumnKey, cx: &mut Context<Self>) {
        let placement = if self.drop_after {
            ColumnPlacement::After(onto)
        } else {
            ColumnPlacement::Before(onto)
        };
        if self.workspace.move_column(dragged, &placement) {
            self.arrange();
            cx.emit(ColumnMoved {
                column: dragged.clone(),
                placement,
            });
            cx.notify();
        }
    }

    fn let_go_of_card(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.dragged.take().is_some() {
            cx.notify();
        }
    }

    fn hold_column(&mut self, held: Option<ColumnKey>, cx: &mut Context<Self>) {
        if self.held != held {
            self.held = held;
            cx.notify();
        }
    }

    fn render_column(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let column = &self.columns[index];
        let end = Placement::EndOf(column.key.clone());
        let state = column.list.clone();
        let cards = list(
            state.clone(),
            cx.processor(move |this, place, _, cx| this.render_place(index, place, cx)),
        )
        .size_full()
        .pt_1();

        let refusal = self
            .dragged
            .as_ref()
            .filter(|dragged| !dragged.accepted_by.contains(&column.key))
            .map(|dragged| refusal(&column.name, &dragged.project));

        let lane = lane()
            .relative()
            .id(element_id("column", &column.name))
            .test_support()
            .can_drop(accepted_by(&column.key))
            .drag_over::<DraggedCard>(move |style, _, _, _| style.bg(theme::TEAL_TINT))
            .on_drop(cx.listener(move |this, dragged: &DraggedCard, _, cx| {
                this.drop_card(&dragged.id, &end, cx);
            }))
            .child(self.render_header(column, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    // gpui 0.3.0 scrolls a list by 20 pixels a line, and everything
                    // else by the height of a line. This adds the difference.
                    .on_scroll(cx.listener(move |_, event: &ScrollEvent, window, cx| {
                        if let ScrollDelta::Lines(lines) = event.delta {
                            state.scroll_by((px(20.) - window.line_height()) * lines.y);
                            cx.notify();
                        }
                    }))
                    .child(cards),
            )
            // Last, so that it is in front of the cards.
            .children(refusal);
        self.render_slot(column, lane.into_any_element(), cx)
    }

    /// The name of a column, which the user drags the column by.
    fn render_header(
        &self,
        column: &ArrangedColumn,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let key = column.key.clone();
        let dragged = DraggedColumn {
            key: key.clone(),
            name: column.name.clone(),
        };
        let held = self.held.as_ref() == Some(&key);
        h_flex()
            .id(element_id("column-header", &column.name))
            .test_support()
            .relative()
            .map(|header| {
                if held {
                    header.cursor_grabbing()
                } else {
                    header.cursor_grab()
                }
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.hold_column(Some(key.clone()), cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.hold_column(None, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.hold_column(None, cx)),
            )
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .flex_none()
            .h(px(36.))
            .px_3()
            .gap_2()
            .text_sm()
            // First, so that it is behind the name.
            .when(held, |header| {
                header.child(
                    div()
                        .id(element_id("column-held", &column.name))
                        .test_support()
                        .absolute()
                        .inset_0()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(theme::TEAL)
                        .bg(theme::ELEVATED),
                )
            })
            .child(StatusIcon(column.phase))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_semibold()
                    .child(column.name.clone()),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(theme::TEXT_MUTED)
                    .child(column.cards.len().to_string()),
            )
    }

    /// What is at `place` in a column, with the gap below it.
    fn render_place(&self, column: usize, place: usize, cx: &mut Context<Self>) -> AnyElement {
        let column = &self.columns[column];
        let content = match column.cards.get(place) {
            Some(card) => self.render_card(*card, column, cx).into_any_element(),
            None => ghost_card().into_any_element(),
        };
        div().px_2().pb_2().child(content).into_any_element()
    }

    /// The place of a column with half the gap on either side, so that a column
    /// can be dropped anywhere along the board.
    fn render_slot(
        &self,
        column: &ArrangedColumn,
        lane: AnyElement,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let key = column.key.clone();
        let group = element_id("column-drop", &column.name);
        let after = self.drop_after;
        slot()
            .id(element_id("column-slot", &column.name))
            .group(group.clone())
            .relative()
            .can_drop(takes_other_columns(&column.key))
            // Every column hears every move, so only the one under the pointer
            // decides which side the drop lands on.
            .on_drag_move::<DraggedColumn>(cx.listener(
                |this, event: &DragMoveEvent<DraggedColumn>, _, cx| {
                    let bounds = event.bounds;
                    if bounds.contains(&event.event.position) {
                        let after = event.event.position.x > bounds.center().x;
                        if this.drop_after != after {
                            this.drop_after = after;
                            cx.notify();
                        }
                    }
                },
            ))
            .on_drop(cx.listener(move |this, dragged: &DraggedColumn, _, cx| {
                this.drop_column(&dragged.key, key.clone(), cx);
            }))
            .child(lane)
            .child(
                div()
                    .id(element_id("column-landing", &column.name))
                    .test_support()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(px(4.))
                    .rounded(px(2.))
                    // In the middle of the gap.
                    .map(|bar| {
                        if after {
                            bar.right(px(-2.))
                        } else {
                            bar.left(px(-2.))
                        }
                    })
                    .can_drop(takes_other_columns(&column.key))
                    // Needed for the next line, as for cards.
                    .drag_over::<DraggedColumn>(|style, _, _, _| style)
                    .group_drag_over::<DraggedColumn>(group, |style| style.bg(theme::TEAL_BRIGHT)),
            )
    }

    fn render_card(
        &self,
        (project_index, item_index): (usize, usize),
        column: &ArrangedColumn,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let project = &self.workspace.projects[project_index];
        let item = &project.items[item_index];
        let card = Card { project, item };
        let id = item.id.clone();
        let group = element_id("drop", &id.0);
        let below = self.drop_below;
        let source = match card.status_unlike(&column.key) {
            Some(status) => format!("{} · {status}", project.title),
            None => project.title.clone(),
        };
        let labels = item.labels.first().map(|label| {
            let more = item.labels.len() - 1;
            h_flex()
                .min_w_0()
                .gap_1()
                .child(Chip(label.clone().into()))
                .when(more > 0, |this| this.child(format!("+{more}")))
        });
        // In a finished column it goes without saying.
        let closed = item.closed && column.phase != Phase::Done;
        let sent = self.handoffs.sent.get(&id).map(|run| {
            let mark = sent_mark().id(element_id("sent", &id.0)).test_support();
            let Some(run) = run.clone() else { return mark };
            mark.cursor_pointer()
                .hover(|style| style.bg(theme::TEAL_TINT))
                .on_click(move |_, _, cx| cx.open_url(&run))
        });
        let send = self.handoffs.routine.is_some().then(|| {
            let id = id.clone();
            Button::new(element_id("send", &id.0))
                .ghost()
                .xsmall()
                .icon(IconName::Bot)
                .tooltip("Send to Claude")
                .accessibility_label("Send to Claude")
                .text_color(theme::TEXT_MUTED)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(SendToClaude(id.clone()))))
        });
        let kind = kind_name(item.kind, item.closed);
        let kind_id = element_id("kind", &id.0);
        let footer = closed
            || sent.is_some()
            || labels.is_some()
            || item.dates.is_some()
            || !item.assignees.is_empty();
        let footer = footer.then(|| {
            h_flex()
                .flex_wrap()
                .min_h(px(22.))
                .mt_2()
                .gap(px(6.))
                .text_xs()
                .text_color(theme::TEXT_MUTED)
                .when(closed, |this| {
                    let mark = closed_mark().id(element_id("closed", &id.0));
                    this.child(mark.test_support())
                })
                .children(sent)
                .children(labels)
                .children(item.dates.map(|dates| div().flex_none().child(days(dates))))
                .when(!item.assignees.is_empty(), |this| {
                    this.child(div().ml_auto().child(assignees(&item.assignees)))
                })
        });
        let dragged = DraggedCard {
            id: id.clone(),
            title: item.title.clone().into(),
            project: project.title.clone().into(),
            accepted_by: self.accepting[project_index].clone(),
        };

        div()
            .id(element_id("card", &id.0))
            .test_support()
            .group(group.clone())
            .relative()
            .flex_none()
            .p_3()
            .rounded(px(12.))
            .border_1()
            .border_color(theme::LINE)
            .bg(theme::CARD)
            .hover(|style| style.bg(theme::ELEVATED).border_color(theme::LINE_STRONG))
            .text_sm()
            .cursor_grab()
            .on_drag(dragged, {
                let board = cx.entity();
                move |dragged, _, _, cx| {
                    board.update(cx, |board, cx| {
                        board.dragged = Some(dragged.clone());
                        cx.notify();
                    });
                    cx.new(|_| dragged.clone())
                }
            })
            .can_drop(accepted_by(&column.key))
            // Every card hears every move, so only the one under the pointer
            // decides which side the drop lands on.
            .on_drag_move::<DraggedCard>(cx.listener(
                |this, event: &DragMoveEvent<DraggedCard>, _, cx| {
                    let bounds = event.bounds;
                    if bounds.contains(&event.event.position) {
                        let below = event.event.position.y > bounds.center().y;
                        if this.drop_below != below {
                            this.drop_below = below;
                            cx.notify();
                        }
                    }
                },
            ))
            .on_drop(cx.listener(move |this, dragged: &DraggedCard, _, cx| {
                // The column is a drop target too, and must not also handle this.
                cx.stop_propagation();
                let placement = if this.drop_below {
                    Placement::After(id.clone())
                } else {
                    Placement::Before(id.clone())
                };
                this.drop_card(&dragged.id, &placement, cx);
            }))
            .child(
                h_flex()
                    .mb_2()
                    .gap(px(6.))
                    .text_xs()
                    .text_color(theme::TEXT_MUTED)
                    .child(
                        div()
                            .id(kind_id)
                            .test_support()
                            .flex_none()
                            .child(KindIcon(item.kind))
                            .tooltip(move |window, cx| {
                                Tooltip::element(move |_, _| {
                                    div().id(kind).test_support().child(kind)
                                })
                                .build(window, cx)
                            }),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(source))
                    .children(number(&card))
                    .children(send),
            )
            .child(
                div()
                    .font_medium()
                    .text_color(column.phase.ink())
                    .child(item.title.clone()),
            )
            .children(footer)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(px(3.))
                    .rounded(px(2.))
                    .map(|bar| {
                        if below {
                            bar.bottom(px(-3.))
                        } else {
                            bar.top(px(-3.))
                        }
                    })
                    .can_drop(accepted_by(&column.key))
                    // gpui 0.3.0 skips `group_drag_over` on an element that has no
                    // hitbox, and does not count that style as needing one.
                    .drag_over::<DraggedCard>(|style, _, _, _| style)
                    .group_drag_over::<DraggedCard>(group, |style| style.bg(theme::TEAL_BRIGHT)),
            )
    }
}

impl Render for BoardView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut columns: Vec<_> = (0..self.columns.len())
            .map(|index| self.render_column(index, cx).into_any_element())
            .collect();
        if columns.is_empty() && self.loading {
            let ghosts = || {
                let lane = lane().pt_10().px_2().child(ghost_card());
                slot().child(lane).into_any_element()
            };
            columns.extend((0..4).map(|_| ghosts()));
        }

        div()
            .relative()
            .size_full()
            // A drop that no column takes changes nothing, so nothing else would
            // draw the board again.
            .on_mouse_up(MouseButton::Left, cx.listener(Self::let_go_of_card))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::let_go_of_card))
            .child(
                h_flex()
                    .id("columns")
                    .size_full()
                    .items_start()
                    .px_2()
                    .pb_3()
                    .overflow_x_scroll()
                    // Otherwise scrolling down in a column moves the board too.
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.scroll)
                    .children(columns),
            )
            .horizontal_scrollbar(&self.scroll)
    }
}

/// The space of one column and the gaps beside it.
fn slot() -> Div {
    div()
        .flex_grow(1.)
        .flex_shrink_0()
        .flex_basis(px(COLUMN_MIN_WIDTH + 8.))
        .min_w_0()
        .h_full()
        .px_1()
}

/// Why `column` will not take the card being dragged, which is from `project`.
fn refusal(column: &str, project: &str) -> impl IntoElement + use<> {
    let why = SharedString::from(format!("{project} has no status for this column"));
    div()
        .id(element_id("column-refusal", column))
        .role(Role::Status)
        .aria_label(why.clone())
        .test_support()
        .absolute()
        .top(px(40.))
        .left_2()
        .right_2()
        .p_3()
        .rounded(px(12.))
        .border_1()
        .border_color(theme::LINE_STRONG)
        .bg(theme::ELEVATED)
        .text_sm()
        .text_color(theme::TEXT_MUTED)
        .child(why)
}

/// A column without what is in it.
fn lane() -> Div {
    v_flex().size_full().rounded(px(12.))
}

/// Stands in for cards that are still loading.
fn ghost_card() -> Div {
    let line = |width: f32| {
        div()
            .w(gpui_kit::relative(width))
            .h(px(10.))
            .rounded(px(5.))
            .bg(theme::ELEVATED)
    };
    v_flex()
        .flex_none()
        .gap_3()
        .px_3()
        .py(px(14.))
        .rounded(px(12.))
        .border_1()
        .border_color(theme::ELEVATED)
        .child(line(0.4))
        .child(line(0.85))
        .child(line(0.3))
}

/// What a card's icon stands for, in words.
fn kind_name(kind: ItemKind, closed: bool) -> &'static str {
    match (kind, closed) {
        (ItemKind::Draft, _) => "Draft",
        (ItemKind::Issue, false) => "Open issue",
        (ItemKind::Issue, true) => "Closed issue",
        (ItemKind::PullRequest, false) => "Open pull request",
        (ItemKind::PullRequest, true) => "Closed pull request",
    }
}

fn element_id(prefix: &str, id: &str) -> SharedString {
    format!("{prefix}-{id}").into()
}
