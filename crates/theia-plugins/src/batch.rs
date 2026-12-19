//! Converting many images at once, as `theia-cli` does: inputs given as
//! files, folders and patterns such as `*.jxr`, images whose file is
//! already there skipped, several converted at once, and a summary at the
//! end. A failed image doesn't stop the others.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::{Error, Job};

/// Whether `path` has the extension of an image Theia reads.
pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| theia_codecs::EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// The images `inputs` name, in order and each once: a file as it is, a
/// folder's images (not its subfolders'), and a pattern's matches. Windows
/// shells pass `*.jxr` on as it is, so patterns are expanded here: `*` and
/// `?` in a path's last part, without letter case on Windows. A path that
/// is there is taken as it is, even with `*` or `?` in it, as Linux names
/// may have them. A file named two ways, such as `a.jxr` and `./a.jxr`,
/// comes once.
pub fn expand(inputs: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut images = Vec::new();
    for input in inputs {
        let text = input.to_string_lossy();
        let name = input.file_name().map(|name| name.to_string_lossy());
        if !input.exists() && name.as_deref().is_some_and(has_wildcards) {
            let folder = input
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty());
            if folder.is_some_and(|folder| has_wildcards(&folder.to_string_lossy())) {
                return Err(format!("Only a path's last part can have * or ?: {text}"));
            }
            let pattern = name.unwrap_or_default();
            let found: Vec<PathBuf> = folder_images(folder.unwrap_or(Path::new(".")))?
                .into_iter()
                .filter(|path| {
                    path.file_name()
                        .is_some_and(|name| matches(&pattern, &name.to_string_lossy()))
                })
                .collect();
            if found.is_empty() {
                return Err(format!("No image matches {text}"));
            }
            images.extend(found);
        } else if input.is_dir() {
            images.extend(folder_images(input)?);
        } else if input.is_file() {
            images.push(input.clone());
        } else {
            return Err(format!("{text} isn't there"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    images.retain(|path| seen.insert(same_file_key(path)));
    Ok(images)
}

/// `path` spelled one way for each file: absolute, without `.` parts, and
/// on Windows, where names ignore letter case, in lower case. Two paths
/// with the same key name the same file, so a batch doesn't convert it
/// twice at once into one output.
fn same_file_key(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    if cfg!(windows) {
        PathBuf::from(absolute.to_string_lossy().to_lowercase())
    } else {
        absolute
    }
}

fn has_wildcards(text: &str) -> bool {
    text.contains(['*', '?'])
}

/// The images in `folder`, by name.
fn folder_images(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(folder)
        .map_err(|error| format!("Couldn't read {}: {error}", folder.display()))?;
    let mut images: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| is_image(path))
        .collect();
    images.sort();
    Ok(images)
}

/// Whether `name` matches `pattern`, where `*` is any text and `?` any one
/// character. Letter case counts except on Windows.
pub fn matches(pattern: &str, name: &str) -> bool {
    let fold = |text: &str| -> Vec<char> {
        if cfg!(windows) {
            text.chars().flat_map(char::to_lowercase).collect()
        } else {
            text.chars().collect()
        }
    };
    let (pattern, name) = (fold(pattern), fold(name));
    // The usual backtracking match: on a mismatch, let the last * take
    // one more character.
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&c) if c == '?' || c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((star_p, star_n)) => {
                    p = star_p + 1;
                    n = star_n + 1;
                    star = Some((star_p, star_n + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// How many images convert at once unless asked: half the processor's
/// threads, at most 4. Each image's tone mapping uses every thread anyway;
/// several at once keep them busy while others decode and encode, which
/// use one. A 4K capture takes about 200 MB while it converts.
pub fn default_jobs() -> usize {
    let threads = std::thread::available_parallelism().map_or(2, usize::from);
    (threads / 2).clamp(1, 4)
}

/// One image and the file it becomes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub input: PathBuf,
    pub output: PathBuf,
}

/// How one image went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Converted(Duration),
    /// Its file was there already.
    AlreadyDone,
    /// It's SDR already.
    NotHdr,
    /// It's HDR already.
    NotSdr,
    Failed(String),
}

/// How the whole batch went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub converted: usize,
    pub already_done: usize,
    pub not_hdr: usize,
    pub not_sdr: usize,
    /// Each image that failed, and why.
    pub failed: Vec<(PathBuf, String)>,
    pub took: Duration,
}

impl Summary {
    pub fn succeeded(&self) -> bool {
        self.failed.is_empty()
    }

    /// The batch in a line: "Converted 12 images in 9.4 s. Skipped 3
    /// already converted and 5 SDR images. 1 failed." SDR to HDR skips HDR
    /// images instead.
    pub fn line(&self) -> String {
        let images = |count: usize| {
            if count == 1 {
                "1 image".to_owned()
            } else {
                format!("{count} images")
            }
        };
        let mut line = format!(
            "Converted {} in {:.1} s.",
            images(self.converted),
            self.took.as_secs_f64()
        );
        let mut skipped = Vec::new();
        if self.already_done > 0 {
            skipped.push(format!("{} already converted", self.already_done));
        }
        for (count, kind) in [(self.not_hdr, "SDR"), (self.not_sdr, "HDR")] {
            match count {
                0 => {}
                1 => skipped.push(format!("1 {kind} image")),
                _ => skipped.push(format!("{count} {kind} images")),
            }
        }
        if let Some((last, rest)) = skipped.split_last()
            && !rest.is_empty()
        {
            line.push_str(&format!(" Skipped {} and {last}.", rest.join(", ")));
        } else if let Some(only) = skipped.first() {
            line.push_str(&format!(" Skipped {only}."));
        }
        if !self.failed.is_empty() {
            line.push_str(&format!(" {} failed.", self.failed.len()));
        }
        line
    }
}

/// Convert each item, `jobs` at a time, skipping those whose output is
/// there unless `overwrite`. `report` hears of each image as it ends, with
/// how many have ended so far and how many will run; skipped images are
/// only counted. An item that would write the same file as an earlier one
/// fails at once, reported with 0 ended.
pub fn run(
    items: &[Item],
    jobs: usize,
    overwrite: bool,
    convert: impl Fn(&Item, &Job) -> Result<(), Error> + Sync,
    report: impl Fn(usize, usize, &Item, &Outcome) + Sync,
) -> Summary {
    let start = Instant::now();
    let mut summary = Summary::default();
    let mut todo = Vec::new();
    let mut outputs: HashMap<PathBuf, &Path> = HashMap::new();
    for item in items {
        let output = same_file_key(&item.output);
        if let Some(first) = outputs.get(&output) {
            let why = format!("It would write the same file as {}", first.display());
            report(0, 0, item, &Outcome::Failed(why.clone()));
            summary.failed.push((item.input.clone(), why));
        } else if !overwrite && item.output.exists() {
            summary.already_done += 1;
        } else {
            todo.push(item);
        }
        outputs.entry(output).or_insert(item.input.as_path());
    }

    let next = AtomicUsize::new(0);
    let ended = AtomicUsize::new(0);
    let outcomes = Mutex::new(Vec::new());
    let stop = AtomicBool::new(false);
    let quiet = |_: &str| {};
    std::thread::scope(|scope| {
        for _ in 0..jobs.max(1).min(todo.len()) {
            scope.spawn(|| {
                let job = Job::new(&quiet, &stop);
                while let Some(item) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let began = Instant::now();
                    let outcome = match convert(item, &job) {
                        Ok(()) => Outcome::Converted(began.elapsed()),
                        Err(Error::NotHdr) => Outcome::NotHdr,
                        Err(Error::NotSdr) => Outcome::NotSdr,
                        Err(error) => Outcome::Failed(error.to_string()),
                    };
                    let ended = ended.fetch_add(1, Ordering::Relaxed) + 1;
                    report(ended, todo.len(), item, &outcome);
                    outcomes
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .push((item.input.clone(), outcome));
                }
            });
        }
    });
    for (input, outcome) in outcomes
        .into_inner()
        .unwrap_or_else(|poison| poison.into_inner())
    {
        match outcome {
            Outcome::Converted(_) => summary.converted += 1,
            Outcome::AlreadyDone => summary.already_done += 1,
            Outcome::NotHdr => summary.not_hdr += 1,
            Outcome::NotSdr => summary.not_sdr += 1,
            Outcome::Failed(why) => summary.failed.push((input, why)),
        }
    }
    summary.failed.sort();
    summary.took = start.elapsed();
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_names() {
        assert!(matches("*.jxr", "shot.jxr"));
        assert!(!matches("*.jxr", "shot.jxr.jpg"));
        assert!(matches("shot ?.*", "shot 1.png"));
        assert!(!matches("shot ?.*", "shot 12.png"));
        assert!(matches("*Forza*", "Forza Horizon 6 Screenshot.jxr"));
        assert!(matches("*", ""));
        assert!(matches("a*b*c", "aXXbYYc"));
        assert!(!matches("a*b*c", "aXXbYY"));
        assert_eq!(matches("*.JXR", "shot.jxr"), cfg!(windows));
    }

    #[test]
    fn the_summary_says_what_happened() {
        let mut summary = Summary {
            converted: 12,
            already_done: 3,
            not_hdr: 1,
            took: Duration::from_millis(9_400),
            ..Summary::default()
        };
        assert_eq!(
            summary.line(),
            "Converted 12 images in 9.4 s. Skipped 3 already converted and 1 SDR image."
        );
        summary.failed.push(("bad.jxr".into(), "broken".into()));
        assert!(summary.line().ends_with(" 1 failed."));
        assert!(!summary.succeeded());
        // SDR to HDR's batch skips HDR images.
        let hdr = Summary {
            converted: 2,
            not_sdr: 3,
            took: Duration::from_millis(1_500),
            ..Summary::default()
        };
        assert_eq!(
            hdr.line(),
            "Converted 2 images in 1.5 s. Skipped 3 HDR images."
        );
        let all = Summary {
            already_done: 1,
            not_hdr: 1,
            ..hdr
        };
        assert!(
            all.line()
                .ends_with("Skipped 1 already converted, 1 SDR image and 3 HDR images."),
            "{}",
            all.line()
        );
    }

    /// A folder with two captures, an SDR image, a broken file, something
    /// that isn't an image and a subfolder.
    fn folder(test: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("theia batch {test} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        for name in [
            "b.jxr",
            "a.JXR",
            "c.png",
            "broken.avif",
            "notes.txt",
            "sub/d.jxr",
        ] {
            std::fs::write(folder.join(name), name).unwrap();
        }
        folder
    }

    #[test]
    fn expands_folders_and_patterns() {
        let folder = folder("expand");
        let names = |paths: Vec<PathBuf>| -> Vec<String> {
            paths
                .iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(
            names(expand(std::slice::from_ref(&folder)).unwrap()),
            ["a.JXR", "b.jxr", "broken.avif", "c.png"]
        );
        let pattern = folder.join("*.jxr");
        let jxr = if cfg!(windows) {
            vec!["a.JXR", "b.jxr"]
        } else {
            vec!["b.jxr"]
        };
        assert_eq!(names(expand(std::slice::from_ref(&pattern)).unwrap()), jxr);
        // A file named twice, by itself and by the pattern, comes once,
        // even when spelled another way.
        let both = expand(&[folder.join(".").join("b.jxr"), pattern]).unwrap();
        assert_eq!(
            both.iter().filter(|path| path.ends_with("b.jxr")).count(),
            1
        );
        assert!(
            expand(&[folder.join("*.webp")])
                .unwrap_err()
                .starts_with("No image matches")
        );
        assert!(
            expand(&[folder.join("gone.jxr")])
                .unwrap_err()
                .ends_with("isn't there")
        );
        assert!(expand(&[folder.join("*").join("d.jxr")]).is_err());
        // A path that is there is taken as it is, * and all.
        if !cfg!(windows) {
            std::fs::create_dir_all(folder.join("what?")).unwrap();
            std::fs::write(folder.join("what?").join("e.jxr"), "e").unwrap();
            assert_eq!(
                names(expand(&[folder.join("what?").join("e.jxr")]).unwrap()),
                ["e.jxr"]
            );
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_batch_skips_what_is_done_and_goes_on_past_failures() {
        let folder = folder("run");
        let items: Vec<Item> = ["a.JXR", "b.jxr", "c.png", "broken.avif"]
            .iter()
            .map(|name| Item {
                input: folder.join(name),
                output: folder.join("out").join(format!("{name}.jpg")),
            })
            .collect();
        std::fs::create_dir_all(folder.join("out")).unwrap();
        std::fs::write(&items[0].output, "done before").unwrap();
        let convert = |item: &Item, _: &Job| match item.input.extension().unwrap().to_str() {
            Some("png") => Err(Error::NotHdr),
            Some("avif") => Err(Error::Read("broken".into())),
            _ => {
                std::fs::write(&item.output, "new").map_err(|error| Error::Write(error.to_string()))
            }
        };
        let reported = Mutex::new(Vec::new());
        let report = |ended: usize, total: usize, item: &Item, _: &Outcome| {
            assert_eq!(total, 3, "the images that run, not the skipped one");
            reported.lock().unwrap().push((ended, item.input.clone()));
        };
        let summary = run(&items, 2, false, convert, report);
        assert_eq!(
            (summary.converted, summary.already_done, summary.not_hdr),
            (1, 1, 1)
        );
        assert_eq!(
            summary.failed,
            [(
                items[3].input.clone(),
                "Couldn't read the image: broken".to_owned()
            )]
        );
        assert_eq!(
            std::fs::read_to_string(&items[0].output).unwrap(),
            "done before"
        );
        let mut ended: Vec<usize> = reported.lock().unwrap().iter().map(|(n, _)| *n).collect();
        ended.sort();
        assert_eq!(ended, [1, 2, 3], "every image that ran, skipped ones not");

        let again = run(&items, 2, true, convert, |_, _, _, _| {});
        assert_eq!((again.converted, again.already_done), (2, 0));
        assert_eq!(std::fs::read_to_string(&items[0].output).unwrap(), "new");

        // The same output, spelled another way, is still the same file.
        let out = items[1].output.parent().unwrap();
        let mut other = out.join(".").join(items[1].output.file_name().unwrap());
        if cfg!(windows) {
            other = PathBuf::from(other.to_string_lossy().to_uppercase());
        }
        let twice = [
            items[1].clone(),
            Item {
                input: items[0].input.clone(),
                output: other,
            },
        ];
        let summary = run(&twice, 2, true, convert, |_, _, _, _| {});
        assert_eq!(summary.converted, 1);
        assert!(
            summary.failed[0]
                .1
                .starts_with("It would write the same file as")
        );
        let _ = std::fs::remove_dir_all(&folder);
    }
}
