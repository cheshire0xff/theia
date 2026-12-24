//! Reads the library's place on its own thread (NFR-1.3), then reads it
//! again every two seconds, so new captures appear without reopening the
//! folder. A listing is sent only when it differs from the last, so an
//! unchanged folder never wakes the window.
//!
//! So too the sets of the folder at hand (sets.rs), whose file it also
//! writes: all of it in one place, so what is read is never older than what
//! was written.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use theia_sets::Change;
use tracing::warn;

use crate::library::{Listing, Place};
use crate::sets::FolderSets;

/// How often the place is read again.
pub const INTERVAL: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Target {
    /// The place, and for All folders, the library's folders and the
    /// recent ones.
    watched: Option<(Place, Vec<PathBuf>, Vec<PathBuf>)>,
    /// The folder whose sets are read.
    sets_of: Option<PathBuf>,
    /// Changes to sets, oldest first, until they are written.
    changes: Vec<Change>,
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
    /// Sets, each with how many changes were written before they were read.
    sets: Receiver<(usize, FolderSets)>,
    /// How many changes were asked for.
    changes: Cell<usize>,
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
        let (sets_sender, sets) = channel();
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("theia-watch".to_owned())
                .spawn(move || watch(&shared, &sender, &sets_sender, &wake))
                .expect("the watcher thread starts")
        };
        Self {
            shared,
            results,
            sets,
            changes: Cell::new(0),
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

    /// Read a folder's sets too, now and then again as the place. The same
    /// folder again changes nothing.
    pub fn watch_sets(&self, folder: Option<PathBuf>) {
        if let Ok(mut target) = self.shared.target.lock()
            && target.sets_of != folder
        {
            target.sets_of = folder;
            target.generation += 1;
            self.shared.changed.notify_all();
        }
    }

    /// Write a change to a folder's sets, after those asked for before, and
    /// read them again.
    pub fn change_sets(&self, change: Change) {
        if let Ok(mut target) = self.shared.target.lock() {
            target.changes.push(change);
            target.generation += 1;
            self.changes.set(self.changes.get() + 1);
            self.shared.changed.notify_all();
        }
    }

    /// The latest sets, if new ones arrived. While a change is being
    /// written, those read before it aren't new.
    pub fn try_next_sets(&self) -> Option<FolderSets> {
        let (written, sets) = self.sets.try_iter().last()?;
        (written == self.changes.get()).then_some(sets)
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
        let mut unwritten = false;
        if let Ok(mut target) = self.shared.target.lock() {
            target.closed = true;
            unwritten = !target.changes.is_empty();
        }
        self.shared.changed.notify_all();
        // A read in progress finishes on its own; don't wait for it. A set
        // just saved has to be written, though.
        if let Some(thread) = self.thread.take().filter(|_| unwritten) {
            thread.join().ok();
        }
    }
}

fn watch(
    shared: &Shared,
    sender: &Sender<Listing>,
    sets_sender: &Sender<(usize, FolderSets)>,
    wake: &dyn Fn(),
) {
    let mut last: Option<Listing> = None;
    let mut last_sets: Option<FolderSets> = None;
    let mut written = 0;
    // The folder of the last change, and why it couldn't be written.
    let mut unwritten: Option<(PathBuf, String)> = None;
    let mut read_generation = 0;
    loop {
        let (watched, sets_of, change, generation) = {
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
            let change = target.changes.first().cloned();
            if target.closed && change.is_none() {
                return;
            }
            let (watched, sets_of) = (target.watched.clone(), target.sets_of.clone());
            (watched, sets_of, change, target.generation)
        };
        if let Some(change) = change {
            unwritten = change.write().err().map(|error| {
                warn!(folder = %change.folder.display(), %error, "a set wasn't kept");
                (change.folder, error)
            });
            written += 1;
            last_sets = None;
            // Only now, so closing waits for it.
            if let Ok(mut target) = shared.target.lock() {
                target.changes.remove(0);
            }
            // The next change, or else the sets, are the next round's.
            continue;
        }
        read_generation = generation;
        if let Some(folder) = sets_of {
            let mut sets = FolderSets::read(&folder);
            if let Some((of, error)) = &unwritten
                && *of == folder
            {
                sets.problem.get_or_insert_with(|| error.clone());
            }
            if last_sets.as_ref() != Some(&sets) {
                last_sets = Some(sets.clone());
                if sets_sender.send((written, sets)).is_err() {
                    return;
                }
                wake();
            }
        }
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
    use theia_sets::{Image, Set};

    use super::*;

    /// Changes are written in the order they were asked for, and sets read
    /// before the last of them never arrive. One that can't be written says
    /// so. Closing waits for those still to be written.
    #[test]
    fn sets_are_written_in_order_and_read_again() {
        let folder = std::env::temp_dir().join(format!("theia-watch-sets-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["a.png", "b.png", "c.png"] {
            std::fs::write(folder.join(name), b"").unwrap();
        }
        let set = |names: &[&str]| {
            let images = names.iter().map(|name| Image {
                path: folder.join(name),
                label: String::new(),
            });
            Set {
                images: images.collect(),
            }
        };
        let change = |old: Option<&[&str]>, new: Option<&[&str]>| Change {
            folder: folder.clone(),
            old: old.map(set),
            new: new.map(set),
        };
        let watcher = Watcher::new(|| {});
        let next = || {
            let started = std::time::Instant::now();
            loop {
                if let Some(sets) = watcher.try_next_sets() {
                    return sets;
                }
                assert!(started.elapsed() < Duration::from_secs(20), "no sets");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        watcher.watch_sets(Some(folder.clone()));
        assert_eq!(next().sets.len(), 0);

        let kept = |sets: &FolderSets| -> Vec<usize> {
            sets.sets.iter().map(|set| set.kept.images.len()).collect()
        };
        for _ in 0..20 {
            watcher.change_sets(change(None, Some(&["a.png", "b.png"])));
            watcher.change_sets(change(
                Some(&["a.png", "b.png"]),
                Some(&["a.png", "b.png", "c.png"]),
            ));
            assert_eq!(kept(&next()), [3]);
            watcher.change_sets(change(Some(&["a.png", "b.png", "c.png"]), None));
            assert_eq!(kept(&next()), [0; 0]);
        }

        let file = folder.join(theia_sets::FILE_NAME);
        std::fs::write(&file, "[[set]").unwrap();
        watcher.change_sets(change(None, Some(&["a.png", "b.png"])));
        let sets = next();
        assert!(!sets.readable && sets.problem.is_some());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[[set]");
        std::fs::remove_file(&file).unwrap();

        for names in [["a.png", "b.png"], ["b.png", "c.png"], ["a.png", "c.png"]] {
            watcher.change_sets(change(None, Some(&names)));
        }
        drop(watcher);
        assert_eq!(theia_sets::read(&folder).unwrap().len(), 3);
        std::fs::remove_dir_all(&folder).ok();
    }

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
