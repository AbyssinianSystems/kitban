use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AsyncApp, ClipboardItem, Context, Entity, SharedString, Subscription, Task,
    WeakEntity, Window, div, px,
};
use jiff::{Timestamp, civil::Date};
use kitban_core::{ProjectId, Workspace};
use kitban_github::{Access, DeviceCode, Error, GitHub, LoadedProject, Poll, ProjectList, Token};

use crate::board_view::BoardView;
use crate::sample::sample_workspace;
use crate::shell::{Shell, ShellEvent, Source};

/// Where the sign-in is kept in the system's credential store. Not GitHub's own
/// address, so it cannot collide with what Git or other tools store.
const CREDENTIAL: &str = "https://github.com/AbyssinianSystems/kitban";

/// The window's content, from sign-in to open projects.
pub struct Session {
    github: GitHub,
    today: Date,
    token: Option<Token>,
    stage: Stage,
    /// The projects to open again on refresh.
    chosen: Vec<ProjectId>,
    /// The work in progress. Replacing it cancels what ran before.
    task: Task<()>,
}

enum Stage {
    Working(&'static str),
    SignedOut(Option<SharedString>),
    Approving(DeviceCode, Access),
    Choosing(ProjectList),
    Open {
        shell: Entity<Shell>,
        _events: Subscription,
    },
    Failed(SharedString),
}

impl Session {
    pub fn new(github: GitHub, today: Date, cx: &mut Context<Self>) -> Self {
        let mut session = Self {
            github,
            today,
            token: None,
            stage: Stage::Working("Checking your sign-in"),
            chosen: vec![],
            task: Task::ready(()),
        };
        session.restore(cx);
        session
    }

    /// Picks up the sign-in from the last run, if there is one.
    fn restore(&mut self, cx: &mut Context<Self>) {
        let stored = cx.read_credentials(CREDENTIAL);
        self.task = cx.spawn(async move |this, cx| {
            // A missing or locked credential store means signing in again.
            let token = stored
                .await
                .ok()
                .flatten()
                .and_then(|(_, secret)| serde_json::from_slice(&secret).ok());
            this.update(cx, |this, cx| match token {
                Some(token) => {
                    this.token = Some(token);
                    this.list_projects(cx);
                }
                None => this.show(Stage::SignedOut(None), cx),
            })
            .ok();
        });
    }

    fn show(&mut self, stage: Stage, cx: &mut Context<Self>) {
        self.stage = stage;
        cx.notify();
    }

    fn sign_in(&mut self, access: Access, cx: &mut Context<Self>) {
        self.show(Stage::Working("Asking GitHub for a code"), cx);
        let github = self.github.clone();
        self.task = cx.spawn(async move |this, cx| {
            let result = approve(&this, github, access, cx).await;
            this.update(cx, |this, cx| match result {
                Ok(token) => {
                    this.keep(token, cx);
                    if this.chosen.is_empty() {
                        this.list_projects(cx);
                    } else {
                        this.open_projects(cx);
                    }
                }
                Err(error) => this.show(Stage::SignedOut(Some(error.to_string().into())), cx),
            })
            .ok();
        });
    }

    /// Remembers a token, for this run and the next.
    fn keep(&mut self, token: Token, cx: &mut Context<Self>) {
        if let Ok(secret) = serde_json::to_vec(&token) {
            // Without a credential store the sign-in lasts until Kitban closes.
            cx.write_credentials(CREDENTIAL, "kitban", &secret)
                .detach_and_log_err(cx);
        }
        self.token = Some(token);
    }

    fn sign_out(&mut self, reason: Option<SharedString>, cx: &mut Context<Self>) {
        cx.delete_credentials(CREDENTIAL).detach_and_log_err(cx);
        self.token = None;
        self.chosen.clear();
        self.task = Task::ready(());
        self.show(Stage::SignedOut(reason), cx);
    }

    fn list_projects(&mut self, cx: &mut Context<Self>) {
        self.show(Stage::Working("Finding your projects"), cx);
        self.request(
            |github, token| github.list_projects(token),
            |this, list: ProjectList, cx| {
                // A project closed since would otherwise stay chosen but unseen.
                this.chosen
                    .retain(|id| list.projects.iter().any(|project| project.id == *id));
                this.show(Stage::Choosing(list), cx);
            },
            cx,
        );
    }

    fn open_projects(&mut self, cx: &mut Context<Self>) {
        self.show(Stage::Working("Loading your projects"), cx);
        let chosen = self.chosen.clone();
        self.request(
            move |github, token| {
                chosen
                    .iter()
                    .map(|id| github.load_project(token, id))
                    .collect::<Result<Vec<_>, _>>()
            },
            |this, loaded: Vec<LoadedProject>, cx| {
                let hidden_items = loaded.iter().map(|project| project.hidden_items).sum();
                let projects = loaded.into_iter().map(|loaded| loaded.project).collect();
                let source = Source::GitHub {
                    hidden_items,
                    sees_private_items: this.token.as_ref().is_some_and(Token::sees_private_items),
                };
                this.open(Workspace { projects }, source, cx);
            },
            cx,
        );
    }

    fn open(&mut self, workspace: Workspace, source: Source, cx: &mut Context<Self>) {
        let today = self.today;
        let board = cx.new(|_| BoardView::new(workspace, source == Source::Sample));
        let shell = cx.new(|_| Shell::new(board, source, today));
        let events = cx.subscribe(&shell, |this, _, event, cx| match event {
            ShellEvent::ChooseProjects if this.token.is_none() => {
                this.show(Stage::SignedOut(None), cx);
            }
            ShellEvent::ChooseProjects => this.list_projects(cx),
            ShellEvent::Refresh => this.open_projects(cx),
            ShellEvent::ShowPrivateItems => this.sign_in(Access::PrivateItems, cx),
        });
        self.show(
            Stage::Open {
                shell,
                _events: events,
            },
            cx,
        );
    }

    /// Runs a blocking GitHub call off the UI thread, with a fresh token.
    fn request<T: Send + 'static>(
        &mut self,
        call: impl FnOnce(&GitHub, &Token) -> Result<T, Error> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(token) = self.token.clone() else {
            return self.show(Stage::SignedOut(None), cx);
        };
        let github = self.github.clone();
        let work = cx.background_spawn(async move {
            if !token.needs_refresh(Timestamp::now()) {
                return (None, call(&github, &token));
            }
            match github.refresh(&token) {
                Ok(token) => {
                    let result = call(&github, &token);
                    (Some(token), result)
                }
                Err(error) => (None, Err(error)),
            }
        });
        self.task = cx.spawn(async move |this, cx| {
            let (refreshed, result) = work.await;
            this.update(cx, |this, cx| {
                // Keep it even if the call failed: the old one no longer works.
                if let Some(token) = refreshed {
                    this.keep(token, cx);
                }
                match result {
                    Ok(value) => done(this, value, cx),
                    Err(error @ Error::Unauthorized) => {
                        this.sign_out(Some(format!("{error}. Sign in again.").into()), cx);
                    }
                    Err(error) => this.show(Stage::Failed(error.to_string().into()), cx),
                }
            })
            .ok();
        });
    }

    fn toggle(&mut self, id: &ProjectId, cx: &mut Context<Self>) {
        match self.chosen.iter().position(|chosen| chosen == id) {
            Some(index) => {
                self.chosen.remove(index);
            }
            None => self.chosen.push(id.clone()),
        }
        cx.notify();
    }

    fn render_signed_out(&self, error: Option<&SharedString>, cx: &Context<Self>) -> AnyElement {
        panel("Kitban")
            .child("See your GitHub projects on one board and one timeline.")
            .children(error.map(|error| div().text_color(cx.theme().danger).child(error.clone())))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("sign-in")
                            .primary()
                            .label("Sign in with GitHub")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sign_in(Access::Boards, cx);
                            })),
                    )
                    .child(
                        Button::new("sample")
                            .ghost()
                            .label("Look around with sample data")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open(sample_workspace(this.today), Source::Sample, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_approving(
        &self,
        code: &DeviceCode,
        access: Access,
        cx: &Context<Self>,
    ) -> AnyElement {
        let user_code = code.user_code.clone();
        let address = code.verification_uri.clone();
        panel("Enter this code on GitHub")
            .child(
                div()
                    .text_2xl()
                    .font_semibold()
                    .child(code.user_code.clone()),
            )
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("Kitban continues once you approve it at {address}")),
            )
            .when(access == Access::PrivateItems, |this| {
                this.child(
                    "GitHub has no read-only option for private repositories, so it will ask you \
                     to grant full access to them. Kitban only reads.",
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("open-github")
                            .primary()
                            .label("Copy code and open GitHub")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(user_code.clone()));
                                cx.open_url(&address);
                            }),
                    )
                    .child(
                        Button::new("cancel")
                            .ghost()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.task = Task::ready(());
                                // Asking for private items keeps the earlier sign-in.
                                if this.token.is_some() {
                                    this.open_projects(cx);
                                } else {
                                    this.show(Stage::SignedOut(None), cx);
                                }
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_choosing(&self, list: &ProjectList, cx: &Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let rows = list.projects.iter().map(|project| {
            let id = project.id.clone();
            h_flex()
                .gap_2()
                .child(
                    Checkbox::new(SharedString::from(format!("project-{}", id.0)))
                        .label(project.title.clone())
                        .checked(self.chosen.contains(&id))
                        .on_change(cx.listener(move |this, _, _, cx| this.toggle(&id, cx))),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(project.owner.clone()),
                )
        });
        panel("Choose projects")
            .child(
                v_flex()
                    .id("project-list")
                    .max_h(px(360.))
                    .gap_2()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .when(list.projects.is_empty(), |this| {
                this.child("GitHub shows no open projects for this sign-in.")
            })
            .children(list.warnings.iter().map(|warning| {
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(warning.clone())
            }))
            .child(div().text_sm().text_color(muted).child(
                "Is an organization missing? One of its owners may need to approve Kitban first.",
            ))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("open-projects")
                            .primary()
                            .label("Open")
                            .disabled(self.chosen.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.open_projects(cx))),
                    )
                    .child(self.sign_out_button(&list.login, cx)),
            )
            .into_any_element()
    }

    fn render_failed(&self, message: &SharedString, cx: &Context<Self>) -> AnyElement {
        panel("That did not work")
            .child(message.clone())
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("retry")
                            .primary()
                            .label("Try again")
                            .on_click(cx.listener(|this, _, _, cx| this.list_projects(cx))),
                    )
                    .child(self.sign_out_button("GitHub", cx)),
            )
            .into_any_element()
    }

    fn sign_out_button(&self, account: &str, cx: &Context<Self>) -> Button {
        Button::new("sign-out")
            .ghost()
            .label(format!("Sign out of {account}"))
            .on_click(cx.listener(|this, _, _, cx| this.sign_out(None, cx)))
    }
}

/// Shows a code and waits until the user approves or refuses it.
async fn approve(
    this: &WeakEntity<Session>,
    github: GitHub,
    access: Access,
    cx: &mut AsyncApp,
) -> Result<Token, Error> {
    let start = github.clone();
    let mut code = cx
        .background_spawn(async move { start.start_sign_in(access) })
        .await?;
    this.update(cx, |this, cx| {
        this.show(Stage::Approving(code.clone(), access), cx)
    })
    .ok();
    loop {
        let wait: Duration = code.interval();
        cx.background_executor().timer(wait).await;
        let github = github.clone();
        let (next, result) = cx
            .background_spawn(async move {
                let result = github.poll_sign_in(&mut code);
                (code, result)
            })
            .await;
        code = next;
        match result {
            Ok(Poll::Pending) | Err(Error::Network(_)) => {}
            Ok(Poll::Approved(token)) => return Ok(token),
            Err(error) => return Err(error),
        }
    }
}

fn panel(title: &'static str) -> gpui_kit::Div {
    v_flex()
        .w(px(480.))
        .gap_4()
        .child(div().text_lg().font_semibold().child(title))
}

impl Render for Session {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.stage {
            Stage::Open { shell, .. } => return shell.clone().into_any_element(),
            Stage::Working(what) => div().child(format!("{what}…")).into_any_element(),
            Stage::SignedOut(error) => self.render_signed_out(error.as_ref(), cx),
            Stage::Approving(code, access) => self.render_approving(code, *access, cx),
            Stage::Choosing(list) => self.render_choosing(list, cx),
            Stage::Failed(message) => self.render_failed(message, cx),
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(content)
            .into_any_element()
    }
}
