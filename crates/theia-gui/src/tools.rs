//! External tools (FR-7.1 to FR-7.4; docs/PHASE1_PLAN.md, step 8). A tool
//! is one command line in `tools.toml`, with `${input}`, `${output}`,
//! their parts and `${plugins}` filled in. Anything more complex is a script the command
//! runs, so there are no parameters, steps or conditions here.
//!
//! No shell runs a command. It is split into arguments by its quotes first,
//! and each placeholder is then filled in inside its own argument, so a path
//! with spaces, `'` or `&` stays one argument and can't add more.
//! Backslashes are kept as written, so Windows paths work. [`crate::runs`]
//! runs what [`prepare`] makes.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// The tools file's name, in the config folder next to `library.txt`.
pub const FILE_NAME: &str = "tools.toml";

/// The file Theia writes when there is none (FR-7.4): hdrshot's two
/// presets from docs/research/HDR_FINDINGS.md. They pass `--overwrite`
/// because hdrshot skips an output that exists and still exits with 0. Its
/// `--name` is a pattern that has to hold `{name}`, the image's name, so a
/// folder's files don't all get one name: the file is then the image's
/// stem and the format's extension, where `output` points. The third runs
/// Theia's plugin that asks for the SDR white (plugins.rs).
pub const READY_MADE: &str = r#"# Theia's tools: each runs on the image you're viewing, from Tools (T) in
# the image view or the library's right-click menu. Theia reads this file
# again when it changes.
#
# name      the name in the Tools menu
# command   the program, then its arguments. No shell runs it: quotes keep
#           words together, and a filled-in path stays one argument.
# output    where it writes: Compare on the finished notice opens it, and
#           Theia never lets it be the image itself. A tool that names
#           its files itself needs none: it writes output=<path> lines
#           to the file named in the THEIA_RESULT environment variable.
# detached  true for apps with their own window: Theia starts them and
#           doesn't wait
#
# In a command or an output:
#   ${input}       the image's full path
#   ${input.dir}   its folder
#   ${input.name}  its file name
#   ${input.stem}  its name without the extension
#   ${input.ext}   its extension, without the dot
#   ${output} and ${output.dir}, .name, .stem, .ext: the same for the output
#   ${plugins}     the folder of Theia's plugins, next to this file
#   $$             a $ sign
#
# For anything more, such as asking for settings or running several
# programs, write a script and run it from the command. To give it a
# terminal, open one in the command, as in
#   command = 'cmd /c start "" /wait python script.py ${input}'
# on Windows, or "konsole --separate -e python3 script.py ${input}" on KDE.
# Both wait for the script, so Theia knows when it ends.
#
# Write a Windows path in '...', as in command = 'C:\Tools\hdrshot-cli.exe
# ${input}': in "...", TOML reads \ as the start of a code, such as \t for
# a tab. Or write it with \\ or /.
#
# These two need hdrshot-cli on PATH; otherwise give its full path.
# hdrshot names the file itself: {name}, without a $, is its own pattern
# for the image's name, so the output says where that file ends up.

[[tool]]
name = "AVIF to keep"
command = "hdrshot-cli --hdr --format avif --avif-quality 98 --overwrite -o ${output.dir} --name {name} ${input}"
output = "${input.dir}/conversions-avif/${input.stem}.avif"

[[tool]]
name = "Ultra HDR to share"
command = "hdrshot-cli --hdr --format ultrahdr --sdr-white 203 --overwrite -o ${output.dir} --name {name} ${input}"
output = "${input.dir}/conversions-ultra-hdr/${input.stem}.jpg"

# Theia's plugin for the same, which asks for the SDR white in a terminal,
# remembers it, and names the file after it, as "shot white250.jpg", so
# you can compare several. It asks for hdrshot-cli the first time if it
# isn't on PATH. Plugins run with uv: https://docs.astral.sh/uv/

[[tool]]
name = "Ultra HDR, pick SDR white"
command = "uv run --script ${plugins}/hdrshot_ultra_hdr.py ${input}"
"#;

/// One `[[tool]]` of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub command: String,
    /// Where it writes, with placeholders.
    pub output: Option<String>,
    /// Started and left alone: no waiting, no output read, no compare.
    pub detached: bool,
    /// The line its `[[tool]]` starts on, counted from 1.
    pub line: Option<usize>,
    /// Why it can't run, such as a program not found.
    pub problem: Option<String>,
}

impl Tool {
    pub fn can_run(&self) -> bool {
        self.problem.is_none()
    }
}

/// The tools file as last read.
#[derive(Clone, Debug, Default)]
pub struct ToolsFile {
    pub path: Option<PathBuf>,
    pub tools: Vec<Tool>,
    /// A problem with the file as a whole, such as a line that doesn't
    /// parse; then there are no tools.
    pub problem: Option<String>,
    /// The file's modified time when it was read, to notice changes.
    stamp: Option<SystemTime>,
}

impl ToolsFile {
    /// Read the file at `path`. A file that isn't there has no tools.
    pub fn load(path: PathBuf) -> Self {
        let stamp = modified(&path);
        let mut file = match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => Self {
                problem: Some(format!("Can't read it: {error}")),
                ..Self::default()
            },
        };
        file.path = Some(path);
        file.stamp = stamp;
        file
    }

    /// Whether the file changed on disk since it was read.
    pub fn changed(&self) -> bool {
        self.path
            .as_deref()
            .is_some_and(|path| modified(path) != self.stamp)
    }

    /// The tools in `text`, each checked: a tool with a problem is listed
    /// with it and can't run.
    pub fn parse(text: &str) -> Self {
        let document = match toml_edit::Document::parse(text) {
            Ok(document) => document,
            Err(error) => {
                let at = error
                    .span()
                    .map(|span| format!("Line {}: ", line_of(text, span.start)))
                    .unwrap_or_default();
                let message = first_line(error.message());
                let message = if is_escape_error(message) {
                    format!("{BACKSLASH} {BACKSLASH_FIX}")
                } else {
                    message.to_owned()
                };
                return Self {
                    problem: Some(format!("{at}{message}")),
                    ..Self::default()
                };
            }
        };
        let root = document.as_table();
        let mut problems = Vec::new();
        for (key, _) in root.iter() {
            if key != "tool" {
                let at = root
                    .key(key)
                    .and_then(toml_edit::Key::span)
                    .map(|span| format!("Line {}: ", line_of(text, span.start)))
                    .unwrap_or_default();
                problems.push(format!(
                    "{at}unknown key “{key}”. Each tool starts with [[tool]]."
                ));
            }
        }
        let mut tools = Vec::new();
        match root.get("tool") {
            None => {}
            Some(toml_edit::Item::ArrayOfTables(array)) => {
                for table in array.iter() {
                    let line = table.span().map(|span| line_of(text, span.start));
                    tools.push(read_tool(table, line, text));
                }
            }
            Some(_) => problems.push("“tool” has to be a list of [[tool]] tables.".to_owned()),
        }
        Self {
            tools,
            problem: (!problems.is_empty()).then(|| problems.join(" ")),
            ..Self::default()
        }
    }
}

/// Write [`READY_MADE`] at `path` when there is no file there: at start,
/// and when Edit tools file finds none. Never on a reload, so deleting the
/// file takes the tools away, and an editor that saves by deleting and
/// writing again doesn't find Theia's file in its place.
pub fn write_ready_made(path: &Path) {
    if path.exists() {
        return;
    }
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            // create_new: never over a file that appeared meanwhile.
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
        })
        .and_then(|mut file| std::io::Write::write_all(&mut file, READY_MADE.as_bytes()));
    match written {
        Ok(()) => tracing::info!(path = %path.display(), "wrote the ready-made tools file"),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "could not write the tools file");
        }
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// The line, counted from 1, of a byte offset in `text`.
fn line_of(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset.min(text.len())]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1
}

fn first_line(message: &str) -> &str {
    message.lines().next().unwrap_or(message).trim()
}

/// Why a Windows path breaks in "…", and what to write instead.
const BACKSLASH: &str = "In \"…\", TOML reads \\ as the start of a code, such as \\t for a tab.";
const BACKSLASH_FIX: &str = "Put a Windows path in '…' instead, or write it with \\\\ or /.";

/// Whether TOML's error is about what follows a `\`, as in "C:\Tools",
/// where `\T` is no code TOML knows.
fn is_escape_error(message: &str) -> bool {
    message.starts_with("missing escaped value")
        || message.starts_with("too few unicode value digits")
        || message.contains("unicode hexadecimal value")
}

/// The first code after a `\` in a value written in "…", other than `\\`
/// and `\"`. TOML reads "C:\tools" as C:, a tab and "ools", so a path
/// with one is almost surely a Windows path written the wrong way.
fn escape_in(raw: &str) -> Option<String> {
    if !raw.starts_with('"') {
        return None;
    }
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            continue;
        }
        match chars.next() {
            // A \ at the end of a line in """…""" joins the lines.
            Some('\\' | '"') | None => {}
            Some(next) if next.is_whitespace() => {}
            Some(next) => return Some(format!("\\{next}")),
        }
    }
    None
}

/// One `[[tool]]` table, checked.
fn read_tool(table: &toml_edit::Table, line: Option<usize>, text: &str) -> Tool {
    let mut problems = Vec::new();
    let mut text_of = |key: &str| -> Option<String> {
        let item = table.get(key)?;
        match item.as_str() {
            Some(value) => {
                // Only where paths go: a name may use × for ×.
                let raw = item.span().and_then(|span| text.get(span)).unwrap_or("");
                if let Some(code) = escape_in(raw).filter(|_| key != "name") {
                    problems.push(format!(
                        "The {key} has {code}, which TOML reads as a code, not as \\ and {}. \
                         {BACKSLASH_FIX}",
                        &code[1..]
                    ));
                }
                Some(value.to_owned())
            }
            None => {
                problems.push(format!("{key} has to be text in quotes."));
                None
            }
        }
    };
    let name = text_of("name");
    let command = text_of("command");
    let output = text_of("output");
    let detached = match table.get("detached") {
        None => false,
        Some(item) => item.as_bool().unwrap_or_else(|| {
            problems.push("detached has to be true or false.".to_owned());
            false
        }),
    };
    for (key, _) in table.iter() {
        if !["name", "command", "output", "detached"].contains(&key) {
            let at = table
                .key(key)
                .and_then(toml_edit::Key::span)
                .map(|span| format!(" on line {}", line_of(text, span.start)))
                .unwrap_or_default();
            problems.push(format!(
                "Unknown key “{key}”{at}: a tool has name, command, output and detached."
            ));
        }
    }
    let name = name.filter(|name| !name.trim().is_empty());
    if name.is_none() {
        problems.push("It has no name.".to_owned());
    }
    let command = command.unwrap_or_default();
    if command.trim().is_empty() {
        problems.push("It has no command.".to_owned());
    } else if let Err(problem) = check(&command, output.as_deref()) {
        problems.push(problem);
    }
    Tool {
        name: name.unwrap_or_else(|| match line {
            Some(line) => format!("The tool on line {line}"),
            None => "A tool".to_owned(),
        }),
        command,
        output,
        detached,
        line,
        problem: (!problems.is_empty()).then(|| problems.join(" ")),
    }
}

/// The problems a command has whatever the image: quotes, placeholders, an
/// output it uses without having one, and a program that isn't there.
fn check(command: &str, output: Option<&str>) -> Result<(), String> {
    let words = split(command).map_err(|error| error.to_string())?;
    for word in &words {
        for placeholder in placeholders(word).map_err(|error| error.to_string())? {
            if placeholder.base == Base::Output && output.is_none() {
                return Err(format!(
                    "The command uses ${{{}}}, but the tool has no output.",
                    placeholder.text
                ));
            }
        }
    }
    if let Some(output) = output {
        for placeholder in placeholders(output).map_err(|error| error.to_string())? {
            if placeholder.base == Base::Output {
                return Err("The output can't use ${output}: it names it.".to_owned());
            }
        }
    }
    let program = &words[0];
    if placeholders(program).is_ok_and(|found| found.is_empty()) && find_program(program).is_none()
    {
        return Err(not_found(program));
    }
    Ok(())
}

/// What Settings and the run say about a program that isn't there.
fn not_found(program: &str) -> String {
    if Path::new(program).components().count() > 1 {
        format!("Not found: {program}")
    } else if program == "uv" {
        "Not found: uv isn't on PATH. Theia's plugins run with uv: \
         https://docs.astral.sh/uv/"
            .to_owned()
    } else {
        format!("Not found: {program} isn't on PATH. Give its full path.")
    }
}

/// Why a command can't be split.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SplitError {
    Empty,
    /// A quote that isn't closed, and which kind.
    Unclosed(char),
}

impl fmt::Display for SplitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("The command is empty."),
            Self::Unclosed(quote) => write!(f, "The command has a {quote} that isn't closed."),
        }
    }
}

/// Split a command into words by spaces and quotes. Double and single
/// quotes keep a word together and are taken away; parts written next to
/// each other join, as `"a b"c` is `a bc`. Backslashes are kept as written:
/// there are no escapes, so a quote inside a word goes in the other kind of
/// quotes.
pub fn split(command: &str) -> Result<Vec<String>, SplitError> {
    let mut words = Vec::new();
    let mut word = String::new();
    // Whether a word has begun: `""` is an empty word.
    let mut started = false;
    let mut quote = None;
    for c in command.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None => {
                word.push(c);
                started = true;
            }
        }
    }
    if let Some(open) = quote {
        return Err(SplitError::Unclosed(open));
    }
    if started {
        words.push(word);
    }
    if words.is_empty() {
        Err(SplitError::Empty)
    } else {
        Ok(words)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Base {
    Input,
    Output,
    /// Theia's plugins folder, with no parts.
    Plugins,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Part {
    Path,
    Dir,
    Name,
    Stem,
    Ext,
}

/// A placeholder found in a word, and its text between the braces.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Placeholder {
    base: Base,
    part: Part,
    text: String,
}

/// Why a placeholder can't be filled in.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FillError {
    /// `${...}` naming something else.
    Unknown(String),
    /// `${` without its `}`.
    Unclosed,
    /// `${output}` in a tool without an output.
    NoOutput,
    /// `${plugins}` without a config folder to keep them in.
    NoPlugins,
}

impl fmt::Display for FillError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(name) => write!(
                f,
                "Unknown placeholder ${{{name}}}: there are input and output, with .dir, .name, .stem and .ext, and plugins."
            ),
            Self::Unclosed => f.write_str("A ${ has no closing }."),
            Self::NoOutput => {
                f.write_str("The command uses ${output}, but the tool has no output.")
            }
            Self::NoPlugins => {
                f.write_str("The command uses ${plugins}, but Theia has no config folder.")
            }
        }
    }
}

/// A word in pieces: text as written, and placeholders.
enum Piece<'a> {
    Text(&'a str),
    Dollar,
    Placeholder(Placeholder),
}

/// Cut a word into text and placeholders. `$$` is a `$`; a `$` before
/// anything else stays as it is, so hdrshot's own `{name}` patterns and a
/// lone `$` need nothing.
fn pieces(word: &str) -> Result<Vec<Piece<'_>>, FillError> {
    let mut pieces = Vec::new();
    let mut rest = word;
    while let Some(at) = rest.find('$') {
        let after = &rest[at + 1..];
        if let Some(next) = after.strip_prefix('$') {
            pieces.push(Piece::Text(&rest[..at]));
            pieces.push(Piece::Dollar);
            rest = next;
        } else if let Some(inside) = after.strip_prefix('{') {
            pieces.push(Piece::Text(&rest[..at]));
            let end = inside.find('}').ok_or(FillError::Unclosed)?;
            pieces.push(Piece::Placeholder(placeholder(&inside[..end])?));
            rest = &inside[end + 1..];
        } else {
            pieces.push(Piece::Text(&rest[..=at]));
            rest = after;
        }
    }
    pieces.push(Piece::Text(rest));
    Ok(pieces)
}

fn placeholder(text: &str) -> Result<Placeholder, FillError> {
    let unknown = || FillError::Unknown(text.to_owned());
    let (base, part) = match text.split_once('.') {
        Some((base, part)) => (base, Some(part)),
        None => (text, None),
    };
    let base = match base {
        "input" => Base::Input,
        "output" => Base::Output,
        "plugins" if part.is_none() => Base::Plugins,
        _ => return Err(unknown()),
    };
    let part = match part {
        None => Part::Path,
        Some("dir") => Part::Dir,
        Some("name") => Part::Name,
        Some("stem") => Part::Stem,
        Some("ext") => Part::Ext,
        Some(_) => return Err(unknown()),
    };
    Ok(Placeholder {
        base,
        part,
        text: text.to_owned(),
    })
}

fn placeholders(word: &str) -> Result<Vec<Placeholder>, FillError> {
    Ok(pieces(word)?
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Placeholder(placeholder) => Some(placeholder),
            _ => None,
        })
        .collect())
}

/// The paths a command's placeholders are filled from.
#[derive(Clone, Copy, Debug)]
pub struct Paths<'a> {
    pub input: &'a Path,
    pub output: Option<&'a Path>,
    /// Theia's plugins folder.
    pub plugins: Option<&'a Path>,
}

/// A path's part: its folder, file name, name without the extension, or
/// extension without the dot.
fn part_of(path: &Path, part: Part) -> &OsStr {
    match part {
        Part::Path => path.as_os_str(),
        Part::Dir => path.parent().map_or(OsStr::new(""), Path::as_os_str),
        Part::Name => path.file_name().unwrap_or_default(),
        Part::Stem => path.file_stem().unwrap_or_default(),
        Part::Ext => path.extension().unwrap_or_default(),
    }
}

/// A word with its placeholders filled in, still one argument. Returns
/// whether it had any, for Settings to show it in the accent.
pub fn fill(word: &str, paths: Paths<'_>) -> Result<(OsString, bool), FillError> {
    let mut filled = OsString::new();
    let mut any = false;
    for piece in pieces(word)? {
        match piece {
            Piece::Text(text) => filled.push(text),
            Piece::Dollar => filled.push("$"),
            Piece::Placeholder(placeholder) => {
                let path = match placeholder.base {
                    Base::Input => paths.input,
                    Base::Output => paths.output.ok_or(FillError::NoOutput)?,
                    Base::Plugins => paths.plugins.ok_or(FillError::NoPlugins)?,
                };
                filled.push(part_of(path, placeholder.part));
                any = true;
            }
        }
    }
    Ok((filled, any))
}

/// A path with `/` and `\` as this system writes them, and `.` and `..`
/// worked out without asking the disk. A relative path is taken from
/// `base`.
pub fn normalize(path: &Path, base: Option<&Path>) -> PathBuf {
    let path = if cfg!(windows) {
        PathBuf::from(path.as_os_str().to_string_lossy().replace('/', "\\"))
    } else {
        path.to_owned()
    };
    let path = match base {
        Some(base) if path.is_relative() => base.join(path),
        _ => path,
    };
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normal.pop() {
                    normal.push("..");
                }
            }
            other => normal.push(other.as_os_str()),
        }
    }
    normal
}

/// Whether two paths name the same file: after `/` and `\`, `.` and `..`,
/// ignoring letter case on Windows, or as the disk resolves them when both
/// exist, through links (FR-7.2).
pub fn same_file(a: &Path, b: &Path) -> bool {
    let (a, b) = (normalize(a, None), normalize(b, None));
    let same = if cfg!(windows) {
        a.as_os_str().to_string_lossy().to_lowercase()
            == b.as_os_str().to_string_lossy().to_lowercase()
    } else {
        a == b
    };
    same || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// A program by its full path, or a name found on PATH. On Windows a name
/// without an extension also tries PATHEXT's, as `hdrshot-cli` finds
/// `hdrshot-cli.exe`.
pub fn find_program(program: &str) -> Option<PathBuf> {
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

/// A tool made ready to run on one image.
#[derive(Clone, Debug, PartialEq)]
pub struct Prepared {
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub input: PathBuf,
    pub output: Option<PathBuf>,
    pub detached: bool,
}

/// What a command becomes for an image, word by word, for Settings: the
/// program as found, then each argument with whether it was filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    /// The program's full path, or why it isn't there.
    pub program: Result<PathBuf, String>,
    pub args: Vec<(String, bool)>,
    pub output: Option<PathBuf>,
}

/// The output's path for an image: the tool's output with the input's
/// parts filled in, relative to the image's folder.
pub fn output_for(tool: &Tool, input: &Path) -> Result<Option<PathBuf>, String> {
    let Some(template) = &tool.output else {
        return Ok(None);
    };
    let plugins = crate::plugins::folder();
    let paths = Paths {
        input,
        output: None,
        plugins: plugins.as_deref(),
    };
    let (filled, _) = fill(template, paths).map_err(|error| match error {
        FillError::NoOutput => "The output can't use ${output}: it names it.".to_owned(),
        other => other.to_string(),
    })?;
    if filled.is_empty() {
        return Err("The output is empty.".to_owned());
    }
    Ok(Some(normalize(Path::new(&filled), input.parent())))
}

/// The tool for `input`: its program found, its words filled in, and its
/// output checked. It refuses to run when the output is the image itself.
pub fn prepare(tool: &Tool, input: &Path) -> Result<Prepared, String> {
    if let Some(problem) = &tool.problem {
        return Err(problem.clone());
    }
    let output = output_for(tool, input)?;
    if let Some(output) = &output
        && same_file(output, input)
    {
        return Err(format!(
            "Its output is the image itself, {}. Theia never lets a tool write over it.",
            output.display()
        ));
    }
    let plugins = crate::plugins::folder();
    let paths = Paths {
        input,
        output: output.as_deref(),
        plugins: plugins.as_deref(),
    };
    let words = split(&tool.command).map_err(|error| error.to_string())?;
    let mut filled = Vec::with_capacity(words.len());
    for word in &words {
        filled.push(fill(word, paths).map_err(|error| error.to_string())?.0);
    }
    let program_word = filled.remove(0);
    let program_text = program_word.to_string_lossy();
    let program = find_program(&program_text).ok_or_else(|| not_found(&program_text))?;
    Ok(Prepared {
        name: tool.name.clone(),
        program,
        args: filled,
        input: input.to_owned(),
        output,
        detached: tool.detached,
    })
}

/// What the tool's command becomes for `input`, for Settings.
pub fn preview(tool: &Tool, input: &Path) -> Result<Preview, String> {
    let output = output_for(tool, input)?;
    let plugins = crate::plugins::folder();
    let paths = Paths {
        input,
        output: output.as_deref(),
        plugins: plugins.as_deref(),
    };
    let words = split(&tool.command).map_err(|error| error.to_string())?;
    let mut args = Vec::with_capacity(words.len());
    for word in &words {
        let (text, any) = fill(word, paths).map_err(|error| error.to_string())?;
        args.push((text.to_string_lossy().into_owned(), any));
    }
    let (program, _) = args.remove(0);
    Ok(Preview {
        program: find_program(&program).ok_or_else(|| not_found(&program)),
        args,
        output,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(command: &str) -> Vec<String> {
        split(command).unwrap()
    }

    #[test]
    fn a_terminal_command_keeps_its_empty_title() {
        // start takes its first quoted word as the window's title.
        assert_eq!(
            words(r#"cmd /c start "" /wait python a.py"#),
            ["cmd", "/c", "start", "", "/wait", "python", "a.py"]
        );
    }

    #[test]
    fn quotes_keep_words_together_and_backslashes_stay() {
        assert_eq!(
            words(r#"python "C:\My Scripts\up.py" 'a "b"' x"y z"w"#),
            [r"python", r"C:\My Scripts\up.py", r#"a "b""#, "xy zw"]
        );
        assert_eq!(
            words(r"a  \\server\share\x.png  "),
            ["a", r"\\server\share\x.png"]
        );
        assert_eq!(words(r#"tool "" end"#), ["tool", "", "end"]);
        assert_eq!(split("tool 'open"), Err(SplitError::Unclosed('\'')));
        assert_eq!(split(r#"tool "open"#), Err(SplitError::Unclosed('"')));
        assert_eq!(split("   "), Err(SplitError::Empty));
    }

    #[test]
    fn placeholders_fill_one_argument_each() {
        let input = Path::new("/shots/Cyberpunk 2077/it's & that.jxr");
        let output = Path::new("/shots/Cyberpunk 2077/out/it's & that.avif");
        let plugins = Path::new("/config/theia/plugins");
        let paths = Paths {
            input,
            output: Some(output),
            plugins: Some(plugins),
        };
        let fill = |word: &str| fill(word, paths).map(|(text, _)| text.into_string().unwrap());
        assert_eq!(fill("${input}").unwrap(), input.to_str().unwrap());
        assert_eq!(fill("${input.dir}").unwrap(), "/shots/Cyberpunk 2077");
        assert_eq!(fill("${input.name}").unwrap(), "it's & that.jxr");
        assert_eq!(fill("${input.stem}").unwrap(), "it's & that");
        assert_eq!(fill("${input.ext}").unwrap(), "jxr");
        assert_eq!(
            fill("--out=${output.stem}.${output.ext}").unwrap(),
            "--out=it's & that.avif"
        );
        assert_eq!(fill("$$5 and $$${input.ext}").unwrap(), "$5 and $jxr");
        // A lone $ and hdrshot's own pattern need nothing.
        assert_eq!(
            fill("{name}_{type} costs $5").unwrap(),
            "{name}_{type} costs $5"
        );
        assert_eq!(
            fill("${inputs}"),
            Err(FillError::Unknown("inputs".to_owned()))
        );
        assert_eq!(
            fill("${input.size}"),
            Err(FillError::Unknown("input.size".to_owned()))
        );
        assert_eq!(fill("${input"), Err(FillError::Unclosed));
        assert_eq!(
            fill("${plugins}/a.py").unwrap(),
            "/config/theia/plugins/a.py"
        );
        assert_eq!(
            fill("${plugins.dir}"),
            Err(FillError::Unknown("plugins.dir".to_owned()))
        );
        let without = Paths {
            plugins: None,
            ..paths
        };
        assert_eq!(
            super::fill("${plugins}", without),
            Err(FillError::NoPlugins)
        );

        // Split first, then filled: a path's spaces, quotes and & can't
        // make more arguments.
        let tool = Tool {
            name: "t".to_owned(),
            command: "echo --in ${input} '${output.name}'".to_owned(),
            output: Some("out/${input.stem}.avif".to_owned()),
            detached: false,
            line: None,
            problem: None,
        };
        let preview = preview(&tool, input).unwrap();
        assert_eq!(
            preview.args,
            [
                ("--in".to_owned(), false),
                (input.to_str().unwrap().to_owned(), true),
                ("it's & that.avif".to_owned(), true),
            ]
        );
    }

    #[test]
    fn an_output_is_never_the_image() {
        let input = if cfg!(windows) {
            Path::new(r"D:\Shots\Game\shot.JXR")
        } else {
            Path::new("/shots/game/shot.jxr")
        };
        let tool = |output: &str| Tool {
            name: "t".to_owned(),
            command: "x ${input} ${output}".to_owned(),
            output: Some(output.to_owned()),
            detached: false,
            line: None,
            problem: None,
        };
        let refused = |output: &str| {
            let tool = tool(output);
            let output = output_for(&tool, input).unwrap().unwrap();
            same_file(&output, input)
        };
        assert!(refused("${input}"));
        assert!(refused("${input.dir}/${input.name}"));
        assert!(refused("${input.dir}/sub/../${input.name}"));
        assert!(refused("./${input.stem}.${input.ext}"));
        if cfg!(windows) {
            assert!(refused("${input.dir}/SHOT.jxr"), "letter case");
            assert!(refused(r"${input.dir}\.\shot.jxr"));
        }
        assert!(!refused("${input.dir}/out/${input.name}"));
        assert!(!refused("${input.dir}/${input.stem}.avif"));
        // The output is relative to the image's folder.
        assert_eq!(
            output_for(&tool("out/${input.stem}.avif"), input).unwrap(),
            Some(normalize(
                &input.parent().unwrap().join("out/shot.avif"),
                None
            ))
        );
    }

    #[test]
    fn the_file_reads_tools_and_their_problems_with_lines() {
        let text = r#"
[[tool]]
name = "Good"
command = "x ${input}"
output = "${input.dir}/out/${input.stem}.png"

[[tool]]
name = "Typo"
command = "x ${inptu}"
detatched = true

[[tool]]
command = "x ${output}"

[[tool]]
name = "Not there"
command = "no-such-program-for-theia-tests ${input}"
detached = true
"#;
        let mut file = ToolsFile::parse(text);
        // Good's program, x, is not on PATH either: take that away.
        for tool in &mut file.tools {
            tool.problem = tool
                .problem
                .take()
                .filter(|problem| !problem.starts_with("Not found: x "));
        }
        assert_eq!(file.problem, None);
        let tools = &file.tools;
        assert_eq!(tools.len(), 4);
        assert_eq!(tools[0].name, "Good");
        assert_eq!(tools[0].line, Some(2));
        assert!(tools[0].can_run(), "{:?}", tools[0].problem);
        let typo = tools[1].problem.as_deref().unwrap();
        assert!(
            typo.contains("detatched") && typo.contains("line 10"),
            "{typo}"
        );
        assert!(typo.contains("${inptu}"), "{typo}");
        assert_eq!(tools[2].name, "The tool on line 12");
        let third = tools[2].problem.as_deref().unwrap();
        assert!(
            third.contains("no name") && third.contains("no output"),
            "{third}"
        );
        assert!(tools[3].detached);
        assert_eq!(
            tools[3].problem.as_deref(),
            Some("Not found: no-such-program-for-theia-tests isn't on PATH. Give its full path.")
        );

        let broken = ToolsFile::parse("[[tool]]\nname = \"a\ncommand = \"b\"\n");
        assert!(broken.tools.is_empty());
        assert!(
            broken.problem.as_deref().unwrap().starts_with("Line 2: "),
            "{:?}",
            broken.problem
        );
        let stray = ToolsFile::parse("tools = 1\n");
        assert!(
            stray
                .problem
                .unwrap()
                .contains("Line 1: unknown key “tools”")
        );
    }

    #[test]
    fn windows_paths_in_double_quotes_say_what_to_write() {
        // TOML refuses \T, \U and \x without hex digits: the whole file.
        for path in [r"C:\Tools\a.exe", r"C:\Users\a.exe", r"C:\xyz\a.exe"] {
            let file = ToolsFile::parse(&format!(
                "[[tool]]\nname = \"a\"\ncommand = \"{path} ${{input}}\"\n"
            ));
            let problem = file.problem.unwrap();
            assert!(
                problem.starts_with("Line 3: In \"…\", TOML reads \\ as the start of a code"),
                "{path}: {problem}"
            );
        }
        // \t, \n and the like it reads as codes: the tool says so.
        let file = ToolsFile::parse(
            "[[tool]]\nname = \"a\"\ncommand = \"C:\\\\Tools\\\\a.exe ${input}\"\n\
             output = \"C:\\tmp/${input.name}\"\n",
        );
        assert_eq!(file.problem, None);
        let problem = file.tools[0].problem.as_deref().unwrap();
        assert!(
            problem.starts_with("The output has \\t, which TOML reads as a code, not as \\ and t."),
            "{problem}"
        );
        assert!(!problem.contains("The command has"), "{problem}");
        // A name may use codes: it is no path.
        let file = ToolsFile::parse(
            "[[tool]]\nname = \"Upscale \\u00d72\"\ncommand = \"theia-tests-x ${input}\"\n",
        );
        assert_eq!(file.tools[0].name, "Upscale ×2");
        let problem = file.tools[0].problem.as_deref().unwrap_or("");
        assert!(problem.starts_with("Not found"), "{problem}");
        // '…', \\ and \" are what they look like.
        assert_eq!(escape_in(r#"'C:\tools\a.exe'"#), None);
        assert_eq!(escape_in(r#""\"C:\\Program Files\\a.exe\" x""#), None);
        assert_eq!(escape_in("\"\"\"a \\\n  b\"\"\""), None);
        assert_eq!(escape_in(r#""C:\new""#).as_deref(), Some(r"\n"));
    }

    #[test]
    fn only_a_start_writes_the_ready_made_file() {
        let folder = std::env::temp_dir().join(format!("theia-tools-{}", std::process::id()));
        let path = folder.join(FILE_NAME);
        let _ = std::fs::remove_dir_all(&folder);
        // A reload of a missing file has no tools, and writes nothing.
        let file = ToolsFile::load(path.clone());
        assert!(file.tools.is_empty() && file.problem.is_none());
        assert!(!path.exists());
        // At start, the ready-made file, folder and all.
        write_ready_made(&path);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), READY_MADE);
        assert_eq!(ToolsFile::load(path.clone()).tools.len(), 3);
        // Never over a file that is there.
        std::fs::write(&path, "# mine\n").unwrap();
        write_ready_made(&path);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# mine\n");
        // Deleted: a change, read as no tools.
        let file = ToolsFile::load(path.clone());
        std::fs::remove_file(&path).unwrap();
        assert!(file.changed());
        assert!(ToolsFile::load(path.clone()).tools.is_empty());
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_ready_made_tools_read_cleanly() {
        let file = ToolsFile::parse(READY_MADE);
        assert_eq!(file.problem, None);
        let names: Vec<&str> = file.tools.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "AVIF to keep",
                "Ultra HDR to share",
                "Ultra HDR, pick SDR white"
            ]
        );
        for tool in &file.tools {
            // hdrshot-cli or uv may be missing here; nothing else may be
            // wrong.
            if let Some(problem) = &tool.problem {
                assert!(
                    problem.starts_with("Not found: hdrshot-cli")
                        || problem.starts_with("Not found: uv"),
                    "{problem}"
                );
            }
            let input = Path::new("shots").join("a b.jxr");
            let Some(output) = output_for(tool, &input).unwrap() else {
                // The plugin names its files itself; it has to be one
                // Theia writes.
                let script = tool.command.split_whitespace().nth(3).unwrap();
                let name = script.strip_prefix("${plugins}/").unwrap();
                assert!(
                    crate::plugins::FILES.iter().any(|(file, _)| *file == name),
                    "{name}"
                );
                continue;
            };
            assert!(!same_file(&output, &input));
            assert!(output.to_string_lossy().contains("conversions-"));
            // hdrshot names its file from {name}: the image's stem, which
            // the output has to match for Compare to find it.
            assert!(tool.command.contains("--name {name} "), "{}", tool.command);
            assert_eq!(output.file_stem(), input.file_stem());
        }
    }

    #[test]
    fn programs_are_found_on_path_or_by_their_path() {
        let found = if cfg!(windows) {
            find_program("cmd")
        } else {
            find_program("sh")
        };
        let found = found.expect("the system's shell is on PATH");
        assert!(found.is_absolute());
        assert_eq!(find_program(found.to_str().unwrap()), Some(found.clone()));
        assert_eq!(find_program("no-such-program-for-theia-tests"), None);
    }
}
