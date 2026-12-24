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
                let (file, start, kept) = (ProjectsFile::new(&path), &start, &kept);
                scope.spawn(move || {
                    start.wait();
                    for _ in 0..10 {
                        file.save(projects).unwrap();
                        assert!(kept.contains(&file.load()));
                    }
                });
            }
        });
    }
}
