use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Selectable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Window, div};
use jiff::civil::Date;

use crate::board_view::BoardView;
use crate::timeline_view::render_timeline;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Board,
    Timeline,
}

/// The window's content: the header and whichever screen is open.
pub struct Shell {
    board: Entity<BoardView>,
    today: Date,
    screen: Screen,
}

impl Shell {
    pub fn new(board: Entity<BoardView>, today: Date) -> Self {
        Self {
            board,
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
                    ),
            )
            .child(div().flex_1().min_h_0().w_full().child(content))
    }
}
