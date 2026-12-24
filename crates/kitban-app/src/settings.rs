use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use kitban_core::ColumnMap;
use serde::{Deserialize, Serialize};

use crate::icons::IconSet;

/// What the user has set, as kept on disk.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    /// Status name to column name.
    columns: BTreeMap<String, String>,
    pub icons: IconSet,
}

impl Settings {
    pub fn new(columns: &ColumnMap, icons: IconSet) -> Self {
        let columns = columns
            .iter()
            .map(|(status, column)| (status.into(), column.into()))
            .collect();
        Self { columns, icons }
    }

    pub fn columns(&self) -> ColumnMap {
        self.columns.clone().into_iter().collect()
    }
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
        let text = match fs::read(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Settings::default());
            }
            text => text?,
        };
        Ok(serde_json::from_slice(&text)?)
    }

    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        replace(&self.0, &serde_json::to_vec_pretty(settings)?)
    }
}

/// Writes a file beside the old one and swaps it in, so a crash cannot leave
/// half a file.
pub(crate) fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let draft = path.with_extension("json.new");
    fs::write(&draft, content)?;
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
        assert_eq!(before_icons.icons, IconSet::Cat);
        assert!(!before_icons.columns.is_empty());
        let from_later = load(r#"{"columns": {"Backlog": "Todo"}, "icons": "neon"}"#);
        assert_eq!(from_later, before_icons);
    }

    #[test]
    fn every_icon_set_is_saved_as_itself() {
        let folder = tempfile::tempdir().unwrap();
        let file = SettingsFile::new(folder.path().join("settings.json"));
        for icons in IconSet::ALL {
            let settings = Settings::new(&ColumnMap::default(), icons);
            file.save(&settings).unwrap();
            assert_eq!(file.load().unwrap(), settings);
        }
    }
}
