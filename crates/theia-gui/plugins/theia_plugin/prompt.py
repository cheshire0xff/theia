"""Questions asked in a terminal, one key at a time, with the standard
library only: msvcrt on Windows, termios on Linux and macOS. curses
isn't part of Python on Windows, and would take over the whole screen,
so it isn't used.

The question being edited is always at the bottom: one line, or a form's
block of lines, which each key draws again in place with escape codes.
Esc cancels any question.
"""

from __future__ import annotations

import os
import sys
from collections.abc import Callable, Iterable
from dataclasses import dataclass

# Key names read_key returns. Anything else is the character typed.
UP, DOWN, LEFT, RIGHT = "up", "down", "left", "right"
HOME, END = "home", "end"
PAGE_UP, PAGE_DOWN = "page up", "page down"
ENTER, ESC, BACKSPACE = "enter", "esc", "backspace"

DIM = "\x1b[2m"
BOLD = "\x1b[1m"
RED = "\x1b[31m"
RESET = "\x1b[0m"


@dataclass
class Key:
    """A key from the `keys` of a question, such as "p" for changing a
    path: the question ends with it."""

    name: str


def ask_number(
    label: str,
    value: int,
    *,
    minimum: int,
    maximum: int,
    unit: str = "",
    step: int = 1,
    big_step: int = 10,
    keys: Iterable[str] = (),
) -> int | Key | None:
    """Ask for a whole number. Left and right change it by `step`, up and
    down by `big_step`, and digits type a new one. Enter gives it back,
    Esc gives None, and a letter in `keys` gives that Key."""
    keys = {key.lower() for key in keys}
    value = max(minimum, min(maximum, value))
    typed: str | None = None  # Digits typed since the last arrow.
    problem = ""

    def draw() -> None:
        shown = typed if typed is not None else str(value)
        suffix = f" {unit}" if unit else ""
        note = f"   {RED}{problem}{RESET}" if problem else ""
        _redraw(f"{label}: {BOLD}{shown}{RESET}{suffix}{note}")

    with _RawInput():
        draw()
        while True:
            key = read_key()
            problem = ""
            if key in (LEFT, RIGHT, UP, DOWN):
                if typed is not None:
                    value = max(minimum, min(maximum, int(typed)))
                    typed = None
                change = {LEFT: -step, RIGHT: step, DOWN: -big_step, UP: big_step}[key]
                value = max(minimum, min(maximum, value + change))
            elif key == HOME:
                value, typed = minimum, None
            elif key == END:
                value, typed = maximum, None
            elif key.isdigit() and len(key) == 1:
                typed = (typed or "") + key
                typed = typed.lstrip("0") or "0"
                if len(typed) > len(str(maximum)):
                    typed = typed[: len(str(maximum))]
            elif key == BACKSPACE:
                # Deleting the last digit typed shows the value again,
                # which is what Enter would give.
                typed = (typed if typed is not None else str(value))[:-1] or None
            elif key == ENTER:
                number = int(typed) if typed else value
                if minimum <= number <= maximum:
                    _finish()
                    return number
                problem = f"Between {minimum} and {maximum}"
            elif key == ESC:
                _finish()
                return None
            elif key.lower() in keys:
                _finish()
                return Key(key.lower())
            draw()


@dataclass
class Field:
    """A whole number in a form. `value` follows the user's changes."""

    label: str
    value: int
    minimum: int
    maximum: int
    unit: str = ""
    step: int = 1
    big_step: int = 10


def ask_form(fields: list[Field], *, keys: Iterable[str] = ()) -> bool | Key | None:
    """Ask for several whole numbers at once, one per line. Up and down
    pick a line (with one line, they change it by its big step), left and
    right change it by its step, Page Up and Page Down by its big step,
    and digits type a new one. Enter gives True, Esc None, and a letter
    in `keys` that Key. The fields' values are kept up to date, also when
    cancelled."""
    keys = {key.lower() for key in keys}
    for field in fields:
        field.value = max(field.minimum, min(field.maximum, field.value))
    width = max(len(field.label) for field in fields)
    at = 0
    typed: str | None = None  # Digits typed into the current line.
    problem = ""
    drawn = False

    def draw() -> None:
        nonlocal drawn
        lines = []
        for i, field in enumerate(fields):
            current = i == at
            shown = typed if current and typed is not None else str(field.value)
            marker = f"{BOLD}›{RESET}" if current else " "
            label = field.label.ljust(width)
            value = f"{BOLD}{shown:>4}{RESET}" if current else f"{shown:>4}"
            unit = f" {DIM}{field.unit}{RESET}" if field.unit else ""
            note = f"   {RED}{problem}{RESET}" if current and problem else ""
            lines.append(f"{marker} {label}  {value}{unit}{note}")
        up = f"\x1b[{len(lines) - 1}A" if drawn and len(lines) > 1 else ""
        sys.stdout.write(up + "\r" + "\n".join("\x1b[2K" + line for line in lines))
        sys.stdout.flush()
        drawn = True

    def commit() -> bool:
        """Take the typed digits, if any. False if they are out of range."""
        nonlocal typed, problem
        if typed is None:
            return True
        field = fields[at]
        number = int(typed)
        if not field.minimum <= number <= field.maximum:
            problem = f"Between {field.minimum} and {field.maximum}"
            return False
        field.value, typed = number, None
        return True

    with _RawInput():
        draw()
        while True:
            key = read_key()
            problem = ""
            field = fields[at]
            if len(fields) == 1 and key in (UP, DOWN):
                key = PAGE_UP if key == UP else PAGE_DOWN
            if key in (UP, DOWN):
                if commit():
                    at = (at + (1 if key == DOWN else -1)) % len(fields)
            elif key in (LEFT, RIGHT, PAGE_UP, PAGE_DOWN):
                if typed is not None:
                    field.value = max(field.minimum, min(field.maximum, int(typed)))
                    typed = None
                change = {
                    LEFT: -field.step,
                    RIGHT: field.step,
                    PAGE_DOWN: -field.big_step,
                    PAGE_UP: field.big_step,
                }[key]
                field.value = max(
                    field.minimum, min(field.maximum, field.value + change)
                )
            elif key == HOME:
                field.value, typed = field.minimum, None
            elif key == END:
                field.value, typed = field.maximum, None
            elif key.isdigit() and len(key) == 1:
                typed = ((typed or "") + key).lstrip("0") or "0"
                typed = typed[: len(str(field.maximum))]
            elif key == BACKSPACE:
                typed = (typed if typed is not None else str(field.value))[:-1] or None
            elif key == ENTER:
                if commit():
                    _finish()
                    return True
            elif key == ESC:
                _finish()
                return None
            elif key.lower() in keys:
                commit()
                typed = None
                _finish()
                return Key(key.lower())
            draw()


def ask_text(
    label: str,
    text: str = "",
    *,
    check: Callable[[str], str | None] | None = None,
) -> str | None:
    """Ask for a line of text, such as a pasted path. Enter gives it back
    once `check`, if given, finds no problem with it; Esc gives None."""
    problem = ""

    def draw() -> None:
        note = f"   {RED}{problem}{RESET}" if problem else ""
        _redraw(f"{label}: {text}{note}")

    with _RawInput():
        draw()
        while True:
            key = read_key()
            problem = ""
            if key == ENTER:
                problem = (check(text) if check else None) or ""
                if not problem:
                    _finish()
                    return text
            elif key == ESC:
                _finish()
                return None
            elif key == BACKSPACE:
                text = text[:-1]
            elif len(key) == 1 and key.isprintable():
                text += key
            draw()


def wait_for_key(message: str = "Press any key to close.") -> None:
    print(f"{DIM}{message}{RESET}", end="", flush=True)
    with _RawInput():
        read_key()
    print()


def hint(*parts: str) -> None:
    """A line of key help, dimmed, such as hint("Enter converts", "Esc
    cancels")."""
    print(DIM + "   ".join(parts) + RESET)


def _redraw(line: str) -> None:
    # Back to the start of the line, clear it, write it again.
    sys.stdout.write("\r\x1b[2K" + line)
    sys.stdout.flush()


def _finish() -> None:
    sys.stdout.write("\n")
    sys.stdout.flush()


def enable_escape_codes() -> None:
    """Windows' console shows colors and clears lines only once asked to;
    Windows Terminal and Linux terminals always do."""
    if sys.platform != "win32":
        return
    import ctypes

    kernel32 = ctypes.windll.kernel32
    handle = kernel32.GetStdHandle(-11)  # Standard output.
    mode = ctypes.c_uint32()
    if kernel32.GetConsoleMode(handle, ctypes.byref(mode)):
        enable_virtual_terminal_processing = 0x0004
        kernel32.SetConsoleMode(handle, mode.value | enable_virtual_terminal_processing)


if sys.platform == "win32":
    import msvcrt

    class _RawInput:
        """msvcrt reads keys one at a time already."""

        def __enter__(self) -> None:
            pass

        def __exit__(self, *_: object) -> None:
            pass

    _WINDOWS_KEYS = {
        "H": UP,
        "P": DOWN,
        "K": LEFT,
        "M": RIGHT,
        "G": HOME,
        "O": END,
        "I": PAGE_UP,
        "Q": PAGE_DOWN,
    }

    def read_key() -> str:
        while True:
            key = msvcrt.getwch()
            if key in ("\x00", "\xe0"):
                # Arrows and other special keys come as two characters.
                name = _WINDOWS_KEYS.get(msvcrt.getwch())
                if name:
                    return name
                continue
            if key == "\r":
                return ENTER
            if key == "\x1b":
                return ESC
            if key == "\x08":
                return BACKSPACE
            if key == "\x03":
                raise KeyboardInterrupt
            return key

else:
    import select
    import termios
    import tty

    class _RawInput:
        """Keys arrive one at a time, unechoed, while inside."""

        def __enter__(self) -> None:
            self._fd = sys.stdin.fileno()
            self._saved = termios.tcgetattr(self._fd)
            tty.setcbreak(self._fd)

        def __exit__(self, *_: object) -> None:
            termios.tcsetattr(self._fd, termios.TCSADRAIN, self._saved)

    _ESCAPE_KEYS = {
        "[A": UP,
        "[B": DOWN,
        "[D": LEFT,
        "[C": RIGHT,
        "[H": HOME,
        "[F": END,
        "[1~": HOME,
        "[4~": END,
        "[5~": PAGE_UP,
        "[6~": PAGE_DOWN,
        "OA": UP,
        "OB": DOWN,
        "OD": LEFT,
        "OC": RIGHT,
        "OH": HOME,
        "OF": END,
    }

    def _read_char(fd: int) -> str:
        """One character, which in UTF-8 can take several bytes."""
        data = os.read(fd, 1)
        if not data:
            raise EOFError
        first = data[0]
        more = 3 if first >= 0xF0 else 2 if first >= 0xE0 else 1 if first >= 0xC0 else 0
        for _ in range(more):
            data += os.read(fd, 1)
        return data.decode("utf-8", errors="replace")

    def _ready(fd: int) -> bool:
        return bool(select.select([fd], [], [], 0.05)[0])

    def read_key() -> str:
        fd = sys.stdin.fileno()
        while True:
            key = _read_char(fd)
            if key == "\x1b":
                # Esc alone, or the start of an arrow's sequence, which
                # arrives all at once.
                if not _ready(fd):
                    return ESC
                sequence = _read_char(fd)
                while _ready(fd):
                    sequence += _read_char(fd)
                    if sequence[-1].isalpha() or sequence[-1] == "~":
                        break
                name = _ESCAPE_KEYS.get(sequence)
                if name:
                    return name
                continue
            if key in ("\r", "\n"):
                return ENTER
            if key in ("\x7f", "\x08"):
                return BACKSPACE
            return key
