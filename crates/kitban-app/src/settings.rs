use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{fmt, fs, io, thread};

use kitban_core::{ColumnKey, ColumnMap, ColumnOrder, ColumnPlacement};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::icons::IconSet;

/// How long a save waits for another copy of Kitban to finish its own. That
/// takes far less, unless the other copy hangs, and the window waits too.
pub(crate) const LOCK_WAIT: Duration = Duration::from_secs(1);

/// What the user has set, as kept on disk.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    /// Status name to column name.
    columns: BTreeMap<String, String>,
    /// Column names, with an empty one for the column of items without a status.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    column_order: Vec<String>,
    icons: SavedIcons,
    /// Set when Kitban starts this file over. It tells other open copies of
    /// Kitban where the old settings went, and sets a file that was started over
    /// apart from one the user mended.
    #[serde(skip_serializing_if = "Option::is_none")]
    old_settings: Option<SavedOldSettings>,
    /// Fields from a newer Kitban, kept so that saving does not drop them.
    #[serde(flatten)]
    unknown: Map<String, Value>,
}

/// What became of the settings in the file before this one.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
struct OldSettings {
    /// When this file took its place, in milliseconds since 1970.
    replaced_at: u64,
    /// The name of the copy that has them, if the Kitban that saved knew it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    copy: Option<String>,
    #[serde(flatten)]
    unknown: Map<String, Value>,
}

/// What the file says about the settings before it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged)]
enum SavedOldSettings {
    Known(OldSettings),
    /// Something from another Kitban, kept because it is no reason to give up
    /// the other settings.
    Unknown(Value),
}

fn now() -> u64 {
    let since_1970 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    since_1970.as_millis().try_into().unwrap_or(u64::MAX)
}

/// The icon set as the file names it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged)]
enum SavedIcons {
    Known(IconSet),
    /// One from a newer Kitban, kept until the user picks another.
    Unknown(String),
}

impl Default for SavedIcons {
    fn default() -> Self {
        Self::Known(IconSet::default())
    }
}

impl Settings {
    pub fn new(columns: &ColumnMap, column_order: &ColumnOrder, icons: IconSet) -> Self {
        Self {
            columns: saved_columns(columns),
            column_order: saved_order(column_order),
            icons: SavedIcons::Known(icons),
            old_settings: None,
            unknown: Map::new(),
        }
    }

    pub fn columns(&self) -> ColumnMap {
        self.columns.clone().into_iter().collect()
    }

    pub fn column_order(&self) -> ColumnOrder {
        self.column_order.iter().collect()
    }

    /// The icon set to show, which is the default for one this version does not
    /// know.
    pub fn icons(&self) -> IconSet {
        match self.icons {
            SavedIcons::Known(icons) => icons,
            SavedIcons::Unknown(_) => IconSet::default(),
        }
    }

    fn apply(&mut self, change: &SettingChange) {
        match change {
            SettingChange::Column { status, column } => {
                let mut columns = self.columns();
                columns.set(status, column);
                self.columns = saved_columns(&columns);
            }
            SettingChange::ColumnMove(moved) => {
                // The order in the file may have moves that another copy of
                // Kitban made, so it takes this one move and not the whole order.
                let mut order = self.column_order();
                order.add_missing(&moved.order);
                order.place(&moved.column, &moved.placement);
                self.column_order = saved_order(&order);
            }
            SettingChange::Icons(icons) => self.icons = SavedIcons::Known(*icons),
        }
    }

    /// Takes the setting that `change` is about from `other`.
    fn take_setting(&mut self, other: &Self, change: &SettingChange) {
        match change {
            SettingChange::Column { status, .. } => {
                let mut columns = self.columns();
                columns.set(status, other.columns().column(status));
                self.columns = saved_columns(&columns);
            }
            SettingChange::ColumnMove(_) => self.column_order.clone_from(&other.column_order),
            SettingChange::Icons(_) => self.icons = other.icons.clone(),
        }
    }

    /// Makes `changes` in turn. Column moves are left out if the columns their
    /// window knows are already in the order it shows. Making them again could
    /// end in another order, and would take a column that only another copy of
    /// Kitban placed out of its place.
    fn apply_all(&mut self, changes: &[SettingChange]) {
        let shown = changes.iter().rev().find_map(|change| match change {
            SettingChange::ColumnMove(moved) => Some(&moved.order),
            _ => None,
        });
        let moved = shown.is_some_and(|shown| {
            let mut order = self.column_order();
            order.add_missing(shown);
            let moved = order.shared_with(shown) == *shown;
            if moved {
                self.column_order = saved_order(&order);
            }
            moved
        });
        for change in changes {
            if !(moved && matches!(change, SettingChange::ColumnMove(_))) {
                self.apply(change);
            }
        }
    }

    /// Whether these settings, read from the file, leave `change` to be made,
    /// given what the file had at the last look. They do not if another copy of
    /// Kitban picked that setting since.
    fn leaves(&self, seen: &Self, change: &SettingChange) -> bool {
        let SettingChange::ColumnMove(moved) = change else {
            return self.agrees_with(seen, change);
        };
        // Other columns that moved do not stand in the way. Only the columns
        // the window knows count, and the other copy moved this one if the
        // rest are in the same order as before.
        let before = seen.column_order().shared_with(&moved.order);
        let now = self.column_order().shared_with(&moved.order);
        before == now || before.without(&moved.column) != now.without(&moved.column)
    }

    /// Whether the setting that `change` is about is the same in `other`. Of the
    /// column order, only the columns that both have count.
    fn agrees_with(&self, other: &Self, change: &SettingChange) -> bool {
        match change {
            SettingChange::Column { status, .. } => {
                self.columns().column(status) == other.columns().column(status)
            }
            SettingChange::ColumnMove(_) => {
                let (one, other) = (self.column_order(), other.column_order());
                one.shared_with(&other) == other.shared_with(&one)
            }
            SettingChange::Icons(_) => self.icons == other.icons,
        }
    }
}

fn saved_columns(columns: &ColumnMap) -> BTreeMap<String, String> {
    columns
        .iter()
        .map(|(status, column)| (status.into(), column.into()))
        .collect()
}

fn saved_order(order: &ColumnOrder) -> Vec<String> {
    order.iter().map(String::from).collect()
}

/// One setting the user picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingChange {
    Column { status: String, column: String },
    ColumnMove(ColumnMove),
    Icons(IconSet),
}

/// A column the user moved on the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnMove {
    pub column: ColumnKey,
    pub placement: ColumnPlacement,
    /// The order in the window after the move, with every column it knows.
    pub order: ColumnOrder,
}

impl SettingChange {
    /// Whether `other` is about the same setting, whatever was picked.
    fn same_setting(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Column { status: one, .. }, Self::Column { status: other, .. }) => {
                one.trim().to_lowercase() == other.trim().to_lowercase()
            }
            (Self::ColumnMove(_), Self::ColumnMove(_)) | (Self::Icons(_), Self::Icons(_)) => true,
            _ => false,
        }
    }

    /// Whether `newer` takes the place of this change, so that the user need not
    /// hear about this one. Moves of different columns both count.
    fn replaced_by(&self, newer: &Self) -> bool {
        match (self, newer) {
            (Self::ColumnMove(one), Self::ColumnMove(other)) => one.column == other.column,
            _ => self.same_setting(newer),
        }
    }
}

/// Changes to make again with the next one, because saving them failed.
#[derive(Debug, Default)]
pub struct UnsavedChanges {
    changes: Vec<SettingChange>,
    /// Later ones, picked since the file became unreadable. What the file had
    /// just before is not known, so a mended file does not show whether another
    /// setting in it is older or newer. The user's pick then wins.
    over_unreadable: Vec<SettingChange>,
    /// Changes given up for a newer choice in the file, while the window still
    /// shows them. At most one for each setting.
    given_up: Vec<SettingChange>,
    /// The settings file as last read or saved, to notice what another copy of
    /// Kitban saves after a change failed.
    seen: Settings,
    /// The last look at the file, if Kitban could not read it then.
    unreadable: Option<UnreadableLook>,
    /// Where the old settings are, until a save that works returns it.
    backup: Option<PathBuf>,
}

impl UnsavedChanges {
    /// None yet, with the settings as read at launch.
    pub fn new(seen: Settings) -> Self {
        Self {
            changes: vec![],
            over_unreadable: vec![],
            given_up: vec![],
            seen,
            unreadable: None,
            backup: None,
        }
    }

    /// None yet, with a file that could not be read at launch.
    pub fn after_unreadable(file: Unreadable) -> Self {
        Self {
            unreadable: Some(file.look),
            ..Self::default()
        }
    }

    /// The column order in the file as last read or saved. After a save, it has
    /// the moves that other copies of Kitban made too.
    pub fn saved_column_order(&self) -> ColumnOrder {
        self.seen.column_order()
    }

    /// The changes that will not be made again, because the file has a newer
    /// choice that this window does not show.
    pub fn given_up(&self) -> &[SettingChange] {
        &self.given_up
    }

    /// Takes note of what the file has now, and gives up the changes to settings
    /// that are different since the last look, but not those picked while the
    /// file was unreadable. `held` is what the window shows.
    fn see(&mut self, saved: &Settings, held: &Settings) {
        let seen = std::mem::replace(&mut self.seen, saved.clone());
        let (kept, given_up) = std::mem::take(&mut self.changes)
            .into_iter()
            .partition(|change| saved.leaves(&seen, change));
        self.changes = kept;
        self.changes.append(&mut self.over_unreadable);
        for change in given_up {
            if self.changes.iter().any(|kept| change.replaced_by(kept)) {
                continue;
            }
            self.forget_given_up(&change);
            self.given_up.push(change);
        }
        self.given_up
            .retain(|change| !saved.agrees_with(held, change));
    }

    /// What to save when the file is gone or unreadable: `held`, which is what the
    /// window shows, but with the newer choices that changes were given up for.
    fn without_given_up(&self, mut held: Settings) -> Settings {
        for change in &self.given_up {
            held.take_setting(&self.seen, change);
        }
        held
    }

    /// Adds one the user picked just now, which is the newest.
    fn add(&mut self, change: SettingChange) {
        self.forget_given_up(&change);
        if self.unreadable.is_some() {
            self.over_unreadable.push(change);
        } else {
            self.changes.push(change);
        }
    }

    /// Drops what was given up for the setting that `change` is about.
    fn forget_given_up(&mut self, change: &SettingChange) {
        self.given_up.retain(|other| !other.same_setting(change));
    }
}

/// A settings file that Kitban could not read.
#[derive(Debug)]
pub struct Unreadable {
    look: UnreadableLook,
    error: io::Error,
}

/// A look at a settings file that could not be read.
#[derive(Clone, Debug)]
struct UnreadableLook {
    /// When, in milliseconds since 1970 by this computer's clock.
    at: u64,
    /// What the file had, if that much could be read.
    content: Option<Vec<u8>>,
}

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)
    }
}

/// The settings file on this computer.
#[derive(Clone, Debug)]
pub struct SettingsFile {
    path: PathBuf,
    lock_wait: Duration,
}

impl SettingsFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock_wait: LOCK_WAIT,
        }
    }

    /// The usual place for the current user, or `None` if the system names none.
    pub fn for_user() -> Option<Self> {
        Some(Self::new(
            dirs::config_dir()?.join("kitban").join("settings.json"),
        ))
    }

    /// Reads the settings, which are the defaults before the first save.
    pub fn load(&self) -> Result<Settings, Unreadable> {
        Ok(self.read()?.unwrap_or_default())
    }

    /// Reads the settings, or `None` if there is no file.
    fn read(&self) -> Result<Option<Settings>, Unreadable> {
        let at = now();
        let content = match fs::read(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                let look = UnreadableLook { at, content: None };
                return Err(Unreadable { look, error });
            }
            Ok(content) => content,
        };
        serde_json::from_slice(&content).map(Some).map_err(|error| {
            let content = Some(content);
            let look = UnreadableLook { at, content };
            Unreadable {
                look,
                error: error.into(),
            }
        })
    }

    /// Where copy number `number` of an unreadable file goes, from 1.
    fn copy_path(&self, number: usize) -> PathBuf {
        let mut path = self.path.clone().into_os_string();
        path.push(".bad");
        if number > 1 {
            path.push(number.to_string());
        }
        path.into()
    }

    /// The copy that `old` names, if that is a name Kitban gives and it is there.
    fn copy_of(&self, old: &OldSettings) -> Option<PathBuf> {
        let name = old.copy.as_deref()?;
        let copy = self.path.with_file_name(name);
        (self.names_copy(name) && copy.is_file()).then_some(copy)
    }

    /// Whether the file that `old` came with took the place of the unreadable
    /// one seen at `look`, and is not that one mended by the user. A copy with
    /// what was seen then shows it whatever the clocks say. The clock may have
    /// been set back since the look, and another computer that shares the folder
    /// has its own. Without such a copy, the times are all there is to go by.
    fn replaced_since(&self, old: &OldSettings, look: &UnreadableLook) -> bool {
        let is_copy = || {
            let seen = look.content.as_ref()?;
            let kept = fs::read(self.copy_of(old)?).ok()?;
            Some(kept == *seen)
        };
        old.replaced_at >= look.at || is_copy() == Some(true)
    }

    /// Whether `name` is one that Kitban gives to copies of this file.
    fn names_copy(&self, name: &str) -> bool {
        name_of(&self.copy_path(1))
            .and_then(|first| name.strip_prefix(&first))
            .is_some_and(|number| number.bytes().all(|digit| digit.is_ascii_digit()))
    }

    fn has_copies(&self) -> bool {
        let entries = self.path.parent().and_then(|folder| folder.read_dir().ok());
        entries.into_iter().flatten().flatten().any(|entry| {
            let name = entry.file_name();
            name.to_str().is_some_and(|name| self.names_copy(name))
        })
    }

    /// Makes `change`, and those in `unsaved` that no newer choice replaced, to
    /// the settings in the file as they are now, which another copy of Kitban
    /// may have saved. Those picked while the file was unreadable are made to a
    /// mended one whatever it has. Other copies wait until this is done. If the
    /// file is missing or unreadable, they are made to `held` instead, with the newer
    /// choices that earlier changes were given up for, after a backup of an
    /// unreadable one. Returns where that backup is once the unreadable file
    /// is gone, also if an earlier call made it or another copy of Kitban did,
    /// but not if the user mended the file. After an error, `unsaved` has
    /// `change` too.
    pub fn change(
        &self,
        change: SettingChange,
        unsaved: &mut UnsavedChanges,
        held: Settings,
    ) -> io::Result<Option<PathBuf>> {
        let lock = lock(&self.path, self.lock_wait);
        let saved = self.read();
        match &saved {
            Ok(Some(saved)) => {
                if let Some(look) = unsaved.unreadable.take() {
                    let replaced = match &saved.old_settings {
                        Some(SavedOldSettings::Known(old)) if self.replaced_since(old, &look) => {
                            Some(old)
                        }
                        _ => None,
                    };
                    if replaced.is_some() {
                        // Another copy of Kitban saved it after those were picked.
                        unsaved.changes.append(&mut unsaved.over_unreadable);
                    }
                    // Otherwise the user mended the file, and needs no copy.
                    unsaved.backup = replaced
                        .and_then(|old| self.copy_of(old).or_else(|| unsaved.backup.take()));
                }
                unsaved.see(saved, &held);
            }
            Ok(None) => {}
            Err(file) => unsaved.unreadable = Some(file.look.clone()),
        }
        unsaved.add(change);
        let _lock = lock?;
        let still_there = saved.is_err();
        if still_there {
            unsaved.backup = self.back_up().map_err(|error| {
                let problem = format!("the unreadable file could not be backed up: {error}");
                io::Error::new(error.kind(), problem)
            })?;
        }
        let mut settings = saved.ok().flatten().unwrap_or_else(|| {
            // Another open Kitban may know of a copy that this one does not.
            let has_copy = unsaved.backup.is_some() || self.has_copies();
            Settings {
                old_settings: has_copy.then(|| {
                    SavedOldSettings::Known(OldSettings {
                        replaced_at: now(),
                        copy: unsaved.backup.as_deref().and_then(name_of),
                        unknown: Map::new(),
                    })
                }),
                ..unsaved.without_given_up(held.clone())
            }
        });
        settings.apply_all(&[&unsaved.changes[..], &unsaved.over_unreadable].concat());
        if let Err(error) = self.save(&settings) {
            let Some(backup) = &unsaved.backup else {
                return Err(error);
            };
            let place = backup.display();
            let problem = if still_there {
                format!("{error}. The unreadable file is still there, with a copy in {place}")
            } else {
                format!("{error}. Your old settings could not be read. They were kept in {place}")
            };
            return Err(io::Error::new(error.kind(), problem));
        }
        unsaved.changes.clear();
        unsaved.over_unreadable.clear();
        unsaved.see(&settings, &held);
        unsaved.unreadable = None;
        // The user may have deleted it since.
        Ok(unsaved.backup.take().filter(|backup| backup.is_file()))
    }

    fn save(&self, settings: &Settings) -> io::Result<()> {
        let content = serde_json::to_vec_pretty(settings)?;
        replace_locked(&self.path, |draft| write_to_disk(draft, &content))
    }

    /// Copies the file to `settings.json.bad` beside it, or to `.bad2` and so on
    /// when other copies are there, and returns where the copy is. Makes none if
    /// there is no file, or if one of those copies is the same. A link is not a
    /// copy.
    fn back_up(&self) -> io::Result<Option<PathBuf>> {
        let content = match fs::read(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            content => content?,
        };
        let mut number = 1;
        let (path, mut copy) = loop {
            let path = self.copy_path(number);
            match fs::File::create_new(&path) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    // A link may lead back to the file that is about to be replaced.
                    let is_file = fs::symlink_metadata(&path).is_ok_and(|entry| entry.is_file());
                    if is_file && fs::read(&path).is_ok_and(|earlier| earlier == content) {
                        return Ok(Some(path));
                    }
                    number += 1;
                }
                copy => break (path, copy?),
            }
        };
        let written = copy.write_all(&content).and_then(|()| copy.sync_all());
        if let Err(error) = written {
            // Half a copy is no use, and the original is still there.
            drop(copy);
            let _ = fs::remove_file(path);
            return Err(error);
        }
        Ok(Some(path))
    }
}

fn name_of(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_string_lossy().into_owned())
}

/// Keeps other copies of Kitban from saving the file at `path` until the result
/// is dropped. The lock is on an empty file beside it, which stays there, because
/// a save swaps the file itself for another. `None` means that there is no way to
/// lock it, where saving without a lock is better than not saving.
pub(crate) fn lock(path: &Path, wait: Duration) -> io::Result<Option<fs::File>> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let opened = fs::File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path.with_extension("json.lock"));
    // It may belong to another user, who ran Kitban with this one's folders.
    let Ok(file) = opened else { return Ok(None) };
    let locked = wait_for_lock(|| file.try_lock(), wait)?;
    Ok(locked.then_some(file))
}

/// Whether `try_lock` got the lock, or `false` if locking does not work there. An
/// error means that someone else held it for all of `wait`.
fn wait_for_lock(
    try_lock: impl Fn() -> Result<(), fs::TryLockError>,
    wait: Duration,
) -> io::Result<bool> {
    let give_up = Instant::now() + wait;
    loop {
        match try_lock() {
            Ok(()) => return Ok(true),
            // Systems report a missing lock service in many ways.
            Err(fs::TryLockError::Error(_)) => return Ok(false),
            Err(fs::TryLockError::WouldBlock) if Instant::now() >= give_up => {
                let problem = "another copy of Kitban is still saving";
                return Err(io::Error::new(io::ErrorKind::TimedOut, problem));
            }
            Err(fs::TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(5)),
        }
    }
}

/// Where a save of the file at `path` writes before it swaps. A failed save can
/// leave it there.
pub(crate) fn draft_of(path: &Path) -> PathBuf {
    path.with_extension("json.new")
}

/// Has `write` fill a file beside the old one, and swaps it in if that worked. The
/// caller holds the lock.
pub(crate) fn replace_locked(
    path: &Path,
    write: impl FnOnce(fs::File) -> io::Result<()>,
) -> io::Result<()> {
    let draft = draft_of(path);
    // One may be left from a crash. It may also be a link, and writing through
    // that would change another file.
    match fs::remove_file(&draft) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        removed => removed?,
    }
    write(fs::File::create_new(&draft)?)?;
    fs::rename(draft, path)
}

pub(crate) fn write_to_disk(mut file: fs::File, content: &[u8]) -> io::Result<()> {
    file.write_all(content)?;
    // Some file systems can keep the rename but lose content not yet on disk.
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(text: &str) -> Settings {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        fs::write(&path, text).unwrap();
        SettingsFile::new(path).load().unwrap()
    }

    #[test]
    fn a_file_without_a_known_icon_set_gives_cats_and_keeps_its_columns() {
        let before_icons = load(r#"{"columns": {"Backlog": "Todo"}}"#);
        assert_eq!(before_icons.icons(), IconSet::Cat);
        assert!(!before_icons.columns.is_empty());
        let from_later = load(r#"{"columns": {"Backlog": "Todo"}, "icons": "neon"}"#);
        assert_eq!(from_later.icons(), IconSet::Cat);
        assert_eq!(from_later.columns, before_icons.columns);
    }

    #[test]
    fn every_icon_set_is_saved_as_itself() {
        let folder = tempfile::tempdir().unwrap();
        let file = SettingsFile::new(folder.path().join("settings.json"));
        for icons in IconSet::ALL {
            let settings = Settings::new(&ColumnMap::default(), &ColumnOrder::default(), icons);
            file.save(&settings).unwrap();
            assert_eq!(file.load().unwrap(), settings);
        }
    }

    /// Fails to save `change` over each of `during`, in turn, then saves an
    /// unrelated column over `after`. Returns the settings that leaves.
    fn retry(change: SettingChange, at_launch: &str, during: &[&str], after: &str) -> Settings {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        let file = SettingsFile::new(&path);
        let mut unsaved = UnsavedChanges::new(load(at_launch));
        let unrelated = |status: &str| SettingChange::Column {
            status: status.into(),
            column: "Elsewhere".into(),
        };

        // A folder where a save writes its draft makes the save fail.
        let draft = folder.path().join("settings.json.new");
        fs::create_dir(&draft).unwrap();
        let mut next = change;
        for text in during {
            fs::write(&path, text).unwrap();
            let failed = file.change(next, &mut unsaved, Settings::default());
            assert!(failed.is_err());
            next = unrelated("first");
        }
        fs::remove_dir(&draft).unwrap();

        fs::write(&path, after).unwrap();
        file.change(unrelated("last"), &mut unsaved, Settings::default())
            .unwrap();
        assert!(unsaved.changes.is_empty() && unsaved.over_unreadable.is_empty());
        let settings = file.load().unwrap();
        assert_eq!(settings.columns().column("last"), "Elsewhere");
        assert_eq!(unsaved.seen, settings);
        settings
    }

    #[test]
    fn a_retry_leaves_a_newer_column_alone() {
        let change = SettingChange::Column {
            status: "Ready".into(),
            column: "Todo".into(),
        };
        let before = r#"{"columns": {"Ready": "Doing"}}"#;
        for (after, column) in [
            (r#"{"columns": {"Ready": "Done"}}"#, "Done"),
            // Back in a column of its own.
            (r#"{"columns": {}}"#, "Ready"),
            // The same choice, as Kitban writes it, with one for another status.
            (r#"{"columns": {"ready": "Doing", "idea": "Done"}}"#, "Todo"),
        ] {
            let settings = retry(change.clone(), before, &[before], after);
            assert_eq!(settings.columns().column("Ready"), column, "{after}");
        }
    }

    fn order(names: &[&str]) -> ColumnOrder {
        names.iter().collect()
    }

    /// Moves `column` before `anchor` in the order a window shows, and returns
    /// the change that the window then saves.
    fn move_before(shown: &mut ColumnOrder, column: &str, anchor: &str) -> SettingChange {
        let column = ColumnKey::Status(column.into());
        let placement = ColumnPlacement::Before(ColumnKey::Status(anchor.into()));
        assert!(shown.place(&column, &placement));
        SettingChange::ColumnMove(ColumnMove {
            column,
            placement,
            order: shown.clone(),
        })
    }

    #[test]
    fn a_retried_column_move_gives_way_only_to_a_newer_place_for_that_column() {
        let before = r#"{"column_order": ["todo", "doing", "done"]}"#;
        let change = move_before(&mut order(&["todo", "doing", "done"]), "done", "todo");
        for (after, kept) in [
            (before, ["done", "todo", "doing"].as_slice()),
            // Another copy placed a column this window has never seen.
            (
                r#"{"column_order": ["todo", "ready", "doing", "done"]}"#,
                &["done", "todo", "ready", "doing"],
            ),
            // It moved another column.
            (
                r#"{"column_order": ["doing", "todo", "done"]}"#,
                &["doing", "done", "todo"],
            ),
            // It moved the same one, which is the newer choice.
            (
                r#"{"column_order": ["todo", "done", "doing"]}"#,
                &["todo", "done", "doing"],
            ),
        ] {
            let settings = retry(change.clone(), before, &[before], after);
            assert_eq!(settings.column_order, kept, "{after}");
        }
    }

    /// A copy of Kitban that shows `shown` and has read the settings file.
    struct Copy {
        shown: ColumnOrder,
        unsaved: UnsavedChanges,
    }

    impl Copy {
        fn open(file: &SettingsFile, columns: &[&str]) -> Self {
            let seen = file.load().unwrap();
            let mut shown = seen.column_order();
            shown.add_missing(&order(columns));
            let unsaved = UnsavedChanges::new(seen);
            Self { shown, unsaved }
        }

        /// Moves a column as the window does, which then shows what was saved.
        fn drag(&mut self, file: &SettingsFile, column: &str, anchor: &str) -> io::Result<()> {
            let change = move_before(&mut self.shown, column, anchor);
            let held = Settings::new(&ColumnMap::default(), &self.shown, IconSet::default());
            file.change(change, &mut self.unsaved, held)?;
            self.shown = self.unsaved.saved_column_order();
            Ok(())
        }
    }

    const SAMPLE: [&str; 4] = ["todo", "in progress", "in review", "done"];

    #[test]
    fn moves_of_different_columns_in_two_copies_are_both_kept() {
        for (written, both) in [
            (None, ["done", "todo", "in review", "in progress"]),
            (
                Some(r#"{"column_order": ["in progress", "todo"]}"#),
                ["in review", "in progress", "done", "todo"],
            ),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let file = SettingsFile::new(folder.path().join("settings.json"));
            if let Some(written) = written {
                fs::write(&file.path, written).unwrap();
            }
            let mut first = Copy::open(&file, &SAMPLE);
            let mut second = Copy::open(&file, &SAMPLE);
            second.drag(&file, "done", "todo").unwrap();
            first.drag(&file, "in review", "in progress").unwrap();
            let saved = file.load().unwrap().column_order();
            assert_eq!(saved, order(&both));
            // The copy that saved last shows both moves.
            assert_eq!(first.shown, saved);
            assert!(first.unsaved.given_up().is_empty());
        }
    }

    #[test]
    fn a_column_only_another_copy_placed_is_taken_over_with_a_move() {
        let folder = tempfile::tempdir().unwrap();
        let file = SettingsFile::new(folder.path().join("settings.json"));
        let mut copy = Copy::open(&file, &["todo", "done"]);
        fs::write(&file.path, r#"{"column_order": ["ready", "todo", "done"]}"#).unwrap();
        copy.drag(&file, "done", "todo").unwrap();
        assert_eq!(copy.shown, order(&["ready", "done", "todo"]));
        assert_eq!(file.load().unwrap().column_order(), copy.shown);
    }

    #[test]
    fn moves_made_while_saving_fails_are_all_kept() {
        let before = r#"{"column_order": ["a", "b", "c", "d"]}"#;
        for (meanwhile, kept) in [
            (before, ["c", "b", "a", "d"]),
            // Another copy moved a column that this one left alone.
            (
                r#"{"column_order": ["d", "a", "b", "c"]}"#,
                ["a", "d", "c", "b"],
            ),
            // It made the same moves. Making both again would give a, c, b.
            (
                r#"{"column_order": ["c", "b", "a", "d"]}"#,
                ["c", "b", "a", "d"],
            ),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let file = SettingsFile::new(folder.path().join("settings.json"));
            fs::write(&file.path, before).unwrap();
            let mut copy = Copy::open(&file, &[]);
            // A folder where a save writes its draft makes the save fail.
            let draft = folder.path().join("settings.json.new");
            fs::create_dir(&draft).unwrap();
            copy.drag(&file, "a", "d").unwrap_err();
            copy.drag(&file, "c", "b").unwrap_err();
            assert_eq!(copy.shown, order(&["c", "b", "a", "d"]));
            assert_eq!(fs::read_to_string(&file.path).unwrap(), before);
            fs::remove_dir(&draft).unwrap();

            fs::write(&file.path, meanwhile).unwrap();
            let icons = SettingChange::Icons(IconSet::Color);
            let held = Settings::new(&ColumnMap::default(), &copy.shown, IconSet::Color);
            file.change(icons, &mut copy.unsaved, held).unwrap();
            assert_eq!(file.load().unwrap().column_order(), order(&kept));
            assert!(copy.unsaved.given_up().is_empty(), "{meanwhile}");
        }
    }

    #[test]
    fn a_move_that_is_in_the_file_is_not_given_up_for_a_column_placed_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let file = SettingsFile::new(folder.path().join("settings.json"));
        fs::write(&file.path, r#"{"column_order": ["todo", "done"]}"#).unwrap();
        let mut copy = Copy::open(&file, &[]);
        let draft = folder.path().join("settings.json.new");
        fs::create_dir(&draft).unwrap();
        copy.drag(&file, "done", "todo").unwrap_err();

        // Another copy made the same move, and placed a column of its own.
        let newer = r#"{"column_order": ["done", "ready", "todo"]}"#;
        fs::write(&file.path, newer).unwrap();
        let held = Settings::new(&ColumnMap::default(), &copy.shown, IconSet::Color);
        let icons = SettingChange::Icons(IconSet::Color);
        assert!(
            file.change(icons.clone(), &mut copy.unsaved, held.clone())
                .is_err()
        );
        assert!(copy.unsaved.given_up().is_empty());
        fs::remove_dir(&draft).unwrap();
        file.change(icons, &mut copy.unsaved, held).unwrap();
        assert!(copy.unsaved.given_up().is_empty());
        assert_eq!(file.load().unwrap().column_order, ["done", "ready", "todo"]);
    }

    #[test]
    fn a_newer_choice_seen_during_failures_ends_the_retry() {
        let change = SettingChange::Icons(IconSet::Color);
        let cat = r#"{"icons": "cat"}"#;
        let solid = r#"{"icons": "solid"}"#;
        // The other copy went back to cats, which is still its newer choice.
        let settings = retry(change.clone(), cat, &[cat, solid], cat);
        assert_eq!(settings.icons(), IconSet::Cat);
        let settings = retry(change, cat, &[cat, cat], cat);
        assert_eq!(settings.icons(), IconSet::Color);
    }

    #[test]
    fn a_change_is_newer_than_what_was_saved_before_it() {
        let change = SettingChange::Icons(IconSet::Color);
        let cat = r#"{"icons": "cat"}"#;
        let solid = r#"{"icons": "solid"}"#;
        let settings = retry(change, cat, &[solid], solid);
        assert_eq!(settings.icons(), IconSet::Color);
    }

    #[test]
    fn a_pick_over_unreadable_settings_wins_when_the_file_is_mended() {
        let change = SettingChange::Icons(IconSet::Color);
        let solid = r#"{"icons": "solid"}"#;
        let cat = r#"{"icons": "cat"}"#;
        // The mended file has what was last read, or what another copy saved
        // before the file became unreadable.
        for (after, during) in [
            (solid, ["{ oops"].as_slice()),
            (cat, &["{ oops"]),
            (cat, &["{ oops", "{ still"]),
        ] {
            let settings = retry(change.clone(), solid, during, after);
            assert_eq!(settings.icons(), IconSet::Color, "{after} {during:?}");
        }
        // Another copy picked Cat after this one saw the mended file.
        let settings = retry(change, solid, &["{ oops", solid], cat);
        assert_eq!(settings.icons(), IconSet::Cat);
    }

    #[test]
    fn a_pick_made_before_the_file_became_unreadable_gives_way_to_a_newer_one() {
        let change = SettingChange::Icons(IconSet::Color);
        let cat = r#"{"icons": "cat"}"#;
        let solid = r#"{"icons": "solid"}"#;
        let settings = retry(change.clone(), cat, &[cat, "{ oops"], solid);
        assert_eq!(settings.icons(), IconSet::Solid);
        let settings = retry(change, cat, &[cat, "{ oops"], cat);
        assert_eq!(settings.icons(), IconSet::Color);
    }

    #[test]
    fn a_pick_over_settings_unreadable_at_launch_wins_when_the_file_is_mended() {
        let solid = r#"{"icons": "solid"}"#;
        let newer = r#"{"icons": "cat"}"#;
        // Whether another copy started the file over instead, after the pick.
        for replaced in [false, true] {
            // Whether a save failed over the readable file before another copy
            // picked Cat.
            for seen_mended in [false, true] {
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("settings.json");
                let file = SettingsFile::new(&path);
                fs::write(&path, "{ oops").unwrap();
                let mut unsaved = UnsavedChanges::after_unreadable(file.load().unwrap_err());
                let held = Settings {
                    icons: SavedIcons::Known(IconSet::Color),
                    ..Settings::default()
                };
                let mut change = |change| file.change(change, &mut unsaved, held.clone());
                let unrelated = || SettingChange::Column {
                    status: "Ready".into(),
                    column: "Todo".into(),
                };

                // A folder where a save writes its draft makes the save fail.
                let draft = folder.path().join("settings.json.new");
                fs::create_dir(&draft).unwrap();
                change(SettingChange::Icons(IconSet::Color)).unwrap_err();
                let mended = if replaced {
                    let old = serde_json::json!({"replaced_at": now()});
                    serde_json::json!({"icons": "solid", "old_settings": old}).to_string()
                } else {
                    solid.into()
                };
                fs::write(&path, mended).unwrap();
                if seen_mended {
                    change(unrelated()).unwrap_err();
                    fs::write(&path, newer).unwrap();
                }
                fs::remove_dir(&draft).unwrap();
                change(unrelated()).unwrap();

                let (icons, given_up) = match (replaced, seen_mended) {
                    (false, false) => (IconSet::Color, 0),
                    (true, false) => (IconSet::Solid, 1),
                    (_, true) => (IconSet::Cat, 1),
                };
                let settings = file.load().unwrap();
                assert_eq!(settings.icons(), icons, "{replaced} {seen_mended}");
                assert_eq!(settings.columns().column("Ready"), "Todo");
                assert_eq!(unsaved.given_up().len(), given_up);
            }
        }
    }

    #[test]
    fn a_pick_made_again_over_unreadable_settings_is_not_reported_as_given_up() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        let file = SettingsFile::new(&path);
        let mut unsaved = UnsavedChanges::new(Settings::default());
        // A folder where a save writes its draft makes the save fail.
        fs::create_dir(folder.path().join("settings.json.new")).unwrap();
        let held = Settings {
            icons: SavedIcons::Known(IconSet::Color),
            ..Settings::default()
        };
        let icons = SettingChange::Icons(IconSet::Color);
        let column = SettingChange::Column {
            status: "Ready".into(),
            column: "Todo".into(),
        };
        for (text, change) in [
            (r#"{"icons": "cat"}"#, icons.clone()),
            ("{ oops", icons.clone()),
            (r#"{"icons": "solid"}"#, column.clone()),
        ] {
            fs::write(&path, text).unwrap();
            file.change(change, &mut unsaved, held.clone()).unwrap_err();
        }
        assert!(unsaved.given_up().is_empty());
        assert_eq!(unsaved.changes, [icons, column]);
    }

    #[test]
    fn a_change_is_given_up_until_the_window_and_the_file_agree() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        let file = SettingsFile::new(&path);
        let draft = folder.path().join("settings.json.new");
        let ready = |status: &str, column: &str| SettingChange::Column {
            status: status.into(),
            column: column.into(),
        };
        let before = r#"{"columns": {}, "column_order": ["todo", "doing", "done"]}"#;
        // Another copy moved "done" too, to another place.
        let newer = r#"{"columns": {"ready": "Done"}, "icons": "solid",
            "column_order": ["todo", "done", "ready", "doing"]}"#;
        let mut dragged = order(&["todo", "doing", "done"]);
        let picked = [
            ready("Ready", "Todo"),
            move_before(&mut dragged, "done", "todo"),
            SettingChange::Icons(IconSet::Color),
        ];
        // What a window shows after each pick.
        let shown = |changes: &[SettingChange]| {
            let mut held = load(before);
            changes.iter().for_each(|change| held.apply(change));
            held
        };
        let fail_all = || {
            let mut unsaved = UnsavedChanges::new(load(before));
            fs::write(&path, before).unwrap();
            fs::create_dir(&draft).unwrap();
            for (index, change) in picked.iter().enumerate() {
                let held = shown(&picked[..=index]);
                assert!(file.change(change.clone(), &mut unsaved, held).is_err());
            }
            assert!(unsaved.given_up().is_empty());
            unsaved
        };
        let other = ready("Idea", "Todo");
        let held = shown(&[&picked[..], std::slice::from_ref(&other)].concat());

        // A save that fails gives them up too.
        let mut unsaved = fail_all();
        fs::write(&path, newer).unwrap();
        assert!(
            file.change(other.clone(), &mut unsaved, held.clone())
                .is_err()
        );
        assert_eq!(unsaved.given_up(), picked);
        fs::remove_dir(&draft).unwrap();
        file.change(other.clone(), &mut unsaved, held.clone())
            .unwrap();
        assert_eq!(unsaved.given_up(), picked);

        // Losing the file does not bring them back.
        let kept = file.load().unwrap();
        for lost in [None, Some("{ oops")] {
            match lost {
                Some(text) => fs::write(&path, text).unwrap(),
                None => fs::remove_file(&path).unwrap(),
            }
            file.change(other.clone(), &mut unsaved, held.clone())
                .unwrap();
            let saved = file.load().unwrap();
            assert_eq!(saved.columns, kept.columns, "{lost:?}");
            assert_eq!(saved.column_order, kept.column_order, "{lost:?}");
            assert_eq!(saved.icons, kept.icons, "{lost:?}");
            assert_eq!(unsaved.given_up(), picked, "{lost:?}");
        }

        // Picking a setting again settles that one only.
        let again = ready("ready", "Doing");
        file.change(again, &mut unsaved, held.clone()).unwrap();
        assert_eq!(unsaved.given_up(), &picked[1..]);
        let again = move_before(&mut dragged, "doing", "done");
        file.change(again, &mut unsaved, held.clone()).unwrap();
        assert_eq!(unsaved.given_up(), &picked[2..]);

        // The newer choice is the same one, so nothing was lost.
        let mut unsaved = fail_all();
        fs::remove_dir(&draft).unwrap();
        fs::write(&path, serde_json::to_string(&shown(&picked)).unwrap()).unwrap();
        file.change(other, &mut unsaved, held).unwrap();
        assert!(unsaved.given_up().is_empty());
    }

    #[test]
    fn a_backup_never_replaces_an_earlier_one() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        let file = SettingsFile::new(&path);
        assert_eq!(file.back_up().unwrap(), None);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
        for (content, name) in [
            ("first", "settings.json.bad"),
            ("second", "settings.json.bad2"),
            ("second", "settings.json.bad2"),
        ] {
            fs::write(&path, content).unwrap();
            assert_eq!(file.back_up().unwrap(), Some(folder.path().join(name)));
        }
        let read = |name| fs::read_to_string(folder.path().join(name)).unwrap();
        assert_eq!(read("settings.json.bad"), "first");
        assert_eq!(read("settings.json.bad2"), "second");
        let files = fs::read_dir(folder.path()).unwrap().count();
        assert_eq!(files, 3, "the same content is copied once");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_the_settings_is_not_a_backup() {
        let unreadable = r#"{"columns": {"Backlog": "Todo"}"#;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        let link = folder.path().join("settings.json.bad");
        fs::write(&path, unreadable).unwrap();
        std::os::unix::fs::symlink("settings.json", &link).unwrap();
        let file = SettingsFile::new(&path);
        let change = SettingChange::Icons(IconSet::Color);
        let mut unsaved = UnsavedChanges::default();
        let backup = file
            .change(change, &mut unsaved, Settings::default())
            .unwrap();
        let copy = folder.path().join("settings.json.bad2");
        assert_eq!(backup.as_ref(), Some(&copy));
        assert_eq!(fs::read_to_string(copy).unwrap(), unreadable);
        assert_eq!(file.load().unwrap().icons(), IconSet::Color);
        assert!(fs::symlink_metadata(link).unwrap().is_symlink());
    }

    #[test]
    fn only_a_replacement_since_the_last_look_leads_to_a_copy() {
        const COPY: &str = "settings.json.bad";
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        let file = SettingsFile::new(&path);
        fs::write(folder.path().join(COPY), "{ earlier").unwrap();
        fs::write(folder.path().join("other"), "not a copy").unwrap();
        let outside = tempfile::tempdir().unwrap();
        let outside = outside.path().join(COPY);
        fs::write(&outside, "not a copy").unwrap();
        for (later, name, named) in [
            (true, COPY, true),
            // From an earlier replacement, in a file the user mended.
            (false, COPY, false),
            // The user deleted the copy.
            (true, "settings.json.bad2", false),
            // Not names that Kitban gives.
            (true, "other", false),
            (true, "settings.json.bad/../other", false),
            (true, outside.to_str().unwrap(), false),
        ] {
            fs::write(&path, "{ oops").unwrap();
            let unreadable = file.load().unwrap_err();
            let replaced_at = if later {
                unreadable.look.at
            } else {
                unreadable.look.at - 1
            };
            let mut unsaved = UnsavedChanges::after_unreadable(unreadable);
            let old = serde_json::json!({"replaced_at": replaced_at, "copy": name});
            let text = serde_json::json!({"old_settings": old}).to_string();
            fs::write(&path, text).unwrap();
            let icons = SettingChange::Icons(IconSet::Color);
            let found = file
                .change(icons, &mut unsaved, Settings::default())
                .unwrap();
            let expected = named.then(|| folder.path().join(COPY));
            assert_eq!(found, expected, "{later} {name}");
        }
    }

    #[test]
    fn a_replacement_is_noticed_when_the_clock_went_back_since_the_last_look() {
        const COPY: &str = "settings.json.bad";
        // What the copy has, and whether the file was started over: with a copy
        // of what was last seen it was, and otherwise the user mended it.
        for (kept, replaced) in [("{ oops", true), ("{ earlier", false)] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("settings.json");
            let file = SettingsFile::new(&path);
            fs::write(&path, "{ oops").unwrap();
            let unreadable = file.load().unwrap_err();
            // The Kitban that saved next went by a clock an hour behind.
            let replaced_at = unreadable.look.at - 60 * 60 * 1000;
            let mut unsaved = UnsavedChanges::after_unreadable(unreadable);
            fs::write(folder.path().join(COPY), kept).unwrap();
            let old = serde_json::json!({"replaced_at": replaced_at, "copy": COPY});
            let text = serde_json::json!({"icons": "solid", "old_settings": old}).to_string();
            fs::write(&path, text).unwrap();

            let icons = SettingChange::Icons(IconSet::Color);
            let found = file
                .change(icons, &mut unsaved, Settings::default())
                .unwrap();
            assert_eq!(found, replaced.then(|| folder.path().join(COPY)), "{kept}");
        }
    }

    #[test]
    fn a_pick_over_unreadable_settings_gives_way_to_a_replacement_by_a_clock_behind() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        let file = SettingsFile::new(&path);
        fs::write(&path, "{ oops").unwrap();
        let unreadable = file.load().unwrap_err();
        let replaced_at = unreadable.look.at - 60 * 60 * 1000;
        let mut unsaved = UnsavedChanges::after_unreadable(unreadable);
        let held = Settings {
            icons: SavedIcons::Known(IconSet::Color),
            ..Settings::default()
        };
        // A folder where a save writes its draft makes the save fail.
        let draft = folder.path().join("settings.json.new");
        fs::create_dir(&draft).unwrap();
        file.change(
            SettingChange::Icons(IconSet::Color),
            &mut unsaved,
            held.clone(),
        )
        .unwrap_err();
        fs::remove_dir(&draft).unwrap();

        // Another Kitban starts the file over and picks Solid.
        let old = serde_json::json!({"replaced_at": replaced_at, "copy": "settings.json.bad"});
        let text = serde_json::json!({"icons": "solid", "old_settings": old}).to_string();
        fs::write(&path, text).unwrap();
        let unrelated = SettingChange::Column {
            status: "Ready".into(),
            column: "Todo".into(),
        };
        let found = file.change(unrelated, &mut unsaved, held).unwrap();

        assert_eq!(found, Some(folder.path().join("settings.json.bad")));
        assert_eq!(file.load().unwrap().icons(), IconSet::Solid);
        assert_eq!(unsaved.given_up().len(), 1);
    }

    #[test]
    fn an_unexpected_note_on_the_old_settings_is_kept_with_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        let file = SettingsFile::new(&path);
        for note in [
            serde_json::json!("settings.json.bad"),
            serde_json::json!({"copy": "settings.json.bad"}),
            serde_json::json!({"replaced_at": 1.5}),
            serde_json::json!({"replaced_at": 1, "reason": "from a newer Kitban"}),
        ] {
            let text = serde_json::json!({"columns": {"Ready": "Todo"}, "old_settings": note});
            fs::write(&path, text.to_string()).unwrap();
            let mut unsaved = UnsavedChanges::new(file.load().unwrap());
            let icons = SettingChange::Icons(IconSet::Color);
            let backup = file.change(icons, &mut unsaved, Settings::default());
            assert_eq!(backup.unwrap(), None);
            assert_eq!(file.load().unwrap().columns().column("Ready"), "Todo");
            let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(saved["old_settings"], note);
        }
    }

    #[test]
    fn a_copy_is_named_only_while_it_is_there() {
        for deleted in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("settings.json");
            let file = SettingsFile::new(&path);
            let icons = || SettingChange::Icons(IconSet::Color);
            let earlier = folder.path().join("settings.json.bad");
            fs::write(&earlier, "{ earlier").unwrap();
            fs::write(&path, "{ oops").unwrap();
            let mut unsaved = UnsavedChanges::after_unreadable(file.load().unwrap_err());
            // A folder where a save writes its draft makes the save fail.
            let draft = folder.path().join("settings.json.new");
            fs::create_dir(&draft).unwrap();
            file.change(icons(), &mut unsaved, Settings::default())
                .unwrap_err();
            fs::remove_dir(&draft).unwrap();
            fs::remove_file(&path).unwrap();
            fs::remove_file(&earlier).unwrap();

            // Another Kitban, which never saw the old settings, saves first.
            let mut other = UnsavedChanges::new(file.load().unwrap());
            file.change(icons(), &mut other, Settings::default())
                .unwrap();
            let copy = folder.path().join("settings.json.bad2");
            if deleted {
                fs::remove_file(&copy).unwrap();
            }
            let found = file
                .change(icons(), &mut unsaved, Settings::default())
                .unwrap();
            assert_eq!(found, (!deleted).then_some(copy));
        }
    }

    #[test]
    fn changes_saved_by_several_copies_at_once_are_all_kept() {
        const COPIES: usize = 4;
        const CHANGES: usize = 5;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kitban/settings.json");
        let status = |copy, number| format!("status {copy}-{number}");
        let start = std::sync::Barrier::new(COPIES);
        std::thread::scope(|scope| {
            for copy in 0..COPIES {
                let start = &start;
                // Long enough for all of them in turn on a slow disk.
                let file = SettingsFile {
                    path: path.clone(),
                    lock_wait: Duration::from_secs(60),
                };
                scope.spawn(move || {
                    let mut unsaved = UnsavedChanges::default();
                    start.wait();
                    for number in 0..CHANGES {
                        let change = SettingChange::Column {
                            status: status(copy, number),
                            column: "Todo".into(),
                        };
                        let backup = file.change(change, &mut unsaved, Settings::default());
                        assert_eq!(backup.unwrap(), None);
                        // Reading never finds half a file.
                        file.load().unwrap();
                    }
                });
            }
        });
        let columns = SettingsFile::new(&path).load().unwrap().columns();
        for copy in 0..COPIES {
            for number in 0..CHANGES {
                let status = status(copy, number);
                assert_eq!(columns.column(&status), "Todo", "{status}");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_save_does_not_write_through_a_link_at_the_drafts_name() {
        let unreadable = r#"{"columns": {"Backlog": "Todo"}"#;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        fs::write(&path, unreadable).unwrap();
        let draft = folder.path().join("settings.json.new");
        std::os::unix::fs::symlink("settings.json.bad", draft).unwrap();
        let file = SettingsFile::new(&path);
        let change = SettingChange::Icons(IconSet::Color);
        let backup = file
            .change(change, &mut UnsavedChanges::default(), Settings::default())
            .unwrap()
            .unwrap();
        assert_eq!(backup, folder.path().join("settings.json.bad"));
        assert_eq!(fs::read_to_string(backup).unwrap(), unreadable);
        assert!(fs::symlink_metadata(&path).unwrap().is_file());
        assert_eq!(file.load().unwrap().icons(), IconSet::Color);
    }

    #[test]
    fn a_change_that_could_not_lock_the_file_is_saved_with_the_next() {
        let folder = tempfile::tempdir().unwrap();
        let file = SettingsFile::new(folder.path().join("settings.json"));
        let mut unsaved = UnsavedChanges::default();
        let held = lock(&file.path, Duration::ZERO).unwrap();
        assert!(held.is_some());
        let icons = SettingChange::Icons(IconSet::Color);
        let error = file
            .change(icons, &mut unsaved, Settings::default())
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        drop(held);
        let column = SettingChange::Column {
            status: "Ready".into(),
            column: "Todo".into(),
        };
        file.change(column, &mut unsaved, Settings::default())
            .unwrap();
        let settings = file.load().unwrap();
        assert_eq!(settings.icons(), IconSet::Color);
        assert_eq!(settings.columns().column("Ready"), "Todo");
    }

    #[test]
    fn a_save_goes_ahead_where_locks_do_not_work() {
        // "No locks available", as Linux says it, which has no kind of its own.
        let refused = || Err(fs::TryLockError::Error(io::Error::from_raw_os_error(37)));
        assert!(!wait_for_lock(refused, Duration::ZERO).unwrap());

        // A folder with the name of the lock file cannot be opened as one.
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        fs::create_dir(folder.path().join("settings.json.lock")).unwrap();
        assert!(lock(&path, LOCK_WAIT).unwrap().is_none());
        replace_locked(&path, |draft| write_to_disk(draft, b"new")).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    }

    #[test]
    fn a_draft_that_could_not_be_written_does_not_replace_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        fs::write(&path, "old").unwrap();
        let failed = replace_locked(&path, |mut draft| {
            draft.write_all(b"ne")?;
            Err(io::Error::other("disk full"))
        });
        assert!(failed.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    }

    /// `/dev/null` takes the content but refuses to flush it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_failed_flush_is_reported() {
        let null = fs::File::options().write(true).open("/dev/null").unwrap();
        assert!(write_to_disk(null, b"new").is_err());
    }
}
