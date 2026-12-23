use std::path::PathBuf;
use std::{fs, io};

use kitban_github::{LoadedProject, ProjectSummary};
use serde::{Deserialize, Serialize};

use crate::settings::replace;

/// The projects the user opened, as kept between launches.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct OpenProjects {
    pub chosen: Vec<ProjectSummary>,
    /// Those that have loaded, with their items as GitHub last sent them.
    pub loaded: Vec<LoadedProject>,
}

/// The file on this computer that keeps the open projects.
#[derive(Clone, Debug)]
pub struct ProjectsFile(PathBuf);

impl ProjectsFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// The usual place for the current user, or `None` if the system names none.
    pub fn for_user() -> Option<Self> {
        Some(Self::new(
            dirs::data_local_dir()?.join("kitban").join("projects.json"),
        ))
    }

    /// Reads what was kept. A missing or unreadable file only means choosing the
    /// projects again, so neither is an error.
    pub fn load(&self) -> OpenProjects {
        fs::read(&self.0)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, projects: &OpenProjects) -> io::Result<()> {
        replace(&self.0, &serde_json::to_vec(projects)?)
    }

    pub fn remove(&self) -> io::Result<()> {
        match fs::remove_file(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}
