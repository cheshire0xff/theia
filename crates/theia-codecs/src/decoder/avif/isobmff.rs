//! The ISO base media file format boxes of an AVIF file: which items it
//! holds, how they relate and where their data is.
//!
//! Adapted from `input/isobmff.rs` of hdrshot-core 2.5.0
//! (https://github.com/snaketech-tu/hdrshot), licensed under the Apache
//! License, Version 2.0; see LICENSE-APACHE in this directory. Changed for
//! Theia: the gain-map, brand and primary-rewriting functions are removed,
//! and the EXIF item is found.

use std::ops::Range;

/// The boxes of a HEIF `meta` box that say which item is what.
#[derive(Default)]
pub(super) struct Meta {
    pub primary: u32,
    /// Item IDs and types.
    items: Vec<(u32, [u8; 4])>,
    /// References: type, from, to.
    refs: Vec<([u8; 4], u32, Vec<u32>)>,
    /// Properties: type and body.
    properties: Vec<([u8; 4], Range<usize>)>,
    /// Item ID and the (1-based) indexes of its properties.
    associations: Vec<(u32, Vec<u16>)>,
    locations: Vec<Location>,
    idat: Option<Range<usize>>,
}

/// Where an item's data is: its ID, construction method (0 for the file,
/// 1 for the `idat` box) and extents (offset and length).
type Location = (u32, u8, Vec<(u64, u64)>);

/// The boxes in `range`: each one's type and the range of its body.
fn boxes(file: &[u8], range: Range<usize>) -> Vec<([u8; 4], Range<usize>)> {
    let mut out = Vec::new();
    let mut at = range.start;
    while at + 8 <= range.end {
        let size = u64::from(u32::from_be_bytes(file[at..at + 4].try_into().unwrap()));
        let kind: [u8; 4] = file[at + 4..at + 8].try_into().unwrap();
        let (header, size) = match size {
            0 => (8, (range.end - at) as u64),
            1 => match file.get(at + 8..at + 16) {
                Some(bytes) => (16, u64::from_be_bytes(bytes.try_into().unwrap())),
                None => break,
            },
            size => (8, size),
        };
        let Some(end) = usize::try_from(size)
            .ok()
            .and_then(|size| at.checked_add(size))
        else {
            break;
        };
        if size < header as u64 || end > range.end {
            break;
        }
        out.push((kind, at + header..end));
        at = end;
    }
    out
}

struct Cursor<'a> {
    data: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn uint(&mut self, bytes: usize) -> Option<u64> {
        let data = self.data.get(self.at..self.at + bytes)?;
        self.at += bytes;
        Some(
            data.iter()
                .fold(0, |value, &byte| value << 8 | u64::from(byte)),
        )
    }
    fn u8(&mut self) -> Option<u8> {
        self.uint(1).map(|value| value as u8)
    }
    fn u16(&mut self) -> Option<u16> {
        self.uint(2).map(|value| value as u16)
    }
    fn u32(&mut self) -> Option<u32> {
        self.uint(4).map(|value| value as u32)
    }
    fn kind(&mut self) -> Option<[u8; 4]> {
        let kind = self.data.get(self.at..self.at + 4)?.try_into().ok()?;
        self.at += 4;
        Some(kind)
    }
}

impl Meta {
    pub(super) fn parse(file: &[u8]) -> Option<Self> {
        let (_, meta) = boxes(file, 0..file.len())
            .into_iter()
            .find(|(kind, _)| kind == b"meta")?;
        let mut m = Self::default();
        // A full box: version and flags first.
        for (kind, body) in boxes(file, meta.start + 4..meta.end) {
            let data = &file[body.clone()];
            let mut c = Cursor { data, at: 0 };
            match &kind {
                b"pitm" => {
                    let version = c.u8()?;
                    c.at = 4;
                    m.primary = if version != 0 {
                        c.u32()?
                    } else {
                        u32::from(c.u16()?)
                    };
                }
                b"iinf" => {
                    let version = c.u8()?;
                    let skip = if version == 0 { 6 } else { 8 };
                    for (kind, infe) in boxes(file, body.start + skip..body.end) {
                        if &kind != b"infe" {
                            continue;
                        }
                        let mut c = Cursor {
                            data: &file[infe],
                            at: 0,
                        };
                        let version = c.u8()?;
                        if version < 2 {
                            continue;
                        }
                        c.at = 4;
                        let id = if version == 2 {
                            u32::from(c.u16()?)
                        } else {
                            c.u32()?
                        };
                        c.u16()?; // protection index
                        m.items.push((id, c.kind()?));
                    }
                }
                b"iref" => {
                    let wide = c.u8()? != 0;
                    for (kind, reference) in boxes(file, body.start + 4..body.end) {
                        let mut c = Cursor {
                            data: &file[reference],
                            at: 0,
                        };
                        let id = |c: &mut Cursor| {
                            if wide {
                                c.u32()
                            } else {
                                c.u16().map(u32::from)
                            }
                        };
                        let from = id(&mut c)?;
                        let count = c.u16()?;
                        let to = (0..count).map(|_| id(&mut c)).collect::<Option<_>>()?;
                        m.refs.push((kind, from, to));
                    }
                }
                b"iprp" => {
                    for (kind, child) in boxes(file, body.clone()) {
                        match &kind {
                            b"ipco" => m.properties = boxes(file, child),
                            b"ipma" => m.parse_ipma(&file[child])?,
                            _ => {}
                        }
                    }
                }
                b"iloc" => m.parse_iloc(data)?,
                b"idat" => m.idat = Some(body),
                _ => {}
            }
        }
        Some(m)
    }

    fn parse_ipma(&mut self, data: &[u8]) -> Option<()> {
        let mut c = Cursor { data, at: 0 };
        let version = c.u8()?;
        let flags = c.uint(3)?;
        for _ in 0..c.u32()? {
            let id = if version == 0 {
                u32::from(c.u16()?)
            } else {
                c.u32()?
            };
            let count = c.u8()?;
            let indexes = (0..count)
                .map(|_| {
                    if flags & 1 != 0 {
                        c.u16().map(|value| value & 0x7FFF)
                    } else {
                        c.u8().map(|value| u16::from(value & 0x7F))
                    }
                })
                .collect::<Option<_>>()?;
            self.associations.push((id, indexes));
        }
        Some(())
    }

    fn parse_iloc(&mut self, data: &[u8]) -> Option<()> {
        let mut c = Cursor { data, at: 0 };
        let version = c.u8()?;
        c.at = 4;
        let sizes = c.u16()?;
        let (offset_size, length_size) = (usize::from(sizes >> 12), usize::from(sizes >> 8 & 15));
        let base_offset_size = usize::from(sizes >> 4 & 15);
        let index_size = if version >= 1 {
            usize::from(sizes & 15)
        } else {
            0
        };
        let count = if version < 2 {
            u32::from(c.u16()?)
        } else {
            c.u32()?
        };
        for _ in 0..count {
            let id = if version < 2 {
                u32::from(c.u16()?)
            } else {
                c.u32()?
            };
            let method = if version >= 1 {
                (c.u16()? & 15) as u8
            } else {
                0
            };
            c.u16()?; // data reference index
            let base = c.uint(base_offset_size)?;
            let extents = (0..c.u16()?)
                .map(|_| {
                    c.uint(index_size)?;
                    Some((
                        base.checked_add(c.uint(offset_size)?)?,
                        c.uint(length_size)?,
                    ))
                })
                .collect::<Option<_>>()?;
            self.locations.push((id, method, extents));
        }
        Some(())
    }

    /// The items that item `from` refers to with references of `kind`,
    /// such as the tiles of a grid (`dimg`).
    pub(super) fn references(&self, kind: &[u8; 4], from: u32) -> Option<&[u32]> {
        self.refs
            .iter()
            .find(|reference| &reference.0 == kind && reference.1 == from)
            .map(|reference| reference.2.as_slice())
    }

    /// The properties of item `id` in their order, with their bodies.
    pub(super) fn properties_of<'a>(
        &'a self,
        file: &'a [u8],
        id: u32,
    ) -> impl Iterator<Item = ([u8; 4], &'a [u8])> + 'a {
        self.associations
            .iter()
            .filter(move |association| association.0 == id)
            .flat_map(|association| association.1.iter())
            .filter_map(move |&index| {
                let (kind, body) = self.properties.get(usize::from(index).checked_sub(1)?)?;
                Some((*kind, file.get(body.clone())?))
            })
    }

    pub(super) fn item_type(&self, id: u32) -> Option<[u8; 4]> {
        self.items
            .iter()
            .find(|item| item.0 == id)
            .map(|item| item.1)
    }

    fn property(&self, id: u32, kind: &[u8; 4]) -> Option<Range<usize>> {
        let (_, indexes) = self
            .associations
            .iter()
            .find(|association| association.0 == id)?;
        indexes.iter().find_map(|&index| {
            let (property_kind, body) = self.properties.get(usize::from(index).checked_sub(1)?)?;
            (property_kind == kind).then(|| body.clone())
        })
    }

    /// The bytes of an item.
    pub(super) fn item_data(&self, file: &[u8], id: u32) -> Option<Vec<u8>> {
        let (_, method, extents) = self.locations.iter().find(|location| location.0 == id)?;
        let source = match method {
            0 => file,
            1 => file.get(self.idat.clone()?)?,
            _ => return None,
        };
        let mut out = Vec::new();
        for &(offset, length) in extents {
            let start = usize::try_from(offset).ok()?;
            let end = if length == 0 {
                source.len()
            } else {
                start.checked_add(usize::try_from(length).ok()?)?
            };
            out.extend_from_slice(source.get(start..end)?);
            // Extents that repeat could grow without end.
            if out.len() > source.len() {
                return None;
            }
        }
        Some(out)
    }

    /// The EXIF of the primary image, or of the file: an item that
    /// describes (`cdsc`) the primary image, else the first there is. An
    /// item whose data isn't there is empty.
    pub(super) fn exif(&self, file: &[u8]) -> Option<Vec<u8>> {
        let ids = || {
            self.items
                .iter()
                .filter(|(_, kind)| kind == b"Exif")
                .map(|&(id, _)| id)
        };
        let id = ids()
            .find(|&id| {
                self.references(b"cdsc", id)
                    .is_some_and(|images| images.contains(&self.primary))
            })
            .or_else(|| ids().next())?;
        Some(self.item_data(file, id).unwrap_or_default())
    }

    /// The primary image's alpha plane, an auxiliary image.
    pub(super) fn alpha(&self, file: &[u8]) -> Option<u32> {
        self.refs.iter().find_map(|(kind, from, to)| {
            if kind != b"auxl" || !to.contains(&self.primary) {
                return None;
            }
            let aux = file.get(self.property(*from, b"auxC")?)?;
            // A full box: version and flags, then the type as a C string.
            let urn = aux.get(4..)?.split(|&byte| byte == 0).next()?;
            (urn == b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha"
                || urn == b"urn:mpeg:hevc:2015:auxid:1")
                .then_some(*from)
        })
    }
}
