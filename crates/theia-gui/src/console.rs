//! On Windows theia.exe is a windowed program (see the top of main.rs), so
//! Explorer, its menus and shortcuts start it without a console window. A
//! windowed program has no console of its own, so started from a terminal
//! it borrows that one: its log, `--help` and `--version` still show there.
//! The terminal doesn't wait for it, so the prompt comes back at once.

/// Sends what Theia prints to the terminal it was started from, if there is
/// one. Call it before anything prints. Output sent to a file or a pipe
/// keeps going there.
#[cfg(windows)]
pub fn attach() {
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, SetConsoleCtrlHandler,
    };
    // SAFETY: plain calls; the handler is a function that lives as long as
    // the program.
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        SetConsoleCtrlHandler(Some(ignore_interrupts), 1);
    }
}

#[cfg(not(windows))]
pub fn attach() {}

/// The prompt comes back while Theia runs, so Ctrl+C typed there is meant
/// for the shell and must not close Theia. A handler, rather than turning
/// Ctrl+C off, isn't passed on to the tools Theia starts.
#[cfg(windows)]
unsafe extern "system" fn ignore_interrupts(event: u32) -> windows_sys::core::BOOL {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};
    (event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT).into()
}
