//! Theia's plugins: Python scripts that come with Theia, such as one that
//! asks for hdrshot's SDR white in a terminal. They are built into Theia
//! and written to `plugins` in the config folder at start, where a tool's
//! command finds them as `${plugins}` (tools.rs). They run with uv
//! (`uv run --script`), which reads the packages each one needs from the
//! top of the script, so Theia doesn't set up Python for them.
//!
//! A file that differs from Theia's own is written over, so the plugins
//! follow Theia's version; each says so at its top. A file Theia doesn't
//! know, such as the user's own plugin next to them, is left alone.

use std::path::{Path, PathBuf};

/// Each plugin file: its path in the plugins folder, with `/`, and what
/// it holds.
pub const FILES: &[(&str, &str)] = &[
    (
        "hdrshot_ultra_hdr.py",
        include_str!("../plugins/hdrshot_ultra_hdr.py"),
    ),
    (
        "theia_plugin/__init__.py",
        include_str!("../plugins/theia_plugin/__init__.py"),
    ),
    (
        "theia_plugin/programs.py",
        include_str!("../plugins/theia_plugin/programs.py"),
    ),
    (
        "theia_plugin/prompt.py",
        include_str!("../plugins/theia_plugin/prompt.py"),
    ),
    (
        "theia_plugin/result.py",
        include_str!("../plugins/theia_plugin/result.py"),
    ),
    (
        "theia_plugin/settings.py",
        include_str!("../plugins/theia_plugin/settings.py"),
    ),
    (
        "theia_plugin/terminal.py",
        include_str!("../plugins/theia_plugin/terminal.py"),
    ),
];

/// `plugins` in the config folder.
pub fn folder() -> Option<PathBuf> {
    crate::dirs::config_dir().map(|dir| dir.join("plugins"))
}

/// Write each plugin file into `folder` that isn't there or differs.
/// Returns how many were written. A file that can't be written is logged
/// and the rest still go.
pub fn install(folder: &Path) -> usize {
    let mut written = 0;
    for (name, text) in FILES {
        let path = folder.join(name);
        if std::fs::read(&path).is_ok_and(|bytes| bytes == text.as_bytes()) {
            continue;
        }
        match write(&path, text) {
            Ok(()) => written += 1,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "could not write a plugin");
            }
        }
    }
    if written > 0 {
        tracing::info!(folder = %folder.display(), written, "wrote Theia's plugins");
    }
    written
}

/// Write `text` at `path` through a file next to it, so a plugin starting
/// meanwhile never reads half a file.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `.py` files under `folder`, as paths with `/` from `root`.
    fn scripts(root: &Path, folder: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name != "__pycache__") {
                    scripts(root, &path, found);
                }
            } else if path.extension().is_some_and(|ext| ext == "py") {
                let relative = path.strip_prefix(root).unwrap();
                found.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }

    #[test]
    fn every_plugin_file_is_built_in() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("plugins");
        let mut found = Vec::new();
        scripts(&root, &root, &mut found);
        found.sort();
        let mut listed: Vec<String> = FILES.iter().map(|(name, _)| (*name).to_owned()).collect();
        listed.sort();
        assert_eq!(found, listed, "a plugin file is missing from FILES");
    }

    #[test]
    fn install_writes_what_differs_and_leaves_other_files() {
        let folder = std::env::temp_dir().join(format!("theia plugins {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(install(&folder), FILES.len(), "all, folders and all");
        for (name, text) in FILES {
            assert_eq!(std::fs::read_to_string(folder.join(name)).unwrap(), *text);
        }
        assert_eq!(install(&folder), 0, "nothing when they match");

        // An edited plugin goes back to Theia's; the user's own stays.
        let edited = folder.join(FILES[0].0);
        std::fs::write(&edited, "# edited\n").unwrap();
        let own = folder.join("my_plugin.py");
        std::fs::write(&own, "# mine\n").unwrap();
        assert_eq!(install(&folder), 1);
        assert_eq!(std::fs::read_to_string(&edited).unwrap(), FILES[0].1);
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "# mine\n");
        let leftovers: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .filter_map(|entry| {
                let name = entry.unwrap().file_name();
                name.to_string_lossy().ends_with(".new").then_some(name)
            })
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
