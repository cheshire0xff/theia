//! Running tools (step 8) on worker threads, several at once. A run reads
//! what the tool prints, line by line, and ends Done when the tool exits
//! with 0 and its output was written. A terminal opened by the command
//! passes on its own exit code, not the script's (`cmd /c start /wait`
//! returned 0 for a script that exited with 3), so the output decides:
//! exit 0 without writing it says so.
//!
//! A tool can also say what it wrote, when its file names aren't known
//! before it runs, such as one named after a setting it asks for. Each run
//! gets an empty file, named in `THEIA_RESULT`, where the tool writes
//! `key=value` lines, as GitHub Actions' `$GITHUB_OUTPUT` does. Each
//! `output=<path>` line names a file it wrote; they replace the tool's
//! `output`, for Compare and for deciding success. Nothing printed is ever
//! read as such a line, so a tool's log can't pretend to be one. The file
//! should be UTF-8; UTF-16 with a byte order mark, as Windows PowerShell's
//! `>>` writes it, is read too.
//!
//! Detached tools start and are left alone: no waiting, no output read.
//!
//! A tool that doesn't take every image may have to wait until Theia has
//! read the one it is for ([`Runs::start_checked`]). Its notice shows
//! meanwhile, and says why when the tool doesn't take the image.
//!
//! Theia's own plugins (step 10b) run the same way, as work on a thread of
//! their own rather than a program: their stages show as the last line,
//! Stop ends them at their next check, and they end Done once their file
//! is written.
//!
//! A run that wrote into the temporary folder (since 2026-12-22) knows
//! where its file would have gone next to the image, and Keep moves it
//! there, on a thread of its own; then the run's output is that file. When
//! the tool said what it wrote, Keep moves those files, under their own
//! names; one whose name is taken gets a number, as only the output Theia
//! named replaces a file.

use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tracing::{info, warn};

use crate::folder::file_name;
use crate::temp_folder::{self, Destination, Move};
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
/// The environment variable naming the file a tool writes its results to.
pub const RESULT_VARIABLE: &str = "THEIA_RESULT";

/// How a run ended.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// Exit code 0, with the output written, or no output to look for.
    Done,
    /// Exit code 0, but the output isn't there, or is as an earlier run
    /// left it: a script that was cancelled or skipped it, or an output
    /// path that doesn't match what it wrote. Or a file the tool said it
    /// wrote isn't there, or is the image itself.
    NotWritten,
    /// A code other than 0; `None` when a signal ended it.
    Failed(Option<i32>),
    Stopped,
    /// It didn't start: refused, or the program couldn't be run.
    NotStarted(String),
    /// A built-in plugin failed, and why.
    Error(String),
}

/// A built-in plugin's work on one image, run on a thread of its own.
pub type Work =
    Box<dyn FnOnce(&theia_plugins::Job) -> Result<(), theia_plugins::Error> + Send + 'static>;

/// What the views show of a run.
#[derive(Clone, Debug, PartialEq)]
pub struct RunView {
    pub id: u64,
    pub name: String,
    pub input: PathBuf,
    /// The tool's output, or the first file it said it wrote.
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
    /// Theia's own plugin, not a program.
    pub built_in: bool,
    /// For a run that writes into the temporary folder: what Keep does.
    pub keep: Option<Keep>,
}

/// What Keep does for a run that wrote into the temporary folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Keep {
    /// The files it moves, and their places next to the image: at least
    /// one.
    pub files: Vec<Move>,
    pub state: Keeping,
}

/// How far Keep got.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Keeping {
    /// Not pressed yet.
    #[default]
    Ready,
    /// The files are being moved.
    Moving,
    /// All moved next to the image: the run's output is there now.
    Kept,
    /// A move failed, and why. Keep can be pressed again, for the files
    /// that haven't moved.
    Failed(String),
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
    /// The files the tool said it wrote, in its result file, once it ended.
    reported: Vec<PathBuf>,
    stop: bool,
    /// New lines since the window was last woken.
    dirty: bool,
    /// The streams still being read.
    reading: usize,
    /// What Keep moves, for a run in the temporary folder: its output, or
    /// once the run has ended, the files the tool said it wrote there.
    moves: Vec<Move>,
    /// How far Keep got.
    keeping: Keeping,
}

impl Shared {
    /// The state of a run that starts, writing to `destination`.
    fn starting(destination: Option<&Destination>) -> Self {
        let keep = destination.and_then(|destination| {
            Some(Move {
                from: destination.output.clone(),
                to: destination.keep_to.clone()?,
                replaces: true,
                done: false,
            })
        });
        Self {
            moves: keep.into_iter().collect(),
            ..Self::default()
        }
    }

    /// The end of the error output, or of all output when there was none
    /// on the error stream.
    fn error_tail(&self) -> String {
        let tail = if self.errors.is_empty() {
            &self.output_tail
        } else {
            &self.errors
        };
        tail.iter().cloned().collect::<Vec<_>>().join("\n")
    }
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
    /// A built-in plugin's stop: its work checks it as it goes.
    stop: Option<Arc<AtomicBool>>,
    /// A tool that is left alone once it has started: it shows only when it
    /// couldn't start.
    detached: bool,
}

impl Run {
    /// Whether a notice shows for it.
    fn is_shown(&self) -> bool {
        !self.detached || matches!(lock(&self.shared).end, Some(End::NotStarted(_)))
    }

    /// The files the tool said it wrote, or else its output, each where
    /// Keep moved it, if it did. Takes the run's state already locked, so
    /// it matches the end read with it.
    fn outputs(&self, state: &Shared) -> Vec<PathBuf> {
        let written = if state.reported.is_empty() {
            self.output.as_slice()
        } else {
            &state.reported
        };
        written
            .iter()
            .map(|path| {
                state
                    .moves
                    .iter()
                    .find(|file| file.done && file.from == *path)
                    .map_or(path, |file| &file.to)
                    .clone()
            })
            .collect()
    }
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Wakes the window, from the thread of a run or of the Recycle Bin's moves.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The runs started, newest last, until each is dismissed.
pub struct Runs {
    runs: Vec<Run>,
    next_id: u64,
    wake: Wake,
    /// The files Keep moved that the app hasn't followed yet: from the
    /// temporary folder, and to their place next to the image. They wait
    /// here rather than on their run, so closing a notice while its file
    /// moves doesn't lose the move.
    kept: Arc<Mutex<Vec<(PathBuf, PathBuf)>>>,
    /// The threads Keep moves files on, so closing Theia waits for them,
    /// also for those whose notice was closed.
    keeps: Vec<JoinHandle<()>>,
}

impl Runs {
    /// `wake` asks for a frame, from any thread.
    pub fn new(wake: Wake) -> Self {
        Self {
            runs: Vec::new(),
            next_id: 1,
            wake,
            kept: Arc::default(),
            keeps: Vec::new(),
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
        let (shared, started) = self.add(&prepared);
        let wake = Arc::clone(&self.wake);
        if let Err(error) = start_run(&prepared, started, Arc::clone(&shared), wake) {
            end_unstarted(&shared, error);
        }
    }

    /// Start a prepared tool once `check`, on a thread of its own, says it
    /// may, or say why not. Its run shows from the start, but for a
    /// detached tool's, which shows only when the tool didn't start.
    pub fn start_checked(
        &mut self,
        prepared: Prepared,
        check: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        let (shared, started) = self.add(&prepared);
        let wake = Arc::clone(&self.wake);
        let state = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("theia-tool-check".to_owned())
            .spawn(move || {
                let checked = check();
                // Stop, or closing the notice, may have come meanwhile.
                let end = if lock(&state).stop {
                    Some(End::Stopped)
                } else if let Err(why) = checked {
                    info!(tool = %prepared.name, %why, "not started");
                    Some(End::NotStarted(why))
                } else if prepared.detached {
                    Some(start_detached(&prepared).map_or_else(End::NotStarted, |()| End::Done))
                } else {
                    start_run(&prepared, started, Arc::clone(&state), Arc::clone(&wake))
                        .err()
                        .map(End::NotStarted)
                };
                if let Some(end) = end {
                    let mut state = lock(&state);
                    state.end = Some(end);
                    state.took = Some(started.elapsed());
                }
                wake();
            });
        if let Err(error) = thread {
            end_unstarted(&shared, format!("Couldn't start it: {error}"));
        }
    }

    /// Add the run of a tool about to start: its state, and when it began.
    fn add(&mut self, prepared: &Prepared) -> (Arc<Mutex<Shared>>, Instant) {
        // A detached tool that has started since has nothing left to say.
        self.runs
            .retain(|run| run.is_shown() || lock(&run.shared).end.is_none());
        let id = self.next_id;
        self.next_id += 1;
        let destination = prepared.destination.as_ref();
        let shared = Arc::new(Mutex::new(Shared::starting(destination)));
        let started = Instant::now();
        self.runs.push(Run {
            id,
            name: prepared.name.clone(),
            input: prepared.input.clone(),
            output: destination.map(|destination| destination.output.clone()),
            started,
            shared: Arc::clone(&shared),
            told: false,
            stop: None,
            detached: prepared.detached,
        });
        (shared, started)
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
            stop: None,
            detached: false,
        });
    }

    /// Run a built-in plugin's `work` on `input`, which writes to
    /// `destination`. Its notice follows it as a tool's does.
    pub fn start_built_in(
        &mut self,
        name: &str,
        input: &Path,
        destination: Destination,
        work: Work,
    ) {
        let id = self.next_id;
        self.next_id += 1;
        let shared = Arc::new(Mutex::new(Shared::starting(Some(&destination))));
        let stop = Arc::new(AtomicBool::new(false));
        let run = Run {
            id,
            name: name.to_owned(),
            input: input.to_owned(),
            output: Some(destination.output),
            started: Instant::now(),
            shared: Arc::clone(&shared),
            told: false,
            stop: Some(Arc::clone(&stop)),
            detached: false,
        };
        let started = run.started;
        let wake = Arc::clone(&self.wake);
        let plugin = name.to_owned();
        let thread = std::thread::Builder::new()
            .name("theia-plugin".to_owned())
            .spawn(move || {
                let progress = |line: &str| {
                    let mut state = lock(&shared);
                    append_printed(&mut state.printed, &format!("{line}\n"));
                    line.clone_into(&mut state.last_line);
                    drop(state);
                    wake();
                };
                let job = theia_plugins::Job::new(&progress, &stop);
                let end = match work(&job) {
                    Ok(()) => End::Done,
                    Err(theia_plugins::Error::Stopped) => End::Stopped,
                    Err(theia_plugins::Error::NotHdr) => End::NotStarted(format!(
                        "It's an SDR image already: {plugin} converts HDR images."
                    )),
                    Err(theia_plugins::Error::NotSdr) => End::NotStarted(format!(
                        "It's an HDR image already: {plugin} converts SDR images."
                    )),
                    Err(error) => End::Error(error.to_string()),
                };
                info!(plugin = %plugin, ?end, "ended");
                let mut state = lock(&shared);
                state.end = Some(end);
                state.took = Some(started.elapsed());
                drop(state);
                wake();
            });
        if let Err(error) = thread {
            end_unstarted(&run.shared, format!("Couldn't start it: {error}"));
        }
        self.runs.push(run);
    }

    /// Stop a run: its tool, and what the tool started, end.
    pub fn stop(&mut self, id: u64) {
        if let Some(run) = self.runs.iter().find(|run| run.id == id) {
            lock(&run.shared).stop = true;
            if let Some(stop) = &run.stop {
                stop.store(true, Ordering::Relaxed);
            }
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
    /// the app reads them again rather than show what it read before. A
    /// run that said what it wrote gives those files and its own output
    /// too: the tool may have written that as well, and reading an
    /// unchanged file again costs less than showing a stale one.
    pub fn take_written(&mut self) -> Vec<PathBuf> {
        let mut written = Vec::new();
        for run in &mut self.runs {
            if run.told {
                continue;
            }
            let state = lock(&run.shared);
            if state.end.is_some() {
                run.told = true;
            }
            if state.end == Some(End::Done) {
                written.extend(run.outputs(&state));
                if let Some(output) = &run.output
                    && !written.contains(output)
                {
                    written.push(output.clone());
                }
            }
        }
        written
    }

    /// The run's image and output: the first file it said it wrote, if it
    /// did.
    pub fn paths(&self, id: u64) -> Option<(PathBuf, Option<PathBuf>)> {
        let run = self.runs.iter().find(|run| run.id == id)?;
        let output = run.outputs(&lock(&run.shared)).into_iter().next();
        Some((run.input.clone(), output))
    }

    /// Keep: move the run's files from the temporary folder to where they
    /// would have gone next to the image, on a thread of its own. Only once
    /// the run is done, and not while they move or once they have moved.
    /// Pressed again after a move failed, it moves the files that are left.
    pub fn keep(&mut self, id: u64) {
        let Some(run) = self.runs.iter().find(|run| run.id == id) else {
            return;
        };
        let mut state = lock(&run.shared);
        if state.moves.is_empty()
            || state.end != Some(End::Done)
            || matches!(state.keeping, Keeping::Moving | Keeping::Kept)
        {
            return;
        }
        state.keeping = Keeping::Moving;
        let files = state.moves.clone();
        drop(state);
        let shared = Arc::clone(&run.shared);
        let kept = Arc::clone(&self.kept);
        let wake = Arc::clone(&self.wake);
        let thread = std::thread::Builder::new()
            .name("theia-keep".to_owned())
            .spawn(move || {
                let moved = move_all(&files, |index, to| {
                    // Before the run says it moved, so the move is there
                    // for whoever sees it.
                    lock(&kept).push((files[index].from.clone(), to.clone()));
                    let file = &mut lock(&shared).moves[index];
                    file.to = to;
                    file.done = true;
                });
                lock(&shared).keeping = match moved {
                    Ok(()) => Keeping::Kept,
                    Err(why) => Keeping::Failed(why),
                };
                wake();
            });
        match thread {
            Ok(thread) => {
                self.keeps.retain(|thread| !thread.is_finished());
                self.keeps.push(thread);
            }
            Err(error) => {
                lock(&run.shared).keeping =
                    Keeping::Failed(format!("Couldn't start moving it: {error}"));
            }
        }
    }

    /// The files Keep moved since last asked, each once, from the
    /// temporary folder and to their place next to the image, so the views
    /// and the caches follow them. Moves whose notice was closed meanwhile
    /// count too.
    pub fn take_kept(&self) -> Vec<(PathBuf, PathBuf)> {
        std::mem::take(&mut *lock(&self.kept))
    }

    pub fn views(&self) -> Vec<RunView> {
        self.runs
            .iter()
            .filter(|run| run.is_shown())
            .map(|run| {
                let state = lock(&run.shared);
                let output = run.outputs(&state).into_iter().next();
                RunView {
                    id: run.id,
                    name: run.name.clone(),
                    input: run.input.clone(),
                    output,
                    elapsed: state.took.unwrap_or_else(|| run.started.elapsed()),
                    last_line: state.last_line.clone(),
                    errors: state.error_tail(),
                    printed_any: !state.printed.is_empty(),
                    end: state.end.clone(),
                    built_in: run.stop.is_some(),
                    keep: (!state.moves.is_empty()).then(|| Keep {
                        files: state.moves.clone(),
                        state: state.keeping.clone(),
                    }),
                }
            })
            .collect()
    }

    pub fn any_running(&self) -> bool {
        self.runs.iter().any(|run| lock(&run.shared).end.is_none())
    }
}

impl Runs {
    /// Wait until every run has ended, reading what each prints, and Keep
    /// has moved its files, as Theia does once its window has closed:
    /// closing Theia leaves running tools to finish their work. A move cut
    /// short would leave files in the temporary folder, which Theia deletes
    /// after a week.
    pub fn wait_for_all(&mut self) {
        let going = self
            .runs
            .iter()
            .filter(|run| lock(&run.shared).end.is_none())
            .count();
        if going > 0 {
            info!(going, "the window closed: waiting for tools still running");
            while self.any_running() {
                std::thread::sleep(POLL);
            }
            info!("the tools have ended");
        }
        for thread in self.keeps.drain(..) {
            if !thread.is_finished() {
                info!("the window closed: waiting for Keep to move its files");
            }
            // One that panicked has nothing left to wait for.
            let _ = thread.join();
        }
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

/// Move the files that haven't moved yet, telling `moved` the index of
/// each that does and where it went. One that can't move doesn't hold the
/// others back; the error is the first one's.
fn move_all(files: &[Move], mut moved: impl FnMut(usize, PathBuf)) -> Result<(), String> {
    let mut failed = Ok(());
    for (index, file) in files.iter().enumerate().filter(|(_, file)| !file.done) {
        let from = file.from.display();
        match temp_folder::move_file(&file.from, &file.to, file.replaces) {
            Ok(to) => {
                info!(%from, to = %to.display(), "kept");
                moved(index, to);
            }
            Err(error) => {
                warn!(%from, to = %file.to.display(), %error, "couldn't keep it");
                failed = failed.and_then(|()| {
                    Err(if files.len() > 1 {
                        format!("{}: {error}", file_name(&file.from))
                    } else {
                        error.to_string()
                    })
                });
            }
        }
    }
    failed
}

/// End a run that couldn't start, saying why.
fn end_unstarted(shared: &Mutex<Shared>, why: String) {
    let mut state = lock(shared);
    state.end = Some(End::NotStarted(why));
    state.took = Some(Duration::ZERO);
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
    let destination = prepared.destination.clone();
    let output = destination.as_ref().map(|to| to.output.as_path());
    if let Some(folder) = output.and_then(Path::parent)
        && let Err(error) = std::fs::create_dir_all(folder)
    {
        return Err(format!(
            "Couldn't make the output's folder, {}: {error}",
            folder.display()
        ));
    }
    // An output an earlier run left must change to count as written.
    let before = output.and_then(Stamp::of);
    let mut command = command(prepared);
    let result = ResultFile::make();
    if let Some(result) = &result {
        command.env(RESULT_VARIABLE, &result.0);
    }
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
    let input = prepared.input.clone();
    let name = prepared.name.clone();
    std::thread::Builder::new()
        .name("theia-tool-wait".to_owned())
        .spawn(move || {
            let expected = destination.as_ref().map(|to| (to.output.as_path(), before));
            let mut end = wait(&mut child, &tree, &shared, &wake, expected);
            let reported = result
                .map(|result| result.take(input.parent()))
                .unwrap_or_default();
            if !reported.is_empty() && end != End::Stopped {
                end = reported_end(end, &reported, &input);
            }
            // Keep moves what the tool said it wrote, in place of its output.
            let moves = destination
                .filter(|_| !reported.is_empty())
                .and_then(|to| Some(temp_folder::moves(&to.output, &to.keep_to?, &reported)));
            info!(tool = %name, ?end, ?reported, "ended");
            let mut state = lock(&shared);
            // The notice shows this until it is closed; the log keeps it.
            if matches!(end, End::Failed(_) | End::NotWritten) {
                let tail = state.error_tail();
                if !tail.is_empty() {
                    warn!(tool = %name, "its last lines:\n{tail}");
                }
            }
            state.end = Some(end);
            state.reported = reported;
            if let Some(moves) = moves {
                state.moves = moves;
            }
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

/// The empty file a run's tool can write its results to, named in
/// [`RESULT_VARIABLE`]. Deleted once read, or when the run doesn't start.
struct ResultFile(PathBuf);

impl ResultFile {
    /// A new file in the temporary folder, named after Theia's process and
    /// a random number. On Linux that folder is shared by every user, so
    /// the name can't be guessed, and a file already there, or a link
    /// someone left under the name, is never opened. `None` when it can't
    /// be made; the tool then runs without it.
    fn make() -> Option<Self> {
        use std::hash::BuildHasher;
        static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let mut error = None;
        for _ in 0..4 {
            let count = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            // Each `RandomState` has keys no other process can know.
            let random = std::collections::hash_map::RandomState::new().hash_one(count);
            let path = std::env::temp_dir().join(format!(
                "theia-result-{}-{random:016x}.txt",
                std::process::id()
            ));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(_) => return Some(Self(path)),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => error = Some(err),
                Err(err) => {
                    error = Some(err);
                    break;
                }
            }
        }
        if let Some(error) = error {
            warn!(%error, "could not make a tool's result file");
        }
        None
    }

    /// The files the tool said it wrote, relative ones from `base`, the
    /// image's folder.
    fn take(self, base: Option<&Path>) -> Vec<PathBuf> {
        let bytes = std::fs::read(&self.0).unwrap_or_default();
        let text = decode_result(&bytes);
        let outputs = parse_result(&text, base);
        if outputs.is_empty() && !text.trim().is_empty() {
            // Its start, escaped, shows a text Theia couldn't read, such
            // as UTF-16 without a mark.
            let start: String = text.chars().take(80).collect();
            warn!(start = ?start, "a tool's result file has text but no output= line");
        }
        outputs
    }
}

/// A result file's text. UTF-8, with or without a byte order mark, or
/// UTF-16 with one: Windows PowerShell 5.1's `>>` writes UTF-16, and its
/// `Out-File -Encoding utf8` a UTF-8 mark.
fn decode_result(bytes: &[u8]) -> String {
    let utf16 = |little: bool| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| {
                if little {
                    u16::from_le_bytes(pair)
                } else {
                    u16::from_be_bytes(pair)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, ..] => utf16(true),
        [0xFE, 0xFF, ..] => utf16(false),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

impl Drop for ResultFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The `output=` lines of a result file, in order. Other keys, lines
/// without `=` and blank values are left out, so keys can be added later.
fn parse_result(text: &str, base: Option<&Path>) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .filter_map(|(key, value)| {
            if key.trim() != "output" {
                info!(
                    key = key.trim(),
                    "a tool's result has a key Theia doesn't know"
                );
                return None;
            }
            // Spaces around the name go: cmd's `echo output=%OUT% >> file`
            // writes one before `>>`, and Windows names can't end in one.
            // A Linux name that starts or ends in a space is lost.
            let value = value.trim();
            (!value.is_empty()).then(|| crate::tools::normalize(Path::new(value), base))
        })
        .collect()
}

/// How a run that said what it wrote ended: Done when the tool exited
/// with 0 and every file it named is there, and none is the image itself.
/// The tool's own word that it wrote them is enough: it names only what
/// it wrote, unlike a fixed output, which an earlier run can have left.
fn reported_end(end: End, reported: &[PathBuf], input: &Path) -> End {
    if !matches!(end, End::Done | End::NotWritten) {
        return end;
    }
    let mut all_there = true;
    for path in reported {
        if !path.is_file() {
            warn!(path = %path.display(), "a tool named a file it wrote that isn't there");
            all_there = false;
        } else if crate::tools::same_file(path, input) {
            warn!(path = %path.display(), "a tool named the image itself as a file it wrote");
            all_there = false;
        }
    }
    if all_there {
        End::Done
    } else {
        End::NotWritten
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
            destination: output.as_deref().map(beside),
            detached: false,
        }
    }

    /// An output next to the image.
    fn beside(output: &Path) -> Destination {
        Destination {
            output: output.to_owned(),
            keep_to: None,
        }
    }

    /// An output in the temporary folder, which Keep moves to `keep_to`.
    fn in_temp(output: &Path, keep_to: &Path) -> Destination {
        Destination {
            output: output.to_owned(),
            keep_to: Some(keep_to.to_owned()),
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

    /// The view of run `id` once it has ended.
    fn end_of(runs: &Runs, id: u64) -> RunView {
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

    /// Theia's own plugins run as tools do: their stages show as the last
    /// line, Stop ends them, and they end Done, stopped or with their
    /// error.
    #[test]
    fn a_built_in_plugin_runs_as_a_tool_does() {
        let folder = std::env::temp_dir().join(format!("theia built-in {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let input = folder.join("a.jxr");
        let output = folder.join("a white203.jpg");
        let mut runs = runs();

        let written = output.clone();
        runs.start_built_in(
            "SDR JPEG",
            &input,
            beside(&output),
            Box::new(move |job| {
                job.say("Tone mapping");
                std::fs::write(&written, b"jpeg").unwrap();
                Ok(())
            }),
        );
        let id = runs.views().last().unwrap().id;
        let view = end_of(&runs, id);
        assert_eq!(view.end, Some(End::Done));
        assert_eq!(view.last_line, "Tone mapping");
        assert_eq!(view.output.as_deref(), Some(output.as_path()));
        assert!(view.built_in);
        assert_eq!(runs.take_written(), std::slice::from_ref(&output));
        assert_eq!(runs.printed(id).unwrap(), "Tone mapping\n");

        runs.start_built_in(
            "SDR JPEG",
            &input,
            beside(&output),
            Box::new(|job| {
                loop {
                    job.check()?;
                    std::thread::sleep(Duration::from_millis(5));
                }
            }),
        );
        let id = runs.views().last().unwrap().id;
        assert!(runs.any_running());
        runs.stop(id);
        assert_eq!(end_of(&runs, id).end, Some(End::Stopped));

        runs.start_built_in(
            "Ultra HDR",
            &input,
            beside(&output),
            Box::new(|_| {
                Err(theia_plugins::Error::Write(
                    "Couldn't write the file: no space left".to_owned(),
                ))
            }),
        );
        let id = runs.views().last().unwrap().id;
        assert_eq!(
            end_of(&runs, id).end,
            Some(End::Error(
                "Couldn't write the file: no space left".to_owned()
            ))
        );

        runs.start_built_in(
            "SDR JPEG",
            &input,
            beside(&output),
            Box::new(|_| Err(theia_plugins::Error::NotHdr)),
        );
        let id = runs.views().last().unwrap().id;
        assert_eq!(
            end_of(&runs, id).end,
            Some(End::NotStarted(
                "It's an SDR image already: SDR JPEG converts HDR images.".to_owned()
            ))
        );
        runs.start_built_in(
            "SDR to HDR",
            &input,
            beside(&output),
            Box::new(|_| Err(theia_plugins::Error::NotSdr)),
        );
        let id = runs.views().last().unwrap().id;
        assert_eq!(
            end_of(&runs, id).end,
            Some(End::NotStarted(
                "It's an HDR image already: SDR to HDR converts SDR images.".to_owned()
            ))
        );
        assert!(runs.take_written().is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Wait until Keep has ended for run `id`, moved or not.
    fn keep_of(runs: &Runs, id: u64) -> Keep {
        let started = Instant::now();
        loop {
            let view = runs.views().into_iter().find(|view| view.id == id).unwrap();
            let keep = view.keep.unwrap();
            if keep.state != Keeping::Moving {
                return keep;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "it moved");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A run in the temporary folder: Keep moves its file next to the
    /// image, and then the run's output is there.
    #[test]
    fn keep_moves_a_runs_file_next_to_the_image() {
        let folder = std::env::temp_dir().join(format!("theia keep {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let input = folder.join("Game").join("a.jxr");
        let trial = folder
            .join("temp")
            .join("Game")
            .join("conversions-sdr-jpeg")
            .join("a q95.jpg");
        let kept = folder
            .join("Game")
            .join("conversions-sdr-jpeg")
            .join("a q95.jpg");
        let mut runs = runs();
        let written = trial.clone();
        runs.start_built_in(
            "SDR JPEG",
            &input,
            in_temp(&trial, &kept),
            Box::new(move |_| {
                std::fs::create_dir_all(written.parent().unwrap()).unwrap();
                std::fs::write(&written, b"jpeg").unwrap();
                Ok(())
            }),
        );
        let id = runs.views().last().unwrap().id;
        let view = end_of(&runs, id);
        assert_eq!(
            view.keep,
            Some(Keep {
                files: vec![Move {
                    from: trial.clone(),
                    to: kept.clone(),
                    replaces: true,
                    done: false
                }],
                state: Keeping::Ready
            })
        );
        assert_eq!(view.output.as_deref(), Some(trial.as_path()));
        assert!(runs.take_kept().is_empty());

        runs.keep(id);
        assert_eq!(keep_of(&runs, id).state, Keeping::Kept);
        let view = runs.views().pop().unwrap();
        assert_eq!(view.output.as_deref(), Some(kept.as_path()));
        assert_eq!(runs.paths(id), Some((input.clone(), Some(kept.clone()))));
        assert!(!trial.exists());
        assert_eq!(std::fs::read(&kept).unwrap(), b"jpeg");
        assert_eq!(runs.take_kept(), [(trial.clone(), kept.clone())]);
        assert!(runs.take_kept().is_empty(), "each move once");
        // Kept stays kept.
        runs.keep(id);
        assert_eq!(keep_of(&runs, id).state, Keeping::Kept);

        // A file that has gone can't be kept: the notice says why, and Keep
        // can be pressed again.
        runs.start_built_in(
            "SDR JPEG",
            &input,
            in_temp(&trial, &kept),
            Box::new(|_| Ok(())),
        );
        let id = runs.views().last().unwrap().id;
        end_of(&runs, id);
        runs.keep(id);
        assert!(matches!(keep_of(&runs, id).state, Keeping::Failed(_)));
        assert!(runs.take_kept().is_empty());

        // A run next to the image has no Keep.
        runs.start_built_in("SDR JPEG", &input, beside(&kept), Box::new(|_| Ok(())));
        let id = runs.views().last().unwrap().id;
        assert_eq!(end_of(&runs, id).keep, None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Closing a notice while Keep moves its file doesn't lose the move:
    /// the app still follows it.
    #[test]
    fn a_move_is_followed_after_its_notice_is_closed() {
        let folder = std::env::temp_dir().join(format!("theia keep closed {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let input = folder.join("Game").join("a.jxr");
        let trial = folder
            .join("temp")
            .join("Game")
            .join("conversions-sdr-jpeg")
            .join("a q95.jpg");
        let kept = folder
            .join("Game")
            .join("conversions-sdr-jpeg")
            .join("a q95.jpg");
        let mut runs = runs();
        let written = trial.clone();
        runs.start_built_in(
            "SDR JPEG",
            &input,
            in_temp(&trial, &kept),
            Box::new(move |_| {
                std::fs::create_dir_all(written.parent().unwrap()).unwrap();
                std::fs::write(&written, b"jpeg").unwrap();
                Ok(())
            }),
        );
        let id = runs.views().last().unwrap().id;
        end_of(&runs, id);
        runs.keep(id);
        runs.dismiss(id);
        assert!(runs.views().is_empty());
        let started = Instant::now();
        let moved = loop {
            let moved = runs.take_kept();
            if !moved.is_empty() {
                break moved;
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "the move is told"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(moved, [(trial.clone(), kept.clone())]);
        assert!(runs.take_kept().is_empty(), "each move once");
        assert!(!trial.exists());
        assert_eq!(std::fs::read(&kept).unwrap(), b"jpeg");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A tool that says it wrote another file than the output it was given,
    /// as the DLSS 5 tool does for an SDR image: Keep moves that file,
    /// under its own name.
    #[test]
    fn keep_moves_the_file_a_tool_says_it_wrote() {
        let folder = std::env::temp_dir().join(format!("theia keep named {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let input = folder.join("Game").join("shot.jpg");
        let sent = folder.join("temp").join("Game").join("dlss5");
        let place = folder.join("Game").join("dlss5");
        std::fs::create_dir_all(&folder).unwrap();
        let written = sent.join("shot.png");
        let mut runs = runs();
        let view = run_to_end(
            &mut runs,
            Prepared {
                input: input.clone(),
                destination: Some(in_temp(&sent.join("shot.avif"), &place.join("shot.avif"))),
                ..prepared(&reporting(&folder, Some(&written), &written), None)
            },
        );
        assert_eq!(view.end, Some(End::Done), "{:?}", runs.printed(view.id));
        assert_eq!(view.output.as_deref(), Some(written.as_path()));
        assert_eq!(view.keep.unwrap().state, Keeping::Ready);

        runs.keep(view.id);
        assert_eq!(keep_of(&runs, view.id).state, Keeping::Kept);
        let kept = place.join("shot.png");
        assert!(kept.is_file() && !written.exists());
        assert_eq!(runs.paths(view.id), Some((input, Some(kept.clone()))));
        assert_eq!(runs.take_kept(), [(written, kept)]);

        // One it wrote elsewhere isn't in the temporary folder: no Keep.
        let elsewhere = folder.join("log.png");
        let view = run_to_end(
            &mut runs,
            Prepared {
                destination: Some(in_temp(&sent.join("shot.avif"), &place.join("shot.avif"))),
                ..prepared(&reporting(&folder, Some(&elsewhere), &elsewhere), None)
            },
        );
        assert_eq!(view.end, Some(End::Done), "{:?}", runs.printed(view.id));
        assert_eq!(view.keep, None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Several files: one that can't move doesn't hold the others back, and
    /// Keep pressed again moves what is left.
    #[test]
    fn keep_moves_the_files_that_are_left() {
        let folder = std::env::temp_dir().join(format!("theia keep left {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let sent = folder.join("temp");
        std::fs::create_dir_all(&sent).unwrap();
        let files: Vec<Move> = ["a.png", "b.png"]
            .map(|name| Move {
                from: sent.join(name),
                to: folder.join("kept").join(name),
                replaces: false,
                done: false,
            })
            .into();
        // a.png isn't there yet.
        std::fs::write(&files[1].from, b"b").unwrap();
        let mut moved = Vec::new();
        let error = move_all(&files, |index, _| moved.push(index)).unwrap_err();
        assert!(error.starts_with("a.png: "), "{error}");
        assert_eq!(moved, [1]);
        assert!(files[1].to.is_file());

        std::fs::write(&files[0].from, b"a").unwrap();
        let mut left = files.clone();
        left[1].done = true;
        moved.clear();
        move_all(&left, |index, _| moved.push(index)).unwrap();
        assert_eq!(moved, [0]);
        assert!(files[0].to.is_file());
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A name a tool picks can be another file's next to the image, such as
    /// a result kept before or the image itself. Keep replaces neither: the
    /// file gets a number, and Compare follows it. The output Theia named
    /// is replaced, as writing it next to the image again would.
    #[test]
    fn keep_replaces_only_the_output_theia_named() {
        let folder = std::env::temp_dir().join(format!("theia keep taken {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let sent = folder.join("temp").join("Game");
        let place = folder.join("Game");
        std::fs::create_dir_all(&place).unwrap();
        let input = place.join("shot.png");
        std::fs::write(&input, b"image").unwrap();
        std::fs::write(place.join("shot.avif"), b"older").unwrap();
        let mut runs = runs();
        for (written, kept) in [
            ("shot.png", "shot (2).png"),
            ("shot.png", "shot (3).png"),
            ("shot.avif", "shot.avif"),
        ] {
            let written = sent.join(written);
            let kept = place.join(kept);
            let view = run_to_end(
                &mut runs,
                Prepared {
                    input: input.clone(),
                    destination: Some(in_temp(&sent.join("shot.avif"), &place.join("shot.avif"))),
                    ..prepared(&reporting(&folder, Some(&written), &written), None)
                },
            );
            assert_eq!(view.end, Some(End::Done), "{:?}", runs.printed(view.id));
            runs.keep(view.id);
            assert_eq!(keep_of(&runs, view.id).state, Keeping::Kept);
            assert_eq!(
                runs.paths(view.id),
                Some((input.clone(), Some(kept.clone())))
            );
            assert_eq!(std::fs::read(&input).unwrap(), b"image");
            assert_eq!(std::fs::read(&kept).unwrap().trim_ascii(), b"made");
            assert_eq!(runs.take_kept(), [(written, kept)]);
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Theia closed right after Keep, and its notice too: the files still
    /// move, all of them.
    #[test]
    fn closing_waits_for_keep() {
        let folder = std::env::temp_dir().join(format!("theia keep close {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (sent, place) = (folder.join("temp"), folder.join("kept"));
        std::fs::create_dir_all(&sent).unwrap();
        // Enough of them that they can't have moved by the time it closes.
        let files: Vec<Move> = (0..100)
            .map(|number| {
                let name = format!("{number}.png");
                std::fs::write(sent.join(&name), b"tile").unwrap();
                Move {
                    from: sent.join(&name),
                    to: place.join(&name),
                    replaces: false,
                    done: false,
                }
            })
            .collect();
        let mut runs = runs();
        runs.start_built_in(
            "Tiles",
            &folder.join("shot.jxr"),
            in_temp(&files[0].from, &files[0].to),
            Box::new(|_| Ok(())),
        );
        let id = runs.views()[0].id;
        end_of(&runs, id);
        lock(&runs.runs[0].shared).moves = files.clone();
        runs.keep(id);
        runs.dismiss(id);
        runs.wait_for_all();
        let left = files.iter().filter(|file| !file.to.is_file()).count();
        assert_eq!(left, 0, "files that didn't move");
        assert_eq!(runs.take_kept().len(), files.len());
        let _ = std::fs::remove_dir_all(&folder);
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
    fn a_result_file_names_outputs() {
        let base = std::env::temp_dir().join("shots");
        let text = "output=out/a white203.jpg\r\nsummary=ignored\n\nno equals sign\noutput= \n output = b.jpg \r\n";
        assert_eq!(
            parse_result(text, Some(&base)),
            vec![base.join("out").join("a white203.jpg"), base.join("b.jpg")],
            "relative to the image's folder, with the spaces around names gone"
        );
        assert!(parse_result("", Some(&base)).is_empty());
    }

    #[test]
    fn a_result_file_can_be_utf8_or_utf16() {
        let text = "output=Ł b.jpg\r\n";
        let utf16 = |little: bool, mark: [u8; 2]| {
            let mut bytes = mark.to_vec();
            for unit in text.encode_utf16() {
                bytes.extend(if little {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                });
            }
            bytes
        };
        let with_mark = [b"\xEF\xBB\xBF".as_slice(), text.as_bytes()].concat();
        for bytes in [
            text.as_bytes().to_vec(),
            with_mark,
            utf16(true, [0xFF, 0xFE]),
            utf16(false, [0xFE, 0xFF]),
        ] {
            assert_eq!(decode_result(&bytes), text, "{bytes:02x?}");
        }
        assert_eq!(decode_result(b""), "");
    }

    #[test]
    fn result_files_get_new_names() {
        let first = ResultFile::make().unwrap();
        let second = ResultFile::make().unwrap();
        assert_ne!(first.0, second.0);
        let name = first.0.file_name().unwrap().to_string_lossy().into_owned();
        let prefix = format!("theia-result-{}-", std::process::id());
        assert!(
            name.starts_with(&prefix) && name.len() == prefix.len() + 16 + 4,
            "{name}"
        );
        let path = second.0.clone();
        drop(second);
        assert!(!path.exists(), "deleted when dropped");
    }

    /// A shell command that writes `made` to `write` and names `report`
    /// in the result file, then prints the result file's path. On Windows
    /// it is a batch file in `folder`, where quotes work as in any batch
    /// file (Rust's own quoting of a `cmd /c` line breaks them), and it
    /// writes the space before `>>` that batch files usually leave.
    fn reporting(folder: &Path, write: Option<&Path>, report: &Path) -> String {
        if cfg!(windows) {
            let write = write
                .map(|path| format!("echo made> \"{}\"\r\n", path.display()))
                .unwrap_or_default();
            let script = format!(
                "@echo off\r\n{write}echo output={} >> \"%{RESULT_VARIABLE}%\"\r\necho %{RESULT_VARIABLE}%\r\n",
                report.display()
            );
            let stem = report.file_stem().unwrap().to_string_lossy();
            let batch = folder.join(format!("report {stem}.cmd"));
            std::fs::write(&batch, script).unwrap();
            batch.display().to_string()
        } else {
            let write = write
                .map(|path| format!("echo made > '{}'; ", path.display()))
                .unwrap_or_default();
            format!(
                "{write}echo 'output={}' >> \"${RESULT_VARIABLE}\"; echo \"${RESULT_VARIABLE}\"",
                report.display()
            )
        }
    }

    #[test]
    fn a_tool_can_say_what_it_wrote() {
        let folder = std::env::temp_dir().join(format!("theia runs result {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        // Named after a setting, unlike the output the tool was given.
        let declared = folder.join("shot.jpg");
        let written = folder.join("shot-white250.jpg");
        let mut runs = runs();
        let view = run_to_end(
            &mut runs,
            prepared(
                &reporting(&folder, Some(&written), &written),
                Some(declared.clone()),
            ),
        );
        assert_eq!(view.end, Some(End::Done), "{:?}", runs.printed(view.id));
        assert_eq!(view.output.as_deref(), Some(written.as_path()));
        assert_eq!(runs.paths(view.id).unwrap().1, Some(written.clone()));
        assert_eq!(
            runs.take_written(),
            [written.clone(), declared.clone()],
            "its own output too, which it may have written as well"
        );
        let result_file = PathBuf::from(view.last_line.trim());
        let prefix = format!("theia-result-{}-", std::process::id());
        assert!(
            result_file
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(&prefix)),
            "{}",
            result_file.display()
        );
        assert!(!result_file.exists(), "deleted once read");

        // A file it names that isn't there isn't written.
        let missing = folder.join("missing.jpg");
        let view = run_to_end(
            &mut runs,
            prepared(&reporting(&folder, None, &missing), None),
        );
        assert_eq!(view.end, Some(End::NotWritten));
        assert!(runs.take_written().is_empty());

        // Nor is the image itself, even when it is there.
        let input = folder.join("input.png");
        std::fs::write(&input, b"image").unwrap();
        let view = run_to_end(
            &mut runs,
            Prepared {
                input: input.clone(),
                ..prepared(&reporting(&folder, None, &input), None)
            },
        );
        assert_eq!(view.end, Some(End::NotWritten));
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

    /// A tool that waits for Theia to read its image shows meanwhile, and
    /// starts only once it may: not when the image isn't for it, nor when
    /// it was stopped while it waited.
    #[test]
    fn a_checked_tool_starts_only_once_it_may() {
        let folder = std::env::temp_dir().join(format!("theia-runs-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let output = folder.join("made.txt");
        let script = format!("echo made > {}", output.display());
        let mut runs = runs();
        let mut begin = |tool| {
            let (answer, answered) = std::sync::mpsc::channel::<Result<(), String>>();
            runs.start_checked(tool, move || answered.recv().unwrap());
            (answer, runs.views().last().map(|view| view.id))
        };
        let tool = || prepared(&script, Some(output.clone()));
        let (refused, first) = begin(tool());
        // Its program doesn't exist, so trying to start it would show.
        let (stopped, second) = begin(Prepared {
            program: folder.join("no such program"),
            ..tool()
        });
        let (allowed, third) = begin(tool());
        let [first, second, third] = [first, second, third].map(|id| id.expect("its notice"));
        // Of a detached one nothing shows, unless it doesn't start.
        let (refused_detached, last) = begin(Prepared {
            detached: true,
            destination: None,
            ..tool()
        });
        assert_eq!(last, Some(third));
        assert!(runs.any_running());

        let why = "This is an HDR AVIF, and Helper takes only SDR images.";
        refused.send(Err(why.to_owned())).unwrap();
        let not_started = Some(End::NotStarted(why.to_owned()));
        assert_eq!(end_of(&runs, first).end, not_started);
        runs.stop(second);
        stopped.send(Ok(())).unwrap();
        assert_eq!(end_of(&runs, second).end, Some(End::Stopped));
        assert!(!output.exists(), "neither ran");
        allowed.send(Ok(())).unwrap();
        assert_eq!(end_of(&runs, third).end, Some(End::Done));
        assert!(output.is_file());
        assert_eq!(runs.take_written(), std::slice::from_ref(&output));

        refused_detached.send(Err(why.to_owned())).unwrap();
        runs.wait_for_all();
        let shown = runs.views();
        assert_eq!(shown.len(), 4);
        assert_eq!(shown[3].end, not_started);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Closing Theia while a detached tool waits for its image to be read
    /// still starts it, and a detached tool that started leaves no notice.
    #[test]
    fn a_checked_detached_tool_starts_without_a_notice() {
        let mut runs = runs();
        let tool = || Prepared {
            detached: true,
            ..prepared("echo", None)
        };
        let (ran, started) = std::sync::mpsc::channel();
        runs.start_checked(tool(), move || {
            std::thread::sleep(Duration::from_millis(50));
            ran.send(()).unwrap();
            Ok(())
        });
        runs.wait_for_all();
        assert!(started.try_recv().is_ok(), "waited for the check");
        assert!(runs.views().is_empty());
        // The next tool's start forgets it.
        runs.start_checked(tool(), || Ok(()));
        assert_eq!(runs.runs.len(), 1);
        runs.wait_for_all();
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
