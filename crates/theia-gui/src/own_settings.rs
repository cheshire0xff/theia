//! Theia's own settings (since 2027-01-02), in `settings.toml` in the
//! config folder. So far one: `thumbnail_limit`, the disk space the
//! thumbnails may take, in GB.
//!
//! The file is made when a setting is first changed. People edit it too, so
//! only the changed value is written and the rest stays as it was. A
//! mistake in it is shown in Settings, and until it is fixed no limit is
//! known, so no thumbnail is deleted.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tracing::warn;

use crate::remembered::{modified, replace_file};
use crate::tools::line_of;

pub const FILE_NAME: &str = "settings.toml";
const THUMBNAIL_LIMIT: &str = "thumbnail_limit";
/// The limit without the file, in GB.
pub const DEFAULT_LIMIT: u64 = 1;

const HEADER: &str = "\
# Theia's own settings. Theia reads this file again when you save it.

# The disk space thumbnails may take, in GB: a whole number from 1 up.
";

/// The thumbnails' limit in GB, or what is wrong in the file.
pub type Limit = Result<u64, String>;

#[derive(Clone, Debug)]
pub struct OwnSettings {
    path: Option<PathBuf>,
    stamp: Option<SystemTime>,
    pub thumbnail_limit: Limit,
}

impl Default for OwnSettings {
    fn default() -> Self {
        Self {
            path: None,
            stamp: None,
            thumbnail_limit: Ok(DEFAULT_LIMIT),
        }
    }
}

impl OwnSettings {
    /// Read the file at `path`; without one, every setting is as Theia
    /// starts out.
    pub fn load(path: PathBuf) -> Self {
        let stamp = modified(&path);
        let thumbnail_limit = match std::fs::read_to_string(&path) {
            Ok(text) => parse(&text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(DEFAULT_LIMIT),
            Err(error) => Err(format!("{FILE_NAME} can't be read: {error}.")),
        };
        if let Err(problem) = &thumbnail_limit {
            warn!(path = %path.display(), %problem, "a mistake in the settings");
        }
        Self {
            path: Some(path),
            stamp,
            thumbnail_limit,
        }
    }

    /// Whether the file changed on disk since it was read.
    pub fn changed(&self) -> bool {
        self.path
            .as_deref()
            .is_some_and(|path| modified(path) != self.stamp)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The limit in bytes, for the trim. None is known while the file has a
    /// mistake, and then nothing is over it.
    pub fn thumbnail_bytes(&self) -> u64 {
        self.thumbnail_limit
            .as_ref()
            .map_or(u64::MAX, |gb| gb.saturating_mul(1 << 30))
    }

    /// Set the limit and write it. A failure is logged, and the limit
    /// stays until Theia closes.
    pub fn set_thumbnail_limit(&mut self, gb: u64) {
        self.thumbnail_limit = Ok(gb);
        let Some(path) = &self.path else {
            return;
        };
        // As it is now: it may have been edited since it was read.
        let old = std::fs::read_to_string(path).unwrap_or_default();
        let new = with_limit(&old, gb).unwrap_or_else(|| {
            // Too broken to change one value in it. What it said is kept
            // beside it.
            if let Err(error) = std::fs::copy(path, path.with_extension("toml.old"))
                && error.kind() != std::io::ErrorKind::NotFound
            {
                warn!(path = %path.display(), %error, "could not keep the old settings");
            }
            format!("{HEADER}{THUMBNAIL_LIMIT} = {gb}\n")
        });
        match replace_file(path, &new) {
            Ok(()) => self.stamp = modified(path),
            Err(error) => {
                warn!(path = %path.display(), %error, "could not write the settings");
            }
        }
    }
}

fn parse(text: &str) -> Limit {
    let document = toml_edit::Document::parse(text).map_err(|error| {
        let line = error.span().map_or(1, |span| line_of(text, span.start));
        // The parser's message can take several lines.
        let message = error.message().lines().collect::<Vec<_>>().join(", ");
        format!("{FILE_NAME}, line {line}: {message}.")
    })?;
    let Some(item) = document.get(THUMBNAIL_LIMIT) else {
        return Ok(DEFAULT_LIMIT);
    };
    item.as_integer()
        .and_then(|gb| u64::try_from(gb).ok())
        .filter(|gb| *gb >= 1)
        .ok_or_else(|| {
            let line = item.span().map_or(1, |span| line_of(text, span.start));
            format!(
                "{FILE_NAME}, line {line}: {THUMBNAIL_LIMIT} has to be a whole number from 1 up."
            )
        })
}

/// `text` with the limit set to `gb` and the rest as it was; None when the
/// text is empty or that can't be done.
fn with_limit(text: &str, gb: u64) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    let document = toml_edit::Document::parse(text).ok()?;
    let new = match document.get(THUMBNAIL_LIMIT) {
        Some(item) => {
            let span = item.as_value()?.span()?;
            format!("{}{gb}{}", text.get(..span.start)?, text.get(span.end..)?)
        }
        // First, as a key after a [section] would belong to it.
        None => format!("{THUMBNAIL_LIMIT} = {gb}\n{text}"),
    };
    (parse(&new) == Ok(gb)).then_some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("theia settings {name} {}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn file(&self) -> PathBuf {
            self.0.join(FILE_NAME)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Without the file the limit is 1 GB, and reading makes no file. One
    /// chosen is written, and read at the next start.
    #[test]
    fn the_limit_is_1_gb_until_one_is_chosen() {
        let folder = Folder::new("chosen");
        let mut settings = OwnSettings::load(folder.file());
        assert_eq!(settings.thumbnail_limit, Ok(1));
        assert_eq!(settings.thumbnail_bytes(), 1 << 30);
        assert!(!folder.file().exists());

        settings.set_thumbnail_limit(10);
        assert!(!settings.changed(), "its own write is no change");
        let again = OwnSettings::load(folder.file());
        assert_eq!(again.thumbnail_limit, Ok(10));
        assert_eq!(again.thumbnail_bytes(), 10 << 30);
        assert!(!folder.0.join("settings.toml.old").exists());
    }

    #[test]
    fn choosing_a_limit_keeps_the_rest_of_the_file() {
        let folder = Folder::new("rest");
        let write_and_choose = |text: &str| {
            std::fs::write(folder.file(), text).unwrap();
            OwnSettings::load(folder.file()).set_thumbnail_limit(20);
            std::fs::read_to_string(folder.file()).unwrap()
        };
        assert_eq!(
            write_and_choose("# Mine\nthumbnail_limit = 50 # plenty\nother = 'x'\n"),
            "# Mine\nthumbnail_limit = 20 # plenty\nother = 'x'\n"
        );
        // A wrong value is mended in its place.
        assert_eq!(
            write_and_choose("# Mine\nthumbnail_limit = \"lots\"\n"),
            "# Mine\nthumbnail_limit = 20\n"
        );
        assert_eq!(
            write_and_choose("[later]\nx = 1\n"),
            "thumbnail_limit = 20\n[later]\nx = 1\n"
        );
        assert!(!folder.0.join("settings.toml.old").exists());
        // One too broken for that starts over, and is kept beside it.
        let broken = "thumbnail_limit = = 5\n";
        assert_eq!(
            write_and_choose(broken),
            format!("{HEADER}thumbnail_limit = 20\n")
        );
        assert_eq!(
            std::fs::read_to_string(folder.0.join("settings.toml.old")).unwrap(),
            broken
        );
    }

    /// A mistake names its line, and leaves no limit to delete by.
    #[test]
    fn a_mistake_deletes_nothing() {
        let folder = Folder::new("mistake");
        for value in ["0", "-5", "1.5", "\"10\"", "true"] {
            std::fs::write(
                folder.file(),
                format!("# Mine\nthumbnail_limit = {value}\n"),
            )
            .unwrap();
            let settings = OwnSettings::load(folder.file());
            assert_eq!(
                settings.thumbnail_limit,
                Err(
                    "settings.toml, line 2: thumbnail_limit has to be a whole number from 1 up."
                        .to_owned()
                ),
                "{value}"
            );
            assert_eq!(settings.thumbnail_bytes(), u64::MAX);
        }
        std::fs::write(folder.file(), "\n\nthumbnail_limit = = 5\n").unwrap();
        let settings = OwnSettings::load(folder.file());
        let problem = settings.thumbnail_limit.clone().unwrap_err();
        assert!(problem.starts_with("settings.toml, line 3: "), "{problem}");
        assert_eq!(settings.thumbnail_bytes(), u64::MAX);
        // A huge one is a limit too.
        std::fs::write(folder.file(), format!("thumbnail_limit = {}", i64::MAX)).unwrap();
        let huge = OwnSettings::load(folder.file());
        assert_eq!(huge.thumbnail_bytes(), u64::MAX);
    }
}
