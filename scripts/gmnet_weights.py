"""Writes GMNet's real-world weights as the file the SDR to HDR plugin builds in.

GMNet (Liao et al., "Learning Gain Map for Inverse Tone Mapping", ICLR 2025,
github.com/qtlark/GMNet, MIT) publishes its weights as a PyTorch checkpoint.
This reads it without PyTorch and writes its 126 tensors as little-endian
32-bit floats, one after another, in the order the plugin reads them
(ORDER below), each in PyTorch's own layout: a convolution's weights by
output channel, input channel, row and column, then its biases.

    python scripts/gmnet_weights.py [G_realworld.pth]

Without a file it downloads the checkpoint from GMNet's repository, at the
commit that last changed it. Either way the checkpoint must have the SHA-256
below. Needs Python 3.8 or later, with no packages.

The checkpoint is a zip of a pickle and the tensors' bytes. The pickle is
read with only the few names a checkpoint of plain tensors uses, so it
can't run code.
"""

import collections
import hashlib
import io
import pickle
import struct
import sys
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "theia-plugins" / "src" / "sdr_to_hdr" / "gmnet-realworld.bin"
URL = (
    "https://github.com/qtlark/GMNet/raw/97e8fabb691058e75284b31367ce26108f480693"
    "/checkpoints/G_realworld.pth"
)
SHA256 = "83bf27bcdbf6eacfdef37f0e24ed6d79152b7386620c012ae509a59a895c875f"
PARAMETERS = 1_921_827


def convolutions():
    """Each convolution's name, input channels, output channels and size, in
    the order the plugin builds the network (sdr_to_hdr/gmnet.rs)."""

    def down(name, inputs, outputs):
        yield f"{name}.conv.0", inputs, outputs, 3
        yield f"{name}.conv.2", outputs, outputs, 3
        yield f"{name}.conv.4", outputs, outputs, 3

    def blocks(name):
        for block in range(5):
            yield f"{name}.{block}.conv1", 64, 64, 3
            yield f"{name}.{block}.conv2", 64, 64, 3

    def squeeze(name, outputs):
        yield f"{name}.conv.0", 64, 128, 1
        yield f"{name}.conv.2", 128, 64, 1
        yield f"{name}.conv.4", 64, outputs, 1

    # The global branch, which reads a thumbnail of the image.
    yield from down("down1", 3, 16)
    yield from down("down2", 16, 64)
    yield from blocks("res_y")
    yield from squeeze("sq_ker", 64)
    yield from squeeze("sq_chn", 64)
    yield from squeeze("sq_qmax", 1)
    yield "mask_est.0", 64, 64, 3
    yield "mask_est.2", 64, 1, 3
    # The local branch, which reads the image.
    yield from down("down_x", 3, 64)
    yield from blocks("res1")
    yield from blocks("res2")
    yield from blocks("res3")
    yield "upconv", 64, 256, 3
    yield "HRconv", 64, 64, 3
    yield "conv_last", 64, 1, 3


def order():
    """Each tensor's name and shape, in the file's order."""
    for name, inputs, outputs, size in convolutions():
        yield f"{name}.weight", (outputs, inputs, size, size)
        yield f"{name}.bias", (outputs,)


ORDER = list(order())


class Storage:
    """A tensor's bytes in the checkpoint: data/<key>, of `count` floats."""

    def __init__(self, key, count):
        self.key = key
        self.count = count


class Tensor:
    def __init__(self, storage, offset, shape, stride):
        self.storage = storage
        self.offset = offset
        self.shape = tuple(shape)
        self.stride = tuple(stride)


def rebuild_tensor(storage, offset, shape, stride, *_):
    return Tensor(storage, offset, shape, stride)


FLOAT = object()


class Checkpoint(pickle.Unpickler):
    """Knows only the names a state dict of 32-bit float tensors uses."""

    NAMES = {
        ("collections", "OrderedDict"): collections.OrderedDict,
        ("torch._utils", "_rebuild_tensor_v2"): rebuild_tensor,
        ("torch", "FloatStorage"): FLOAT,
    }

    def find_class(self, module, name):
        try:
            return self.NAMES[(module, name)]
        except KeyError:
            raise pickle.UnpicklingError(f"Not a plain checkpoint: it uses {module}.{name}")

    def persistent_load(self, pid):
        kind, storage_type, key, _location, count = pid
        if kind != "storage" or storage_type is not FLOAT:
            raise pickle.UnpicklingError(f"Not 32-bit floats: {pid!r}")
        return Storage(key, count)


def read_checkpoint(data):
    """The checkpoint's tensors by name, each as a list of floats in
    PyTorch's layout."""
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        (pickled,) = [name for name in archive.namelist() if name.endswith("/data.pkl")]
        folder = pickled[: -len("data.pkl")]
        byteorder = f"{folder}byteorder"
        if byteorder in archive.namelist() and archive.read(byteorder) != b"little":
            raise ValueError("The checkpoint isn't little-endian")
        state = Checkpoint(io.BytesIO(archive.read(pickled))).load()
        tensors = {}
        for name, tensor in state.items():
            count = 1
            for size in tensor.shape:
                count *= size
            # A contiguous tensor's strides: each dimension the product of
            # the ones after it.
            contiguous, step = [], 1
            for size in reversed(tensor.shape):
                contiguous.append(step)
                step *= size
            if tensor.stride != tuple(reversed(contiguous)):
                raise ValueError(f"{name} isn't contiguous")
            raw = archive.read(f"{folder}data/{tensor.storage.key}")
            start = tensor.offset * 4
            values = struct.unpack(f"<{count}f", raw[start : start + count * 4])
            # Trained on several GPUs, the names start with "module.".
            tensors[name.removeprefix("module.")] = (tensor.shape, values)
    return tensors


def main():
    if len(sys.argv) > 2:
        sys.exit(__doc__)
    if len(sys.argv) == 2:
        data = Path(sys.argv[1]).read_bytes()
    else:
        print(f"Downloading {URL}")
        with urllib.request.urlopen(URL, timeout=120) as response:
            data = response.read()
    digest = hashlib.sha256(data).hexdigest()
    if digest != SHA256:
        sys.exit(f"The checkpoint's SHA-256 is {digest}, not {SHA256}")
    tensors = read_checkpoint(data)
    names = [name for name, _ in ORDER]
    if sorted(tensors) != sorted(names):
        sys.exit(f"The checkpoint's tensors aren't GMNet's: {sorted(set(tensors) ^ set(names))}")
    out = bytearray()
    for name, shape in ORDER:
        found, values = tensors[name]
        if found != shape:
            sys.exit(f"{name} is {found}, not {shape}")
        out += struct.pack(f"<{len(values)}f", *values)
    if len(out) != PARAMETERS * 4:
        sys.exit(f"{len(out) // 4} parameters, not {PARAMETERS}")
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_bytes(out)
    print(f"Wrote {len(ORDER)} tensors, {PARAMETERS} parameters, to {OUTPUT}")
    print(f"SHA-256 {hashlib.sha256(out).hexdigest()}")


if __name__ == "__main__":
    main()
