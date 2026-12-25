//! Keeps Kitban to one running copy for each user of a computer. A launch that
//! finds Kitban running asks it for another window and ends.
//!
//! The running copy holds a lock on a file in the user's data folder, so a copy
//! that crashed holds nothing. It listens on this computer only, and writes
//! where beside the lock, with a key that a launch has to repeat.

use std::fs::{self, File, TryLockError};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};

/// How long a launch waits for the running Kitban, which may still be starting.
pub const PATIENCE: Duration = Duration::from_secs(5);

/// How long one side waits for the other to say its line.
const ANSWER_WAIT: Duration = Duration::from_secs(2);

const LOCK: &str = "kitban.lock";
/// Holds the port the running Kitban listens on, and its key.
const ADDRESS: &str = "kitban.running";

/// What a launch found.
pub enum Launch {
    /// No Kitban was running, so this one is it.
    First(Running),
    /// The running Kitban opens a window. This launch is done.
    Handed,
    /// Kitban is running and did not answer in time.
    NoAnswer,
    /// Nothing tells whether Kitban is running, for example on a folder that
    /// cannot be locked.
    Unknown,
}

/// The one running Kitban, until this is dropped.
pub struct Running {
    /// Holds the lock.
    _lock: File,
    /// Gets a message for every later launch.
    launches: Receiver<()>,
    address: SocketAddr,
}

impl Running {
    /// A message arrives here for every later launch, which wants a window.
    pub fn launches(&self) -> Receiver<()> {
        self.launches.clone()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.launches.close();
        // Wakes the listener, which then sees that nobody wants its messages.
        TcpStream::connect_timeout(&self.address, ANSWER_WAIT).ok();
    }
}

/// Where the running Kitban of this user is looked for.
pub fn folder_for_user() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("kitban"))
}

/// Becomes the running Kitban for `folder`, or asks the one that is for a
/// window. Waits up to `patience` for that one to answer.
pub fn launch(folder: &Path, patience: Duration) -> Launch {
    let Ok(lock) = open_lock(folder) else {
        return Launch::Unknown;
    };
    let give_up = Instant::now() + patience;
    loop {
        match lock.try_lock() {
            Ok(()) => {
                return match listen(folder) {
                    Ok((launches, address)) => Launch::First(Running {
                        _lock: lock,
                        launches,
                        address,
                    }),
                    // Later launches could not reach this one, so it lets go.
                    Err(_) => Launch::Unknown,
                };
            }
            Err(TryLockError::WouldBlock) => {
                if ask(folder).is_ok() {
                    return Launch::Handed;
                }
                if Instant::now() >= give_up {
                    return Launch::NoAnswer;
                }
                // It may be starting and not listen yet, or closing.
                thread::sleep(Duration::from_millis(50));
            }
            Err(TryLockError::Error(_)) => return Launch::Unknown,
        }
    }
}

fn open_lock(folder: &Path) -> io::Result<File> {
    fs::create_dir_all(folder)?;
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(LOCK))
}

/// Starts answering later launches. The caller holds the lock.
fn listen(folder: &Path) -> io::Result<(Receiver<()>, SocketAddr)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let address = listener.local_addr()?;
    let key = new_key();
    write_address(folder, &format!("{}\n{key}\n", address.port()))?;
    let (sender, launches) = async_channel::unbounded();
    thread::Builder::new()
        .name("kitban-launches".into())
        .spawn(move || {
            for stream in listener.incoming() {
                if sender.is_closed() {
                    return;
                }
                if let Ok(stream) = stream {
                    // A launch that fails here tries again.
                    answer(stream, &key, &sender).ok();
                }
            }
        })?;
    Ok((launches, address))
}

/// Writes the address file whole, readable by this user only where the system
/// has such a thing for a single file.
fn write_address(folder: &Path, address: &str) -> io::Result<()> {
    let path = folder.join(ADDRESS);
    let draft = folder.join(format!("{ADDRESS}.new"));
    // Made anew, because the options do not change a file that exists.
    match fs::remove_file(&draft) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&draft)?.write_all(address.as_bytes())?;
    fs::rename(draft, path)
}

/// A key nobody can guess, from the random seed the standard library takes
/// from the system.
fn new_key() -> String {
    let part = || RandomState::new().hash_one(0u8);
    format!("{:016x}{:016x}", part(), part())
}

/// Takes one launch's request, if it has the key.
fn answer(stream: TcpStream, key: &str, launches: &Sender<()>) -> io::Result<()> {
    stream.set_read_timeout(Some(ANSWER_WAIT))?;
    stream.set_write_timeout(Some(ANSWER_WAIT))?;
    if read_line(&stream, key.len() + 1)? != key {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    launches
        .try_send(())
        .map_err(|_| io::ErrorKind::BrokenPipe)?;
    (&stream).write_all(b"ok\n")
}

/// Asks the running Kitban for a window.
fn ask(folder: &Path) -> io::Result<()> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    let address = fs::read_to_string(folder.join(ADDRESS))?;
    let mut lines = address.lines();
    let port: u16 = lines
        .next()
        .and_then(|port| port.parse().ok())
        .ok_or_else(invalid)?;
    let key = lines.next().ok_or_else(invalid)?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, ANSWER_WAIT)?;
    stream.set_read_timeout(Some(ANSWER_WAIT))?;
    stream.set_write_timeout(Some(ANSWER_WAIT))?;
    stream.write_all(format!("{key}\n").as_bytes())?;
    // Something else may have the port of a Kitban that is gone.
    if read_line(&stream, 3)? != "ok" {
        return Err(invalid());
    }
    Ok(())
}

/// Reads a line of at most `limit` bytes, without its end.
fn read_line(stream: &TcpStream, limit: usize) -> io::Result<String> {
    let mut line = String::new();
    BufReader::new(stream.take(limit as u64)).read_line(&mut line)?;
    Ok(line.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: Duration = Duration::from_millis(200);

    fn first(folder: &Path) -> Running {
        match launch(folder, SHORT) {
            Launch::First(running) => running,
            _ => panic!("Kitban was not running"),
        }
    }

    #[test]
    fn a_second_launch_asks_the_first_for_a_window() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("kitban");
        let running = first(&folder);
        let launches = running.launches();
        assert!(launches.is_empty());

        assert!(matches!(launch(&folder, SHORT), Launch::Handed));
        assert!(matches!(launch(&folder, SHORT), Launch::Handed));
        assert_eq!(launches.len(), 2);
    }

    #[test]
    fn the_next_launch_after_kitban_closed_is_the_first_again() {
        let folder = tempfile::tempdir().unwrap();
        let running = first(folder.path());
        let launches = running.launches();
        drop(running);
        assert!(launches.is_closed());

        let again = first(folder.path());
        assert!(matches!(launch(folder.path(), SHORT), Launch::Handed));
        assert_eq!(again.launches().len(), 1);
    }

    #[test]
    fn each_folder_has_its_own_kitban() {
        let one = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let _running = first(one.path());
        let _also_running = first(other.path());
    }

    #[test]
    fn a_kitban_that_does_not_answer_is_not_joined_by_another() {
        let folder = tempfile::tempdir().unwrap();
        // As a Kitban that crashed after it wrote this, and one that hangs.
        let gone = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = gone.local_addr().unwrap().port();
        drop(gone);
        fs::write(folder.path().join(ADDRESS), format!("{port}\nkey\n")).unwrap();
        let held = open_lock(folder.path()).unwrap();
        held.try_lock().unwrap();

        let started = Instant::now();
        assert!(matches!(launch(folder.path(), SHORT), Launch::NoAnswer));
        assert!(started.elapsed() >= SHORT);

        // Once that one is gone, what it left behind is no obstacle.
        drop(held);
        first(folder.path());
    }

    #[test]
    fn a_request_without_the_key_opens_no_window() {
        let folder = tempfile::tempdir().unwrap();
        let running = first(folder.path());
        let said = |line: &str| {
            let mut stream = TcpStream::connect(running.address).unwrap();
            stream.write_all(line.as_bytes()).unwrap();
            read_line(&stream, 3).unwrap_or_default()
        };
        assert_eq!(said("let me in\n"), "");
        assert_eq!(said(&"0".repeat(4096)), "");
        assert!(running.launches().is_empty());

        // It still answers a real launch after those.
        assert!(matches!(launch(folder.path(), SHORT), Launch::Handed));
        assert_eq!(running.launches().len(), 1);
    }

    #[test]
    fn a_folder_that_cannot_be_made_does_not_stop_kitban() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file");
        fs::write(&file, "").unwrap();
        assert!(matches!(
            launch(&file.join("kitban"), SHORT),
            Launch::Unknown
        ));
    }

    #[cfg(unix)]
    #[test]
    fn only_this_user_can_read_the_key() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = tempfile::tempdir().unwrap();
        let _running = first(folder.path());
        let mode = fs::metadata(folder.path().join(ADDRESS)).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
    }
}
