"""Show an sRGB image at a chosen SDR white by baking that display step into a PQ PNG.

usage: sdr_to_pq.py in.jpg white_nits out.png

Decodes the sRGB curve, multiplies by white_nits, converts Rec.709 primaries to
Rec.2020 and writes a 16-bit PQ PNG with a cICP chunk. Use it to see an SDR file
at an SDR white the operating system cannot set, such as 1000 nits on Windows,
whose SDR slider stops near 480. The input should be sRGB (hdrshot SDR output
is); embedded ICC profiles are ignored.
"""
import struct
import sys
import zlib

import numpy as np
from PIL import Image

M709_2020 = np.array([[0.627404, 0.329283, 0.043313], [0.069097, 0.919540, 0.011362], [0.016391, 0.088013, 0.895595]], np.float32)

def pq_oetf(nits):
    y = np.clip(nits / 10000.0, 0, 1)
    m1, m2, c1, c2, c3 = 0.1593017578125, 78.84375, 0.8359375, 18.8515625, 18.6875
    p = y ** m1
    return ((c1 + c2 * p) / (1 + c3 * p)) ** m2

src, white, dst = sys.argv[1], float(sys.argv[2]), sys.argv[3]
v = np.asarray(Image.open(src).convert("RGB"), np.float32) / 255
lin = np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)
nits = (lin * white) @ M709_2020.T
h, w, _ = nits.shape
code = np.round(pq_oetf(nits) * 65535).astype(">u2")
rows = np.concatenate([np.zeros((h, 1), np.uint8), code.view(np.uint8).reshape(h, w * 6)], 1)

def chunk(t, d):
    return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 16, 2, 0, 0, 0))
       + chunk(b"cICP", bytes([9, 16, 0, 1])) + chunk(b"IDAT", zlib.compress(rows.tobytes(), 6)) + chunk(b"IEND", b""))
open(dst, "wb").write(png)
print(f"{dst}: {w}x{h}, white {white:.0f} nits")
