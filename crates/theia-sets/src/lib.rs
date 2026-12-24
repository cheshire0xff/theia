//! A folder's sets: images kept together for comparing (FR-6.5). They are
//! in one small file beside the images, `theia-sets.toml`, and the images
//! stay as they are. Theia and `theia-cli sets` both read and write it
//! through here:
//!
//! ```toml
//! [[set]]
//! images = [
//!   { file = "lake 00.07.07.avif", label = "DLSS 5 on" },
//!   { file = "lake 00.07.10.avif", label = "DLSS 5 off" },
//! ]
//! ```
//!
//! A set is its images: two sets never have the same ones, in whatever
//! order. An image in a folder inside is written with it, as
//! `conversions/lake.jpg`, with `/` on every system.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, Value};

pub const FILE_NAME: &str = "theia-sets.toml";

/// How many images a set has, as many as Compare takes.
pub const IMAGES: std::ops::RangeInclusive<usize> = 2..=8;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Image {
    pub path: PathBuf,
    /// Shown in place of the file name; empty for none.
    pub label: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Set {
    pub images: Vec<Image>,
}

impl Set {
    pub fn has(&self, path: &Path) -> bool {
        self.label_of(path).is_some()
    }

    /// An image's label, empty for none, if the set has the image.
    pub fn label_of(&self, path: &Path) -> Option<&str> {
        let image = self.images.iter().find(|image| image.path == path)?;
        Some(&image.label)
    }

    /// Whether these are one set: the same images, in whatever order.
    pub fn is(&self, other: &Self) -> bool {
        self.images.len() == other.images.len()
            && self.images.iter().all(|image| other.has(&image.path))
    }
}

/// The folder whose file keeps a set of these images: the one that holds
/// them all. None for images on different drives, which have none.
pub fn folder_of<'a>(images: impl IntoIterator<Item = &'a Path>) -> Option<PathBuf> {
    let mut images = images.into_iter();
    let mut folder = images.next()?.parent()?;
    for image in images {
        while !image.starts_with(folder) {
            folder = folder.parent()?;
        }
    }
    Some(folder.to_owned())
}

/// The sets of `folder`, in the file's order; none without a file. Says
/// what is wrong with a file that can't be read.
pub fn read(folder: &Path) -> Result<Vec<Set>, String> {
    let mut sets: Vec<Set> = Vec::new();
    for set in sets_in(&open(folder)?, folder)? {
        if !sets.iter().any(|other| other.is(&set)) {
            sets.push(set);
        }
    }
    Ok(sets)
}

/// A change to a folder's sets: a new one, one that takes the place of an
/// old one, or an old one removed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Change {
    pub folder: PathBuf,
    pub old: Option<Set>,
    pub new: Option<Set>,
}

impl Change {
    /// Read the file again, change it and write it, once no other program
    /// is doing so. The file goes with its last set. One that can't be read
    /// is left as it is.
    pub fn write(&self) -> Result<(), String> {
        let path = self.folder.join(FILE_NAME);
        let beside = path.with_extension("toml.new");
        let not_written = |error| format!("{FILE_NAME} can't be written: {error}");
        let file = make_in_turn(&beside, WAIT).map_err(not_written)?;
        let written = self
            .changed()
            .and_then(|text| write(&path, &text, &beside, file).map_err(not_written));
        if written.is_err() {
            fs::remove_file(&beside).ok();
        }
        written
    }

    /// The file's text with the change made. The same images are the same set,
    /// of which only the labels change, and an old one that isn't there any
    /// more is no problem.
    fn changed(&self) -> Result<String, String> {
        let mut document = open(&self.folder)?;
        let sets = sets_in(&document, &self.folder)?;
        let place = |set: &Option<Set>| {
            let set = set.as_ref()?;
            sets.iter().position(|other| other.is(set))
        };
        let (old, there) = (place(&self.old), place(&self.new));
        let Some(tables) = document
            .entry(SET)
            .or_insert(Item::ArrayOfTables(ArrayOfTables::new()))
            .as_array_of_tables_mut()
        else {
            return Err(NOT_TABLES.to_owned());
        };
        // Labels are for a set that is there: one removed meanwhile stays so.
        let relabels = matches!((&self.old, &self.new), (Some(old), Some(new)) if old.is(new));
        match &self.new {
            Some(_) if relabels && there.is_none() => {}
            Some(new) => {
                let at = there.or(old);
                let in_file = at.map(|at| &sets[at]);
                let mut set = there.map_or(new, |at| &sets[at]).clone();
                for image in &mut set.images {
                    image.label = self.label_for(&image.path, new, in_file).to_owned();
                }
                let images = Item::Value(images_to_toml(&set, &self.folder)?);
                match at.and_then(|at| tables.get_mut(at)) {
                    Some(table) => table[IMAGES_KEY] = images,
                    None => {
                        let mut table = Table::new();
                        table[IMAGES_KEY] = images;
                        tables.push(table);
                    }
                }
            }
            None => {
                if let Some(at) = old {
                    tables.remove(at);
                }
            }
        }
        Ok(document.to_string())
    }

    /// The label an image gets: the new one, or where this change leaves it
    /// alone, the one in the file, which an agent may have given meanwhile.
    fn label_for<'a>(&'a self, image: &Path, new: &'a Set, in_file: Option<&'a Set>) -> &'a str {
        let label = |set: Option<&'a Set>| set.and_then(|set| set.label_of(image));
        let given = label(Some(new)).unwrap_or_default();
        let before = label(self.old.as_ref()).unwrap_or_default();
        label(in_file).filter(|_| given == before).unwrap_or(given)
    }
}

const SET: &str = "set";
const IMAGES_KEY: &str = "images";
const NOT_TABLES: &str = "theia-sets.toml: each set starts with [[set]]";

fn open(folder: &Path) -> Result<DocumentMut, String> {
    let text = match fs::read_to_string(folder.join(FILE_NAME)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("{FILE_NAME} can't be read: {error}")),
    };
    text.parse().map_err(|error: toml_edit::TomlError| {
        let before = error.span().and_then(|span| text.get(..span.start));
        let line = before.unwrap_or_default().matches('\n').count() + 1;
        let what = error.message().lines().next().unwrap_or_default();
        format!("{FILE_NAME}, line {line}: {what}")
    })
}

/// The sets as they are in the file, one for each `[[set]]`.
fn sets_in(document: &DocumentMut, folder: &Path) -> Result<Vec<Set>, String> {
    let tables = match document.get(SET) {
        None => return Ok(Vec::new()),
        Some(item) => item.as_array_of_tables().ok_or(NOT_TABLES)?,
    };
    let mut sets = Vec::new();
    for (index, table) in tables.iter().enumerate() {
        let mistake = || {
            let number = index + 1;
            format!("{FILE_NAME}, set {number}: images are written as {{ file = \"name.avif\" }}")
        };
        let mut set = Set { images: Vec::new() };
        let images = table.get(IMAGES_KEY).and_then(Item::as_array);
        for value in images.ok_or_else(mistake)? {
            let image = image_in(value, folder).ok_or_else(mistake)?;
            if !set.has(&image.path) {
                set.images.push(image);
            }
        }
        sets.push(set);
    }
    Ok(sets)
}

fn image_in(value: &Value, folder: &Path) -> Option<Image> {
    let table = value.as_inline_table()?;
    let file = table.get("file")?.as_str()?;
    // Only in the folder: just looking for a file on a server, which one in
    // somebody else's folder may name, sends that server the user's sign-in.
    let inside = |part| matches!(part, Component::Normal(_) | Component::CurDir);
    if !Path::new(file).components().all(inside) {
        return None;
    }
    // Part by part, so the path is as the system writes it.
    let mut path = folder.to_owned();
    path.extend(file.split('/'));
    let label = match table.get("label") {
        Some(label) => label.as_str()?.to_owned(),
        None => String::new(),
    };
    Some(Image { path, label })
}

/// One image on each line.
fn images_to_toml(set: &Set, folder: &Path) -> Result<Value, String> {
    let mut images = Array::new();
    for image in &set.images {
        let inside = image.path.strip_prefix(folder).ok();
        let parts = inside.and_then(|inside| {
            let parts = inside.components().map(|part| match part {
                Component::Normal(name) => name.to_str(),
                _ => None,
            });
            parts.collect::<Option<Vec<_>>>()
        });
        let parts = parts.ok_or_else(|| {
            let (path, folder) = (image.path.display(), folder.display());
            format!("{path} can't be named from {folder}")
        })?;
        let mut table = InlineTable::new();
        table.insert("file", parts.join("/").into());
        if !image.label.is_empty() {
            table.insert("label", image.label.as_str().into());
        }
        let mut value = Value::from(table);
        value.decor_mut().set_prefix("\n  ");
        images.push_formatted(value);
    }
    images.set_trailing("\n");
    images.set_trailing_comma(true);
    Ok(images.into())
}

/// How long a change waits for others, which take a few milliseconds each.
const WAIT: Duration = Duration::from_secs(5);

/// Make the file `beside` the sets' that a change is written to. It is there
/// only while one is made, so changes at the same moment, such as an agent's
/// several commands, take turns and none is lost. One left by a program that
/// stopped half way is for the user to delete: two changes that wait could
/// both take it over, and one would be lost.
fn make_in_turn(beside: &Path, wait: Duration) -> io::Result<File> {
    let taken = |error: &io::Error| error.kind() == io::ErrorKind::AlreadyExists;
    keep_trying(wait, taken, || File::create_new(beside)).map_err(|error| {
        if !taken(&error) {
            return error;
        }
        let name = beside.file_name().unwrap_or_default().display();
        io::Error::other(format!(
            "{name} is in the way. If it stays there, delete it"
        ))
    })
}

/// How long a change waits for a program that is reading the file: on
/// Windows, one such as a script keeps others from replacing it meanwhile.
const READ_WAIT: Duration = Duration::from_secs(1);

/// Try until it works, or until `wait` is over or it fails in a way that
/// doesn't pass.
fn keep_trying<T>(
    wait: Duration,
    passes: impl Fn(&io::Error) -> bool,
    mut attempt: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    let start = Instant::now();
    loop {
        match attempt() {
            Err(error) if passes(&error) && start.elapsed() < wait => {
                thread::sleep(Duration::from_millis(5));
            }
            done => return done,
        }
    }
}

/// Write through the file `beside`, which takes the place of the one before,
/// so nothing reads half of one. It is on the disk by then, so a power cut
/// leaves one or the other. Without text there is no file.
fn write(path: &Path, text: &str, beside: &Path, mut file: File) -> io::Result<()> {
    let passes = |error: &io::Error| error.kind() != io::ErrorKind::NotFound;
    if text.trim().is_empty() {
        return match keep_trying(READ_WAIT, passes, || fs::remove_file(path)) {
            Err(error) if passes(&error) => Err(error),
            _ => fs::remove_file(beside),
        };
    }
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    keep_trying(READ_WAIT, passes, || fs::rename(beside, path))
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use super::*;

    /// A folder of its own for a test, gone at its end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("theia-sets {name} {}", std::process::id()));
            fs::remove_dir_all(&folder).ok();
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn set(&self, images: &[(&str, &str)]) -> Set {
            let image = |(file, label): &(&str, &str)| Image {
                path: self.0.join(file),
                label: (*label).to_owned(),
            };
            Set {
                images: images.iter().map(image).collect(),
            }
        }

        fn change(&self, old: Option<&Set>, new: Option<&Set>) -> Result<(), String> {
            let change = Change {
                folder: self.0.clone(),
                old: old.cloned(),
                new: new.cloned(),
            };
            change.write()
        }

        fn text(&self) -> String {
            fs::read_to_string(self.0.join(FILE_NAME)).unwrap()
        }

        fn write(&self, text: &str) {
            fs::write(self.0.join(FILE_NAME), text).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    /// The file as the design shows it, and read back as it was written.
    #[test]
    fn a_set_is_kept_as_the_design_shows_it() {
        let folder = Folder::new("kept");
        assert_eq!(read(&folder.0), Ok(Vec::new()), "no file, no sets");
        let lake = folder.set(&[
            ("00.07.07.avif", "DLSS 5 on"),
            ("00.07.10.avif", "DLSS 5 off"),
        ]);
        folder.change(None, Some(&lake)).unwrap();
        assert_eq!(
            folder.text(),
            "[[set]]\nimages = [\n  { file = \"00.07.07.avif\", label = \"DLSS 5 on\" },\n  \
             { file = \"00.07.10.avif\", label = \"DLSS 5 off\" },\n]\n"
        );
        // A copy in a folder inside, and a label with quotes.
        let bridge = folder.set(&[
            ("b.jxr", ""),
            ("conversions/b.jpg", "“q95” \"new\" \\ łódź"),
        ]);
        folder.change(None, Some(&bridge)).unwrap();
        assert!(
            folder
                .text()
                .contains("\n\n[[set]]\nimages = [\n  { file = \"b.jxr\" },\n")
        );
        assert!(folder.text().contains("file = \"conversions/b.jpg\""));
        assert_eq!(read(&folder.0), Ok(vec![lake, bridge]));
    }

    /// The same images are the same set, whatever their order and labels.
    #[test]
    fn the_same_images_are_never_two_sets() {
        let folder = Folder::new("same");
        folder
            .change(None, Some(&folder.set(&[("a.png", ""), ("b.png", "")])))
            .unwrap();
        let labeled = folder.set(&[("b.png", "off"), ("a.png", "on")]);
        folder.change(None, Some(&labeled)).unwrap();
        // Added again without labels, it keeps those it has, unless it is
        // the one whose labels were taken out. Its order stays too.
        let plain = folder.set(&[("a.png", ""), ("b.png", "")]);
        folder.change(None, Some(&plain)).unwrap();
        let there = folder.set(&[("a.png", "on"), ("b.png", "off")]);
        assert_eq!(read(&folder.0), Ok(vec![there]));
        folder.change(Some(&labeled), Some(&plain)).unwrap();
        assert_eq!(read(&folder.0), Ok(vec![plain]));

        // Nor when the file has them twice, or a set an image twice.
        let twice = "[[set]]\nimages = [{ file = \"a.png\" }, { file = \"b.png\" }, { file = \"a.png\" }]\n";
        folder.write(&format!("{twice}{twice}"));
        assert_eq!(
            read(&folder.0),
            Ok(vec![folder.set(&[("a.png", ""), ("b.png", "")])])
        );
    }

    /// A change writes only the labels it changes. One that another program
    /// gave since the set was read stays, also when the set gets an image.
    #[test]
    fn a_label_given_meanwhile_stays() {
        let folder = Folder::new("meanwhile");
        let as_read = folder.set(&[("a.png", ""), ("b.png", "off")]);
        let labeled = folder.set(&[("a.png", "on"), ("b.png", "off")]);
        folder.change(None, Some(&labeled)).unwrap();
        let wider = folder.set(&[("a.png", ""), ("b.png", ""), ("c.png", "DLSS 5")]);
        folder.change(Some(&as_read), Some(&wider)).unwrap();
        let kept = folder.set(&[("a.png", "on"), ("b.png", ""), ("c.png", "DLSS 5")]);
        assert_eq!(read(&folder.0), Ok(vec![kept]));
    }

    /// Labels don't bring back a set that was removed meanwhile.
    #[test]
    fn a_removed_set_stays_removed() {
        let folder = Folder::new("removed");
        let set = folder.set(&[("a.png", ""), ("b.png", "")]);
        let labeled = folder.set(&[("a.png", "on"), ("b.png", "")]);
        folder.change(Some(&set), Some(&labeled)).unwrap();
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
    }

    /// A file can't name images elsewhere, such as on a server, and none is
    /// written that does.
    #[test]
    fn images_are_in_the_folder() {
        let folder = Folder::new("inside");
        let read = |file: &str| {
            folder.write(&format!("[[set]]\nimages = [{{ file = '{file}' }}]"));
            read(&folder.0).map(|sets| sets[0].images[0].path.clone())
        };
        for file in ["a.png", "./a.png"] {
            assert_eq!(read(file), Ok(folder.0.join("a.png")));
        }
        assert_eq!(read("sdr/a.png"), Ok(folder.0.join("sdr").join("a.png")));
        for file in ["../a.png", "sdr/../../a.png", "/a.png", "//server/a.png"] {
            assert!(read(file).is_err(), "{file}");
        }
        if cfg!(windows) {
            for file in [r"\\server\share\a.png", r"C:\a.png", "C:a.png", r"..\a.png"] {
                assert!(read(file).is_err(), "{file}");
            }
        }
        folder.write("");
        let outside = folder.set(&[("a.png", ""), ("../b.png", "")]);
        assert!(folder.change(None, Some(&outside)).is_err());
    }

    /// On Windows a program that reads the file, such as a script, keeps
    /// others from replacing or removing it meanwhile. A change waits for it.
    #[cfg(windows)]
    #[test]
    fn a_change_waits_for_a_program_that_reads_the_file() {
        use std::os::windows::fs::OpenOptionsExt;

        /// FILE_SHARE_READ and FILE_SHARE_WRITE, without FILE_SHARE_DELETE.
        const AS_SCRIPTS_DO: u32 = 1 | 2;
        let folder = Folder::new("reading");
        let set = folder.set(&[("a.png", ""), ("b.png", "")]);
        let labeled = folder.set(&[("a.png", "on"), ("b.png", "off")]);
        folder.change(None, Some(&set)).unwrap();
        for new in [Some(&labeled), None] {
            let mut open = File::options();
            open.read(true).share_mode(AS_SCRIPTS_DO);
            let reading = open.open(folder.0.join(FILE_NAME)).unwrap();
            thread::scope(|scope| {
                scope.spawn(move || {
                    thread::sleep(Duration::from_millis(100));
                    drop(reading);
                });
                folder.change(Some(&set), new).unwrap();
            });
            let sets: Vec<Set> = new.into_iter().cloned().collect();
            assert_eq!(read(&folder.0), Ok(sets));
        }
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
    }

    /// A change touches only its own set: comments, other keys and the
    /// other sets stay as they were written.
    #[test]
    fn the_rest_of_the_file_stays() {
        let folder = Folder::new("rest");
        let text = "# Picked on Sunday.\nversion = 1\n\n[[set]] # the lake\nname = \"Lake\"\nimages = \
                    [{ file = \"a.png\" }, { file = \"b.png\" }]\n\n# Odd ones.\n[[set]]\nimages = \
                    [{file=\"c.png\"},{file=\"d.png\"}]\n";
        folder.write(text);
        let lake = folder.set(&[("a.png", ""), ("b.png", "")]);
        let wider = folder.set(&[("a.png", "one"), ("b.png", ""), ("e.png", "")]);
        folder.change(Some(&lake), Some(&wider)).unwrap();
        let changed = folder.text();
        assert!(changed.starts_with(
            "# Picked on Sunday.\nversion = 1\n\n[[set]] # the lake\nname = \"Lake\"\n"
        ));
        assert!(
            changed
                .ends_with("# Odd ones.\n[[set]]\nimages = [{file=\"c.png\"},{file=\"d.png\"}]\n")
        );
        let others = folder.set(&[("c.png", ""), ("d.png", "")]);
        assert_eq!(read(&folder.0), Ok(vec![wider.clone(), others.clone()]));

        // Removing one that is gone changes nothing.
        folder.change(Some(&lake), None).unwrap();
        assert_eq!(folder.text(), changed);
        folder.change(Some(&others), None).unwrap();
        assert_eq!(read(&folder.0), Ok(vec![wider]));
    }

    /// The file goes with its last set, and the folder is as it was.
    #[test]
    fn the_file_goes_with_its_last_set() {
        let folder = Folder::new("last");
        let set = folder.set(&[("a.png", ""), ("b.png", "")]);
        folder.change(None, Some(&set)).unwrap();
        folder.change(Some(&set), None).unwrap();
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
        folder.change(Some(&set), None).unwrap();
    }

    /// Changes made at the same moment, such as by an agent's several
    /// commands, are all kept, while Theia reads the file.
    #[test]
    fn changes_at_once_are_all_kept() {
        let folder = &Folder::new("at once");
        let writers = 8;
        let start = &Barrier::new(writers + 1);
        thread::scope(|scope| {
            let writing: Vec<_> = (0..writers)
                .map(|writer| {
                    scope.spawn(move || {
                        start.wait();
                        for number in 0..5 {
                            let image = |side| format!("{writer} {number}{side}.png");
                            let set = folder.set(&[(&image("a"), "on"), (&image("b"), "off")]);
                            folder.change(None, Some(&set)).unwrap();
                        }
                    })
                })
                .collect();
            start.wait();
            while writing.iter().any(|thread| !thread.is_finished()) {
                read(&folder.0).unwrap();
            }
        });
        assert_eq!(read(&folder.0).unwrap().len(), writers * 5);
        let files = fs::read_dir(&folder.0).unwrap().count();
        assert_eq!(files, 1, "nothing beside it");
    }

    /// What a program that stopped half way left beside the file is named,
    /// not taken for a change to wait for without end.
    #[test]
    fn a_file_left_beside_it_is_named() {
        let folder = Folder::new("left");
        let beside = folder.0.join("theia-sets.toml.new");
        fs::write(&beside, "[[set]]\nimag").unwrap();
        let error = make_in_turn(&beside, Duration::ZERO).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("theia-sets.toml.new is in the way")
        );
    }

    /// A file with a mistake says where it is, and is never written over.
    #[test]
    fn a_broken_file_is_left_alone() {
        let folder = Folder::new("broken");
        let set = folder.set(&[("a.png", ""), ("b.png", "")]);
        for (text, says) in [
            ("[[set]]\nimages = [\n  { file = \"a.png\" }\n", "line 3"),
            ("[[set]]\nimages = [\"a.png\"]\n", "set 1"),
            (
                "[[set]]\nimages = [{ file = \"a.png\", label = 1 }]\n",
                "set 1",
            ),
            ("[[set]]\n", "set 1"),
            ("[set]\n", "[[set]]"),
        ] {
            folder.write(text);
            let read = read(&folder.0).unwrap_err();
            assert!(
                read.starts_with(FILE_NAME) && read.contains(says),
                "{text}: {read}"
            );
            assert_eq!(folder.change(None, Some(&set)), Err(read));
            assert_eq!(folder.text(), text);
        }
        assert_eq!(
            fs::read_dir(&folder.0).unwrap().count(),
            1,
            "nothing beside it"
        );
    }

    #[test]
    fn a_set_is_kept_where_all_its_images_are() {
        let root = if cfg!(windows) { "D:\\" } else { "/" };
        let of = |files: &[&str]| {
            let files: Vec<PathBuf> = files
                .iter()
                .map(|file| Path::new(root).join(file))
                .collect();
            folder_of(files.iter().map(PathBuf::as_path))
        };
        let folder = |path: &str| Some(Path::new(root).join(path));
        assert_eq!(of(&["shots/a.jxr", "shots/b.jxr"]), folder("shots"));
        assert_eq!(of(&["shots/a.jxr", "shots/sdr/a.jpg"]), folder("shots"));
        assert_eq!(of(&["shots/sdr/a.jpg", "shots/a.jxr"]), folder("shots"));
        assert_eq!(of(&["shots/a.jxr", "shots 2/a.jxr"]), folder(""));
        assert_eq!(folder_of([]), None);
        if cfg!(windows) {
            let drives = ["C:\\shots\\a.jxr", "D:\\shots\\a.jxr"];
            assert_eq!(folder_of(drives.map(Path::new)), None);
        }
    }
}
