//! Theia's own plugins in the viewer (FR-7.5, step 10b): SDR JPEG, Ultra
//! HDR and SDR to HDR, above the tools in the menus. Each asks for its
//! settings in a dialog (views/dialog.rs) and runs on a worker thread
//! (runs.rs); the work itself is `theia-plugins`', which `theia-cli` runs
//! too. This holds what the dialog needs from outside the window: the
//! file each writes, the work it runs, and the `theia-cli` line Copy
//! command gives.

use std::path::{Path, PathBuf};

use theia_plugins::{DEFAULT_NAME, Page, Values, programs, sdr_jpeg, sdr_to_hdr, ultra_hdr};

use crate::accepts::Accepts;
use crate::remembered::Remembered;
use crate::runs::Work;

/// One of Theia's own plugins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plugin {
    SdrJpeg,
    UltraHdr,
    SdrToHdr,
}

impl Plugin {
    /// In the menus' order, numbered 1 to 3.
    pub const ALL: [Self; 3] = [Self::SdrJpeg, Self::UltraHdr, Self::SdrToHdr];

    pub const fn name(self) -> &'static str {
        match self {
            Self::SdrJpeg => sdr_jpeg::NAME,
            Self::UltraHdr => ultra_hdr::NAME,
            Self::SdrToHdr => sdr_to_hdr::NAME,
        }
    }

    /// Its `theia-cli` command, and its section in plugins.toml.
    pub const fn command(self) -> &'static str {
        match self {
            Self::SdrJpeg => sdr_jpeg::KEY,
            Self::UltraHdr => ultra_hdr::KEY,
            Self::SdrToHdr => sdr_to_hdr::KEY,
        }
    }

    /// The folder next to the image that its files go into.
    pub const fn folder(self) -> &'static str {
        match self {
            Self::SdrJpeg => sdr_jpeg::FOLDER,
            Self::UltraHdr => ultra_hdr::FOLDER,
            Self::SdrToHdr => sdr_to_hdr::FOLDER,
        }
    }

    /// The images it converts, as `accepts` says for a tool. It refuses the
    /// others itself too, once it has read one.
    pub fn accepts(self) -> Accepts {
        match self {
            Self::SdrJpeg | Self::UltraHdr => Accepts::hdr(),
            Self::SdrToHdr => Accepts::sdr(),
        }
    }

    /// What its dialog asks for.
    pub fn page(self) -> Page {
        match self {
            Self::SdrJpeg => sdr_jpeg::page(),
            Self::UltraHdr => ultra_hdr::page(),
            Self::SdrToHdr => sdr_to_hdr::page(),
        }
    }

    /// Where the dialog's values start: those last chosen, kept in range.
    pub fn start(self, remembered: &Remembered) -> Values {
        self.page()
            .start(|key| remembered.number(self.command(), key))
    }

    /// The file it writes for `input` at `values`.
    pub fn output(self, input: &Path, values: &Values) -> PathBuf {
        match self {
            Self::SdrJpeg => sdr_jpeg::output(
                input,
                None,
                DEFAULT_NAME,
                &sdr_jpeg::Settings::from_values(values),
            ),
            Self::UltraHdr => ultra_hdr::output(
                input,
                None,
                DEFAULT_NAME,
                &ultra_hdr::Settings::from_values(values),
            ),
            Self::SdrToHdr => sdr_to_hdr::output(
                input,
                None,
                DEFAULT_NAME,
                &sdr_to_hdr::Settings::from_values(values),
            ),
        }
    }

    /// The work that writes `output` from `input`.
    pub fn work(self, input: &Path, output: &Path, values: &Values) -> Work {
        let (input, output) = (input.to_owned(), output.to_owned());
        match self {
            Self::SdrJpeg => {
                let settings = sdr_jpeg::Settings::from_values(values);
                Box::new(move |job| sdr_jpeg::convert(&input, &output, &settings, job))
            }
            Self::UltraHdr => {
                let settings = ultra_hdr::Settings::from_values(values);
                Box::new(move |job| ultra_hdr::convert(&input, &output, &settings, job))
            }
            Self::SdrToHdr => {
                let settings = sdr_to_hdr::Settings::from_values(values);
                Box::new(move |job| sdr_to_hdr::convert(&input, &output, &settings, job))
            }
        }
    }
}

/// How Copy command starts its line: `theia-cli` when it is on PATH, or
/// else the one next to Theia, by its full path.
pub fn cli_program() -> String {
    if programs::find("theia-cli").is_some() {
        return "theia-cli".to_owned();
    }
    let beside = std::env::current_exe().ok().and_then(|exe| {
        let name = if cfg!(windows) {
            "theia-cli.exe"
        } else {
            "theia-cli"
        };
        let path = exe.parent()?.join(name);
        path.is_file().then_some(path)
    });
    match beside {
        Some(path) => program_word(&path.to_string_lossy(), cfg!(windows)),
        None => "theia-cli".to_owned(),
    }
}

/// The `theia-cli` line that converts `input` as the dialog would, for
/// the terminal: PowerShell on Windows, sh elsewhere. Give it a folder in
/// place of the image to convert the whole folder.
pub fn command_line(
    cli: &str,
    plugin: Plugin,
    page: &Page,
    values: &Values,
    input: &Path,
) -> String {
    let windows = cfg!(windows);
    let mut words = vec![cli.to_owned(), plugin.command().to_owned()];
    words.extend(page.flags(values));
    words.push(quote(&input.to_string_lossy(), windows));
    words.join(" ")
}

/// A program's path as the first word: in PowerShell a quoted one needs
/// `&` before it to run.
fn program_word(path: &str, windows: bool) -> String {
    let quoted = quote(path, windows);
    if windows && quoted != path {
        format!("& {quoted}")
    } else {
        quoted
    }
}

/// `text` as one word for the shell: as it is when that is safe, else in
/// quotes. On Windows "…", as Explorer's Copy as path gives, or '…' when
/// the text has what PowerShell reads inside "…": $, ` and the quotes
/// that end it. Elsewhere '…', with ' written as '\''.
///
/// A comma is never safe, as PowerShell makes a list of `a,b`, nor is a
/// backslash outside Windows, where sh drops it.
pub fn quote(text: &str, windows: bool) -> String {
    let safe = if windows { "-_./\\:=+" } else { "-_./:=+" };
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || safe.contains(c));
    if plain {
        return text.to_owned();
    }
    if windows {
        // PowerShell takes “ ” „ for " and ‘ ’ ‚ ‛ for ', and in '…' a
        // quote written twice is one.
        if text.contains(['"', '$', '`', '“', '”', '„']) {
            let mut quoted = String::from("'");
            for c in text.chars() {
                quoted.push(c);
                if matches!(c, '\'' | '‘' | '’' | '‚' | '‛') {
                    quoted.push(c);
                }
            }
            quoted.push('\'');
            quoted
        } else {
            format!("\"{text}\"")
        }
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_command_quotes_for_the_terminal() {
        assert_eq!(quote(r"D:\Shots\a.jxr", true), r"D:\Shots\a.jxr");
        assert_eq!(
            quote(r"D:\Pictures\NVIDIA\Cyberpunk 2077\shot.jxr", true),
            r#""D:\Pictures\NVIDIA\Cyberpunk 2077\shot.jxr""#
        );
        assert_eq!(quote(r"D:\$it's\a.jxr", true), r"'D:\$it''s\a.jxr'");
        // A comma would make a list in PowerShell.
        assert_eq!(
            quote(r"D:\Shots\run,2.jxr", true),
            r#""D:\Shots\run,2.jxr""#
        );
        // Typographic quotes are quotes to PowerShell.
        assert_eq!(
            quote(r"D:\Shots\Marvel’s\a.jxr", true),
            r#""D:\Shots\Marvel’s\a.jxr""#
        );
        assert_eq!(quote("D:\\“$it’s”.jxr", true), "'D:\\“$it’’s”.jxr'");
        // sh drops a backslash outside quotes. It reads a comma fine, but
        // the comma is quoted everywhere all the same.
        assert_eq!(quote(r"/shots/a\b.jxr", false), r"'/shots/a\b.jxr'");
        assert_eq!(quote("/shots/run,2.jxr", false), "'/shots/run,2.jxr'");
        assert_eq!(
            quote("/shots/it's here.jxr", false),
            r"'/shots/it'\''s here.jxr'"
        );
        assert_eq!(quote("/shots/a.jxr", false), "/shots/a.jxr");
        assert_eq!(
            program_word(r"C:\Program Files\Theia\theia-cli.exe", true),
            r#"& "C:\Program Files\Theia\theia-cli.exe""#
        );
        assert_eq!(
            program_word("/opt/theia/theia-cli", false),
            "/opt/theia/theia-cli"
        );

        let page = Plugin::SdrJpeg.page();
        let values = Values::from([
            ("sdr_white".to_owned(), 250),
            ("peak_cap".to_owned(), 800),
            ("quality".to_owned(), 95),
        ]);
        let input = Path::new("shots").join("my shot.jxr");
        let windows = cfg!(windows);
        assert_eq!(
            command_line("theia-cli", Plugin::SdrJpeg, &page, &values, &input),
            format!(
                "theia-cli sdr-jpeg --sdr-white 250 --peak-cap 800 --quality 95 {}",
                quote(&input.to_string_lossy(), windows)
            )
        );
        let page = Plugin::UltraHdr.page();
        let line = command_line(
            "theia-cli",
            Plugin::UltraHdr,
            &page,
            &page.defaults(),
            &input,
        );
        assert!(
            line.starts_with(
                "theia-cli ultra-hdr --sdr-white 203 --peak-cap 800 --quality 95 \
                 --gain-map-quality 90 --gain-map-scale 1 "
            ),
            "{line}"
        );
        let page = Plugin::SdrToHdr.page();
        let line = command_line(
            "theia-cli",
            Plugin::SdrToHdr,
            &page,
            &page.defaults(),
            &input,
        );
        assert!(
            line.starts_with(
                "theia-cli sdr-to-hdr --quality 95 --gain-map-quality 90 --gain-map-scale 1 "
            ),
            "{line}"
        );
    }

    /// The command line Copy command gives parses as theia-cli's, so the
    /// batch uses the dialog's settings: its flags are the page's.
    #[test]
    fn values_start_where_they_were_left() {
        let folder = std::env::temp_dir().join(format!("theia builtins {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(crate::remembered::FILE_NAME);
        std::fs::write(
            &path,
            "[sdr-jpeg]\nsdr_white = 5000\nquality = 90\n\n[ultra-hdr]\ngain_map_scale = 4\n",
        )
        .unwrap();
        let remembered = Remembered::load(path);
        let start = Plugin::SdrJpeg.start(&remembered);
        assert_eq!(start["sdr_white"], 1000, "kept in range");
        assert_eq!((start["peak_cap"], start["quality"]), (800, 90));
        let start = Plugin::UltraHdr.start(&remembered);
        assert_eq!((start["sdr_white"], start["gain_map_scale"]), (203, 4));
        let input = Path::new("shots").join("a.jxr");
        assert_eq!(
            Plugin::UltraHdr.output(&input, &start),
            Path::new("shots")
                .join(ultra_hdr::FOLDER)
                .join("a white203 peak800 q95 gm90 s4.jpg")
        );
        let _ = std::fs::remove_dir_all(&folder);
    }
}
