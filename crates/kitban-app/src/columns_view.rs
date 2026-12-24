use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, SharedString, div, px};
use kitban_core::{StatusName, Workspace};

use crate::shell::Shell;
use crate::theme;

/// The setting for which board column each status goes in.
pub fn render(workspace: &Workspace, cx: &Context<Shell>) -> impl IntoElement + use<> {
    let statuses = workspace.status_names();
    let columns = choices(&statuses);
    let rows: Vec<_> = statuses
        .iter()
        .enumerate()
        .map(|(index, status)| {
            row(status, &columns, cx)
                .when(index > 0, |row| row.border_t_1().border_color(theme::LINE))
                .into_any_element()
        })
        .collect();
    let empty = rows.is_empty();

    div()
        .id("column-settings")
        .size_full()
        .overflow_y_scroll()
        .child(
            v_flex()
                .max_w(px(920.))
                .px_5()
                .pt_6()
                .pb_10()
                .gap_5()
                .text_sm()
                .child(
                    v_flex()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(18.))
                                .font_semibold()
                                .child("Status columns"),
                        )
                        .child(div().max_w(px(560.)).text_color(theme::TEXT_MUTED).child(
                    "Choose the board column for each status. A choice applies to every project \
                     that uses the name, and changes nothing on GitHub.",
                )))
                .map(|this| {
                    if empty {
                        return this.child("The open projects have no statuses.");
                    }
                    this.child(
                        v_flex()
                            .rounded(px(12.))
                            .border_1()
                            .border_color(theme::LINE)
                            .bg(theme::CARD)
                            .children(rows),
                    )
                }),
        )
}

/// Every status name, and any column in use that no open project names.
fn choices(statuses: &[StatusName]) -> Vec<SharedString> {
    let mut choices: Vec<SharedString> = vec![];
    let names = statuses.iter().map(|status| status.name);
    for name in names.chain(statuses.iter().map(|status| status.column)) {
        if !choices.iter().any(|known| same(known, name)) {
            choices.push(name.to_string().into());
        }
    }
    choices
}

fn same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

fn row(status: &StatusName, columns: &[SharedString], cx: &Context<Shell>) -> gpui_kit::Div {
    let name: SharedString = status.name.to_string().into();
    let current: SharedString = status.column.to_string().into();
    let moved = !same(status.name, status.column);
    let columns = columns.to_vec();
    let shell = cx.entity().downgrade();
    let button = Button::new(SharedString::from(format!("column-for-{name}")))
        .outline()
        .w(px(200.))
        .h(px(36.))
        .bg(theme::ELEVATED)
        .border_color(theme::LINE_STRONG)
        .label(current.clone())
        .dropdown_caret(true);

    h_flex()
        .px_4()
        .py_3()
        .gap_4()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().font_medium().truncate().child(name.clone()))
                .child(
                    div()
                        .text_size(px(13.))
                        .truncate()
                        .text_color(theme::TEXT_MUTED)
                        .child(status.projects.join(", ")),
                ),
        )
        .child(
            Icon::new(IconName::ArrowRight)
                .small()
                .text_color(if moved {
                    theme::TEAL_BRIGHT
                } else {
                    theme::FAINT
                }),
        )
        .child(button.dropdown_menu(move |menu, _, _| {
            columns.iter().fold(menu.scrollable(true), |menu, column| {
                let (shell, name, chosen) = (shell.clone(), name.clone(), column.clone());
                menu.item(
                    PopupMenuItem::new(column.clone())
                        .checked(same(column, &current))
                        .on_click(move |_, _, cx| {
                            shell
                                .update(cx, |shell, cx| shell.set_column(&name, &chosen, cx))
                                .ok();
                        }),
                )
            })
        }))
}
