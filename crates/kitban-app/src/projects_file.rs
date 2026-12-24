use std::path::PathBuf;
use std::time::Duration;
use std::{fs, io};

use kitban_github::{LoadedProject, ProjectSummary};
use serde::{Deserialize, Serialize};

use crate::settings::{LOCK_WAIT, replace};

/// The projects the user opened, as kept between launches.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct OpenProjects {
    pub chosen: Vec<ProjectSummary>,
    /// Those that have loaded, with their items as GitHub last sent them.
    pub loaded: Vec<LoadedProject>,
}

/// The file on this computer that keeps the open projects.
#[derive(Clone, Debug)]
pub struct ProjectsFile {
    path: PathBuf,
    lock_wait: Duration,
}

impl ProjectsFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock_wait: LOCK_WAIT,
        }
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
        fs::read(&self.path)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, projects: &OpenProjects) -> io::Result<()> {
        replace(&self.path, &serde_json::to_vec(projects)?, self.lock_wait)
    }

    pub fn remove(&self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn copies_that_save_at_once_do_not_mix_their_projects() {
        const COPIES: usize = 4;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kitban/projects.json");
        // Of different lengths, so that a mix is not valid JSON.
        let kept: Vec<OpenProjects> = (1..=COPIES)
            .map(|copy| {
                let project = json!({"id": "P", "title": "x".repeat(copy * 50_000), "owner": "o"});
                serde_json::from_value(json!({"chosen": [project], "loaded": []})).unwrap()
            })
            .collect();
        let start = std::sync::Barrier::new(COPIES);
        std::thread::scope(|scope| {
            for projects in &kept {
                let (start, kept) = (&start, &kept);
                // Long enough for all of them in turn on a slow disk.
                let file = ProjectsFile {
                    path: path.clone(),
                    lock_wait: Duration::from_secs(60),
                };
                scope.spawn(move || {
                    start.wait();
                    for _ in 0..5 {
                        file.save(projects).unwrap();
                        assert!(kept.contains(&file.load()));
                    }
                });
            }
        });
    }
}
