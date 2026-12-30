//! The images of a folder, in the order the viewer steps through them.

use std::cmp::Ordering;
use std::io;
use std::path::{Component, Path, PathBuf};

/// The extensions the decoders read.
pub use theia_codecs::EXTENSIONS;
use theia_codecs::SourceFormat;

pub fn is_supported(path: &Path) -> bool {
    has_extension(path, EXTENSIONS)
}

/// Whether a file is a JPEG XR, as HDR captures of games are.
pub fn is_jpeg_xr(path: &Path) -> bool {
    has_extension(path, &["jxr", "wdp", "hdp"])
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extensions
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// A folder's supported images, not its subfolders', in name order.
pub fn list_images(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut images = std::fs::read_dir(folder)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_supported(path))
        .collect::<Vec<_>>();
    images.sort_by(|a, b| natural_order(&file_name(a), &file_name(b)));
    Ok(images)
}

/// A path in the home folder with "~" for it, on Linux, as Dolphin and
/// the shell write it: for the library's tiles and About's folders.
pub fn home_as_tilde(place: &str) -> String {
    if cfg!(unix)
        && let Some(home) = std::env::var_os("HOME")
    {
        let home = home.to_string_lossy();
        let home = home.trim_end_matches('/');
        if !home.is_empty() {
            if place == home {
                return "~".to_owned();
            }
            if let Some(rest) = place.strip_prefix(home)
                && rest.starts_with('/')
            {
                return format!("~{rest}");
            }
        }
    }
    place.to_owned()
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// The format a file's extension says.
pub fn format_of(path: &Path) -> Option<SourceFormat> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "jxr" | "wdp" | "hdp" => Some(SourceFormat::JpegXr),
        "avif" => Some(SourceFormat::Avif),
        "png" => Some(SourceFormat::Png),
        "jpg" | "jpeg" => Some(SourceFormat::Jpeg),
        "webp" => Some(SourceFormat::WebP),
        _ => None,
    }
}

/// [`format_of`] by name, JPEG XR, AVIF, PNG, JPEG or WebP, or else the
/// extension itself.
pub fn format_label(path: &Path) -> String {
    match format_of(path) {
        Some(format) => format.label().to_owned(),
        None => path
            .extension()
            .map(|extension| extension.to_string_lossy().to_uppercase())
            .unwrap_or_default(),
    }
}

/// What tells a file or folder apart from others in `paths` with the same
/// name: the nearest folder up its path whose name differs from theirs,
/// "D:" for D:\Videos\NVIDIA beside E:\Old PC\Videos\NVIDIA. None when no
/// other has its name. Names are compared as the system does: with case
/// ignored on Windows, and exactly on Linux.
pub fn told_apart(paths: &[PathBuf], path: &Path) -> Option<String> {
    let name = file_name(path);
    let others: Vec<Vec<String>> = paths
        .iter()
        .filter(|other| other.as_path() != path && same_name(&file_name(other), &name))
        .map(|other| path_parts(other))
        .collect();
    if others.is_empty() {
        return None;
    }
    let own = path_parts(path);
    for back in 2..=own.len() {
        let part = &own[own.len() - back];
        let differs = others
            .iter()
            .all(|other| other.len() < back || !same_name(&other[other.len() - back], part));
        if differs {
            return Some(part.clone());
        }
    }
    // The same path written another way, such as in other case: the whole
    // folder says where it is.
    Some(
        path.parent()
            .map(|parent| parent.display().to_string())
            .unwrap_or_default(),
    )
}

/// A path's parts: its drive or share, such as "D:", then each folder.
fn path_parts(path: &Path) -> Vec<String> {
    path.components()
        .filter(|part| *part != Component::RootDir)
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect()
}

/// Names as the system compares them: Windows ignores case, Linux doesn't.
fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

/// Name order as File Explorer shows it: case ignored, and runs of digits
/// compared as numbers, so `shot 9` comes before `shot 10`. Comparison sets
/// such as `01a`, `01b` and `02a` stay together.
pub fn natural_order(a: &str, b: &str) -> Ordering {
    let mut left = a.chars().peekable();
    let mut right = b.chars().peekable();
    loop {
        match (left.peek().copied(), right.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let number = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut digits = String::new();
                    while let Some(&c) = chars.peek().filter(|c| c.is_ascii_digit()) {
                        digits.push(c);
                        chars.next();
                    }
                    digits
                };
                let (x, y) = (number(&mut left), number(&mut right));
                let (x_trimmed, y_trimmed) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                let order = x_trimmed
                    .len()
                    .cmp(&y_trimmed.len())
                    .then_with(|| x_trimmed.cmp(y_trimmed))
                    .then_with(|| x.len().cmp(&y.len()));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                let order = x.to_lowercase().cmp(y.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                left.next();
                right.next();
            }
        }
    }
}

/// Make `link` a link to the file `to`, for tests. False on Windows for a
/// user who may not make links.
#[cfg(test)]
pub fn link_file(to: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(to, link).is_ok();
    #[cfg(not(windows))]
    let linked = {
        std::os::unix::fs::symlink(to, link).expect("the link was made");
        true
    };
    linked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_extensions_ignore_case() {
        assert!(is_supported(Path::new("shot.PNG")));
        assert!(is_supported(Path::new("shot.jpeg")));
        assert!(is_supported(Path::new("shot.avif")));
        assert!(is_supported(Path::new("capture.JXR")));
        assert!(!is_supported(Path::new("shot.txt")));
        assert!(!is_supported(Path::new("avif")));
        assert!(is_jpeg_xr(Path::new("capture.JXR")));
        assert!(!is_jpeg_xr(Path::new("capture.avif")));
    }

    #[test]
    fn formats_come_from_extensions() {
        assert_eq!(format_label(Path::new("a.JXR")), "JPEG XR");
        assert_eq!(format_label(Path::new("a.jpeg")), "JPEG");
        assert_eq!(format_label(Path::new("a.avif")), "AVIF");
        assert_eq!(format_label(Path::new("a.jfif")), "JFIF");
        for extension in EXTENSIONS {
            let path = Path::new("a").with_extension(extension);
            assert!(format_of(&path).is_some(), "{extension}");
        }
    }

    #[test]
    fn names_sort_naturally() {
        let mut names = vec![
            "shot 10.png",
            "Shot 9.png",
            "02a.avif",
            "01b.png",
            "01a.jxr",
            "01c.jpg",
            "shot 9.jpg",
        ];
        names.sort_by(|a, b| natural_order(a, b));
        assert_eq!(
            names,
            [
                "01a.jxr",
                "01b.png",
                "01c.jpg",
                "02a.avif",
                "shot 9.jpg",
                "Shot 9.png",
                "shot 10.png"
            ]
        );
    }

    #[test]
    fn lists_only_supported_files_in_the_folder() {
        let folder = std::env::temp_dir().join(format!("theia-folder-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("inner")).unwrap();
        for name in ["b10.png", "b9.avif", "notes.txt", "inner/c.png"] {
            std::fs::write(folder.join(name), b"").unwrap();
        }
        let listed = list_images(&folder);
        std::fs::remove_dir_all(&folder).ok();
        let names = listed
            .unwrap()
            .iter()
            .map(|path| file_name(path))
            .collect::<Vec<_>>();
        assert_eq!(names, ["b9.avif", "b10.png"]);
    }
}
