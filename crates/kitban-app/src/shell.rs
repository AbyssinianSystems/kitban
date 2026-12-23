use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Selectable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, EventEmitter, SharedString, Window, div};
use jiff::civil::Date;

use crate::board_view::BoardView;
use crate::timeline_view::render_timeline;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Board,
    Timeline,
}

/// Where the open projects came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Sample,
    GitHub {
        /// Items GitHub withheld from this sign-in.
        hidden_items: usize,
        /// Whether it may already see private items, so asking again is no use.
        sees_private_items: bool,
    },
}

/// What the header asks the session to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    ChooseProjects,
    Refresh,
    ShowPrivateItems,
}

/// The open projects: the header and whichever screen is open.
pub struct Shell {
    board: Entity<BoardView>,
    source: Source,
    today: Date,
    screen: Screen,
}

impl Shell {
    pub fn new(board: Entity<BoardView>, source: Source, today: Date) -> Self {
        Self {
            board,
            source,
            today,
            screen: Screen::Board,
        }
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    fn tab(
        &self,
        id: &'static str,
        label: &'static str,
        screen: Screen,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        Button::new(id)
            .ghost()
            .label(label)
            .selected(self.screen == screen)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.screen = screen;
                cx.notify();
            }))
    }
}

impl EventEmitter<ShellEvent> for Shell {}

impl Shell {
    fn action(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        event: ShellEvent,
        cx: &Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .label(label)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(event)))
    }

    fn actions(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let bar = h_flex().gap_1();
        let bar = match self.source {
            Source::Sample => bar,
            Source::GitHub {
                hidden_items,
                sees_private_items,
            } => bar
                .when(hidden_items > 0, |bar| {
                    bar.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{hidden_items} hidden by GitHub")),
                    )
                })
                .when(hidden_items > 0 && !sees_private_items, |bar| {
                    bar.child(self.action(
                        "show-private",
                        "Show private items",
                        ShellEvent::ShowPrivateItems,
                        cx,
                    ))
                })
                .child(self.action("refresh", "Refresh", ShellEvent::Refresh, cx)),
        };
        bar.child(self.action("choose", "Choose projects", ShellEvent::ChooseProjects, cx))
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.screen {
            Screen::Board => self.board.clone().into_any_element(),
            Screen::Timeline => {
                let timeline = self.board.read(cx).workspace().timeline();
                render_timeline(&timeline, self.today, cx).into_any_element()
            }
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                h_flex()
                    .px_4()
                    .py_2()
                    .gap_4()
                    .child(div().font_semibold().child("All projects"))
                    .child(
                        h_flex()
                            .gap_1()
                            .child(self.tab("show-board", "Board", Screen::Board, cx))
                            .child(self.tab("show-timeline", "Timeline", Screen::Timeline, cx)),
                    )
                    .child(div().flex_1())
                    .child(self.actions(cx)),
            )
            .child(div().flex_1().min_h_0().w_full().child(content))
    }
}
