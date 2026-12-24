//! `theia-cli sets`: a folder's sets, the images that Compare goes through
//! together (FR-6.5), for an agent or a script to keep and to list.

use std::path::{Component, Path, PathBuf};

use clap::Subcommand;
use theia_plugins::batch::is_image;
use theia_sets::{Change, FILE_NAME, IMAGES, Image, Set};

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Keep images as a set of the folder that holds them all. Images that
    /// are a set already keep their order and get the labels given.
    Add {
        /// Two to eight images, in the order Compare shows them.
        #[arg(required = true)]
        images: Vec<PathBuf>,
        /// What an image is, such as "DLSS 5 on", shown in place of its file
        /// name. One for each image, in the same order, or none. An empty
        /// one, "", changes nothing.
        #[arg(long = "label")]
        labels: Vec<String>,
    },
    /// Print a folder's sets: each image and its label.
    List {
        #[arg(default_value = ".")]
        folder: PathBuf,
    },
    /// Remove the set of these images. The images stay.
    Remove {
        #[arg(required = true)]
        images: Vec<PathBuf>,
    },
}

pub const AFTER_HELP: &str = "\
A set is two to eight images to compare, such as one view with a setting
on and off. Compare goes through a folder's sets with the Up and Down
keys. They are kept in theia-sets.toml in that folder; the images are
never moved or changed. Theia shows a new set within two seconds, also
while it is open.";

/// Carry out a command, giving what to print.
pub fn run(command: Command) -> Result<String, String> {
    match command {
        Command::Add { images, labels } => add(&images, labels),
        Command::List { folder } => list(&folder),
        Command::Remove { images } => remove(&images),
    }
}

fn add(images: &[PathBuf], labels: Vec<String>) -> Result<String, String> {
    if !labels.is_empty() && labels.len() != images.len() {
        let (images, labels) = (images.len(), labels.len());
        return Err(format!(
            "Give a --label for each image, or none: there are {images} images and {labels} labels"
        ));
    }
    let set = set_of(images, labels)?;
    for Image { path, .. } in &set.images {
        if !path.is_file() {
            return Err(format!("{} isn't there", path.display()));
        }
        if !is_image(path) {
            return Err(format!("{} isn't an image Theia opens", path.display()));
        }
    }
    let folder = folder_of(&set)?;
    change(&folder, None, Some(set))?;
    summary(&folder)
}

fn remove(images: &[PathBuf]) -> Result<String, String> {
    let set = set_of(images, Vec::new())?;
    let folder = folder_of(&set)?;
    if !theia_sets::read(&folder)?
        .iter()
        .any(|other| other.is(&set))
    {
        return Err(format!("These images aren't a set of {}", folder.display()));
    }
    change(&folder, Some(set), None)?;
    summary(&folder)
}

fn change(folder: &Path, old: Option<Set>, new: Option<Set>) -> Result<(), String> {
    let folder = folder.to_owned();
    Change { folder, old, new }.write()
}

fn summary(folder: &Path) -> Result<String, String> {
    Ok(match theia_sets::read(folder)?.len() {
        0 => format!("No sets in {}", folder.display()),
        1 => format!("1 set in {}", folder.join(FILE_NAME).display()),
        count => format!("{count} sets in {}", folder.join(FILE_NAME).display()),
    })
}

fn list(folder: &Path) -> Result<String, String> {
    let folder = absolute(folder)?;
    if !folder.is_dir() {
        return Err(format!("{} isn't a folder", folder.display()));
    }
    let mut text = String::new();
    for set in theia_sets::read(&folder)? {
        for Image { path, label } in &set.images {
            let name = path.strip_prefix(&folder).unwrap_or(path);
            text.push_str(&name.to_string_lossy());
            if !label.is_empty() {
                text.push_str(&format!(": {label}"));
            }
            if !path.is_file() {
                text.push_str(" (missing)");
            }
            text.push('\n');
        }
        text.push('\n');
    }
    Ok(text + &summary(&folder)?)
}

fn set_of(images: &[PathBuf], labels: Vec<String>) -> Result<Set, String> {
    if !IMAGES.contains(&images.len()) {
        let (least, most) = (IMAGES.start(), IMAGES.end());
        let count = images.len();
        return Err(format!("A set has {least} to {most} images, not {count}"));
    }
    let labels = labels.into_iter().chain(std::iter::repeat(String::new()));
    let mut set = Set { images: Vec::new() };
    for (image, label) in images.iter().zip(labels) {
        let path = absolute(image)?;
        if set.has(&path) {
            return Err(format!("{} is given twice", image.display()));
        }
        set.images.push(Image { path, label });
    }
    Ok(set)
}

fn folder_of(set: &Set) -> Result<PathBuf, String> {
    let images = set.images.iter().map(|image| image.path.as_path());
    theia_sets::folder_of(images)
        .ok_or_else(|| "These images are on different drives, so no folder holds them all".into())
}

/// `path` from the root on, without `..`, which would hide that two images
/// are in one folder.
fn absolute(path: &Path) -> Result<PathBuf, String> {
    let path = std::path::absolute(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut whole = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            whole.pop();
        } else {
            whole.push(part);
        }
    }
    Ok(whole)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn given(folder: &Path, names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(|name| folder.join(name)).collect()
    }

    fn labels(labels: &[&str]) -> Vec<String> {
        labels.iter().map(|label| (*label).to_owned()).collect()
    }

    /// An agent's use: sets added, labeled later, listed and removed, with
    /// nothing else in the folder touched.
    #[test]
    fn sets_are_added_listed_and_removed() {
        let folder = std::env::temp_dir().join(format!("theia-cli sets {}", std::process::id()));
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(folder.join("sdr")).unwrap();
        for name in ["on.avif", "off.avif", "c.png", "sdr/c.jpg", "notes.txt"] {
            fs::write(folder.join(name), "").unwrap();
        }
        let file = folder.join(FILE_NAME).display().to_string();
        let add = |names: &[&str], says: &[&str]| add(&given(&folder, names), labels(says));

        assert_eq!(
            add(&["on.avif", "off.avif"], &[]),
            Ok(format!("1 set in {file}"))
        );
        // The folder that holds both, by way of "..".
        assert_eq!(
            add(&["sdr/../c.png", "sdr/c.jpg"], &[]),
            Ok(format!("2 sets in {file}"))
        );
        add(&["on.avif", "off.avif"], &["DLSS 5 on", "DLSS 5 off"]).unwrap();
        // Found again, without labels: those there stay.
        add(&["off.avif", "on.avif"], &[]).unwrap();
        fs::remove_file(folder.join("c.png")).unwrap();
        assert_eq!(
            list(&folder).unwrap().replace('\\', "/"),
            format!(
                "on.avif: DLSS 5 on\noff.avif: DLSS 5 off\n\nc.png (missing)\nsdr/c.jpg\n\n\
                 2 sets in {file}"
            )
            .replace('\\', "/")
        );

        for (names, says, why) in [
            (vec!["on.avif"], vec![], "2 to 8"),
            (vec!["on.avif", "./on.avif"], vec![], "twice"),
            (vec!["on.avif", "gone.avif"], vec![], "isn't there"),
            (vec!["on.avif", "notes.txt"], vec![], "isn't an image"),
            (vec!["on.avif", "off.avif"], vec!["one"], "for each image"),
        ] {
            let error = add(&names, &says).unwrap_err();
            assert!(error.contains(why), "{error}");
        }

        let remove = |names: &[&str]| remove(&given(&folder, names));
        assert!(remove(&["on.avif", "sdr/c.jpg"]).is_err(), "not a set");
        assert_eq!(
            remove(&["c.png", "sdr/c.jpg"]),
            Ok(format!("1 set in {file}"))
        );
        remove(&["on.avif", "off.avif"]).unwrap();
        assert!(list(&folder).unwrap().starts_with("No sets in"));
        assert!(folder.join("on.avif").is_file() && !folder.join(FILE_NAME).exists());
        assert!(list(&folder.join("gone")).is_err(), "not a folder");
        fs::remove_dir_all(&folder).ok();
    }
}
