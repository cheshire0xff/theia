# Plugins and Tool Results

How to write a tool that asks for settings, and how any tool tells Theia
which files it wrote. The tools file itself, with its placeholders, is
described in [PHASE1_PLAN.md](PHASE1_PLAN.md), step 8, and in the
comments of the `tools.toml` Theia writes.

## What a Plugin Is

A plugin is a Python script that comes with Theia and runs as a tool. It
can ask for settings in a terminal, remember them, and name its output
after them, so runs at different settings sit side by side. The first
one, `hdrshot_ultra_hdr.py`, asks for hdrshot's SDR white, and, when
hdrshot has them, the base image's quality and the gain map's quality
and scale, all in one form. It writes `shot white250 q95 gm90 s1.jpg`,
or `shot white250.jpg` with an hdrshot without gain map settings.

Plugins run with [uv](https://docs.astral.sh/uv/), as
`uv run --script <plugin> ...`. uv reads the Python version and the
packages each plugin needs from the comment at its top (PEP 723), and
keeps a separate environment for each set of packages. Theia never sets
up Python for them, so a later plugin that needs torch doesn't change
the others.

## Where Plugins Live

* **In the repository:** `crates/theia-gui/plugins`. Each plugin is a
  script there, and `theia_plugin` beside them is the code they share.
* **Built into Theia:** `plugins.rs` holds every file with `include_str!`
  and lists it in `FILES`. A test fails when a `.py` file in the folder
  is missing from that list.
* **On the user's machine:** at start, Theia writes them to `plugins` in
  its config folder (`%APPDATA%\Theia\plugins`, `~/.config/theia/plugins`).
  A file that differs from Theia's own is written over, so the plugins
  follow Theia's version. Files Theia doesn't know are left alone.

So the user doesn't edit a plugin in place: Theia puts it back at the
next start. To change one, copy it under another name in the same
folder, where it still finds `theia_plugin`, and point a tool at the
copy.

A tool runs a plugin through the `${plugins}` placeholder, the plugins
folder:

```toml
[[tool]]
name = "Ultra HDR, pick SDR white"
command = "uv run --script ${plugins}/hdrshot_ultra_hdr.py ${input}"
```

It has no `output`: the plugin names its files itself (see The Result
File below).

## Writing a Plugin

A plugin starts with its PEP 723 block, then reads its arguments, asks
its questions through `terminal.ask`, does its work, and names what it
wrote:

```python
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""One line on what it does.

Theia replaces this file when it starts. To change it, copy it under
another name.
"""

import sys
from pathlib import Path

from theia_plugin import prompt, result, settings, terminal

SECTION = "my-plugin"


def questions() -> dict | None:
    saved = settings.load(SECTION).get("strength", 50)
    strength = prompt.ask_number("Strength", saved, minimum=0, maximum=100)
    if strength is None:
        return None
    settings.save(SECTION, strength=strength)
    return {"strength": strength}


def main() -> int:
    source = Path(sys.argv[1]).resolve()
    answer = terminal.ask(questions, title=f"My plugin: {source.name}")
    if answer is None:
        print("Cancelled.")
        return 2
    output = source.parent / f"{source.stem} strength{answer['strength']}.png"
    # ... write output ...
    result.output(output)
    return 0


if __name__ == "__main__":
    sys.exit(main())
```

* **The terminal.** Theia runs a tool without a terminal and reads what
  it prints. `terminal.ask` starts the plugin again in a new terminal
  window, runs `questions` there, and passes its answer back through a
  file. The window closes, and the first process carries on, where Theia
  sees its output and exit code. Run by hand in a terminal, the plugin
  asks right there. Everything before `terminal.ask` runs in both
  processes, so read arguments and settings there, and do the work after
  it. The answer has to be plain JSON data.
* **Which terminal.** On Windows, a new console window. On Linux,
  `$THEIA_TERMINAL` or `$TERMINAL` if set (a terminal that runs the
  command written after it, such as `foot`), then Konsole, GNOME Terminal,
  kitty, Alacritty, foot, WezTerm, Xfce Terminal, `x-terminal-emulator`
  and xterm.
* **Exit codes.** 0 when done, 2 when cancelled, anything else when it
  failed. Theia shows the code on the notice.
* **Printing.** The last line printed shows on the running notice. Write
  errors to stderr: the failed notice and the log keep its last lines.
* **Packages.** List them in the `dependencies` of the PEP 723 block.
  `theia_plugin` itself uses only the standard library, so it never adds
  to them.

### The Shared Code

| Module | What it gives |
|---|---|
| `terminal` | `ask(questions, title=)`: the questions in a terminal, opened if needed; None when cancelled. `in_terminal()`. |
| `prompt` | `ask_number` (arrow keys, Home and End, or typed digits; `keys=` for letters that end the question with a `Key`), `ask_form` (several numbers at once, a `Field` per line: up and down pick one, left and right, Page Up and Page Down change it), `ask_text` (with a `check`), `hint` for a dimmed line of key help, `wait_for_key`, and `BOLD`, `DIM`, `RED`, `RESET`. |
| `settings` | `load(section)` and `save(section, **values)` for `plugins.toml`. |
| `programs` | `find(section, command)`: a program's saved path, or the command on PATH. `ask_path(section, command)`: asks once and saves it, accepting a pasted file or folder. |
| `result` | `output(path)`: names a file the plugin wrote. |

`prompt` reads one key at a time with `msvcrt` on Windows and `termios`
on Linux. curses isn't used, because it isn't part of Python on
Windows.

### plugins.toml

The choices plugins remember are kept in `plugins.toml` in Theia's
config folder, one section per plugin, and one per program that several
plugins run:

```toml
[hdrshot]
path = 'C:\Portable\HDRShot\hdrshot-cli.exe'

[hdrshot-ultra-hdr]
sdr_white = 250
quality = 95
gain_map_quality = 90
gain_map_scale = 1
```

The plugins write the file again when a choice changes, so comments
added to it are lost. Deleting a section forgets those choices: the
plugin starts at its defaults, and looks for the program on PATH, or
asks for it, again.

### Trying a Plugin

* Run it by hand in a terminal: `uv run --script <plugin> <image>`.
  It asks right there, and `result.output` does nothing without
  `THEIA_RESULT`.
* `THEIA_CONFIG_DIR` gives the plugins another config folder, so a try
  doesn't change the user's `plugins.toml`.
* To try it without a window, replace `terminal.ask` with a function
  that returns a fixed answer.

### Adding a Plugin to Theia

1. Put the script in `crates/theia-gui/plugins`.
2. Add it to `FILES` in `plugins.rs`.
3. If every user wants it, add a tool for it to `READY_MADE` in
   `tools.rs`. Theia writes that file only when there is none, so users
   with a tools file add the tool themselves.

## The Result File

Any tool, not only a plugin, can tell Theia which files it wrote. This
is for tools whose file names aren't known before they run, such as a
name made from a setting the tool asks for.

Each run gets an empty file, named in the `THEIA_RESULT` environment
variable. The tool writes `key=value` lines to it, as GitHub Actions'
`$GITHUB_OUTPUT` does. Theia reads it when the tool ends, then deletes
it. Nothing a tool prints is read this way, so its log can't pretend to
be a result.

* **`output=<path>`** names a file the tool wrote. One line per file;
  the first is the one Compare opens. A relative path is taken from the
  image's folder. Spaces around the path are dropped.
* **Other keys** are ignored for now, so new ones can be added later.
* **Encoding:** UTF-8. UTF-16 with a byte order mark, which Windows
  PowerShell 5.1's `>>` writes, is read too.
* **The tool's `output`.** When the tool names files, they take the
  place of its `output` for Compare and for deciding success. A tool
  that doesn't know about the file keeps its `output`, as before.
* **Success** is exit code 0, every named file there, and none of them
  the image itself. Otherwise the notice says the tool finished without
  writing its output, and the log says which file was missing.
* **Name only what this run wrote.** Theia doesn't check that a named
  file is new, so a file an earlier run left counts as written.

Writing a line from different languages:

```python
# Python, or result.output(path) in a plugin
with open(os.environ["THEIA_RESULT"], "a", encoding="utf-8") as file:
    file.write(f"output={path}\n")
```

```sh
echo "output=$out" >> "$THEIA_RESULT"
```

```bat
rem cmd writes in the console's code page. Where Windows' UTF-8 option
rem is on, that is UTF-8; elsewhere switch to it for non-ASCII names.
chcp 65001 >nul
echo output=%OUT%>> "%THEIA_RESULT%"
```

```powershell
Add-Content -Path $env:THEIA_RESULT -Value "output=$out" -Encoding UTF8
```
