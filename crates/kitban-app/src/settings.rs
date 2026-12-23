use std::collections::BTreeMap;
use std::path::PathBuf;
use std::{fs, io};

use kitban_core::ColumnMap;
use serde::{Deserialize, Serialize};

/// What the user has set, as kept on disk.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct Settings {
    /// Status name to column name.
    columns: BTreeMap<String, String>,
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

    /// Reads the column map, which is empty before the first save.
    pub fn load(&self) -> io::Result<ColumnMap> {
        let text = match fs::read(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(ColumnMap::default());
            }
            text => text?,
        };
        let settings: Settings = serde_json::from_slice(&text)?;
        Ok(settings.columns.into_iter().collect())
    }

    pub fn save(&self, columns: &ColumnMap) -> io::Result<()> {
        let settings = Settings {
            columns: columns
                .iter()
                .map(|(status, column)| (status.into(), column.into()))
                .collect(),
        };
        if let Some(folder) = self.0.parent() {
            fs::create_dir_all(folder)?;
        }
        // Written beside it and swapped in, so a crash cannot leave half a file.
        let draft = self.0.with_extension("json.new");
        fs::write(&draft, serde_json::to_vec_pretty(&settings)?)?;
        fs::rename(draft, &self.0)
    }
}
