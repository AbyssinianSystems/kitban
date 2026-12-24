use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AsyncApp, ClipboardItem, Context, Div, Entity, SharedString, Task, WeakEntity, Window, div, px,
};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use kitban_core::{ColumnMap, Workspace};
use kitban_github::{
    Access, DeviceCode, Error, GitHub, LoadedProject, Poll, ProjectList, ProjectSummary, Token,
};

use crate::assets::{cat, sleeping_cat};
use crate::board_view::BoardView;
use crate::controls::{main_button, other_button, warning_box};
use crate::icons::IconSet;
use crate::projects_file::{OpenProjects, ProjectsFile};
use crate::sample::sample_workspace;
use crate::settings::{Settings, SettingsFile};
use crate::shell::{Progress, Shell, ShellEvent, Source};
use crate::theme;
use crate::title_bar::{lockup, title_bar};

/// Where the sign-in is kept in the system's credential store. Not GitHub's own
/// address, so it cannot collide with what Git or other tools store.
const CREDENTIAL: &str = "https://github.com/AbyssinianSystems/kitban";

/// How many projects load at the same time.
const LOADERS: usize = 6;

/// Where Kitban keeps things on this computer. What has no file lasts until
/// Kitban closes.
#[derive(Clone, Debug, Default)]
pub struct Files {
    pub settings: Option<SettingsFile>,
    pub projects: Option<ProjectsFile>,
}

impl Files {
    pub fn for_user() -> Self {
        Self {
            settings: SettingsFile::for_user(),
            projects: ProjectsFile::for_user(),
        }
    }
}

/// The window's content, from sign-in to open projects.
pub struct Session {
    github: GitHub,
    files: Files,
    columns: ColumnMap,
    /// Why the settings could not be read or kept.
    settings_error: Option<SharedString>,
    /// The settings could not be read, so the file may hold what the user set
    /// before. It needs a backup before each save until one works.
    back_up_settings: bool,
    today: Date,
    token: Option<Token>,
    stage: Stage,
    chosen: Vec<ProjectSummary>,
    /// The chosen projects that have loaded, kept on screen while they reload.
    loaded: Vec<LoadedProject>,
    /// How many projects are still loading.
    loading: usize,
    failed: Vec<SharedString>,
    /// Shows `loaded`. Kept so that a refresh stays on the same screen.
    shell: Option<Entity<Shell>>,
    /// The work in progress. Replacing it cancels what ran before.
    task: Task<()>,
    /// Loads projects alongside each other. Clearing it cancels them.
    loaders: Vec<Task<()>>,
}

enum Stage {
    Working(&'static str),
    SignedOut(Option<SharedString>),
    Approving(DeviceCode, Access),
    Choosing(ProjectList),
    Open(Entity<Shell>),
    Failed(SharedString),
}

impl Session {
    pub fn new(github: GitHub, files: Files, today: Date, cx: &mut Context<Self>) -> Self {
        let loaded = files.settings.as_ref().map(SettingsFile::load).transpose();
        let (settings, settings_error) = match loaded {
            Ok(settings) => (settings.unwrap_or_default(), None),
            Err(error) => {
                let problem = format!("Your settings could not be read: {error}");
                (Settings::default(), Some(problem.into()))
            }
        };
        let back_up_settings = settings_error.is_some();
        settings.icons.apply(cx);
        let chosen = files
            .projects
            .as_ref()
            .map_or(vec![], |file| file.load().chosen);
        let mut session = Self {
            github,
            files,
            columns: settings.columns(),
            settings_error,
            back_up_settings,
            today,
            token: None,
            stage: Stage::Working("Checking your sign-in"),
            chosen,
            loaded: vec![],
            loading: 0,
            failed: vec![],
            shell: None,
            task: Task::ready(()),
            loaders: vec![],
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
                Some(token) => this.resume(token, cx),
                None => this.show(Stage::SignedOut(None), cx),
            })
            .ok();
        });
    }

    /// Continues with the sign-in from an earlier run, starting from the
    /// projects as they were then.
    pub fn resume(&mut self, token: Token, cx: &mut Context<Self>) {
        self.token = Some(token);
        if let Some(file) = &self.files.projects {
            self.loaded = file.load().loaded;
        }
        self.open_or_choose(cx);
    }

    fn open_or_choose(&mut self, cx: &mut Context<Self>) {
        if self.chosen.is_empty() {
            self.list_projects(cx);
        } else {
            self.open_projects(cx);
        }
    }

    fn show(&mut self, stage: Stage, cx: &mut Context<Self>) {
        self.stage = stage;
        cx.notify();
    }

    fn sign_in(&mut self, access: Access, cx: &mut Context<Self>) {
        self.loaders.clear();
        self.show(Stage::Working("Asking GitHub for a code"), cx);
        let github = self.github.clone();
        self.task = cx.spawn(async move |this, cx| {
            let result = approve(&this, github, access, cx).await;
            this.update(cx, |this, cx| match result {
                Ok(token) => {
                    this.keep(token, cx);
                    this.open_or_choose(cx);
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

    /// Forgets the account and everything kept from it.
    fn sign_out(&mut self, cx: &mut Context<Self>) {
        self.chosen.clear();
        let removed = self.files.projects.as_ref().map(ProjectsFile::remove);
        let problem = removed.and_then(Result::err).map(|error| {
            format!("Your projects could not be removed from this computer: {error}").into()
        });
        self.end_sign_in(problem, cx);
    }

    /// Goes back to the sign-in screen. The chosen projects stay chosen.
    fn end_sign_in(&mut self, reason: Option<SharedString>, cx: &mut Context<Self>) {
        cx.delete_credentials(CREDENTIAL).detach_and_log_err(cx);
        self.token = None;
        self.loaded.clear();
        self.loaders.clear();
        self.shell = None;
        self.task = Task::ready(());
        self.show(Stage::SignedOut(reason), cx);
    }

    fn list_projects(&mut self, cx: &mut Context<Self>) {
        self.loaders.clear();
        self.show(Stage::Working("Finding your projects"), cx);
        self.request(
            |github, token| github.list_projects(token),
            |this, result: Result<ProjectList, Error>, cx| match result {
                Ok(list) => {
                    // A project closed since would otherwise stay chosen but
                    // unseen. Matching by id keeps one that was renamed.
                    let was_chosen = std::mem::take(&mut this.chosen);
                    this.chosen = was_chosen
                        .iter()
                        .filter_map(|chosen| {
                            list.projects.iter().find(|project| project.id == chosen.id)
                        })
                        .cloned()
                        .collect();
                    this.show(Stage::Choosing(list), cx);
                }
                Err(error) => this.show(Stage::Failed(error.to_string().into()), cx),
            },
            cx,
        );
    }

    /// Opens the chosen projects at once and fills them in as they load.
    fn open_projects(&mut self, cx: &mut Context<Self>) {
        self.loaders.clear();
        self.failed.clear();
        self.loading = self.chosen.len();
        self.loaded.retain(|loaded| {
            self.chosen
                .iter()
                .any(|chosen| chosen.id == loaded.project.id)
        });

        let shell = match &self.shell {
            Some(shell) => shell.clone(),
            None => {
                let shell = self.new_shell(
                    Workspace::default(),
                    Source::GitHub(Progress::default()),
                    cx,
                );
                self.shell.insert(shell).clone()
            }
        };
        self.show(Stage::Open(shell), cx);
        self.keep_projects();
        self.show_loaded(cx);

        // Refreshes the token once, before the loaders share it.
        self.request(
            |_, _| Ok(()),
            |this, result, cx| match result {
                Ok(()) => this.start_loaders(cx),
                Err(error) => {
                    this.loading = 0;
                    this.report(this.explain(&error, "Your projects"));
                    this.show_loaded(cx);
                }
            },
            cx,
        );
    }

    fn start_loaders(&mut self, cx: &mut Context<Self>) {
        let queue = Rc::new(RefCell::new(VecDeque::from(self.chosen.clone())));
        self.loaders = (0..LOADERS)
            .map(|_| {
                let queue = queue.clone();
                cx.spawn(async move |this, cx| {
                    loop {
                        let next = queue.borrow_mut().pop_front();
                        let Some(project) = next else { break };
                        let Ok(Some(load)) = this.update(cx, |this, cx| this.load(&project, cx))
                        else {
                            break;
                        };
                        let result = load.await;
                        this.update(cx, |this, cx| this.finish_loading(&project, result, cx))
                            .ok();
                    }
                })
            })
            .collect();
    }

    fn load(
        &self,
        project: &ProjectSummary,
        cx: &Context<Self>,
    ) -> Option<Task<Result<LoadedProject, Error>>> {
        let token = self.token.clone()?;
        let github = self.github.clone();
        let id = project.id.clone();
        Some(cx.background_spawn(async move { github.load_project(&token, &id) }))
    }

    fn finish_loading(
        &mut self,
        project: &ProjectSummary,
        result: Result<LoadedProject, Error>,
        cx: &mut Context<Self>,
    ) {
        self.loading -= 1;
        match result {
            Ok(loaded) => {
                self.loaded
                    .retain(|earlier| earlier.project.id != project.id);
                self.loaded.push(loaded);
                // In the order chosen, so arrival does not decide the layout.
                self.loaded.sort_by_key(|loaded| {
                    self.chosen
                        .iter()
                        .position(|chosen| chosen.id == loaded.project.id)
                });
            }
            Err(error @ Error::Unauthorized) => {
                return self.end_sign_in(Some(sign_in_again(&error)), cx);
            }
            Err(error) => self.report(self.explain(&error, &project.title)),
        }
        if self.loading == 0 {
            self.keep_projects();
        }
        self.show_loaded(cx);
    }

    /// Says why `what` did not load. Without a connection nothing does, so that
    /// is one message about how old the projects on screen are.
    fn explain(&self, error: &Error, what: &str) -> String {
        if !matches!(error, Error::Network(_)) {
            return format!("{what} did not load: {error}");
        }
        match self.loaded.iter().map(|loaded| loaded.loaded_at).min() {
            Some(oldest) => format!(
                "Could not reach GitHub. These projects are from {}.",
                oldest
                    .to_zoned(TimeZone::system())
                    .strftime("%b %-d, %-I:%M %p")
            ),
            None => error.to_string(),
        }
    }

    /// Adds a problem to those shown above the projects, once.
    fn report(&mut self, problem: String) {
        let problem = problem.into();
        if !self.failed.contains(&problem) {
            self.failed.push(problem);
        }
    }

    /// Keeps the open projects for the next launch.
    fn keep_projects(&mut self) {
        let Some(file) = &self.files.projects else {
            return;
        };
        let projects = OpenProjects {
            chosen: self.chosen.clone(),
            loaded: self.loaded.clone(),
        };
        if let Err(error) = file.save(&projects) {
            self.report(format!(
                "Your projects were not kept for the next launch: {error}"
            ));
        }
    }

    fn show_loaded(&self, cx: &mut Context<Self>) {
        let Some(shell) = &self.shell else { return };
        let workspace = Workspace {
            projects: self
                .loaded
                .iter()
                .map(|loaded| loaded.project.clone())
                .collect(),
            columns: self.columns.clone(),
            ..Workspace::default()
        };
        let progress = Progress {
            loading: self.loading,
            failed: self.failed.clone(),
            hidden_items: self.loaded.iter().map(|loaded| loaded.hidden_items).sum(),
            sees_private_items: self.token.as_ref().is_some_and(Token::sees_private_items),
            loaded_at: self.loaded.iter().map(|loaded| loaded.loaded_at).min(),
        };
        shell.update(cx, |shell, cx| shell.update(workspace, progress, cx));
    }

    fn new_shell(
        &self,
        mut workspace: Workspace,
        source: Source,
        cx: &mut Context<Self>,
    ) -> Entity<Shell> {
        workspace.columns = self.columns.clone();
        let today = self.today;
        let board = cx.new(|_| BoardView::new(workspace, source == Source::Sample));
        let shell = cx.new(|_| Shell::new(board, source, today));
        shell.update(cx, |shell, cx| {
            shell.set_settings_error(self.settings_error.clone(), cx);
        });
        cx.subscribe(&shell, |this, shell, event, cx| match event {
            ShellEvent::ChooseProjects if this.token.is_none() => {
                this.show(Stage::SignedOut(None), cx);
            }
            ShellEvent::ChooseProjects => this.list_projects(cx),
            ShellEvent::Refresh => this.open_projects(cx),
            ShellEvent::ShowPrivateItems => this.sign_in(Access::PrivateItems, cx),
            ShellEvent::SettingsChanged => this.keep_settings(&shell, cx),
        })
        .detach();
        shell
    }

    /// Takes over what the user changed in `shell` and saves it.
    fn keep_settings(&mut self, shell: &Entity<Shell>, cx: &mut Context<Self>) {
        self.columns = shell.read(cx).workspace(cx).columns.clone();
        let settings = Settings::new(&self.columns, IconSet::current(cx));
        self.settings_error = self
            .save_settings(&settings)
            .err()
            .map(|error| format!("Your settings were not saved: {error}").into());
        shell.update(cx, |shell, cx| {
            shell.set_settings_error(self.settings_error.clone(), cx);
        });
    }

    fn save_settings(&mut self, settings: &Settings) -> io::Result<()> {
        let Some(file) = &self.files.settings else {
            return Ok(());
        };
        if self.back_up_settings {
            file.back_up().map_err(|error| {
                let problem = format!("the unreadable file could not be backed up: {error}");
                io::Error::new(error.kind(), problem)
            })?;
        }
        file.save(settings)?;
        self.back_up_settings = false;
        Ok(())
    }

    /// Runs a blocking GitHub call off the UI thread, with a fresh token. `done`
    /// gets every result except a rejected sign-in, which ends the sign-in.
    fn request<T: Send + 'static>(
        &mut self,
        call: impl FnOnce(&GitHub, &Token) -> Result<T, Error> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<T, Error>, &mut Context<Self>) + 'static,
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
                    Err(error @ Error::Unauthorized) => {
                        this.end_sign_in(Some(sign_in_again(&error)), cx);
                    }
                    result => done(this, result, cx),
                }
            })
            .ok();
        });
    }

    fn toggle(&mut self, project: &ProjectSummary, cx: &mut Context<Self>) {
        match self.chosen.iter().position(|chosen| chosen == project) {
            Some(index) => {
                self.chosen.remove(index);
            }
            None => self.chosen.push(project.clone()),
        }
        cx.notify();
    }

    fn render_signed_out(&self, error: Option<&SharedString>, cx: &Context<Self>) -> Div {
        v_flex()
            .gap_6()
            .child(headline("Herd your GitHub Projects"))
            .child(
                div()
                    .max_w(px(400.))
                    .text_size(px(17.))
                    .line_height(px(26.))
                    .text_color(theme::TEXT_SOFT)
                    .child("One board and one timeline across all the projects you pick."),
            )
            .children(error.map(|error| warning_box().child(text(error.clone()))))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        main_button("sign-in")
                            .label("Sign in with GitHub")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sign_in(Access::Boards, cx);
                            })),
                    )
                    .child(
                        other_button("sample")
                            .label("Open sample data")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let sample = sample_workspace(this.today);
                                let shell = this.new_shell(sample, Source::Sample, cx);
                                this.show(Stage::Open(shell), cx);
                            })),
                    ),
            )
            .child(div().max_w(px(400.)).text_color(theme::TEXT_MUTED).child(
                "Kitban asks to read your projects and organizations. It changes nothing on \
                 GitHub.",
            ))
    }

    fn render_approving(&self, code: &DeviceCode, access: Access, cx: &Context<Self>) -> Div {
        let user_code = code.user_code.clone();
        let address = code.verification_uri.clone();
        let short_address = address.trim_start_matches("https://").to_string();
        v_flex()
            .gap_6()
            .child(headline("Enter this code on GitHub"))
            .child(
                div()
                    .self_start()
                    .px(px(28.))
                    .py(px(18.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(theme::LINE_STRONG)
                    .bg(theme::CARD)
                    .font_family(theme::MONO)
                    .font_medium()
                    .text_size(px(36.))
                    .line_height(px(44.))
                    .child(code.user_code.clone()),
            )
            .child(
                v_flex()
                    .text_size(px(15.))
                    .line_height(px(24.))
                    .text_color(theme::TEXT_SOFT)
                    .child("Kitban continues once you approve it at")
                    .child(
                        div()
                            .font_family(theme::MONO)
                            .text_sm()
                            .child(short_address),
                    ),
            )
            .when(access == Access::PrivateItems, |this| {
                this.child(warning_box().max_w(px(480.)).child(text(
                    "GitHub has no read-only option for private repositories, so it will ask you \
                     to grant full access to them. Kitban only reads.",
                )))
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        main_button("open-github")
                            .label("Copy code and open GitHub")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(user_code.clone()));
                                cx.open_url(&address);
                            }),
                    )
                    .child(other_button("cancel").label("Cancel").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.task = Task::ready(());
                            // Asking for private items keeps the earlier sign-in.
                            if this.token.is_some() {
                                this.open_projects(cx);
                            } else {
                                this.show(Stage::SignedOut(None), cx);
                            }
                        },
                    ))),
            )
    }

    fn render_choosing(&self, list: &ProjectList, cx: &Context<Self>) -> Div {
        // Owners in the order GitHub lists them, the user first.
        let mut owners: Vec<&str> = vec![];
        for project in &list.projects {
            if !owners.contains(&project.owner.as_str()) {
                owners.push(&project.owner);
            }
        }
        let groups = owners.into_iter().map(|owner| {
            let projects = list.projects.iter();
            let rows = projects
                .filter(|project| project.owner == owner)
                .map(|project| self.render_choice(project, cx));
            v_flex()
                .flex_none()
                .child(
                    div()
                        .px(px(10.))
                        .pt(px(10.))
                        .pb(px(6.))
                        .text_size(px(13.))
                        .text_color(theme::TEXT_MUTED)
                        .child(owner.to_string()),
                )
                .children(rows)
        });
        let open = match self.chosen.len() {
            0 => "Open projects".to_string(),
            1 => "Open 1 project".to_string(),
            count => format!("Open {count} projects"),
        };
        v_flex()
            .w_full()
            .max_w(px(680.))
            .h_full()
            .px_5()
            .py_10()
            .gap_4()
            .child(
                div()
                    .flex_none()
                    .text_2xl()
                    .font_semibold()
                    .child("Choose projects"),
            )
            .map(|this| {
                if list.projects.is_empty() {
                    return this.child("GitHub shows no open projects for this sign-in.");
                }
                this.child(
                    v_flex()
                        .id("project-list")
                        .min_h_0()
                        .p_2()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(theme::LINE)
                        .bg(theme::CARD)
                        .overflow_y_scroll()
                        .children(groups),
                )
            })
            .children(
                list.warnings
                    .iter()
                    .map(|warning| warning_box().flex_none().child(text(warning.clone()))),
            )
            .child(div().flex_none().text_color(theme::TEXT_MUTED).child(
                "Is an organization missing? One of its owners may need to approve Kitban first.",
            ))
            .child(
                h_flex()
                    .flex_none()
                    .justify_between()
                    .gap_3()
                    .child(
                        main_button("open-projects")
                            .label(open)
                            .disabled(self.chosen.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.open_projects(cx))),
                    )
                    .child(self.sign_out_button(&list.login, cx)),
            )
    }

    fn render_choice(
        &self,
        project: &ProjectSummary,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let toggled = project.clone();
        Checkbox::new(SharedString::from(format!("project-{}", project.id.0)))
            .label(project.title.clone())
            .checked(self.chosen.contains(project))
            .items_center()
            .w_full()
            .h(px(44.))
            .px(px(10.))
            .rounded(px(10.))
            .font_medium()
            .hover(|style| style.bg(theme::ELEVATED))
            .on_change(cx.listener(move |this, _, _, cx| this.toggle(&toggled, cx)))
    }

    fn render_failed(&self, message: &SharedString, cx: &Context<Self>) -> Div {
        v_flex()
            .gap_6()
            .child(headline("That did not work"))
            .child(warning_box().max_w(px(480.)).child(text(message.clone())))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        main_button("retry")
                            .label("Try again")
                            .on_click(cx.listener(|this, _, _, cx| this.list_projects(cx))),
                    )
                    .when(self.shell.is_some(), |this| {
                        this.child(
                            other_button("back")
                                .label("Back to your projects")
                                .on_click(cx.listener(|this, _, _, cx| this.open_projects(cx))),
                        )
                    })
                    .child(self.sign_out_button("GitHub", cx)),
            )
    }

    fn sign_out_button(&self, account: &str, cx: &Context<Self>) -> Button {
        Button::new("sign-out")
            .ghost()
            .large()
            .h(px(44.))
            .label(format!("Sign out of {account}"))
            .on_click(cx.listener(|this, _, _, cx| this.sign_out(cx)))
    }
}

fn sign_in_again(error: &Error) -> SharedString {
    format!("{error}. Sign in again.").into()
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

fn headline(text: &'static str) -> Div {
    div()
        .text_size(px(44.))
        .line_height(px(48.))
        .font_semibold()
        .child(text)
}

/// Text beside an icon, which wraps instead of pushing past the edge.
fn text(text: impl Into<SharedString>) -> Div {
    div().flex_1().min_w_0().child(text.into())
}

/// A screen with the cat looking on from the corner, where there is room.
fn beside_the_cat(content: Div, window: &Window) -> Div {
    let width = window.viewport_size().width;
    let size = (width * 0.44).min(px(600.));
    v_flex()
        .relative()
        .size_full()
        .overflow_hidden()
        .justify_center()
        .when(width >= px(900.), |this| {
            this.child(cat(size).absolute().right(width * 0.05).bottom(px(-90.)))
        })
        .child(
            content
                .max_w(px(620.))
                .pl((width * 0.065).clamp(px(24.), px(96.)))
                .pr_6()
                .pb(px(72.)),
        )
}

fn working(what: &str) -> Div {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_4()
        .pb(px(48.))
        .text_color(theme::TEXT_MUTED)
        .child(sleeping_cat())
        .child(format!("{what}…"))
}

impl Render for Session {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.stage {
            Stage::Open(shell) => return shell.clone().into_any_element(),
            Stage::Working(what) => working(what),
            Stage::SignedOut(error) => {
                beside_the_cat(self.render_signed_out(error.as_ref(), cx), window)
            }
            Stage::Approving(code, access) => {
                beside_the_cat(self.render_approving(code, *access, cx), window)
            }
            Stage::Failed(message) => beside_the_cat(self.render_failed(message, cx), window),
            Stage::Choosing(list) => v_flex()
                .size_full()
                .items_center()
                .child(self.render_choosing(list, cx)),
        };
        v_flex()
            .size_full()
            .bg(theme::BACKGROUND)
            .text_color(theme::TEXT)
            .text_sm()
            .child(title_bar().child(lockup()))
            .child(div().flex_1().min_h_0().w_full().child(content))
            .into_any_element()
    }
}
