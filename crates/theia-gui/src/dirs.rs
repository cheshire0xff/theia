//! Where Theia keeps its files: the library's folder list in the platform's
//! config directory, thumbnails in its cache directory.

use std::path::PathBuf;

/// `%APPDATA%\Theia` on Windows; `$XDG_CONFIG_HOME/theia` or
/// `~/.config/theia` elsewhere.
pub fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("APPDATA").map(|dir| dir.join("Theia"))
    } else {
        env_dir("XDG_CONFIG_HOME")
            .or_else(|| env_dir("HOME").map(|home| home.join(".config")))
            .map(|dir| dir.join("theia"))
    }
}

/// `%LOCALAPPDATA%\Theia` on Windows; `$XDG_CACHE_HOME/theia` or
/// `~/.cache/theia` elsewhere.
pub fn cache_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("LOCALAPPDATA").map(|dir| dir.join("Theia"))
    } else {
        env_dir("XDG_CACHE_HOME")
            .or_else(|| env_dir("HOME").map(|home| home.join(".cache")))
            .map(|dir| dir.join("theia"))
    }
}

/// An absolute directory from an environment variable.
fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
}
