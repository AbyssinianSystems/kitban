//! Sends cards to Claude for every window, and keeps the routine they go to.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Task};
use kitban_core::ItemId;
use kitban_github::Error;

use super::{Session, sign_in_again};
use crate::claude::{self, Claude, Handoffs, NotSent, Pasted, Routine};
use crate::routine_store::{CREDENTIAL, RoutineStore, SystemStore};
use crate::shell::Shell;

pub(super) struct Handoff {
    claude: Claude,
    /// The routine cards go to, if the user set one up.
    routine: Option<Routine>,
    /// Whether the user set up or removed a routine since Kitban opened, which
    /// the one kept from before must not undo.
    changed: bool,
    /// Where the routine is kept for the next launch.
    store: Rc<dyn RoutineStore>,
    /// The newest save or removal the store was asked for. It waits for the
    /// one before, so that two never reach the store at once or out of order.
    storing: Option<Task<()>>,
    /// How many of them the store has yet to answer.
    unanswered: usize,
    /// Why the store does not have what the user last asked for.
    store_problem: Option<String>,
    /// The cards sent since Kitban opened, each with the page of its run where
    /// Claude named one. Not kept for the next launch.
    sent: HashMap<ItemId, Option<String>>,
    /// The cards with a send that has no answer yet, from any window.
    on_the_way: HashSet<ItemId>,
    /// The cards whose send may have started a run without an answer, each
    /// with what the user was told, until a later send of the card goes.
    may_have_run: HashMap<ItemId, String>,
}

impl Default for Handoff {
    fn default() -> Self {
        Self {
            claude: Claude::default(),
            routine: None,
            changed: false,
            store: Rc::new(SystemStore),
            storing: None,
            unanswered: 0,
            store_problem: None,
            sent: HashMap::new(),
            on_the_way: HashSet::new(),
            may_have_run: HashMap::new(),
        }
    }
}

/// What the user asked the store for.
enum Change {
    Keep(Routine),
    Remove,
}

impl Session {
    /// Calls routines somewhere else, which tests use for a stand-in.
    pub fn use_claude(&mut self, claude: Claude) {
        self.handoff.claude = claude;
    }

    /// Keeps the routine somewhere else, which tests use for a stand-in.
    pub fn use_routine_store(&mut self, store: Rc<dyn RoutineStore>) {
        self.handoff.store = store;
    }

    /// What every window shows about sending cards.
    pub(super) fn handoffs(&self) -> Handoffs {
        Handoffs {
            routine: self
                .handoff
                .routine
                .as_ref()
                .map(|routine| routine.id().into()),
            storing: self.handoff.unanswered > 0,
            store_problem: self.handoff.store_problem.clone(),
            sent: self.handoff.sent.clone(),
            on_the_way: self.handoff.on_the_way.clone(),
            unanswered: self.handoff.may_have_run.clone(),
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
    /// wrong with it. Cards go to it once the store has answered.
    pub(super) fn connect_claude(
        &mut self,
        pasted: &Pasted,
        shell: &Entity<Shell>,
        cx: &mut Context<Self>,
    ) {
        let problem = match self.handoff.claude.routine(&pasted.url, &pasted.token) {
            Ok(routine) => {
                self.store_in_turn(Change::Keep(routine), cx);
                None
            }
            Err(problem) => Some(problem.into()),
        };
        shell.update(cx, |shell, cx| shell.set_claude_problem(problem, cx));
    }

    /// Forgets the routine, once the store has.
    pub(super) fn disconnect_claude(&mut self, cx: &mut Context<Self>) {
        self.store_in_turn(Change::Remove, cx);
    }

    /// Asks the store for `change` after everything it was asked before, and
    /// shows the outcome only once it has answered.
    fn store_in_turn(&mut self, change: Change, cx: &mut Context<Self>) {
        self.handoff.changed = true;
        self.handoff.unanswered += 1;
        self.show_handoffs(cx);
        let before = self.handoff.storing.take();
        self.handoff.storing = Some(cx.spawn(async move |this, cx| {
            if let Some(before) = before {
                before.await;
            }
            let asked = this.update(cx, |this, cx| {
                let store = this.handoff.store.clone();
                match &change {
                    Change::Keep(routine) => {
                        store.write(routine.url(), routine.token().as_bytes(), cx)
                    }
                    Change::Remove => store.delete(cx),
                }
            });
            let Ok(asked) = asked else {
                return;
            };
            let answer = asked.await;
            this.update(cx, |this, cx| this.finish_storing(change, answer, cx))
                .ok();
        }));
    }

    fn finish_storing(
        &mut self,
        change: Change,
        answer: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.handoff.unanswered -= 1;
        self.handoff.store_problem = match (change, answer) {
            (Change::Keep(routine), answer) => {
                // Without a credential store the routine still works for now.
                self.handoff.routine = Some(routine);
                answer.err().map(|why| {
                    format!(
                        "This routine was not saved in your system's credential store, so it \
                        lasts only until Kitban closes: {why}"
                    )
                })
            }
            (Change::Remove, Ok(())) => {
                self.handoff.routine = None;
                None
            }
            // What is still stored comes back at the next launch, so it is
            // not shown as gone.
            (Change::Remove, Err(why)) => Some(if self.handoff.routine.is_some() {
                format!(
                    "The routine was not removed from your system's credential store, so \
                    cards still go to it: {why}"
                )
            } else {
                format!(
                    "The routine was not removed from your system's credential store, so it \
                    may be back when Kitban opens again: {why}"
                )
            }),
        };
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

    /// Sends `text` for a card to the routine, once, unless a send of that card
    /// from any window still waits for its answer. Marks the card in every
    /// window if it went, and says in `shell` why if it did not.
    pub(super) fn send_card(
        &mut self,
        item: ItemId,
        text: String,
        send: u64,
        shell: &Entity<Shell>,
        cx: &mut Context<Self>,
    ) {
        let Some(routine) = self.handoff.routine.clone() else {
            let sent = Err(NotSent::refused("Set up a routine in Settings first."));
            return shell.update(cx, |shell, cx| shell.finish_draft(send, sent, cx));
        };
        if !self.handoff.on_the_way.insert(item.clone()) {
            let sent = Err(NotSent::refused(
                "This card is already on its way to Claude.",
            ));
            return shell.update(cx, |shell, cx| shell.finish_draft(send, sent, cx));
        }
        self.show_handoffs(cx);
        let claude = self.handoff.claude.clone();
        let call = cx.background_spawn(async move { claude.send(&routine, &text) });
        let shell = shell.downgrade();
        cx.spawn(async move |this, cx| {
            let sent = call.await;
            this.update(cx, |this, cx| this.take_answer(&item, &sent, cx))
                .ok();
            shell
                .update(cx, |shell, cx| {
                    shell.finish_draft(send, sent.map(drop), cx);
                })
                .ok();
        })
        .detach();
    }

    /// Notes for every window what became of the send of a card.
    fn take_answer(
        &mut self,
        item: &ItemId,
        sent: &Result<claude::Sent, NotSent>,
        cx: &mut Context<Self>,
    ) {
        self.handoff.on_the_way.remove(item);
        match sent {
            Ok(sent) => {
                self.handoff.sent.insert(item.clone(), sent.session.clone());
                self.handoff.may_have_run.remove(item);
            }
            Err(not_sent) if not_sent.may_have_run => {
                let why = not_sent.why.clone();
                self.handoff.may_have_run.insert(item.clone(), why);
            }
            // A refusal started nothing, and takes back no earlier warning.
            Err(_) => {}
        }
        self.show_handoffs(cx);
        if sent.is_ok() {
            // A dialog that still offers the card would send it a second time.
            for shell in self.shells() {
                shell.update(cx, |shell, cx| shell.close_sent(item, cx));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Duration;

    use gpui_kit::{App, TestAppContext};
    use kitban_github::GitHub;

    use super::*;
    use crate::session::Files;

    /// A store that takes a second for everything, and notes when each call
    /// reaches it and when it is done.
    #[derive(Default)]
    struct Slow(Rc<RefCell<Vec<String>>>);

    impl Slow {
        fn take(&self, what: String, cx: &mut App) -> Task<Result<(), String>> {
            let calls = self.0.clone();
            calls.borrow_mut().push(format!("{what} starts"));
            let second = cx.background_executor().timer(Duration::from_secs(1));
            cx.spawn(async move |_| {
                second.await;
                calls.borrow_mut().push(format!("{what} ends"));
                Ok(())
            })
        }
    }

    impl RoutineStore for Slow {
        fn write(&self, url: &str, _token: &[u8], cx: &mut App) -> Task<Result<(), String>> {
            let id = url.trim_end_matches("/fire").rsplit('/').next().unwrap();
            self.take(format!("write {id}"), cx)
        }

        fn delete(&self, cx: &mut App) -> Task<Result<(), String>> {
            self.take("delete".into(), cx)
        }
    }

    fn session(cx: &mut TestAppContext) -> Entity<Session> {
        cx.update(gpui_kit::init);
        // Nothing listens there, and nothing here calls it.
        let github = GitHub::with_urls("client-1", "http://127.0.0.1:9", "http://127.0.0.1:9");
        let today = jiff::civil::date(2027, 3, 10);
        cx.new(|cx| Session::new(github, Files::default(), today, cx))
    }

    fn routine(id: &str) -> Change {
        let url = format!("https://api.anthropic.com/v1/claude_code/routines/{id}/fire");
        Change::Keep(Claude::default().routine(&url, "sk-ant-oat01-a").unwrap())
    }

    #[gpui_kit::test]
    fn the_store_warnings_read_as_written(cx: &mut TestAppContext) {
        session(cx).update(cx, |this, cx| {
            let mut warning = |change| {
                this.handoff.unanswered += 1;
                this.finish_storing(change, Err("Locked.".into()), cx);
                this.handoffs().store_problem.unwrap()
            };
            // With no routine set up, then with the one that was not saved.
            assert_eq!(
                warning(Change::Remove),
                "The routine was not removed from your system's credential store, so it may \
                 be back when Kitban opens again: Locked."
            );
            assert_eq!(
                warning(routine("trig_1")),
                "This routine was not saved in your system's credential store, so it lasts \
                 only until Kitban closes: Locked."
            );
            assert_eq!(
                warning(Change::Remove),
                "The routine was not removed from your system's credential store, so cards \
                 still go to it: Locked."
            );
        });
    }

    #[gpui_kit::test]
    fn a_save_and_a_removal_reach_the_store_one_after_the_other(cx: &mut TestAppContext) {
        let session = session(cx);
        let calls = Rc::new(RefCell::new(Vec::new()));
        session.update(cx, |this, cx| {
            this.use_routine_store(Rc::new(Slow(calls.clone())));
            this.store_in_turn(routine("trig_1"), cx);
            this.store_in_turn(Change::Remove, cx);
            this.store_in_turn(routine("trig_2"), cx);
            this.store_in_turn(Change::Remove, cx);
        });
        cx.run_until_parked();
        assert_eq!(*calls.borrow(), ["write trig_1 starts"]);
        session.read_with(cx, |this, _| {
            assert!(this.handoffs().storing);
            assert_eq!(this.handoffs().routine, None, "not shown before it is kept");
        });

        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(
            *calls.borrow(),
            ["write trig_1 starts", "write trig_1 ends", "delete starts"]
        );
        session.read_with(cx, |this, _| {
            assert_eq!(this.handoffs().routine.as_deref(), Some("trig_1"));
        });

        for _ in 0..3 {
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
        }
        assert_eq!(
            *calls.borrow(),
            [
                "write trig_1 starts",
                "write trig_1 ends",
                "delete starts",
                "delete ends",
                "write trig_2 starts",
                "write trig_2 ends",
                "delete starts",
                "delete ends",
            ]
        );
        session.read_with(cx, |this, _| {
            assert_eq!(
                this.handoffs(),
                Handoffs::default(),
                "the removal came last"
            );
        });
    }
}
