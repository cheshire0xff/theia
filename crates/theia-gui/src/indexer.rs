//! Reads Go to folder's index on its own thread (NFR-1.3): every folder
//! with images under the opened folders, at start and again each time Go
//! to folder opens. Asked again during a read, it reads once more after.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use crate::library::FolderIndex;

#[derive(Default)]
struct Wanted {
    /// The library's folders and the recent ones outside it, when a read
    /// is wanted.
    opened: Option<(Vec<PathBuf>, Vec<PathBuf>)>,
    closed: bool,
}

struct Shared {
    wanted: Mutex<Wanted>,
    changed: Condvar,
}

pub struct Indexer {
    shared: Arc<Shared>,
    results: Receiver<FolderIndex>,
    thread: Option<JoinHandle<()>>,
}

impl Indexer {
    /// Start the thread; `wake` is called after each index is sent.
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new(Shared {
            wanted: Mutex::new(Wanted::default()),
            changed: Condvar::new(),
        });
        let (sender, results) = channel();
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("theia-index".to_owned())
                .spawn(move || index(&shared, &sender, &wake))
                .expect("the index thread starts")
        };
        Self {
            shared,
            results,
            thread: Some(thread),
        }
    }

    /// Read the index of the library's folders, with the recent folders
    /// outside it.
    pub fn read(&self, opened: &[PathBuf], visited: &[PathBuf]) {
        let mut wanted = self
            .shared
            .wanted
            .lock()
            .expect("the index lock is never poisoned");
        wanted.opened = Some((opened.to_vec(), visited.to_vec()));
        self.shared.changed.notify_all();
    }

    /// The latest index, if a new one arrived.
    pub fn try_next(&self) -> Option<FolderIndex> {
        self.results.try_iter().last()
    }
}

impl Drop for Indexer {
    fn drop(&mut self) {
        if let Ok(mut wanted) = self.shared.wanted.lock() {
            wanted.closed = true;
        }
        self.shared.changed.notify_all();
        // A read in progress finishes on its own; don't wait for it.
        self.thread.take();
    }
}

fn index(shared: &Shared, sender: &Sender<FolderIndex>, wake: &dyn Fn()) {
    loop {
        let opened = {
            let mut wanted = shared
                .wanted
                .lock()
                .expect("the index lock is never poisoned");
            while wanted.opened.is_none() && !wanted.closed {
                wanted = shared
                    .changed
                    .wait(wanted)
                    .expect("the index lock is never poisoned");
            }
            if wanted.closed {
                return;
            }
            wanted.opened.take().unwrap_or_default()
        };
        let (opened, visited) = opened;
        if sender.send(FolderIndex::read(&opened, &visited)).is_err() {
            return;
        }
        wake();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn reads_the_folders_under_the_opened_ones() {
        let root = std::env::temp_dir().join(format!("theia-index-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("Game")).unwrap();
        std::fs::write(root.join("Game").join("a.png"), b"").unwrap();

        let (woke, woken) = channel();
        let indexer = Indexer::new(move || {
            woke.send(()).ok();
        });
        indexer.read(std::slice::from_ref(&root), &[]);
        woken
            .recv_timeout(Duration::from_secs(10))
            .expect("indexed");
        let index = indexer.try_next().expect("an index");
        assert_eq!(index.opened, std::slice::from_ref(&root));
        assert_eq!(index.folders.len(), 2);
        drop(indexer);
        std::fs::remove_dir_all(&root).ok();
    }
}
