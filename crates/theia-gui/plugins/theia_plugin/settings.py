"""The plugins' saved choices, in plugins.toml in Theia's config folder.

Each plugin keeps its own section, such as [hdrshot-ultra-hdr], and
programs that several plugins use have a section of their own, such as
[hdrshot] with its path. A section holds plain values: text, whole
numbers, decimals and true or false.

Theia never reads this file. It is written again whole on every save, so
comments in it are lost; the values are kept.
"""

from __future__ import annotations

import os
import re
import sys
import tomllib
from pathlib import Path

FILE_NAME = "plugins.toml"

HEADER = """\
# The choices Theia's plugins remember, one section per plugin or program.
# The plugins write this file again when a choice changes, so comments
# added here are lost. Delete a section to start that plugin over.
"""

Value = str | int | float | bool


def config_dir() -> Path:
    """Theia's config folder, as Theia finds it: %APPDATA%\\Theia on
    Windows, $XDG_CONFIG_HOME/theia or ~/.config/theia elsewhere.
    THEIA_CONFIG_DIR replaces it, for tests."""
    override = os.environ.get("THEIA_CONFIG_DIR")
    if override:
        return Path(override)
    if sys.platform == "win32":
        return Path(os.environ["APPDATA"]) / "Theia"
    xdg = os.environ.get("XDG_CONFIG_HOME")
    if xdg and os.path.isabs(xdg):
        return Path(xdg) / "theia"
    return Path.home() / ".config" / "theia"


def path() -> Path:
    return config_dir() / FILE_NAME


def load(section: str) -> dict[str, Value]:
    """The values saved in one section; empty when there are none."""
    values = _read_all().get(section, {})
    return values if isinstance(values, dict) else {}


def save(section: str, **values: Value) -> None:
    """Save values into a section, keeping its other values and the other
    sections."""
    everything = _read_all()
    current = everything.get(section)
    if not isinstance(current, dict):
        current = {}
    current.update(values)
    everything[section] = current
    _write_all(everything)


def _read_all() -> dict:
    try:
        with open(path(), "rb") as file:
            return tomllib.load(file)
    except FileNotFoundError:
        return {}
    except tomllib.TOMLDecodeError as error:
        # A broken file shouldn't stop the plugin; it starts from its
        # defaults, and the next save writes the file again.
        print(f"Can't read {path()}: {error}", file=sys.stderr)
        return {}


def _write_all(everything: dict) -> None:
    lines = [HEADER]
    for section, values in everything.items():
        if not isinstance(values, dict):
            continue
        lines.append(f"\n[{_key(section)}]\n")
        for key, value in values.items():
            if isinstance(value, (str, int, float, bool)):
                lines.append(f"{_key(key)} = {_value(value)}\n")
    target = path()
    target.parent.mkdir(parents=True, exist_ok=True)
    # Write a new file and then swap it in, so a crash never leaves half
    # a file.
    temporary = target.with_name(target.name + ".new")
    temporary.write_text("".join(lines), encoding="utf-8")
    os.replace(temporary, target)


def _key(key: str) -> str:
    if re.fullmatch(r"[A-Za-z0-9_-]+", key):
        return key
    return _basic_string(key)


def _value(value: Value) -> str:
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, (int, float)):
        return repr(value)
    # '...' keeps a Windows path readable: TOML reads it as written.
    if "'" not in value and not any(ch in value for ch in "\n\r\t"):
        return f"'{value}'"
    return _basic_string(value)


def _basic_string(text: str) -> str:
    escaped = (
        text.replace("\\", "\\\\")
        .replace('"', '\\"')
        .replace("\n", "\\n")
        .replace("\r", "\\r")
        .replace("\t", "\\t")
    )
    return f'"{escaped}"'
