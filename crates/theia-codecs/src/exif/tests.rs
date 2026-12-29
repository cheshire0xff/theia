use std::path::{Path, PathBuf};

use super::*;
use crate::{Samples, load_image_from_path};

fn asset(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test_assets")
        .join(name)
}

/// A directory entry: its number, type, count and value bytes.
type Entry = (u16, u16, u32, Vec<u8>);

fn ascii(id: u16, text: &str) -> Entry {
    let bytes = [text.as_bytes(), b"\0"].concat();
    (id, 2, bytes.len() as u32, bytes)
}

fn short(id: u16, value: u16) -> Entry {
    (id, 3, 1, value.to_be_bytes().to_vec())
}

fn long(id: u16, value: u32) -> Entry {
    (id, 4, 1, value.to_be_bytes().to_vec())
}

fn fractions(id: u16, parts: &[[u32; 2]]) -> Entry {
    let bytes = parts.iter().flatten().flat_map(|n| n.to_be_bytes());
    (id, 5, parts.len() as u32, bytes.collect())
}

/// A big-endian directory at `at`, its long values after it.
fn directory(at: usize, entries: &[Entry], next: u32) -> Vec<u8> {
    let mut values_at = at + 2 + entries.len() * 12 + 4;
    let mut out = (entries.len() as u16).to_be_bytes().to_vec();
    let mut values = Vec::<u8>::new();
    for (id, kind, count, value) in entries {
        out.extend(id.to_be_bytes());
        out.extend(kind.to_be_bytes());
        out.extend(count.to_be_bytes());
        if value.len() > 4 {
            out.extend((values_at as u32).to_be_bytes());
            values.extend(value);
            values_at += value.len();
        } else {
            let mut inline = value.clone();
            inline.resize(4, 0);
            out.extend(inline);
        }
    }
    out.extend(next.to_be_bytes());
    out.extend(values);
    out
}

/// A TIFF structure of the image's, the photo's and the location's tags.
fn tiff(image: &[Entry], photo: &[Entry], place: &[Entry]) -> Vec<u8> {
    let first = |photo_at: u32, place_at: u32| {
        let mut entries = image.to_vec();
        if !photo.is_empty() {
            entries.push(long(EXIF_IFD, photo_at));
        }
        if !place.is_empty() {
            entries.push(long(GPS_IFD, place_at));
        }
        directory(8, &entries, 0)
    };
    let photo_at = 8 + first(0, 0).len();
    let photo_directory = directory(photo_at, photo, 0);
    let place_at = photo_at + photo_directory.len();
    [
        b"MM\0\x2a\0\0\0\x08".to_vec(),
        first(photo_at as u32, place_at as u32),
        photo_directory,
        directory(place_at, place, 0),
    ]
    .concat()
}

fn texts(exif: &Exif) -> Vec<(String, String)> {
    exif.tags
        .iter()
        .map(|tag| (tag.name(), tag.text()))
        .collect()
}

/// Pillow's files, in each format it writes: the same tags, in the file's
/// order, and the picture upright.
#[test]
fn every_format_gives_its_tags_and_an_upright_picture() {
    for name in ["phone.jpg", "phone.png", "phone.webp", "phone.avif"] {
        let image = load_image_from_path(&asset("exif").join(name)).unwrap();
        let exif = image.source.exif.as_ref().expect(name);
        assert!(!exif.damaged, "{name}");
        assert_eq!(exif.camera().as_deref(), Some("Google Pixel 9"), "{name}");
        assert_eq!(exif.software(), Some("HDR+ 1.0"));
        assert_eq!(exif.description(), Some("A test picture"));
        assert_eq!(exif.taken(), Some("2026:06:14 18:32:05"));
        assert_eq!(exif.taken_offset(), Some("+02:00"));
        assert!(exif.has_location(), "{name}");
        let texts = texts(exif);
        for (tag, text) in [
            ("ExposureTime", "1/1984 s"),
            ("FNumber", "f/1.68"),
            ("PhotographicSensitivity", "45"),
            ("ExifVersion", "0232"),
            ("FocalLength", "6.9 mm"),
            ("GPSVersionID", "2.3.0.0"),
            ("GPSLatitudeRef", "North (N)"),
            ("GPSLatitude", "48° 51′ 14.4″"),
            ("GPSLongitude", "2° 18′ 1.8″"),
        ] {
            assert!(
                texts.contains(&(tag.to_owned(), text.to_owned())),
                "{name}: {tag} should be {text} in {texts:?}"
            );
        }

        // Red at the top left, green at the top right, blue below.
        assert_eq!((image.width, image.height), (24, 40), "{name}");
        let near = |x, y, wanted: [f32; 3]| {
            let pixel = image.pixel(x, y).unwrap();
            let apart = (0..3).map(|c| (pixel[c] - wanted[c]).abs());
            let apart = apart.fold(0.0, f32::max);
            assert!(apart < 0.05, "{name} at {x}, {y}: {pixel:?}");
        };
        near(3, 5, [220.0 / 255.0, 0.0, 0.0]);
        near(20, 5, [0.0, 180.0 / 255.0, 0.0]);
        near(12, 35, [0.0, 0.0, 200.0 / 255.0]);
    }
}

/// The photo that came with Theia's color tests, which Photoshop wrote
/// with a thumbnail. Files without EXIF have none.
#[test]
fn a_photoshop_file_has_its_thumbnail_s_tags() {
    let image = load_image_from_path(&asset("R2020-sRGB-color-ring.jpg")).unwrap();
    let exif = image.source.exif.expect("Photoshop writes EXIF");
    assert!(!exif.damaged);
    assert!(exif.software().unwrap().starts_with("Adobe Photoshop"));
    assert!(exif.tags.iter().any(|tag| tag.group == Group::Thumbnail));
    assert!(!exif.has_location());
    for name in [
        "kodim07.png",
        "hdr-chart-q98.avif",
        "hdr-chart-pq-sdr-look.jpg",
    ] {
        let image = load_image_from_path(&asset(name)).unwrap();
        assert_eq!(image.source.exif, None, "{name}");
    }
}

/// A JPEG XR file is a directory itself: what it says of its pixels isn't
/// EXIF, and what it says of how it was made is.
#[test]
fn a_jpeg_xr_file_s_own_tags_are_left_out() {
    let entry = |id: u16, kind: u16, count: u32, value: u32| {
        [
            &id.to_le_bytes()[..],
            &kind.to_le_bytes(),
            &count.to_le_bytes(),
            &value.to_le_bytes(),
        ]
        .concat()
    };
    let pixels = [entry(0xBC80, 4, 1, 3840), entry(0xBC81, 4, 1, 2160)].concat();
    let start = [&b"II\xBC\x01"[..], &8u32.to_le_bytes()].concat();
    let plain = [&start[..], &2u16.to_le_bytes(), &pixels, &[0; 4]].concat();
    assert_eq!(in_jxr(&plain), None);
    // "abc" fits in the entry.
    let named = [
        &start[..],
        &3u16.to_le_bytes(),
        &entry(SOFTWARE, 2, 4, u32::from_le_bytes(*b"abc\0")),
        &pixels,
        &[0; 4],
    ]
    .concat();
    assert_eq!(
        texts(&in_jxr(&named).unwrap()),
        [("Software".into(), "abc".into())]
    );
}

#[test]
fn values_read_as_people_say_them() {
    let exif = Exif::from_tiff(&tiff(
        &[
            short(ORIENTATION, 6),
            short(0x0128, 2),
            (0xFDE8, 3, 2, vec![0, 1, 0, 2]),
        ],
        &[
            fractions(EXPOSURE_TIME, &[[1, 2]]),
            (
                0x9204,
                10,
                1,
                [(-2i32).to_be_bytes(), 3i32.to_be_bytes()].concat(),
            ),
            fractions(0x9206, &[[u32::MAX, 1]]),
            fractions(0x920A, &[[0, 0]]),
            (0x9101, 7, 4, vec![1, 2, 3, 0]),
            (0x927C, 7, 51_386, vec![7; 51_386]),
            (0xA301, 7, 1, vec![1]),
            short(0x9207, 77),
            short(0x9209, 16),
            fractions(0xA432, &[[24, 1], [70, 1], [28, 10], [28, 10]]),
        ],
        &[
            fractions(0x07, &[[16, 1], [5, 1], [4, 1]]),
            (0x05, 1, 1, vec![0]),
        ],
    ))
    .unwrap();
    assert!(!exif.damaged);
    let expected = [
        ("Orientation", "Turn right to view (6)"),
        ("ResolutionUnit", "Inch (2)"),
        ("0xFDE8", "1, 2"),
        ("ExposureTime", "0.5 s"),
        ("ExposureBiasValue", "-0.67 EV"),
        ("SubjectDistance", "Infinity"),
        ("FocalLength", "Unknown"),
        ("ComponentsConfiguration", "Y, Cb, Cr"),
        ("MakerNote", "51,386 bytes"),
        ("SceneType", "Directly photographed (1)"),
        ("MeteringMode", "77"),
        ("Flash", "Off (16)"),
        ("LensSpecification", "24, 70, 2.8, 2.8"),
        ("GPSTimeStamp", "16:05:04"),
        ("GPSAltitudeRef", "Above sea level (0)"),
    ];
    let expected = expected.map(|(name, text)| (name.to_owned(), text.to_owned()));
    assert_eq!(texts(&exif), expected);
}

#[test]
fn text_is_read_in_any_encoding_and_made_safe_to_print() {
    let comment = |bytes: &[u8]| {
        let exif = Exif::from_tiff(&tiff(
            &[],
            &[(USER_COMMENT, 7, bytes.len() as u32, bytes.to_vec())],
            &[],
        ));
        exif.unwrap().tags[0].text()
    };
    assert_eq!(comment(b"ASCII\0\0\0a prompt"), "a prompt");
    // Little-endian text in a big-endian file, as many programs write it.
    assert_eq!(comment(b"UNICODE\0h\0i\0"), "hi");
    assert_eq!(comment(b"UNICODE\0\0h\0i"), "hi");
    assert_eq!(comment(b"JIS\0\0\0\0\0ab"), "10 bytes");

    let described = |bytes: &[u8]| {
        let entry = (IMAGE_DESCRIPTION, 2, bytes.len() as u32, bytes.to_vec());
        let exif = Exif::from_tiff(&tiff(&[entry], &[], &[])).unwrap();
        exif.description().map(str::to_owned)
    };
    assert_eq!(
        described("zdjęcie\0".as_bytes()).as_deref(),
        Some("zdjęcie")
    );
    assert_eq!(described(b"caf\xE9\0").as_deref(), Some("café"));
    assert_eq!(described(b"one\r\ntwo\0").as_deref(), Some("one\ntwo"));
    assert_eq!(described(b"\x1B[31mred\x07\0").as_deref(), Some("[31mred"));
    assert_eq!(described("a\u{202E}b\0".as_bytes()).as_deref(), Some("ab"));
    assert_eq!(described(b"Canon\0left over\0").as_deref(), Some("Canon"));
    assert_eq!(described(b"        \0"), None);
}

#[test]
fn the_camera_isn_t_named_twice() {
    let camera = |make: &str, model: &str| {
        let mut entries = Vec::new();
        if !make.is_empty() {
            entries.push(ascii(MAKE, make));
        }
        if !model.is_empty() {
            entries.push(ascii(MODEL, model));
        }
        Exif::from_tiff(&tiff(&entries, &[], &[])).and_then(|exif| exif.camera())
    };
    assert_eq!(
        camera("Google", "Pixel 9").as_deref(),
        Some("Google Pixel 9")
    );
    assert_eq!(
        camera("Canon", "Canon EOS R5").as_deref(),
        Some("Canon EOS R5")
    );
    assert_eq!(
        camera("NIKON CORPORATION", "NIKON D850").as_deref(),
        Some("NIKON D850")
    );
    assert_eq!(camera("", "DSC").as_deref(), Some("DSC"));
    assert_eq!(camera("", ""), None);
}

#[test]
fn a_date_that_was_never_set_is_no_date() {
    let taken = |text: &str| {
        let exif = Exif::from_tiff(&tiff(&[], &[ascii(DATE_TIME_ORIGINAL, text)], &[])).unwrap();
        exif.taken().map(str::to_owned)
    };
    assert_eq!(
        taken("2026:06:14 18:32:05").as_deref(),
        Some("2026:06:14 18:32:05")
    );
    for text in [
        "0000:00:00 00:00:00",
        "    :  :     :  :  ",
        "2026-06-14",
        "",
    ] {
        assert_eq!(taken(text), None, "{text}");
    }
}

/// A phone that doesn't know where it is may still write the directory.
#[test]
fn a_position_without_numbers_is_no_location() {
    let place = |latitude: &[[u32; 2]], longitude: &[[u32; 2]]| {
        Exif::from_tiff(&tiff(
            &[short(ORIENTATION, 1)],
            &[],
            &[
                (0x00, 1, 4, vec![2, 3, 0, 0]),
                fractions(GPS_LATITUDE, latitude),
                fractions(GPS_LONGITUDE, longitude),
            ],
        ))
        .unwrap()
        .has_location()
    };
    assert!(
        place(&[[0, 1]; 3], &[[0, 1]; 3]),
        "off West Africa, but a place"
    );
    assert!(!place(&[[0, 0]; 3], &[[0, 0]; 3]));
    let without = Exif::from_tiff(&tiff(&[], &[], &[(0x00, 1, 4, vec![2, 3, 0, 0])])).unwrap();
    assert!(!without.has_location());
}

#[test]
fn damage_is_said_and_what_can_be_read_is_kept() {
    let good = tiff(
        &[ascii(SOFTWARE, "a program")],
        &[ascii(DATE_TIME_ORIGINAL, "2026:06:14 18:32:05")],
        &[(0x00, 1, 4, vec![2, 3, 0, 0])],
    );
    assert!(!Exif::from_tiff(&good).unwrap().damaged);
    // No header, or nothing after it.
    for bytes in [&b""[..], b"not a tiff", &good[..6]] {
        assert_eq!(Exif::from_tiff(bytes), Some(Exif::unreadable()));
    }
    // The location's directory is cut off: a location may be missing.
    let cut = Exif::from_tiff(&good[..good.len() - 12]).unwrap();
    assert!(cut.damaged);
    assert_eq!(cut.software(), Some("a program"));
    // One value outside the file is that tag's trouble.
    let entry = (SOFTWARE, 2, 5000, vec![0; 8]);
    let exif = Exif::from_tiff(&tiff(&[entry], &[], &[])).unwrap();
    assert!(!exif.damaged);
    assert_eq!(texts(&exif), [("Software".into(), "Can't be read".into())]);
    // An empty directory is no EXIF.
    assert_eq!(Exif::from_tiff(&tiff(&[], &[], &[])), None);
}

/// Some programs take the location out by zeroing its pointer. The header
/// it then points to is no list of tags.
#[test]
fn a_zeroed_pointer_is_no_directory() {
    let entries = [long(EXIF_IFD, 0), long(GPS_IFD, 0), short(ORIENTATION, 6)];
    let file = [
        b"MM\0\x2a\0\0\0\x08".to_vec(),
        directory(8, &entries, 0),
        vec![0; 400],
    ]
    .concat();
    let exif = Exif::from_tiff(&file).unwrap();
    assert!(!exif.damaged);
    assert!(!exif.has_location());
    assert_eq!(
        texts(&exif),
        [("Orientation".into(), "Turn right to view (6)".into())]
    );
}

/// A pointer to a thumbnail that isn't there may lead anywhere in the
/// block. What is there isn't listed as the thumbnail's tags.
#[test]
fn a_stale_thumbnail_pointer_lists_nothing() {
    let entries = [short(ORIENTATION, 1)];
    let start = [b"MM\0\x2a\0\0\0\x08".to_vec(), directory(8, &entries, 30)].concat();
    let stale = [start, vec![0xAB; 200]].concat();
    let exif = Exif::from_tiff(&stale).unwrap();
    assert!(!exif.damaged);
    assert_eq!(texts(&exif), [("Orientation".into(), "Upright (1)".into())]);
}

/// Tags that share one long text cost its length each, also when none of
/// it can be shown.
#[test]
fn a_text_of_control_characters_counts_as_read() {
    let length = MOST_BYTES as u32 / 2;
    let count = 100u32;
    let text_at = 8 + 2 + count * 12 + 4;
    let mut file = [&b"MM\0\x2a\0\0\0\x08"[..], &(count as u16).to_be_bytes()].concat();
    for _ in 0..count {
        file.extend(COPYRIGHT.to_be_bytes());
        file.extend(2u16.to_be_bytes());
        file.extend(length.to_be_bytes());
        file.extend(text_at.to_be_bytes());
    }
    file.extend([0; 4]);
    file.extend(vec![1; length as usize]);
    let exif = Exif::from_tiff(&file).unwrap();
    let read = exif
        .tags
        .iter()
        .filter(|tag| matches!(tag.value, Value::Text(_)));
    assert_eq!(read.count(), 2);
    assert_eq!(exif.tags[2].text(), "524,288 bytes");
}

/// Directories that point at themselves or each other end, and what they
/// repeat stays small.
#[test]
fn loops_and_repeats_end() {
    // The first directory is its own photo directory and location.
    let entries = [long(EXIF_IFD, 8), long(GPS_IFD, 8), short(ORIENTATION, 1)];
    let looped = [b"MM\0\x2a\0\0\0\x08".to_vec(), directory(8, &entries, 8)].concat();
    let exif = Exif::from_tiff(&looped).unwrap();
    assert!(exif.tags.len() < 20, "{}", exif.tags.len());

    // Many entries that share one long text.
    let text = "x".repeat(60_000);
    let count = 5000u32;
    let text_at = 8 + 2 + count * 12 + 4;
    let mut file = [&b"MM\0\x2a\0\0\0\x08"[..], &(count as u16).to_be_bytes()].concat();
    for _ in 0..count {
        file.extend(SOFTWARE.to_be_bytes());
        file.extend(2u16.to_be_bytes());
        file.extend((text.len() as u32).to_be_bytes());
        file.extend(text_at.to_be_bytes());
    }
    file.extend([0; 4]);
    file.extend(text.as_bytes());
    let exif = Exif::from_tiff(&file).unwrap();
    assert!(exif.damaged && exif.tags.len() <= MOST_TAGS);
    let kept: usize = exif.tags.iter().map(|tag| tag.text().len()).sum();
    assert!(kept < 2 * MOST_BYTES, "{kept} bytes");
}

/// Any byte wrong, or the end missing: never a panic, in any format.
#[test]
fn broken_files_never_panic() {
    type Find = fn(&[u8]) -> Option<Exif>;
    let read = |name: &str| std::fs::read(asset("exif").join(name)).unwrap();
    let avif =
        |file: &[u8]| crate::decoder::avif::exif_item(file).and_then(|item| in_avif_item(&item));
    let jxr = [
        &b"II\xBC\x01\x08\0\0\0\x02\0"[..],
        &[0x31, 0x01, 2, 0, 9, 0, 0, 0, 30, 0, 0, 0],
        &[0x69, 0x87, 4, 0, 1, 0, 0, 0, 8, 0, 0, 0],
        &[0; 16],
    ]
    .concat();
    for (file, find) in [
        (read("phone.jpg"), in_jpeg as Find),
        (read("phone.png"), in_png),
        (read("phone.webp"), in_webp),
        (read("phone.avif"), avif),
        (jxr, in_jxr),
    ] {
        let look = |bytes: &[u8]| {
            if let Some(exif) = find(bytes) {
                texts(&exif);
                exif.orientation();
                exif.has_location();
                exif.camera();
            }
        };
        look(&file);
        for end in 0..file.len() {
            look(&file[..end]);
        }
        let mut bytes = file.clone();
        for at in 0..file.len() {
            for value in [0x00, 0x01, 0x7F, 0x80, 0xFF, file[at] ^ 0x10] {
                bytes[at] = value;
                look(&bytes);
            }
            bytes[at] = file[at];
        }
        // Wrong in many places at once, the same way each time.
        let mut state = 0x9E37_79B9u32;
        for _ in 0..20_000 {
            let mut bytes = file.clone();
            for _ in 0..4 {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (state >> 8) as usize % bytes.len();
                bytes[at] = state as u8 ^ (state >> 24) as u8;
            }
            look(&bytes);
        }
    }
}

/// An Ultra HDR photo on its side: the gain map turns with its base.
#[test]
fn the_gain_map_turns_with_its_image() {
    let file = std::fs::read(asset("hdr-chart-ultrahdr.jpg")).unwrap();
    let upright = load_image_from_path(&asset("hdr-chart-ultrahdr.jpg")).unwrap();
    let tiff = tiff(&[short(ORIENTATION, 8)], &[], &[]);
    let body = [b"Exif\0\0".to_vec(), tiff].concat();
    let segment = [
        &[0xFF, 0xE1][..],
        &(body.len() as u16 + 2).to_be_bytes(),
        &body,
    ]
    .concat();
    // Both ways of finding the map still hold: the XMP's counts from the
    // file's end, and MPF's from its own place, which moves along.
    let turned_file = [&file[..2], &segment, &file[2..]].concat();
    let path = std::env::temp_dir().join(format!("theia-turned-{}.jpg", std::process::id()));
    std::fs::write(&path, turned_file).unwrap();
    let turned = load_image_from_path(&path);
    std::fs::remove_file(&path).ok();
    let turned = turned.unwrap();
    assert_eq!(
        (turned.width, turned.height),
        (upright.height, upright.width)
    );
    let (map, turned_map) = (upright.gain_map.unwrap(), turned.gain_map.unwrap());
    assert_eq!(
        (turned_map.width, turned_map.height),
        (map.height, map.width)
    );
    let (Samples::U8(before), Samples::U8(after)) = (&upright.samples, &turned.samples) else {
        panic!("8-bit samples");
    };
    // Turned left: the right end of the first row is the first corner.
    let (width, height) = (upright.width as usize, upright.height as usize);
    for (x, y) in [(0, 0), (width - 1, 0), (700, 200), (width - 1, height - 1)] {
        let from = y * width + x;
        let to = (width - 1 - x) * height + y;
        assert_eq!(before[from * 4..][..4], after[to * 4..][..4], "{x}, {y}");
        assert_eq!(map.samples[from], turned_map.samples[to], "{x}, {y}");
    }
}
