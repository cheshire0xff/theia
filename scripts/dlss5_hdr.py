# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "opencv-python-headless>=4.8"]
# ///
"""Run NVIDIA's DLSS 5 neural rendering on an image with Visual Enhancer,
keeping it HDR. Made for Theia's tools file; see docs/PLUGINS.md.

    uv run --script dlss5_hdr.py <image> <output.avif>
        [--strength 100] [--style 0] [--passes 1]
        [--ve VE_CLI.exe] [--hdrshot hdrshot-cli]

Visual Enhancer (Merserk; Windows and an NVIDIA RTX card) reads and writes
only SDR. So for an HDR image this script:

1. decodes it with hdrshot into a 16-bit PQ PNG, so it reads every format
   hdrshot does (JPEG XR, AVIF, HDR PNG, Ultra HDR and more);
2. makes the SDR image DLSS 5 sees, with hdrshot's SDR curve: 203 nits is
   white, light below 75% of white stays as it is, and a curve above that
   brings the image's 99.9th percentile to white. The curve works on each
   pixel's brightest channel and scales all three alike, so hues are kept;
3. runs DLSS 5 on it with Visual Enhancer's VE_CLI, once or up to four
   times in a row;
4. changes each channel of the HDR image by the factor DLSS 5 changed its
   SDR light by. Near white the change fades out and the original is
   kept: DLSS 5 can't brighten what is white already, and darkens what
   looks blown out to it, while the HDR image has detail there;
5. writes an AVIF at quality 98 with hdrshot, as the "AVIF to keep" tool
   does, with the image's modified time.

The curve isn't undone for the change in highlights. DLSS 5 dims bright
areas by 4 to 9% evenly, a tone change made for SDR; undone, that would
grow up to four times in the highlights and dull them. Carried over as a
factor, it dims the whole image alike, as it does the SDR one.

An SDR image, such as a JPEG or a WebP, goes through DLSS 5 as it is, and
comes out as a PNG with the AVIF's name. Either way the file is named to
Theia in THEIA_RESULT.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

import cv2
import numpy as np

# 203 nits, ITU-R BT.2408's graphics white, is white in the SDR image.
SDR_WHITE = 203.0
# hdrshot's SDR curve is the identity up to this share of white...
KNEE = 0.75
# ...and brings this percentile of the brightest channel to white.
PEAK_PERCENTILE = 99.9
# DLSS 5's change is kept whole below the first SDR level (linear light
# of the brightest channel, 1 is white) and fades out to nothing at the
# second. Only the image's brightest 0.1% reaches white.
FADE = (0.90, 0.99)
# Light added to both SDR images before dividing one by the other, so
# noise near black isn't blown up: 0.004 of white is 0.8 nits.
EPSILON = 0.004
# The most one pass of DLSS 5 may brighten or darken a channel, as a factor.
# Two passes may do it twice over, and so on: a limit that didn't grow
# would cut one channel and not the others, and color the shadows.
MOST = 4.0

# Visual Enhancer has no flag for its passes, only a setting in a preset
# file. v27.5 reads those files up to this version.
PRESET_VERSION = 50

# ITU-R BT.2087: linear Rec.709 to linear Rec.2020.
REC709_TO_REC2020 = np.array(
    [
        [0.627403895934699, 0.329283038377884, 0.043313065687417],
        [0.069097289358232, 0.919540395075459, 0.011362315566309],
        [0.016391438875150, 0.088013307877226, 0.895595253247624],
    ]
)
REC2020_TO_REC709 = np.linalg.inv(REC709_TO_REC2020)
# Luminance from linear Rec.2020.
REC2020_LUMA = np.array([0.2627, 0.6780, 0.0593])

# SMPTE ST 2084 (PQ).
PQ_M1 = 2610 / 16384
PQ_M2 = 2523 / 4096 * 128
PQ_C1 = 3424 / 4096
PQ_C2 = 2413 / 4096 * 32
PQ_C3 = 2392 / 4096 * 32
# cICP for PQ Rec.2020, full range: what hdrshot reads an HDR PNG by.
CICP_PQ_REC2020 = bytes([9, 16, 0, 1])

# Light of each 8-bit sRGB code, 1 being white.
SRGB_LIGHT = np.where(
    np.arange(256) / 255 <= 0.04045,
    np.arange(256) / 255 / 12.92,
    ((np.arange(256) / 255 + 0.055) / 1.055) ** 2.4,
).astype(np.float32)


class Failed(Exception):
    """A step failed; the message says which and why."""


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("input", type=Path, help="the image")
    parser.add_argument(
        "output",
        type=Path,
        help="the AVIF to write; an SDR image gets a PNG of the same name",
    )
    parser.add_argument(
        "--strength",
        type=int,
        default=100,
        help="how strongly DLSS 5 changes the image, in percent, 0 to 200",
    )
    parser.add_argument(
        "--style",
        type=int,
        default=0,
        choices=(0, 1, 2),
        help="Visual Enhancer's style: 0, 1 or 2",
    )
    parser.add_argument(
        "--passes",
        type=int,
        default=1,
        choices=(1, 2, 3, 4),
        help="how many times DLSS 5 runs, each time on the last result",
    )
    parser.add_argument("--ve", help="VE_CLI.exe, if it isn't on PATH")
    parser.add_argument("--hdrshot", help="hdrshot-cli, if it isn't on PATH")
    arguments = parser.parse_args()
    try:
        written = run(arguments)
    except Failed as failure:
        print(failure, file=sys.stderr)
        return 1
    tell_theia(written)
    print(f"Wrote {written}")
    return 0


def run(arguments: argparse.Namespace) -> Path:
    source: Path = arguments.input.resolve()
    output: Path = arguments.output.resolve()
    if not 0 <= arguments.strength <= 200:
        raise Failed("The strength goes from 0 to 200%.")
    if not source.is_file():
        raise Failed(f"There's no image at {source}.")
    ve = program(arguments.ve, "VE_CLI", "Visual Enhancer's VE_CLI")
    hdrshot = program(arguments.hdrshot, "hdrshot-cli", "hdrshot-cli")
    dlss = Dlss(ve, arguments.strength, arguments.style, arguments.passes)
    # A WebP is always SDR, as the format holds only 8 bits, and hdrshot
    # doesn't read it; Visual Enhancer does.
    hdr = source.suffix.lower() != ".webp" and is_hdr(hdrshot, source)
    if not hdr:
        output = output.with_suffix(".png")
    if output == source:
        raise Failed(f"The output would be the image itself, {source}.")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="theia-dlss5-") as temporary:
        folder = Path(temporary)
        if hdr:
            convert_hdr(source, output, folder, hdrshot, dlss)
        else:
            say(f"DLSS 5 on the SDR image, {dlss}")
            rendered = folder / "dlss5.png"
            dlss.render(source, rendered)
            keep_time(source, rendered)
            put(rendered, output)
    return output


def convert_hdr(
    source: Path, output: Path, folder: Path, hdrshot: str, dlss: Dlss
) -> None:
    """The five steps in this file's description, for an HDR image."""
    say("Reading the image with hdrshot")
    decoded = folder / "decoded"
    decoded.mkdir()
    call(
        [hdrshot, "--hdr", "--format", "png", "--png-16bit", "--overwrite",
         "-o", str(decoded), "--name", "{name}", str(source)],
        "hdrshot couldn't read the image",
    )  # fmt: skip
    pngs = list(decoded.glob("*.png"))
    if len(pngs) != 1:
        raise Failed(f"hdrshot didn't write a PNG of {source.name}.")
    nits = read_pq_png(pngs[0])

    say("Making the SDR image DLSS 5 sees")
    # Light in Rec.709 with 1 as SDR white. Colors outside Rec.709 have a
    # channel below 0, which the SDR image clips.
    light = (nits @ REC2020_TO_REC709.T.astype(np.float32)) / np.float32(SDR_WHITE)
    brightest = light.max(axis=2)
    curve = Curve(float(np.percentile(brightest, PEAK_PERCENTILE)))
    toned = curve.forward(brightest)
    scale = np.where(brightest > 0, toned / np.maximum(brightest, 1e-12), 0)
    sdr = to_srgb8(light * scale[..., None])
    del brightest, scale
    sdr_path = folder / "sdr.png"
    write_png(sdr_path, sdr)

    say(f"DLSS 5 on that SDR image, {dlss}")
    rendered_path = folder / "rendered.png"
    dlss.render(sdr_path, rendered_path)
    rendered = read_srgb8_png(rendered_path)
    if rendered.shape != sdr.shape:
        raise Failed(
            f"Visual Enhancer gave a {rendered.shape[1]} x {rendered.shape[0]} image "
            f"for a {sdr.shape[1]} x {sdr.shape[0]} one."
        )

    say("Carrying DLSS 5's change over to the HDR image")
    gain = hdr_gain(light, toned, sdr, rendered, MOST**dlss.passes)
    # Only the change is converted back to Rec.2020, so a pixel DLSS 5
    # left alone keeps its light exactly.
    change = (light * (gain - 1)) @ REC709_TO_REC2020.T.astype(np.float32)
    changed = np.clip(nits + change * np.float32(SDR_WHITE), 0, 10000)
    say(summary(nits, changed, toned))
    del light, gain, change

    say("Writing the AVIF with hdrshot")
    pq_path = folder / "dlss5.png"
    write_png(pq_path, to_pq16(changed), cicp=CICP_PQ_REC2020)
    # hdrshot gives the AVIF the PNG's modified time: the image's.
    keep_time(source, pq_path)
    encoded = folder / "encoded"
    encoded.mkdir()
    call(
        [hdrshot, "--hdr", "--format", "avif", "--avif-quality", "98",
         "--overwrite", "-o", str(encoded), "--name", "{name}", str(pq_path)],
        "hdrshot couldn't write the AVIF",
    )  # fmt: skip
    avifs = list(encoded.glob("*.avif"))
    if len(avifs) != 1:
        raise Failed("hdrshot didn't write the AVIF.")
    put(avifs[0], output)


def hdr_gain(
    light: np.ndarray,
    toned: np.ndarray,
    sdr: np.ndarray,
    rendered: np.ndarray,
    most: float,
) -> np.ndarray:
    """What to multiply each channel of `light` by: the factor DLSS 5
    changed that channel's SDR light by, `most` at the most, faded out
    where the SDR image (`toned`, its brightest channel) was near white."""
    before = SRGB_LIGHT[sdr]
    after = SRGB_LIGHT[rendered]
    factor = (after + EPSILON) / (before + EPSILON)
    del before, after
    # A channel below 0 is a color outside Rec.709, which the SDR image
    # clipped: DLSS 5 never saw it, so it stays.
    factor = np.where(light > 0, factor, np.float32(1))
    gain = np.clip(factor, 1 / most, most)
    keep = 1 - smoothstep(FADE[0], FADE[1], toned)
    return np.exp(keep[..., None] * np.log(gain)).astype(np.float32)


class Curve:
    """hdrshot's SDR curve, on each pixel's brightest channel with 1 as SDR
    white: the identity up to KNEE, then an extended Reinhard curve that
    brings `peak` to 1, with the same slope at the knee."""

    def __init__(self, peak: float) -> None:
        # hdrshot never lets the peak be below white.
        peak = max(peak, 1.0)
        self.top = np.float32((peak - KNEE) / (1 - KNEE))

    def forward(self, value: np.ndarray) -> np.ndarray:
        above = np.maximum(value - KNEE, 0) / np.float32(1 - KNEE)
        rolled = above * (1 + above / self.top**2) / (1 + above)
        return np.where(value <= KNEE, value, KNEE + (1 - KNEE) * rolled)


class Dlss:
    """Visual Enhancer's DLSS 5 neural rendering, at a strength and style,
    run a number of times."""

    def __init__(self, ve: str, strength: int, style: int, passes: int) -> None:
        self.ve = ve
        self.strength = strength
        self.style = style
        self.passes = passes

    def __str__(self) -> str:
        times = "1 pass" if self.passes == 1 else f"{self.passes} passes"
        return f"strength {self.strength}%, style {self.style}, {times}"

    def preset(self, path: Path) -> list[str]:
        """The flags for the passes: a preset file, written to `path`. One
        pass is what Visual Enhancer does without one."""
        if self.passes == 1:
            return []
        # A preset turns off every step it doesn't name. Flags override it.
        settings = {
            "image_enabled_stages": ["neural_model"],
            "nr_passes": self.passes,
        }
        preset = {
            "format": "dlss5-visual-enhancer-settings-preset",
            "schema_version": PRESET_VERSION,
            "name": "Theia",
            "settings": settings,
        }
        path.write_text(json.dumps(preset), encoding="utf-8")
        return ["--preset", str(path)]

    def render(self, source: Path, output: Path) -> None:
        # Preset B is Visual Enhancer's own; it is named so a change to
        # Visual Enhancer's defaults doesn't change these files.
        done = call(
            [self.ve, "render", str(source), "-o", str(output),
             "--format", "png", "--bit-depth", "8",
             "--strength", f"{self.strength / 100:g}",
             "--style", str(self.style), "--nr-preset", "b",
             *self.preset(output.with_suffix(".json")),
             "--quiet", "--json"],
            "Visual Enhancer couldn't run DLSS 5",
        )  # fmt: skip
        report = last_json(done.stdout)
        item = (report.get("items") or [{}])[0]
        if not report.get("ok") or item.get("state") != "complete":
            error = item.get("error") or done.stderr.strip() or "no reason given"
            raise Failed(f"Visual Enhancer couldn't run DLSS 5: {error}")
        if not output.is_file():
            raise Failed(f"Visual Enhancer didn't write {output.name}.")


def is_hdr(hdrshot: str, source: Path) -> bool:
    done = call(
        [hdrshot, "--info", "--json", str(source)],
        "hdrshot couldn't read the image",
    )
    info = last_json(done.stdout)
    if "hdr" not in info:
        raise Failed(f"hdrshot didn't say whether {source.name} is HDR.")
    return bool(info["hdr"])


def read_pq_png(path: Path) -> np.ndarray:
    """An HDR PNG from hdrshot as light in nits, linear Rec.2020."""
    data = path.read_bytes()
    if cicp_of(data) != CICP_PQ_REC2020[:2]:
        raise Failed("hdrshot's PNG isn't PQ Rec.2020.")
    image = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_UNCHANGED)
    if image is None or image.dtype != np.uint16 or image.ndim != 3:
        raise Failed("hdrshot's PNG isn't 16-bit color.")
    rgb = np.ascontiguousarray(image[..., 2::-1])
    signal = rgb.astype(np.float32) / np.float32(65535)
    power = np.power(signal, np.float32(1 / PQ_M2))
    ratio = np.maximum(power - np.float32(PQ_C1), 0) / (
        np.float32(PQ_C2) - np.float32(PQ_C3) * power
    )
    return np.power(ratio, np.float32(1 / PQ_M1)) * np.float32(10000)


def to_pq16(nits: np.ndarray) -> np.ndarray:
    """Light in nits, linear Rec.2020, as 16-bit PQ."""
    power = np.power(nits / np.float32(10000), np.float32(PQ_M1))
    signal = np.power(
        (np.float32(PQ_C1) + np.float32(PQ_C2) * power)
        / (1 + np.float32(PQ_C3) * power),
        np.float32(PQ_M2),
    )
    return np.round(signal * 65535).astype(np.uint16)


def to_srgb8(light: np.ndarray) -> np.ndarray:
    """Linear light, 1 being white, as 8-bit sRGB, clipped."""
    light = np.clip(light, 0, 1)
    coded = np.where(
        light <= 0.0031308,
        light * 12.92,
        1.055 * np.power(light, np.float32(1 / 2.4)) - 0.055,
    )
    return np.round(coded * 255).astype(np.uint8)


def read_srgb8_png(path: Path) -> np.ndarray:
    image = cv2.imdecode(np.fromfile(path, np.uint8), cv2.IMREAD_UNCHANGED)
    if image is None or image.ndim != 3:
        raise Failed(f"Couldn't read {path.name} as a color image.")
    if image.dtype == np.uint16:
        image = np.round(image / 257).astype(np.uint8)
    return np.ascontiguousarray(image[..., 2::-1])


def write_png(path: Path, rgb: np.ndarray, cicp: bytes | None = None) -> None:
    """Write `rgb` as a PNG, fast rather than small: these files are
    temporary. `cicp` adds a cICP chunk after the header."""
    done, encoded = cv2.imencode(
        ".png", np.ascontiguousarray(rgb[..., ::-1]), [cv2.IMWRITE_PNG_COMPRESSION, 1]
    )
    if not done:
        raise Failed(f"Couldn't write {path.name}.")
    data = encoded.tobytes()
    if cicp is not None:
        # The signature and the IHDR chunk always take the first 33 bytes.
        data = data[:33] + chunk(b"cICP", cicp) + data[33:]
    path.write_bytes(data)


def chunk(kind: bytes, body: bytes) -> bytes:
    crc = zlib.crc32(kind + body) & 0xFFFFFFFF
    return len(body).to_bytes(4, "big") + kind + body + crc.to_bytes(4, "big")


def cicp_of(data: bytes) -> bytes | None:
    """A PNG's cICP primaries and transfer, or None without the chunk."""
    at = 8
    while at + 8 <= len(data):
        length = int.from_bytes(data[at : at + 4], "big")
        kind = data[at + 4 : at + 8]
        if kind == b"cICP":
            return data[at + 8 : at + 10]
        if kind == b"IDAT":
            return None
        at += 12 + length
    return None


def summary(before: np.ndarray, after: np.ndarray, toned: np.ndarray) -> str:
    """One line on how much DLSS 5 changed the HDR image."""
    luma = REC2020_LUMA.astype(np.float32)
    old = before @ luma
    new = after @ luma
    lit = old > 1
    change = np.abs(new[lit] / old[lit] - 1) if lit.any() else np.zeros(1)
    kept = float(np.mean(toned >= FADE[1])) * 100
    return (
        f"Median change {np.median(change) * 100:.1f}%, average light "
        f"{old.mean():.1f} to {new.mean():.1f} nits, {kept:.1f}% kept as it was near white"
    )


def smoothstep(low: float, high: float, value: np.ndarray) -> np.ndarray:
    t = np.clip((value - low) / (high - low), 0, 1)
    return t * t * (3 - 2 * t)


def program(given: str | None, name: str, label: str) -> str:
    found = shutil.which(given or name)
    if found is None:
        where = f"at {given}" if given else "on PATH"
        raise Failed(f"{label} wasn't found {where}.")
    return found


def call(command: list[str], failure: str) -> subprocess.CompletedProcess[str]:
    """Run a program, keeping what it prints to show if it fails."""
    try:
        done = subprocess.run(
            command,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
        )
    except OSError as error:
        raise Failed(f"{failure}: {error}") from error
    if done.returncode != 0:
        printed = (done.stderr.strip() or done.stdout.strip())[-2000:]
        raise Failed(f"{failure} (exit code {done.returncode}).\n{printed}")
    return done


def last_json(printed: str) -> dict:
    """The last line of `printed` that is a JSON object."""
    for line in reversed(printed.splitlines()):
        line = line.strip()
        if line.startswith("{"):
            try:
                return json.loads(line)
            except json.JSONDecodeError:
                continue
    return {}


def keep_time(source: Path, path: Path) -> None:
    times = source.stat()
    os.utime(path, (times.st_atime, times.st_mtime))


def put(path: Path, destination: Path) -> None:
    """Move a finished file into place, replacing one an earlier run left,
    also onto another drive."""
    try:
        os.replace(path, destination)
    except OSError:
        shutil.copy2(path, destination)


def tell_theia(path: Path) -> None:
    """Name the file to Theia, whose notice then opens it with Compare."""
    result = os.environ.get("THEIA_RESULT")
    if result:
        with open(result, "a", encoding="utf-8") as file:
            file.write(f"output={path}\n")


def say(line: str) -> None:
    # Theia shows a tool's last line as its progress.
    print(line, flush=True)


if __name__ == "__main__":
    sys.exit(main())
