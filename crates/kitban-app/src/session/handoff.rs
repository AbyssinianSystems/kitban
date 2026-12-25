//! Sends cards to Claude for every window, and keeps the routine they go to.

use std::collections::HashMap;

use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity};
use kitban_core::ItemId;
use kitban_github::Error;

use super::{Session, sign_in_again};
use crate::claude::{self, Claude, Handoffs, NotSent, Pasted, Routine};
use crate::shell::Shell;

/// Where the routine's trigger is kept in the system's credential store: its
/// URL as the name and its token as the secret. Apart from the sign-in, so
/// that signing out of GitHub leaves it alone.
const CREDENTIAL: &str = "https://github.com/AbyssinianSystems/kitban#claude";

#[derive(Default)]
pub(super) struct Handoff {
    claude: Claude,
    /// The routine cards go to, if the user set one up.
    routine: Option<Routine>,
    /// Whether the user set up or removed a routine since Kitban opened, which
    /// the one kept from before must not undo.
    changed: bool,
    /// The cards sent since Kitban opened, each with the page of its run where
    /// Claude named one. Not kept for the next launch.
    sent: HashMap<ItemId, Option<String>>,
}

impl Session {
    /// Calls routines somewhere else, which tests use for a stand-in.
    pub fn use_claude(&mut self, claude: Claude) {
        self.handoff.claude = claude;
    }

    /// What every window shows about sending cards.
    pub(super) fn handoffs(&self) -> Handoffs {
        Handoffs {
            routine: self
                .handoff
                .routine
                .as_ref()
                .map(|routine| routine.id().into()),
            sent: self.handoff.sent.clone(),
        }
    }

    fn show_handoffs(&self, cx: &mut Context<Self>) {
        let handoffs = self.handoffs();
        for shell in self.shells() {
            let handoffs = handoffs.clone();
            shell.update(cx, |shell, cx| shell.set_handoffs(handoffs, cx));
        }
    }

    /// Picks up the routine from the last run, if there is one.
    pub(super) fn restore_routine(&mut self, cx: &mut Context<Self>) {
        let stored = cx.read_credentials(CREDENTIAL);
        cx.spawn(async move |this, cx| {
            // A missing or locked credential store means pasting it again.
            let Ok(Some((url, token))) = stored.await else {
                return;
            };
            let Ok(token) = String::from_utf8(token) else {
                return;
            };
            this.update(cx, |this, cx| {
                if this.handoff.changed {
                    return;
                }
                // Checked again, because other programs can write there.
                if let Ok(routine) = this.handoff.claude.routine(&url, &token) {
                    this.handoff.routine = Some(routine);
                    this.show_handoffs(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Takes the trigger the user pasted in `shell`, or says there what is
    /// wrong with it.
    pub(super) fn connect_claude(
        &mut self,
        pasted: &Pasted,
        shell: &Entity<Shell>,
        cx: &mut Context<Self>,
    ) {
        let problem = match self.handoff.claude.routine(&pasted.url, &pasted.token) {
            Ok(routine) => {
                // Without a credential store the routine lasts until Kitban closes.
                cx.write_credentials(CREDENTIAL, routine.url(), routine.token().as_bytes())
                    .detach_and_log_err(cx);
                self.handoff.routine = Some(routine);
                self.handoff.changed = true;
                self.show_handoffs(cx);
                None
            }
            Err(problem) => Some(problem.into()),
        };
        shell.update(cx, |shell, cx| shell.set_claude_problem(problem, cx));
    }

    pub(super) fn disconnect_claude(&mut self, cx: &mut Context<Self>) {
        cx.delete_credentials(CREDENTIAL).detach_and_log_err(cx);
        self.handoff.routine = None;
        self.handoff.changed = true;
        self.show_handoffs(cx);
    }

    /// Asks GitHub what a card says now, and shows in `shell` what would go to
    /// Claude. Nothing is sent.
    pub(super) fn read_card(
        &mut self,
        item: ItemId,
        shell: &Entity<Shell>,
        cx: &mut Context<Self>,
    ) {
        let id = item.clone();
        let call = self.call(move |github, token| github.item_text(token, &id), cx);
        let Some(call) = call else {
            let text = Err("Sign in to GitHub again to send this card.".to_string());
            return shell.update(cx, |shell, cx| shell.show_draft(&item, text, cx));
        };
        let shell = shell.downgrade();
        cx.spawn(async move |this, cx| {
            let text = match call.await {
                Ok(Some(card)) => Ok(claude::text(&card.title, card.link.as_deref(), &card.body)),
                Ok(None) => Err("GitHub no longer shows this card to you.".to_string()),
                Err(error @ Error::Unauthorized) => {
                    this.update(cx, |this, cx| {
                        this.end_sign_in(Some(sign_in_again(&error)), cx);
                    })
                    .ok();
                    return;
                }
                Err(error) => Err(format!("The card did not load from GitHub: {error}")),
            };
            shell
                .update(cx, |shell, cx| shell.show_draft(&item, text, cx))
                .ok();
        })
        .detach();
    }

    /// Sends `text` for a card to the routine, once. Marks the card in every
    /// window if it went, and says in `shell` why if it did not.
    pub(super) fn send_card(
        &mut self,
        item: ItemId,
        text: String,
        shell: &Entity<Shell>,
        cx: &mut Context<Self>,
    ) {
        let Some(routine) = self.handoff.routine.clone() else {
            let sent = Err(NotSent::refused("Set up a routine in Settings first."));
            return shell.update(cx, |shell, cx| shell.finish_draft(&item, sent, cx));
        };
        let claude = self.handoff.claude.clone();
        let send = cx.background_spawn(async move { claude.send(&routine, &text) });
        let shell = shell.downgrade();
        cx.spawn(async move |this, cx| {
            let sent = send.await;
            this.update(cx, |this, cx| {
                if let Ok(sent) = &sent {
                    this.handoff.sent.insert(item.clone(), sent.session.clone());
                    this.show_handoffs(cx);
                }
            })
            .ok();
            shell
                .update(cx, |shell, cx| {
                    shell.finish_draft(&item, sent.map(drop), cx);
                })
                .ok();
        })
        .detach();
    }
}
