"""Recreates the README's screenshots in docs/screenshots.

Downloads the samples into target/readme-samples (about 110 MB, once), then
draws the library, image and compare views of them headlessly, with the app's
own renderer (readme_screenshots in crates/theia-gui/src/screenshots.rs).
Needs a GPU adapter and Python 3.8 or later, with no packages.

All samples are CC0; the README credits them:
* SDR photos: featured pictures from Wikimedia Commons, 1920 pixels wide.
* HDR photos: the test cuts them from Poly Haven HDRIs and saves them as
  BT.2020 PQ PNGs.
"""

import hashlib
import shutil
import subprocess
import sys
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SAMPLES = ROOT / "target" / "readme-samples"

COMMONS = "https://thumb.wikimedia.org/wikipedia/commons/thumb"
POLYHAVEN = "https://dl.polyhaven.org/file/ph-assets/HDRIs/hdr/4k"


def commons(path: str, name: str) -> str:
    """A Commons file's 1920-pixel-wide thumbnail."""
    return f"{COMMONS}/{path}/{name}/1920px-{name}"


# The file in SAMPLES, its URL and the SHA-256 the screenshots were made with.
DOWNLOADS = [
    (
        "autumn-house.jpg",
        commons("0/09", "Autumnal_Retreat_in_Old_Quebec-_A_Canvas_of_Fading_Reds_and_Vibrant_Oranges.jpg"),
        "c3d9042977477ffe91115aa1bae2752410276abb4b3f4114e7691ffd79a7da0b",
    ),
    (
        "budapest-night.jpg",
        commons("f/fd", "Sz%C3%A9chenyi_Chain_Bridge_in_Budapest_at_night.jpg"),
        "d4cba19a5dd040fdeb4a9f7aecdc4605115f2c358e63973f7ba5e4af97c03526",
    ),
    (
        "hong-kong-night.jpg",
        commons("5/51", "International_Commerce_Centre_on_Victoria_Harbour.jpg"),
        "346b12d1ad66170927d367b790f80f164f077dcd08a36db7b1dbd73037a92ec3",
    ),
    (
        "peacock.jpg",
        commons("6/6f", "Pavo_Real_Venezolano.jpg"),
        "4a5db87d0e1c72df3b1441d8f5b896adf681d6d1a1bddcd101a4bc6cb314cadb",
    ),
    (
        "river-rapids.jpg",
        commons("c/c2", "Jacques-Cartier_River_rapids_below_the_Montagne_de_la_Sautauriski.jpg"),
        "6415f5d52c70ebf320fadc548ce41e44c7dc48548d50ebed184e728dfb33803b",
    ),
    (
        "rose.jpg",
        commons("6/64", "Rosa_hybrida_salmon-orange_in_Jardin_universitaire_Roger-Van_den_Hende%2C_Quebec%2C_Canada.jpg"),
        "9bd779d912a7c7f13443d94b2f5693fd1d4f7e31b7831fd0eaa25a32ae2fbf48",
    ),
    (
        "sailboats.jpg",
        commons("7/7a", "Sunset_Key_and_Sailboats%2C_Florida%2C_2025.jpg"),
        "0f5b3f8d8872e2f32c5f021bc53af8eaea25763c4bb8eb360d5605fda36933d4",
    ),
    (
        "sunset-boats.jpg",
        commons("3/3f", "Juan_Griego_Sunset.jpg"),
        "8f9d96761a2184681a50a9fd3488e3d8f33627dd9055b8b6f3ea3232163048d3",
    ),
    (
        "hdri/cobblestone_street_night_4k.hdr",
        f"{POLYHAVEN}/cobblestone_street_night_4k.hdr",
        "74b6d68b472e4ce0f6c0bad0c8384ffea1fe003f2cd2db859a71354915cde32c",
    ),
    (
        "hdri/shanghai_bund_4k.hdr",
        f"{POLYHAVEN}/shanghai_bund_4k.hdr",
        "2e72825fd2502ae649f59035ecc9887c7d217dfe1a32e7915146d587fa2816e3",
    ),
    (
        "hdri/spruit_sunrise_4k.hdr",
        f"{POLYHAVEN}/spruit_sunrise_4k.hdr",
        "b5654f184ffa7f6e4f08d6ac5c59b46556f384dfdc2c9e8f3b982c8f4aff5b46",
    ),
    (
        "hdri/the_sky_is_on_fire_4k.hdr",
        f"{POLYHAVEN}/the_sky_is_on_fire_4k.hdr",
        "b2f8feb373c894ff8f3c40a0edbf0356ef63bea9ee35d68a7684e34a6960f990",
    ),
]


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as file:
        for block in iter(lambda: file.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def download(url: str, path: Path) -> None:
    # Wikimedia asks automated clients for a descriptive User-Agent.
    request = urllib.request.Request(url, headers={"User-Agent": "theia-readme-screenshots/0.1"})
    partial = path.with_name(path.name + ".part")
    with urllib.request.urlopen(request) as response, partial.open("wb") as file:
        shutil.copyfileobj(response, file)
    partial.replace(path)


def main() -> int:
    (SAMPLES / "hdri").mkdir(parents=True, exist_ok=True)

    # The library shows every image in the folder: drop photos no longer
    # listed, and the HDR photos, which the test makes again.
    wanted = {Path(name).name for name, _, _ in DOWNLOADS}
    for path in SAMPLES.iterdir():
        if path.is_file() and path.name not in wanted:
            path.unlink()

    for name, url, expected in DOWNLOADS:
        path = SAMPLES / name
        if not path.exists():
            print(f"Downloading {name}", flush=True)
            download(url, path)
        if sha256(path) != expected:
            # Commons can re-render its thumbnails; the shots still work.
            print(f"warning: {name} differs from the one the screenshots were made with")

    test = ["cargo", "test", "-p", "theia-gui", "readme_screenshots", "--", "--ignored"]
    if subprocess.run(test, cwd=ROOT).returncode != 0:
        print("error: the screenshots failed", file=sys.stderr)
        return 1
    print("Written to docs/screenshots")
    return 0


if __name__ == "__main__":
    sys.exit(main())
