//! What the plugins' dialogs remember (step 10b), in `plugins.toml` in the
//! config folder: a section per plugin, such as `[sdr-jpeg]` with the
//! values last chosen, and `["tool Upscale"]` for a tool of tools.toml
//! that asks for settings. Since 2026-12-22 a section also says where the
//! plugin writes, as `write-to = 'temp'` for the temporary folder.
//! Sections Theia no longer reads, such as `[hdrshot]` with hdrshot's path
//! from before step 10c, stay as they are.
//!
//! The Python plugins of step 8d wrote the same file, the same way, so
//! the values chosen in them carried over: the whole file is written again
//! on every save, with plain values only, and comments in it are lost.
//! Only the dialogs read it; batches in `theia-cli` start from the
//! defaults.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use theia_plugins::Values;
use tracing::warn;

pub const FILE_NAME: &str = "plugins.toml";

const HEADER: &str = "\
# The choices Theia's plugins remember, one section per plugin or tool.
# Theia writes this file again when a choice changes, so comments added
# here are lost. Delete a section to start that plugin over.
";

/// A value as the file holds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Number(i64),
    Decimal(f64),
    Bool(bool),
}

/// The file as last read: its sections in order, each with its values in
/// order.
#[derive(Clone, Debug, Default)]
pub struct Remembered {
    path: Option<PathBuf>,
    sections: Vec<Section>,
    stamp: Option<SystemTime>,
}

/// A section's name, and its values in order.
type Section = (String, Vec<(String, Value)>);

/// The section of a tool's settings.
pub fn tool_section(name: &str) -> String {
    format!("tool {name}")
}

impl Remembered {
    /// Read the file at `path`; one that isn't there, or doesn't parse,
    /// remembers nothing.
    pub fn load(path: PathBuf) -> Self {
        let stamp = modified(&path);
        let sections = match std::fs::read_to_string(&path) {
            Ok(text) => parse(&text).unwrap_or_else(|error| {
                warn!(path = %path.display(), %error, "can't read the plugins' file: starting over");
                Vec::new()
            }),
            Err(_) => Vec::new(),
        };
        Self {
            path: Some(path),
            sections,
            stamp,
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

    fn section(&self, section: &str) -> Option<&[(String, Value)]> {
        self.sections
            .iter()
            .find(|(name, _)| name == section)
            .map(|(_, values)| values.as_slice())
    }

    /// A whole number saved in `section`.
    pub fn number(&self, section: &str, key: &str) -> Option<i64> {
        self.section(section)?
            .iter()
            .find_map(|(name, value)| match value {
                Value::Number(number) if name == key => Some(*number),
                _ => None,
            })
    }

    /// A text saved in `section`.
    pub fn text(&self, section: &str, key: &str) -> Option<&str> {
        self.section(section)?
            .iter()
            .find_map(|(name, value)| match value {
                Value::Text(text) if name == key => Some(text.as_str()),
                _ => None,
            })
    }

    /// Put `values` and the `texts` into `section`, keeping its other
    /// values and the other sections, and write the file once.
    pub fn save(&mut self, section: &str, values: &Values, texts: &[(&str, &str)]) {
        for (key, value) in values {
            self.set(section, key, Value::Number(*value));
        }
        for (key, text) in texts {
            self.set(section, key, Value::Text((*text).to_owned()));
        }
        self.write();
    }

    fn set(&mut self, section: &str, key: &str, value: Value) {
        let index = match self.sections.iter().position(|(name, _)| name == section) {
            Some(index) => index,
            None => {
                self.sections.push((section.to_owned(), Vec::new()));
                self.sections.len() - 1
            }
        };
        let values = &mut self.sections[index].1;
        match values.iter_mut().find(|(name, _)| name == key) {
            Some((_, old)) => *old = value,
            None => values.push((key.to_owned(), value)),
        }
    }

    /// Write the whole file through one beside it, so nothing reads half a
    /// file. A failure is logged: the values are still remembered until
    /// Theia closes.
    fn write(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        match replace_file(path, &to_text(&self.sections)) {
            Ok(()) => self.stamp = modified(path),
            Err(error) => {
                warn!(path = %path.display(), %error, "could not write the plugins' file");
            }
        }
    }
}

/// Write `text` to `path` through a file beside it, making the folder if
/// needed.
pub fn replace_file(path: &Path, text: &str) -> std::io::Result<()> {
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    let new = PathBuf::from(new);
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&new, text))
        .and_then(|()| std::fs::rename(&new, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written
}

pub fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// The sections of `text`, with their plain values; tables inside a
/// section and lists are left out, as the Python plugins left them out.
fn parse(text: &str) -> Result<Vec<Section>, String> {
    let document = toml_edit::Document::parse(text).map_err(|error| error.to_string())?;
    let mut sections = Vec::new();
    for (name, item) in document.as_table().iter() {
        let Some(table) = item.as_table_like() else {
            continue;
        };
        let values = table
            .iter()
            .filter_map(|(key, item)| {
                let value = match item.as_value()? {
                    toml_edit::Value::String(text) => Value::Text(text.value().clone()),
                    toml_edit::Value::Integer(number) => Value::Number(*number.value()),
                    toml_edit::Value::Float(decimal) => Value::Decimal(*decimal.value()),
                    toml_edit::Value::Boolean(bool) => Value::Bool(*bool.value()),
                    _ => return None,
                };
                Some((key.to_owned(), value))
            })
            .collect();
        sections.push((name.to_owned(), values));
    }
    Ok(sections)
}

/// The file's text, as the Python plugins wrote it.
fn to_text(sections: &[Section]) -> String {
    let mut text = HEADER.to_owned();
    for (section, values) in sections {
        text.push_str(&format!("\n[{}]\n", key(section)));
        for (name, value) in values {
            text.push_str(&format!("{} = {}\n", key(name), value_text(value)));
        }
    }
    text
}

fn key(key: &str) -> String {
    let bare = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if bare { key.to_owned() } else { basic(key) }
}

fn value_text(value: &Value) -> String {
    match value {
        Value::Bool(bool) => bool.to_string(),
        Value::Number(number) => number.to_string(),
        // Always with a point, so it reads back as a decimal.
        Value::Decimal(decimal) => format!("{decimal:?}"),
        // '...' keeps a Windows path readable: TOML reads it as written.
        Value::Text(text) if !text.contains(['\'', '\n', '\r', '\t']) => format!("'{text}'"),
        Value::Text(text) => basic(text),
    }
}

fn basic(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t");
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file as the Python plugins wrote it reads, and is written back
    /// as they would: sections and values in order, new ones at the end,
    /// and those Theia no longer reads, such as hdrshot's path, kept.
    #[test]
    fn reads_and_writes_what_the_python_plugins_wrote() {
        let folder = std::env::temp_dir().join(format!("theia remembered {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(FILE_NAME);
        let python = "\
# The choices Theia's plugins remember, one section per plugin or program.

[hdrshot]
path = 'C:\\Tools\\hdrshot-cli.exe'
old = \"C:\\\\It's\\\\hdrshot-cli.exe\"

[sdr-jpeg]
sdr_white = 250
peak_cap = 800
quality = 95
look = 'old'
fade = 0.5
";
        std::fs::write(&path, python).unwrap();
        let mut remembered = Remembered::load(path.clone());
        assert_eq!(remembered.number("sdr-jpeg", "sdr_white"), Some(250));
        assert_eq!(remembered.number("sdr-jpeg", "look"), None);
        assert!(!remembered.changed());

        remembered.save("sdr-jpeg", &Values::from([("quality".to_owned(), 90)]), &[]);
        remembered.save(
            &tool_section("Upscale 2×"),
            &Values::from([("scale".to_owned(), 3)]),
            &[],
        );
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            format!(
                "{HEADER}\n[hdrshot]\npath = 'C:\\Tools\\hdrshot-cli.exe'\n\
                 old = \"C:\\\\It's\\\\hdrshot-cli.exe\"\n\n\
                 [sdr-jpeg]\nsdr_white = 250\npeak_cap = 800\nquality = 90\nlook = 'old'\nfade = 0.5\n\n\
                 [\"tool Upscale 2×\"]\nscale = 3\n"
            )
        );
        assert!(!remembered.changed(), "its own write is no change");
        let again = Remembered::load(path.clone());
        assert_eq!(again.number("tool Upscale 2×", "scale"), Some(3));

        // A broken file remembers nothing, and the next save mends it.
        std::fs::write(&path, "[sdr-jpeg\n").unwrap();
        let mut broken = Remembered::load(path.clone());
        assert_eq!(broken.number("sdr-jpeg", "quality"), None);
        broken.save("sdr-jpeg", &Values::from([("quality".to_owned(), 80)]), &[]);
        assert_eq!(
            Remembered::load(path.clone()).number("sdr-jpeg", "quality"),
            Some(80)
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn where_a_plugin_writes_is_kept_beside_its_settings() {
        let folder = std::env::temp_dir().join(format!("theia write-to {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(FILE_NAME);
        let mut remembered = Remembered::load(path.clone());
        remembered.save(
            "sdr-jpeg",
            &Values::from([("quality".to_owned(), 90)]),
            &[("write-to", "temp")],
        );
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.ends_with("[sdr-jpeg]\nquality = 90\nwrite-to = 'temp'\n"),
            "{text}"
        );
        let again = Remembered::load(path.clone());
        assert_eq!(again.text("sdr-jpeg", "write-to"), Some("temp"));
        assert_eq!(again.number("sdr-jpeg", "quality"), Some(90));
        // Each kind is read only as itself.
        assert_eq!(again.number("sdr-jpeg", "write-to"), None);
        assert_eq!(again.text("sdr-jpeg", "quality"), None);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
