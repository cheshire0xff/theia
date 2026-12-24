"""Opens the real Theia window, as CI does after the tests: they check
Theia's parts, but never start it.

It steps from one picture to the next, opens most features once by their
keys and closes the window. It fails when Theia crashes, hangs or logs a
warning. It doesn't check what is on screen, nor whether a feature gives the
right result.

The window opens on a desktop of its own, which is never on screen, so it
doesn't show up and can't take the focus. Needs Python 3.8 or later, with no
packages, a built Theia and, on Linux, sway and wtype:

    cargo build -p theia-gui
    python scripts/window_check.py [path/to/theia]
"""

import atexit
import ctypes
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from ctypes.wintypes import DWORD, HANDLE, LPVOID, LPWSTR
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# How long to wait for anything, in seconds: long enough for a CI machine,
# which draws without a graphics card.
PATIENCE = 60
# The pause after each key, for its frame. When a frame takes longer, the
# next key joins it: the run then sees less, but doesn't fail.
PAUSE = 0.5
# Pressed once the second picture shows.
KEYS = [
    "I",  # The details.
    "S",  # SDR preview.
    "V",  # The strip, folded.
    "T",  # The tools menu.
    "1",  # Its first row: the SDR JPEG's dialog.
    "Escape",  # Closes the dialog.
    "C",  # Compare, with the first set the picture is in.
    "Down",  # The next set.
    "D",  # Difference.
    "Space",  # One picture at a time.
    "Escape",  # Both again.
    "Escape",  # The image view.
    "Escape",  # The library.
]
# Two sets of the pictures, for Compare to go through.
SETS = """
[[set]]
images = [{ file = "chart.png" }, { file = "other.png" }]
[[set]]
images = [{ file = "chart.png" }, { file = "chart.jpg" }]
"""
# Logged where there is no graphics card, as on CI.
EXPECTED = ["DirectX 12 found no graphics card"]


class WindowsDesktop:
    """Finds Theia's window and sends it messages."""

    FOLDERS = ["APPDATA", "LOCALAPPDATA", "TEMP", "TMP"]
    CODES = {"Right": 0x27, "Down": 0x28, "Escape": 0x1B, "Space": 0x20}

    def __init__(self) -> None:
        self.user32 = ctypes.WinDLL("user32")
        self.window = None

    def title(self) -> str:
        """The window's title, or nothing before it opens."""
        window, text = None, ctypes.create_unicode_buffer(300)
        while window := self.user32.FindWindowExW(None, window, None, None):
            self.user32.GetWindowTextW(window, text, len(text))
            if text.value.endswith("Theia"):
                self.window = window
                return text.value
        return ""

    def press(self, key: str) -> None:
        code = self.CODES.get(key) or ord(key)
        self.user32.PostMessageW(self.window, 0x0100, code, 1)  # WM_KEYDOWN
        self.user32.PostMessageW(self.window, 0x0101, code, 0xC0000001)  # WM_KEYUP

    def close(self) -> None:
        self.user32.PostMessageW(self.window, 0x0010, 0, 0)  # WM_CLOSE


class LinuxDesktop:
    """Runs sway, a Wayland desktop, without a screen."""

    FOLDERS = ["XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR", "TMPDIR"]

    def __init__(self) -> None:
        session = Path(os.environ["XDG_RUNTIME_DIR"])
        os.environ["SWAYSOCK"] = str(session / "sway")
        os.environ["WLR_BACKENDS"] = "headless"
        os.environ["WLR_RENDERER"] = "pixman"
        sway = subprocess.Popen(["sway", "--config", "/dev/null"])
        atexit.register(sway.terminate)
        os.environ["WAYLAND_DISPLAY"] = "wayland-1"  # The name sway tries first.
        wait_until((session / "sway").exists, "sway didn't start")
        # A keyboard that stays plugged in. Without one, a key is lost when
        # Theia is too busy to notice the keyboard it comes from. This one is
        # unplugged before its own key would come.
        keyboard = subprocess.Popen(["wtype", "-s", "600000", "-k", "Escape"])
        atexit.register(keyboard.terminate)

    def title(self) -> str:
        """The window's title, or nothing before it opens."""
        windows = subprocess.run(["swaymsg", "--raw", "--type", "get_tree"], capture_output=True, text=True)
        found = re.search(r'"name": "([^"]*Theia)"', windows.stdout)
        return found[1] if found else ""

    def press(self, key: str) -> None:
        subprocess.run(["wtype", "-k", key], check=True)

    def close(self) -> None:
        subprocess.run(["swaymsg", "kill"], check=True)


def start_unseen() -> int:
    """Run this script again on a Windows desktop which is never on screen,
    and give its exit code."""

    class StartupInfo(ctypes.Structure):  # Python's own can't name a desktop.
        _fields_ = [("size", DWORD), ("reserved", LPWSTR), ("desktop", LPWSTR), ("rest", LPVOID * 10)]

    user32, kernel32 = ctypes.WinDLL("user32"), ctypes.WinDLL("kernel32")
    name = f"theia-window-check-{os.getpid()}"
    command = ctypes.create_unicode_buffer(subprocess.list2cmdline([sys.executable, *sys.argv]))
    startup = StartupInfo(ctypes.sizeof(StartupInfo), None, name)
    started = (HANDLE * 3)()  # The process, its thread and their numbers.
    if not user32.CreateDesktopW(name, None, None, 0, 0x10000000, None) or not kernel32.CreateProcessW(
        None, command, None, None, True, 0, None, None, ctypes.byref(startup), started
    ):
        raise ctypes.WinError()
    kernel32.WaitForSingleObject(started[0], -1)
    code = DWORD()
    kernel32.GetExitCodeProcess(started[0], ctypes.byref(code))
    return code.value


def wait_until(there, problem: str) -> None:
    end = time.monotonic() + PATIENCE
    while not there():
        if time.monotonic() > end:
            sys.exit(f"error: {problem} within {PATIENCE} s")
        time.sleep(0.02)


def visit(desktop, theia: subprocess.Popen, pictures: list) -> None:
    """Show both pictures, open the features and close the window."""

    def check_running(after: str) -> None:
        if theia.poll() is not None:
            sys.exit(f"error: Theia ended by itself after {after}, with exit code {theia.returncode}")

    def wait_for(picture: Path, after: str) -> None:
        def shows() -> bool:
            check_running(after)
            # The window takes a picture's name once that is ready to draw.
            return picture.name in desktop.title()

        wait_until(shows, f"{picture.name} didn't show up after {after}")

    wait_for(pictures[0], "its start")
    desktop.press("Right")
    wait_for(pictures[1], "Right")
    for key in KEYS:
        desktop.press(key)
        time.sleep(PAUSE)
        check_running(key)
    desktop.close()
    wait_until(lambda: theia.poll() is not None, "Theia didn't end after its window was closed")
    if theia.returncode != 0:
        sys.exit(f"error: Theia ended with exit code {theia.returncode} after its window was closed")


def main() -> None:
    program = sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/debug/theia"
    sys.stdout.reconfigure(encoding="utf-8")
    started = time.monotonic()
    Desktop = WindowsDesktop if sys.platform == "win32" else LinuxDesktop
    with tempfile.TemporaryDirectory() as folder:
        # Folders of its own, so the settings and thumbnails of a Theia in
        # use are left alone.
        for name in Desktop.FOLDERS:
            os.environ[name] = os.path.join(folder, name)
            os.mkdir(os.environ[name], 0o700)
        os.environ["NO_COLOR"] = "1"
        pictures = [Path(folder, name) for name in ("chart.jpg", "chart.png", "other.png")]
        shutil.copyfile(ROOT / "test_assets/hdr-chart-ultrahdr.jpg", pictures[0])
        shutil.copyfile(ROOT / "test_assets/hdr-chart-pq.png", pictures[1])
        shutil.copyfile(ROOT / "test_assets/hdr-chart-pq.png", pictures[2])
        Path(folder, "theia-sets.toml").write_text(SETS, "utf-8")
        desktop = Desktop()
        log = Path(folder, "log.txt")
        with log.open("wb") as output:
            theia = subprocess.Popen([program, "--debug", pictures[0]], stdout=output, stderr=output)
        try:
            visit(desktop, theia, pictures)
        finally:
            theia.kill()
            theia.wait()
            lines = log.read_text("utf-8", "replace").splitlines()
            print(*lines, sep="\n", flush=True)

    # A panic doesn't always change the exit code: not on another thread, nor
    # on Windows while closing.
    for line in lines:
        if re.search(r" (WARN|ERROR) |panicked at", line) and not any(known in line for known in EXPECTED):
            sys.exit(f"error: Theia logged {line}")
    if not any("first frame shown" in line for line in lines):
        sys.exit("error: no frame reached the window")
    print(f"Theia opened, showed its features and closed, in {time.monotonic() - started:.1f} s.")


if __name__ == "__main__":
    if sys.platform == "win32" and "THEIA_UNSEEN" not in os.environ:
        os.environ["THEIA_UNSEEN"] = "1"
        sys.exit(start_unseen())
    main()
