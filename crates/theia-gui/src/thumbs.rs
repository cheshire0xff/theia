//! The thumbnail cache (FR-4.2): one small file per image in the platform's
//! cache directory, named after a hash of the image's path. A file holds
//! the path, size and modification time it was made from, so an entry is
//! made again when any of them changes, and a version, so a new layout
//! makes old entries again too. A file that couldn't be read keeps why, so
//! it isn't decoded again until it changes. See docs/ARCHITECTURE.md,
//! Caches.
//!
//! Layout, little-endian:
//! - `THEIATHB`, the version (u16) and flags (u16): relative, failed, HDR;
//! - width and height (u32 each) and the peak (f32);
//! - the source's size (u64) and modification time in nanoseconds since
//!   1970 (u64);
//! - the source path's length (u32) and its UTF-8;
//! - the payload's length (u32) and the payload: for a thumbnail, its
//!   RGB10A2 pixels deflated, each code stored as the difference from the
//!   pixel to its left, which deflate packs far better; for a failure, its
//!   message.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use theia_codecs::thumbnail::{pack, unpack};
use theia_codecs::{DecodedImage, THUMBNAIL_MAX, Thumbnail, make_thumbnail};
use tracing::{debug, warn};

const MAGIC: &[u8; 8] = b"THEIATHB";
/// Raised whenever the layout or the thumbnails' making changes. 2: gain-map
/// JPEGs hold their HDR light and count as HDR files. 3: files in linear
/// light count as HDR files too. 4: photos are turned as their EXIF says.
pub const VERSION: u16 = 4;
const RELATIVE: u16 = 1;
const FAILED: u16 = 2;
const HDR: u16 = 4;
/// The fixed part, before the path.
const HEADER: usize = 8 + 2 + 2 + 4 + 4 + 4 + 8 + 8 + 4;
/// The cache's size before the least recently used entries are removed.
pub const SIZE_CAP: u64 = 1 << 30;
/// Deflate's level: 6 packs nearly as well as 9 in a fraction of the time.
const LEVEL: u8 = 6;

/// What identifies a version of a source file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Stamp {
    pub size: u64,
    /// Nanoseconds since 1970.
    pub modified: u64,
}

impl Stamp {
    pub fn of(path: &Path) -> io::Result<Self> {
        let metadata = fs::metadata(path)?;
        Ok(Self {
            size: metadata.len(),
            modified: nanos(metadata.modified()?),
        })
    }
}

pub fn nanos(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map(|since| since.as_nanos().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

/// What the library knows of an image from its thumbnail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facts {
    pub size: [u32; 2],
    /// Nits for absolute content, a share of SDR white for relative.
    pub peak: f32,
    pub relative: bool,
    /// Whether the file is HDR ([`DecodedImage::is_hdr`]).
    pub hdr_file: bool,
}

impl Facts {
    /// The brightest pixel in nits, at `sdr_white_nits` for relative
    /// content.
    pub fn peak_nits(&self, sdr_white_nits: f32) -> f32 {
        if self.relative {
            self.peak * sdr_white_nits
        } else {
            self.peak
        }
    }

    /// Whether some pixel is brighter than SDR white: the library's HDR
    /// filter. Within 1% counts as at it, as in the statistics.
    pub fn brighter_than_sdr_white(&self, sdr_white_nits: f32) -> bool {
        self.peak_nits(sdr_white_nits) > sdr_white_nits * 1.01
    }
}

/// A cache entry, or a fresh thumbnail.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// The facts, and the pixels when they were asked for.
    Made {
        facts: Facts,
        pixels: Option<Vec<u32>>,
    },
    /// Why the image couldn't be read.
    Failed(String),
}

pub struct Cache {
    dir: PathBuf,
    /// The entries' bytes in all, as the last trim counted them, with those
    /// written since; [`UNMEASURED`] until a trim. For Settings' About tab.
    size: AtomicU64,
}

/// The cache's size before a trim has measured it.
const UNMEASURED: u64 = u64::MAX;

impl Cache {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            size: AtomicU64::new(UNMEASURED),
        }
    }

    /// The folder the entries are in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The entries' bytes in all, once a trim has measured them.
    pub fn size(&self) -> Option<u64> {
        let size = self.size.load(Ordering::Relaxed);
        (size != UNMEASURED).then_some(size)
    }

    /// The entry file for a source path: a 64-bit FNV-1a hash of it, which
    /// stays the same between runs and Rust versions.
    pub fn entry_path(&self, source: &Path) -> PathBuf {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in source.to_string_lossy().bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.dir.join(format!("{hash:016x}.thb"))
    }

    /// The entry for `source` if it was made from this `stamp` by this
    /// version. Reading one counts as using it, for [`Self::trim`].
    pub fn read(&self, source: &Path, stamp: Stamp, with_pixels: bool) -> Option<Entry> {
        let path = self.entry_path(source);
        let mut file = File::open(&path).ok()?;
        let entry = read_entry(&mut file, source, stamp, with_pixels);
        if entry.is_some() {
            // Its modification time is when it was last used.
            if let Ok(file) = File::options().write(true).open(&path) {
                file.set_modified(SystemTime::now()).ok();
            }
        }
        entry
    }

    /// Store an entry, whole or not at all: written beside it, then moved
    /// into place.
    pub fn write(&self, source: &Path, stamp: Stamp, entry: &Entry) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let path = self.entry_path(source);
        let partial = path.with_extension(format!("{:?}.part", std::thread::current().id()));
        let bytes = encode(source, stamp, entry);
        let replaced = fs::metadata(&path).map_or(0, |metadata| metadata.len());
        // Not synced: an entry cut short by a crash fails to read and is
        // made again.
        let result = File::create(&partial)
            .and_then(|mut file| file.write_all(&bytes))
            .and_then(|()| fs::rename(&partial, &path));
        if result.is_err() {
            fs::remove_file(&partial).ok();
        } else {
            let added = bytes.len() as u64;
            self.size
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |size| {
                    (size != UNMEASURED)
                        .then(|| size.saturating_add(added).saturating_sub(replaced))
                })
                .ok();
        }
        result
    }

    /// Remove the least recently used entries until the cache is under
    /// `cap` bytes. Returns the bytes removed.
    pub fn trim(&self, cap: u64) -> io::Result<u64> {
        let mut entries = Vec::new();
        let mut total = 0;
        let dir = match fs::read_dir(&self.dir) {
            Ok(dir) => dir,
            // Nothing made yet.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.size.store(0, Ordering::Relaxed);
                return Ok(0);
            }
            Err(error) => return Err(error),
        };
        for entry in dir {
            let entry = entry?;
            // A part file is an entry still being written; it may be
            // renamed away while the folder is read, as may an entry
            // another window removes. Neither stops the trim.
            if entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "part")
            {
                continue;
            }
            let metadata = match entry.metadata() {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            if !metadata.is_file() {
                continue;
            }
            total += metadata.len();
            entries.push((
                metadata.modified().unwrap_or(UNIX_EPOCH),
                metadata.len(),
                entry.path(),
            ));
        }
        entries.sort_by_key(|(used, ..)| *used);
        let mut removed = 0;
        for (_, size, path) in entries {
            if total - removed <= cap {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                removed += size;
            }
        }
        if removed > 0 {
            debug!(removed, "thumbnail cache trimmed");
        }
        self.size.store(total - removed, Ordering::Relaxed);
        Ok(removed)
    }

    /// The thumbnail of `source` when nothing has to be decoded for it:
    /// from the cache when it is current, or the error of a file that isn't
    /// there.
    pub fn kept(&self, source: &Path, with_pixels: bool) -> Option<Made> {
        self.look_up(source, with_pixels).ok()
    }

    /// [`Self::kept`], or the version of the file to make it of.
    fn look_up(&self, source: &Path, with_pixels: bool) -> Result<Made, Stamp> {
        let (entry, stamp) = match Stamp::of(source) {
            Ok(stamp) => {
                let entry = self.read(source, stamp, with_pixels).ok_or(stamp)?;
                (entry, Some(stamp))
            }
            Err(error) => (Entry::Failed(error.to_string()), None),
        };
        Ok(Made {
            entry,
            stamp,
            fresh: false,
        })
    }

    /// The thumbnail of `source`: from the cache when it is current,
    /// otherwise decoded, made and stored. `decode` reads the image.
    /// Returns the entry, the version of the file it is of, and whether it
    /// was made now.
    pub fn get_or_make(
        &self,
        source: &Path,
        with_pixels: bool,
        decode: impl FnOnce(&Path) -> Result<Arc<DecodedImage>, String>,
    ) -> Made {
        let stamp = match self.look_up(source, with_pixels) {
            Ok(made) => return made,
            Err(stamp) => stamp,
        };
        let entry = match decode(source) {
            Ok(image) => {
                let thumbnail = make_thumbnail(&image, &image.color, THUMBNAIL_MAX);
                entry_of(&thumbnail, image.is_hdr())
            }
            Err(error) => Entry::Failed(error),
        };
        if let Err(error) = self.write(source, stamp, &entry) {
            warn!(path = %source.display(), %error, "could not store the thumbnail");
        }
        let entry = match entry {
            Entry::Made { facts, .. } if !with_pixels => Entry::Made {
                facts,
                pixels: None,
            },
            entry => entry,
        };
        Made {
            entry,
            stamp: Some(stamp),
            fresh: true,
        }
    }
}

/// What [`Cache::get_or_make`] found or made.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub entry: Entry,
    /// The version of the file it is of; `None` when the file can't be
    /// read at all.
    pub stamp: Option<Stamp>,
    /// Whether it was made now rather than read from the cache.
    pub fresh: bool,
}

/// A thumbnail as an entry.
pub fn entry_of(thumbnail: &Thumbnail, hdr_file: bool) -> Entry {
    Entry::Made {
        facts: Facts {
            size: [thumbnail.width, thumbnail.height],
            peak: thumbnail.peak,
            relative: thumbnail.relative,
            hdr_file,
        },
        pixels: Some(thumbnail.pixels.clone()),
    }
}

/// A thumbnail as an SDR picture for egui, shrunk by a whole factor to no
/// narrower than `width`: its light over SDR white, clipped at white, in
/// sRGB. Go to folder's covers float over the library, where the image
/// pipeline, which draws beneath the UI, can't show them.
pub fn sdr_picture(
    facts: &Facts,
    pixels: &[u32],
    sdr_white_nits: f32,
    width: usize,
) -> egui::ColorImage {
    let [source_width, source_height] = facts.size.map(|side| side as usize);
    if source_width == 0 || pixels.len() < source_width * source_height {
        return egui::ColorImage::filled([1, 1], egui::Color32::BLACK);
    }
    let step = (source_width / width.max(1)).max(1);
    let size = [(source_width / step).max(1), (source_height / step).max(1)];
    let white = if facts.relative {
        theia_codecs::RELATIVE_WHITE_NITS
    } else {
        sdr_white_nits
    };
    // A PQ code to light over SDR white.
    let light: Vec<f32> = (0..1024)
        .map(|code| theia_core::color::pq_eotf(code as f32 / 1023.0) * 10_000.0 / white)
        .collect();
    let to_srgb = theia_core::color::Primaries::REC2020
        .to_scrgb_matrix()
        .to_f32_rows();
    let mut out = Vec::with_capacity(size[0] * size[1]);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let mut sum = [0.0f32; 3];
            for row in y * step..(y + 1) * step {
                for column in x * step..(x + 1) * step {
                    let codes = unpack(pixels[row * source_width + column]);
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += light[usize::from(codes[channel])];
                    }
                }
            }
            let count = (step * step) as f32;
            let rec2020 = sum.map(|total| total / count);
            let [red, green, blue] = to_srgb.map(|row| {
                let linear: f32 = row.iter().zip(rec2020).map(|(a, b)| a * b).sum();
                crate::theme::srgb_from_linear(linear)
            });
            out.push(egui::Color32::from_rgb(red, green, blue));
        }
    }
    egui::ColorImage::new(size, out)
}

fn encode(source: &Path, stamp: Stamp, entry: &Entry) -> Vec<u8> {
    let (flags, size, peak, payload) = match entry {
        Entry::Made { facts, pixels } => {
            let mut flags = 0;
            if facts.relative {
                flags |= RELATIVE;
            }
            if facts.hdr_file {
                flags |= HDR;
            }
            let pixels = pixels.as_deref().unwrap_or_default();
            let filtered = difference(pixels, facts.size[0] as usize);
            let bytes: Vec<u8> = filtered
                .iter()
                .flat_map(|pixel| pixel.to_le_bytes())
                .collect();
            (
                flags,
                facts.size,
                facts.peak,
                miniz_oxide::deflate::compress_to_vec(&bytes, LEVEL),
            )
        }
        Entry::Failed(message) => (FAILED, [0, 0], 0.0, message.as_bytes().to_vec()),
    };
    let path = source.to_string_lossy();
    let mut out = Vec::with_capacity(HEADER + path.len() + 4 + payload.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&size[0].to_le_bytes());
    out.extend_from_slice(&size[1].to_le_bytes());
    out.extend_from_slice(&peak.to_le_bytes());
    out.extend_from_slice(&stamp.size.to_le_bytes());
    out.extend_from_slice(&stamp.modified.to_le_bytes());
    out.extend_from_slice(&(path.len() as u32).to_le_bytes());
    out.extend_from_slice(path.as_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

fn read_entry(file: &mut File, source: &Path, stamp: Stamp, with_pixels: bool) -> Option<Entry> {
    let mut header = [0u8; HEADER];
    file.read_exact(&mut header).ok()?;
    let u16_at = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().expect("4 bytes"));
    let u64_at = |at: usize| u64::from_le_bytes(header[at..at + 8].try_into().expect("8 bytes"));
    if &header[..8] != MAGIC || u16_at(8) != VERSION {
        return None;
    }
    let flags = u16_at(10);
    let size = [u32_at(12), u32_at(16)];
    let peak = f32::from_bits(u32_at(20));
    if u64_at(24) != stamp.size || u64_at(32) != stamp.modified {
        return None;
    }
    let path_length = u32_at(40) as usize;
    if path_length > 64 * 1024 {
        return None;
    }
    let mut path = vec![0u8; path_length];
    file.read_exact(&mut path).ok()?;
    // Another path with the same hash.
    if path != source.to_string_lossy().as_bytes() {
        return None;
    }
    if flags & FAILED != 0 || with_pixels {
        let mut length = [0u8; 4];
        file.read_exact(&mut length).ok()?;
        let length = u32::from_le_bytes(length) as usize;
        if length > 64 * 1024 * 1024 {
            return None;
        }
        let mut payload = vec![0u8; length];
        file.read_exact(&mut payload).ok()?;
        if flags & FAILED != 0 {
            return Some(Entry::Failed(
                String::from_utf8_lossy(&payload).into_owned(),
            ));
        }
        let pixel_count = size[0] as usize * size[1] as usize;
        let bytes =
            miniz_oxide::inflate::decompress_to_vec_with_limit(&payload, pixel_count * 4).ok()?;
        if bytes.len() != pixel_count * 4 || size[0] == 0 {
            return None;
        }
        let filtered: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| u32::from_le_bytes(*bytes))
            .collect();
        return Some(Entry::Made {
            facts: facts(flags, size, peak),
            pixels: Some(undo_difference(&filtered, size[0] as usize)),
        });
    }
    Some(Entry::Made {
        facts: facts(flags, size, peak),
        pixels: None,
    })
}

fn facts(flags: u16, size: [u32; 2], peak: f32) -> Facts {
    Facts {
        size,
        peak,
        relative: flags & RELATIVE != 0,
        hdr_file: flags & HDR != 0,
    }
}

/// Each code as the difference from the same code of the pixel to its
/// left, wrapping within its bits; the first pixel of a row stays.
fn difference(pixels: &[u32], width: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(pixels.len());
    for row in pixels.chunks(width.max(1)) {
        let mut left = [0u16; 4];
        for pixel in row {
            let codes = unpack(*pixel);
            out.push(pack(std::array::from_fn(|channel| {
                codes[channel].wrapping_sub(left[channel])
            })));
            left = codes;
        }
    }
    out
}

fn undo_difference(filtered: &[u32], width: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(filtered.len());
    for row in filtered.chunks(width.max(1)) {
        let mut left = [0u16; 4];
        for pixel in row {
            let differences = unpack(*pixel);
            let codes = std::array::from_fn(|channel| {
                let bits = if channel == 3 { 0x3 } else { 0x3ff };
                left[channel].wrapping_add(differences[channel]) & bits
            });
            out.push(pack(codes));
            left = codes;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use theia_core::color::{ColorDescription, ColorOrigin, Primaries, Transfer};

    use super::*;
    use crate::loader;

    #[test]
    fn covers_show_sdr_white_as_white() {
        let code = |nits: f32| {
            (theia_core::color::pq_inverse_eotf(nits / 10_000.0) * 1023.0).round() as u16
        };
        let gray = |nits: f32| pack([code(nits), code(nits), code(nits), 3]);
        // A 4 × 2 thumbnail: SDR white, brighter, a fifth of white, black.
        let pixels = [
            [gray(203.0), gray(1000.0), gray(40.6), gray(0.0)],
            [gray(203.0), gray(1000.0), gray(40.6), gray(0.0)],
        ]
        .concat();
        let facts = Facts {
            size: [4, 2],
            peak: 1000.0,
            relative: false,
            hdr_file: true,
        };
        let picture = sdr_picture(&facts, &pixels, 203.0, 4);
        assert_eq!(picture.size, [4, 2]);
        let reds: Vec<u8> = picture.pixels[..4].iter().map(|pixel| pixel.r()).collect();
        // White, clipped, about 49% in sRGB for a fifth of the light, and
        // black.
        assert_eq!(reds[..2], [255, 255]);
        assert!((122..=126).contains(&reds[2]), "{reds:?}");
        assert_eq!(reds[3], 0);
        // Shrunk by whole steps, never narrower than asked.
        assert_eq!(sdr_picture(&facts, &pixels, 203.0, 2).size, [2, 1]);
        assert_eq!(sdr_picture(&facts, &pixels, 203.0, 3).size, [4, 2]);
    }

    fn asset(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test_assets")
            .join(name)
    }

    /// A cache in a folder of its own, removed afterwards.
    struct TestCache {
        cache: Cache,
        dir: PathBuf,
    }

    impl TestCache {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("theia-thumbs-{name}-{}", std::process::id()));
            fs::remove_dir_all(&dir).ok();
            Self {
                cache: Cache::new(dir.clone()),
                dir,
            }
        }
    }

    impl Drop for TestCache {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.dir).ok();
        }
    }

    fn decode(path: &Path) -> Result<Arc<DecodedImage>, String> {
        loader::decode(path).map(|loaded| loaded.image)
    }

    #[test]
    fn differences_undo_exactly() {
        let pixels = vec![
            pack([0, 1023, 5, 3]),
            pack([1023, 0, 6, 0]),
            pack([512, 512, 4, 2]),
            pack([7, 8, 9, 1]),
        ];
        for width in [1, 2, 4] {
            assert_eq!(undo_difference(&difference(&pixels, width), width), pixels);
        }
    }

    /// The Ultra HDR chart's thumbnail holds its gain map's light: an HDR
    /// file, relative to SDR white, peaking near 10,000 nits at 203.
    #[test]
    fn gain_map_thumbnail_is_hdr() {
        let test = TestCache::new("gain-map");
        let Made { entry, .. } =
            test.cache
                .get_or_make(&asset("hdr-chart-ultrahdr.jpg"), false, decode);
        let Entry::Made { facts, .. } = entry else {
            panic!("the chart makes a thumbnail: {entry:?}");
        };
        assert!(facts.hdr_file && facts.relative);
        let peak = facts.peak_nits(203.0);
        assert!((peak - 10_000.0).abs() < 200.0, "{peak}");
    }

    /// A file in linear light is HDR, as it is for the plugins. Version 2
    /// said SDR, so an entry it left is made again.
    #[test]
    fn linear_light_thumbnail_is_hdr() {
        fn linear(path: &Path) -> Result<Arc<DecodedImage>, String> {
            let mut image = decode(path)?;
            Arc::make_mut(&mut image).color =
                ColorDescription::new(Primaries::SRGB, Transfer::Linear, ColorOrigin::Embedded);
            Ok(image)
        }
        let test = TestCache::new("linear");
        let source = asset("basn6a08.png");
        let is_hdr = |made: &Made| match &made.entry {
            Entry::Made { facts, .. } => facts.hdr_file,
            Entry::Failed(why) => panic!("the small PNG makes a thumbnail: {why}"),
        };
        assert!(is_hdr(&test.cache.get_or_make(&source, false, linear)));

        let entry = test.cache.entry_path(&source);
        let mut bytes = fs::read(&entry).unwrap();
        bytes[8..10].copy_from_slice(&2u16.to_le_bytes());
        bytes[10..12].copy_from_slice(&RELATIVE.to_le_bytes());
        fs::write(&entry, bytes).unwrap();
        let made = test.cache.get_or_make(&source, false, linear);
        assert!(made.fresh && is_hdr(&made), "{made:?}");
    }

    /// An entry is made once, read back the same, and made again when the
    /// file changes or its version is old.
    #[test]
    fn entries_follow_their_files() {
        let test = TestCache::new("follow");
        let folder = test.dir.join("images");
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("chart.png");
        fs::copy(asset("hdr-chart-pq.png"), &source).unwrap();

        let Made {
            entry: made, fresh, ..
        } = test.cache.get_or_make(&source, true, decode);
        assert!(fresh);
        let Entry::Made {
            facts,
            pixels: Some(pixels),
        } = &made
        else {
            panic!("the chart makes a thumbnail: {made:?}");
        };
        assert!(facts.hdr_file && !facts.relative);
        assert!(facts.brighter_than_sdr_white(203.0));
        let Made {
            entry: again,
            fresh,
            ..
        } = test.cache.get_or_make(&source, true, |_| {
            panic!("a current entry isn't made again")
        });
        assert!(!fresh);
        assert_eq!(again, made);
        let Made {
            entry: facts_only, ..
        } = test.cache.get_or_make(&source, false, |_| unreachable!());
        assert_eq!(
            facts_only,
            Entry::Made {
                facts: *facts,
                pixels: None
            }
        );
        assert_eq!(pixels.len(), (facts.size[0] * facts.size[1]) as usize);

        // Changed: made again.
        let stamp = Stamp::of(&source).unwrap();
        fs::copy(asset("basn6a08.png"), &source).unwrap();
        assert_ne!(Stamp::of(&source).unwrap(), stamp);
        let Made {
            entry: changed,
            fresh,
            ..
        } = test.cache.get_or_make(&source, false, decode);
        assert!(fresh);
        let Entry::Made { facts, .. } = changed else {
            panic!("the small PNG makes a thumbnail");
        };
        assert!(facts.relative && !facts.hdr_file);
        assert_eq!(facts.size, [32, 32]);

        // An older version: made again.
        let entry = test.cache.entry_path(&source);
        let mut bytes = fs::read(&entry).unwrap();
        bytes[8..10].copy_from_slice(&(VERSION - 1).to_le_bytes());
        fs::write(&entry, bytes).unwrap();
        assert!(
            test.cache
                .read(&source, Stamp::of(&source).unwrap(), false)
                .is_none()
        );
    }

    /// A file that can't be read keeps why, until it changes.
    #[test]
    fn failures_are_kept() {
        let test = TestCache::new("failed");
        fs::create_dir_all(&test.dir).unwrap();
        let source = test.dir.join("short.png");
        fs::write(&source, b"\x89PNG\r\n\x1a\n").unwrap();
        let Made { entry, fresh, .. } = test.cache.get_or_make(&source, true, decode);
        assert!(fresh);
        let Entry::Failed(message) = entry else {
            panic!("a broken file fails");
        };
        assert!(!message.is_empty());
        let Made {
            entry: again,
            fresh,
            ..
        } = test.cache.get_or_make(&source, true, |_| unreachable!());
        assert!(!fresh);
        assert_eq!(again, Entry::Failed(message));
    }

    #[test]
    fn trimming_removes_the_least_recently_used() {
        let test = TestCache::new("trim");
        fs::create_dir_all(&test.dir).unwrap();
        let now = SystemTime::now();
        for (index, name) in ["old", "middle", "new"].iter().enumerate() {
            let path = test.dir.join(format!("{name}.thb"));
            fs::write(&path, vec![0u8; 100]).unwrap();
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(now - std::time::Duration::from_secs(100 - index as u64 * 10))
                .unwrap();
        }
        // An entry being written is neither counted nor removed.
        fs::write(test.dir.join("new.ThreadId(2).part"), vec![0u8; 100]).unwrap();
        assert_eq!(test.cache.size(), None, "not measured yet");
        assert_eq!(test.cache.trim(250).unwrap(), 100);
        assert!(!test.dir.join("old.thb").exists());
        assert!(test.dir.join("middle.thb").exists());
        assert!(test.dir.join("new.ThreadId(2).part").exists());
        assert_eq!(test.cache.size(), Some(200));
        assert_eq!(test.cache.trim(1000).unwrap(), 0);
    }

    /// The size About shows follows what is written: an entry adds its
    /// bytes, and one written again counts once.
    #[test]
    fn the_size_follows_what_is_written() {
        let test = TestCache::new("size");
        assert_eq!(test.cache.trim(1000).unwrap(), 0);
        assert_eq!(test.cache.size(), Some(0), "nothing made yet");
        let source = test.dir.join("a.png");
        let stamp = Stamp {
            size: 1,
            modified: 2,
        };
        let entry = Entry::Failed("no".to_owned());
        test.cache.write(&source, stamp, &entry).unwrap();
        let written = fs::metadata(test.cache.entry_path(&source)).unwrap().len();
        assert_eq!(test.cache.size(), Some(written));
        let longer = Entry::Failed("not an image".to_owned());
        test.cache.write(&source, stamp, &longer).unwrap();
        let rewritten = fs::metadata(test.cache.entry_path(&source)).unwrap().len();
        assert!(rewritten > written);
        assert_eq!(test.cache.size(), Some(rewritten));
    }

    /// How large and slow a 4K capture's thumbnail is. Run with
    /// `cargo test -p theia-gui --release capture_thumbnail -- --ignored
    /// --nocapture`.
    #[test]
    #[ignore = "measures a 34 MB capture"]
    fn capture_thumbnail() {
        let test = TestCache::new("capture");
        let source = asset("Forza Horizon 6 Screenshot 2026.06.13 - 15.16.16.24.jxr");
        let start = Instant::now();
        let image = decode(&source).unwrap();
        let decoded = start.elapsed();
        let start = Instant::now();
        let thumbnail = make_thumbnail(&image, &image.color, THUMBNAIL_MAX);
        let made = start.elapsed();
        let stamp = Stamp::of(&source).unwrap();
        let start = Instant::now();
        test.cache
            .write(&source, stamp, &entry_of(&thumbnail, true))
            .unwrap();
        let written = start.elapsed();
        let start = Instant::now();
        let entry = test.cache.read(&source, stamp, true).unwrap();
        let read = start.elapsed();
        let bytes = fs::metadata(test.cache.entry_path(&source)).unwrap().len();
        println!(
            "decode {decoded:?}, thumbnail {made:?}, write {written:?}, read {read:?}, \
             {bytes} bytes for {} × {}, peak {:.0} nits",
            thumbnail.width, thumbnail.height, thumbnail.peak
        );
        assert!(matches!(
            entry,
            Entry::Made {
                pixels: Some(_),
                ..
            }
        ));
    }
}
