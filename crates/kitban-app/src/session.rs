use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use async_channel::Receiver;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{
    Disableable as _, Sizable as _, StyledExt as _, TitleBar, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AsyncApp, ClipboardItem, Context, Div, Entity, Role,
    SharedString, Task, TestSupportExt as _, TitlebarOptions, WeakEntity, Window,
    WindowDecorations, WindowOptions, div, px, size,
};
use jiff::{civil::Date, tz::TimeZone};
use kitban_core::{ColumnMap, ColumnOrder, ItemId, ItemKind, Move, Project, ProjectId, Workspace};
use kitban_github::{
    Access, DeviceCode, Error, GitHub, LoadedProject, Poll, ProjectList, ProjectSummary, Token,
};

use crate::assets::{cat, sleeping_cat};
use crate::board_view::BoardView;
use crate::controls::{main_button, other_button, warning_box};
use crate::icons::IconSet;
use crate::instance::Request;
use crate::projects_file::{OpenProjects, ProjectsFile, SaveError};
use crate::sample::sample_workspace;
use crate::settings::{SettingChange, Settings, SettingsFile, UnsavedChanges};
use crate::shared_token::SharedToken;
use crate::shell::{Progress, Shell, ShellEvent, Source};
use crate::sign_in_store::{SignInStore, SystemStore};
use crate::theme;
use crate::title_bar::{lockup, title_bar};

mod handoff;

/// How many projects load at the same time.
const LOADERS: usize = 6;

/// How long to wait before each look at whether a move closed the card's issue.
/// A project's own workflows can close it, which GitHub does about a second
/// after it has answered the move. The second look is for when it takes longer.
const STATE_CHECKS: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(8)];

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

/// A card the user moved, on its way to GitHub.
struct PendingMove {
    change: Move,
    title: String,
    status_field: Option<String>,
}

/// A project on its way from GitHub.
struct Load {
    project: ProjectSummary,
    /// How many cards had been moved in the project when this started.
    moves_before: usize,
    /// How many of `states_read` there were when this started.
    states_before: usize,
    result: Task<Result<LoadedProject, Error>>,
}

/// What one window shows of the session. Its screen, filters and scrolling are
/// its own.
struct Seat {
    id: usize,
    /// Shows `loaded`. Kept so that a refresh stays on the same screen.
    shell: Option<Entity<Shell>>,
    /// Shows `sample`, while the session is on the sample data.
    sample: Option<Entity<Shell>>,
}

/// How often the clock is read for a new day. A single wait until midnight
/// could run late, because timers need not count the time a computer sleeps.
const DAY_CHECK: Duration = Duration::from_secs(60);

/// What every window of Kitban shows, from sign-in to open projects: one
/// account, its projects and the settings. Each window is a [`SessionWindow`].
pub struct Session {
    github: GitHub,
    files: Files,
    columns: ColumnMap,
    column_order: ColumnOrder,
    /// Why the settings could not be read or kept.
    settings_error: Option<SharedString>,
    /// Copies of unreadable settings files that are gone. Named on
    /// screen until Kitban closes, because nothing else leads to them.
    settings_backups: Vec<PathBuf>,
    /// What the user set since the last save that worked.
    unsaved_settings: UnsavedChanges,
    today: Date,
    /// Says which day it is now.
    clock: Rc<dyn Fn() -> Date>,
    /// Reads `clock` every so often.
    day_watch: Task<()>,
    token: Option<Token>,
    /// How many sign-outs this computer had seen when this sign-in started. One
    /// more means that another copy of Kitban signed out.
    sign_outs: u64,
    /// The same token for calls in the background, which may refresh it.
    shared_token: Option<Arc<SharedToken>>,
    /// Takes over and stores each refreshed token, whatever becomes of the call
    /// that refreshed it.
    saver: Task<()>,
    /// Where the sign-in is kept for the next launch.
    sign_in_store: Rc<dyn SignInStore>,
    /// The newest write or removal of the sign-in the store was asked for. It
    /// waits for the one before, so that two never reach the store at once or
    /// out of order. Signing out does not cancel it.
    storing_sign_in: Option<Task<()>>,
    /// How many removals of the sign-in the store has not answered. While there
    /// is one, a file says so to the next launch.
    removals: usize,
    /// Why the next launch cannot learn of those removals from the file. Gone
    /// once the store has answered them all.
    unnoted_removal: Option<SharedString>,
    /// Why the store still has a sign-in that it was asked to remove.
    kept_sign_in: Option<SharedString>,
    stage: Stage,
    chosen: Vec<ProjectSummary>,
    /// The chosen projects as GitHub last had them, kept on screen while they
    /// reload. `moves` come on top.
    loaded: Vec<LoadedProject>,
    /// Projects still loading, including those in `queue`.
    loading: Vec<ProjectId>,
    /// Projects no loader has started on. One with a card on its way to GitHub
    /// waits here, because what loads meanwhile may be from before or after it.
    queue: VecDeque<ProjectSummary>,
    /// Moves GitHub has not confirmed. The first is on its way, and the others
    /// follow one by one, because each may build on the one before.
    moves: VecDeque<PendingMove>,
    /// How many cards were moved in each project, to notice one that was moved
    /// while its project loaded.
    move_counts: HashMap<ProjectId, usize>,
    /// Cards that went back, and why.
    unmoved: Vec<SharedString>,
    /// Whether the user moved a card without the permission it takes.
    needs_permission: bool,
    failed: Vec<SharedString>,
    /// The open windows.
    seats: Vec<Seat>,
    /// The id of the next window.
    next_seat: usize,
    /// Whether the windows have a shell for `loaded`.
    projects_open: bool,
    /// The sample projects, with the cards moved in any window.
    sample: Vec<Project>,
    /// The work in progress. Replacing it cancels what ran before.
    task: Task<()>,
    /// Loads projects alongside each other. Clearing it cancels them.
    loaders: Vec<Task<()>>,
    /// Sends the first of `moves`.
    mover: Task<()>,
    /// Finds out whether the issues of cards that were moved are now closed. A
    /// later move of the same card starts over.
    state_checks: HashMap<ItemId, Task<()>>,
    /// The issues those checks read while projects were loading, by reference,
    /// and whether each was closed. What loads may be from before that.
    states_read: Vec<(String, bool)>,
    /// Where cards go when the user sends them to Claude.
    handoff: handoff::Handoff,
}

enum Stage {
    Working(&'static str),
    SignedOut(Option<SharedString>),
    Approving(DeviceCode, Access),
    Choosing(ProjectList),
    /// Each window shows its shell for the open projects.
    Open,
    /// Each window shows its shell for the sample data.
    Sample,
    Failed(SharedString),
}

impl Session {
    pub fn new(github: GitHub, files: Files, today: Date, cx: &mut Context<Self>) -> Self {
        let loaded = files.settings.as_ref().map(SettingsFile::load).transpose();
        let (settings, unsaved_settings, settings_error) = match loaded {
            Ok(settings) => {
                let settings = settings.unwrap_or_default();
                (settings.clone(), UnsavedChanges::new(settings), None)
            }
            Err(file) => {
                let problem = format!("Your settings could not be read: {file}");
                let unsaved = UnsavedChanges::after_unreadable(file);
                (Settings::default(), unsaved, Some(problem.into()))
            }
        };
        settings.icons().apply(cx);
        let chosen = files
            .projects
            .as_ref()
            .map_or(vec![], |file| file.load().chosen);
        let mut session = Self {
            github,
            files,
            columns: settings.columns(),
            column_order: settings.column_order(),
            settings_error,
            settings_backups: vec![],
            unsaved_settings,
            today,
            clock: Rc::new(move || today),
            day_watch: Task::ready(()),
            token: None,
            sign_outs: 0,
            shared_token: None,
            saver: Task::ready(()),
            sign_in_store: Rc::new(SystemStore),
            storing_sign_in: None,
            removals: 0,
            unnoted_removal: None,
            kept_sign_in: None,
            stage: Stage::Working("Checking your sign-in"),
            chosen,
            loaded: vec![],
            loading: vec![],
            queue: VecDeque::new(),
            moves: VecDeque::new(),
            move_counts: HashMap::new(),
            unmoved: vec![],
            needs_permission: false,
            failed: vec![],
            seats: vec![],
            next_seat: 0,
            projects_open: false,
            sample: vec![],
            task: Task::ready(()),
            loaders: vec![],
            mover: Task::ready(()),
            state_checks: HashMap::new(),
            states_read: vec![],
            handoff: handoff::Handoff::default(),
        };
        session.restore_routine(cx);
        session.restore(cx);
        session
    }

    /// Keeps every window on the day `clock` says, so that today moves on while
    /// Kitban stays open. Until this is called, it is the day given to `new`.
    pub fn follow_clock(&mut self, clock: impl Fn() -> Date + 'static, cx: &mut Context<Self>) {
        self.clock = Rc::new(clock);
        self.read_clock(cx);
        self.day_watch = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(DAY_CHECK).await;
                if this.update(cx, |this, cx| this.read_clock(cx)).is_err() {
                    break;
                }
            }
        });
    }

    fn read_clock(&mut self, cx: &mut Context<Self>) {
        let today = (self.clock)();
        if today == self.today {
            return;
        }
        self.today = today;
        for shell in self.shells() {
            shell.update(cx, |shell, cx| shell.set_today(today, cx));
        }
    }

    /// Picks up the sign-in from the last run, if there is one.
    fn restore(&mut self, cx: &mut Context<Self>) {
        // Before the sign-in is read, so that a sign-out between the two shows.
        self.sign_outs = self.sign_outs_now();
        let files = self.files.projects.as_ref();
        if files.is_some_and(ProjectsFile::removing_sign_in) {
            let reason = "Kitban closed before it had fully signed you out. Your stored sign-in \
                          was not used, and Kitban is asking your system to remove it.";
            return self.end_sign_in(Some(reason.into()), cx);
        }
        self.task = cx.spawn(async move |this, cx| {
            let stored = this.update(cx, |this, cx| this.sign_in_store.clone().read(cx));
            let Ok(stored) = stored else {
                return;
            };
            // A missing or locked credential store means signing in again.
            let token = stored
                .await
                .ok()
                .flatten()
                .and_then(|secret| serde_json::from_slice(&secret).ok());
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
        self.set_token(token, cx);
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
        if !matches!(stage, Stage::Sample) {
            for seat in &mut self.seats {
                seat.sample = None;
            }
        }
        self.stage = stage;
        cx.notify();
    }

    /// Takes on a window, which shows what the others show. Returns the id to
    /// draw it by.
    pub(crate) fn add_window(&mut self, cx: &mut Context<Self>) -> usize {
        let id = self.next_seat;
        self.next_seat += 1;
        // The clock may have passed midnight since it was last read.
        self.read_clock(cx);
        let shell = self.projects_open.then(|| self.new_projects_shell(cx));
        let sample = matches!(self.stage, Stage::Sample).then(|| self.new_sample_shell(cx));
        self.seats.push(Seat { id, shell, sample });
        id
    }

    /// Forgets a window that closed.
    pub(crate) fn remove_window(&mut self, id: usize) {
        self.seats.retain(|seat| seat.id != id);
    }

    /// Every shell there is, in every window.
    fn shells(&self) -> impl Iterator<Item = &Entity<Shell>> {
        let seats = self.seats.iter();
        seats.flat_map(|seat| seat.shell.iter().chain(&seat.sample))
    }

    /// Shows the sample data in every window.
    fn open_sample(&mut self, cx: &mut Context<Self>) {
        self.sample = sample_workspace(self.today).projects;
        for index in 0..self.seats.len() {
            self.seats[index].sample = Some(self.new_sample_shell(cx));
        }
        self.show(Stage::Sample, cx);
    }

    fn new_sample_shell(&self, cx: &mut Context<Self>) -> Entity<Shell> {
        let workspace = Workspace {
            projects: self.sample.clone(),
            ..Workspace::default()
        };
        self.new_shell(workspace, Source::Sample, cx)
    }

    /// Shows a card of the sample data, moved in one window, in the others too.
    fn move_sample_card(&mut self, change: &Move, cx: &mut Context<Self>) {
        for project in &mut self.sample {
            if project.id == change.project {
                project.apply(change);
            }
        }
        for seat in &self.seats {
            let Some(shell) = &seat.sample else { continue };
            let workspace = Workspace {
                projects: self.sample.clone(),
                columns: self.columns.clone(),
                column_order: self.column_order.clone(),
                ..Workspace::default()
            };
            shell.update(cx, |shell, cx| shell.show_sample(workspace, cx));
        }
    }

    fn set_token(&mut self, token: Token, cx: &mut Context<Self>) {
        let (shared, refreshed) = SharedToken::new(token.clone());
        self.shared_token = Some(Arc::new(shared));
        self.token = Some(token);
        self.saver = cx.spawn(async move |this, cx| {
            while let Ok(token) = refreshed.recv().await {
                this.update(cx, |this, cx| {
                    this.store(&token, cx);
                    this.token = Some(token);
                })
                .ok();
            }
        });
    }

    /// The current sign-in, as stored for the next run.
    pub fn token(&self) -> Option<&Token> {
        self.token.as_ref()
    }

    fn access(&self) -> Access {
        self.token.as_ref().map(Token::access).unwrap_or_default()
    }

    /// Signs in, or asks an account that is signed in for more access.
    fn sign_in(&mut self, access: Access, cx: &mut Context<Self>) {
        self.stop_loading();
        self.show(Stage::Working("Asking GitHub for a code"), cx);
        let github = self.github.clone();
        self.task = cx.spawn(async move |this, cx| {
            let result = approve(&this, github, access, cx).await;
            this.update(cx, |this, cx| match result {
                // More access for an account another copy signed out meanwhile.
                Ok(token) => {
                    if this.token.is_some()
                        && let Err(stopped) = this.still_signed_in()
                    {
                        this.signed_out_elsewhere(&stopped, cx);
                        return;
                    }
                    this.sign_outs = this.sign_outs_now();
                    this.store(&token, cx);
                    this.set_token(token, cx);
                    this.open_or_choose(cx);
                }
                // Asking for more access keeps the earlier sign-in.
                Err(error) if this.token.is_some() => {
                    this.open_projects(cx);
                    this.report(format!("Kitban got no further access: {error}"));
                    this.show_loaded(cx);
                }
                Err(error) => this.show(Stage::SignedOut(Some(error.to_string().into())), cx),
            })
            .ok();
        });
    }

    /// Keeps the sign-in somewhere else, which tests use for a stand-in.
    pub fn use_sign_in_store(&mut self, store: Rc<dyn SignInStore>) {
        self.sign_in_store = store;
    }

    /// Remembers a token for the next run.
    fn store(&mut self, token: &Token, cx: &mut Context<Self>) {
        if let Ok(secret) = serde_json::to_vec(token) {
            self.store_sign_in(Some(secret), cx);
        }
    }

    /// Asks the store to keep `secret`, or no sign-in at all, after everything
    /// it was asked before.
    fn store_sign_in(&mut self, secret: Option<Vec<u8>>, cx: &mut Context<Self>) {
        if secret.is_none() {
            // Before the store is asked, because Kitban may close any time.
            self.removals += 1;
            self.note_removals();
        }
        let before = self.storing_sign_in.take();
        self.storing_sign_in = Some(cx.spawn(async move |this, cx| {
            if let Some(before) = before {
                before.await;
            }
            let asked = this.update(cx, |this, cx| {
                let store = this.sign_in_store.clone();
                match &secret {
                    Some(secret) => store.write(secret, cx),
                    None => store.delete(cx),
                }
            });
            let Ok(asked) = asked else {
                return;
            };
            let answer = asked.await;
            this.update(cx, |this, cx| {
                this.finish_storing_sign_in(secret.is_none(), answer, cx);
            })
            .ok();
        }));
    }

    /// Tells the next launch whether the store still has to remove a sign-in.
    fn note_removals(&mut self) {
        self.unnoted_removal = None;
        let Some(file) = &self.files.projects else {
            return;
        };
        let removing = self.removals > 0;
        if let Err(error) = file.set_removing_sign_in(removing) {
            eprintln!("The next launch may be wrong about whether you signed out: {error}");
            // Anything at the note's path tells the next launch as well.
            if removing && !file.removing_sign_in() {
                let problem = format!(
                    "Your system has not removed your stored sign-in yet. If you close Kitban \
                     before it has, it may be signed in when it next opens: {error}"
                );
                self.unnoted_removal = Some(problem.into());
            }
        }
    }

    fn finish_storing_sign_in(
        &mut self,
        removal: bool,
        answer: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        if removal {
            // A refusal counts as answered too, because the user is told of it.
            self.removals -= 1;
        }
        if self.removals == 0 {
            // After a sign-in was stored too: a note that could not be removed
            // before would throw that sign-in away at the next launch.
            self.note_removals();
        }
        // The store's own words only, which never hold the sign-in.
        if let Err(why) = &answer {
            let what = if removal { "removed from" } else { "kept in" };
            eprintln!("The sign-in was not {what} the system's credential store: {why}");
        }
        self.kept_sign_in = match answer {
            // The store has what it was last asked for, so nothing is left over.
            Ok(()) => None,
            Err(why) if removal => Some(
                format!(
                    "Your sign-in could not be removed from your system's credential store, so \
                     Kitban may be signed in when it next opens: {why}"
                )
                .into(),
            ),
            // Without a credential store the sign-in lasts until Kitban closes.
            Err(_) => return,
        };
        cx.notify();
    }

    /// What the sign-in screen has to say: why it shows, a sign-in the store
    /// kept, and a removal the next launch would not know of.
    fn sign_in_problem(&self, reason: Option<&SharedString>) -> Option<SharedString> {
        let problems: Vec<_> = reason
            .into_iter()
            .chain(&self.kept_sign_in)
            .chain(&self.unnoted_removal)
            .map(SharedString::as_ref)
            .collect();
        (!problems.is_empty()).then(|| problems.join(" ").into())
    }

    /// Forgets the account and everything kept from it.
    fn sign_out(&mut self, cx: &mut Context<Self>) {
        self.chosen.clear();
        let mut problems = vec![];
        if let Some(sign_out) = self.files.projects.as_ref().map(ProjectsFile::sign_out) {
            if let Err(error) = sign_out.removed {
                problems.push(format!(
                    "Your projects could not be removed from this computer: {error}"
                ));
            }
            if let Err(error) = sign_out.recorded {
                problems.push(format!(
                    "Another open copy of Kitban may keep your projects on this computer: {error}"
                ));
            }
        }
        let problem = (!problems.is_empty()).then(|| problems.join(" ").into());
        self.end_sign_in(problem, cx);
    }

    fn sign_outs_now(&self) -> u64 {
        self.files
            .projects
            .as_ref()
            .map_or(0, ProjectsFile::sign_outs)
    }

    /// Whether nobody signed out on this computer since this sign-in started.
    fn still_signed_in(&self) -> Result<(), SaveError> {
        match &self.files.projects {
            Some(file) => file.still_signed_in(self.sign_outs),
            None => Ok(()),
        }
    }

    /// Follows a sign-out in another copy of Kitban, or the loss of the count
    /// that would show one. The stored sign-in is left alone, because it may
    /// be a later one from that copy.
    fn signed_out_elsewhere(&mut self, stopped: &SaveError, cx: &mut Context<Self>) {
        self.chosen.clear();
        let reason = match stopped {
            SaveError::CountLost(error) => format!(
                "Kitban could not check whether you signed out in another copy ({error}), \
                 so this one is signed out to be safe."
            ),
            _ => "You signed out in another copy of Kitban, so this one is signed out too."
                .to_string(),
        };
        self.leave(Some(reason.into()), cx);
    }

    /// Goes back to the sign-in screen. The chosen projects stay chosen.
    fn end_sign_in(&mut self, reason: Option<SharedString>, cx: &mut Context<Self>) {
        self.store_sign_in(None, cx);
        self.leave(reason, cx);
    }

    /// Shows the sign-in screen and drops what the account loaded.
    fn leave(&mut self, reason: Option<SharedString>, cx: &mut Context<Self>) {
        let lost: Vec<_> = self
            .moves
            .drain(..)
            .map(|pending| format!("\u{201c}{}\u{201d}", pending.title))
            .collect();
        let reason = if lost.is_empty() {
            reason
        } else {
            let lost = format!(
                "These moves may not have reached GitHub: {}.",
                lost.join(", ")
            );
            Some(match reason {
                Some(reason) => format!("{reason} {lost}").into(),
                None => lost.into(),
            })
        };
        self.token = None;
        self.shared_token = None;
        self.saver = Task::ready(());
        self.loaded.clear();
        self.stop_loading();
        self.mover = Task::ready(());
        self.state_checks.clear();
        self.unmoved.clear();
        self.needs_permission = false;
        for seat in &mut self.seats {
            seat.shell = None;
        }
        self.projects_open = false;
        self.task = Task::ready(());
        self.show(Stage::SignedOut(reason), cx);
    }

    fn stop_loading(&mut self) {
        self.loaders.clear();
        self.loading.clear();
        self.queue.clear();
        self.states_read.clear();
    }

    fn list_projects(&mut self, cx: &mut Context<Self>) {
        self.stop_loading();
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
        self.stop_loading();
        self.failed.clear();
        self.loading = self.chosen.iter().map(|chosen| chosen.id.clone()).collect();
        self.loaded.retain(|loaded| {
            self.chosen
                .iter()
                .any(|chosen| chosen.id == loaded.project.id)
        });

        if !self.projects_open {
            self.projects_open = true;
            for index in 0..self.seats.len() {
                self.seats[index].shell = Some(self.new_projects_shell(cx));
            }
        }
        self.show(Stage::Open, cx);
        if !self.keep_projects(cx) {
            return;
        }
        self.show_loaded(cx);

        // Refreshes the token once, before the loaders share it.
        self.request(
            |_, _| Ok(()),
            |this, result, cx| match result {
                Ok(()) => this.start_loaders(cx),
                Err(error) => {
                    this.loading.clear();
                    this.report(this.explain(&error, "Your projects"));
                    this.show_loaded(cx);
                }
            },
            cx,
        );
    }

    fn start_loaders(&mut self, cx: &mut Context<Self>) {
        self.queue = self.chosen.clone().into();
        self.loaders = (0..LOADERS).map(|_| Self::start_loader(cx)).collect();
    }

    /// Loads projects from the queue until none is ready.
    fn start_loader(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while let Ok(Some(load)) = this.update(cx, |this, cx| this.next_load(cx)) {
                let Load {
                    project,
                    moves_before,
                    states_before,
                    result,
                } = load;
                let result = result.await;
                this.update(cx, |this, cx| {
                    this.finish_loading(project, moves_before, states_before, result, cx);
                })
                .ok();
            }
        })
    }

    /// Starts on a queued project that has no card on its way to GitHub.
    fn next_load(&mut self, cx: &mut Context<Self>) -> Option<Load> {
        let index = self.queue.iter().position(|project| {
            let mut moves = self.moves.iter();
            moves.all(|pending| pending.change.project != project.id)
        })?;
        let project = self.queue.remove(index)?;
        let id = project.id.clone();
        let result = self.call(move |github, token| github.load_project(token, &id), cx)?;
        Some(Load {
            moves_before: self.move_count(&project.id),
            states_before: self.states_read.len(),
            project,
            result,
        })
    }

    fn move_count(&self, project: &ProjectId) -> usize {
        self.move_counts.get(project).copied().unwrap_or_default()
    }

    fn finish_loading(
        &mut self,
        project: ProjectSummary,
        moves_before: usize,
        states_before: usize,
        result: Result<LoadedProject, Error>,
        cx: &mut Context<Self>,
    ) {
        if result.is_ok() && self.move_count(&project.id) != moves_before {
            // It may show the moved card in its old place, twice or not at all.
            self.queue.push_back(project);
            return;
        }
        self.loading.retain(|loading| *loading != project.id);
        match result {
            Ok(mut loaded) => {
                for (reference, closed) in self.states_read.iter().skip(states_before) {
                    loaded.project.set_closed(reference, *closed);
                }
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
        if self.loading.is_empty() {
            self.states_read.clear();
            if !self.keep_projects(cx) {
                return;
            }
        }
        self.show_loaded(cx);
    }

    /// Sends a move the board already shows to GitHub.
    fn move_card(&mut self, change: Move, cx: &mut Context<Self>) {
        let access = self.access();
        self.needs_permission = !access.move_items;
        let project = self
            .loaded
            .iter()
            .find(|loaded| loaded.project.id == change.project);
        if let Some(loaded) = project
            && access.move_items
        {
            let items = &loaded.project.items;
            let item = items.iter().find(|item| item.id == change.item);
            let pending = PendingMove {
                title: item.map(|item| item.title.clone()).unwrap_or_default(),
                status_field: loaded.status_field.clone(),
                change,
            };
            *self
                .move_counts
                .entry(pending.change.project.clone())
                .or_default() += 1;
            if self.moves.is_empty() {
                self.unmoved.clear();
            }
            self.moves.push_back(pending);
            if self.moves.len() == 1 {
                self.send_move(cx);
            }
        }
        // Puts the card back if the move was not taken on.
        self.show_loaded(cx);
    }

    /// Sends the first of the waiting moves.
    fn send_move(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.moves.front() else {
            return;
        };
        let change = pending.change.clone();
        let status_field = pending.status_field.clone();
        let Some(call) = self.call(
            move |github, token| github.move_item(token, &change, status_field.as_deref()),
            cx,
        ) else {
            return;
        };
        self.mover = cx.spawn(async move |this, cx| {
            let result = call.await;
            this.update(cx, |this, cx| this.finish_move(result, cx))
                .ok();
        });
    }

    fn finish_move(&mut self, result: Result<(), Error>, cx: &mut Context<Self>) {
        if let Err(error @ Error::Unauthorized) = &result {
            return self.end_sign_in(Some(sign_in_again(error)), cx);
        }
        let Some(PendingMove { change, title, .. }) = self.moves.pop_front() else {
            return;
        };
        match result {
            Ok(()) => {
                for loaded in &mut self.loaded {
                    if loaded.project.id == change.project {
                        loaded.project.apply(&change);
                    }
                }
                if change.status.is_some() {
                    self.check_state(change.item, cx);
                }
                if self.moves.is_empty() && !self.keep_projects(cx) {
                    return;
                }
            }
            Err(error) => {
                // Later moves of the card started from where it no longer is.
                self.moves
                    .retain(|pending| pending.change.item != change.item);
                self.unmoved
                    .push(format!("\u{201c}{title}\u{201d} went back. {error}").into());
                self.reload(&change.project);
            }
        }
        self.send_move(cx);
        // The project may have waited for this move, with no loader left.
        self.loaders.retain(|loader| !loader.is_ready());
        if !self.queue.is_empty() && self.loaders.len() < LOADERS {
            self.loaders.push(Self::start_loader(cx));
        }
        self.show_loaded(cx);
    }

    /// Finds out whether a move closed the card's issue, or opened it again.
    fn check_state(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let mut items = self.loaded.iter().flat_map(|loaded| &loaded.project.items);
        if items.any(|item| item.id == id && item.kind == ItemKind::Draft) {
            return;
        }
        self.state_checks.retain(|_, check| !check.is_ready());
        let item = id.clone();
        let check = cx.spawn(async move |this, cx| {
            for wait in STATE_CHECKS {
                cx.background_executor().timer(wait).await;
                let id = item.clone();
                let call = this.update(cx, |this, cx| {
                    this.call(move |github, token| github.item_closed(token, &id), cx)
                });
                let Ok(Some(call)) = call else { return };
                let result = call.await;
                this.update(cx, |this, cx| this.finish_state_check(&item, result, cx))
                    .ok();
            }
        });
        self.state_checks.insert(id, check);
    }

    fn finish_state_check(
        &mut self,
        id: &ItemId,
        result: Result<Option<bool>, Error>,
        cx: &mut Context<Self>,
    ) {
        let closed = match result {
            Ok(Some(closed)) => closed,
            Err(error @ Error::Unauthorized) => {
                return self.end_sign_in(Some(sign_in_again(&error)), cx);
            }
            // The move itself worked, and the next refresh brings the state too.
            Ok(None) | Err(_) => return,
        };
        let items = || self.loaded.iter().flat_map(|loaded| &loaded.project.items);
        let Some(item) = items().find(|item| item.id == *id) else {
            return;
        };
        let Some(reference) = item.reference.clone() else {
            return;
        };
        // The same issue can be on several of the open projects.
        let mut changed = false;
        for loaded in &mut self.loaded {
            changed |= loaded.project.set_closed(&reference, closed);
        }
        if !self.loading.is_empty() {
            self.states_read.push((reference, closed));
        }
        if changed && self.keep_projects(cx) {
            self.show_loaded(cx);
        }
    }

    /// Queues a project whose state on GitHub is unknown after a failed move.
    fn reload(&mut self, project: &ProjectId) {
        if self.loading.contains(project) {
            return;
        }
        if let Some(chosen) = self.chosen.iter().find(|chosen| chosen.id == *project) {
            self.loading.push(project.clone());
            self.queue.push_back(chosen.clone());
        }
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

    /// Keeps the open projects for the next launch. Returns `false` if another
    /// copy of Kitban signed out, or the count that would show it is lost,
    /// which signs this one out instead.
    fn keep_projects(&mut self, cx: &mut Context<Self>) -> bool {
        // What is ticked there counts once the user opens it.
        if matches!(self.stage, Stage::Choosing(_)) {
            return true;
        }
        let Some(file) = &self.files.projects else {
            return true;
        };
        let projects = OpenProjects {
            chosen: self.chosen.clone(),
            loaded: self.loaded.clone(),
        };
        match file.save(&projects, self.sign_outs) {
            Ok(()) => {}
            Err(stopped @ (SaveError::SignedOut | SaveError::CountLost(_))) => {
                self.signed_out_elsewhere(&stopped, cx);
                return false;
            }
            Err(SaveError::Io(error)) => self.report(format!(
                "Your projects were not kept for the next launch: {error}"
            )),
        }
        true
    }

    /// Shows the projects, as far as they have loaded, in every window.
    fn show_loaded(&self, cx: &mut Context<Self>) {
        if !self.projects_open {
            return;
        }
        let (workspace, progress) = self.loaded_so_far();
        for shell in self.seats.iter().filter_map(|seat| seat.shell.as_ref()) {
            let (workspace, progress) = (workspace.clone(), progress.clone());
            shell.update(cx, |shell, cx| shell.update(workspace, progress, cx));
        }
    }

    /// The open projects with the moves on their way, and how loading is going.
    fn loaded_so_far(&self) -> (Workspace, Progress) {
        let mut projects: Vec<_> = self
            .loaded
            .iter()
            .map(|loaded| loaded.project.clone())
            .collect();
        for PendingMove { change, .. } in &self.moves {
            for project in &mut projects {
                if project.id == change.project {
                    project.apply(change);
                }
            }
        }
        let workspace = Workspace {
            projects,
            columns: self.columns.clone(),
            column_order: self.column_order.clone(),
            ..Workspace::default()
        };
        let mut failed = self.failed.clone();
        let doubtful = self.loaded.iter().filter(|loaded| loaded.may_miss_items);
        failed.extend(doubtful.map(|loaded| {
            let title = &loaded.project.title;
            format!("{title} changed while it loaded, so some cards may be missing.").into()
        }));
        let progress = Progress {
            loading: self.loading.len(),
            failed,
            hidden_items: self.loaded.iter().map(|loaded| loaded.hidden_items).sum(),
            incomplete_items: self
                .loaded
                .iter()
                .map(|loaded| loaded.incomplete_items)
                .sum(),
            unmoved: self.unmoved.clone(),
            needs_permission: self.needs_permission,
            access: self.access(),
            loaded_at: self.loaded.iter().map(|loaded| loaded.loaded_at).min(),
        };
        (workspace, progress)
    }

    /// A shell for one window that shows the open projects.
    fn new_projects_shell(&self, cx: &mut Context<Self>) -> Entity<Shell> {
        let (workspace, progress) = self.loaded_so_far();
        let source = Source::GitHub(Progress::default());
        let shell = self.new_shell(Workspace::default(), source, cx);
        shell.update(cx, |shell, cx| shell.update(workspace, progress, cx));
        shell
    }

    fn new_shell(
        &self,
        mut workspace: Workspace,
        source: Source,
        cx: &mut Context<Self>,
    ) -> Entity<Shell> {
        workspace.columns = self.columns.clone();
        workspace.column_order = self.column_order.clone();
        let today = self.today;
        let board = cx.new(|_| BoardView::new(workspace));
        if source == Source::Sample {
            cx.subscribe(&board, |this, _, change: &Move, cx| {
                this.move_sample_card(change, cx);
            })
            .detach();
        } else {
            cx.subscribe(&board, |this, _, change: &Move, cx| {
                this.move_card(change.clone(), cx);
            })
            .detach();
        }
        let shell = cx.new(|cx| Shell::new(board, source, today, cx));
        shell.update(cx, |shell, cx| {
            shell.set_settings_problems(self.settings_problems(), cx);
            shell.set_handoffs(self.handoffs(), cx);
        });
        cx.subscribe(&shell, |this, shell, event, cx| match event {
            ShellEvent::ChooseProjects if this.token.is_none() => {
                this.show(Stage::SignedOut(None), cx);
            }
            ShellEvent::ChooseProjects => this.list_projects(cx),
            ShellEvent::Refresh => {
                this.unmoved.clear();
                this.open_projects(cx);
            }
            ShellEvent::ShowPrivateItems => {
                let access = this.access();
                this.sign_in(
                    Access {
                        private_items: true,
                        ..access
                    },
                    cx,
                );
            }
            ShellEvent::AllowMoves => {
                this.needs_permission = false;
                let access = this.access();
                this.sign_in(
                    Access {
                        move_items: true,
                        ..access
                    },
                    cx,
                );
            }
            ShellEvent::StayReadOnly => {
                this.needs_permission = false;
                this.show_loaded(cx);
            }
            ShellEvent::SettingsChanged(change) => {
                this.keep_settings(change.clone(), &shell, cx);
            }
            ShellEvent::ConnectClaude(pasted) => this.connect_claude(pasted, &shell, cx),
            ShellEvent::DisconnectClaude => this.disconnect_claude(cx),
            ShellEvent::ReadCard(item) => this.read_card(item.clone(), &shell, cx),
            ShellEvent::SendCard(item, text, send) => {
                this.send_card(item.clone(), text.clone(), *send, &shell, cx);
            }
        })
        .detach();
        shell
    }

    /// Takes over what the user changed in `shell`, saves it and shows it in the
    /// other windows.
    fn keep_settings(
        &mut self,
        change: SettingChange,
        shell: &Entity<Shell>,
        cx: &mut Context<Self>,
    ) {
        let workspace = shell.read(cx).workspace(cx);
        self.columns = workspace.columns.clone();
        self.column_order = workspace.column_order.clone();
        // Without a file the settings still reach the other windows.
        if let Some(file) = &self.files.settings {
            let held = Settings::new(&self.columns, &self.column_order, IconSet::current(cx));
            let moved = matches!(change, SettingChange::ColumnMove(_));
            match file.change(change, &mut self.unsaved_settings, held) {
                Ok(backup) => {
                    self.settings_error = None;
                    // Another copy of Kitban may have moved or placed columns since.
                    let order = self.unsaved_settings.saved_column_order();
                    if moved && order != self.column_order {
                        self.column_order = order.clone();
                        shell.update(cx, |shell, cx| shell.set_column_order(order, cx));
                    }
                    if let Some(backup) = backup
                        && !self.settings_backups.contains(&backup)
                    {
                        self.settings_backups.push(backup);
                    }
                }
                Err(error) => {
                    self.settings_error =
                        Some(format!("Your settings were not saved: {error}").into());
                }
            }
        }
        let problems = self.settings_problems();
        for other in self.shells() {
            let (columns, order) = (self.columns.clone(), self.column_order.clone());
            let problems = problems.clone();
            let changed_here = other == shell;
            other.update(cx, |other, cx| {
                if !changed_here {
                    other.set_columns(columns, order, cx);
                }
                other.set_settings_problems(problems, cx);
            });
        }
    }

    /// What went wrong with the settings, in words for the user.
    fn settings_problems(&self) -> Vec<SharedString> {
        let given_up = self.unsaved_settings.given_up().iter().map(|change| {
            let (choice, again) = match change {
                SettingChange::Icons(icons) => {
                    let name = icons.name();
                    (format!("The {name} icons were"), format!("click {name}"))
                }
                SettingChange::Column { status, column } => (
                    format!("The column {column} for {status} was"),
                    "choose it".into(),
                ),
                SettingChange::ColumnMove(_) => {
                    ("Your column order was".into(), "move a column".into())
                }
            };
            format!(
                "{choice} not saved, because another copy of Kitban changed that setting \
                 since. To use your choice anyway, {again} again."
            )
            .into()
        });
        let backups = self.settings_backups.iter().map(|backup| {
            let place = backup.display();
            format!("Your old settings could not be read. They were kept in {place}").into()
        });
        self.settings_error
            .iter()
            .cloned()
            .chain(given_up)
            .chain(backups)
            .collect()
    }

    /// Makes a GitHub call the work in progress, see [`Self::call`]. `done` gets
    /// every result except a rejected sign-in, which ends the sign-in.
    fn request<T: Send + 'static>(
        &mut self,
        call: impl Fn(&GitHub, &Token) -> Result<T, Error> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<T, Error>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(call) = self.call(call, cx) else {
            return self.show(Stage::SignedOut(None), cx);
        };
        self.task = cx.spawn(async move |this, cx| {
            let result = call.await;
            this.update(cx, |this, cx| match result {
                Err(error @ Error::Unauthorized) => {
                    this.end_sign_in(Some(sign_in_again(&error)), cx);
                }
                result => done(this, result, cx),
            })
            .ok();
        });
    }

    /// Runs a blocking GitHub call off the UI thread, with a fresh token.
    /// Returns `None` when nobody is signed in.
    fn call<T: Send + 'static>(
        &self,
        call: impl Fn(&GitHub, &Token) -> Result<T, Error> + Send + 'static,
        cx: &Context<Self>,
    ) -> Option<Task<Result<T, Error>>> {
        let shared = self.shared_token.clone()?;
        let github = self.github.clone();
        Some(cx.background_spawn(async move { shared.call(&github, call) }))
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
            .children(error.map(|error| {
                warning_box()
                    .id("sign-in-problem")
                    .role(Role::Alert)
                    .aria_label(error.clone())
                    .test_support()
                    .child(text(error.clone()))
            }))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        main_button("sign-in")
                            .label("Sign in with GitHub")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sign_in(Access::default(), cx);
                            })),
                    )
                    .child(
                        other_button("sample")
                            .label("Open sample data")
                            .on_click(cx.listener(|this, _, _, cx| this.open_sample(cx))),
                    ),
            )
            .child(div().max_w(px(400.)).text_color(theme::TEXT_MUTED).child(
                "Kitban asks to read your projects and organizations. To move cards it asks for \
                 more, the first time you drag one.",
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
            .when(access.move_items, |this| {
                this.child(div().max_w(px(480.)).text_color(theme::TEXT_SOFT).child(
                    "GitHub will ask you to give Kitban full access to your projects. Kitban only \
                     changes the status and place of cards you drag.",
                ))
            })
            .when(access.private_items, |this| {
                this.child(warning_box().max_w(px(480.)).child(text(
                    "GitHub has no read-only option for private repositories, so it will ask you \
                     to grant full access to them. Kitban only reads them.",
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
                            // Asking for more access keeps the earlier sign-in.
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
                    .when(self.projects_open, |this| {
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

impl Session {
    /// Draws the window with the id `seat`.
    fn render_window(
        &mut self,
        seat: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let seat = self.seats.iter().find(|known| known.id == seat);
        let shell = match &self.stage {
            Stage::Open => seat.and_then(|seat| seat.shell.clone()),
            Stage::Sample => seat.and_then(|seat| seat.sample.clone()),
            _ => None,
        };
        if let Some(shell) = shell {
            return shell.into_any_element();
        }
        let content = match &self.stage {
            // Every window has its shell before these stages show.
            Stage::Open | Stage::Sample => working("Opening"),
            Stage::Working(what) => working(what),
            Stage::SignedOut(reason) => {
                let problem = self.sign_in_problem(reason.as_ref());
                beside_the_cat(self.render_signed_out(problem.as_ref(), cx), window)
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

/// One window of Kitban. All of them show the same [`Session`].
pub struct SessionWindow {
    session: Entity<Session>,
    seat: usize,
}

impl SessionWindow {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let seat = session.update(cx, |session, cx| session.add_window(cx));
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.on_release(|this, cx| {
            let seat = this.seat;
            this.session
                .update(cx, |session, _| session.remove_window(seat));
        })
        .detach();
        Self { session, seat }
    }
}

impl SessionWindow {
    /// Opens a window of Kitban onto `session`, in front of the others.
    pub fn open(
        session: Entity<Session>,
        cx: &mut App,
    ) -> Task<gpui_kit::Result<(AnyWindowHandle, Entity<Self>)>> {
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Kitban".into()),
                ..TitleBar::title_bar_options()
            }),
            // Linux would otherwise put its own title bar above Kitban's.
            window_decorations: Some(WindowDecorations::Client),
            window_min_size: Some(size(px(640.), px(420.))),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            window.activate_window();
            cx.new(|cx| Self::new(session, cx))
        })
    }

    /// Opens a window for every later launch of Kitban, which `launches` tells
    /// of.
    pub fn open_for_launches(launches: Receiver<Request>, session: Entity<Session>, cx: &mut App) {
        cx.spawn(async move |cx| {
            while let Ok(request) = launches.recv().await {
                // A launch that stopped waiting asks again.
                if !request.take() {
                    continue;
                }
                let window = cx.update(|cx| Self::open(session.clone(), cx));
                if window.await.is_ok() {
                    request.opened();
                }
            }
        })
        .detach();
    }
}

impl Render for SessionWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let seat = self.seat;
        self.session
            .update(cx, |session, cx| session.render_window(seat, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use serde_json::json;

    use super::*;

    /// A project as GitHub has it while issue `a` is open or closed.
    fn plan(closed: bool) -> LoadedProject {
        serde_json::from_value(json!({
            "project": {
                "id": "P1",
                "title": "Plan",
                "statuses": [],
                "items": [{
                    "id": "a",
                    "kind": "Issue",
                    "title": "a",
                    "reference": "me/app#4",
                    "closed": closed,
                }],
            },
            "hidden_items": 0,
            "loaded_at": "2027-03-10T08:00:00Z",
        }))
        .unwrap()
    }

    #[gpui_kit::test]
    fn a_load_from_before_an_issue_closed_does_not_open_it_again(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        // Nothing listens there, and nothing here waits for an answer.
        let github = GitHub::with_urls("client-1", "http://127.0.0.1:9", "http://127.0.0.1:9");
        let today = jiff::civil::date(2027, 3, 10);
        let session = cx.new(|cx| Session::new(github, Files::default(), today, cx));
        session.update(cx, |this, cx| {
            let token = json!({
                "access_token": "a",
                "refresh_token": null,
                "expires_at": null,
                "private_items": false,
            });
            this.set_token(serde_json::from_value(token).unwrap(), cx);
            this.chosen = vec![ProjectSummary {
                id: ProjectId("P1".into()),
                title: "Plan".into(),
                owner: "me".into(),
            }];
            this.loaded = vec![plan(false)];
            let issue = ItemId("a".into());
            let closed = |this: &Session| this.loaded[0].project.items[0].closed;

            this.reload(&ProjectId("P1".into()));
            let early = this.next_load(cx).unwrap();
            this.finish_state_check(&issue, Ok(Some(true)), cx);
            assert!(closed(this));
            let answer = Ok(plan(false));
            this.finish_loading(
                early.project,
                early.moves_before,
                early.states_before,
                answer,
                cx,
            );
            assert!(closed(this));

            // A load that starts later knows better, for example that somebody
            // opened the issue again.
            this.reload(&ProjectId("P1".into()));
            this.finish_state_check(&issue, Ok(Some(true)), cx);
            let late = this.next_load(cx).unwrap();
            let answer = Ok(plan(false));
            this.finish_loading(
                late.project,
                late.moves_before,
                late.states_before,
                answer,
                cx,
            );
            assert!(!closed(this));
        });
    }
}
