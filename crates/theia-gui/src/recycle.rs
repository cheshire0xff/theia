//! Moving images to the system's trash (FR-4.5): the Recycle Bin on
//! Windows, the Trash on Linux, through the `trash` crate. Theia never
//! deletes a file for good: Undo, Explorer or Dolphin puts it back. The
//! moves run in order on a thread of their own, as the shell can take a
//! moment, and wake the window when done.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use tracing::{info, warn};

use crate::folder;
use crate::runs::Wake;
use crate::tools::same_file;

/// What the system's trash is called here, as Explorer and Dolphin say.
pub fn bin_name() -> &'static str {
    if cfg!(windows) {
        "Recycle Bin"
    } else {
        "Trash"
    }
}

/// What the notice shows: the last move, which Undo puts back, and what
/// went wrong, if anything.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notice {
    /// The images the last move took. Undo puts them back.
    pub moved: Vec<PathBuf>,
    /// The image with the same name as the one moved, in another format,
    /// such as a capture's AVIF beside its JXR: Also move takes it too.
    pub partner: Option<PathBuf>,
    pub problem: Option<Problem>,
}

/// Images that weren't moved, or weren't put back, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub paths: Vec<PathBuf>,
    pub why: String,
    /// Putting back failed, rather than moving.
    pub putting_back: bool,
}

/// A job done, for the app to follow.
#[derive(Debug, PartialEq)]
pub enum Done {
    /// They left their folder.
    Moved(Vec<PathBuf>),
    /// They are back where they were.
    PutBack(Vec<PathBuf>),
}

enum Job {
    /// `joins` adds the images to the last move, as Also move does, so
    /// Undo puts them all back.
    Move {
        paths: Vec<PathBuf>,
        joins: bool,
    },
    PutBack(Vec<PathBuf>),
}

enum Outcome {
    Moved {
        moved: Vec<PathBuf>,
        problem: Option<Problem>,
        joins: bool,
        partner: Option<PathBuf>,
    },
    PutBack {
        restored: Vec<PathBuf>,
        problem: Option<Problem>,
    },
}

pub struct Recycle {
    jobs: Sender<Job>,
    outcomes: Receiver<Outcome>,
    notice: Option<Notice>,
    /// Images on their way, which a second Del before the view moves on
    /// leaves alone.
    moving: HashSet<PathBuf>,
}

impl Recycle {
    pub fn new(wake: Wake) -> Self {
        let (jobs, waiting) = channel();
        let (done, outcomes) = channel();
        std::thread::Builder::new()
            .name("theia-recycle".to_owned())
            .spawn(move || {
                for job in waiting {
                    if done.send(run(job)).is_err() {
                        return;
                    }
                    wake();
                }
            })
            .expect("the recycle thread starts");
        Self {
            jobs,
            outcomes,
            notice: None,
            moving: HashSet::new(),
        }
    }

    /// Move images to the trash, as Del does. `joins` adds them to the
    /// last move, as Also move does.
    pub fn move_to_bin(&mut self, paths: Vec<PathBuf>, joins: bool) {
        let paths: Vec<PathBuf> = paths
            .into_iter()
            .filter(|path| self.moving.insert(path.clone()))
            .collect();
        if !paths.is_empty() {
            self.jobs.send(Job::Move { paths, joins }).ok();
        }
    }

    /// Undo: put back what the last move took.
    pub fn put_back(&self) {
        if let Some(notice) = &self.notice
            && !notice.moved.is_empty()
        {
            self.jobs.send(Job::PutBack(notice.moved.clone())).ok();
        }
    }

    pub fn dismiss(&mut self) {
        self.notice = None;
    }

    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    /// The jobs done since last asked, with the notice brought up to date:
    /// a new move replaces it, Also move adds to it, and Undo closes it.
    pub fn take_done(&mut self) -> Vec<Done> {
        let mut done = Vec::new();
        while let Ok(outcome) = self.outcomes.try_recv() {
            match outcome {
                Outcome::Moved {
                    moved,
                    problem,
                    joins,
                    partner,
                } => {
                    for path in moved.iter().chain(problem.iter().flat_map(|p| &p.paths)) {
                        self.moving.remove(path);
                    }
                    let mut notice = match self.notice.take() {
                        Some(notice) if joins => Notice {
                            partner: None,
                            ..notice
                        },
                        _ => Notice {
                            partner,
                            ..Notice::default()
                        },
                    };
                    notice.moved.extend(moved.iter().cloned());
                    notice.problem = problem;
                    if !notice.moved.is_empty() || notice.problem.is_some() {
                        self.notice = Some(notice);
                    }
                    if !moved.is_empty() {
                        done.push(Done::Moved(moved));
                    }
                }
                Outcome::PutBack { restored, problem } => {
                    match problem {
                        None => self.notice = None,
                        // What is still in the trash stays for Undo to try
                        // again.
                        Some(problem) => {
                            self.notice = Some(Notice {
                                moved: problem.paths.clone(),
                                partner: None,
                                problem: Some(problem),
                            });
                        }
                    }
                    if !restored.is_empty() {
                        done.push(Done::PutBack(restored));
                    }
                }
            }
        }
        done
    }
}

fn run(job: Job) -> Outcome {
    match job {
        Job::Move { paths, joins } => {
            let (moved, problem) = move_all(paths);
            // Only a lone image's other format: Also move would otherwise
            // be unclear about which.
            let partner = match (joins, moved.as_slice()) {
                (false, [only]) => partner_of(only),
                _ => None,
            };
            Outcome::Moved {
                moved,
                problem,
                joins,
                partner,
            }
        }
        Job::PutBack(paths) => {
            let (restored, problem) = put_back_all(paths);
            Outcome::PutBack { restored, problem }
        }
    }
}

/// Move what can go to the trash; the rest stays, with why.
fn move_all(paths: Vec<PathBuf>) -> (Vec<PathBuf>, Option<Problem>) {
    let (present, missing): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|path| path.is_file());
    let (allowed, refused): (Vec<PathBuf>, Vec<PathBuf>) =
        present.into_iter().partition(|path| has_bin(path));
    let mut why = if !refused.is_empty() {
        Some(format!(
            "Its drive has no {}, and Theia never deletes a file for good.",
            bin_name()
        ))
    } else if !missing.is_empty() {
        Some("It isn't there any more.".to_owned())
    } else {
        None
    };
    if !allowed.is_empty() {
        match ::trash::delete_all(&allowed) {
            Ok(()) => info!(count = allowed.len(), "moved to the {}", bin_name()),
            Err(error) => {
                warn!(%error, "could not move to the {}", bin_name());
                why.get_or_insert_with(|| error.to_string());
            }
        }
    }
    // What left its place went; a failure can leave some behind.
    let (left, moved): (Vec<PathBuf>, Vec<PathBuf>) =
        allowed.into_iter().partition(|path| is_there(path));
    let failed: Vec<PathBuf> = refused.into_iter().chain(missing).chain(left).collect();
    let problem = (!failed.is_empty()).then(|| Problem {
        paths: failed,
        why: why.unwrap_or_else(|| "It is still there.".to_owned()),
        putting_back: false,
    });
    (moved, problem)
}

/// Put images back from the trash, each from its newest entry there.
fn put_back_all(paths: Vec<PathBuf>) -> (Vec<PathBuf>, Option<Problem>) {
    // The file that came back in the image's place: there, but not put back.
    let mut clash = None;
    let why = match ::trash::os_limited::list() {
        Ok(items) => {
            let wanted: Vec<_> = paths
                .iter()
                .filter_map(|path| {
                    let name = path.file_name()?;
                    let parent = path.parent()?;
                    items
                        .iter()
                        .filter(|item| {
                            item.name == name && same_file(&item.original_parent, parent)
                        })
                        .max_by_key(|item| item.time_deleted)
                        .cloned()
                })
                .collect();
            match ::trash::os_limited::restore_all(wanted) {
                Ok(()) => None,
                Err(::trash::Error::RestoreCollision { path, .. }) => {
                    let why = format!(
                        "{} is there again, so Theia left the one in the {}.",
                        folder::file_name(&path),
                        bin_name()
                    );
                    clash = Some(path);
                    Some(why)
                }
                Err(error) => Some(error.to_string()),
            }
        }
        Err(error) => Some(error.to_string()),
    };
    if let Some(why) = &why {
        warn!(%why, "could not put back from the {}", bin_name());
    }
    let (restored, failed): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|path| {
        let clashed = clash.as_ref().is_some_and(|clash: &PathBuf| {
            clash.file_name() == path.file_name()
                && clash
                    .parent()
                    .zip(path.parent())
                    .is_some_and(|(a, b)| same_file(a, b))
        });
        is_there(path) && !clashed
    });
    let problem = (!failed.is_empty()).then(|| Problem {
        paths: failed,
        why: why.unwrap_or_else(|| format!("It isn't in the {}.", bin_name())),
        putting_back: true,
    });
    (restored, problem)
}

/// Whether something is at `path`. A link counts even when it leads
/// nowhere: the trash takes the link, not the image it leads to, which can
/// be gone or in the trash itself.
fn is_there(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// The image in the same folder with the same name in another format.
fn partner_of(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?;
    folder::list_images(path.parent()?)
        .ok()?
        .into_iter()
        .find(|file| file.file_stem() == Some(stem))
}

/// Whether the file's drive has a Recycle Bin: only fixed drives do.
/// Windows deletes files on network and removable drives for good.
#[cfg(windows)]
fn has_bin(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Component;

    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;

    /// What GetDriveTypeW says of a fixed drive (WinBase.h).
    const DRIVE_FIXED: u32 = 3;
    // Its root, such as `C:\` or `\\server\share\`.
    let root: PathBuf = path
        .components()
        .take_while(|component| matches!(component, Component::Prefix(_) | Component::RootDir))
        .collect();
    let wide: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a nul-terminated path that outlives the call.
    unsafe { GetDriveTypeW(wide.as_ptr()) == DRIVE_FIXED }
}

/// On Linux a drive without a Trash of its own sends files to the home
/// Trash, copying them if need be; it never deletes them.
#[cfg(not(windows))]
fn has_bin(_path: &Path) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;

    fn wait_for(recycle: &mut Recycle) -> Vec<Done> {
        let started = Instant::now();
        loop {
            let done = recycle.take_done();
            if !done.is_empty() {
                return done;
            }
            assert!(started.elapsed() < Duration::from_secs(30), "it was done");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A real move to the system's trash and back, with the other format
    /// offered and Also move joining the move.
    #[test]
    fn an_image_goes_to_the_bin_and_comes_back() {
        let folder = std::env::temp_dir().join(format!("theia-recycle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let jxr = folder.join("theia test shot.jxr");
        let avif = folder.join("theia test shot.avif");
        std::fs::write(&jxr, b"jxr").unwrap();
        std::fs::write(&avif, b"avif").unwrap();
        assert!(has_bin(&jxr), "the temporary folder is on a fixed drive");

        let mut recycle = Recycle::new(Arc::new(|| {}));
        recycle.move_to_bin(vec![jxr.clone()], false);
        assert_eq!(wait_for(&mut recycle), [Done::Moved(vec![jxr.clone()])]);
        assert!(!jxr.exists());
        let notice = recycle.notice().unwrap().clone();
        assert_eq!(notice.moved, std::slice::from_ref(&jxr));
        assert_eq!(notice.partner.as_deref(), Some(avif.as_path()));

        recycle.move_to_bin(vec![avif.clone()], true);
        assert_eq!(wait_for(&mut recycle), [Done::Moved(vec![avif.clone()])]);
        let notice = recycle.notice().unwrap().clone();
        assert_eq!(notice.moved, [jxr.clone(), avif.clone()]);
        assert_eq!(notice.partner, None);

        recycle.put_back();
        let done = wait_for(&mut recycle);
        assert_eq!(done, [Done::PutBack(vec![jxr.clone(), avif.clone()])]);
        assert_eq!(std::fs::read(&jxr).unwrap(), b"jxr");
        assert_eq!(std::fs::read(&avif).unwrap(), b"avif");
        assert_eq!(recycle.notice(), None, "Undo closes the notice");

        // A file made again where the image was keeps Undo from putting it
        // back, and the notice says so.
        recycle.move_to_bin(vec![jxr.clone()], false);
        assert_eq!(wait_for(&mut recycle), [Done::Moved(vec![jxr.clone()])]);
        std::fs::write(&jxr, b"new").unwrap();
        recycle.put_back();
        let started = Instant::now();
        while recycle
            .notice()
            .is_none_or(|notice| notice.problem.is_none())
        {
            assert!(recycle.take_done().is_empty(), "nothing was put back");
            assert!(started.elapsed() < Duration::from_secs(30), "it was done");
            std::thread::sleep(Duration::from_millis(20));
        }
        let problem = recycle.notice().unwrap().problem.clone().unwrap();
        assert_eq!(problem.paths, std::slice::from_ref(&jxr));
        assert!(problem.putting_back);
        assert_eq!(std::fs::read(&jxr).unwrap(), b"new");
        std::fs::remove_file(&jxr).unwrap();
        recycle.put_back();
        assert_eq!(wait_for(&mut recycle), [Done::PutBack(vec![jxr.clone()])]);
        assert_eq!(std::fs::read(&jxr).unwrap(), b"jxr");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Moving a link takes the link: the image it leads to stays. Both
    /// marked at once go and come back too, though the link leads nowhere
    /// while its image is gone.
    #[test]
    fn a_link_goes_to_the_bin_without_its_image() {
        let folder =
            std::env::temp_dir().join(format!("theia-recycle-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let image = folder.join("theia test real.png");
        let link = folder.join("theia test link.png");
        std::fs::write(&image, b"image").unwrap();
        if !folder::link_file(&image, &link) {
            let _ = std::fs::remove_dir_all(&folder);
            return;
        }

        let mut recycle = Recycle::new(Arc::new(|| {}));
        recycle.move_to_bin(vec![link.clone()], false);
        assert_eq!(wait_for(&mut recycle), [Done::Moved(vec![link.clone()])]);
        assert!(!is_there(&link));
        assert_eq!(std::fs::read(&image).unwrap(), b"image", "it stays");
        recycle.put_back();
        assert_eq!(wait_for(&mut recycle), [Done::PutBack(vec![link.clone()])]);
        assert_eq!(std::fs::read(&link).unwrap(), b"image");

        let both = vec![image.clone(), link.clone()];
        recycle.move_to_bin(both.clone(), false);
        assert_eq!(wait_for(&mut recycle), [Done::Moved(both.clone())]);
        assert!(!is_there(&image) && !is_there(&link));
        assert_eq!(recycle.notice().unwrap().problem, None);
        recycle.put_back();
        assert_eq!(wait_for(&mut recycle), [Done::PutBack(both)]);
        assert_eq!(std::fs::read(&image).unwrap(), b"image");
        assert_eq!(std::fs::read(&link).unwrap(), b"image");

        // Its image gone meanwhile, the link still comes back.
        recycle.move_to_bin(vec![link.clone()], false);
        assert_eq!(wait_for(&mut recycle), [Done::Moved(vec![link.clone()])]);
        std::fs::remove_file(&image).unwrap();
        recycle.put_back();
        assert_eq!(wait_for(&mut recycle), [Done::PutBack(vec![link.clone()])]);
        assert_eq!(recycle.notice(), None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_missing_file_says_it_wasnt_moved() {
        let missing = std::env::temp_dir().join("theia-recycle-no-such-file.png");
        let mut recycle = Recycle::new(Arc::new(|| {}));
        recycle.move_to_bin(vec![missing.clone()], false);
        let started = Instant::now();
        while recycle.take_done().is_empty() && recycle.notice().is_none() {
            assert!(started.elapsed() < Duration::from_secs(30), "it was done");
            std::thread::sleep(Duration::from_millis(20));
        }
        let notice = recycle.notice().unwrap();
        assert!(notice.moved.is_empty());
        let problem = notice.problem.as_ref().unwrap();
        assert_eq!(problem.paths, [missing]);
        assert!(!problem.putting_back);
    }
}
