use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use kitban_github::{LoadedProject, ProjectSummary};
use serde::{Deserialize, Serialize};

use crate::settings::{LOCK_WAIT, draft_of, lock, replace_locked, write_to_disk};

/// The projects the user opened, as kept between launches.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct OpenProjects {
    pub chosen: Vec<ProjectSummary>,
    /// Those that have loaded, with their items as GitHub last sent them.
    pub loaded: Vec<LoadedProject>,
}

/// Why the open projects were not saved.
#[derive(Debug)]
pub enum SaveError {
    /// Someone signed out on this computer after the sign-in that is saving
    /// started, in this copy of Kitban or another.
    SignedOut,
    Io(io::Error),
}

impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// What a sign-out did on this computer.
#[derive(Debug)]
pub struct SignOut {
    /// Whether the kept projects are gone.
    pub removed: io::Result<()>,
    /// Whether other open copies of Kitban can tell, and so keep nothing more.
    pub recorded: io::Result<()>,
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

    /// How many times anyone signed out on this computer. A sign-in reads it
    /// when it starts, and may save while it stays the same. A missing or
    /// unreadable count is none.
    pub fn sign_outs(&self) -> u64 {
        fs::read_to_string(self.sign_outs_path())
            .ok()
            .and_then(|count| count.trim().parse().ok())
            .unwrap_or(0)
    }

    /// The count is in a file of its own, which holds nothing of the projects
    /// and stays after a sign-out.
    fn sign_outs_path(&self) -> PathBuf {
        self.path.with_extension("sign-outs")
    }

    /// Keeps the projects of a sign-in that started when the computer had seen
    /// `sign_outs` sign-outs, unless there was one since.
    pub fn save(&self, projects: &OpenProjects, sign_outs: u64) -> Result<(), SaveError> {
        let content = serde_json::to_vec(projects).map_err(io::Error::from)?;
        // A sign-out takes the lock too, so it comes before this or after it.
        let _lock = lock(&self.path, self.lock_wait)?;
        if self.sign_outs() != sign_outs {
            return Err(SaveError::SignedOut);
        }
        replace_locked(&self.path, |draft| write_to_disk(draft, &content))?;
        Ok(())
    }

    /// Removes what was kept, with the draft a failed save can leave beside it,
    /// which holds projects too, and counts the sign-out so that no other open
    /// copy of Kitban keeps them again. Tries all of it whatever fails.
    pub fn sign_out(&self) -> SignOut {
        let lock = lock(&self.path, self.lock_wait);
        // Counted first: a copy that saves without the lock then has the least
        // time to put the projects back.
        let recorded = self.count_sign_out();
        let draft = remove(&draft_of(&self.path));
        let removed = remove(&self.path).and(draft);
        // A copy that held the lock all along may still be writing them.
        let removed = removed.and(lock.map(drop));
        SignOut { removed, recorded }
    }

    fn count_sign_out(&self) -> io::Result<()> {
        let path = self.sign_outs_path();
        let count = (self.sign_outs() + 1).to_string();
        // Swapped in whole, because half a count reads as none.
        let draft = path.with_extension("sign-outs.new");
        let named =
            |error: io::Error| io::Error::new(error.kind(), format!("{}: {error}", path.display()));
        fs::write(&draft, count)
            .and_then(|()| fs::rename(&draft, &path))
            .map_err(named)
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
        file.sign_out().removed.unwrap();

        fs::write(&path, "{}").unwrap();
        fs::write(&draft, "{}").unwrap();
        file.sign_out().removed.unwrap();
        assert!(!path.exists() && !draft.exists());

        fs::write(&draft, "{}").unwrap();
        file.sign_out().removed.unwrap();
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
        let problem = file.sign_out().removed.unwrap_err().to_string();
        assert!(problem.contains("projects.json.new"), "{problem}");
        assert!(!path.exists());
        fs::remove_dir(&draft).unwrap();

        fs::create_dir(&path).unwrap();
        fs::write(&draft, "{}").unwrap();
        let problem = file.sign_out().removed.unwrap_err().to_string();
        assert!(problem.contains("projects.json:"), "{problem}");
        assert!(!draft.exists());
    }

    #[test]
    fn a_save_from_before_a_sign_out_keeps_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kitban/projects.json");
        let file = ProjectsFile::new(&path);
        let before = file.sign_outs();
        file.save(&OpenProjects::default(), before).unwrap();

        let sign_out = file.sign_out();
        sign_out.removed.unwrap();
        sign_out.recorded.unwrap();
        let saved = file.save(&OpenProjects::default(), before);
        assert!(matches!(saved, Err(SaveError::SignedOut)), "{saved:?}");
        assert!(!path.exists() && !draft_of(&path).exists());

        // The next sign-in starts from the new count, and saves again.
        file.save(&OpenProjects::default(), file.sign_outs())
            .unwrap();
        assert!(path.exists());
        // Each sign-out counts, so a copy two sign-outs behind is behind too.
        file.sign_out().recorded.unwrap();
        assert_eq!(file.sign_outs(), before + 2);
    }

    #[test]
    fn a_sign_out_that_cannot_be_counted_says_so_and_still_removes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("projects.json");
        let file = ProjectsFile::new(&path);
        fs::write(&path, "{}").unwrap();
        // A folder cannot be replaced by a file.
        fs::create_dir(folder.path().join("projects.sign-outs")).unwrap();
        let sign_out = file.sign_out();
        sign_out.removed.unwrap();
        let problem = sign_out.recorded.unwrap_err().to_string();
        assert!(problem.contains("projects.sign-outs"), "{problem}");
        assert!(!path.exists());
    }

    #[test]
    fn a_sign_out_during_a_long_save_says_the_projects_may_stay() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("projects.json");
        let file = ProjectsFile {
            path: path.clone(),
            lock_wait: Duration::from_millis(20),
        };
        fs::write(&path, "{}").unwrap();
        let saving = lock(&path, Duration::ZERO).unwrap();
        if saving.is_none() {
            // Nothing to wait for where files cannot be locked.
            return;
        }
        let sign_out = file.sign_out();
        let problem = sign_out.removed.unwrap_err().to_string();
        assert!(problem.contains("still saving"), "{problem}");
        sign_out.recorded.unwrap();
        assert!(!path.exists());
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
                        file.save(projects, 0).unwrap();
                        assert!(kept.contains(&file.load()));
                    }
                });
            }
        });
    }
}
