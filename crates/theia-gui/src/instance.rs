//! One window (docs/design/README.md, Recent and Visits): an image or
//! folder opened from Explorer, Dolphin or the command line while Theia
//! runs opens in the running window, which comes to the front.
//!
//! The first Theia holds a lock on a file in its config folder for as long
//! as it runs; the system lets go of it when the process ends, however it
//! ends. A later Theia finds the lock held, leaves what it was asked to
//! open in the inbox folder beside it, and ends. The running one looks in
//! the inbox a few times a second, on a thread of its own. One window also
//! keeps two from saving the library over each other.
//!
//! On Wayland only the program the person started may bring a window to
//! the front, with the activation token its launcher, such as Dolphin,
//! gave it. The later Theia passes its token along with the path.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryIter, channel};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LOCK: &str = "window.lock";
const INBOX: &str = "inbox";
/// A request ready to read; it is written under another name first, so
/// it is never read half written.
const READY: &str = "open";
const WRITING: &str = "part";
/// How often the running window looks in the inbox.
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// A request older than this when a Theia starts was left for a window
/// that has closed since. Younger ones are from Theias started with this
/// one, such as when several images are opened from Explorer at once.
const STALE: Duration = Duration::from_secs(10);
/// The Wayland activation token a launcher gives the program it starts.
const TOKEN_VARIABLE: &str = "XDG_ACTIVATION_TOKEN";

/// What a later Theia asks of the running window.
#[derive(Debug, PartialEq)]
pub struct Request {
    /// What to open; with none, only to come to the front.
    pub path: Option<PathBuf>,
    /// The later Theia's Wayland activation token, to come to the front
    /// with.
    pub token: Option<String>,
}

/// Whether this Theia is the first.
pub enum Claim {
    /// No other Theia runs: this one opens the window.
    First(Instance),
    /// Another Theia runs: hand it what to open.
    Running(Handoff),
}

/// The running window's hold on the lock, and its inbox.
pub struct Instance {
    /// Held until the inbox thread ends, or the process does.
    lock: File,
    inbox: PathBuf,
}

/// The requests the inbox thread takes. Dropped, it stops the thread,
/// which lets go of the lock, so the next Theia opens a window of its own
/// rather than handing its file to a window that has closed.
pub struct Inbox {
    requests: Receiver<Request>,
    stop: Arc<AtomicBool>,
}

impl Inbox {
    pub fn try_iter(&self) -> TryIter<'_, Request> {
        self.requests.try_iter()
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The way to the running window's inbox.
pub struct Handoff {
    inbox: PathBuf,
}

/// Find out whether another Theia runs, with `dir` as Theia's config
/// folder.
pub fn claim(dir: &Path) -> io::Result<Claim> {
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join(LOCK))?;
    let inbox = dir.join(INBOX);
    match lock.try_lock() {
        Ok(()) => {
            fs::create_dir_all(&inbox)?;
            for entry in fs::read_dir(&inbox)?.flatten() {
                let stale = entry
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > STALE));
                if stale {
                    fs::remove_file(entry.path()).ok();
                }
            }
            Ok(Claim::First(Instance { lock, inbox }))
        }
        Err(TryLockError::WouldBlock) => Ok(Claim::Running(Handoff { inbox })),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

impl Handoff {
    /// Leave `path` for the running window to open, or with none, ask it to
    /// come to the front.
    pub fn send(&self, path: Option<&Path>) -> io::Result<()> {
        // The running window may take the front: Windows lets the program
        // the person started do that, not one in the background.
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
            AllowSetForegroundWindow(ASFW_ANY);
        }
        // The token, a NUL, then the path, made absolute: relative to this
        // process's folder, which the other doesn't share. A path holds no
        // NUL, and a token is plain text.
        let mut bytes = std::env::var(TOKEN_VARIABLE)
            .unwrap_or_default()
            .into_bytes();
        bytes.push(0);
        if let Some(path) = path {
            bytes.extend(path_bytes(&std::path::absolute(path)?));
        }
        fs::create_dir_all(&self.inbox)?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        // Named so that requests sort in the order sent.
        let name = format!("{nanos:024}-{}", std::process::id());
        let writing = self.inbox.join(format!("{name}.{WRITING}"));
        fs::write(&writing, bytes)?;
        fs::rename(&writing, self.inbox.join(format!("{name}.{READY}")))
    }
}

impl Instance {
    /// Look in the inbox on a thread of its own, which holds the lock from
    /// now on. Each request comes out of the inbox, and `wake` is called
    /// after each look that found any. The thread ends with the inbox.
    pub fn listen(self, wake: impl Fn() + Send + 'static) -> Inbox {
        let (sender, requests) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let Self { lock, inbox } = self;
        let stopped = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("theia-inbox".to_owned())
            .spawn(move || {
                let _lock = lock;
                while !stopped.load(Ordering::Acquire) {
                    let requests = take_requests(&inbox);
                    let found = !requests.is_empty();
                    for request in requests {
                        if sender.send(request).is_err() {
                            return;
                        }
                    }
                    if found {
                        wake();
                    }
                    std::thread::sleep(LOOK_EVERY);
                }
            })
            .expect("the inbox thread starts");
        Inbox { requests, stop }
    }
}

/// The requests in the inbox, oldest first, each taken out of it.
fn take_requests(inbox: &Path) -> Vec<Request> {
    let Ok(entries) = fs::read_dir(inbox) else {
        return Vec::new();
    };
    let mut ready: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == READY))
        .collect();
    ready.sort();
    ready
        .into_iter()
        .filter_map(|file| {
            let bytes = fs::read(&file).ok()?;
            fs::remove_file(&file).ok()?;
            Some(request_from_bytes(bytes))
        })
        .collect()
}

fn request_from_bytes(mut bytes: Vec<u8>) -> Request {
    let path = match bytes.iter().position(|&byte| byte == 0) {
        Some(nul) => bytes.split_off(nul + 1),
        None => std::mem::take(&mut bytes),
    };
    bytes.pop();
    Request {
        path: (!path.is_empty()).then(|| path_from_bytes(path)),
        token: String::from_utf8(bytes)
            .ok()
            .filter(|token| !token.is_empty()),
    }
}

/// A path as bytes: UTF-8 on Windows, where paths are Unicode, and as it is
/// on Linux, where a name needn't be.
fn path_bytes(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        path.to_string_lossy().into_owned().into_bytes()
    }
}

fn path_from_bytes(bytes: Vec<u8>) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        PathBuf::from(std::ffi::OsString::from_vec(bytes))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(String::from_utf8_lossy(&bytes).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_carries_the_token() {
        assert_eq!(
            request_from_bytes(b"kwin-1\0/home/me/shot.png".to_vec()),
            Request {
                path: Some(PathBuf::from("/home/me/shot.png")),
                token: Some("kwin-1".to_owned()),
            }
        );
        assert_eq!(
            request_from_bytes(b"\0".to_vec()),
            Request {
                path: None,
                token: None
            }
        );
    }

    #[test]
    fn a_second_theia_hands_its_path_to_the_first() {
        let dir = std::env::temp_dir().join(format!("theia-instance-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        // A request left from before is dropped when the first one starts;
        // one from a Theia started with it is kept.
        fs::create_dir_all(dir.join(INBOX)).unwrap();
        let old = File::create(dir.join(INBOX).join(format!("0-0.{READY}"))).unwrap();
        old.set_modified(SystemTime::now() - STALE * 2).unwrap();
        drop(old);
        fs::write(dir.join(INBOX).join(format!("1-0.{READY}")), b"\0new").unwrap();

        let Claim::First(first) = claim(&dir).unwrap() else {
            panic!("nothing else holds the lock");
        };
        let early = Request {
            path: Some(PathBuf::from("new")),
            token: None,
        };
        assert_eq!(take_requests(&dir.join(INBOX)), [early]);
        let Claim::Running(handoff) = claim(&dir).unwrap() else {
            panic!("the first holds the lock");
        };
        let image = std::path::absolute("shot 1.jxr").unwrap();
        handoff.send(Some(Path::new("shot 1.jxr"))).unwrap();
        handoff.send(None).unwrap();

        let (woken, wakes) = channel();
        let asked = first.listen(move || {
            woken.send(()).ok();
        });
        wakes.recv_timeout(Duration::from_secs(5)).unwrap();
        let paths: Vec<Option<PathBuf>> = asked.try_iter().map(|request| request.path).collect();
        assert_eq!(paths, [Some(image), None], "in order, made absolute");

        // Once the window has gone, the next Theia is first.
        drop(asked);
        std::thread::sleep(LOOK_EVERY * 3);
        assert!(matches!(claim(&dir).unwrap(), Claim::First(_)));
        fs::remove_dir_all(&dir).ok();
    }
}
