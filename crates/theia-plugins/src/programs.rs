//! Finding the programs tools run, such as hdrshot-cli, and `theia-cli`
//! for Copy command.

use std::path::{Path, PathBuf};

/// A program by its full path, or a name found on PATH. On Windows a name
/// without an extension also tries PATHEXT's, as `hdrshot-cli` finds
/// `hdrshot-cli.exe`.
pub fn find(program: &str) -> Option<PathBuf> {
    let path = Path::new(program);
    if path.components().count() > 1 || path.is_absolute() {
        return with_extensions(path).find(|path| is_program(path));
    }
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .filter(|dir| !dir.as_os_str().is_empty())
        .flat_map(|dir| with_extensions(&dir.join(program)).collect::<Vec<_>>())
        .find(|path| is_program(path))
}

/// The path, and on Windows the path with each of PATHEXT's extensions
/// when it has none of its own.
fn with_extensions(path: &Path) -> impl Iterator<Item = PathBuf> {
    let mut candidates = vec![path.to_owned()];
    if cfg!(windows) && path.extension().is_none() {
        let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        for extension in extensions.split(';').filter(|ext| !ext.is_empty()) {
            let mut with = path.as_os_str().to_owned();
            with.push(extension.to_ascii_lowercase());
            candidates.push(PathBuf::from(with));
        }
        // Without an extension Windows can't run it.
        candidates.remove(0);
    }
    candidates.into_iter()
}

fn is_program(path: &Path) -> bool {
    // Not followed: Windows' app aliases, such as the Store's python.exe,
    // are links that can't be read but run.
    let Ok(metadata) = path.symlink_metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = std::fs::metadata(path).unwrap_or(metadata);
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        !metadata.is_dir()
    }
}
