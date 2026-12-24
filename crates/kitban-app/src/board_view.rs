use std::any::Any;

use gpui_kit::TestSupportExt as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, DragMoveEvent, ScrollHandle, SharedString, Window, div, px};
use kitban_core::{Card, Column, ColumnKey, Filter, ItemId, ItemKind, Placement, Workspace};

const COLUMN_WIDTH: f32 = 288.;

/// What travels with the pointer while a card is dragged.
#[derive(Clone)]
struct DraggedCard {
    id: ItemId,
    title: SharedString,
    accepted_by: Vec<ColumnKey>,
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
        let theme = cx.theme();
        div()
            .w(px(COLUMN_WIDTH - 24.))
            .p_3()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.drag_border)
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm()
            .shadow_md()
            .child(self.title.clone())
    }
}

pub struct BoardView {
    workspace: Workspace,
    /// Whether cards can be dragged. Moves are not sent to GitHub yet, so only
    /// sample data allows it.
    editable: bool,
    /// Whether a drop on the hovered card lands below it instead of above.
    drop_below: bool,
    /// How far the row of columns is scrolled sideways.
    scroll: ScrollHandle,
}

impl BoardView {
    pub fn new(workspace: Workspace, editable: bool) -> Self {
        Self {
            workspace,
            editable,
            drop_below: false,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    /// Replaces the projects, keeping the filter and scroll positions.
    pub fn set_workspace(&mut self, workspace: Workspace, cx: &mut Context<Self>) {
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
        if self.workspace.move_item(item, placement).is_some() {
            cx.notify();
        }
    }

    fn render_column(&self, column: &Column, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let end = Placement::EndOf(column.key.clone());
        let highlight = theme.drop_target;
        let header = h_flex()
            .px_3()
            .py_2()
            .gap_2()
            .text_sm()
            .child(div().font_semibold().child(column.name.to_string()))
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(column.cards.len().to_string()),
            );
        let cards: Vec<_> = column
            .cards
            .iter()
            .map(|card| self.render_card(*card, &column.key, cx).into_any_element())
            .collect();

        v_flex()
            .id(element_id("column", column.name))
            .test_support()
            .flex_none()
            .w(px(COLUMN_WIDTH))
            .h_full()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
            .can_drop(accepted_by(&column.key))
            .drag_over::<DraggedCard>(move |style, _, _, _| style.bg(highlight))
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
                    .pb_2()
                    .gap_2()
                    .overflow_y_scroll()
                    // Otherwise a sideways scroll over the cards moves them too.
                    .restrict_scroll_to_axis()
                    .children(cards),
            )
    }

    fn render_card(
        &self,
        card: Card,
        column: &ColumnKey,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let Card { project, item } = card;
        let id = item.id.clone();
        let group = element_id("drop", &id.0);
        let below = self.drop_below;
        let line = theme.drag_border;
        let kind = match item.kind {
            ItemKind::Draft => "Draft",
            ItemKind::Issue => "Issue",
            ItemKind::PullRequest => "Pull request",
        };
        let detail = [
            Some(kind),
            item.reference.as_deref(),
            card.status_unlike(column),
        ];
        let detail = detail.into_iter().flatten().collect::<Vec<_>>().join(" · ");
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
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .when(self.editable, |this| {
                this.cursor_grab()
                    .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            })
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
                div()
                    .mb_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(project.title.clone()),
            )
            .child(div().text_sm().child(item.title.clone()))
            .child(
                div()
                    .mt_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(detail),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(px(2.))
                    .map(|bar| {
                        if below {
                            bar.bottom(px(-2.))
                        } else {
                            bar.top(px(-2.))
                        }
                    })
                    .can_drop(accepted_by(column))
                    // gpui 0.3.0 skips `group_drag_over` on an element that has no
                    // hitbox, and does not count that style as needing one.
                    .drag_over::<DraggedCard>(|style, _, _, _| style)
                    .group_drag_over::<DraggedCard>(group, move |style| style.bg(line)),
            )
    }
}

impl Render for BoardView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let columns: Vec<_> = self
            .workspace
            .board()
            .iter()
            .map(|column| self.render_column(column, cx).into_any_element())
            .collect();

        div()
            .relative()
            .size_full()
            .child(
                h_flex()
                    .id("columns")
                    .size_full()
                    .items_start()
                    .px_4()
                    .pb_4()
                    .gap_3()
                    .overflow_x_scroll()
                    // Otherwise scrolling down in a column moves the board too.
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.scroll)
                    .children(columns),
            )
            .horizontal_scrollbar(&self.scroll)
    }
}

fn element_id(prefix: &str, id: &str) -> SharedString {
    format!("{prefix}-{id}").into()
}
