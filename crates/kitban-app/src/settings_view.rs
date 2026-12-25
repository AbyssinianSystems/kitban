use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, ClickEvent, Context, Div, TestSupportExt as _, div, px};
use kitban_core::Workspace;

use crate::controls::panel;
use crate::icons::{IconSet, preview};
use crate::shell::Shell;
use crate::{columns_view, theme};

/// `claude` is the part about Claude, which the shell draws.
pub fn render(
    workspace: &Workspace,
    claude: AnyElement,
    cx: &Context<Shell>,
) -> impl IntoElement + use<> {
    div()
        .id("settings")
        .test_support()
        .size_full()
        .overflow_y_scroll()
        .child(
            v_flex()
                .max_w(px(920.))
                .px_5()
                .pt_6()
                .pb_10()
                .gap_8()
                .text_sm()
                .child(div().text_size(px(18.)).font_semibold().child("Settings"))
                .child(
                    section("Icons", "How statuses, cards and the sidebar are drawn.")
                        .child(icon_sets(cx)),
                )
                .child(
                    section(
                        "Status columns",
                        "Choose the board column for each status. A choice applies to every \
                         project that uses the name, and changes nothing on GitHub.",
                    )
                    .child(columns_view::render(workspace, cx)),
                )
                .child(
                    section(
                        "Claude",
                        "Send a card from the board to a Claude Code routine. On claude.ai, add \
                         an API trigger to the routine and paste its URL and token here. The \
                         token is kept in this computer's credential store.",
                    )
                    .child(claude),
                ),
        )
}

fn section(title: &'static str, about: &'static str) -> Div {
    v_flex().gap_3().child(
        v_flex()
            .gap_1()
            .child(div().text_size(px(15.)).font_semibold().child(title))
            .child(
                div()
                    .max_w(px(560.))
                    .text_color(theme::TEXT_MUTED)
                    .child(about),
            ),
    )
}

fn icon_sets(cx: &Context<Shell>) -> impl IntoElement + use<> {
    let current = IconSet::current(cx);
    // A radio ignores a click while it is selected, but the file may have a set
    // that this window does not show.
    let save_again = || cx.listener(move |this, _: &ClickEvent, _, cx| this.set_icons(current, cx));
    let choices = IconSet::ALL.map(|set| {
        Radio::new(set.name())
            .when(set != IconSet::ALL[0], |this| {
                this.border_t_1().border_color(theme::LINE)
            })
            .rounded_none()
            .accessibility_label(set.name())
            .items_center()
            .w_full()
            .h(px(52.))
            .px_4()
            .when(set == current, |this| {
                // Not `Radio::on_click`, which is the one that does nothing.
                StatefulInteractiveElement::on_click(this, save_again())
            })
            .child(
                h_flex()
                    .justify_between()
                    .child(div().font_medium().child(set.name()))
                    .child(preview(set)),
            )
    });
    panel().child(
        RadioGroup::vertical("icon-sets")
            .gap_0()
            .children(choices)
            .selected_index(IconSet::ALL.iter().position(|set| *set == current))
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                this.set_icons(IconSet::ALL[*index], cx);
            })),
    )
}
