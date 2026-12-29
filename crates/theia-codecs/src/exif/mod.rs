//! EXIF: what a file says about how it was made. Cameras and phones write
//! the camera, the exposure, the date and often the place; programs, Theia
//! among them, write their name and what they did.
//!
//! An EXIF block is a TIFF structure: directories of numbered tags, each
//! with a typed value. [`Exif`] keeps the tags in the file's order;
//! [`Tag::name`] and [`Tag::text`] give them as people read them.
//!
//! The bytes come from files anyone may have made, so nothing here trusts
//! an offset or a count: a value that isn't there is
//! [`Value::Unreadable`], a directory that isn't there sets
//! [`Exif::damaged`], and the tags and the bytes kept are limited.

mod container;
mod names;
mod values;

pub(crate) use container::{in_avif_item, in_jpeg, in_jxr, in_png, in_webp};

use crate::decoder::Orientation;

pub const IMAGE_DESCRIPTION: u16 = 0x010E;
pub const MAKE: u16 = 0x010F;
pub const MODEL: u16 = 0x0110;
pub const ORIENTATION: u16 = 0x0112;
pub const SOFTWARE: u16 = 0x0131;
pub const DATE_TIME: u16 = 0x0132;
pub const COPYRIGHT: u16 = 0x8298;
pub const EXPOSURE_TIME: u16 = 0x829A;
pub const F_NUMBER: u16 = 0x829D;
pub const EXIF_IFD: u16 = 0x8769;
pub const GPS_IFD: u16 = 0x8825;
pub const PHOTOGRAPHIC_SENSITIVITY: u16 = 0x8827;
pub const EXIF_VERSION: u16 = 0x9000;
pub const DATE_TIME_ORIGINAL: u16 = 0x9003;
pub const DATE_TIME_DIGITIZED: u16 = 0x9004;
pub const OFFSET_TIME: u16 = 0x9010;
pub const OFFSET_TIME_ORIGINAL: u16 = 0x9011;
pub const OFFSET_TIME_DIGITIZED: u16 = 0x9012;
pub const FOCAL_LENGTH: u16 = 0x920A;
pub const USER_COMMENT: u16 = 0x9286;
pub const INTEROP_IFD: u16 = 0xA005;
pub const LENS_MODEL: u16 = 0xA434;
pub const GPS_LATITUDE: u16 = 0x0002;
pub const GPS_LONGITUDE: u16 = 0x0004;

/// The length of the TIFF header. No directory is inside it.
const HEADER: u32 = 8;
/// The most tags kept. Files have up to some 150.
const MOST_TAGS: usize = 1000;
/// The most bytes of text read, over all tags. What is beyond them keeps its
/// length only.
const MOST_BYTES: usize = 1 << 20;
/// The most numbers one value keeps.
const MOST_NUMBERS: usize = 64;

/// The directory a tag is in. The same number means different things in
/// different ones.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Group {
    /// The first directory (IFD0): the image, its camera and its program.
    Image,
    /// The Exif directory: the exposure, the dates and the lens.
    Photo,
    /// The small directory about file compatibility.
    Interop,
    /// The GPS directory: where the picture was taken.
    Location,
    /// The second directory (IFD1): the small picture some files hold.
    Thumbnail,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Numbers(Vec<u32>),
    SignedNumbers(Vec<i32>),
    /// Numerators and denominators.
    Fractions(Vec<[u32; 2]>),
    SignedFractions(Vec<[i32; 2]>),
    Floats(Vec<f64>),
    /// Data with no type of its own, such as the maker's note: its length,
    /// and its bytes when they are few.
    Bytes {
        length: usize,
        start: Vec<u8>,
    },
    /// A list too long to keep: how many numbers it has.
    List(usize),
    /// The value is outside the file, or of a type TIFF doesn't have.
    Unreadable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub group: Group,
    pub id: u16,
    pub value: Value,
}

/// A file's EXIF.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Exif {
    /// In the file's order: the image's and the photo's tags, then the
    /// location's, then the thumbnail's.
    pub tags: Vec<Tag>,
    /// Part of it, or all when there are no tags, couldn't be read.
    pub damaged: bool,
}

impl Exif {
    /// Reads a TIFF structure, which starts at its `II*\0` or `MM\0*`
    /// header. None when it holds no tags.
    pub fn from_tiff(data: &[u8]) -> Option<Self> {
        let Some(tiff) = Tiff::new(data) else {
            return Some(Self::unreadable());
        };
        let mut reader = Reader::new(tiff);
        let next = reader.first_directory(|_| true);
        // A second directory that isn't there is no loss: programs leave
        // stale pointers to a thumbnail they dropped. What such a pointer
        // leads to isn't tags, so none of it is kept.
        if let Some(next) = next.filter(|&next| next >= HEADER) {
            let damaged = std::mem::take(&mut reader.exif.damaged);
            let before = reader.exif.tags.len();
            reader.directory(next as usize, Group::Thumbnail, &|_| true);
            if reader.exif.damaged {
                reader.exif.tags.truncate(before);
            }
            reader.exif.damaged = damaged;
        }
        reader.finish()
    }

    /// EXIF is announced, but none of it can be read.
    fn unreadable() -> Self {
        Self {
            tags: Vec::new(),
            damaged: true,
        }
    }

    pub fn tag(&self, group: Group, id: u16) -> Option<&Tag> {
        self.tags
            .iter()
            .find(|tag| tag.group == group && tag.id == id)
    }

    /// The text of a tag, without the space around it; None when it has
    /// none.
    pub fn text_of(&self, group: Group, id: u16) -> Option<&str> {
        match &self.tag(group, id)?.value {
            Value::Text(text) => Some(text.trim()).filter(|text| !text.is_empty()),
            _ => None,
        }
    }

    /// The camera, such as "Google Pixel 9": its maker and its model, or
    /// the model alone when it starts with the maker, as "NIKON D850" of
    /// "NIKON CORPORATION" does.
    pub fn camera(&self) -> Option<String> {
        let make = self.text_of(Group::Image, MAKE);
        let model = self.text_of(Group::Image, MODEL);
        match (make, model) {
            (Some(make), Some(model)) => {
                let first = |text: &str| text.split_whitespace().next().map(str::to_lowercase);
                Some(if first(make) == first(model) {
                    model.to_owned()
                } else {
                    format!("{make} {model}")
                })
            }
            (one, other) => one.or(other).map(str::to_owned),
        }
    }

    /// The program that wrote the file.
    pub fn software(&self) -> Option<&str> {
        self.text_of(Group::Image, SOFTWARE)
    }

    pub fn description(&self) -> Option<&str> {
        self.text_of(Group::Image, IMAGE_DESCRIPTION)
    }

    /// When the picture was taken, as EXIF writes it, such as
    /// "2026:06:14 18:32:05". None for a date that isn't one: cameras
    /// whose clock was never set write zeros or spaces.
    pub fn taken(&self) -> Option<&str> {
        self.text_of(Group::Photo, DATE_TIME_ORIGINAL)
            .filter(|text| is_date_time(text))
    }

    /// The offset from UTC of [`Self::taken`], such as "+02:00".
    pub fn taken_offset(&self) -> Option<&str> {
        self.text_of(Group::Photo, OFFSET_TIME_ORIGINAL)
            .filter(|text| has_shape(text, "+00:00") || has_shape(text, "-00:00"))
    }

    /// Whether the file says where the picture was taken. A position that
    /// can't be read counts, as another program may read it; one with no
    /// numbers in it, as phones write when they don't know, doesn't.
    pub fn has_location(&self) -> bool {
        [GPS_LATITUDE, GPS_LONGITUDE].into_iter().all(|id| {
            self.tag(Group::Location, id)
                .is_some_and(|tag| match &tag.value {
                    Value::Fractions(parts) => parts.iter().any(|part| part[1] != 0),
                    Value::Text(text) => !text.trim().is_empty(),
                    _ => true,
                })
        })
    }

    /// How the picture has to be turned to show upright.
    pub(crate) fn orientation(&self) -> Orientation {
        match self.tag(Group::Image, ORIENTATION).map(|tag| &tag.value) {
            Some(Value::Numbers(numbers)) => numbers
                .first()
                .map_or(Orientation::UPRIGHT, |&value| Orientation::from_exif(value)),
            _ => Orientation::UPRIGHT,
        }
    }
}

impl Tag {
    /// The tag's name in the EXIF and TIFF specifications, such as
    /// "DateTimeOriginal", or its number, as "0xFDE8".
    pub fn name(&self) -> String {
        names::name(self.group, self.id).map_or_else(|| format!("0x{:04X}", self.id), str::to_owned)
    }

    /// The value as text, such as "1/1984 s" or "Upright (1)".
    pub fn text(&self) -> String {
        values::text(self)
    }
}

/// Whether `text` is a date and time as EXIF writes them.
fn is_date_time(text: &str) -> bool {
    has_shape(text, "0000:00:00 00:00:00") && !text.starts_with("0000")
}

/// Whether `text` has a digit wherever `shape` has 0, and is the same
/// elsewhere.
fn has_shape(text: &str, shape: &str) -> bool {
    text.len() == shape.len()
        && text.bytes().zip(shape.bytes()).all(|(byte, wanted)| {
            if wanted == b'0' {
                byte.is_ascii_digit()
            } else {
                byte == wanted
            }
        })
}

/// A TIFF structure's bytes and their order. Every read is checked.
#[derive(Clone, Copy)]
struct Tiff<'a> {
    data: &'a [u8],
    big_endian: bool,
}

impl<'a> Tiff<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        let big_endian = match data.get(..4)? {
            b"II*\0" => false,
            b"MM\0*" => true,
            _ => return None,
        };
        Some(Self { data, big_endian })
    }

    fn bytes<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        self.data.get(at..at.checked_add(N)?)?.try_into().ok()
    }

    fn u16(&self, at: usize) -> Option<u16> {
        self.bytes(at).map(|bytes| {
            if self.big_endian {
                u16::from_be_bytes(bytes)
            } else {
                u16::from_le_bytes(bytes)
            }
        })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        self.bytes(at).map(|bytes| {
            if self.big_endian {
                u32::from_be_bytes(bytes)
            } else {
                u32::from_le_bytes(bytes)
            }
        })
    }

    fn u64(&self, at: usize) -> Option<u64> {
        self.bytes(at).map(|bytes| {
            if self.big_endian {
                u64::from_be_bytes(bytes)
            } else {
                u64::from_le_bytes(bytes)
            }
        })
    }
}

struct Reader<'a> {
    tiff: Tiff<'a>,
    exif: Exif,
    /// The location's tags, which go after the photo's.
    location: Vec<Tag>,
    /// How many more bytes may be kept.
    bytes_left: usize,
}

impl<'a> Reader<'a> {
    fn new(tiff: Tiff<'a>) -> Self {
        Self {
            tiff,
            exif: Exif::default(),
            location: Vec::new(),
            bytes_left: MOST_BYTES,
        }
    }

    /// Reads the first directory, with those it points to, and returns
    /// where the next one is. `wanted` says which of its own tags to keep.
    fn first_directory(&mut self, wanted: impl Fn(u16) -> bool) -> Option<u32> {
        let next = match self.tiff.u32(4) {
            Some(at) => self.directory(at as usize, Group::Image, &wanted),
            None => {
                self.exif.damaged = true;
                None
            }
        };
        self.exif.tags.append(&mut self.location);
        next
    }

    fn finish(self) -> Option<Exif> {
        (self.exif.damaged || !self.exif.tags.is_empty()).then_some(self.exif)
    }

    /// Reads the directory at `at` and returns where the next one is. A
    /// tag that points to another directory is replaced by that one's
    /// tags. Only the first directory and the photo's point to others, so
    /// this never goes deeper than three.
    fn directory(&mut self, at: usize, group: Group, wanted: &dyn Fn(u16) -> bool) -> Option<u32> {
        let Some(count) = self.tiff.u16(at).map(usize::from) else {
            self.exif.damaged = true;
            return None;
        };
        for index in 0..count {
            let entry = at + 2 + 12 * index;
            let (Some(id), Some(kind), Some(length), Some(inline)) = (
                self.tiff.u16(entry),
                self.tiff.u16(entry + 2),
                self.tiff.u32(entry + 4),
                self.tiff.u32(entry + 8),
            ) else {
                self.exif.damaged = true;
                return None;
            };
            if self.exif.tags.len() + self.location.len() >= MOST_TAGS {
                self.exif.damaged = true;
                return None;
            }
            let inner = match (group, id) {
                (Group::Image, EXIF_IFD) => Some(Group::Photo),
                (Group::Image, GPS_IFD) => Some(Group::Location),
                (Group::Photo, INTEROP_IFD) => Some(Group::Interop),
                _ => None,
            };
            if let Some(inner) = inner {
                // Some programs take a location out by zeroing its pointer.
                if inline < HEADER {
                    continue;
                }
                let damaged = self.exif.damaged;
                self.directory(inline as usize, inner, &|_| true);
                if inner == Group::Interop {
                    // Nothing people read is lost with it.
                    self.exif.damaged = damaged;
                }
                continue;
            }
            // Padding, which some programs leave in a directory.
            if !wanted(id) || (id, kind, length) == (0, 0, 0) {
                continue;
            }
            let value = self.value(group, id, kind, length as usize, entry + 8);
            let tag = Tag { group, id, value };
            if group == Group::Location {
                self.location.push(tag);
            } else {
                self.exif.tags.push(tag);
            }
        }
        self.tiff.u32(at + 2 + 12 * count)
    }

    /// The value of an entry: `count` values of type `kind`, in the four
    /// bytes at `inline` when they fit, else where those point.
    fn value(&mut self, group: Group, id: u16, kind: u16, count: usize, inline: usize) -> Value {
        let size = match kind {
            // BYTE, ASCII, SBYTE, UNDEFINED, and EXIF 3.0's UTF-8.
            1 | 2 | 6 | 7 | 129 => 1,
            // SHORT and SSHORT.
            3 | 8 => 2,
            // LONG, SLONG, FLOAT and IFD.
            4 | 9 | 11 | 13 => 4,
            // RATIONAL, SRATIONAL and DOUBLE.
            5 | 10 | 12 => 8,
            _ => return Value::Unreadable,
        };
        let tiff = self.tiff;
        let data = count.checked_mul(size).and_then(|length| {
            let at = if length <= 4 {
                inline
            } else {
                tiff.u32(inline)? as usize
            };
            let data = tiff.data.get(at..at.checked_add(length)?)?;
            Some((at, data))
        });
        let Some((at, data)) = data else {
            return Value::Unreadable;
        };
        let is_text = matches!(kind, 2 | 129);
        if is_text || kind == 7 || (kind == 1 && count > MOST_NUMBERS) || is_wide_text(group, id) {
            if data.len() > self.bytes_left {
                return Value::Bytes {
                    length: data.len(),
                    start: Vec::new(),
                };
            }
            let value = if is_text {
                Value::Text(values::plain_text(data, id == COPYRIGHT))
            } else if is_wide_text(group, id) {
                Value::Text(values::wide_text(data, false))
            } else if let Some(text) = values::coded_text(group, id, data, tiff.big_endian) {
                Value::Text(text)
            } else {
                Value::Bytes {
                    length: data.len(),
                    start: data[..data.len().min(16)].to_vec(),
                }
            };
            // What was read counts, not only what is kept: tags may share one
            // long text that has nothing to show.
            if let Value::Text(text) = &value {
                let used = text.len().max(data.len());
                self.bytes_left = self.bytes_left.saturating_sub(used);
            }
            return value;
        }
        if count > MOST_NUMBERS {
            return Value::List(count);
        }
        // `data` holds them all, so each read succeeds.
        let each = (0..count).map(|index| at + index * size);
        let u32s = |offset: usize| tiff.u32(offset).unwrap_or_default();
        match kind {
            1 => Value::Numbers(data.iter().map(|&byte| byte.into()).collect()),
            6 => Value::SignedNumbers(data.iter().map(|&byte| (byte as i8).into()).collect()),
            3 => Value::Numbers(
                each.map(|at| tiff.u16(at).unwrap_or_default().into())
                    .collect(),
            ),
            8 => Value::SignedNumbers(
                each.map(|at| (tiff.u16(at).unwrap_or_default() as i16).into())
                    .collect(),
            ),
            9 => Value::SignedNumbers(each.map(|at| u32s(at) as i32).collect()),
            11 => Value::Floats(each.map(|at| f32::from_bits(u32s(at)).into()).collect()),
            5 => Value::Fractions(each.map(|at| [u32s(at), u32s(at + 4)]).collect()),
            10 => Value::SignedFractions(
                each.map(|at| [u32s(at) as i32, u32s(at + 4) as i32])
                    .collect(),
            ),
            12 => Value::Floats(
                each.map(|at| f64::from_bits(tiff.u64(at).unwrap_or_default()))
                    .collect(),
            ),
            _ => Value::Numbers(each.map(u32s).collect()),
        }
    }
}

/// Windows' own title, comment, author, keywords and subject, stored as
/// bytes of UTF-16.
fn is_wide_text(group: Group, id: u16) -> bool {
    group == Group::Image && (0x9C9B..=0x9C9F).contains(&id)
}

#[cfg(test)]
pub(crate) mod tests;
