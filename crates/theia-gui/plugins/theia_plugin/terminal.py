"""Ask questions in a terminal, even when Theia runs the plugin without one.

Theia runs a tool with no terminal and reads what it prints, so its run
notice can show the progress and the exit code. A plugin that needs to
ask something calls ask(): run by hand in a terminal, the questions come
right there. Run from Theia, the plugin starts itself again in a new
terminal window, which asks and passes the answer back through a file;
the window closes, and this process goes on with the answer, where Theia
sees its output.

So everything a plugin does before ask() runs twice, once in each
process, and it should only read its arguments and settings there.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
from collections.abc import Callable
from pathlib import Path

from . import prompt

# Set in the terminal's process: the file its answer goes to.
ANSWER_VARIABLE = "THEIA_PLUGIN_ANSWER"


class NoTerminal(Exception):
    """No terminal could be opened to ask in."""


def ask(questions: Callable[[], object], *, title: str = "Theia") -> object:
    """Run `questions` in a terminal and give back what it returns, which
    has to be plain JSON data; None means cancelled.

    In the terminal opened for it, this never returns: the process writes
    the answer and exits."""
    answer_file = os.environ.get(ANSWER_VARIABLE)
    if answer_file:
        _answer_in_this_terminal(questions, Path(answer_file), title)
    if in_terminal():
        prompt.enable_escape_codes()
        return questions()
    return _ask_in_new_terminal(title)


def in_terminal() -> bool:
    """Whether keys can be read and answers shown here."""
    if sys.platform == "win32":
        # Under Theia, input is NUL, which Windows counts as a terminal,
        # so ask the console itself.
        import ctypes
        import msvcrt

        kernel32 = ctypes.windll.kernel32
        mode = ctypes.c_uint32()
        try:
            handles = [
                msvcrt.get_osfhandle(stream.fileno())
                for stream in (sys.stdin, sys.stdout)
            ]
        except (OSError, ValueError, AttributeError):
            return False
        return all(
            kernel32.GetConsoleMode(handle, ctypes.byref(mode)) for handle in handles
        )
    try:
        return sys.stdin.isatty() and sys.stdout.isatty()
    except (ValueError, AttributeError):
        return False


def _answer_in_this_terminal(
    questions: Callable[[], object], answer_file: Path, title: str
) -> None:
    prompt.enable_escape_codes()
    sys.stdout.write(f"\x1b]0;{title}\x07")  # The window's title.
    running = answer_file.with_name("running")
    # Written whole and then renamed, so it is never seen empty.
    running.with_name("running.new").write_text(str(os.getpid()), encoding="utf-8")
    os.replace(running.with_name("running.new"), running)
    answer = None
    try:
        answer = questions()
    except KeyboardInterrupt:
        answer = None
    except Exception:  # noqa: BLE001 - shown, so the window doesn't close first
        # Without this the window would close before the error is read.
        traceback.print_exc()
        prompt.wait_for_key()
        answer = None
    finally:
        written = answer_file.with_name("answer.new")
        written.write_text(json.dumps({"answer": answer}), encoding="utf-8")
        os.replace(written, answer_file)
        running.unlink(missing_ok=True)
    sys.exit(0)


def _ask_in_new_terminal(title: str) -> object:
    folder = Path(tempfile.mkdtemp(prefix="theia-plugin-"))
    answer_file = folder / "answer.json"
    try:
        this_again = [sys.executable, os.path.abspath(sys.argv[0]), *sys.argv[1:]]
        if sys.platform == "win32":
            # Waits for the question to end, however the window closes.
            _run_in_new_console(this_again, answer_file)
        else:
            _run_in_terminal_app(this_again, answer_file, title)
            _wait_for_answer(answer_file)
        if not answer_file.exists():
            return None
        return json.loads(answer_file.read_text(encoding="utf-8"))["answer"]
    finally:
        shutil.rmtree(folder, ignore_errors=True)


def _run_in_new_console(command: list[str], answer_file: Path) -> None:
    create_new_console = 0x0000_0010
    environment = {**os.environ, ANSWER_VARIABLE: str(answer_file)}
    # No input or output handed down: the new console's own are used.
    subprocess.run(
        command,
        env=environment,
        creationflags=create_new_console,
        stdin=None,
        stdout=None,
        stderr=None,
        close_fds=True,
        check=False,
    )


# Terminals that wait for their command, in the order tried. {title} is
# the window's title. $THEIA_TERMINAL and $TERMINAL come first, as a
# program that runs the command after it, as in "foot" or "kitty".
_TERMINALS = [
    ["konsole", "--separate", "-p", "tabtitle={title}", "-e"],
    ["gnome-terminal", "--wait", "--title={title}", "--"],
    ["kitty", "--title={title}"],
    ["alacritty", "--title", "{title}", "-e"],
    ["foot", "--title={title}"],
    ["wezterm", "start", "--always-new-process", "--"],
    ["xfce4-terminal", "--disable-server", "--title={title}", "-x"],
    ["x-terminal-emulator", "-e"],
    ["xterm", "-title", "{title}", "-e"],
]


def _run_in_terminal_app(command: list[str], answer_file: Path, title: str) -> None:
    # Through env, because some terminals start the command from a server
    # that doesn't have this process's environment.
    command = ["env", f"{ANSWER_VARIABLE}={answer_file}", *command]
    for variable in ("THEIA_TERMINAL", "TERMINAL"):
        program = os.environ.get(variable)
        if program and shutil.which(program.split()[0]):
            subprocess.run([*program.split(), *command], check=False)
            return
    for terminal in _TERMINALS:
        if shutil.which(terminal[0]):
            subprocess.run(
                [part.format(title=title) for part in terminal] + command, check=False
            )
            return
    raise NoTerminal(
        "No terminal app found to ask in. Install konsole or another terminal, "
        "or name one in THEIA_TERMINAL."
    )


def _wait_for_answer(answer_file: Path) -> None:
    """Some terminals return before their command ends, or even starts.
    Wait for the question to begin, then for it to end: for the answer,
    or for its process to go, as when the window is closed."""
    running = answer_file.with_name("running")
    started = time.monotonic()
    while not answer_file.exists() and not running.exists():
        if time.monotonic() - started > 10:
            return
        time.sleep(0.1)
    while not answer_file.exists() and _asker_alive(running):
        time.sleep(0.2)


def _asker_alive(running: Path) -> bool:
    try:
        pid = int(running.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return False
    try:
        os.kill(pid, 0)  # Signal 0 only checks that the process is there.
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True
