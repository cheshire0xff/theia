# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Convert an HDR capture to Ultra HDR with hdrshot, asking for SDR white
first: the brightness, in nits, that becomes white in the JPEG's SDR
image, which viewers without gain maps show. It starts at the last value
chosen, saved in plugins.toml.

    uv run --script hdrshot_ultra_hdr.py <input> [--folder <folder>]

The file is named after the input and the setting, as
"shot white203.jpg", so runs at different settings can be compared. It
goes into conversions-ultra-hdr next to the input, or the folder given,
and its name is passed to Theia, whose finished notice can compare it.

Theia replaces this file when it starts. To change it, copy it under
another name.
"""

from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

from theia_plugin import programs, prompt, result, settings, terminal

SECTION = "hdrshot-ultra-hdr"
HDRSHOT = "hdrshot"  # The section all hdrshot plugins share.
COMMAND = "hdrshot-cli"
DEFAULT_WHITE = 203  # ITU-R BT.2408's graphics white.
LEAST_WHITE, MOST_WHITE = 80, 1000

CANCELLED = 2


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("input", type=Path)
    parser.add_argument("--folder", type=Path, help="where the JPEG goes")
    arguments = parser.parse_args()
    source: Path = arguments.input.resolve()
    folder: Path = (
        arguments.folder or source.parent / "conversions-ultra-hdr"
    ).resolve()

    answer = terminal.ask(lambda: questions(source), title=f"Ultra HDR: {source.name}")
    if answer is None:
        print("Cancelled.")
        return CANCELLED

    white = answer["sdr_white"]
    # hdrshot's pattern: {name} is the input's name.
    name = f"{{name}} white{white}"
    output = folder / f"{source.stem} white{white}.jpg"
    if output == source:
        print(f"The output would be the image itself, {source}.", file=sys.stderr)
        return 1
    folder.mkdir(parents=True, exist_ok=True)
    command = [
        answer["hdrshot"],
        "--hdr",
        "--format", "ultrahdr",
        "--sdr-white", str(white),
        "--overwrite",
        "-o", str(folder),
        "--name", name,
        str(source),
    ]  # fmt: skip
    print(f"SDR white {white} nits")
    sys.stdout.flush()
    code = subprocess.run(command, check=False).returncode
    if code != 0:
        return code
    if not output.is_file():
        print(f"hdrshot didn't write {output}.", file=sys.stderr)
        return 1
    result.output(output)
    return 0


def questions(source: Path) -> dict | None:
    """Asked in the terminal: where hdrshot is, if not known yet, and SDR
    white. Gives the answers, or None when cancelled."""
    print(f"{prompt.BOLD}Ultra HDR from {source.name}{prompt.RESET}\n")
    hdrshot = programs.find(HDRSHOT, COMMAND)
    if hdrshot is None:
        hdrshot = programs.ask_path(HDRSHOT, COMMAND)
        if hdrshot is None:
            return None
        print()

    saved = settings.load(SECTION).get("sdr_white")
    white = saved if isinstance(saved, int) else DEFAULT_WHITE
    while True:
        prompt.hint(
            "←/→ 1 nit",
            "↑/↓ 10 nits",
            f"Home/End {LEAST_WHITE}/{MOST_WHITE}",
            "or type it",
        )
        prompt.hint("Enter converts", "Esc cancels", "P changes hdrshot's path")
        answer = prompt.ask_number(
            "SDR white",
            white,
            unit="nits",
            minimum=LEAST_WHITE,
            maximum=MOST_WHITE,
            step=1,
            big_step=10,
            keys=["p"],
        )
        if answer is None:
            return None
        if isinstance(answer, prompt.Key):
            print()
            hdrshot = programs.ask_path(HDRSHOT, COMMAND, current=hdrshot) or hdrshot
            print()
            continue
        settings.save(SECTION, sdr_white=answer)
        return {"hdrshot": hdrshot, "sdr_white": answer}


if __name__ == "__main__":
    sys.exit(main())
