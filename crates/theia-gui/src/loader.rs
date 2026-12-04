//! Decoding on worker threads (NFR-1.3). The view asks for the images it
//! wants, most wanted first; workers take them in that order, and each
//! result wakes the event loop. Statistics are measured after decoding, on
//! their own threads, so they never hold an image back (FR-5.4).

use std::collections::{HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use theia_codecs::{Analysis, DecodedImage, analyze, load_image_from_path};
use theia_core::color::ColorDescription;
use tracing::{debug, warn};

/// A decoded file.
pub struct LoadedImage {
    /// Shared with the thread measuring its statistics.
    pub image: Arc<DecodedImage>,
    /// The file's size on disk.
    pub file_bytes: u64,
    pub decode_time: Duration,
}

/// The outcome of one request.
pub struct Loaded {
    pub path: PathBuf,
    /// The image, or why it could not be read, panics included.
    pub result: Result<LoadedImage, String>,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<PathBuf>,
    running: HashSet<PathBuf>,
    closed: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    work: Condvar,
}

pub struct Loader {
    shared: Arc<Shared>,
    results: Receiver<Loaded>,
    workers: Vec<JoinHandle<()>>,
}

impl Loader {
    /// Start `workers` threads; `wake` is called after each result is sent.
    pub fn new(workers: usize, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            work: Condvar::new(),
        });
        let (sender, results) = channel();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let workers = (0..workers)
            .map(|index| {
                let shared = Arc::clone(&shared);
                let sender = sender.clone();
                let wake = Arc::clone(&wake);
                std::thread::Builder::new()
                    .name(format!("theia-decode-{index}"))
                    .spawn(move || work(&shared, &sender, wake.as_ref()))
                    .expect("the decoder thread starts")
            })
            .collect();
        Self {
            shared,
            results,
            workers,
        }
    }

    /// Replace the queue with `wanted`, most wanted first, leaving out paths
    /// already being decoded and those `have` says are done. A decode that
    /// is running finishes even if no longer wanted.
    pub fn request(&self, wanted: &[PathBuf], have: impl Fn(&Path) -> bool) {
        let mut queue = self
            .shared
            .queue
            .lock()
            .expect("the queue lock is never poisoned");
        let waiting = wanted
            .iter()
            .filter(|path| !have(path) && !queue.running.contains(*path))
            .cloned()
            .collect();
        queue.waiting = waiting;
        drop(queue);
        self.shared.work.notify_all();
    }

    /// Whether a path is waiting or being decoded.
    #[cfg(test)]
    pub fn is_pending(&self, path: &Path) -> bool {
        let queue = self
            .shared
            .queue
            .lock()
            .expect("the queue lock is never poisoned");
        queue.running.contains(path) || queue.waiting.iter().any(|waiting| waiting == path)
    }

    /// The next finished result, if any.
    pub fn try_next(&self) -> Option<Loaded> {
        self.results.try_recv().ok()
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.closed = true;
            queue.waiting.clear();
        }
        self.shared.work.notify_all();
        // A decode in progress is not interrupted; don't wait for it.
        self.workers.clear();
    }
}

fn work(shared: &Shared, sender: &Sender<Loaded>, wake: &(dyn Fn() + Send + Sync)) {
    loop {
        let path = {
            let mut queue = shared
                .queue
                .lock()
                .expect("the queue lock is never poisoned");
            loop {
                if queue.closed {
                    return;
                }
                if let Some(path) = queue.waiting.pop_front() {
                    queue.running.insert(path.clone());
                    break path;
                }
                queue = shared
                    .work
                    .wait(queue)
                    .expect("the queue lock is never poisoned");
            }
        };
        let result = decode(&path);
        shared
            .queue
            .lock()
            .expect("the queue lock is never poisoned")
            .running
            .remove(&path);
        if sender.send(Loaded { path, result }).is_err() {
            return;
        }
        wake();
    }
}

/// Decode a file, turning a decoder panic into that file's error.
pub fn decode(path: &Path) -> Result<LoadedImage, String> {
    let start = Instant::now();
    let decoded = catch_unwind(AssertUnwindSafe(|| load_image_from_path(path)));
    let image = match decoded {
        Ok(Ok(image)) => image,
        Ok(Err(error)) => {
            warn!(path = %path.display(), %error, "could not decode");
            return Err(error.to_string());
        }
        Err(panic) => {
            let message = panic_message(panic.as_ref());
            warn!(path = %path.display(), %message, "the decoder failed");
            return Err(format!("the decoder failed: {message}"));
        }
    };
    let decode_time = start.elapsed();
    debug!(path = %path.display(), ?decode_time, "decoded");
    Ok(LoadedImage {
        file_bytes: std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0),
        image: Arc::new(image),
        decode_time,
    })
}

/// An image's statistics, or why they could not be measured.
pub struct Measured {
    pub path: PathBuf,
    pub color: ColorDescription,
    pub result: Result<Arc<Analysis>, String>,
}

/// Measures statistics on a thread per request. Requests are rare: one per
/// decoded image, and one more when Show as changes its color.
pub struct Analyzer {
    sender: Sender<Measured>,
    results: Receiver<Measured>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Analyzer {
    /// `wake` is called after each result is sent.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (sender, results) = channel();
        Self {
            sender,
            results,
            wake: Arc::new(wake),
        }
    }

    /// Measure `image` read as `color`.
    pub fn request(&self, path: PathBuf, image: Arc<DecodedImage>, color: ColorDescription) {
        let sender = self.sender.clone();
        let wake = Arc::clone(&self.wake);
        let spawned = std::thread::Builder::new()
            .name("theia-statistics".to_owned())
            .spawn(move || {
                let start = Instant::now();
                let result = catch_unwind(AssertUnwindSafe(|| analyze(&image, &color)))
                    .map(Arc::new)
                    .map_err(|panic| {
                        let message = panic_message(panic.as_ref());
                        warn!(path = %path.display(), %message, "statistics failed");
                        format!("measuring failed: {message}")
                    });
                debug!(path = %path.display(), elapsed = ?start.elapsed(), "measured");
                if sender
                    .send(Measured {
                        path,
                        color,
                        result,
                    })
                    .is_ok()
                {
                    wake();
                }
            });
        if let Err(error) = spawned {
            warn!(%error, "the statistics thread did not start");
        }
    }

    /// The next finished result, if any.
    pub fn try_next(&self) -> Option<Measured> {
        self.results.try_recv().ok()
    }
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown cause".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test_assets")
            .join(name)
    }

    #[test]
    fn decodes_in_the_background_and_wakes() {
        let (woke, woken) = channel();
        let loader = Loader::new(2, move || {
            woke.send(()).ok();
        });
        let wanted = [asset("hdr-chart-pq.png"), asset("missing.png")];
        loader.request(&wanted, |_| false);
        let mut results = Vec::new();
        while results.len() < 2 {
            woken
                .recv_timeout(Duration::from_secs(60))
                .expect("a worker finishes");
            while let Some(loaded) = loader.try_next() {
                results.push(loaded);
            }
        }
        results.sort_by(|a, b| a.path.cmp(&b.path));
        let chart = results
            .iter()
            .find(|loaded| loaded.path.ends_with("hdr-chart-pq.png"))
            .unwrap();
        let chart = chart.result.as_ref().expect("the chart decodes");
        assert!(chart.file_bytes > 0);
        assert!(chart.image.width > 0);
        let missing = results
            .iter()
            .find(|loaded| loaded.path.ends_with("missing.png"))
            .unwrap();
        assert!(missing.result.is_err());
        assert!(!loader.is_pending(&wanted[0]));
    }

    #[test]
    fn skips_what_it_already_has() {
        let loader = Loader::new(0, || {});
        let wanted = [asset("a.png"), asset("b.png")];
        loader.request(&wanted, |path| path.ends_with("a.png"));
        assert!(!loader.is_pending(&wanted[0]));
        assert!(loader.is_pending(&wanted[1]));
        // A new request replaces the queue.
        loader.request(&wanted[..1], |_| false);
        assert!(!loader.is_pending(&wanted[1]));
    }
}
