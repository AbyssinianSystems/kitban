use std::any::Any;

use gpui_kit::TestSupportExt as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, DragMoveEvent, EventEmitter, ScrollHandle, SharedString, Window,
    div, px,
};
use kitban_core::{
    Card, Column, ColumnKey, ColumnPlacement, Filter, ItemId, Move, Placement, Workspace,
};

use crate::card_parts::{Chip, Phase, assignees, days, number};
use crate::icons::{KindIcon, StatusIcon};
use crate::theme;

/// Columns share the window's width down to this, then scroll sideways. Five fit
/// in a window 1280 wide.
const COLUMN_MIN_WIDTH: f32 = 196.;

/// What travels with the pointer while a card is dragged.
#[derive(Clone)]
struct DraggedCard {
    id: ItemId,
    title: SharedString,
    accepted_by: Vec<ColumnKey>,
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
pub struct ColumnMoved;

/// Shows the cards and lets the user drag them and the columns. Emits each
/// [`Move`] of a card it made, and [`ColumnMoved`].
pub struct BoardView {
    workspace: Workspace,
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

impl BoardView {
    pub fn new(workspace: Workspace) -> Self {
        Self {
            workspace,
            loading: false,
            drop_below: false,
            drop_after: false,
            scroll: ScrollHandle::new(),
        }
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
        cx.notify();
    }

    pub fn set_column(&mut self, status: &str, column: &str, cx: &mut Context<Self>) {
        self.workspace.columns.set(status, column);
        self.workspace.prune_filter();
        cx.notify();
    }

    pub(crate) fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.workspace.filter = filter;
        cx.notify();
    }

    fn drop_card(&mut self, item: &ItemId, placement: &Placement, cx: &mut Context<Self>) {
        if let Some(change) = self.workspace.move_item(item, placement) {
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
            cx.emit(ColumnMoved);
            cx.notify();
        }
    }

    fn render_column(&self, column: &Column, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let end = Placement::EndOf(column.key.clone());
        let phase = Phase::of(column.name);
        let dragged = DraggedColumn {
            key: column.key.clone(),
            name: column.name.to_string().into(),
        };
        let header = h_flex()
            .id(element_id("column-header", column.name))
            .test_support()
            .cursor_grab()
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .flex_none()
            .h(px(36.))
            .px_3()
            .gap_2()
            .text_sm()
            .child(StatusIcon(phase))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_semibold()
                    .child(column.name.to_string()),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(theme::TEXT_MUTED)
                    .child(column.cards.len().to_string()),
            );
        let cards: Vec<_> = column
            .cards
            .iter()
            .map(|card| {
                self.render_card(*card, &column.key, phase, cx)
                    .into_any_element()
            })
            .collect();

        let lane = lane()
            .id(element_id("column", column.name))
            .test_support()
            .can_drop(accepted_by(&column.key))
            .drag_over::<DraggedCard>(move |style, _, _, _| style.bg(theme::TEAL_TINT))
            .on_drop(cx.listener(move |this, dragged: &DraggedCard, _, cx| {
                this.drop_card(&dragged.id, &end, cx);
            }))
            .child(header)
            .child(
                v_flex()
                    .id(element_id("cards", column.name))
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .pt_1()
                    .pb_2()
                    .gap_2()
                    .overflow_y_scroll()
                    // Otherwise a sideways scroll over the cards moves them too.
                    .restrict_scroll_to_axis()
                    .children(cards)
                    .when(self.loading, |this| this.child(ghost_card())),
            );
        self.render_slot(column, lane.into_any_element(), cx)
    }

    /// The place of a column with half the gap on either side, so that a column
    /// can be dropped anywhere along the board.
    fn render_slot(
        &self,
        column: &Column,
        lane: AnyElement,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let key = column.key.clone();
        let group = element_id("column-drop", column.name);
        let after = self.drop_after;
        slot()
            .id(element_id("column-slot", column.name))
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
                    .id(element_id("column-landing", column.name))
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
        card: Card,
        column: &ColumnKey,
        phase: Phase,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Card { project, item } = card;
        let id = item.id.clone();
        let group = element_id("drop", &id.0);
        let below = self.drop_below;
        let source = match card.status_unlike(column) {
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
        let footer = labels.is_some() || item.dates.is_some() || !item.assignees.is_empty();
        let footer = footer.then(|| {
            h_flex()
                .flex_wrap()
                .min_h(px(22.))
                .mt_2()
                .gap(px(6.))
                .text_xs()
                .text_color(theme::TEXT_MUTED)
                .children(labels)
                .children(item.dates.map(|dates| div().flex_none().child(days(dates))))
                .when(!item.assignees.is_empty(), |this| {
                    this.child(div().ml_auto().child(assignees(&item.assignees)))
                })
        });
        let dragged = DraggedCard {
            id: id.clone(),
            title: item.title.clone().into(),
            accepted_by: self.workspace.columns_accepting(&id),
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
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .can_drop(accepted_by(column))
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
                    .child(KindIcon(item.kind))
                    .child(div().flex_1().min_w_0().truncate().child(source))
                    .children(number(&card)),
            )
            .child(
                div()
                    .font_medium()
                    .text_color(phase.ink())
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
                    .can_drop(accepted_by(column))
                    // gpui 0.3.0 skips `group_drag_over` on an element that has no
                    // hitbox, and does not count that style as needing one.
                    .drag_over::<DraggedCard>(|style, _, _, _| style)
                    .group_drag_over::<DraggedCard>(group, |style| style.bg(theme::TEAL_BRIGHT)),
            )
    }
}

impl Render for BoardView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut columns: Vec<_> = self
            .workspace
            .board()
            .iter()
            .map(|column| self.render_column(column, cx).into_any_element())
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

fn element_id(prefix: &str, id: &str) -> SharedString {
    format!("{prefix}-{id}").into()
}
