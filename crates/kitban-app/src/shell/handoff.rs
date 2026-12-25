//! What a window shows of Claude: the routine in Settings, and a card on its
//! way there.

use std::collections::HashMap;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Div, Entity, Role, SharedString, TestSupportExt as _, Window, div, px,
    relative,
};
use kitban_core::ItemId;

use super::{Shell, ShellEvent, Source};
use crate::claude::{Handoffs, NotSent, Pasted};
use crate::controls::{main_button, other_button, panel, warning_box};
use crate::theme;

/// A card the user is about to send.
struct Draft {
    item: ItemId,
    /// What goes to Claude, once GitHub has told what the card says.
    text: Option<SharedString>,
    stage: Stage,
}

#[derive(PartialEq)]
enum Stage {
    /// GitHub is asked what the card says.
    Reading,
    /// The user reads what will go, and nothing has gone.
    Ready,
    /// Its answer is the one with this number.
    Sending(u64),
    /// Nothing went, for this reason in words for the user.
    Failed(SharedString),
    /// Whether the card went is not known, and the user was told so. Sending
    /// again may start a second run.
    Unanswered(SharedString),
}

/// A send that failed with its dialog closed.
struct Unsent {
    item: ItemId,
    message: SharedString,
    /// Whether a run may have started all the same.
    may_have_run: bool,
}

/// The fields for a routine's trigger.
struct Fields {
    url: Entity<InputState>,
    token: Entity<InputState>,
}

/// What one window knows and shows about Claude.
#[derive(Default)]
pub(super) struct ClaudeSeat {
    handoffs: Handoffs,
    /// Why the pasted trigger was not taken.
    problem: Option<SharedString>,
    /// Made when first drawn, which needs a window.
    fields: Option<Fields>,
    draft: Option<Draft>,
    /// The sends that have no answer yet, by number, each with the card and its
    /// title. Closing the dialog leaves them here.
    on_the_way: HashMap<u64, (ItemId, String)>,
    /// The number of the last send.
    sends: u64,
    /// What to tell about sends that failed with their dialog closed.
    unsent: Vec<Unsent>,
}

impl Shell {
    /// Takes over whether cards can go to Claude, and which went.
    pub(crate) fn set_handoffs(&mut self, handoffs: Handoffs, cx: &mut Context<Self>) {
        // The sample's cards are not on GitHub, so there is nothing to read.
        if self.source != Source::Sample {
            let board = handoffs.clone();
            self.board
                .update(cx, |view, cx| view.set_handoffs(board, cx));
        }
        self.claude.handoffs = handoffs;
        cx.notify();
    }

    /// Says why the trigger that was pasted here was not taken, or that it was.
    pub(crate) fn set_claude_problem(
        &mut self,
        problem: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.claude.problem = problem;
        cx.notify();
    }

    /// Opens a card for sending and asks for what it says.
    pub(super) fn start_draft(&mut self, item: ItemId, cx: &mut Context<Self>) {
        self.claude.draft = Some(Draft {
            item: item.clone(),
            text: None,
            stage: Stage::Reading,
        });
        cx.emit(ShellEvent::ReadCard(item));
        cx.notify();
    }

    /// Shows what would go to Claude for the card that is open, or why that is
    /// not known.
    pub(crate) fn show_draft(
        &mut self,
        item: &ItemId,
        text: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.draft_reading(item) else {
            return;
        };
        match text {
            Ok(text) => {
                draft.text = Some(text.into());
                draft.stage = Stage::Ready;
            }
            Err(why) => draft.stage = Stage::Failed(why.into()),
        }
        cx.notify();
    }

    /// Closes the card that was sent, or says why it was not: in its dialog if
    /// that still waits for this answer, and over the window if not.
    pub(crate) fn finish_draft(
        &mut self,
        send: u64,
        sent: Result<(), NotSent>,
        cx: &mut Context<Self>,
    ) {
        let Some((item, title)) = self.claude.on_the_way.remove(&send) else {
            return;
        };
        let waiting = self
            .claude
            .draft
            .as_mut()
            .filter(|draft| draft.stage == Stage::Sending(send));
        match (sent, waiting) {
            (Ok(()), waiting) => {
                if waiting.is_some() {
                    self.claude.draft = None;
                }
                // What was refused has gone now. A send without an answer may
                // have started a run too, so that warning stays.
                self.claude
                    .unsent
                    .retain(|unsent| unsent.item != item || unsent.may_have_run);
            }
            (Err(not_sent), Some(draft)) => {
                draft.stage = if not_sent.may_have_run {
                    Stage::Unanswered(not_sent.why.into())
                } else {
                    Stage::Failed(not_sent.why.into())
                };
            }
            (Err(not_sent), None) => {
                let what = if not_sent.may_have_run {
                    "may have reached Claude"
                } else {
                    "was not sent to Claude"
                };
                let message = format!("\u{201c}{title}\u{201d} {what}. {}", not_sent.why);
                self.claude.unsent.push(Unsent {
                    item,
                    message: message.into(),
                    may_have_run: not_sent.may_have_run,
                });
            }
        }
        cx.notify();
    }

    /// The open card, if it is `item` and GitHub has yet to say what it says.
    /// The user may have closed it or opened another since.
    fn draft_reading(&mut self, item: &ItemId) -> Option<&mut Draft> {
        let draft = self.claude.draft.as_mut()?;
        (draft.item == *item && draft.stage == Stage::Reading).then_some(draft)
    }

    /// The sends that failed with their dialog closed, until the user has seen
    /// them.
    pub(super) fn render_unsent(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let messages: Vec<SharedString> = self
            .claude
            .unsent
            .iter()
            .map(|unsent| unsent.message.clone())
            .collect();
        (!messages.is_empty()).then(|| {
            warning_box()
                .id("claude-unsent")
                .role(Role::Alert)
                .aria_label(messages.join("\n"))
                .test_support()
                .flex_none()
                .mx_5()
                .mt_3()
                .child(v_flex().flex_1().min_w_0().gap_1().children(messages))
                .child(
                    Button::new("claude-unsent-dismiss")
                        .ghost()
                        .small()
                        .text_color(theme::TEXT)
                        .label("Dismiss")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.claude.unsent.clear();
                            cx.notify();
                        })),
                )
        })
    }

    fn send_draft(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.claude.draft else {
            return;
        };
        let Some(text) = draft.text.clone() else {
            return;
        };
        if matches!(draft.stage, Stage::Reading | Stage::Sending(_)) {
            return;
        }
        self.claude.sends += 1;
        let send = self.claude.sends;
        draft.stage = Stage::Sending(send);
        let item = draft.item.clone();
        // Kept now, because the card may be gone by the time the answer comes.
        let projects = &self.board.read(cx).workspace().projects;
        let title = projects
            .iter()
            .flat_map(|project| &project.items)
            .find(|card| card.id == item)
            .map(|card| card.title.clone())
            // What goes to Claude starts with the title.
            .unwrap_or_else(|| text.lines().next().unwrap_or_default().into());
        self.claude.on_the_way.insert(send, (item.clone(), title));
        cx.emit(ShellEvent::SendCard(item, text.to_string(), send));
        cx.notify();
    }

    /// Closes the open card. What is already on its way still arrives.
    fn close_draft(&mut self, cx: &mut Context<Self>) {
        self.claude.draft = None;
        cx.notify();
    }

    fn connect_claude(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = &self.claude.fields else {
            return;
        };
        if self.claude.handoffs.storing {
            return;
        }
        let pasted = Pasted {
            url: fields.url.read(cx).value().to_string(),
            token: fields.token.read(cx).value().to_string(),
        };
        cx.emit(ShellEvent::ConnectClaude(pasted));
    }

    /// The fields, emptied once a trigger was taken so that the token is kept
    /// in one place only.
    fn claude_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Fields {
        let connected = self.claude.handoffs.routine.is_some();
        let fields = self.claude.fields.get_or_insert_with(|| Fields {
            url: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("https://api.anthropic.com/v1/claude_code/routines/…/fire")
            }),
            token: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("sk-ant-oat01-…")
                    .masked(true)
            }),
        });
        if connected {
            for field in [&fields.url, &fields.token] {
                if !field.read(cx).value().is_empty() {
                    field.update(cx, |field, cx| field.set_value("", window, cx));
                }
            }
        }
        fields
    }

    /// The part of the settings about Claude.
    pub(crate) fn render_claude_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fields = self.claude_fields(window, cx);
        let (url, token) = (fields.url.clone(), fields.token.clone());
        let storing = self.claude.handoffs.storing;
        let store_problem = self.claude.handoffs.store_problem.clone().map(|problem| {
            let problem = SharedString::from(problem);
            warning_box()
                .id("claude-store-problem")
                .role(Role::Alert)
                .aria_label(problem.clone())
                .test_support()
                .child(div().flex_1().min_w_0().child(problem))
        });
        if let Some(routine) = &self.claude.handoffs.routine {
            let connected = panel()
                .id("claude-connected")
                .test_support()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .px_4()
                .py_3()
                .child(
                    v_flex()
                        .min_w_0()
                        .gap_1()
                        .child(div().font_medium().child("Cards go to your routine"))
                        .child(
                            div()
                                .truncate()
                                .font_family(theme::MONO)
                                .text_color(theme::TEXT_MUTED)
                                .child(routine.clone()),
                        ),
                )
                .child(
                    other_button("claude-remove")
                        .h(px(36.))
                        .label("Remove")
                        .loading(storing)
                        .disabled(storing)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if !this.claude.handoffs.storing {
                                cx.emit(ShellEvent::DisconnectClaude);
                            }
                        })),
                );
            return v_flex()
                .gap_3()
                .child(connected)
                .children(store_problem)
                .into_any_element();
        }
        let field = |id: &'static str, name: &'static str, input: Input| {
            v_flex()
                .gap_1()
                .child(div().font_medium().child(name))
                .child(
                    div().id(id).test_support().child(
                        input
                            .aria_label(name)
                            .bg(theme::BACKGROUND)
                            .border_color(theme::LINE_STRONG),
                    ),
                )
        };
        let problem = self.claude.problem.clone().map(|problem| {
            warning_box()
                .id("claude-settings-problem")
                .role(Role::Alert)
                .aria_label(problem.clone())
                .test_support()
                .child(div().flex_1().min_w_0().child(problem))
        });
        panel()
            .gap_4()
            .p_4()
            .child(field("claude-url", "Trigger URL", Input::new(&url)))
            .child(field(
                "claude-token",
                "Token",
                Input::new(&token).mask_toggle(),
            ))
            .children(problem)
            .children(store_problem)
            .child(
                h_flex().child(
                    main_button("claude-connect")
                        .h(px(36.))
                        .label("Save")
                        .loading(storing)
                        .disabled(storing)
                        .on_click(cx.listener(|this, _, _, cx| this.connect_claude(cx))),
                ),
            )
            .into_any_element()
    }

    /// The card that is open for sending, over everything else in the window.
    pub(super) fn render_draft(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let draft = self.claude.draft.as_ref()?;
        let routine = self.claude.handoffs.routine.clone().unwrap_or_default();
        let about = match draft.stage {
            Stage::Reading => "Getting the card from GitHub…".to_string(),
            _ => format!(
                "This starts a run of your routine {routine} with the text below. Nothing \
                 comes back to Kitban."
            ),
        };
        let text = draft.text.clone().map(|text| {
            div()
                .id("claude-draft-text")
                .role(Role::Document)
                .aria_label(text.clone())
                .test_support()
                .min_h_0()
                .max_h(px(320.))
                .overflow_y_scroll()
                .px_3()
                .py_2()
                .rounded(px(8.))
                .border_1()
                .border_color(theme::LINE)
                .bg(theme::BACKGROUND)
                .text_color(theme::TEXT_SOFT)
                .child(text)
        });
        let problem = match &draft.stage {
            Stage::Failed(why) | Stage::Unanswered(why) => Some(
                warning_box()
                    .id("claude-problem")
                    .role(Role::Alert)
                    .aria_label(why.clone())
                    .test_support()
                    .flex_none()
                    .child(div().flex_1().min_w_0().child(why.clone())),
            ),
            _ => None,
        };
        let sending = matches!(draft.stage, Stage::Sending(_));
        let send = draft.text.is_some().then(|| {
            // Its own button after an answer that never came, so that the press
            // that may start a second run is not the one for a plain retry.
            let (id, label) = match draft.stage {
                Stage::Failed(_) => ("claude-send", "Try again"),
                Stage::Unanswered(_) => ("claude-send-again", "Send a second time"),
                _ => ("claude-send", "Send"),
            };
            main_button(id)
                .h(px(36.))
                .label(label)
                .loading(sending)
                .disabled(sending)
                .on_click(cx.listener(|this, _, _, cx| this.send_draft(cx)))
        });
        let close = other_button("claude-cancel")
            .h(px(36.))
            .label(if sending { "Close" } else { "Cancel" })
            .on_click(cx.listener(|this, _, _, cx| this.close_draft(cx)));
        Some(
            scrim().id("claude-draft").test_support().child(
                panel()
                    .w(px(560.))
                    .max_w(relative(0.9))
                    .max_h(relative(0.9))
                    .gap_3()
                    .p_5()
                    .bg(theme::ELEVATED)
                    .border_color(theme::LINE_STRONG)
                    .shadow_lg()
                    .text_sm()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_semibold()
                            .child("Send to Claude"),
                    )
                    .child(div().text_color(theme::TEXT_MUTED).child(about))
                    .children(text)
                    .children(problem)
                    .child(
                        h_flex()
                            .flex_none()
                            .justify_end()
                            .gap_2()
                            .pt_1()
                            .child(close)
                            .children(send),
                    ),
            ),
        )
    }
}

/// Covers the window, so that nothing behind it takes a click.
fn scrim() -> Div {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::rgba(0x000000b3))
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::board_view::BoardView;

    #[gpui_kit::test]
    fn the_answer_to_one_send_leaves_the_dialog_of_another_alone(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let today = jiff::civil::date(2027, 3, 10);
        let board = cx.new(|_| BoardView::new(Default::default()));
        let shell = cx.new(|cx| Shell::new(board, Source::Sample, today, cx));
        let item = ItemId("a".into());
        shell.update(cx, |this, cx| {
            let send = |this: &mut Shell, cx: &mut Context<Shell>| {
                this.start_draft(item.clone(), cx);
                this.show_draft(&item, Ok("Fix it\n\nDetails.".into()), cx);
                this.send_draft(cx);
            };
            send(this, cx);
            this.close_draft(cx);
            send(this, cx);

            // The first send gets no answer while the second is on its way.
            let lost = NotSent {
                why: "No answer came.".into(),
                may_have_run: true,
            };
            this.finish_draft(1, Err(lost), cx);
            let draft = this.claude.draft.as_ref().unwrap();
            assert!(draft.stage == Stage::Sending(2), "still waiting");
            let warning = "\u{201c}Fix it\u{201d} may have reached Claude. No answer came.";
            assert_eq!(this.claude.unsent[0].message, warning);

            // The second going does not undo that the first may have gone too.
            this.finish_draft(2, Ok(()), cx);
            assert!(this.claude.draft.is_none());
            assert_eq!(this.claude.unsent.len(), 1);

            // A refusal is out of date once the card has gone.
            send(this, cx);
            this.close_draft(cx);
            this.finish_draft(3, Err(NotSent::refused("Refused.")), cx);
            assert_eq!(this.claude.unsent.len(), 2);
            send(this, cx);
            this.finish_draft(4, Ok(()), cx);
            assert_eq!(this.claude.unsent.len(), 1);
            assert_eq!(this.claude.unsent[0].message, warning);
        });
    }
}
