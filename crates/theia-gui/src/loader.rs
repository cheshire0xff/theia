//! Decoding on worker threads (NFR-1.3). The view asks for the images it
//! wants, most wanted first; workers take them in that order, and each
//! result wakes the event loop. Thumbnails share the workers, after every
//! image wanted, so opening a tile isn't kept waiting by the rest. Statistics
//! are measured after decoding, on their own threads, so they never hold an
//! image back (FR-5.4).

use std::collections::{HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use theia_codecs::{Analysis, DecodedImage, analyze, load_image_from_path};
use theia_core::color::{ColorDescription, ProfilePreset};
use tracing::{debug, warn};

use crate::thumbs::{Cache, Entry, Made, Stamp};

/// A decoded file.
pub struct LoadedImage {
    /// Shared with the thread measuring its statistics.
    pub image: Arc<DecodedImage>,
    /// The file's size on disk.
    pub file_bytes: u64,
    pub decode_time: Duration,
}

impl LoadedImage {
    /// The color it is shown in: its own, or what Show as forces on it.
    pub fn color_as(&self, show_as: Option<ProfilePreset>) -> ColorDescription {
        match show_as {
            Some(preset) => preset.apply_to(&self.image.color),
            None => self.image.color.clone(),
        }
    }
}

/// The outcome of one request.
pub struct Loaded {
    pub path: PathBuf,
    /// The image, or why it could not be read, panics included.
    pub result: Result<LoadedImage, String>,
}

/// A thumbnail to read from the cache or make: with its pixels for a tile
/// on screen or near it, or only its facts, for the HDR count and filter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThumbJob {
    pub path: PathBuf,
    pub pixels: bool,
    /// Whether to make it when the cache doesn't have it.
    pub make: bool,
}

/// A thumbnail read or made.
pub struct Thumbed {
    pub path: PathBuf,
    /// None when it has to be made and the job said not to.
    pub made: Option<Made>,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<PathBuf>,
    running: HashSet<PathBuf>,
    thumbs_waiting: VecDeque<ThumbJob>,
    /// Read for their facts only, after every other job.
    ahead: VecDeque<PathBuf>,
    /// Those of them left out because another job had them.
    passed: HashSet<PathBuf>,
    thumbs_running: HashSet<PathBuf>,
    closed: bool,
}

enum Job {
    Image(PathBuf),
    Thumb(ThumbJob),
}

struct Shared {
    queue: Mutex<Queue>,
    work: Condvar,
    cache: Arc<Cache>,
}

/// Where a worker sends its results.
struct Senders {
    images: Sender<Loaded>,
    thumbs: Sender<Thumbed>,
}

pub struct Loader {
    shared: Arc<Shared>,
    results: Receiver<Loaded>,
    thumbs: Receiver<Thumbed>,
    workers: Vec<JoinHandle<()>>,
}

impl Loader {
    /// Start `workers` threads, keeping thumbnails in `cache`; `wake` is
    /// called after each result is sent.
    pub fn new(workers: usize, cache: Arc<Cache>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            work: Condvar::new(),
            cache,
        });
        let (images, results) = channel();
        let (thumbs, thumb_results) = channel();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let workers = (0..workers)
            .map(|index| {
                let shared = Arc::clone(&shared);
                let senders = Senders {
                    images: images.clone(),
                    thumbs: thumbs.clone(),
                };
                let wake = Arc::clone(&wake);
                std::thread::Builder::new()
                    .name(format!("theia-decode-{index}"))
                    .spawn(move || work(&shared, &senders, wake.as_ref()))
                    .expect("the decoder thread starts")
            })
            .collect();
        Self {
            shared,
            results,
            thumbs: thumb_results,
            workers,
        }
    }

    /// Drop the stored thumbnail of a file written again with its size and
    /// modified time unchanged, which the cache would take for the old one.
    pub fn forget_stored_thumbnail(&self, path: &Path) {
        std::fs::remove_file(self.shared.cache.entry_path(path)).ok();
    }

    /// Replace the thumbnail queue with `wanted`, most wanted first,
    /// leaving out those being read or made. They wait for every image.
    pub fn request_thumbnails(&self, wanted: Vec<ThumbJob>) {
        let mut queue = self
            .shared
            .queue
            .lock()
            .expect("the queue lock is never poisoned");
        let waiting = wanted
            .into_iter()
            .filter(|job| !queue.thumbs_running.contains(&job.path))
            .collect();
        queue.thumbs_waiting = waiting;
        drop(queue);
        self.shared.work.notify_all();
    }

    /// Replace the images whose facts are read once nothing else waits:
    /// the rest of a folder, which can be tens of thousands. So they are
    /// handed over once, not each time the thumbnails on screen change.
    pub fn read_ahead(&self, paths: Vec<PathBuf>) {
        let mut queue = self
            .shared
            .queue
            .lock()
            .expect("the queue lock is never poisoned");
        queue.ahead = paths.into();
        queue.passed.clear();
        drop(queue);
        self.shared.work.notify_all();
    }

    /// The next thumbnail read or made, if any.
    pub fn try_next_thumbnail(&self) -> Option<Thumbed> {
        self.thumbs.try_recv().ok()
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
            queue.thumbs_waiting.clear();
            queue.ahead.clear();
        }
        self.shared.work.notify_all();
        // A decode in progress is not interrupted; don't wait for it.
        self.workers.clear();
    }
}

fn work(shared: &Shared, senders: &Senders, wake: &(dyn Fn() + Send + Sync)) {
    loop {
        let job = {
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
                    break Job::Image(path);
                }
                if let Some(job) = queue.thumbs_waiting.pop_front() {
                    queue.thumbs_running.insert(job.path.clone());
                    break Job::Thumb(job);
                }
                if let Some(path) = queue.ahead.pop_front() {
                    // Its facts come with the other job, if that has them.
                    if !queue.thumbs_running.insert(path.clone()) {
                        queue.passed.insert(path);
                        continue;
                    }
                    break Job::Thumb(ThumbJob {
                        path,
                        pixels: false,
                        make: true,
                    });
                }
                queue = shared
                    .work
                    .wait(queue)
                    .expect("the queue lock is never poisoned");
            }
        };
        let sent = match job {
            Job::Image(path) => {
                let result = decode(&path);
                shared
                    .queue
                    .lock()
                    .expect("the queue lock is never poisoned")
                    .running
                    .remove(&path);
                senders.images.send(Loaded { path, result }).is_ok()
            }
            Job::Thumb(job) => {
                let made = thumbnail(&shared.cache, &job);
                let mut queue = shared
                    .queue
                    .lock()
                    .expect("the queue lock is never poisoned");
                queue.thumbs_running.remove(&job.path);
                if queue.passed.remove(&job.path) && made.is_none() {
                    queue.ahead.push_front(job.path.clone());
                }
                drop(queue);
                senders
                    .thumbs
                    .send(Thumbed {
                        path: job.path,
                        made,
                    })
                    .is_ok()
            }
        };
        if !sent {
            return;
        }
        wake();
    }
}

/// A thumbnail from the cache, or made from the decoded image and stored,
/// turning a panic into the file's error. None when it has to be made and
/// the job says not to.
fn thumbnail(cache: &Cache, job: &ThumbJob) -> Option<Made> {
    let start = Instant::now();
    let made = catch_unwind(AssertUnwindSafe(|| {
        if !job.make {
            return cache.kept(&job.path, job.pixels);
        }
        Some(cache.get_or_make(&job.path, job.pixels, |path| {
            decode(path).map(|loaded| loaded.image)
        }))
    }))
    .unwrap_or_else(|panic| {
        let message = panic_message(panic.as_ref());
        warn!(path = %job.path.display(), %message, "making the thumbnail failed");
        Some(Made {
            entry: Entry::Failed(format!("making its thumbnail failed: {message}")),
            // Made again only once the file changes. Without a stamp it
            // would count as a file that was missing, made again each time
            // the folder is read.
            stamp: Stamp::of(&job.path).ok(),
            fresh: false,
        })
    });
    debug!(
        path = %job.path.display(),
        kept = made.is_some(),
        fresh = made.as_ref().is_some_and(|made| made.fresh),
        elapsed = ?start.elapsed(),
        "thumbnail"
    );
    made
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

pub fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown cause".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache() -> Arc<Cache> {
        Arc::new(Cache::new(
            std::env::temp_dir().join(format!("theia-loader-{}", std::process::id())),
        ))
    }

    fn asset(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test_assets")
            .join(name)
    }

    #[test]
    fn decodes_in_the_background_and_wakes() {
        let (woke, woken) = channel();
        let loader = Loader::new(2, cache(), move || {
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
        let loader = Loader::new(0, cache(), || {});
        let wanted = [asset("a.png"), asset("b.png")];
        loader.request(&wanted, |path| path.ends_with("a.png"));
        assert!(!loader.is_pending(&wanted[0]));
        assert!(loader.is_pending(&wanted[1]));
        // A new request replaces the queue.
        loader.request(&wanted[..1], |_| false);
        assert!(!loader.is_pending(&wanted[1]));
    }

    #[test]
    fn images_go_before_thumbnails() {
        let (woke, woken) = channel();
        let cache = cache();
        let chart = asset("hdr-chart-pq.png");
        std::fs::remove_file(cache.entry_path(&chart)).ok();
        // No workers yet: queue both, then start one by hand.
        let loader = Loader::new(0, Arc::clone(&cache), || {});
        loader.request_thumbnails(vec![ThumbJob {
            path: chart.clone(),
            pixels: true,
            make: true,
        }]);
        loader.request(std::slice::from_ref(&chart), |_| false);
        let shared = Arc::clone(&loader.shared);
        let (images, image_results) = channel();
        let (thumbs, thumb_results) = channel();
        let worker = std::thread::spawn(move || {
            work(&shared, &Senders { images, thumbs }, &move || {
                woke.send(()).ok();
            });
        });
        // Each result is sent before its wake: the first is the image's.
        woken
            .recv_timeout(Duration::from_secs(60))
            .expect("the image");
        assert!(image_results.try_recv().is_ok(), "the image came first");
        woken
            .recv_timeout(Duration::from_secs(60))
            .expect("the thumbnail");
        let thumbed = thumb_results.try_recv().expect("then the thumbnail");
        let made = thumbed.made.expect("it was made");
        assert!(made.fresh);
        assert!(made.stamp.is_some());
        let Entry::Made { facts, pixels } = made.entry else {
            panic!("the chart has a thumbnail");
        };
        assert!(facts.hdr_file);
        assert!(pixels.is_some());
        drop(loader);
        worker.join().unwrap();
        std::fs::remove_file(cache.entry_path(&chart)).ok();
    }

    /// The rest of a folder waits for the thumbnails on screen, and an image
    /// being made already isn't read a second time beside it.
    #[test]
    fn the_rest_of_a_folder_is_read_last() {
        let (woke, woken) = channel();
        let missing = |name: &str| PathBuf::from("no such folder").join(name);
        let loader = Loader::new(0, cache(), || {});
        loader.read_ahead(
            ["rest.png", "running.png", "last.png"]
                .map(missing)
                .to_vec(),
        );
        loader.request_thumbnails(vec![ThumbJob {
            path: missing("shown.png"),
            pixels: true,
            make: true,
        }]);
        let shared = Arc::clone(&loader.shared);
        let running = missing("running.png");
        shared.queue.lock().unwrap().thumbs_running.insert(running);
        let (images, _images) = channel();
        let (thumbs, results) = channel();
        let worker = std::thread::spawn(move || {
            work(&shared, &Senders { images, thumbs }, &move || {
                woke.send(()).ok();
            });
        });
        for name in ["shown.png", "rest.png", "last.png"] {
            woken
                .recv_timeout(Duration::from_secs(60))
                .expect("a thumbnail");
            assert_eq!(results.try_recv().unwrap().path, missing(name));
        }
        drop(loader);
        worker.join().unwrap();
    }

    /// Scrolling fast asks only for thumbnails already kept. One that isn't
    /// comes back unmade, and the rest of the folder still gets to it.
    #[test]
    fn a_thumbnail_can_be_asked_for_only_if_kept() {
        let (woke, woken) = channel();
        let cache = cache();
        let image = asset("hdr-chart-ultrahdr.jpg");
        std::fs::remove_file(cache.entry_path(&image)).ok();
        let loader = Loader::new(0, Arc::clone(&cache), || {});
        loader.request_thumbnails(vec![ThumbJob {
            path: image.clone(),
            pixels: true,
            make: false,
        }]);
        // As if the other worker had come to it meanwhile.
        let shared = Arc::clone(&loader.shared);
        shared.queue.lock().unwrap().passed.insert(image.clone());
        let (images, _images) = channel();
        let (thumbs, results) = channel();
        let worker = std::thread::spawn(move || {
            work(&shared, &Senders { images, thumbs }, &move || {
                woke.send(()).ok();
            });
        });
        let next = || {
            woken
                .recv_timeout(Duration::from_secs(60))
                .expect("an answer");
            results.try_recv().unwrap().made
        };
        assert!(next().is_none(), "it isn't kept yet");
        assert!(next().expect("made for the folder").fresh);
        loader.request_thumbnails(vec![ThumbJob {
            path: image.clone(),
            pixels: true,
            make: false,
        }]);
        let kept = next().expect("kept now");
        assert!(!kept.fresh);
        assert!(matches!(
            kept.entry,
            Entry::Made {
                pixels: Some(_),
                ..
            }
        ));
        drop(loader);
        worker.join().unwrap();
        std::fs::remove_file(cache.entry_path(&image)).ok();
    }
}
