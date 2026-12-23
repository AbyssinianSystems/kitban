use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, SharedString, div, px};
use kitban_core::{StatusName, Workspace};

use crate::shell::Shell;

/// The setting for which board column each status goes in.
pub fn render(workspace: &Workspace, cx: &Context<Shell>) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let statuses = workspace.status_names();
    let columns = choices(&statuses);
    let rows: Vec<_> = statuses
        .iter()
        .map(|status| row(status, &columns, cx).into_any_element())
        .collect();
    let empty = rows.is_empty();

    div()
        .id("column-settings")
        .size_full()
        .overflow_y_scroll()
        .child(
            v_flex()
                .max_w(px(640.))
                .px_4()
                .py_2()
                .child(div().text_lg().font_semibold().child("Columns"))
                .child(div().pb_3().text_sm().text_color(muted).child(
                    "Choose the board column for each status. A choice applies to every project \
                     that uses the name, and changes nothing on GitHub.",
                ))
                .when(empty, |this| {
                    this.child("The open projects have no statuses.")
                })
                .children(rows),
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

fn row(
    status: &StatusName,
    columns: &[SharedString],
    cx: &Context<Shell>,
) -> impl IntoElement + use<> {
    let name: SharedString = status.name.to_string().into();
    let current: SharedString = status.column.to_string().into();
    let columns = columns.to_vec();
    let shell = cx.entity().downgrade();
    let button = Button::new(SharedString::from(format!("column-for-{name}")))
        .outline()
        .w(px(200.))
        .label(current.clone())
        .dropdown_caret(true);

    h_flex()
        .py_2()
        .gap_4()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().truncate().child(name.clone()))
                .child(
                    div()
                        .text_xs()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(status.projects.join(", ")),
                ),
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
