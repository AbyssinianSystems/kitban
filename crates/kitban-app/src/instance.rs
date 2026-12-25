//! Keeps Kitban to one running copy for each user of a computer. A launch that
//! finds Kitban running asks it for another window and ends.
//!
//! The running copy holds a lock on a file in the user's data folder, so a copy
//! that crashed holds nothing. It listens on this computer only, and writes
//! where beside the lock, with a key that a launch has to repeat. A launch is
//! told "ok" once its window is open, and tries again until then.

use std::fs::{self, File, TryLockError};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};

/// How long a launch waits for the running Kitban, which may still be starting.
pub const PATIENCE: Duration = Duration::from_secs(5);

/// How long one side waits for the other to say its line, all of it.
const ANSWER_WAIT: Duration = Duration::from_secs(2);

/// How long the running Kitban may take to open a window, before the launch
/// that asked is left without an answer and asks again.
#[cfg(not(test))]
const WINDOW_WAIT: Duration = Duration::from_secs(4);
#[cfg(test)]
const WINDOW_WAIT: Duration = Duration::from_millis(300);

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
    /// Gets a request for every later launch.
    launches: Receiver<Request>,
    address: SocketAddr,
}

impl Running {
    /// A request arrives here for every later launch, which wants a window.
    pub fn launches(&self) -> Receiver<Request> {
        self.launches.clone()
    }
}

const WAITING: u8 = 0;
const TAKEN: u8 = 1;
const GIVEN_UP: u8 = 2;

/// A later launch that wants a window. It is told so once the window is open.
/// Dropped without that, the launch asks again.
pub struct Request {
    state: Arc<AtomicU8>,
    opened: mpsc::Sender<()>,
}

impl Request {
    /// Whether the launch still waits. If not, it has asked again or will, and
    /// a window for this request would be one too many.
    pub fn take(&self) -> bool {
        let taken = self
            .state
            .compare_exchange(WAITING, TAKEN, Ordering::SeqCst, Ordering::SeqCst);
        taken.is_ok()
    }

    /// Tells the launch that its window is open, which ends it.
    pub fn opened(self) {
        // The listener is gone only when Kitban is.
        self.opened.send(()).ok();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.launches.close();
        // Wakes the listener, which then sees that nobody wants its messages.
        TcpStream::connect_timeout(&self.address, ANSWER_WAIT).ok();
    }
}

/// Where the running Kitban of this user is looked for. On Linux that is the
/// folder the system keeps for this user on this computer, because a home
/// folder can be shared with other computers, and so can a lock in it.
pub fn folder_for_user() -> Option<PathBuf> {
    let folder = dirs::runtime_dir().or_else(dirs::data_local_dir)?;
    Some(folder.join("kitban"))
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
fn listen(folder: &Path) -> io::Result<(Receiver<Request>, SocketAddr)> {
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

/// A key from the random seed the standard library takes from the system. The
/// library does not promise that nobody can guess it. A guessed key opens a
/// window of Kitban on its user's own screen and nothing else.
fn new_key() -> String {
    let part = || RandomState::new().hash_one(0u8);
    format!("{:016x}{:016x}", part(), part())
}

/// Takes one launch's request, if it has the key, and answers once its window
/// is open.
fn answer(stream: TcpStream, key: &str, launches: &Sender<Request>) -> io::Result<()> {
    stream.set_write_timeout(Some(ANSWER_WAIT))?;
    if read_line(&stream, key.len() + 1, ANSWER_WAIT)? != key {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let state = Arc::new(AtomicU8::new(WAITING));
    let (opened, window) = mpsc::channel();
    let request = Request {
        state: state.clone(),
        opened,
    };
    launches
        .try_send(request)
        .map_err(|_| io::ErrorKind::BrokenPipe)?;
    let waited = window.recv_timeout(WINDOW_WAIT);
    let gave_up = || state.compare_exchange(WAITING, GIVEN_UP, Ordering::SeqCst, Ordering::SeqCst);
    let open = match waited {
        Ok(()) => true,
        // Kitban hangs or is closing. Without an answer the launch asks again.
        Err(_) if gave_up().is_ok() => false,
        // The window is on its way.
        Err(_) => window.recv_timeout(WINDOW_WAIT).is_ok(),
    };
    if !open {
        return Err(io::ErrorKind::TimedOut.into());
    }
    (&stream).write_all(b"ok\n")
}

/// Asks the running Kitban for a window, and waits until it is open.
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
    stream.set_write_timeout(Some(ANSWER_WAIT))?;
    stream.write_all(format!("{key}\n").as_bytes())?;
    // Something else may have the port of a Kitban that is gone.
    if read_line(&stream, 3, WINDOW_WAIT * 2 + ANSWER_WAIT)? != "ok" {
        return Err(invalid());
    }
    Ok(())
}

/// Reads a line of at most `limit` bytes, without its end. All of it has to
/// come within `wait`, however slowly the other side sends.
fn read_line(mut stream: &TcpStream, limit: usize, wait: Duration) -> io::Result<String> {
    let give_up = Instant::now() + wait;
    let mut line = vec![];
    let mut part = [0; 64];
    while line.len() < limit && !line.contains(&b'\n') {
        let left = give_up.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        let room = (limit - line.len()).min(part.len());
        match stream.read(&mut part[..room])? {
            0 => break,
            read => line.extend_from_slice(&part[..read]),
        }
    }
    let end = line.iter().position(|byte| *byte == b'\n');
    line.truncate(end.unwrap_or(line.len()));
    Ok(String::from_utf8_lossy(&line).trim_end().to_string())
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

    /// Opens a window, so to say, for each of the next `count` launches.
    fn open_windows(running: &Running, count: usize) -> thread::JoinHandle<usize> {
        let launches = running.launches();
        thread::spawn(move || {
            let mut opened = 0;
            while opened < count {
                let Ok(request) = launches.recv_blocking() else {
                    break;
                };
                if request.take() {
                    request.opened();
                    opened += 1;
                }
            }
            opened
        })
    }

    #[test]
    fn a_second_launch_asks_the_first_for_a_window() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("kitban");
        let running = first(&folder);
        let windows = open_windows(&running, 2);

        assert!(matches!(launch(&folder, SHORT), Launch::Handed));
        assert!(matches!(launch(&folder, SHORT), Launch::Handed));
        assert_eq!(windows.join().unwrap(), 2);
        assert!(running.launches().is_empty());
    }

    #[test]
    fn a_launch_is_not_done_before_its_window_is_open() {
        let folder = tempfile::tempdir().unwrap();
        let running = first(folder.path());

        // As a Kitban whose windows hang: it hears the launch and opens nothing.
        let started = Instant::now();
        assert!(matches!(launch(folder.path(), SHORT), Launch::NoAnswer));
        assert!(started.elapsed() >= WINDOW_WAIT);

        // Once it is back, the launch it left waiting gets no window any more.
        let launches = running.launches();
        let stale = launches.recv_blocking().unwrap();
        assert!(!stale.take());
        assert!(launches.is_empty());

        // As a Kitban that is closing: it drops what it hears.
        let closing = thread::spawn(move || drop(launches.recv_blocking()));
        assert!(matches!(launch(folder.path(), SHORT), Launch::NoAnswer));
        closing.join().unwrap();
    }

    #[test]
    fn the_next_launch_after_kitban_closed_is_the_first_again() {
        let folder = tempfile::tempdir().unwrap();
        let running = first(folder.path());
        let launches = running.launches();
        drop(running);
        assert!(launches.is_closed());

        let again = first(folder.path());
        let windows = open_windows(&again, 1);
        assert!(matches!(launch(folder.path(), SHORT), Launch::Handed));
        assert_eq!(windows.join().unwrap(), 1);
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
            read_line(&stream, 3, ANSWER_WAIT * 2).unwrap_or_default()
        };
        assert_eq!(said("let me in\n"), "");
        assert_eq!(said(&"0".repeat(4096)), "");
        assert!(running.launches().is_empty());

        // One that says nothing, or too little, does not hold it up for long.
        let started = Instant::now();
        let silent = TcpStream::connect(running.address).unwrap();
        assert_eq!(said("let"), "");
        assert!(started.elapsed() < ANSWER_WAIT * 3);
        drop(silent);

        // It still answers a real launch after those.
        let windows = open_windows(&running, 1);
        assert!(matches!(launch(folder.path(), SHORT * 20), Launch::Handed));
        assert_eq!(windows.join().unwrap(), 1);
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
