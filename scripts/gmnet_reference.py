"""Writes the test data that checks the SDR to HDR plugin's GMNet against
GMNet's own PyTorch code, into test_assets/gmnet:

* resize.f32: PyTorch's resizes of a made-up 23 x 17 image, as the plugin
  makes them: bicubic to 12 x 8, bicubic with antialiasing to 9 x 7 and to
  29 x 21, and bilinear to 37 x 29.
* kodim23-crop.f32: the gain map GMNet predicts for the 320 x 288 pixels of
  test_assets/kodim23.png from (96, 16), at half that size, before it is
  scaled back up: in stops over its peak of log2(5).

Each is 32-bit little-endian floats, one pixel after another, row by row,
each pixel's channels together. The network is GMNet's
(github.com/qtlark/GMNet, codes/models/modules/GMNet.py, MIT, Copyright (c)
2025 Yinuo Liao), with the weights the plugin builds in, so this checks
their order too. Needs PyTorch, NumPy and Pillow:

    uv run --with torch --with numpy --with pillow scripts/gmnet_reference.py
"""

from pathlib import Path

import numpy as np
import torch
from PIL import Image
from torch import nn
from torch.nn import functional

from gmnet_weights import ORDER, OUTPUT as WEIGHTS

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "test_assets"
FOLDER = ASSETS / "gmnet"
CROP = (96, 16, 320, 288)  # x, y, width, height


class DownConv(nn.Module):
    def __init__(self, inputs, outputs):
        super().__init__()
        self.conv = nn.Sequential(
            nn.Conv2d(inputs, outputs, 3, 2, 1),
            nn.ReLU(),
            nn.Conv2d(outputs, outputs, 3, 1, 1),
            nn.ReLU(),
            nn.Conv2d(outputs, outputs, 3, 1, 1),
            nn.ReLU(),
        )

    def forward(self, x):
        return self.conv(x)


class ResidualBlock(nn.Module):
    def __init__(self, features):
        super().__init__()
        self.conv1 = nn.Conv2d(features, features, 3, 1, 1)
        self.conv2 = nn.Conv2d(features, features, 3, 1, 1)

    def forward(self, x):
        return x + self.conv2(functional.relu(self.conv1(x)))


class SqueezeModule(nn.Module):
    def __init__(self, size, outputs, features):
        super().__init__()
        self.pool = nn.AdaptiveAvgPool2d((size, size))
        self.conv = nn.Sequential(
            nn.Conv2d(features, features * 2, 1, 1, 0),
            nn.ReLU(),
            nn.Conv2d(features * 2, features, 1, 1, 0),
            nn.ReLU(),
            nn.Conv2d(features, outputs, 1, 1, 0),
        )

    def forward(self, x):
        return self.conv(self.pool(x))


def blocks(features):
    return nn.Sequential(*(ResidualBlock(features) for _ in range(5)))


class GMNet(nn.Module):
    def __init__(self, features=64):
        super().__init__()
        self.down1 = DownConv(3, features // 4)
        self.down2 = DownConv(features // 4, features)
        self.res_y = blocks(features)
        self.sq_ker = SqueezeModule(3, features, features)
        self.sq_chn = SqueezeModule(1, features, features)
        self.sq_qmax = SqueezeModule(1, 1, features)
        self.mask_est = nn.Sequential(
            nn.Conv2d(features, features, 3, 1, 1),
            nn.ReLU(),
            nn.Conv2d(features, 1, 3, 1, 1),
            nn.Sigmoid(),
        )
        self.att_est = nn.Sigmoid()
        self.down_x = DownConv(3, features)
        self.res1 = blocks(features)
        self.res2 = blocks(features)
        self.res3 = blocks(features)
        self.upconv = nn.Conv2d(features, 4 * features, 3, 1, 1)
        self.upsampler = nn.PixelShuffle(2)
        self.HRconv = nn.Conv2d(features, features, 3, 1, 1)
        self.conv_last = nn.Conv2d(features, 1, 3, 1, 1)
        self.act = nn.ReLU(inplace=True)

    def forward(self, image, thumbnail):
        y = self.res_y(self.down2(self.down1(thumbnail)))
        kernel = self.sq_ker(y)
        channels = self.sq_chn(y)
        qmax = self.sq_qmax(y)
        x = self.res1(self.down_x(image))
        batch, features, height, width = x.shape
        mask = functional.conv2d(
            x.view(1, batch * features, height, width),
            kernel.view(batch * features, 1, 3, 3),
            padding=1,
            groups=batch * features,
        ).view(batch, features, height, width)
        x = x * self.mask_est(mask)
        x = self.res2(x) * self.att_est(channels)
        x = self.res3(x)
        out = self.act(self.upsampler(self.upconv(x)))
        out = self.conv_last(self.act(self.HRconv(out)))
        return out, qmax * out


def load():
    """GMNet with the weights the plugin builds in."""
    values = np.fromfile(WEIGHTS, dtype="<f4")
    state, at = {}, 0
    for name, shape in ORDER:
        count = int(np.prod(shape))
        state[name] = torch.from_numpy(values[at : at + count].reshape(shape).copy())
        at += count
    assert at == values.size
    network = GMNet()
    network.load_state_dict(state)
    return network.eval()


def tensor(pixels):
    """Height x width x channels to PyTorch's 1 x channels x height x width."""
    return torch.from_numpy(np.ascontiguousarray(pixels, dtype=np.float32)).permute(2, 0, 1)[None]


def pixels(batch):
    """PyTorch's 1 x channels x height x width to height x width x channels."""
    return batch[0].permute(1, 2, 0).numpy()


def write(name, arrays):
    FOLDER.mkdir(exist_ok=True)
    data = b"".join(np.ascontiguousarray(array, dtype="<f4").tobytes() for array in arrays)
    (FOLDER / name).write_bytes(data)
    print(f"Wrote {FOLDER / name}, {len(data) // 4} floats")


def resizes():
    y, x, c = np.mgrid[0:17, 0:23, 0:3]
    image = tensor(((x * 7 + y * 13 + c * 5) % 17) / 16.0)
    interpolate = functional.interpolate
    write(
        "resize.f32",
        [
            pixels(interpolate(image, size=(8, 12), mode="bicubic", align_corners=False)),
            pixels(
                interpolate(image, size=(7, 9), mode="bicubic", align_corners=False, antialias=True)
            ),
            pixels(
                interpolate(
                    image, size=(21, 29), mode="bicubic", align_corners=False, antialias=True
                )
            ),
            pixels(interpolate(image, size=(29, 37), mode="bilinear", align_corners=False)),
        ],
    )


def crop():
    """GMNet's gain map of the crop, as the plugin's gmnet::predict gives it."""
    x, y, width, height = CROP
    picture = np.asarray(Image.open(ASSETS / "kodim23.png").convert("RGB"))
    picture = picture[y : y + height, x : x + width] / 255.0
    image = tensor(picture)
    size = (max(1, round(height / 2)), max(1, round(width / 2)))
    with torch.inference_mode():
        small = functional.interpolate(image, size=size, mode="bicubic", align_corners=False)
        thumbnail = functional.interpolate(
            image, size=(256, 256), mode="bicubic", align_corners=False, antialias=True
        )
        _, normalized = load()(small.clamp(0, 1), thumbnail.clamp(0, 1))
    write("kodim23-crop.f32", [pixels(normalized[..., : size[0], : size[1]])])


def main():
    torch.set_num_threads(1)
    resizes()
    crop()


if __name__ == "__main__":
    main()
