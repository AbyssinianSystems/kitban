use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Entity, EventEmitter, SharedString, TestSupportExt as _, Window, div,
};
use jiff::civil::Date;
use kitban_core::Workspace;

use crate::board_view::BoardView;
use crate::columns_view;
use crate::filter_bar::{FilterBar, FilterChanged};
use crate::timeline_view::TimelineView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Board,
    Timeline,
    /// The setting for which column each status goes in.
    Columns,
}

/// Where the open projects came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Sample,
    GitHub(Progress),
}

/// How loading projects from GitHub is going.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Projects still on their way.
    pub loading: usize,
    /// Projects that did not load, and why, in words for the user.
    pub failed: Vec<SharedString>,
    /// Items GitHub withheld from this sign-in.
    pub hidden_items: usize,
    /// Whether it may already see private items, so asking again is no use.
    pub sees_private_items: bool,
}

/// What the header asks the session to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    ChooseProjects,
    Refresh,
    ShowPrivateItems,
    /// The user changed which column a status goes in.
    ColumnsChanged,
}

/// The open projects: the header and whichever screen is open.
pub struct Shell {
    board: Entity<BoardView>,
    source: Source,
    today: Date,
    screen: Screen,
    timeline: TimelineView,
    /// Made when first drawn, which needs a window.
    filters: Option<Entity<FilterBar>>,
    /// Whether the projects or filter changed since `filters` was last synced.
    filters_stale: bool,
    /// Why settings could not be read or kept, in words for the user.
    settings_error: Option<SharedString>,
}

impl Shell {
    pub fn new(board: Entity<BoardView>, source: Source, today: Date) -> Self {
        Self {
            board,
            source,
            today,
            screen: Screen::Board,
            timeline: TimelineView::default(),
            filters: None,
            filters_stale: true,
            settings_error: None,
        }
    }

    /// Shows what has loaded so far, keeping the open screen.
    pub fn update(&mut self, workspace: Workspace, progress: Progress, cx: &mut Context<Self>) {
        self.source = Source::GitHub(progress);
        self.board
            .update(cx, |board, cx| board.set_workspace(workspace, cx));
        self.filters_stale = true;
        cx.notify();
    }

    pub fn workspace<'a>(&self, cx: &'a App) -> &'a Workspace {
        self.board.read(cx).workspace()
    }

    pub fn set_settings_error(&mut self, error: Option<SharedString>, cx: &mut Context<Self>) {
        self.settings_error = error;
        cx.notify();
    }

    pub(crate) fn set_column(&mut self, status: &str, column: &str, cx: &mut Context<Self>) {
        self.board
            .update(cx, |board, cx| board.set_column(status, column, cx));
        self.filters_stale = true;
        cx.emit(ShellEvent::ColumnsChanged);
        cx.notify();
    }

    fn filter_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<FilterBar> {
        let bar = match &self.filters {
            Some(bar) => bar.clone(),
            None => {
                let bar = cx.new(|cx| FilterBar::new(window, cx));
                cx.subscribe(&bar, |this, _, FilterChanged(filter), cx| {
                    this.board
                        .update(cx, |board, cx| board.set_filter(filter.clone(), cx));
                    this.filters_stale = true;
                    cx.notify();
                })
                .detach();
                self.filters.insert(bar).clone()
            }
        };
        if std::mem::take(&mut self.filters_stale) {
            let board = self.board.clone();
            bar.update(cx, |bar, cx| {
                // Cloned because the bar needs `cx` while it reads.
                let workspace = board.read(cx).workspace().clone();
                bar.sync(&workspace, window, cx);
            });
        }
        bar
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
        let bar = match &self.source {
            Source::Sample => bar,
            Source::GitHub(progress) => {
                let note = |text: String| {
                    div()
                        .px_2()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(text)
                };
                let hidden = progress.hidden_items;
                bar.when(progress.loading > 0, |bar| {
                    bar.child(note(format!("Loading {} more", progress.loading)))
                })
                .when(hidden > 0, |bar| {
                    bar.child(note(format!("{hidden} hidden by GitHub")))
                })
                .when(hidden > 0 && !progress.sees_private_items, |bar| {
                    bar.child(self.action(
                        "show-private",
                        "Show private items",
                        ShellEvent::ShowPrivateItems,
                        cx,
                    ))
                })
                .child(
                    self.action("refresh", "Refresh", ShellEvent::Refresh, cx)
                        .disabled(progress.loading > 0),
                )
            }
        };
        bar.child(self.tab("show-columns", "Columns", Screen::Columns, cx))
            .child(self.action("choose", "Choose projects", ShellEvent::ChooseProjects, cx))
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut failed = match &self.source {
            Source::Sample => vec![],
            Source::GitHub(progress) => progress.failed.clone(),
        };
        failed.extend(self.settings_error.clone());
        let filters = (self.screen != Screen::Columns).then(|| self.filter_bar(window, cx));
        let content = match self.screen {
            Screen::Board => self.board.clone().into_any_element(),
            Screen::Timeline => {
                let timeline = self.board.read(cx).workspace().timeline();
                self.timeline
                    .render(&timeline, self.today, window, cx)
                    .into_any_element()
            }
            Screen::Columns => columns_view::render(self.workspace(cx), cx).into_any_element(),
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
            .when(!failed.is_empty(), |this| {
                this.child(
                    v_flex()
                        .id("problems")
                        .test_support()
                        .flex_none()
                        .px_4()
                        .pb_2()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .children(failed),
                )
            })
            .children(filters)
            .child(div().flex_1().min_h_0().w_full().child(content))
    }
}
