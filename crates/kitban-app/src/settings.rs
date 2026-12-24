use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::{fs, io};

use kitban_core::{ColumnMap, ColumnOrder};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::icons::IconSet;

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
    /// Fields from a newer Kitban, kept so that saving does not drop them.
    #[serde(flatten)]
    unknown: Map<String, Value>,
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
            SettingChange::ColumnOrder(order) => {
                // Another copy of Kitban may have placed columns this one has
                // never seen.
                let mut order = order.clone();
                order.keep_places_of(&self.column_order());
                self.column_order = saved_order(&order);
            }
            SettingChange::Icons(icons) => self.icons = SavedIcons::Known(*icons),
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
    ColumnOrder(ColumnOrder),
    Icons(IconSet),
}

/// The settings file on this computer.
#[derive(Clone, Debug)]
pub struct SettingsFile(PathBuf);

impl SettingsFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// The usual place for the current user, or `None` if the system names none.
    pub fn for_user() -> Option<Self> {
        Some(Self::new(
            dirs::config_dir()?.join("kitban").join("settings.json"),
        ))
    }

    /// Reads the settings, which are the defaults before the first save.
    pub fn load(&self) -> io::Result<Settings> {
        Ok(self.read()?.unwrap_or_default())
    }

    /// Reads the settings, or `None` if there is no file.
    fn read(&self) -> io::Result<Option<Settings>> {
        let text = match fs::read(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            text => text?,
        };
        Ok(Some(serde_json::from_slice(&text)?))
    }

    /// Makes `changes` to the settings in the file as they are now, which
    /// another copy of Kitban may have saved. If the file is missing or
    /// unreadable, they are made to `held` instead, after a backup of an
    /// unreadable one. Returns where that backup is, if the file was replaced.
    pub fn change(&self, changes: &[SettingChange], held: Settings) -> io::Result<Option<PathBuf>> {
        let (mut settings, backup) = match self.read() {
            Ok(saved) => (saved.unwrap_or(held), None),
            Err(_) => {
                let backup = self.back_up().map_err(|error| {
                    let problem = format!("the unreadable file could not be backed up: {error}");
                    io::Error::new(error.kind(), problem)
                })?;
                (held, backup)
            }
        };
        for change in changes {
            settings.apply(change);
        }
        match (self.save(&settings), backup) {
            (Ok(()), backup) => Ok(backup),
            (Err(error), None) => Err(error),
            (Err(error), Some(backup)) => {
                let problem = format!(
                    "{error}. The unreadable file is still there, with a copy in {}",
                    backup.display()
                );
                Err(io::Error::new(error.kind(), problem))
            }
        }
    }

    fn save(&self, settings: &Settings) -> io::Result<()> {
        replace(&self.0, &serde_json::to_vec_pretty(settings)?)
    }

    /// Copies the file to `settings.json.bad` beside it, or to `.bad2` and so on
    /// when other copies are there, and returns where the copy is. Makes none if
    /// there is no file, or if one of those copies is the same. A link is not a
    /// copy.
    fn back_up(&self) -> io::Result<Option<PathBuf>> {
        let content = match fs::read(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            content => content?,
        };
        let mut number = 1;
        let (path, mut copy) = loop {
            let mut path = self.0.clone().into_os_string();
            path.push(".bad");
            if number > 1 {
                path.push(number.to_string());
            }
            let path = PathBuf::from(path);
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

/// Writes a file beside the old one and swaps it in, so a crash or a power cut
/// cannot leave half a file.
pub(crate) fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let draft = path.with_extension("json.new");
    let mut file = fs::File::create(&draft)?;
    file.write_all(content)?;
    // Some file systems can keep the rename but lose content not yet on disk.
    file.sync_all()?;
    drop(file);
    fs::rename(draft, path)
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
        let backup = file.change(&[change], Settings::default()).unwrap();
        let copy = folder.path().join("settings.json.bad2");
        assert_eq!(backup.as_ref(), Some(&copy));
        assert_eq!(fs::read_to_string(copy).unwrap(), unreadable);
        assert_eq!(file.load().unwrap().icons(), IconSet::Color);
        assert!(fs::symlink_metadata(link).unwrap().is_symlink());
    }

    /// `/dev/null` takes the content but refuses to flush it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_failed_flush_is_reported_and_keeps_the_old_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        fs::write(&path, "old").unwrap();
        std::os::unix::fs::symlink("/dev/null", folder.path().join("settings.json.new")).unwrap();
        assert!(replace(&path, b"new").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    }
}
