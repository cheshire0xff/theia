# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Convert an HDR capture to Ultra HDR with hdrshot, asking for its
settings first, in one form. SDR white is the brightness, in nits, that
becomes white in the JPEG's SDR image, which viewers without gain maps
show. When hdrshot has them, the base image's JPEG quality and the gain
map's quality and scale are in the form too. Each starts at the last
value chosen, saved in plugins.toml.

    uv run --script hdrshot_ultra_hdr.py <input> [--folder <folder>]

The file is named after the input and the settings, as
"shot white203 q95 gm90 s1.jpg" ("shot white203.jpg" with an hdrshot
without gain map settings), so runs at different settings can be
compared. It goes into conversions-ultra-hdr next to the input, or the
folder given, and its name is passed to Theia, whose finished notice can
compare it.

Theia replaces this file when it starts. To change it, copy it under
another name.
"""

from __future__ import annotations

import argparse
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

from theia_plugin import programs, prompt, result, settings, terminal

SECTION = "hdrshot-ultra-hdr"
HDRSHOT = "hdrshot"  # The section all hdrshot plugins share.
COMMAND = "hdrshot-cli"

CANCELLED = 2


@dataclass(frozen=True)
class Setting:
    key: str  # Its name in plugins.toml.
    label: str
    default: int
    minimum: int
    maximum: int
    unit: str = ""


# 203 nits is ITU-R BT.2408's graphics white.
SDR_WHITE = Setting("sdr_white", "SDR white", 203, 80, 1000, "nits")
QUALITY = Setting("quality", "Base image quality", 95, 1, 100)
GAIN_MAP_QUALITY = Setting("gain_map_quality", "Gain map quality", 90, 1, 100)
GAIN_MAP_SCALE = Setting(
    "gain_map_scale",
    "Gain map scale",
    1,
    1,
    8,
    "(1 is full size, 4 a quarter of the width)",
)
# Defaults are hdrshot's own, apart from SDR white.
GAIN_MAP_SETTINGS = (QUALITY, GAIN_MAP_QUALITY, GAIN_MAP_SCALE)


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
    label = f"white{white}"
    options = ["--sdr-white", str(white)]
    told = f"SDR white {white} nits"
    if answer["gain_map_settings"]:
        quality, map_quality, scale = (answer[s.key] for s in GAIN_MAP_SETTINGS)
        label += f" q{quality} gm{map_quality} s{scale}"
        options += [
            "--ultrahdr-quality", str(quality),
            "--gain-map-quality", str(map_quality),
            "--gain-map-scale", str(scale),
        ]  # fmt: skip
        told += (
            f", base quality {quality}, gain map quality {map_quality}, scale {scale}"
        )
    # hdrshot's pattern: {name} is the input's name.
    output = folder / f"{source.stem} {label}.jpg"
    if output == source:
        print(f"The output would be the image itself, {source}.", file=sys.stderr)
        return 1
    folder.mkdir(parents=True, exist_ok=True)
    command = [
        answer["hdrshot"],
        "--hdr",
        "--format", "ultrahdr",
        *options,
        "--overwrite",
        "-o", str(folder),
        "--name", f"{{name}} {label}",
        str(source),
    ]  # fmt: skip
    print(told)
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
    """Asked in the terminal: where hdrshot is, if not known yet, and the
    settings. Gives the answers, or None when cancelled."""
    print(f"{prompt.BOLD}Ultra HDR from {source.name}{prompt.RESET}\n")
    hdrshot = programs.find(HDRSHOT, COMMAND)
    if hdrshot is None:
        hdrshot = programs.ask_path(HDRSHOT, COMMAND)
        if hdrshot is None:
            return None
        print()

    saved = settings.load(SECTION)
    values = {}
    for setting in (SDR_WHITE, *GAIN_MAP_SETTINGS):
        value = saved.get(setting.key)
        values[setting.key] = value if isinstance(value, int) else setting.default

    while True:
        gain_map_settings = has_gain_map_settings(hdrshot)
        asked = (SDR_WHITE, *GAIN_MAP_SETTINGS) if gain_map_settings else (SDR_WHITE,)
        if gain_map_settings:
            prompt.hint("↑/↓ picks a setting", "←/→ changes it by 1", "PgUp/PgDn by 10")
        else:
            prompt.hint("←/→ changes it by 1", "↑/↓ by 10")
        prompt.hint("Home/End least/most", "or type it")
        prompt.hint("Enter converts", "Esc cancels", "P changes hdrshot's path")
        if not gain_map_settings:
            prompt.hint(
                "This hdrshot has no gain map settings; a newer one asks for them too."
            )
        print()
        fields = [
            prompt.Field(s.label, values[s.key], s.minimum, s.maximum, s.unit)
            for s in asked
        ]
        answer = prompt.ask_form(fields, keys=["p"])
        for setting, field in zip(asked, fields, strict=True):
            values[setting.key] = field.value
        if answer is None:
            return None
        if isinstance(answer, prompt.Key):
            print()
            hdrshot = programs.ask_path(HDRSHOT, COMMAND, current=hdrshot) or hdrshot
            print()
            continue
        settings.save(SECTION, **{s.key: values[s.key] for s in asked})
        return {"hdrshot": hdrshot, "gain_map_settings": gain_map_settings, **values}


def has_gain_map_settings(hdrshot: str) -> bool:
    """Whether this hdrshot has --gain-map-scale and the other Ultra HDR
    settings, which came after 2.10.0."""
    try:
        done = subprocess.run(
            [hdrshot, "--help"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=20,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return False
    return "--gain-map-scale" in done.stdout


if __name__ == "__main__":
    sys.exit(main())
