//! External tools (FR-7.1 to FR-7.4; docs/PHASE1.md, step 8). A tool
//! is one command line in `tools.toml`, with `${input}`, `${output}` and
//! their parts filled in. A tool can also ask for whole numbers first
//! (step 10b), in the dialog of Theia's own plugins: each
//! `[[tool.setting]]` goes to the end of its command as `--key value`, and
//! `${key}` fills it in anywhere else. Anything more complex is a script
//! the command runs, so there are no steps or conditions here.
//!
//! `${plugins}` still names `plugins` in the config folder, where Theia
//! wrote its Python plugins before step 10b, so a tools file of that time
//! keeps working. Theia no longer writes there, and new tools files don't
//! mention it.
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

use theia_plugins::{Setting, Values};

use crate::accepts::Accepts;
use crate::temp_folder::Destination;

/// The tools file's name, in the config folder next to `library.txt`.
pub const FILE_NAME: &str = "tools.toml";

/// The file Theia writes when there is none (FR-7.4): hdrshot's AVIF
/// preset from docs/research/HDR_FINDINGS.md. It passes `--overwrite`
/// because hdrshot skips an output that exists and still exits with 0. Its
/// `--name` is a pattern that has to hold `{name}`, the image's name, so a
/// folder's files don't all get one name: the file is then the image's
/// stem and the format's extension, where `output` points. SDR JPEG,
/// Ultra HDR and SDR to HDR are Theia's own plugins, above the tools in the
/// menu, so the file has none of them (step 10b).
pub const READY_MADE: &str = r#"# Theia's tools: each runs on the image you're viewing, from More (T) in
# the image view or the library's right-click menu, after Theia's own
# plugins: SDR JPEG, Ultra HDR and SDR to HDR. Theia reads this file again
# when it changes.
#
# name      the name in the menus
# command   the program, then its arguments. No shell runs it: quotes keep
#           words together, and a filled-in path stays one argument.
# output    where it writes: Compare on the finished notice opens it, and
#           Theia never lets it be the image itself. A tool that names
#           its files itself needs none: it writes output=<path> lines
#           to the file named in the THEIA_RESULT environment variable.
# detached  true for apps with their own window: Theia starts them and
#           doesn't wait
# accepts   which images it takes, when not all of them: the menus grey it
#           on the others. A list, where one entry that fits is enough:
#             accepts = ["sdr"]               SDR images
#             accepts = ["hdr avif"]          HDR AVIF images
#             accepts = ["sdr", "hdr avif"]   both
#           An entry is sdr or hdr, a format (png, jpeg, webp, avif or
#           jxr), or both.
#
# In a command or an output:
#   ${input}       the image's full path
#   ${input.dir}   its folder
#   ${input.name}  its file name
#   ${input.stem}  its name without the extension
#   ${input.ext}   its extension, without the dot
#   ${output} and ${output.dir}, .name, .stem, .ext: the same for the output
#   $$             a $ sign
#
# A tool can ask for whole numbers before it runs, in the same dialog as
# Theia's own plugins: a [[tool.setting]] under it for each. Each goes to
# the end of the command as --key value, unless the command puts ${key}
# where it wants it, and ${key} in the output gives each value its own
# file:
#
#   [[tool]]
#   name = "Upscale"
#   command = "python C:/Scripts/upscale.py ${input} ${output}"
#   output = "${input.dir}/upscaled/${input.stem} x${scale}.png"
#
#   [[tool.setting]]
#   key = "scale"      # --scale, and ${scale}
#   label = "Scale"    # its name in the dialog
#   default = 2
#   min = 1
#   max = 4
#   step = 1           # what the arrow keys add; 1 when left out
#   unit = "×"         # left out for none
#   note = "How many times wider and taller"   # a line under it, or none
#
# For anything more, such as running several programs, write a script and
# run it from the command. To give it a terminal, open one in the command,
# as in
#   command = 'cmd /c start "" /wait python script.py ${input}'
# on Windows, or "konsole --separate -e python3 script.py ${input}" on KDE.
# Both wait for the script, so Theia knows when it ends.
#
# Write a Windows path in '...', as in command = 'C:\Tools\hdrshot-cli.exe
# ${input}': in "...", TOML reads \ as the start of a code, such as \t for
# a tab. Or write it with \\ or /.
#
# This one needs hdrshot-cli on PATH; otherwise give its full path.
# hdrshot names the file itself: {name}, without a $, is its own pattern
# for the image's name, so the output says where that file ends up.

[[tool]]
name = "AVIF to keep"
command = "hdrshot-cli --hdr --format avif --avif-quality 98 --overwrite -o ${output.dir} --name {name} ${input}"
output = "${input.dir}/conversions-avif/${input.stem}.avif"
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
    /// The images it takes: all of them, unless its `accepts` says which.
    pub accepts: Accepts,
    /// The line its `[[tool]]` starts on, counted from 1.
    pub line: Option<usize>,
    /// Why it can't run, such as a program not found.
    pub problem: Option<String>,
    /// The numbers it asks for first, from its `[[tool.setting]]`s.
    pub settings: Vec<Setting>,
    /// The built-in plugin that took its place, for a line of the
    /// ready-made file of step 8d that ran the Python plugin: the menus
    /// leave it out, and Settings says it can go.
    pub superseded: Option<&'static str>,
}

impl Tool {
    pub fn can_run(&self) -> bool {
        self.problem.is_none()
    }

    /// Whether the menus list it.
    pub fn is_listed(&self) -> bool {
        self.superseded.is_none()
    }

    /// Whether it asks for settings first, in the dialog.
    pub fn asks(&self) -> bool {
        !self.settings.is_empty()
    }

    /// Its settings as a page, as the dialog shows them.
    pub fn page(&self) -> theia_plugins::Page {
        theia_plugins::Page::new(self.settings.clone())
    }

    /// Why Settings shows it without the menus listing it.
    pub fn superseded_note(&self) -> Option<String> {
        self.superseded.map(|plugin| {
            format!(
                "Theia has {plugin} built in now, above your tools in the menus, so this line \
                 is left out. It can go."
            )
        })
    }
}

/// The Python plugins of step 8d whose lines the built-in plugins replace:
/// a word of the command, and the plugin.
const SUPERSEDED: &[(&str, &str)] = &[
    ("${plugins}/sdr_jpeg.py", theia_plugins::sdr_jpeg::NAME),
    (
        "${plugins}/hdrshot_ultra_hdr.py",
        theia_plugins::ultra_hdr::NAME,
    ),
];

/// Which tool of the file a menu's row or the dialog means, wherever edits
/// to the file move it: the one with this name, which its remembered
/// settings go by too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolId {
    pub name: String,
    /// Several tools may share a name: which of them it is, and of how
    /// many. When that number changes, nothing says which is which, so each
    /// counts as gone.
    which: usize,
    of: usize,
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

    /// The id of the tool at `index`.
    pub fn id(&self, index: usize) -> ToolId {
        let name = &self.tools[index].name;
        let sharing = |tools: &[Tool]| tools.iter().filter(|tool| tool.name == *name).count();
        ToolId {
            name: name.clone(),
            which: sharing(&self.tools[..index]),
            of: sharing(&self.tools),
        }
    }

    /// The tool `id` means, or `None` when it has gone from the file.
    pub fn get(&self, id: &ToolId) -> Option<&Tool> {
        let index = (0..self.tools.len()).find(|index| self.id(*index) == *id)?;
        self.tools.get(index)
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
pub fn line_of(text: &str, offset: usize) -> usize {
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

/// The keys a tool's table can have.
const TOOL_KEYS: &[&str] = &[
    "name", "command", "output", "detached", "accepts", "setting",
];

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
    let accepts = match table.get("accepts").map(Accepts::read) {
        None => Accepts::default(),
        Some(Ok(accepts)) => accepts,
        Some(Err(problem)) => {
            problems.push(problem);
            Accepts::default()
        }
    };
    for (key, _) in table.iter() {
        if !TOOL_KEYS.contains(&key) {
            let at = table
                .key(key)
                .and_then(toml_edit::Key::span)
                .map(|span| format!(" on line {}", line_of(text, span.start)))
                .unwrap_or_default();
            problems.push(format!(
                "Unknown key “{key}”{at}: a tool has name, command, output, detached, accepts \
                 and [[tool.setting]]s."
            ));
        }
    }
    let settings = match table.get("setting") {
        None => Vec::new(),
        Some(toml_edit::Item::ArrayOfTables(array)) => {
            let mut settings: Vec<Setting> = Vec::new();
            for setting in array.iter() {
                match read_setting(setting, text, &settings) {
                    Ok(setting) => settings.push(setting),
                    Err(problem) => problems.push(problem),
                }
            }
            settings
        }
        Some(_) => {
            problems.push("Each setting has to be a [[tool.setting]] table.".to_owned());
            Vec::new()
        }
    };
    let name = name.filter(|name| !name.trim().is_empty());
    if name.is_none() {
        problems.push("It has no name.".to_owned());
    }
    let command = command.unwrap_or_default();
    let superseded = SUPERSEDED
        .iter()
        .find(|(word, _)| command.split_whitespace().any(|part| part == *word))
        .map(|(_, plugin)| *plugin);
    if command.trim().is_empty() {
        problems.push("It has no command.".to_owned());
    } else if let Err(problem) = check(&command, output.as_deref(), &settings) {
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
        accepts,
        line,
        problem: (!problems.is_empty()).then(|| problems.join(" ")),
        settings,
        superseded,
    }
}

/// The keys a setting's table can have.
const SETTING_KEYS: &[&str] = &[
    "key", "label", "default", "min", "max", "step", "unit", "note",
];

/// One `[[tool.setting]]`, checked, after the tool's `earlier` ones.
fn read_setting(
    table: &toml_edit::Table,
    text: &str,
    earlier: &[Setting],
) -> Result<Setting, String> {
    let at = table
        .span()
        .map(|span| format!(" on line {}", line_of(text, span.start)))
        .unwrap_or_default();
    let fail = |what: String| Err(format!("The setting{at} {what}"));
    for (key, _) in table.iter() {
        if !SETTING_KEYS.contains(&key) {
            return fail(format!(
                "has an unknown key “{key}”: a setting has key, label, default, min, max, \
                 step, unit and note."
            ));
        }
    }
    let text_of = |key: &str| -> Result<Option<String>, String> {
        match table.get(key) {
            None => Ok(None),
            Some(item) => item
                .as_str()
                .map(|value| Some(value.to_owned()))
                .ok_or_else(|| format!("The setting{at} has a {key} that isn't text in quotes.")),
        }
    };
    let number = |key: &str| -> Result<Option<i64>, String> {
        match table.get(key) {
            None => Ok(None),
            Some(item) => item
                .as_integer()
                .map(Some)
                .ok_or_else(|| format!("The setting{at} has a {key} that isn't a whole number.")),
        }
    };
    let Some(key) = text_of("key")? else {
        return fail("has no key.".to_owned());
    };
    let well_formed = key.starts_with(|c: char| c.is_ascii_lowercase())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !well_formed {
        return fail(format!(
            "has the key “{key}”: a key is lowercase letters, digits and _, starting with a letter."
        ));
    }
    if ["input", "output", "plugins"].contains(&key.as_str()) {
        return fail(format!("can't have the key {key}: ${{{key}}} is Theia's."));
    }
    if earlier.iter().any(|setting| setting.key == key) {
        return fail(format!("has the key {key}, which an earlier one has."));
    }
    let (Some(min), Some(max)) = (number("min")?, number("max")?) else {
        return fail(format!("{key} needs a min and a max."));
    };
    if min >= max {
        return fail(format!("{key} has a min that isn't below its max."));
    }
    let default = number("default")?.unwrap_or(min);
    if !(min..=max).contains(&default) {
        return fail(format!("{key} has a default outside {min} to {max}."));
    }
    let step = number("step")?.unwrap_or(1);
    if step < 1 || step > max - min {
        return fail(format!(
            "{key} has a step that isn't from 1 to {}.",
            max - min
        ));
    }
    let label = text_of("label")?.unwrap_or_else(|| key.clone());
    let mut setting =
        Setting::new(&key, &label, default, min, max).steps(step, (step * 10).min(max - min));
    if let Some(unit) = text_of("unit")? {
        setting = setting.unit(&unit);
    }
    if let Some(note) = text_of("note")? {
        setting = setting.note(&note);
    }
    Ok(setting)
}

/// The problems a command has whatever the image: quotes, placeholders, an
/// output it uses without having one, and a program that isn't there.
fn check(command: &str, output: Option<&str>, settings: &[Setting]) -> Result<(), String> {
    let keys = keys(settings);
    let words = split(command).map_err(|error| error.to_string())?;
    for word in &words {
        for placeholder in placeholders(word, &keys).map_err(|error| error.to_string())? {
            if placeholder.base == Base::Output && output.is_none() {
                return Err(format!(
                    "The command uses ${{{}}}, but the tool has no output.",
                    placeholder.text
                ));
            }
        }
    }
    if let Some(output) = output {
        for placeholder in placeholders(output, &keys).map_err(|error| error.to_string())? {
            if placeholder.base == Base::Output {
                return Err("The output can't use ${output}: it names it.".to_owned());
            }
        }
    }
    let program = &words[0];
    if placeholders(program, &keys).is_ok_and(|found| found.is_empty()) {
        program_path(program)?;
    }
    Ok(())
}

/// A command's program by its full path, or what Settings and the run say
/// when it isn't there.
fn program_path(program: &str) -> Result<PathBuf, String> {
    find_program(program).ok_or_else(|| {
        if Path::new(program).components().count() > 1 {
            format!("Not found: {program}")
        } else {
            format!("Not found: {program} isn't on PATH. Give its full path.")
        }
    })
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
    /// The folder of the Python plugins before step 10b, with no parts.
    Plugins,
    /// One of the tool's settings, by the text between the braces.
    Setting,
}

/// The keys of a tool's settings, which `${key}` fills in.
fn keys(settings: &[Setting]) -> Vec<&str> {
    settings
        .iter()
        .map(|setting| setting.key.as_str())
        .collect()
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
    /// `${plugins}` without a config folder.
    NoPlugins,
}

impl fmt::Display for FillError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(name) => write!(
                f,
                "Unknown placeholder ${{{name}}}: there are input and output, with .dir, .name, \
                 .stem and .ext, and the keys of the tool's settings."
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
fn pieces<'a>(word: &'a str, keys: &[&str]) -> Result<Vec<Piece<'a>>, FillError> {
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
            pieces.push(Piece::Placeholder(placeholder(&inside[..end], keys)?));
            rest = &inside[end + 1..];
        } else {
            pieces.push(Piece::Text(&rest[..=at]));
            rest = after;
        }
    }
    pieces.push(Piece::Text(rest));
    Ok(pieces)
}

fn placeholder(text: &str, keys: &[&str]) -> Result<Placeholder, FillError> {
    let unknown = || FillError::Unknown(text.to_owned());
    if keys.contains(&text) {
        return Ok(Placeholder {
            base: Base::Setting,
            part: Part::Path,
            text: text.to_owned(),
        });
    }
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

fn placeholders(word: &str, keys: &[&str]) -> Result<Vec<Placeholder>, FillError> {
    Ok(pieces(word, keys)?
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Placeholder(placeholder) => Some(placeholder),
            _ => None,
        })
        .collect())
}

/// `plugins` in the config folder, which `${plugins}` names.
fn plugins_folder() -> Option<PathBuf> {
    crate::dirs::config_dir().map(|dir| dir.join("plugins"))
}

/// The paths and values a command's placeholders are filled from.
#[derive(Clone, Copy, Debug)]
pub struct Paths<'a> {
    pub input: &'a Path,
    pub output: Option<&'a Path>,
    /// `plugins` in the config folder, for `${plugins}`.
    pub plugins: Option<&'a Path>,
    /// The tool's settings, by key, as chosen in the dialog.
    pub values: &'a Values,
}

/// No settings, for a tool that asks for none.
pub static NO_VALUES: Values = Values::new();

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
    let keys: Vec<&str> = paths.values.keys().map(String::as_str).collect();
    for piece in pieces(word, &keys)? {
        match piece {
            Piece::Text(text) => filled.push(text),
            Piece::Dollar => filled.push("$"),
            Piece::Placeholder(placeholder) => {
                let path = match placeholder.base {
                    Base::Input => paths.input,
                    Base::Output => paths.output.ok_or(FillError::NoOutput)?,
                    Base::Plugins => paths.plugins.ok_or(FillError::NoPlugins)?,
                    Base::Setting => {
                        filled.push(paths.values[&placeholder.text].to_string());
                        any = true;
                        continue;
                    }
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

/// A program by its full path, or a name found on PATH, as the built-in
/// plugins find hdrshot.
pub use theia_plugins::programs::find as find_program;

/// A tool made ready to run on one image.
#[derive(Clone, Debug, PartialEq)]
pub struct Prepared {
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub input: PathBuf,
    /// Where it writes, for a tool that names its output.
    pub destination: Option<Destination>,
    pub detached: bool,
}

/// Why the tool can't write to the temporary folder, as the dialog says
/// it; `None` when it can. Its output has to move there through its
/// command's `${output}`, and Theia has to wait for it, so Keep can move
/// the file back.
pub fn temp_blocked(tool: &Tool) -> Option<String> {
    let name = &tool.name;
    if tool.output.is_none() {
        return Some(format!(
            "{name} names its own files, so they go where its command puts them."
        ));
    }
    if tool.detached {
        return Some(format!(
            "{name} opens in its own window and Theia doesn't wait for it, so it writes \
             where its output says."
        ));
    }
    let keys = keys(&tool.settings);
    let uses_output = split(&tool.command).unwrap_or_default().iter().any(|word| {
        placeholders(word, &keys)
            .unwrap_or_default()
            .iter()
            .any(|placeholder| placeholder.base == Base::Output)
    });
    (!uses_output).then(|| {
        format!(
            "{name}'s command doesn't use ${{output}}, so its file goes where the command says."
        )
    })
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

/// The tool's settings at `chosen`, each kept in its range, or at its
/// default where `chosen` has none. Keys it doesn't ask for are left out.
fn values_for(tool: &Tool, chosen: &Values) -> Values {
    tool.page().start(|key| chosen.get(key).copied())
}

/// The flags its settings add at the end of its command, `--key value`
/// each, but for those the command puts in place itself with `${key}`.
pub fn added_flags(tool: &Tool, values: &Values) -> Vec<String> {
    let placed: Vec<String> = split(&tool.command)
        .unwrap_or_default()
        .iter()
        .flat_map(|word| placeholders(word, &keys(&tool.settings)).unwrap_or_default())
        .filter(|placeholder| placeholder.base == Base::Setting)
        .map(|placeholder| placeholder.text)
        .collect();
    tool.settings
        .iter()
        .filter(|setting| !placed.contains(&setting.key))
        .flat_map(|setting| {
            let value = values.get(&setting.key).copied().unwrap_or(setting.default);
            [setting.flag(), value.to_string()]
        })
        .collect()
}

/// The output's path for an image: the tool's output with the input's
/// parts and the settings filled in, relative to the image's folder.
pub fn output_for(tool: &Tool, input: &Path, chosen: &Values) -> Result<Option<PathBuf>, String> {
    let Some(template) = &tool.output else {
        return Ok(None);
    };
    let plugins = plugins_folder();
    let values = values_for(tool, chosen);
    let paths = Paths {
        input,
        output: None,
        plugins: plugins.as_deref(),
        values: &values,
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

/// The words of the tool's command for `input`, its program first, each
/// with whether it was filled in. The flags its settings add come last, and
/// count as filled in, as a placeholder does.
fn filled_words(
    tool: &Tool,
    input: &Path,
    output: Option<&Path>,
    chosen: &Values,
) -> Result<Vec<(OsString, bool)>, String> {
    let plugins = plugins_folder();
    let values = values_for(tool, chosen);
    let paths = Paths {
        input,
        output,
        plugins: plugins.as_deref(),
        values: &values,
    };
    let words = split(&tool.command).map_err(|error| error.to_string())?;
    let mut filled = Vec::with_capacity(words.len());
    for word in &words {
        filled.push(fill(word, paths).map_err(|error| error.to_string())?);
    }
    let flags = added_flags(tool, &values);
    filled.extend(flags.into_iter().map(|flag| (OsString::from(flag), true)));
    Ok(filled)
}

/// The tool for `input` at the settings `chosen`: its command filled in,
/// its program found and its output checked. With `temp`, the temporary
/// folder, its output goes there instead, when the tool can write there
/// ([`temp_blocked`]). It refuses to run when the output, or where Keep
/// would move it, is the image itself.
pub fn prepare(
    tool: &Tool,
    input: &Path,
    chosen: &Values,
    temp: Option<&Path>,
) -> Result<Prepared, String> {
    if let Some(problem) = &tool.problem {
        return Err(problem.clone());
    }
    let temp = temp.filter(|_| temp_blocked(tool).is_none());
    let destination =
        output_for(tool, input, chosen)?.map(|next| Destination::new(next, temp, input));
    if let Some(path) = destination.as_ref().and_then(|to| to.over_image(input)) {
        return Err(format!(
            "Its output is the image itself, {}. Theia never lets a tool write over it.",
            path.display()
        ));
    }
    let output = destination.as_ref().map(|to| to.output.as_path());
    let mut args = filled_words(tool, input, output, chosen)?;
    let (program, _) = args.remove(0);
    Ok(Prepared {
        name: tool.name.clone(),
        program: program_path(&program.to_string_lossy())?,
        args: args.into_iter().map(|(arg, _)| arg).collect(),
        input: input.to_owned(),
        destination,
        detached: tool.detached,
    })
}

/// What the tool's command becomes for `input`, at the settings `chosen`,
/// for Settings.
pub fn preview(tool: &Tool, input: &Path, chosen: &Values) -> Result<Preview, String> {
    let output = output_for(tool, input, chosen)?;
    let mut args = filled_words(tool, input, output.as_deref(), chosen)?;
    let (program, _) = args.remove(0);
    Ok(Preview {
        program: program_path(&program.to_string_lossy()),
        args: args
            .into_iter()
            .map(|(arg, filled)| (arg.to_string_lossy().into_owned(), filled))
            .collect(),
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
            values: &NO_VALUES,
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
            accepts: Accepts::default(),
            line: None,
            problem: None,
            settings: Vec::new(),
            superseded: None,
        };
        let preview = preview(&tool, input, &NO_VALUES).unwrap();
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
            accepts: Accepts::default(),
            line: None,
            problem: None,
            settings: Vec::new(),
            superseded: None,
        };
        let refused = |output: &str| {
            let tool = tool(output);
            let output = output_for(&tool, input, &NO_VALUES).unwrap().unwrap();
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
            output_for(&tool("out/${input.stem}.avif"), input, &NO_VALUES).unwrap(),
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
        assert_eq!(ToolsFile::load(path.clone()).tools.len(), 1);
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
        assert_eq!(names, ["AVIF to keep"]);
        for tool in &file.tools {
            // hdrshot-cli may be missing here; nothing else may be wrong.
            if let Some(problem) = &tool.problem {
                assert!(problem.starts_with("Not found: hdrshot-cli"), "{problem}");
            }
            let input = Path::new("shots").join("a b.jxr");
            let output = output_for(tool, &input, &NO_VALUES).unwrap().unwrap();
            assert!(!same_file(&output, &input));
            assert!(output.to_string_lossy().contains("conversions-"));
            // hdrshot names its file from {name}: the image's stem, which
            // the output has to match for Compare to find it.
            assert!(tool.command.contains("--name {name} "), "{}", tool.command);
            assert_eq!(output.file_stem(), input.file_stem());
        }
        // The example in its comments reads too, as a tool that asks.
        let example: String = READY_MADE
            .lines()
            .skip_while(|line| !line.starts_with("#   [[tool]]"))
            .take_while(|line| *line == "#" || line.starts_with("#   "))
            .map(|line| format!("{}\n", line.strip_prefix("#   ").unwrap_or("")))
            .collect();
        let file = ToolsFile::parse(&example);
        assert_eq!(file.problem, None, "{example}");
        let upscale = &file.tools[0];
        assert_eq!(upscale.settings.len(), 1, "{example}");
        assert_eq!(upscale.settings[0].with_unit(2), "2×");
        // So do its examples of accepts, which say what each means.
        let mut examples = 0;
        for line in READY_MADE.lines() {
            let line = line.trim_start_matches(['#', ' ']);
            let Some((list, means)) = line
                .strip_prefix("accepts = ")
                .and_then(|line| line.split_once(']'))
            else {
                continue;
            };
            examples += 1;
            let tool = tool_that(&format!("accepts = {list}]"));
            assert_eq!(tool.problem, None, "{line}");
            let only_for = tool.accepts.only_for().unwrap();
            let means = means
                .trim()
                .replace("both", "SDR images and HDR AVIF images");
            assert_eq!(only_for, format!("Only for {means}"));
        }
        assert_eq!(examples, 3);
    }

    /// A tool this machine can run, with more lines.
    fn tool_that(lines: &str) -> Tool {
        let exe = std::env::current_exe().unwrap();
        let text = format!(
            "[[tool]]\nname = \"Upscale\"\ncommand = '\"{}\" ${{input}}'\n{lines}\n",
            exe.display()
        );
        ToolsFile::parse(&text).tools.remove(0)
    }

    /// A tool takes every image unless its accepts line says which. A wrong
    /// line is the tool's problem, and it doesn't run until it is fixed.
    #[test]
    fn a_tool_says_which_images_it_takes() {
        assert_eq!(tool_that("").accepts, Accepts::default());
        let sdr = tool_that("accepts = [\"SDR\"]");
        assert_eq!(sdr.problem, None);
        assert_eq!(sdr.accepts, Accepts::sdr());
        let wrong = tool_that("accepts = [\"tiff\"]");
        assert_eq!(
            wrong.problem.as_deref(),
            Some("accepts has “tiff”, which isn't sdr, hdr, png, jpeg, webp, avif or jxr.")
        );
        let typo = tool_that("accept = [\"sdr\"]");
        assert_eq!(
            typo.problem.as_deref(),
            Some(
                "Unknown key “accept” on line 4: a tool has name, command, output, detached, \
                 accepts and [[tool.setting]]s."
            )
        );
    }

    /// A tool's settings: read and checked, filled in for ${key}, and
    /// added to the end of the command as --key value unless the command
    /// places them itself.
    #[test]
    fn a_tool_asks_for_settings() {
        let exe = std::env::current_exe().unwrap();
        let file = ToolsFile::parse(&format!(
            r#"
[[tool]]
name = "Upscale"
command = '"{}" ${{input}} --model m ${{output}}'
output = "${{input.dir}}/upscaled/${{input.stem}} x${{scale}}.png"

[[tool.setting]]
key = "scale"
label = "Scale"
default = 2
min = 1
max = 4
unit = "×"

[[tool.setting]]
key = "denoise_level"
default = 50
min = 0
max = 100
step = 5
note = "How much noise goes"

[[tool]]
name = "Places it"
command = '"{}" --strength=${{strength}} ${{input}}'

[[tool.setting]]
key = "strength"
min = 0
max = 10
"#,
            exe.display(),
            exe.display()
        ));
        assert_eq!(file.problem, None);
        let upscale = &file.tools[0];
        assert!(upscale.can_run(), "{:?}", upscale.problem);
        assert!(upscale.asks());
        let denoise = &upscale.settings[1];
        assert_eq!(
            (denoise.label.as_str(), denoise.step, denoise.big_step),
            ("denoise_level", 5, 50)
        );
        assert_eq!(denoise.note.as_deref(), Some("How much noise goes"));
        let input = std::path::absolute(Path::new("shots").join("a.jxr")).unwrap();
        // Out of range is kept in range; missing is the default.
        let chosen = Values::from([("scale".to_owned(), 9)]);
        let prepared = prepare(upscale, &input, &chosen, None).unwrap();
        let next = prepared.destination.clone().unwrap();
        assert_eq!(next.output.file_name().unwrap(), "a x4.png");
        assert_eq!(next.keep_to, None);
        // In the temporary folder, under the image's folder's name; Keep
        // moves it to where it would have been.
        let root = std::path::absolute(Path::new("temp").join("Theia")).unwrap();
        let trial = prepare(upscale, &input, &chosen, Some(&root)).unwrap();
        let trial_output = root.join("shots").join("upscaled").join("a x4.png");
        let expected = Destination {
            output: trial_output.clone(),
            keep_to: Some(next.output),
        };
        assert_eq!(trial.destination, Some(expected));
        // The command's ${output}, after ${input}, --model and m.
        assert_eq!(Path::new(&trial.args[3]), trial_output);
        let args: Vec<String> = prepared
            .args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            &args[args.len() - 4..],
            ["--scale", "4", "--denoise-level", "50"]
        );
        let preview = preview(upscale, &input, &chosen).unwrap();
        assert_eq!(preview.args.last(), Some(&("50".to_owned(), true)));

        // A setting the command places itself isn't added again.
        let places = &file.tools[1];
        assert!(places.can_run(), "{:?}", places.problem);
        let prepared = prepare(places, &input, &NO_VALUES, None).unwrap();
        assert_eq!(prepared.args[0], "--strength=0");
        assert_eq!(prepared.args.len(), 2);
        // With no output it can't go to the temporary folder.
        assert_eq!(
            prepare(places, &input, &NO_VALUES, Some(&root)).unwrap(),
            prepared
        );
    }

    /// Only a tool whose command takes its output from `${output}`, and
    /// that Theia waits for, can write to the temporary folder.
    #[test]
    fn some_tools_cant_write_to_the_temporary_folder() {
        let file = ToolsFile::parse(
            r#"
[[tool]]
name = "Upscale"
command = "theia-tests-x ${input} ${output.dir}"
output = "${input.dir}/upscaled/${input.stem}.png"

[[tool]]
name = "Enhance"
command = "theia-tests-x ${input}"

[[tool]]
name = "Spelled out"
command = "theia-tests-x -o ${input.dir}/out ${input}"
output = "${input.dir}/out/${input.stem}.png"

[[tool]]
name = "Krita"
command = "theia-tests-x ${output}"
output = "${input.dir}/edits/${input.stem}.png"
detached = true
"#,
        );
        let blocked: Vec<Option<String>> = file.tools.iter().map(temp_blocked).collect();
        assert_eq!(
            blocked,
            [
                None,
                Some(
                    "Enhance names its own files, so they go where its command puts them."
                        .to_owned()
                ),
                Some(
                    "Spelled out's command doesn't use ${output}, so its file goes where the \
                     command says."
                        .to_owned()
                ),
                Some(
                    "Krita opens in its own window and Theia doesn't wait for it, so it writes \
                     where its output says."
                        .to_owned()
                ),
            ]
        );
    }

    #[test]
    fn settings_say_what_is_wrong_with_them() {
        let problem = |setting: &str| {
            let file = ToolsFile::parse(&format!(
                "[[tool]]\nname = \"t\"\ncommand = \"theia-tests-x ${{input}}\"\n\n\
                 [[tool.setting]]\n{setting}\n"
            ));
            file.tools[0].problem.clone().unwrap_or_default()
        };
        assert!(problem("min = 0\nmax = 1").contains("has no key"));
        assert!(problem("key = \"Scale\"\nmin = 0\nmax = 1").contains("lowercase"));
        assert!(problem("key = \"input\"\nmin = 0\nmax = 1").contains("Theia's"));
        assert!(problem("key = \"a\"\nmax = 1").contains("needs a min and a max"));
        assert!(problem("key = \"a\"\nmin = 2\nmax = 1").contains("isn't below its max"));
        assert!(problem("key = \"a\"\nmin = 0\nmax = 4\ndefault = 5").contains("outside 0 to 4"));
        assert!(problem("key = \"a\"\nmin = 0\nmax = 4\nstep = 0").contains("step"));
        assert!(problem("key = \"a\"\nmin = 0.5\nmax = 4").contains("whole number"));
        assert!(problem("key = \"a\"\nmin = 0\nmax = 4\nlog = true").contains("unknown key “log”"));
        // ${key} names only a setting the tool has.
        let file = ToolsFile::parse(
            "[[tool]]\nname = \"t\"\ncommand = \"theia-tests-x ${input} ${scale}\"\n",
        );
        assert!(
            file.tools[0]
                .problem
                .as_deref()
                .unwrap()
                .contains("Unknown placeholder ${scale}")
        );
    }

    /// The lines of the ready-made file of step 8d that ran the Python
    /// plugins: left out of the menus, with a note in Settings.
    #[test]
    fn the_python_plugins_lines_give_way_to_the_built_in_ones() {
        let file = ToolsFile::parse(
            "[[tool]]\nname = \"SDR JPEG\"\ncommand = \"uv run --script ${plugins}/sdr_jpeg.py ${input}\"\n\n\
             [[tool]]\nname = \"Ultra HDR, pick SDR white\"\n\
             command = \"uv run --script ${plugins}/hdrshot_ultra_hdr.py ${input}\"\n\n\
             [[tool]]\nname = \"Mine\"\ncommand = \"uv run --script C:/mine/sdr_jpeg.py ${input}\"\n",
        );
        let superseded: Vec<Option<&str>> = file.tools.iter().map(|tool| tool.superseded).collect();
        assert_eq!(superseded, [Some("SDR JPEG"), Some("Ultra HDR"), None]);
        assert!(!file.tools[0].is_listed());
        assert_eq!(
            file.tools[1].superseded_note().unwrap(),
            "Theia has Ultra HDR built in now, above your tools in the menus, so this line is \
             left out. It can go."
        );
    }

    #[test]
    fn an_id_never_means_another_tool() {
        let read = |tools: &[(&str, &str)]| {
            let tool = |(name, command): &(&str, &str)| {
                format!("[[tool]]\nname = \"{name}\"\ncommand = \"{command}\"\n")
            };
            ToolsFile::parse(&tools.iter().map(tool).collect::<String>())
        };
        let found = |after: &[(&str, &str)], id: &ToolId| {
            read(after).get(id).map(|tool| tool.command.clone())
        };

        let sharpen = read(&[("Upscale", "up"), ("Sharpen", "sharp")]).id(1);
        for (after, command) in [
            // Another tool added above it, or the two in another order.
            (
                &[("New", "new"), ("Upscale", "up"), ("Sharpen", "sharp")][..],
                Some("sharp"),
            ),
            (&[("Sharpen", "sharp"), ("Upscale", "up")], Some("sharp")),
            // Its command edited, its name, or all of it taken out.
            (
                &[("Upscale", "up"), ("Sharpen", "sharper")],
                Some("sharper"),
            ),
            (&[("Upscale", "up"), ("Sharpen more", "sharp")], None),
            (&[("Upscale", "up")], None),
        ] {
            assert_eq!(found(after, &sharpen).as_deref(), command, "{after:?}");
        }

        // Two of one name are told apart until one comes or goes.
        let twins = [("Upscale", "x2"), ("Upscale", "x4")];
        let ids = [0, 1].map(|index| read(&twins).id(index));
        for (id, command) in ids.iter().zip(["x2", "x4"]) {
            assert_eq!(found(&twins, id).as_deref(), Some(command));
            let above = [&[("New", "new")], &twins[..]].concat();
            assert_eq!(found(&above, id).as_deref(), Some(command));
            assert_eq!(found(&twins[1..], id), None);
            let third = [&[("Upscale", "x8")], &twins[..]].concat();
            assert_eq!(found(&third, id), None);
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
