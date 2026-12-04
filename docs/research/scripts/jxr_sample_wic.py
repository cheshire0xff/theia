"""Sample a WIC JPEG XR decode into a small reference file for tests.

usage: jxr_sample_wic.py dump.bin out.txt

dump.bin comes from jxr_dump_wic.ps1: width and height as int32, then RGB
float32 nits for every pixel. out.txt gets a 32 x 18 grid of pixels, the
brightest pixel, and the mean luminance, one "x y r g b" line per pixel.
"""
import sys

import numpy as np

dump, out = sys.argv[1], sys.argv[2]
with open(dump, "rb") as f:
    width, height = np.frombuffer(f.read(8), dtype="<i4")
    nits = np.frombuffer(f.read(), dtype="<f4").reshape(height, width, 3)

luminance = nits @ np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)
points = [
    (int((i + 0.5) * width / 32), int((j + 0.5) * height / 18))
    for j in range(18)
    for i in range(32)
]
y, x = np.unravel_index(np.argmax(luminance), luminance.shape)
points.append((int(x), int(y)))

with open(out, "w", newline="\n") as f:
    f.write("# WIC's decode of the JPEG XR next to this file, in nits.\n")
    f.write("# Written by docs/research/scripts/jxr_sample_wic.py.\n")
    f.write(f"size {width} {height}\n")
    f.write(f"mean_luminance {luminance.mean(dtype=np.float64):.4f}\n")
    for px, py in points:
        r, g, b = nits[py, px]
        f.write(f"{px} {py} {r:.5f} {g:.5f} {b:.5f}\n")
