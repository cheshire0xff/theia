//! Reads the library's place on its own thread (NFR-1.3), then reads it
//! again every two seconds, so new captures appear without reopening the
//! folder. A listing is sent only when it differs from the last, so an
//! unchanged folder never wakes the window.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::library::{Listing, Place};

/// How often the place is read again.
pub const INTERVAL: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Target {
    /// The place, and for All folders, the library's folders and the
    /// recent ones.
    watched: Option<(Place, Vec<PathBuf>, Vec<PathBuf>)>,
    /// Counts changes, so a change during a read is noticed.
    generation: u64,
    closed: bool,
}

struct Shared {
    target: Mutex<Target>,
    changed: Condvar,
}

pub struct Watcher {
    shared: Arc<Shared>,
    results: Receiver<Listing>,
    thread: Option<JoinHandle<()>>,
}

impl Watcher {
    /// Start the thread; `wake` is called after each listing is sent.
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new(Shared {
            target: Mutex::new(Target::default()),
            changed: Condvar::new(),
        });
        let (sender, results) = channel();
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("theia-watch".to_owned())
                .spawn(move || watch(&shared, &sender, &wake))
                .expect("the watcher thread starts")
        };
        Self {
            shared,
            results,
            thread: Some(thread),
        }
    }

    /// Watch a place, reading it now. The same place again changes nothing.
    pub fn watch(&self, place: &Place, opened: &[PathBuf], recent: &[PathBuf]) {
        let mut target = self
            .shared
            .target
            .lock()
            .expect("the watcher lock is never poisoned");
        let watched = Some((place.clone(), opened.to_vec(), recent.to_vec()));
        if target.watched != watched {
            target.watched = watched;
            target.generation += 1;
            self.shared.changed.notify_all();
        }
    }

    /// Read the place again now, as after images left it.
    pub fn read_now(&self) {
        if let Ok(mut target) = self.shared.target.lock() {
            target.generation += 1;
            self.shared.changed.notify_all();
        }
    }

    /// The latest listing, if a new one arrived.
    pub fn try_next(&self) -> Option<Listing> {
        self.results.try_iter().last()
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        if let Ok(mut target) = self.shared.target.lock() {
            target.closed = true;
        }
        self.shared.changed.notify_all();
        // A read in progress finishes on its own; don't wait for it.
        self.thread.take();
    }
}

fn watch(shared: &Shared, sender: &Sender<Listing>, wake: &dyn Fn()) {
    let mut last: Option<Listing> = None;
    let mut read_generation = 0;
    loop {
        let (watched, generation) = {
            let mut target = shared
                .target
                .lock()
                .expect("the watcher lock is never poisoned");
            // Wait for a change, or until it is time to read again.
            if target.generation == read_generation && !target.closed {
                target = shared
                    .changed
                    .wait_timeout(target, INTERVAL)
                    .expect("the watcher lock is never poisoned")
                    .0;
            }
            if target.closed {
                return;
            }
            (target.watched.clone(), target.generation)
        };
        read_generation = generation;
        let Some((place, opened, recent)) = watched else {
            continue;
        };
        let listing = Listing::read(&place, &opened, &recent);
        if last.as_ref() != Some(&listing) {
            last = Some(listing.clone());
            if sender.send(listing).is_err() {
                return;
            }
            wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_files_appear_and_unchanged_folders_stay_quiet() {
        let folder = std::env::temp_dir().join(format!("theia-watch-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.png"), b"").unwrap();

        let (woke, woken) = channel();
        let watcher = Watcher::new(move || {
            woke.send(()).ok();
        });
        let place = Place::Folder(folder.clone());
        watcher.watch(&place, &[], &[]);
        woken.recv_timeout(Duration::from_secs(10)).expect("listed");
        let listing = watcher.try_next().expect("a listing");
        assert_eq!(listing.images.len(), 1);

        // Nothing changed: no listing within a read.
        assert!(
            woken
                .recv_timeout(INTERVAL + Duration::from_millis(500))
                .is_err()
        );

        std::fs::write(folder.join("b.png"), b"").unwrap();
        woken
            .recv_timeout(INTERVAL * 2 + Duration::from_secs(1))
            .expect("the new file is seen");
        assert_eq!(watcher.try_next().expect("a listing").images.len(), 2);
        drop(watcher);
        std::fs::remove_dir_all(&folder).ok();
    }
}
