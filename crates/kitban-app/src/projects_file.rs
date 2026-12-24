use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use kitban_github::{LoadedProject, ProjectSummary};
use serde::{Deserialize, Serialize};

use crate::settings::{LOCK_WAIT, draft_of, replace};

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

    /// Removes what was kept, with the draft a failed save can leave beside it,
    /// which holds projects too. Tries both, and reports the first that stays.
    pub fn remove(&self) -> io::Result<()> {
        let draft = remove(&draft_of(&self.path));
        remove(&self.path).and(draft)
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => {
            let problem = format!("{}: {error}", path.display());
            Err(io::Error::new(error.kind(), problem))
        }
        Ok(()) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn removing_takes_the_draft_of_a_failed_save_too() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("projects.json");
        let draft = folder.path().join("projects.json.new");
        let file = ProjectsFile::new(&path);
        file.remove().unwrap();

        fs::write(&path, "{}").unwrap();
        fs::write(&draft, "{}").unwrap();
        file.remove().unwrap();
        assert!(!path.exists() && !draft.exists());

        fs::write(&draft, "{}").unwrap();
        file.remove().unwrap();
        assert!(!draft.exists());
    }

    #[test]
    fn a_file_that_stays_is_reported_and_the_other_is_still_removed() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("projects.json");
        let draft = folder.path().join("projects.json.new");
        let file = ProjectsFile::new(&path);

        // A folder cannot be removed as a file.
        fs::create_dir(&draft).unwrap();
        fs::write(&path, "{}").unwrap();
        let problem = file.remove().unwrap_err().to_string();
        assert!(problem.contains("projects.json.new"), "{problem}");
        assert!(!path.exists());
        fs::remove_dir(&draft).unwrap();

        fs::create_dir(&path).unwrap();
        fs::write(&draft, "{}").unwrap();
        let problem = file.remove().unwrap_err().to_string();
        assert!(problem.contains("projects.json:"), "{problem}");
        assert!(!draft.exists());
    }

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
