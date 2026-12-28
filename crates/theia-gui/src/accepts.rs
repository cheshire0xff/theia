//! Which images a tool takes (since 2026-12-28): `accepts` in tools.toml,
//! and Theia's own plugins by the same rule. Each entry is `sdr` or `hdr`,
//! a format, or both, and one that fits is enough. The menus grey a tool on
//! an image it doesn't take, and say what it is for. An image Theia hasn't
//! read yet is read when the tool starts, where that decides whether the
//! tool takes it ([`crate::launch`]).

use std::fmt;
use std::path::Path;

use theia_codecs::{DecodedImage, SourceFormat};

use crate::folder;
use crate::views::Thumb;

/// The formats by the names `accepts` has for them.
const FORMATS: &[(&str, SourceFormat)] = &[
    ("png", SourceFormat::Png),
    ("jpeg", SourceFormat::Jpeg),
    ("webp", SourceFormat::WebP),
    ("avif", SourceFormat::Avif),
    ("jxr", SourceFormat::JpegXr),
];

/// The names of the formats, for the Settings page.
pub fn format_names() -> impl Iterator<Item = &'static str> {
    FORMATS.iter().map(|(name, _)| *name)
}

/// What an image is, as far as Theia knows it. `None` is what only reading
/// it tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    pub hdr: Option<bool>,
    /// The one its extension says, as the library shows it. For an
    /// extension Theia doesn't know, such as `.jfif`, the one it was read
    /// as.
    pub format: Option<SourceFormat>,
}

impl Kind {
    /// What is known of the image at `path`: from `image` once it has been
    /// read, or else from its thumbnail.
    pub fn of(path: &Path, image: Option<&DecodedImage>, thumb: Option<&Thumb>) -> Self {
        let by_thumb = match thumb {
            Some(Thumb::Ready { facts, .. }) => Some(facts.hdr_file),
            Some(Thumb::Failed(_)) | None => None,
        };
        Self {
            hdr: image.map(DecodedImage::is_hdr).or(by_thumb),
            format: folder::format_of(path).or(image.map(|image| image.source.format)),
        }
    }
}

/// "an HDR JPEG XR", "an SDR image", or "a PNG" for one that hasn't been
/// read.
impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = self.format.map_or("image", SourceFormat::label);
        match (self.hdr, self.format) {
            (Some(true), _) => write!(f, "an HDR {what}"),
            (Some(false), _) => write!(f, "an SDR {what}"),
            (None, Some(SourceFormat::Avif) | None) => write!(f, "an {what}"),
            (None, Some(_)) => write!(f, "a {what}"),
        }
    }
}

/// The images a tool takes: those that fit one of its entries, or all of
/// them when it has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Accepts(Vec<Entry>);

/// One entry, such as `hdr avif`. `None` is what it doesn't mind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Entry {
    hdr: Option<bool>,
    format: Option<SourceFormat>,
}

impl Entry {
    fn read(text: &str) -> Result<Self, String> {
        let mut entry = Self::default();
        let words = text.split_whitespace().map(str::to_ascii_lowercase);
        for word in words {
            // The extension most JPEGs have is their name here too.
            let name = if word == "jpg" { "jpeg" } else { word.as_str() };
            let format = FORMATS.iter().find(|(known, _)| *known == name);
            let again = match (name, format) {
                ("sdr" | "hdr", _) => entry.hdr.replace(name == "hdr").is_some(),
                (_, Some((_, format))) => entry.format.replace(*format).is_some(),
                (_, None) => {
                    let names: Vec<&str> = format_names().collect();
                    let (last, names) = names.split_last().expect("the formats");
                    return Err(format!(
                        "accepts has “{word}”, which isn't sdr, hdr, {} or {last}.",
                        names.join(", ")
                    ));
                }
            };
            if again {
                return Err(Self::malformed(text));
            }
        }
        if entry == Self::default() {
            return Err(Self::malformed(text));
        }
        Ok(entry)
    }

    fn malformed(text: &str) -> String {
        format!("accepts has “{text}”, but each entry is sdr or hdr, a format, or both.")
    }

    /// Whether an image fits it; `None` when only reading the image tells.
    fn fits(self, image: Kind) -> Option<bool> {
        fn part<T: PartialEq>(wanted: Option<T>, is: Option<T>) -> Option<bool> {
            match (wanted, is) {
                (None, _) => Some(true),
                (Some(wanted), Some(is)) => Some(wanted == is),
                (Some(_), None) => None,
            }
        }
        match (part(self.hdr, image.hdr), part(self.format, image.format)) {
            (Some(false), _) | (_, Some(false)) => Some(false),
            (hdr, format) => hdr.and(format),
        }
    }
}

impl Accepts {
    /// HDR images only, in any format.
    pub fn hdr() -> Self {
        Self::only(true)
    }

    /// SDR images only, in any format.
    pub fn sdr() -> Self {
        Self::only(false)
    }

    fn only(hdr: bool) -> Self {
        Self(vec![Entry {
            hdr: Some(hdr),
            format: None,
        }])
    }

    /// The entries of a tool's `accepts`, or what is wrong with them.
    pub fn read(entries: &toml_edit::Item) -> Result<Self, String> {
        let entries: Option<Vec<&str>> = entries
            .as_array()
            .filter(|entries| !entries.is_empty())
            .and_then(|entries| entries.iter().map(toml_edit::Value::as_str).collect());
        let Some(entries) = entries else {
            return Err("accepts has to be a list, such as [\"sdr\", \"hdr avif\"].".to_owned());
        };
        entries
            .into_iter()
            .map(Entry::read)
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// Whether it takes `image`; `None` when only reading the image tells.
    pub fn fits(&self, image: Kind) -> Option<bool> {
        if self.0.is_empty() {
            return Some(true);
        }
        if image.hdr.is_none() {
            // It is one or the other, so where both get the same answer, as
            // from ["sdr", "hdr"], nobody has to read it.
            let [hdr, sdr] = [true, false].map(|hdr| {
                self.fits(Kind {
                    hdr: Some(hdr),
                    ..image
                })
            });
            return if hdr == sdr { hdr } else { None };
        }
        let fits = |answer| self.0.iter().any(|entry| entry.fits(image) == answer);
        if fits(Some(true)) {
            Some(true)
        } else if fits(None) {
            None
        } else {
            Some(false)
        }
    }

    /// "Only for SDR images", for a tool that doesn't take them all.
    pub fn only_for(&self) -> Option<String> {
        (!self.0.is_empty()).then(|| format!("Only for {self}"))
    }

    /// Why the tool `name` doesn't take `image`, once that is known.
    pub fn refusal(&self, name: &str, image: Kind) -> Option<String> {
        (self.fits(image) == Some(false))
            .then(|| format!("This is {image}, and {name} takes only {self}."))
    }
}

/// "SDR images and HDR AVIF images". An entry without a format says
/// "images" itself, so it can't be read as the next one's: "PNG, JPEG and
/// HDR AVIF images", but "SDR images and PNG images".
impl fmt::Display for Accepts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(last) = self.0.len().checked_sub(1) else {
            return f.write_str("images");
        };
        for (index, entry) in self.0.iter().enumerate() {
            f.write_str(match index {
                0 => "",
                _ if index == last => " and ",
                _ => ", ",
            })?;
            let hdr = entry.hdr.map(|hdr| if hdr { "HDR" } else { "SDR" });
            let format = entry.format.map(SourceFormat::label);
            let images = (index == last || format.is_none()).then_some("images");
            let words: Vec<&str> = [hdr, format, images].into_iter().flatten().collect();
            f.write_str(&words.join(" "))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(entries: &str) -> Result<Accepts, String> {
        let text = format!("accepts = {entries}");
        let document = toml_edit::Document::parse(text.as_str()).unwrap();
        Accepts::read(&document.as_table()["accepts"])
    }

    fn image(hdr: impl Into<Option<bool>>, format: impl Into<Option<SourceFormat>>) -> Kind {
        Kind {
            hdr: hdr.into(),
            format: format.into(),
        }
    }

    /// What the file itself says counts, once it has been read, and until
    /// then its thumbnail. An Ultra HDR JPEG is HDR, though its base isn't.
    /// The format is the one its extension says, as the library shows it.
    #[test]
    fn an_image_is_known_by_itself_or_its_thumbnail() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test_assets")
            .join("hdr-chart-ultrahdr.jpg");
        let read = theia_codecs::load_image_from_path(&file).unwrap();
        let thumb = |hdr_file| Thumb::Ready {
            facts: crate::thumbs::Facts {
                size: [1, 1],
                peak: 1.0,
                relative: true,
                hdr_file,
            },
            drawable: false,
        };
        let failed = Thumb::Failed("no".to_owned());
        let jpeg = SourceFormat::Jpeg;
        for (path, by_image, by_thumb, kind) in [
            ("a.jpg", None, None, image(None, jpeg)),
            ("a.jpg", None, Some(&thumb(false)), image(false, jpeg)),
            ("a.jpg", None, Some(&failed), image(None, jpeg)),
            ("a.jpg", Some(&read), Some(&thumb(false)), image(true, jpeg)),
            ("a.jfif", None, Some(&thumb(true)), image(true, None)),
            ("a.jfif", Some(&read), None, image(true, jpeg)),
        ] {
            assert_eq!(Kind::of(Path::new(path), by_image, by_thumb), kind);
        }
    }

    /// The three kinds of rule the user asked for on 2026-12-28: SDR only,
    /// HDR AVIF only, and SDR or HDR AVIF.
    #[test]
    fn one_entry_that_fits_is_enough() {
        use SourceFormat::{Avif, Jpeg, JpegXr};

        let images = [
            image(false, Jpeg),
            image(false, Avif),
            image(true, Avif),
            image(true, JpegXr),
        ];
        for (entries, fits) in [
            (r#"["sdr"]"#, [true, true, false, false]),
            (r#"["hdr avif"]"#, [false, false, true, false]),
            (r#"["sdr", "hdr avif"]"#, [true, true, true, false]),
            (r#"["avif", "jxr"]"#, [false, true, true, true]),
            // In any order and case, and with the extension JPEGs have.
            (r#"["AVIF HDR", "jpg"]"#, [true, false, true, false]),
        ] {
            let accepts = read(entries).unwrap();
            assert_eq!(
                images.map(|image| accepts.fits(image)),
                fits.map(Some),
                "{entries}"
            );
        }
        let all = Accepts::default();
        assert!(images.iter().all(|image| all.fits(*image) == Some(true)));
        assert_eq!(all.only_for(), None);
    }

    /// Before Theia has read an image, its format alone may settle it, or
    /// entries that take it both as SDR and as HDR.
    #[test]
    fn an_unread_image_waits_only_where_reading_it_matters() {
        use SourceFormat::{Avif, Jpeg, Png};

        // The last has an extension Theia doesn't know.
        let unread = [Some(Avif), Some(Png), Some(Jpeg), None].map(|format| image(None, format));
        let [yes, no, waits] = [Some(true), Some(false), None];
        for (entries, fits) in [
            (r#"["sdr"]"#, [waits; 4]),
            (r#"["avif", "hdr png"]"#, [yes, waits, no, waits]),
            (r#"["sdr", "hdr"]"#, [yes; 4]),
            (r#"["sdr", "hdr avif"]"#, [yes, waits, waits, waits]),
            (r#"["sdr png", "hdr png"]"#, [no, yes, no, waits]),
        ] {
            let accepts = read(entries).unwrap();
            assert_eq!(unread.map(|image| accepts.fits(image)), fits, "{entries}");
        }
        assert_eq!(Accepts::default().fits(image(None, None)), Some(true));
    }

    #[test]
    fn a_refusal_says_what_the_image_is_and_what_the_tool_takes() {
        use SourceFormat::{Avif, JpegXr, Png};

        for (entries, takes) in [
            (r#"["sdr"]"#, "SDR images"),
            (r#"["hdr avif"]"#, "HDR AVIF images"),
            (r#"["sdr", "hdr avif"]"#, "SDR images and HDR AVIF images"),
            (
                r#"["png", "jpeg", "hdr avif"]"#,
                "PNG, JPEG and HDR AVIF images",
            ),
            (r#"["hdr", "webp"]"#, "HDR images and WebP images"),
            (r#"["jxr"]"#, "JPEG XR images"),
        ] {
            let accepts = read(entries).unwrap();
            assert_eq!(accepts.only_for(), Some(format!("Only for {takes}")));
        }
        assert_eq!(
            Accepts::sdr().refusal("Upscale", image(true, JpegXr)),
            Some("This is an HDR JPEG XR, and Upscale takes only SDR images.".to_owned())
        );
        assert_eq!(
            Accepts::sdr().refusal("Upscale", image(None, JpegXr)),
            None,
            "not read yet"
        );
        for (image, says) in [
            (image(false, Png), "an SDR PNG"),
            (image(None, Png), "a PNG"),
            (image(None, Avif), "an AVIF"),
            (image(true, None), "an HDR image"),
        ] {
            assert_eq!(image.to_string(), says);
        }
    }

    #[test]
    fn a_wrong_entry_says_what_is_wrong() {
        for (entries, says) in [
            (
                r#"["tiff"]"#,
                "accepts has “tiff”, which isn't sdr, hdr, png, jpeg, webp, avif or jxr.",
            ),
            (
                r#"["png jpeg"]"#,
                "accepts has “png jpeg”, but each entry is sdr or hdr, a format, or both.",
            ),
            (
                r#"["sdr", "sdr hdr"]"#,
                "accepts has “sdr hdr”, but each entry is sdr or hdr, a format, or both.",
            ),
            (
                r#"[""]"#,
                "accepts has “”, but each entry is sdr or hdr, a format, or both.",
            ),
            (
                r#""sdr""#,
                "accepts has to be a list, such as [\"sdr\", \"hdr avif\"].",
            ),
            (
                "[]",
                "accepts has to be a list, such as [\"sdr\", \"hdr avif\"].",
            ),
            (
                "[1]",
                "accepts has to be a list, such as [\"sdr\", \"hdr avif\"].",
            ),
        ] {
            assert_eq!(read(entries), Err(says.to_owned()), "{entries}");
        }
    }
}
