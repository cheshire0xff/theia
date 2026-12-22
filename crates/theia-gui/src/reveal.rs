//! Show files in the file manager, selected: Explorer on Windows, with
//! every file of a folder selected in one window; elsewhere the folder
//! opened, which is as far as a portable call goes. Also open a file in
//! the app the system opens it with, as Edit tools file does, and open a
//! folder itself, as About's Open folder does.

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

/// Open `path` in the app the system opens it with, such as the tools
/// file in a text editor. Runs on its own thread, like
/// [`show_in_file_manager`].
pub fn open_in_default_app(path: PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("theia-open".to_owned())
        .spawn(move || {
            if let Err(error) = open_with_system(&path) {
                warn!(path = %path.display(), %error, "could not open in the default app");
            }
        });
    if let Err(error) = spawned {
        warn!(%error, "the open thread did not start");
    }
}

/// Open `folder` in the file manager, or the nearest folder above it that
/// exists: one not made yet, such as the thumbnails' before the first,
/// would not open. Runs on its own thread, like [`show_in_file_manager`].
pub fn open_folder(folder: PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("theia-open".to_owned())
        .spawn(move || {
            let Some(existing) = folder.ancestors().find(|path| path.is_dir()) else {
                warn!(folder = %folder.display(), "no folder of this path exists");
                return;
            };
            if let Err(error) = open_folder_with_system(existing) {
                warn!(folder = %existing.display(), %error, "could not open the folder");
            }
        });
    if let Err(error) = spawned {
        warn!(%error, "the open thread did not start");
    }
}

/// Windows: the shell's open verb, which opens a folder in Explorer.
#[cfg(windows)]
fn open_folder_with_system(folder: &Path) -> std::io::Result<()> {
    shell_open(folder)
}

/// Elsewhere a folder opens as a file does: the desktop's file manager
/// (Dolphin on KDE) is the app for folders.
#[cfg(not(windows))]
fn open_folder_with_system(folder: &Path) -> std::io::Result<()> {
    open_with_system(folder)
}

/// Windows: the shell's open verb. A file type without an app, such as
/// `.toml` on a fresh system, opens in Notepad instead.
#[cfg(windows)]
fn open_with_system(path: &Path) -> std::io::Result<()> {
    if shell_open(path).is_ok() {
        return Ok(());
    }
    std::process::Command::new("notepad.exe")
        .arg(path)
        .spawn()
        .map(drop)
}

/// The shell's open verb on `path`, a file or a folder.
#[cfg(windows)]
fn shell_open(path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let file: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let verb: Vec<u16> = "open".encode_utf16().chain([0]).collect();
    // ShellExecute may hand the file to a shell extension, which needs COM
    // on the calling thread, as Microsoft's documentation of it says.
    // SAFETY: this thread's own apartment, ended below when it began here.
    let initialized = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    // SAFETY: NUL-terminated wide strings that outlive the call; null
    // stands for no window, parameters or folder.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if initialized >= 0 {
        // SAFETY: balances the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    // Above 32 means it opened.
    if result as usize > 32 {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "ShellExecute failed: {}",
            result as usize
        )))
    }
}

#[cfg(target_os = "macos")]
fn open_with_system(path: &Path) -> std::io::Result<()> {
    std::process::Command::new("open")
        .arg(path)
        .spawn()
        .map(drop)
}

/// Linux: xdg-open, which asks the desktop (KDE opens text in Kate or
/// KWrite).
#[cfg(not(any(windows, target_os = "macos")))]
fn open_with_system(path: &Path) -> std::io::Result<()> {
    let status = std::process::Command::new("xdg-open").arg(path).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "xdg-open ended with {status}"
        )))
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
