//! The temporary folder (docs/design/README.md, Write to a Temporary
//! Folder; approved on 2026-12-22): where a plugin, or a tool that asks for
//! settings, writes when its dialog's Write to says so, for trying settings
//! without filling the image's folder. Its files go under Theia's folder
//! in the system's temporary folder, then the image's folder's name, then
//! the folder they would have next to the image. Keep, on the run's
//! notice, moves what the run wrote next to the image ([`moves`],
//! [`move_file`]), and Theia deletes files older than a week when it
//! starts ([`clean`]).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use tracing::{info, warn};

use crate::tools::same_file;

/// How long a file stays in the temporary folder: Theia deletes it at the
/// first start after that.
pub const KEPT_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Where a plugin's dialog sends its file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WriteTo {
    /// Next to the image, as the plugin or tool names it: for files to
    /// keep.
    #[default]
    Next,
    /// The temporary folder, for trying settings.
    Temp,
}

impl WriteTo {
    /// Its key in a plugin's section of plugins.toml. A tool's setting
    /// can't have a `-` in its key, so the two never meet.
    pub const KEY: &str = "write-to";

    /// From its value in plugins.toml; anything but `temp` is next to the
    /// image.
    pub fn from_text(text: Option<&str>) -> Self {
        match text {
            Some("temp") => Self::Temp,
            _ => Self::Next,
        }
    }

    /// Its value in plugins.toml.
    pub fn text(self) -> &'static str {
        match self {
            Self::Next => "next",
            Self::Temp => "temp",
        }
    }

    /// The temporary folder at `root`, when the file goes there.
    pub fn temp(self, root: &Path) -> Option<&Path> {
        (self == Self::Temp).then_some(root)
    }
}

/// Theia's folder in the system's temporary folder: `%TEMP%\Theia` on
/// Windows, `/tmp/theia` elsewhere (`$TMPDIR` when it is set).
pub fn root() -> PathBuf {
    std::env::temp_dir().join(if cfg!(windows) { "Theia" } else { "theia" })
}

/// Where a run writes its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    pub output: PathBuf,
    /// For an output in the temporary folder: where it would have gone,
    /// next to the image, and where Keep moves it.
    pub keep_to: Option<PathBuf>,
}

impl Destination {
    /// For a run on `input` whose file is `next` next to the image: there,
    /// or with `temp`, the temporary folder, where it goes in that.
    pub fn new(next: PathBuf, temp: Option<&Path>, input: &Path) -> Self {
        match temp {
            Some(root) => Self {
                output: redirect(root, &next, input),
                keep_to: Some(next),
            },
            None => Self {
                output: next,
                keep_to: None,
            },
        }
    }

    /// The image itself, where the run or Keep would write over it: then
    /// the run must not start.
    pub fn over_image(&self, input: &Path) -> Option<&Path> {
        std::iter::once(&self.output)
            .chain(&self.keep_to)
            .map(PathBuf::as_path)
            .find(|path| same_file(path, input))
    }
}

/// Where a run on `input` writes in the temporary folder at `root`, in
/// place of `output` next to the image: under the image's folder's name,
/// so images of the same name from folders with different names don't
/// meet, the same path as from the image's folder. Two folders with the
/// same name share one (requirements.md, Known Gaps). An output outside
/// the image's folder keeps its own folder's name and its file name.
fn redirect(root: &Path, output: &Path, input: &Path) -> PathBuf {
    let base = input.parent();
    let mut path = root.to_owned();
    if let Some(name) = base.and_then(Path::file_name) {
        path.push(name);
    }
    match base
        .and_then(|base| output.strip_prefix(base).ok())
        .filter(|inside| !inside.as_os_str().is_empty())
    {
        Some(inside) => path.push(inside),
        None => {
            if let Some(folder) = output.parent().and_then(Path::file_name) {
                path.push(folder);
            }
            if let Some(name) = output.file_name() {
                path.push(name);
            }
        }
    }
    path
}

/// A file Keep moves from the temporary folder next to the image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    /// Where the run wrote it.
    pub from: PathBuf,
    /// Its place next to the image; once moved, where it went.
    pub to: PathBuf,
    /// Whether it replaces a file of that name, as writing next to the
    /// image would. Only the run's own output does, as Theia made its name.
    /// A name the tool picked can be another file's, so that one gets a
    /// free name instead.
    pub replaces: bool,
    /// Moved already.
    pub done: bool,
}

/// What Keep moves for a run that said it wrote `files`, whose names and
/// types can differ from the `output` it was given. `output` is in the
/// temporary folder, in place of `next` next to the image, so a file in
/// `output`'s folder, or in a folder inside that, goes to the same place
/// in `next`'s folder, under its own name. `output` itself goes to `next`,
/// and only it replaces a file there. A file elsewhere isn't among them: it
/// stays where the tool put it. This asks the disk, so it isn't for the UI
/// thread.
pub fn moves(output: &Path, next: &Path, files: &[PathBuf]) -> Vec<Move> {
    let (Some(sent), Some(place)) = (output.parent(), next.parent()) else {
        return Vec::new();
    };
    let mut moves: Vec<Move> = Vec::new();
    for file in files {
        // Compared as the disk does, since a tool can write a path another
        // way: in other letter case on Windows, or through a link.
        let inside = file
            .ancestors()
            .skip(1)
            .find(|folder| same_file(folder, sent))
            .and_then(|folder| file.strip_prefix(folder).ok());
        if let Some(inside) = inside
            && !moves.iter().any(|other| same_file(&other.from, file))
        {
            let replaces = same_file(file, output);
            moves.push(Move {
                from: file.clone(),
                to: if replaces {
                    next.to_owned()
                } else {
                    place.join(inside)
                },
                replaces,
                done: false,
            });
        }
    }
    moves
}

/// A folder in the temporary folder as the dialog shows it: from the
/// system's temporary folder's name on Windows, "Temp\Theia\Cyberpunk
/// 2077\conversions-sdr-jpeg", as the user's folders above it say little;
/// whole elsewhere, "/tmp/theia/…", with "~" for the home folder.
pub fn shown(root: &Path, path: &Path) -> String {
    let above = if cfg!(windows) {
        root.parent().and_then(Path::parent)
    } else {
        None
    };
    match above.and_then(|above| path.strip_prefix(above).ok()) {
        Some(rest) => rest.display().to_string(),
        None => crate::folder::home_as_tilde(&path.display().to_string()),
    }
}

/// What the folder holds: its files, and their size in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub files: u64,
    pub bytes: u64,
}

/// The files under `root` and their size. Links aren't followed or
/// counted.
pub fn usage(root: &Path) -> Usage {
    let mut usage = Usage::default();
    add_usage(root, &mut usage);
    usage
}

fn add_usage(folder: &Path, usage: &mut Usage) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            add_usage(&entry.path(), usage);
        } else if kind.is_file()
            && let Ok(metadata) = entry.metadata()
        {
            usage.files += 1;
            usage.bytes += metadata.len();
        }
    }
}

/// When a file was written there: the latest of its times, so that a
/// tool that gives its file the image's modified time, as hdrshot does,
/// doesn't make a new file look old. Its creation time counts on Windows,
/// and the time its entry last changed on Linux, which no program sets.
fn written(metadata: &std::fs::Metadata) -> Option<SystemTime> {
    [
        metadata.modified().ok(),
        metadata.created().ok(),
        entry_changed(metadata),
    ]
    .into_iter()
    .flatten()
    .max()
}

/// When the file's entry last changed: its writes, and its times being
/// set.
#[cfg(unix)]
fn entry_changed(metadata: &std::fs::Metadata) -> Option<SystemTime> {
    use std::os::unix::fs::MetadataExt;
    let seconds = u64::try_from(metadata.ctime()).ok()?;
    let nanos = u32::try_from(metadata.ctime_nsec()).unwrap_or(0);
    SystemTime::UNIX_EPOCH.checked_add(Duration::new(seconds, nanos))
}

/// Windows keeps no such time where std reads it; the creation time does
/// its work there.
#[cfg(not(unix))]
fn entry_changed(_metadata: &std::fs::Metadata) -> Option<SystemTime> {
    None
}

/// Whether what `metadata` describes was written more than `max_age`
/// before `now`. Without a time it isn't old.
fn is_old(metadata: &std::fs::Metadata, now: SystemTime, max_age: Duration) -> bool {
    written(metadata)
        .and_then(|written| now.duration_since(written).ok())
        .is_some_and(|age| age > max_age)
}

/// Delete the files under `root` written more than `max_age` before `now`,
/// and the folders that leaves empty; `root` itself stays. Links are left
/// alone, and not followed. An empty folder that held nothing deleted now
/// goes only once it is old itself, so a folder a run has just made for
/// its file stays. Returns what was deleted.
pub fn clean(root: &Path, now: SystemTime, max_age: Duration) -> Usage {
    let mut deleted = Usage::default();
    clean_folder(root, now, max_age, &mut deleted);
    deleted
}

/// Clean `folder`; returns whether it can go: empty now, and either
/// emptied now or old.
fn clean_folder(folder: &Path, now: SystemTime, max_age: Duration, deleted: &mut Usage) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    let mut left = false;
    let mut emptied = false;
    for entry in entries.flatten() {
        let path = entry.path();
        let (Ok(kind), Ok(metadata)) = (entry.file_type(), entry.metadata()) else {
            left = true;
            continue;
        };
        if kind.is_dir() {
            if clean_folder(&path, now, max_age, deleted) && std::fs::remove_dir(&path).is_ok() {
                emptied = true;
            } else {
                left = true;
            }
        } else if kind.is_file() && is_old(&metadata, now, max_age) {
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    deleted.files += 1;
                    deleted.bytes += metadata.len();
                    emptied = true;
                }
                Err(error) => {
                    warn!(path = %path.display(), %error, "couldn't delete an old file of the temporary folder");
                    left = true;
                }
            }
        } else {
            left = true;
        }
    }
    !left
        && (emptied
            || std::fs::metadata(folder).is_ok_and(|metadata| is_old(&metadata, now, max_age)))
}

/// Clean the temporary folder at `root` on a thread of its own, as Theia
/// starts.
pub fn clean_in_background(root: PathBuf) {
    let thread = std::thread::Builder::new()
        .name("theia-temp-clean".to_owned())
        .spawn(move || {
            let deleted = clean(&root, SystemTime::now(), KEPT_FOR);
            if deleted.files > 0 {
                info!(
                    folder = %root.display(),
                    files = deleted.files,
                    bytes = deleted.bytes,
                    "deleted files older than a week from the temporary folder"
                );
            }
        });
    if let Err(error) = thread {
        warn!(%error, "couldn't start cleaning the temporary folder");
    }
}

/// Move the file `from` to `to`, making its folder, and return where it
/// went. A file that is there is replaced only when it `replaces`;
/// otherwise this one goes to a free name beside it. Across drives, where a
/// rename can't go, it is copied and the original deleted.
pub fn move_file(from: &Path, to: &Path, replaces: bool) -> io::Result<PathBuf> {
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    match rename(from, to, replaces) {
        // Windows' ERROR_NOT_SAME_DEVICE, should it not be read as such.
        Err(error)
            if error.kind() == io::ErrorKind::CrossesDevices
                || (cfg!(windows) && error.raw_os_error() == Some(17)) =>
        {
            copy_then_delete(from, to, replaces)
        }
        moved => moved,
    }
}

/// Rename `from` to `to`, or to a free name when it doesn't replace a file.
/// The free name is looked for right before the rename, so after a copy
/// that took a while, a file made meanwhile is seen.
fn rename(from: &Path, to: &Path, replaces: bool) -> io::Result<PathBuf> {
    let to = if replaces {
        to.to_owned()
    } else {
        free_name(to)?
    };
    std::fs::rename(from, &to)?;
    Ok(to)
}

/// `path`, or when something has that name, the first free one of
/// "shot (2).png", "shot (3).png" and so on, as Explorer names them. A name
/// counts as free only when the disk says nothing is there: any other
/// answer is an error, rather than a file replaced.
fn free_name(path: &Path) -> io::Result<PathBuf> {
    let mut free = path.to_owned();
    for number in 2_u32.. {
        match free.symlink_metadata() {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(error),
        }
        let mut name = path.file_stem().unwrap_or_default().to_owned();
        name.push(format!(" ({number})"));
        if let Some(extension) = path.extension() {
            name.push(".");
            name.push(extension);
        }
        free.set_file_name(name);
    }
    Ok(free)
}

/// Copy `from` to `to` through a file beside it, so a copy cut short never
/// has the file's name, then delete `from`. When `from` can't be deleted
/// the copy still counts: the original goes with the week's cleaning.
fn copy_then_delete(from: &Path, to: &Path, replaces: bool) -> io::Result<PathBuf> {
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let to = std::fs::copy(from, &part)
        .and_then(|_| rename(&part, to, replaces))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&part);
        })?;
    if let Err(error) = std::fs::remove_file(from) {
        warn!(path = %from.display(), %error, "kept a copy, but couldn't delete the original");
    }
    Ok(to)
}

/// What About shows of the folder: measured on a thread of its own, at
/// most every two seconds while About shows.
#[derive(Default)]
pub struct UsageCheck {
    usage: Arc<Mutex<Option<Usage>>>,
    measuring: Arc<AtomicBool>,
    last: Option<Instant>,
}

impl UsageCheck {
    /// The last measure of `root`, starting a new one when it is more than
    /// two seconds old. Settings asks for a frame each second, which shows
    /// the new one.
    pub fn get(&mut self, root: &Path) -> Option<Usage> {
        let due = self
            .last
            .is_none_or(|last| last.elapsed() > Duration::from_secs(2));
        if due && !self.measuring.swap(true, Ordering::AcqRel) {
            self.last = Some(Instant::now());
            let (usage, measuring) = (Arc::clone(&self.usage), Arc::clone(&self.measuring));
            let root = root.to_owned();
            let thread = std::thread::Builder::new()
                .name("theia-temp-measure".to_owned())
                .spawn(move || {
                    let measured = self::usage(&root);
                    *usage
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(measured);
                    measuring.store(false, Ordering::Release);
                });
            if thread.is_err() {
                self.measuring.store(false, Ordering::Release);
            }
        }
        *self
            .usage
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own under the system's temporary folder, deleted
    /// when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "theia-test-{name}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn file(&self, relative: &str, bytes: usize) -> PathBuf {
            let path = self.0.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, vec![7u8; bytes]).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn write_to_reads_and_writes_its_value() {
        assert_eq!(WriteTo::from_text(Some("temp")), WriteTo::Temp);
        assert_eq!(WriteTo::from_text(Some("next")), WriteTo::Next);
        assert_eq!(WriteTo::from_text(Some("elsewhere")), WriteTo::Next);
        assert_eq!(WriteTo::from_text(None), WriteTo::Next);
        for write_to in [WriteTo::Next, WriteTo::Temp] {
            assert_eq!(WriteTo::from_text(Some(write_to.text())), write_to);
        }
    }

    #[test]
    fn a_file_goes_under_the_image_folder_name() {
        let root = Path::new("temp").join("Theia");
        let folder = Path::new("shots").join("Cyberpunk 2077");
        let input = folder.join("shot.jxr");
        // The plugin's folder, and a tool's file in the image's folder.
        assert_eq!(
            redirect(
                &root,
                &folder.join("conversions-sdr-jpeg").join("shot q95.jpg"),
                &input
            ),
            root.join("Cyberpunk 2077")
                .join("conversions-sdr-jpeg")
                .join("shot q95.jpg")
        );
        assert_eq!(
            redirect(&root, &folder.join("shot.png"), &input),
            root.join("Cyberpunk 2077").join("shot.png")
        );
        // A tool writing outside the image's folder keeps its folder's name.
        assert_eq!(
            redirect(
                &root,
                &Path::new("exports").join("upscaled").join("shot.png"),
                &input
            ),
            root.join("Cyberpunk 2077")
                .join("upscaled")
                .join("shot.png")
        );
    }

    /// A run writes next to the image, or into the temporary folder, from
    /// where Keep moves its file. Either way it says when that would be over
    /// the image.
    #[test]
    fn a_destination_says_when_it_is_the_image() {
        let root = Path::new("temp").join("Theia");
        let input = Path::new("shots").join("Game").join("shot.png");
        let next = Path::new("shots").join("Game").join("out").join("shot.png");
        let trial = root.join("Game").join("out").join("shot.png");
        let beside = Destination::new(next.clone(), None, &input);
        assert_eq!((&beside.output, &beside.keep_to), (&next, &None));
        assert_eq!(beside.over_image(&input), None);
        let sent = Destination::new(next.clone(), Some(&root), &input);
        assert_eq!((&sent.output, &sent.keep_to), (&trial, &Some(next)));
        assert_eq!(sent.over_image(&input), None);

        for temp in [None, Some(root.as_path())] {
            let over = Destination::new(input.clone(), temp, &input);
            assert_eq!(over.over_image(&input), Some(input.as_path()));
        }
    }

    /// A tool can name its files itself: each goes to the place its folder
    /// stands for, under its own name.
    #[test]
    fn files_a_tool_names_have_a_place_next_to_the_image() {
        let sent = Path::new("temp").join("Theia").join("Game").join("dlss5");
        let place = Path::new("shots").join("Game").join("dlss5");
        let places = |files: &[PathBuf]| -> Vec<(PathBuf, PathBuf)> {
            moves(&sent.join("shot.avif"), &place.join("shot.avif"), files)
                .into_iter()
                .map(|file| (file.from, file.to))
                .collect()
        };
        // Another type, another name, and a folder of its own.
        for name in ["shot.avif", "shot.png", "shot x2.png", "masks/shot.png"] {
            assert_eq!(
                places(&[sent.join(name)]),
                [(sent.join(name), place.join(name))]
            );
        }
        // One elsewhere stays there, and one named twice moves once.
        let elsewhere = Path::new("temp").join("Theia").join("log.txt");
        let png = sent.join("shot.png");
        assert_eq!(places(std::slice::from_ref(&elsewhere)), []);
        assert_eq!(
            places(&[png.clone(), elsewhere, png.clone()]),
            [(png, place.join("shot.png"))]
        );
        // Only the output it was given replaces a file there.
        let output = sent.join("shot.avif");
        let replaces: Vec<bool> = moves(
            &output,
            &place.join("shot.avif"),
            &[output.clone(), sent.join("shot.png")],
        )
        .iter()
        .map(|file| file.replaces)
        .collect();
        assert_eq!(replaces, [true, false]);
        // The same folder, written another way.
        if cfg!(windows) {
            let shouted = PathBuf::from(r"TEMP\theia\GAME\DLSS5\shot.png");
            assert_eq!(
                places(std::slice::from_ref(&shouted)),
                [(shouted, place.join("shot.png"))]
            );
        }
    }

    #[test]
    fn the_dialog_shows_the_folder_from_temp_on_windows() {
        let root = Path::new(r"C:\Users\me\AppData\Local\Temp\Theia");
        let folder = root.join("Cyberpunk 2077").join("conversions-sdr-jpeg");
        if cfg!(windows) {
            assert_eq!(
                shown(root, &folder),
                r"Temp\Theia\Cyberpunk 2077\conversions-sdr-jpeg"
            );
        } else {
            let root = Path::new("/tmp/theia");
            assert_eq!(
                shown(root, &root.join("Cyberpunk 2077")),
                "/tmp/theia/Cyberpunk 2077"
            );
        }
    }

    #[test]
    fn cleaning_deletes_only_what_is_older_than_a_week() {
        let scratch = Scratch::new("clean");
        let old = scratch.file("Game/conversions-sdr-jpeg/old.jpg", 10);
        let new = scratch.file("Game/conversions-ultra-hdr/new.jpg", 20);
        let made = scratch.0.join("Other").join("conversions-sdr-jpeg");
        std::fs::create_dir_all(&made).unwrap();
        let now = SystemTime::now();
        // Nothing is a week old yet.
        assert_eq!(clean(&scratch.0, now, KEPT_FOR), Usage::default());
        assert_eq!(
            usage(&scratch.0),
            Usage {
                files: 2,
                bytes: 30
            }
        );
        // Eight days on, both files are old, and so is the empty folder.
        let later = now + Duration::from_secs(8 * 24 * 60 * 60);
        assert_eq!(
            clean(&scratch.0, later, KEPT_FOR),
            Usage {
                files: 2,
                bytes: 30
            }
        );
        assert!(!old.exists() && !new.exists());
        assert!(!scratch.0.join("Game").exists());
        assert!(!scratch.0.join("Other").exists());
        // The folder itself stays.
        assert!(scratch.0.exists());
        assert_eq!(usage(&scratch.0), Usage::default());
    }

    #[test]
    fn an_empty_folder_just_made_stays() {
        let scratch = Scratch::new("made");
        let made = scratch.0.join("Game").join("conversions-sdr-jpeg");
        std::fs::create_dir_all(&made).unwrap();
        // A run has just made it for its file: nothing in it was deleted,
        // and it isn't old.
        clean(&scratch.0, SystemTime::now(), KEPT_FOR);
        assert!(made.exists());
    }

    #[test]
    fn a_modified_time_from_the_image_doesnt_make_a_file_old() {
        let scratch = Scratch::new("stamp");
        let file = scratch.file("Game/shot.avif", 5);
        // As hdrshot does: the image's modified time, a month ago.
        let month_ago = SystemTime::now() - Duration::from_secs(30 * 24 * 60 * 60);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(month_ago)
            .unwrap();
        clean(&scratch.0, SystemTime::now(), KEPT_FOR);
        assert!(file.exists());
    }

    #[test]
    fn keep_moves_a_file_and_replaces_one_there() {
        let scratch = Scratch::new("move");
        let from = scratch.file("temp/Game/conversions-sdr-jpeg/shot.jpg", 3);
        let to = scratch
            .0
            .join("Game")
            .join("conversions-sdr-jpeg")
            .join("shot.jpg");
        assert_eq!(move_file(&from, &to, true).unwrap(), to);
        assert!(!from.exists());
        assert_eq!(std::fs::read(&to).unwrap(), [7, 7, 7]);
        // Again, over the file from the first run.
        let again = scratch.file("temp/Game/conversions-sdr-jpeg/shot.jpg", 5);
        assert_eq!(move_file(&again, &to, true).unwrap(), to);
        assert_eq!(std::fs::read(&to).unwrap().len(), 5);
        // Across drives it is copied, then deleted, with nothing left over.
        let third = scratch.file("temp/Game/conversions-sdr-jpeg/shot.jpg", 8);
        assert_eq!(copy_then_delete(&third, &to, true).unwrap(), to);
        assert!(!third.exists());
        assert_eq!(std::fs::read(&to).unwrap().len(), 8);
        assert!(!to.with_extension("jpg.part").exists());
        // A file that isn't there says so.
        assert!(move_file(&third, &to, true).is_err());
    }

    /// A name a tool picked can be another file's, which stays: the file
    /// moved gets a number.
    #[test]
    fn a_taken_name_gets_a_number() {
        let scratch = Scratch::new("taken");
        let game = scratch.0.join("Game");
        let from = "temp/Game/shot.png";
        let to = game.join("shot.png");
        for (name, bytes) in [("shot.png", 1), ("shot (2).png", 2), ("shot (3).png", 3)] {
            let moved = move_file(&scratch.file(from, bytes), &to, false).unwrap();
            assert_eq!(moved, game.join(name));
        }
        // Across drives too, with nothing left over.
        let fourth = scratch.file(from, 4);
        let moved = copy_then_delete(&fourth, &to, false).unwrap();
        assert_eq!(moved, game.join("shot (4).png"));
        assert!(!fourth.exists());
        assert!(!game.join("shot.png.part").exists());
        for (name, bytes) in [
            ("shot.png", 1),
            ("shot (2).png", 2),
            ("shot (3).png", 3),
            ("shot (4).png", 4),
        ] {
            assert_eq!(std::fs::read(game.join(name)).unwrap().len(), bytes);
        }
        // A folder's name is taken too, and a name can have no extension.
        std::fs::create_dir(game.join("masks")).unwrap();
        let masks = scratch.file("temp/Game/masks", 5);
        assert_eq!(
            move_file(&masks, &game.join("masks"), false).unwrap(),
            game.join("masks (2)")
        );
    }
}
