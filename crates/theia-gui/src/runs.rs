//! Running tools (step 8) on worker threads, several at once. A run reads
//! what the tool prints, line by line, and ends Done when the tool exits
//! with 0 and its output was written. A terminal opened by the command
//! passes on its own exit code, not the script's (`cmd /c start /wait`
//! returned 0 for a script that exited with 3), so the output decides:
//! exit 0 without writing it says so.
//!
//! Detached tools start and are left alone: no waiting, no output read.

use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tracing::{info, warn};

use crate::tools::Prepared;

/// How often a run checks whether its tool has ended, and wakes the window
/// for new lines.
const POLL: Duration = Duration::from_millis(100);
/// What a run keeps of all the tool printed, for Copy output.
const PRINTED_LIMIT: usize = 256 << 10;
/// The error output's last lines, shown when a tool fails.
const ERROR_LINES: usize = 40;
/// How long Stop waits after asking before it ends the tool outright
/// (Linux; Windows ends it at once).
#[cfg(unix)]
const STOP_GRACE: Duration = Duration::from_secs(2);
/// How long a run waits, once its tool has ended, for the last of its
/// output. A program the tool started may keep the pipes open.
const DRAIN: Duration = Duration::from_secs(2);

/// How a run ended.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// Exit code 0, with the output written, or no output to look for.
    Done,
    /// Exit code 0, but the output isn't there, or is as an earlier run
    /// left it: a script that was cancelled or skipped it, or an output
    /// path that doesn't match what it wrote.
    NotWritten,
    /// A code other than 0; `None` when a signal ended it.
    Failed(Option<i32>),
    Stopped,
    /// It didn't start: refused, or the program couldn't be run.
    NotStarted(String),
}

/// What the views show of a run.
#[derive(Clone, Debug, PartialEq)]
pub struct RunView {
    pub id: u64,
    pub name: String,
    pub input: PathBuf,
    pub output: Option<PathBuf>,
    /// How long it has run, or ran.
    pub elapsed: Duration,
    /// The last line printed, on either stream.
    pub last_line: String,
    /// The end of the error output, or of all output when there was none
    /// on the error stream.
    pub errors: String,
    pub printed_any: bool,
    pub end: Option<End>,
}

#[derive(Default)]
struct Shared {
    last_line: String,
    printed: String,
    errors: VecDeque<String>,
    /// The end of what was printed to standard output, for a tool that
    /// prints its errors there.
    output_tail: VecDeque<String>,
    end: Option<End>,
    took: Option<Duration>,
    stop: bool,
    /// New lines since the window was last woken.
    dirty: bool,
    /// The streams still being read.
    reading: usize,
}

struct Run {
    id: u64,
    name: String,
    input: PathBuf,
    output: Option<PathBuf>,
    started: Instant,
    shared: Arc<Mutex<Shared>>,
    /// Whether [`Runs::take_written`] gave its output yet.
    told: bool,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The runs started, newest last, until each is dismissed.
pub struct Runs {
    runs: Vec<Run>,
    next_id: u64,
    wake: Wake,
}

impl Runs {
    /// `wake` asks for a frame, from any thread.
    pub fn new(wake: Wake) -> Self {
        Self {
            runs: Vec::new(),
            next_id: 1,
            wake,
        }
    }

    /// Start a prepared tool. A detached one is started and forgotten
    /// unless it can't start; others get a run, which the notice follows.
    pub fn start(&mut self, prepared: Prepared) {
        if prepared.detached {
            if let Err(error) = start_detached(&prepared) {
                self.not_started(&prepared.name, &prepared.input, error);
            }
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let shared = Arc::new(Mutex::new(Shared::default()));
        let run = Run {
            id,
            name: prepared.name.clone(),
            input: prepared.input.clone(),
            output: prepared.output.clone(),
            started: Instant::now(),
            shared: Arc::clone(&shared),
            told: false,
        };
        if let Err(error) = start_run(&prepared, run.started, shared, Arc::clone(&self.wake)) {
            let mut state = lock(&run.shared);
            state.end = Some(End::NotStarted(error));
            state.took = Some(Duration::ZERO);
        }
        self.runs.push(run);
    }

    /// A run that never started, such as a tool with a problem or an output
    /// that is the image itself: its notice says why.
    pub fn not_started(&mut self, name: &str, input: &Path, why: String) {
        let id = self.next_id;
        self.next_id += 1;
        let shared = Shared {
            end: Some(End::NotStarted(why)),
            took: Some(Duration::ZERO),
            ..Shared::default()
        };
        self.runs.push(Run {
            id,
            name: name.to_owned(),
            input: input.to_owned(),
            output: None,
            started: Instant::now(),
            shared: Arc::new(Mutex::new(shared)),
            told: true,
        });
    }

    /// Stop a run: its tool, and what the tool started, end.
    pub fn stop(&mut self, id: u64) {
        if let Some(run) = self.runs.iter().find(|run| run.id == id) {
            lock(&run.shared).stop = true;
        }
    }

    /// Take a run's notice away. A run still going is stopped first.
    pub fn dismiss(&mut self, id: u64) {
        self.stop(id);
        self.runs.retain(|run| run.id != id);
    }

    /// All the run's tool printed, both streams as they came.
    pub fn printed(&self, id: u64) -> Option<String> {
        let run = self.runs.iter().find(|run| run.id == id)?;
        Some(lock(&run.shared).printed.clone())
    }

    /// The outputs of runs that ended Done since last asked, each once, so
    /// the app reads them again rather than show what it read before.
    pub fn take_written(&mut self) -> Vec<PathBuf> {
        let mut written = Vec::new();
        for run in &mut self.runs {
            if run.told {
                continue;
            }
            let end = lock(&run.shared).end.clone();
            if end.is_some() {
                run.told = true;
            }
            if end == Some(End::Done)
                && let Some(output) = &run.output
            {
                written.push(output.clone());
            }
        }
        written
    }

    /// The run's image and output.
    pub fn paths(&self, id: u64) -> Option<(PathBuf, Option<PathBuf>)> {
        let run = self.runs.iter().find(|run| run.id == id)?;
        Some((run.input.clone(), run.output.clone()))
    }

    pub fn views(&self) -> Vec<RunView> {
        self.runs
            .iter()
            .map(|run| {
                let state = lock(&run.shared);
                let errors = if state.errors.is_empty() {
                    &state.output_tail
                } else {
                    &state.errors
                };
                RunView {
                    id: run.id,
                    name: run.name.clone(),
                    input: run.input.clone(),
                    output: run.output.clone(),
                    elapsed: state.took.unwrap_or_else(|| run.started.elapsed()),
                    last_line: state.last_line.clone(),
                    errors: errors.iter().cloned().collect::<Vec<_>>().join("\n"),
                    printed_any: !state.printed.is_empty(),
                    end: state.end.clone(),
                }
            })
            .collect()
    }

    pub fn any_running(&self) -> bool {
        self.runs.iter().any(|run| lock(&run.shared).end.is_none())
    }
}

impl Runs {
    /// Wait until every run has ended, reading what each prints, as Theia
    /// does once its window has closed: closing Theia leaves running tools
    /// to finish their work.
    pub fn wait_for_all(&self) {
        let going = self
            .runs
            .iter()
            .filter(|run| lock(&run.shared).end.is_none())
            .count();
        if going == 0 {
            return;
        }
        info!(going, "the window closed: waiting for tools still running");
        while self.any_running() {
            std::thread::sleep(POLL);
        }
        info!("the tools have ended");
    }
}

/// The command for a prepared tool, with the environment every tool gets.
fn command(prepared: &Prepared) -> Command {
    let mut command = Command::new(&prepared.program);
    command.args(&prepared.args);
    // A script's lines arrive as it prints them, in UTF-8.
    command.env("PYTHONUNBUFFERED", "1");
    command.env("PYTHONIOENCODING", "utf-8");
    // Relative paths in a command mean the image's folder.
    if let Some(folder) = prepared.input.parent().filter(|folder| folder.is_dir()) {
        command.current_dir(folder);
    }
    command
}

fn start_detached(prepared: &Prepared) -> Result<(), String> {
    let mut command = command(prepared);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // A console program gets a console window of its own rather than
        // sharing Theia's, but its input and output stay the empty ones
        // set above, so the window shows nothing and input ends at once. A
        // tool that needs a terminal opens one in its command. An app with
        // its own window is not affected.
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        command.creation_flags(CREATE_NEW_CONSOLE);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its own session: closing the terminal Theia was started from
        // doesn't close it.
        // SAFETY: setsid is async-signal-safe, which is all a child may call
        // between fork and exec.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    let mut child = command
        .spawn()
        .map_err(|error| start_error(prepared, &error))?;
    info!(tool = %prepared.name, program = %prepared.program.display(), "started, detached");
    // Waited for only so it doesn't linger as a zombie on Linux.
    let name = prepared.name.clone();
    let reaped = std::thread::Builder::new()
        .name("theia-detached".to_owned())
        .spawn(move || match child.wait() {
            Ok(status) => info!(tool = %name, %status, "detached tool ended"),
            Err(error) => warn!(tool = %name, %error, "detached tool lost"),
        });
    if let Err(error) = reaped {
        warn!(%error, "the thread for a detached tool did not start");
    }
    Ok(())
}

fn start_error(prepared: &Prepared, error: &std::io::Error) -> String {
    format!("Couldn't start {}: {error}", prepared.program.display())
}

fn start_run(
    prepared: &Prepared,
    started: Instant,
    shared: Arc<Mutex<Shared>>,
    wake: Wake,
) -> Result<(), String> {
    if let Some(folder) = prepared.output.as_deref().and_then(Path::parent)
        && let Err(error) = std::fs::create_dir_all(folder)
    {
        return Err(format!(
            "Couldn't make the output's folder, {}: {error}",
            folder.display()
        ));
    }
    // An output an earlier run left must change to count as written.
    let before = prepared.output.as_deref().and_then(Stamp::of);
    let mut command = command(prepared);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window for console programs: Theia reads what they
        // print. A terminal the command opens still shows.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its own process group, so Stop ends what it started too.
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|error| start_error(prepared, &error))?;
    info!(tool = %prepared.name, program = %prepared.program.display(), args = ?prepared.args, "started");
    let tree = Tree::of(&child);
    let streams = [
        child
            .stdout
            .take()
            .map(|out| Box::new(out) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|err| Box::new(err) as Box<dyn Read + Send>),
    ];
    lock(&shared).reading = streams.iter().flatten().count();
    for (stream, is_error) in streams.into_iter().zip([false, true]) {
        let Some(stream) = stream else { continue };
        let shared = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("theia-tool-read".to_owned())
            .spawn(move || read_lines(stream, &shared, is_error))
            .map_err(|error| format!("Couldn't start reading its output: {error}"))?;
    }
    let output = prepared.output.clone();
    let name = prepared.name.clone();
    std::thread::Builder::new()
        .name("theia-tool-wait".to_owned())
        .spawn(move || {
            let output = output.as_deref().map(|output| (output, before));
            let end = wait(&mut child, &tree, &shared, &wake, output);
            info!(tool = %name, ?end, "ended");
            let mut state = lock(&shared);
            state.end = Some(end);
            state.took = Some(started.elapsed());
            drop(state);
            wake();
        })
        .map_err(|error| format!("Couldn't start waiting for it: {error}"))?;
    Ok(())
}

/// Wait for the tool to end, stopping it when asked, and wake the window
/// while it prints.
fn wait(
    child: &mut Child,
    tree: &Tree,
    shared: &Mutex<Shared>,
    wake: &Wake,
    output: Option<(&Path, Option<Stamp>)>,
) -> End {
    let mut stopped_at: Option<Instant> = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(error) => {
                warn!(%error, "could not wait for a tool");
                break None;
            }
        }
        let (stop, dirty) = {
            let mut state = lock(shared);
            (state.stop, std::mem::take(&mut state.dirty))
        };
        if stop {
            match stopped_at {
                None => {
                    tree.stop(child);
                    stopped_at = Some(Instant::now());
                }
                #[cfg(unix)]
                Some(at) if at.elapsed() > STOP_GRACE => {
                    let _ = child.kill();
                    tree.kill();
                }
                Some(_) => {}
            }
        }
        if dirty {
            wake();
        }
        std::thread::sleep(POLL);
    };
    // On Linux the tool can end of SIGTERM while a program it started
    // ignores it and goes on writing the output.
    #[cfg(unix)]
    if let Some(at) = stopped_at {
        tree.finish_stop(at);
    }
    // The last lines, while the pipes are still open.
    let drained = Instant::now();
    while lock(shared).reading > 0 && drained.elapsed() < DRAIN {
        std::thread::sleep(Duration::from_millis(20));
    }
    if stopped_at.is_some() {
        return End::Stopped;
    }
    match status.and_then(|status| status.code()) {
        Some(0) => match output {
            Some((output, before)) => match Stamp::of(output) {
                Some(after) if Some(after) != before => End::Done,
                _ => End::NotWritten,
            },
            None => End::Done,
        },
        code => End::Failed(code),
    }
}

/// What tells an output written again from one an earlier run left: its
/// size, its modified time, and the time its entry last changed. A program
/// can set the modified time back, as hdrshot gives its file the input's,
/// but every write moves the change time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<std::time::SystemTime>,
    changed: Option<i64>,
}

impl Stamp {
    /// The file's stamp, or `None` when there is no file.
    fn of(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        metadata.is_file().then(|| Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
            changed: changed(path, &metadata),
        })
    }
}

/// Linux: the inode's change time, in nanoseconds.
#[cfg(unix)]
fn changed(_path: &Path, metadata: &std::fs::Metadata) -> Option<i64> {
    use std::os::unix::fs::MetadataExt;
    Some(metadata.ctime() * 1_000_000_000 + metadata.ctime_nsec())
}

/// Windows: the change time NTFS keeps, which std doesn't read yet. FAT
/// drives have none; there size and modified time decide.
#[cfg(windows)]
fn changed(path: &Path, _metadata: &std::fs::Metadata) -> Option<i64> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FILE_READ_ATTRIBUTES, FileBasicInfo, GetFileInformationByHandleEx,
    };

    // Only its attributes: no sharing trouble with a program reading it.
    let file = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .open(path)
        .ok()?;
    // SAFETY: plain integers, for which all zeroes is a valid value.
    let mut info: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: an open handle, and a buffer of the size given.
    let read = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            (&raw mut info).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    (read != 0 && info.ChangeTime != 0).then_some(info.ChangeTime)
}

#[cfg(not(any(unix, windows)))]
fn changed(_path: &Path, _metadata: &std::fs::Metadata) -> Option<i64> {
    None
}

/// Read a stream line by line: `\n` or `\r` ends a line, as progress bars
/// redraw theirs with `\r`.
fn read_lines(mut stream: Box<dyn Read + Send>, shared: &Mutex<Shared>, is_error: bool) {
    let mut buffer = [0u8; 8192];
    let mut line = Vec::new();
    loop {
        let read = match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        let mut state = lock(shared);
        append_printed(
            &mut state.printed,
            &String::from_utf8_lossy(&buffer[..read]),
        );
        for byte in &buffer[..read] {
            if *byte == b'\n' || *byte == b'\r' {
                finish_line(&mut state, &mut line, is_error);
            } else {
                line.push(*byte);
            }
        }
        state.dirty = true;
    }
    let mut state = lock(shared);
    finish_line(&mut state, &mut line, is_error);
    state.reading = state.reading.saturating_sub(1);
    state.dirty = true;
}

fn finish_line(state: &mut Shared, line: &mut Vec<u8>, is_error: bool) {
    let text = strip_escapes(&String::from_utf8_lossy(line));
    line.clear();
    let text = text.trim_end();
    if text.trim().is_empty() {
        return;
    }
    state.last_line = text.trim().to_owned();
    let tail = if is_error {
        &mut state.errors
    } else {
        &mut state.output_tail
    };
    tail.push_back(text.to_owned());
    while tail.len() > ERROR_LINES {
        tail.pop_front();
    }
}

fn append_printed(printed: &mut String, text: &str) {
    printed.push_str(text);
    if printed.len() > PRINTED_LIMIT {
        let mut cut = printed.len() - PRINTED_LIMIT;
        while !printed.is_char_boundary(cut) {
            cut += 1;
        }
        printed.drain(..cut);
    }
}

/// A line without terminal escape codes, such as colors and the cursor
/// moves of progress bars.
fn strip_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        if chars.peek() == Some(&'[') {
            chars.next();
            // Up to the final letter of the sequence.
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        }
    }
    out
}

/// The tool's process and what it starts, to stop together: a job object
/// on Windows, a process group elsewhere.
struct Tree {
    #[cfg(windows)]
    job: Option<job::Job>,
    #[cfg(unix)]
    group: i32,
}

impl Tree {
    fn of(child: &Child) -> Self {
        #[cfg(windows)]
        {
            Self {
                job: job::Job::for_child(child),
            }
        }
        #[cfg(unix)]
        {
            Self {
                group: child.id() as i32,
            }
        }
        #[cfg(not(any(windows, unix)))]
        {
            let _ = child;
            Self {}
        }
    }

    /// Ask the tree to end: at once on Windows; on Linux, SIGTERM first.
    fn stop(&self, child: &mut Child) {
        #[cfg(windows)]
        {
            match &self.job {
                Some(job) => job.kill(),
                None => {
                    let _ = child.kill();
                }
            }
        }
        #[cfg(unix)]
        {
            let _ = child;
            // SAFETY: a plain system call; a negative pid names the group.
            unsafe { libc::kill(-self.group, libc::SIGTERM) };
        }
        #[cfg(not(any(windows, unix)))]
        {
            let _ = child.kill();
        }
    }

    #[cfg(unix)]
    fn kill(&self) {
        // SAFETY: a plain system call; a negative pid names the group.
        unsafe { libc::kill(-self.group, libc::SIGKILL) };
    }

    /// Once the stopped tool has ended: give the rest of its group what is
    /// left of the grace, then end what still runs.
    #[cfg(unix)]
    fn finish_stop(&self, stopped_at: Instant) {
        while self.alive() && stopped_at.elapsed() < STOP_GRACE {
            std::thread::sleep(POLL);
        }
        if self.alive() {
            self.kill();
        }
    }

    /// Whether anything in the group still runs.
    #[cfg(unix)]
    fn alive(&self) -> bool {
        // SAFETY: a plain system call; signal 0 only checks.
        unsafe { libc::kill(-self.group, 0) == 0 }
    }
}

#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject,
    };

    /// A job object holding a tool and what it starts.
    pub struct Job(HANDLE);

    // SAFETY: a kernel handle, usable from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn for_child(child: &Child) -> Option<Self> {
            // SAFETY: no attributes and no name: an unnamed job.
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return None;
            }
            let job = Self(handle);
            // SAFETY: both handles are valid while this runs.
            let assigned =
                unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) };
            (assigned != 0).then_some(job)
        }

        pub fn kill(&self) {
            // SAFETY: a valid job handle.
            unsafe { TerminateJobObject(self.0, 1) };
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: made by CreateJobObjectW and closed once. The processes
            // in the job keep running.
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    #[test]
    fn escapes_and_carriage_returns_leave_the_text() {
        assert_eq!(
            strip_escapes("\u{1b}[32m 50%\u{1b}[0m done\u{1b}[2K"),
            " 50% done"
        );
        let mut state = Shared::default();
        let mut line = b"tile 3 of 40".to_vec();
        finish_line(&mut state, &mut line, false);
        assert_eq!(state.last_line, "tile 3 of 40");
        finish_line(&mut state, &mut b"   ".to_vec(), true);
        assert_eq!(state.last_line, "tile 3 of 40", "blank lines are skipped");
        assert!(state.errors.is_empty());
    }

    #[test]
    fn printed_keeps_its_end() {
        let mut printed = String::new();
        for _ in 0..PRINTED_LIMIT / 4 + 10 {
            append_printed(&mut printed, "ab€\n");
        }
        assert!(printed.len() <= PRINTED_LIMIT);
        assert!(printed.ends_with("ab€\n"));
    }

    /// A helper program in the system's own shell, which every test machine
    /// has: `script` runs as `cmd /c` on Windows and `sh -c` elsewhere.
    fn prepared(script: &str, output: Option<PathBuf>) -> Prepared {
        let (program, flag) = if cfg!(windows) {
            ("cmd", "/c")
        } else {
            ("sh", "-c")
        };
        Prepared {
            name: "Helper".to_owned(),
            program: crate::tools::find_program(program).unwrap(),
            args: vec![OsString::from(flag), OsString::from(script)],
            input: std::env::temp_dir().join("theia-tests-input.png"),
            output,
            detached: false,
        }
    }

    fn run_to_end(runs: &mut Runs, prepared: Prepared) -> RunView {
        runs.start(prepared);
        let id = runs.views().last().unwrap().id;
        let started = Instant::now();
        loop {
            let view = runs.views().into_iter().find(|view| view.id == id).unwrap();
            if view.end.is_some() {
                return view;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "it ended");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn runs() -> Runs {
        Runs::new(Arc::new(|| {}))
    }

    #[test]
    fn a_tool_that_writes_its_output_is_done() {
        let folder = std::env::temp_dir().join(format!("theia-runs-{}", std::process::id()));
        let output = folder.join("made").join("out.txt");
        let _ = std::fs::remove_dir_all(&folder);
        let script = if cfg!(windows) {
            // cmd can't take quotes inside its one argument; the temporary
            // folder's path has no spaces.
            format!("echo first&& echo second&& echo made> {}", output.display())
        } else {
            format!(
                "echo first; echo second; echo made > '{}'",
                output.display()
            )
        };
        let mut runs = runs();
        let view = run_to_end(&mut runs, prepared(&script, Some(output.clone())));
        assert_eq!(view.end, Some(End::Done), "{:?}", runs.printed(view.id));
        assert_eq!(view.last_line, "second");
        assert!(output.is_file(), "its folder was made first");
        assert!(runs.printed(view.id).unwrap().contains("first"));
        // The app hears of it once, to read it again.
        assert_eq!(runs.take_written(), std::slice::from_ref(&output));
        assert!(runs.take_written().is_empty());

        // Exit 0 leaving an earlier run's output as it was says so.
        let view = run_to_end(&mut runs, prepared("echo nothing", Some(output.clone())));
        assert_eq!(view.end, Some(End::NotWritten));
        assert!(runs.take_written().is_empty());

        // And without any output.
        std::fs::remove_file(&output).unwrap();
        let view = run_to_end(&mut runs, prepared("echo nothing", Some(output)));
        assert_eq!(view.end, Some(End::NotWritten));
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// hdrshot gives its file the input's modified time, and a rerun can
    /// write the same bytes: the change time still tells.
    #[test]
    fn a_file_written_again_with_its_old_time_has_a_new_stamp() {
        let folder = std::env::temp_dir().join(format!("theia-runs-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("out.avif");
        std::fs::write(&path, b"same bytes").unwrap();
        let old = std::fs::metadata(&path).unwrap().modified().unwrap();
        let before = Stamp::of(&path).unwrap();
        assert_eq!(Stamp::of(&path), Some(before), "reading changes nothing");
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(&path, b"same bytes").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let after = Stamp::of(&path).unwrap();
        assert_eq!((after.size, after.modified), (before.size, before.modified));
        assert_ne!(after, before);
        assert_eq!(Stamp::of(&folder.join("none.avif")), None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_failing_tool_shows_its_code_and_error_output() {
        let script = if cfg!(windows) {
            "echo working&& echo Traceback: bad file 1>&2&& exit 3"
        } else {
            "echo working; echo 'Traceback: bad file' >&2; exit 3"
        };
        let mut runs = runs();
        let view = run_to_end(&mut runs, prepared(script, None));
        assert_eq!(view.end, Some(End::Failed(Some(3))));
        assert_eq!(view.errors.trim(), "Traceback: bad file");
        runs.dismiss(view.id);
        assert!(runs.views().is_empty());
    }

    #[test]
    fn stop_ends_a_tool_and_what_it_started() {
        let script = if cfg!(windows) {
            "ping -n 30 127.0.0.1"
        } else {
            "sleep 30; echo late"
        };
        let mut runs = runs();
        runs.start(prepared(script, None));
        let id = runs.views()[0].id;
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(runs.views()[0].end, None);
        let asked = Instant::now();
        runs.stop(id);
        loop {
            if runs.views()[0].end.is_some() {
                break;
            }
            assert!(asked.elapsed() < Duration::from_secs(10), "it stopped");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(runs.views()[0].end, Some(End::Stopped));
    }

    /// On Linux the tool can end of SIGTERM while a program it started
    /// ignores it: Stop ends that too, once the grace is over.
    #[cfg(unix)]
    #[test]
    fn stop_ends_what_ignores_sigterm() {
        let folder = std::env::temp_dir().join(format!("theia-runs-term-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let pid_file = folder.join("group");
        // The subshell ignores SIGTERM, as the sleep it becomes does, then
        // writes the shell's pid, which names the group.
        let script = format!(
            "(trap '' TERM; echo $$ > '{}'; exec sleep 30) & wait",
            pid_file.display()
        );
        let mut runs = runs();
        runs.start(prepared(&script, None));
        let id = runs.views()[0].id;
        let started = Instant::now();
        let group = loop {
            let read = std::fs::read_to_string(&pid_file).ok();
            if let Some(group) = read.and_then(|text| text.trim().parse::<i32>().ok()) {
                break group;
            }
            assert!(started.elapsed() < Duration::from_secs(10), "it started");
            std::thread::sleep(Duration::from_millis(20));
        };
        runs.stop(id);
        let asked = Instant::now();
        while runs.views()[0].end.is_none() {
            assert!(asked.elapsed() < Duration::from_secs(10), "it stopped");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(runs.views()[0].end, Some(End::Stopped));
        // What was killed is gone once reaped.
        let ended = Instant::now();
        // SAFETY: a plain system call; signal 0 only checks.
        while unsafe { libc::kill(-group, 0) } == 0 {
            if ended.elapsed() > Duration::from_secs(2) {
                // SAFETY: ending what this test started.
                unsafe { libc::kill(-group, libc::SIGKILL) };
                panic!("the sleep that ignores SIGTERM still runs");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Once the window closes, Theia waits for its tools, reading what
    /// they print, so a tool that prints after that still finishes.
    #[test]
    fn closing_waits_for_tools_to_finish() {
        let folder = std::env::temp_dir().join(format!("theia-runs-wait-{}", std::process::id()));
        let output = folder.join("late.txt");
        let _ = std::fs::remove_dir_all(&folder);
        let script = if cfg!(windows) {
            format!(
                "ping -n 2 127.0.0.1&& echo later&& echo made> {}",
                output.display()
            )
        } else {
            format!("sleep 1; echo later; echo made > '{}'", output.display())
        };
        let mut runs = runs();
        runs.start(prepared(&script, Some(output.clone())));
        runs.wait_for_all();
        assert_eq!(runs.views()[0].end, Some(End::Done));
        assert!(output.is_file());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_detached_tool_is_not_waited_for() {
        // On Windows its console shows for two seconds.
        let script = if cfg!(windows) {
            "ping -n 3 127.0.0.1"
        } else {
            "sleep 3"
        };
        let mut runs = runs();
        let started = Instant::now();
        runs.start(Prepared {
            detached: true,
            ..prepared(script, None)
        });
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(runs.views().is_empty(), "no notice for a tool that started");

        // One that can't start says so.
        runs.start(Prepared {
            detached: true,
            program: PathBuf::from("no-such-program-for-theia-tests"),
            ..prepared("", None)
        });
        assert!(matches!(
            runs.views()[0].end,
            Some(End::NotStarted(ref why)) if why.starts_with("Couldn't start")
        ));
    }
}
