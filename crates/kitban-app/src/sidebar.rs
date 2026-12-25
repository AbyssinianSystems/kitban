use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Role, SharedString, TestSupportExt as _, div, px};

use crate::assets::Glyph;
use crate::icons::NavIcon;
use crate::shell::{Screen, Shell, ShellEvent, Source};
use crate::theme;

impl Shell {
    /// The screens and projects. A narrow window leaves room only for icons.
    pub(crate) fn render_sidebar(
        &self,
        narrow: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let screen = |id, glyph, label, screen| {
            let button = nav_button(id, glyph, label, self.screen() == screen, narrow);
            button
                .toggled(self.screen() == screen)
                .on_click(cx.listener(move |this, _, _, cx| this.open_screen(screen, cx)))
        };
        let choose = nav_button("choose", Glyph::Choose, "Choose projects", false, narrow)
            .text_color(theme::TEXT_MUTED)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ShellEvent::ChooseProjects)));

        v_flex()
            .flex_none()
            .h_full()
            .w(px(if narrow { 57. } else { 240. }))
            .gap(px(if narrow { 2. } else { 24. }))
            .px(px(if narrow { 10. } else { 12. }))
            .pt(px(if narrow { 8. } else { 16. }))
            .pb(px(12.))
            .border_r_1()
            .border_color(theme::LINE)
            .text_sm()
            .child(
                v_flex()
                    .flex_none()
                    .gap(px(2.))
                    .child(screen("show-board", Glyph::Board, "Board", Screen::Board))
                    .child(screen(
                        "show-timeline",
                        Glyph::Timeline,
                        "Timeline",
                        Screen::Timeline,
                    )),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(6.))
                    .when(!narrow, |this| {
                        this.child(self.projects_heading(cx))
                            .child(self.project_toggles(cx))
                    })
                    .child(choose),
            )
            .child(
                v_flex()
                    .flex_none()
                    .gap_2()
                    .when(!narrow, |this| this.children(self.hidden_items(cx)))
                    .child(screen(
                        "show-settings",
                        Glyph::Settings,
                        "Settings",
                        Screen::Settings,
                    )),
            )
    }

    fn projects_heading(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let workspace = self.workspace(cx);
        let some_hidden = workspace
            .projects
            .iter()
            .any(|project| !workspace.filter.shows_project(&project.id));
        h_flex()
            .flex_none()
            .h(px(24.))
            .justify_between()
            .pl(px(10.))
            .pr_1()
            .text_size(px(13.))
            .text_color(theme::TEXT_MUTED)
            .child("Projects")
            .when(some_hidden, |this| {
                this.child(
                    Button::new("show-all-projects")
                        .ghost()
                        .small()
                        .text_color(theme::TEAL_BRIGHT)
                        .label("Show all")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_filter(|filter| filter.show_all_projects(), cx);
                        })),
                )
            })
    }

    fn project_toggles(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let workspace = self.workspace(cx);
        let rows: Vec<_> = workspace
            .projects
            .iter()
            .map(|project| {
                let id = project.id.clone();
                let shown = workspace.filter.shows_project(&id);
                Checkbox::new(SharedString::from(format!("toggle-{}", id.0)))
                    .accessibility_label(project.title.clone())
                    .checked(shown)
                    .flex_none()
                    .items_center()
                    .w_full()
                    .h(px(32.))
                    .px(px(10.))
                    .rounded(px(10.))
                    .text_color(if shown {
                        theme::TEXT
                    } else {
                        theme::TEXT_MUTED
                    })
                    .hover(|style| style.bg(theme::ELEVATED))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(project.title.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(13.))
                                    .text_color(theme::TEXT_MUTED)
                                    .child(project.items.len().to_string()),
                            ),
                    )
                    .on_change(cx.listener(move |this, _, _, cx| {
                        this.change_filter(|filter| filter.toggle_project(&id), cx);
                    }))
            })
            .collect();
        v_flex()
            .id("project-toggles")
            .min_h_0()
            .gap(px(2.))
            .overflow_y_scroll()
            .children(rows)
    }

    /// Says how many items GitHub withheld whole or in part, and offers to ask
    /// for the whole ones.
    fn hidden_items(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let Source::GitHub(progress) = self.source() else {
            return None;
        };
        let items = |count| match count {
            1 => "1 item".to_owned(),
            _ => format!("{count} items"),
        };
        let (hidden, incomplete) = (progress.hidden_items, progress.incomplete_items);
        let mut notes = vec![];
        if hidden > 0 {
            notes.push(format!("{} hidden by GitHub", items(hidden)));
        }
        if incomplete > 0 {
            notes.push(format!(
                "Some dates, labels or assignees of {} hidden by GitHub",
                items(incomplete)
            ));
        }
        (!notes.is_empty()).then(|| {
            v_flex()
                .id("hidden-items")
                .role(Role::Note)
                .aria_label(notes.join("\n"))
                .test_support()
                .items_start()
                .gap_1()
                .px_3()
                .py(px(10.))
                .rounded(px(12.))
                .border_1()
                .border_color(theme::LINE)
                .bg(theme::CARD)
                .text_size(px(13.))
                .text_color(theme::TEXT_MUTED)
                .children(notes.into_iter().map(|note| div().w_full().child(note)))
                .when(hidden > 0 && !progress.access.private_items, |this| {
                    this.child(
                        Button::new("show-private")
                            .ghost()
                            .small()
                            .ml(px(-8.))
                            .text_color(theme::TEAL_BRIGHT)
                            .label("Show private items")
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(ShellEvent::ShowPrivateItems);
                            })),
                    )
                })
        })
    }
}

fn nav_button(
    id: &'static str,
    glyph: Glyph,
    label: &'static str,
    selected: bool,
    narrow: bool,
) -> Button {
    Button::new(id)
        .ghost()
        .selected(selected)
        .accessibility_label(label)
        .flex_none()
        .w_full()
        .h(px(36.))
        .px(px(6.))
        .font_medium()
        .when(selected, |this| {
            this.bg(theme::TEAL_TINT).text_color(theme::TEAL_BRIGHT)
        })
        .when(narrow, |this| this.tooltip(label))
        .child(
            h_flex()
                .w_full()
                .gap(px(8.))
                .child(NavIcon { glyph, selected })
                .when(!narrow, |this| this.child(label)),
        )
}
