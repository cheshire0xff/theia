"""Write an HDR test chart as a 16-bit PQ Rec.2020 PNG with a cICP chunk.

usage: hdr_test_chart.py out.png

Everything brighter than 203 nits (SDR white) is invisible when an app shows
the image in SDR, because it all clips to the same white:

* A 203-nit band holds the word HDR at 1000 nits. Readable only in HDR.
* A row of 203-nit squares, each with a circle at a higher level. Circles show
  in HDR up to about the display's peak, then merge with their neighbors.
* Gray steps from 1 to 203 nits check shadows and mid-tones in any mode.

Convert to AVIF and Ultra HDR with hdrshot; for Ultra HDR use
--sdr-white 203 --sdr-peak 203 so the SDR base clips at 203 nits too.
"""
import struct
import sys
import zlib

import numpy as np
from PIL import Image, ImageDraw, ImageFont

W, H = 1920, 1080

def pq_oetf(nits):
    y = np.clip(nits / 10000.0, 0, 1)
    m1, m2, c1, c2, c3 = 0.1593017578125, 78.84375, 0.8359375, 18.8515625, 18.6875
    p = y ** m1
    return ((c1 + c2 * p) / (1 + c3 * p)) ** m2

def font(size):
    for name in ["segoeuib.ttf", "arialbd.ttf", "DejaVuSans-Bold.ttf"]:
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            pass
    return ImageFont.load_default()

nits = np.full((H, W), 5.0, np.float32)

def paint(draw_fn, level):
    mask = Image.new("L", (W, H), 0)
    draw_fn(ImageDraw.Draw(mask))
    m = np.asarray(mask, np.float32) / 255
    nits[:] = nits * (1 - m) + level * m

def text(xy, s, size, level, anchor="mm"):
    paint(lambda d: d.text(xy, s, font=font(size), fill=255, anchor=anchor), level)

# Band with hidden word.
paint(lambda d: d.rectangle([160, 90, W - 160, 390], fill=255), 203)
text((W // 2, 240), "HDR", 220, 1000)
text((W // 2, 430), "Readable word in the band above = the app shows HDR", 30, 120)

# Highlight ladder.
levels = [203, 300, 400, 600, 800, 1000, 1500, 2000, 4000, 10000]
size, gap = 150, 20
x0 = (W - len(levels) * size - (len(levels) - 1) * gap) // 2
for i, lv in enumerate(levels):
    x = x0 + i * (size + gap)
    paint(lambda d, x=x: d.rectangle([x, 500, x + size, 500 + size], fill=255), 203)
    paint(lambda d, x=x: d.ellipse([x + 35, 535, x + size - 35, 500 + size - 35], fill=255), lv)
    text((x + size // 2, 680), str(lv), 26, 120)
text((W // 2, 730), "Square = 203 nits (SDR white). Circle = the level below it.", 30, 120)

# Shadow and mid-tone steps.
steps = [1, 2, 5, 10, 20, 50, 100, 203]
sw = 160
x0 = (W - len(steps) * sw) // 2
for i, lv in enumerate(steps):
    x = x0 + i * sw
    paint(lambda d, x=x: d.rectangle([x, 800, x + sw - 1, 960], fill=255), lv)
    text((x + sw // 2, 990), str(lv), 26, 120)
text((W // 2, 1040), "Gray steps in nits", 26, 120)

code = np.round(pq_oetf(nits) * 65535).astype(">u2")
rows = np.concatenate([np.zeros((H, 1), np.uint8), np.repeat(code[..., None], 3, 2).view(np.uint8).reshape(H, W * 6)], 1)

def chunk(t, d):
    return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, 16, 2, 0, 0, 0))
       + chunk(b"cICP", bytes([9, 16, 0, 1])) + chunk(b"IDAT", zlib.compress(rows.tobytes(), 6)) + chunk(b"IEND", b""))
open(sys.argv[1], "wb").write(png)
print(f"wrote {sys.argv[1]}: {W}x{H}, max {nits.max():.0f} nits")
