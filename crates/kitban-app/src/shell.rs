use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    Disableable as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Entity, EventEmitter, Pixels, Role, SharedString, TestSupportExt as _, Window,
    div, px,
};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use kitban_core::{ColumnMap, ColumnOrder, Filter, ItemId, Workspace};
use kitban_github::Access;

use crate::assets::sleeping_cat;
use crate::board_view::{BoardView, ColumnMoved, SendToClaude};
use crate::claude::Pasted;
use crate::controls::{other_button, panel, warning_box};
use crate::filter_bar::{FilterBar, FilterChanged};
use crate::icons::IconSet;
use crate::settings::{ColumnMove, SettingChange};
use crate::timeline_view::TimelineView;
use crate::title_bar::{lockup, title_bar};
use crate::{settings_view, theme};

mod handoff;

/// Windows below this width show the sidebar as icons only and leave out
/// how recent the projects are.
const NARROW: Pixels = px(860.);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Board,
    Timeline,
    Settings,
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
    /// Projects that did not load, or maybe not whole, and why, in words for the
    /// user.
    pub failed: Vec<SharedString>,
    /// Items GitHub withheld from this sign-in.
    pub hidden_items: usize,
    /// Items shown without a part that GitHub withheld, such as their dates.
    pub incomplete_items: usize,
    /// Cards that went back after a move, and why, in words for the user.
    pub unmoved: Vec<SharedString>,
    /// Whether the user moved a card without the permission it takes.
    pub needs_permission: bool,
    /// What this sign-in may already do, so asking again is no use.
    pub access: Access,
    /// When the oldest of the projects shown was loaded.
    pub loaded_at: Option<Timestamp>,
}

impl Progress {
    /// How recent the projects are, in a few words.
    fn status(&self) -> SharedString {
        if self.loading > 0 {
            return format!("Loading {} more", self.loading).into();
        }
        let Some(loaded_at) = self.loaded_at else {
            return "".into();
        };
        let loaded_at = loaded_at.to_zoned(TimeZone::system());
        let format = if loaded_at.date() == Timestamp::now().to_zoned(TimeZone::system()).date() {
            "%-I:%M %p"
        } else {
            "%b %-d, %-I:%M %p"
        };
        format!("Synced {}", loaded_at.strftime(format)).into()
    }
}

/// What the user asks the session to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    ChooseProjects,
    Refresh,
    ShowPrivateItems,
    /// Ask GitHub for the permission to move cards.
    AllowMoves,
    /// Go on without that permission.
    StayReadOnly,
    /// The user changed which column a status goes in, the order of the columns,
    /// or the icons.
    SettingsChanged(SettingChange),
    /// Send cards to the routine with this trigger from now on.
    ConnectClaude(Pasted),
    /// Forget the routine.
    DisconnectClaude,
    /// Find out what a card says, to show it before it goes to Claude.
    ReadCard(ItemId),
    /// Send this text for the card to Claude. The user has read it.
    /// The number goes back with the answer.
    SendCard(ItemId, String, u64),
}

/// The open projects: the title bar, the sidebar and whichever screen is open.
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
    /// What went wrong with the settings, in words for the user.
    settings_problems: Vec<SharedString>,
    claude: handoff::ClaudeSeat,
}

impl Shell {
    pub fn new(
        board: Entity<BoardView>,
        source: Source,
        today: Date,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe(&board, |this, board, moved: &ColumnMoved, cx| {
            // The status filter lists the columns in the same order.
            this.filters_stale = true;
            let moved = ColumnMove {
                column: moved.column.clone(),
                placement: moved.placement.clone(),
                order: board.read(cx).workspace().column_order.clone(),
            };
            cx.emit(ShellEvent::SettingsChanged(SettingChange::ColumnMove(
                moved,
            )));
            cx.notify();
        })
        .detach();
        cx.subscribe(&board, |this, _, SendToClaude(item), cx| {
            this.start_draft(item.clone(), cx);
        })
        .detach();
        Self {
            board,
            source,
            today,
            screen: Screen::Board,
            timeline: TimelineView::default(),
            filters: None,
            filters_stale: true,
            settings_problems: vec![],
            claude: handoff::ClaudeSeat::default(),
        }
    }

    pub(crate) fn set_today(&mut self, today: Date, cx: &mut Context<Self>) {
        self.today = today;
        cx.notify();
    }

    /// Shows what has loaded so far, keeping the open screen.
    pub fn update(&mut self, workspace: Workspace, progress: Progress, cx: &mut Context<Self>) {
        let loading = progress.loading > 0;
        self.source = Source::GitHub(progress);
        self.board.update(cx, |board, cx| {
            board.set_workspace(workspace, loading, cx);
        });
        self.filters_stale = true;
        cx.notify();
    }

    /// Shows the sample data again after a card moved in another window.
    pub(crate) fn show_sample(&mut self, workspace: Workspace, cx: &mut Context<Self>) {
        self.board.update(cx, |board, cx| {
            board.set_workspace(workspace, false, cx);
        });
        self.filters_stale = true;
        cx.notify();
    }

    /// Takes over the columns as another window set them.
    pub(crate) fn set_columns(
        &mut self,
        columns: ColumnMap,
        order: ColumnOrder,
        cx: &mut Context<Self>,
    ) {
        self.board
            .update(cx, |board, cx| board.set_columns(columns, order, cx));
        self.filters_stale = true;
        cx.notify();
    }

    pub fn workspace<'a>(&self, cx: &'a App) -> &'a Workspace {
        self.board.read(cx).workspace()
    }

    pub fn set_settings_problems(&mut self, problems: Vec<SharedString>, cx: &mut Context<Self>) {
        self.settings_problems = problems;
        cx.notify();
    }

    pub(crate) fn set_column(&mut self, status: &str, column: &str, cx: &mut Context<Self>) {
        self.board
            .update(cx, |board, cx| board.set_column(status, column, cx));
        self.filters_stale = true;
        cx.emit(ShellEvent::SettingsChanged(SettingChange::Column {
            status: status.into(),
            column: column.into(),
        }));
        cx.notify();
    }

    /// Shows the columns in the order that was saved, which may have moves
    /// that another copy of Kitban made.
    pub(crate) fn set_column_order(&mut self, order: ColumnOrder, cx: &mut Context<Self>) {
        self.board
            .update(cx, |board, cx| board.set_column_order(order, cx));
        self.filters_stale = true;
        cx.notify();
    }

    pub(crate) fn set_icons(&mut self, icons: IconSet, cx: &mut Context<Self>) {
        icons.apply(cx);
        cx.emit(ShellEvent::SettingsChanged(SettingChange::Icons(icons)));
    }

    fn filter_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<FilterBar> {
        let bar = match &self.filters {
            Some(bar) => bar.clone(),
            None => {
                let bar = cx.new(|cx| FilterBar::new(window, cx));
                cx.subscribe(&bar, |this, _, FilterChanged(filter), cx| {
                    this.set_filter(filter.clone(), cx);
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

    pub(crate) fn source(&self) -> &Source {
        &self.source
    }

    pub(crate) fn open_screen(&mut self, screen: Screen, cx: &mut Context<Self>) {
        self.screen = screen;
        cx.notify();
    }

    pub(crate) fn change_filter(
        &mut self,
        change: impl FnOnce(&mut Filter),
        cx: &mut Context<Self>,
    ) {
        let mut filter = self.workspace(cx).filter.clone();
        change(&mut filter);
        self.set_filter(filter, cx);
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.board
            .update(cx, |board, cx| board.set_filter(filter, cx));
        self.filters_stale = true;
        cx.notify();
    }
}

impl EventEmitter<ShellEvent> for Shell {}

impl Shell {
    fn render_title_bar(
        &self,
        filters: &Entity<FilterBar>,
        width: Pixels,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (status, refresh) = match &self.source {
            Source::Sample => ("Sample data".into(), None),
            Source::GitHub(progress) => (
                progress.status(),
                Some(
                    Button::new("refresh")
                        .ghost()
                        .icon(IconName::RefreshCw)
                        .tooltip("Refresh")
                        .disabled(progress.loading > 0)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ShellEvent::Refresh))),
                ),
            ),
        };
        // What can be clicked must cover the bar, or Windows would drag the
        // window by it.
        title_bar()
            .child(h_flex().flex_1().child(lockup()))
            .child(
                div()
                    .id("search")
                    .occlude()
                    .flex_none()
                    .w((width * 0.4).min(px(400.)))
                    .mx_4()
                    .when(self.screen != Screen::Settings, |this| {
                        this.child(filters.read(cx).search())
                    }),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .gap_1()
                    .pr_2()
                    .when(width >= NARROW, |this| {
                        this.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .text_color(theme::TEXT_MUTED)
                                .child(status),
                        )
                    })
                    .children(
                        refresh.map(|button| div().id("refresh-area").occlude().child(button)),
                    ),
            )
    }

    /// What did not load, move or save, if anything.
    fn render_problems(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let (mut problems, can_retry) = match &self.source {
            Source::Sample => (vec![], false),
            Source::GitHub(progress) => (
                progress.failed.clone(),
                !progress.failed.is_empty() && progress.loading == 0,
            ),
        };
        if let Source::GitHub(progress) = &self.source {
            problems.extend(progress.unmoved.clone());
        }
        problems.extend(self.settings_problems.clone());
        (!problems.is_empty()).then(|| {
            warning_box()
                .id("problems")
                .role(Role::Alert)
                .aria_label(problems.join("\n"))
                .test_support()
                .flex_none()
                .mx_5()
                .mt_3()
                .child(v_flex().flex_1().min_w_0().gap_1().children(problems))
                .when(can_retry, |this| {
                    this.child(
                        Button::new("try-again")
                            .ghost()
                            .small()
                            .text_color(theme::TEXT)
                            .label("Try again")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ShellEvent::Refresh))),
                    )
                })
        })
    }

    /// Offers to ask for the permission a card move takes.
    fn render_permission(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let Source::GitHub(progress) = &self.source else {
            return None;
        };
        let button = |id, label, event: ShellEvent| {
            Button::new(id)
                .ghost()
                .small()
                .label(label)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
        };
        progress.needs_permission.then(|| {
            panel()
                .id("permission")
                .test_support()
                .flex_none()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .mx_5()
                .mt_3()
                .px(px(14.))
                .py_2()
                .text_sm()
                .text_color(theme::TEXT_SOFT)
                .child(div().flex_1().min_w(px(240.)).child(
                    "Kitban can only read your projects, so the card went back. Allow changes on \
                     GitHub, then drag it again.",
                ))
                .child(
                    button("allow-moves", "Allow changes", ShellEvent::AllowMoves)
                        .text_color(theme::TEAL_BRIGHT),
                )
                .child(button(
                    "stay-read-only",
                    "Stay read-only",
                    ShellEvent::StayReadOnly,
                ))
        })
    }

    fn render_no_cards(&self, filters: &Entity<FilterBar>) -> impl IntoElement + use<> {
        let filters = filters.clone();
        v_flex()
            .id("no-cards")
            .test_support()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .pb_10()
            .text_sm()
            .child(sleeping_cat().mb_2())
            .child(div().text_base().font_semibold().child("No cards match"))
            .child(
                div()
                    .text_color(theme::TEXT_MUTED)
                    .child("Every card is filtered out."),
            )
            .child(
                other_button("show-every-card")
                    .h(px(36.))
                    .mt_2()
                    .label("Clear filters")
                    .on_click(move |_, window, cx| {
                        filters.update(cx, |filters, cx| filters.clear(window, cx));
                    }),
            )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filters = self.filter_bar(window, cx);
        let title = match self.screen {
            Screen::Board => Some("Board"),
            Screen::Timeline => Some("Timeline"),
            Screen::Settings => None,
        };
        let (shown, all) = self.workspace(cx).count();
        let content = match self.screen {
            Screen::Settings => {
                let claude = self.render_claude_settings(window, cx);
                settings_view::render(self.workspace(cx), claude, cx).into_any_element()
            }
            _ if shown == 0 && all > 0 => self.render_no_cards(&filters).into_any_element(),
            Screen::Board => self.board.clone().into_any_element(),
            Screen::Timeline => {
                let workspace = self.board.read(cx).workspace();
                self.timeline
                    .render(workspace, self.today, window)
                    .into_any_element()
            }
        };
        let header = title.map(|title| {
            h_flex()
                .flex_none()
                .items_start()
                .gap_4()
                .px_5()
                .py_3()
                .child(
                    div()
                        .flex_none()
                        .text_size(px(18.))
                        .line_height(px(32.))
                        .font_semibold()
                        .child(title),
                )
                .child(filters.clone())
        });
        let width = window.viewport_size().width;
        v_flex()
            .relative()
            .size_full()
            .bg(theme::BACKGROUND)
            .text_color(theme::TEXT)
            .child(self.render_title_bar(&filters, width, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(self.render_sidebar(width < NARROW, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .children(self.render_problems(cx))
                            .children(self.render_unsent(cx))
                            .children(self.render_permission(cx))
                            .children(header)
                            .child(div().flex_1().min_h_0().w_full().child(content)),
                    ),
            )
            .children(self.render_draft(cx))
    }
}
