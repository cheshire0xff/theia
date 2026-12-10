"""Programs that plugins run, such as hdrshot-cli: where each is, saved
once for all plugins in its own section of plugins.toml, as
[hdrshot] path = '...'.
"""

from __future__ import annotations

import os
import shutil
import sys
from pathlib import Path
from urllib.parse import unquote, urlparse

from . import prompt, settings


def find(section: str, command: str) -> str | None:
    """The program's saved path if it is still there, else `command` found
    on PATH (on Windows also with .exe), else None."""
    saved = settings.load(section).get("path")
    if isinstance(saved, str) and Path(saved).is_file():
        return saved
    return shutil.which(command)


def ask_path(section: str, command: str, current: str | None = None) -> str | None:
    """Ask where the program is, in the terminal, and save the answer.
    Gives None when cancelled, leaving the saved path as it was."""
    if current:
        print(f"{command} is now {current}")
    else:
        print(f"{command} wasn't found.")
    prompt.hint("Paste its full path or its folder", "Enter saves", "Esc cancels")

    def problem(text: str) -> str | None:
        return None if _program_at(text, command) else "Not a file of that name"

    text = prompt.ask_text("Path", check=problem)
    if text is None:
        return None
    path = _program_at(text, command)
    assert path is not None
    settings.save(section, path=path)
    return path


def clean(text: str) -> str:
    """A path as pasted: without the quotes Explorer's Copy as path adds,
    or the file:// some Linux file managers copy, and with ~ expanded."""
    text = text.strip().strip('"').strip("'").strip()
    if text.startswith("file://"):
        text = unquote(urlparse(text).path)
        if sys.platform == "win32" and text.startswith("/"):
            text = text[1:]  # file:///C:/x becomes /C:/x.
    return os.path.expanduser(text)


def _program_at(text: str, command: str) -> str | None:
    """The program a pasted path points at: the file itself, or the
    program of that name in a pasted folder."""
    text = clean(text)
    if not text:
        return None
    path = Path(text)
    if path.is_dir():
        found = shutil.which(command, path=str(path))
        return str(Path(found).resolve()) if found else None
    if path.is_file():
        return str(path.resolve())
    return None
