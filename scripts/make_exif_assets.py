"""Write test_assets/exif: one small picture, on its side as a phone stores
it, in each format Pillow writes, all with the same EXIF.

Pillow is a second opinion on the format: Theia's reader and writer are both
its own, so tests against each other would agree on a shared mistake. Needs
Pillow 11.3 or newer (for AVIF):

    uv run --with pillow python scripts/make_exif_assets.py
"""

from pathlib import Path

from PIL import ExifTags, Image, TiffImagePlugin

FOLDER = Path(__file__).resolve().parent.parent / "test_assets" / "exif"

# Upright, the picture is 24 wide and 40 high: red at the top left, green at
# the top right, blue below. Turned left, as a camera held upright stores it.
UPRIGHT = Image.new("RGB", (24, 40), (0, 0, 200))
UPRIGHT.paste((220, 0, 0), (0, 0, 12, 20))
UPRIGHT.paste((0, 180, 0), (12, 0, 24, 20))
STORED = UPRIGHT.transpose(Image.Transpose.ROTATE_90)


def ratio(top: int, bottom: int) -> TiffImagePlugin.IFDRational:
    return TiffImagePlugin.IFDRational(top, bottom)


def exif() -> Image.Exif:
    tags = Image.Exif()
    tags[ExifTags.Base.Make] = "Google"
    tags[ExifTags.Base.Model] = "Pixel 9"
    tags[ExifTags.Base.Orientation] = 6
    tags[ExifTags.Base.Software] = "HDR+ 1.0"
    tags[ExifTags.Base.ImageDescription] = "A test picture"
    photo = tags.get_ifd(ExifTags.IFD.Exif)
    photo[ExifTags.Base.ExposureTime] = ratio(504, 1_000_000)
    photo[ExifTags.Base.FNumber] = ratio(168, 100)
    photo[ExifTags.Base.ISOSpeedRatings] = 45
    photo[ExifTags.Base.ExifVersion] = b"0232"
    photo[ExifTags.Base.DateTimeOriginal] = "2026:06:14 18:32:05"
    photo[ExifTags.Base.OffsetTimeOriginal] = "+02:00"
    photo[ExifTags.Base.FocalLength] = ratio(6900, 1000)
    photo[ExifTags.Base.LensModel] = "Pixel 9 back camera 6.9mm f/1.68"
    # A public landmark.
    place = tags.get_ifd(ExifTags.IFD.GPSInfo)
    place[ExifTags.GPS.GPSVersionID] = b"\x02\x03\x00\x00"
    place[ExifTags.GPS.GPSLatitudeRef] = "N"
    place[ExifTags.GPS.GPSLatitude] = (ratio(48, 1), ratio(51, 1), ratio(144, 10))
    place[ExifTags.GPS.GPSLongitudeRef] = "E"
    place[ExifTags.GPS.GPSLongitude] = (ratio(2, 1), ratio(18, 1), ratio(18, 10))
    return tags


def main() -> None:
    FOLDER.mkdir(parents=True, exist_ok=True)
    for name, options in {
        "phone.jpg": {"quality": 95, "subsampling": 0},
        "phone.png": {},
        "phone.webp": {"lossless": True},
        "phone.avif": {"quality": 90, "subsampling": "4:4:4"},
    }.items():
        STORED.save(FOLDER / name, exif=exif(), **options)
        print(name, (FOLDER / name).stat().st_size, "bytes")


if __name__ == "__main__":
    main()
