//! Show files in the file manager, selected: Explorer on Windows, with
//! every file of a folder selected in one window; elsewhere the folder
//! opened, which is as far as a portable call goes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tracing::warn;

/// Show `paths`, files or folders, each selected in its folder. Runs on
/// its own thread: opening Explorer can take a moment.
pub fn show_in_file_manager(paths: Vec<PathBuf>) {
    let spawned = std::thread::Builder::new()
        .name("theia-reveal".to_owned())
        .spawn(move || {
            for (folder, items) in by_folder(&paths) {
                if let Err(error) = reveal(&folder, &items) {
                    warn!(folder = %folder.display(), %error, "could not show in the file manager");
                }
            }
        });
    if let Err(error) = spawned {
        warn!(%error, "the reveal thread did not start");
    }
}

/// The paths grouped by the folder they are in.
fn by_folder(paths: &[PathBuf]) -> BTreeMap<PathBuf, Vec<PathBuf>> {
    let mut folders: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for path in paths {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.clone());
        let Some(parent) = path.parent() else {
            continue;
        };
        folders.entry(parent.to_owned()).or_default().push(path);
    }
    folders
}

#[cfg(windows)]
fn reveal(folder: &Path, items: &[PathBuf]) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows_sys::Win32::UI::Shell::{
        ILCreateFromPathW, ILFindLastID, ILFree, SHOpenFolderAndSelectItems,
    };

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    /// An item ID list, freed when dropped.
    struct Pidl(*mut ITEMIDLIST);
    impl Drop for Pidl {
        fn drop(&mut self) {
            // SAFETY: made by ILCreateFromPathW and freed once.
            unsafe { ILFree(self.0) };
        }
    }
    fn pidl(path: &Path) -> std::io::Result<Pidl> {
        let path = wide(path);
        // SAFETY: a NUL-terminated wide string that outlives the call.
        let pidl = unsafe { ILCreateFromPathW(path.as_ptr()) };
        if pidl.is_null() {
            Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "the shell doesn't know this path",
            ))
        } else {
            Ok(Pidl(pidl))
        }
    }

    // SAFETY: this thread's own apartment, ended below when it began here.
    let initialized = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let result = (|| {
        let folder_pidl = pidl(folder)?;
        let item_pidls: Vec<Pidl> = items.iter().filter_map(|item| pidl(item).ok()).collect();
        // Each item relative to the folder: the last ID of its full list.
        let children: Vec<*const ITEMIDLIST> = item_pidls
            .iter()
            // SAFETY: a valid ID list, alive while `item_pidls` is.
            .map(|item| unsafe { ILFindLastID(item.0) }.cast_const())
            .collect();
        // SAFETY: valid ID lists; the array has `children.len()` entries.
        let status = unsafe {
            SHOpenFolderAndSelectItems(folder_pidl.0, children.len() as u32, children.as_ptr(), 0)
        };
        if status < 0 {
            Err(std::io::Error::other(format!(
                "SHOpenFolderAndSelectItems failed: {status:#010x}"
            )))
        } else {
            Ok(())
        }
    })();
    if initialized >= 0 {
        // SAFETY: balances the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    result
}

#[cfg(target_os = "macos")]
fn reveal(_folder: &Path, items: &[PathBuf]) -> std::io::Result<()> {
    std::process::Command::new("open")
        .arg("-R")
        .args(items)
        .spawn()
        .map(drop)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn reveal(folder: &Path, _items: &[PathBuf]) -> std::io::Result<()> {
    std::process::Command::new("xdg-open")
        .arg(folder)
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_grouped_by_folder() {
        let root = std::env::temp_dir();
        let paths = [
            root.join("a").join("1.png"),
            root.join("b").join("2.png"),
            root.join("a").join("3.png"),
            root.join("a"),
        ];
        let folders = by_folder(&paths);
        assert_eq!(folders.len(), 3);
        assert_eq!(folders[&root.join("a")].len(), 2);
        assert_eq!(folders[&root], [root.join("a")]);
    }
}
