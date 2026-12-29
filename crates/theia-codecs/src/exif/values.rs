//! Values as people read them: "1/1984 s", "Upright (1)". A code keeps its
//! number after its meaning, so the list still says what the file holds.

use super::{GPS_LATITUDE, GPS_LONGITUDE, Group, Tag, USER_COMMENT, Value};

/// ASCII, up to its first NUL; `both` keeps what follows it too, as
/// Copyright has the photographer's and the editor's. Programs write
/// UTF-8 there, and older ones Latin-1.
pub fn plain_text(data: &[u8], both: bool) -> String {
    let mut parts = data
        .split(|&byte| byte == 0)
        .map(|part| match std::str::from_utf8(part) {
            Ok(text) => clean(text),
            Err(_) => clean(
                &part
                    .iter()
                    .map(|&byte| char::from(byte))
                    .collect::<String>(),
            ),
        });
    if both {
        let parts: Vec<String> = parts.filter(|part| !part.trim().is_empty()).collect();
        parts.join(", ")
    } else {
        parts.next().unwrap_or_default()
    }
}

/// UTF-16, up to its first NUL.
pub fn wide_text(data: &[u8], big_endian: bool) -> String {
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| {
            if big_endian {
                u16::from_be_bytes(pair)
            } else {
                u16::from_le_bytes(pair)
            }
        })
        .take_while(|&unit| unit != 0)
        .collect();
    clean(&String::from_utf16_lossy(&units))
}

/// The text of the undefined values that hold some: the versions, and the
/// comment and the GPS notes, which name their character set first.
pub fn coded_text(group: Group, id: u16, data: &[u8], big_endian: bool) -> Option<String> {
    match (group, id) {
        // Four digits; more than a few bytes is something else.
        (Group::Photo, 0x9000 | 0xA000) | (Group::Interop, 0x0002) => {
            let is_version = data.len() <= 16 && data.iter().all(u8::is_ascii_graphic);
            is_version.then(|| plain_text(data, false))
        }
        (Group::Photo, USER_COMMENT) | (Group::Location, 0x1B | 0x1C) => {
            let (set, text) = data.split_at_checked(8)?;
            match set {
                b"ASCII\0\0\0" | b"\0\0\0\0\0\0\0\0" => Some(plain_text(text, false)),
                b"UNICODE\0" => Some(match text {
                    [0xFE, 0xFF, rest @ ..] => wide_text(rest, true),
                    [0xFF, 0xFE, rest @ ..] => wide_text(rest, false),
                    // The order should be the file's, but many programs
                    // write their own. Where the zero bytes of Western
                    // letters are tells.
                    _ => {
                        let zeros = |first: usize| {
                            text.iter()
                                .skip(first)
                                .step_by(2)
                                .filter(|&&b| b == 0)
                                .count()
                        };
                        let big_endian = match zeros(0).cmp(&zeros(1)) {
                            std::cmp::Ordering::Greater => true,
                            std::cmp::Ordering::Less => false,
                            std::cmp::Ordering::Equal => big_endian,
                        };
                        wide_text(text, big_endian)
                    }
                }),
                _ => None,
            }
        }
        _ => None,
    }
}

/// `text` with one kind of line break and without control characters, and
/// those that turn the direction of the text around them: it is shown in
/// the viewer and printed in terminals.
fn clean(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\r' => '\n',
            '\t' => ' ',
            c => c,
        })
        .filter(|&c| {
            (c == '\n' || !c.is_control())
                && !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        })
        .collect::<String>()
        .trim_end()
        .to_owned()
}

pub fn text(tag: &Tag) -> String {
    match &tag.value {
        Value::Text(text) => match (tag.group, letter(tag.group, tag.id, text.trim())) {
            (Group::Location, Some(meaning)) => format!("{meaning} ({})", text.trim()),
            _ => text.clone(),
        },
        Value::Numbers(numbers) => of_numbers(tag, numbers),
        Value::SignedNumbers(numbers) => join(numbers.iter().map(i32::to_string), ", "),
        Value::Fractions(parts) => {
            let values: Vec<Option<f64>> = parts
                .iter()
                .map(|&[top, bottom]| ratio(top.into(), bottom.into()))
                .collect();
            // All ones on top is EXIF's infinity, for a distance.
            if (tag.group, tag.id) == (Group::Photo, 0x9206)
                && parts.first().is_some_and(|part| part[0] == u32::MAX)
            {
                return "Infinity".to_owned();
            }
            of_fractions(tag, &values)
        }
        Value::SignedFractions(parts) => {
            let values: Vec<Option<f64>> = parts
                .iter()
                .map(|&[top, bottom]| ratio(top.into(), bottom.into()))
                .collect();
            of_fractions(tag, &values)
        }
        Value::Floats(values) => join(values.iter().map(|&value| decimal(value, 4)), ", "),
        Value::Bytes { length, start } => of_bytes(tag, *length, start),
        Value::List(count) => format!("{} values", grouped(*count as u64)),
        Value::Unreadable => "Can't be read".to_owned(),
    }
}

fn ratio(top: f64, bottom: f64) -> Option<f64> {
    (bottom != 0.0).then_some(top / bottom)
}

fn join(parts: impl Iterator<Item = String>, between: &str) -> String {
    parts.collect::<Vec<_>>().join(between)
}

/// A number with up to `digits` decimals, without zeros at its end.
fn decimal(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        &text
    };
    if text == "-0" { "0" } else { text }.to_owned()
}

/// 53722 as "53,722".
fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Seconds as cameras say them: "1/1984 s", "0.5 s", "30 s".
fn exposure(seconds: f64) -> String {
    if seconds > 0.0 && seconds < 0.3 {
        format!("1/{} s", (1.0 / seconds).round())
    } else {
        format!("{} s", decimal(seconds, 1))
    }
}

fn of_fractions(tag: &Tag, values: &[Option<f64>]) -> String {
    let plain = |value: &Option<f64>| value.map_or_else(|| "?".to_owned(), |v| decimal(v, 4));
    let with = |unit: &str| match values {
        [Some(value)] => Some(format!("{}{unit}", decimal(*value, 2))),
        _ => None,
    };
    let one = match values {
        [Some(value)] => Some(*value),
        // One fraction over zero, which writers mean as "not known".
        [None] => return "Unknown".to_owned(),
        _ => None,
    };
    let f_number = |value: f64| format!("f/{}", decimal(value, 2));
    let special = match (tag.group, tag.id) {
        (Group::Photo, 0x829A) => one.map(exposure),
        (Group::Photo, 0x829D) => one.map(f_number),
        // APEX values, which count in stops.
        (Group::Photo, 0x9201) => one.map(|stops| exposure((-stops).exp2())),
        (Group::Photo, 0x9202 | 0x9205) => one.map(|stops| f_number((stops / 2.0).exp2())),
        (Group::Photo, 0x9203) => with(""),
        (Group::Photo, 0x9204) => one.map(|stops| match decimal(stops, 2) {
            text if stops > 0.0 && text != "0" => format!("+{text} EV"),
            text => format!("{text} EV"),
        }),
        (Group::Photo, 0x9206) => match one {
            Some(0.0) => Some("Unknown".to_owned()),
            _ => with(" m"),
        },
        (Group::Photo, 0x920A) => with(" mm"),
        (Group::Location, GPS_LATITUDE | GPS_LONGITUDE | 0x14 | 0x16) => match values {
            [degrees, minutes, seconds] => Some(format!(
                "{}° {}′ {}″",
                plain(degrees),
                plain(minutes),
                plain(seconds)
            )),
            _ => None,
        },
        (Group::Location, 0x06 | 0x1F) => with(" m"),
        (Group::Location, 0x0F | 0x11 | 0x18) => with("°"),
        (Group::Location, 0x07) => match values {
            [Some(hours), Some(minutes), Some(seconds)] => {
                Some(format!("{hours:02.0}:{minutes:02.0}:{seconds:02.0}"))
            }
            _ => None,
        },
        _ => None,
    };
    special.unwrap_or_else(|| join(values.iter().map(plain), ", "))
}

fn of_numbers(tag: &Tag, numbers: &[u32]) -> String {
    match (tag.group, tag.id, numbers) {
        (Group::Location, 0x00, parts) => return join(parts.iter().map(u32::to_string), "."),
        (Group::Photo, 0xA405, [0]) => return "Unknown".to_owned(),
        (Group::Photo, 0xA405, [length]) => return format!("{length} mm"),
        (Group::Thumbnail, 0x0201, [at]) => return grouped((*at).into()),
        (Group::Thumbnail, 0x0202, [length]) => {
            return format!("{} bytes", grouped((*length).into()));
        }
        _ => {}
    }
    if let [code] = numbers
        && let Some(meaning) = meaning(tag.group, tag.id, *code)
    {
        return format!("{meaning} ({code})");
    }
    join(numbers.iter().map(u32::to_string), ", ")
}

fn of_bytes(tag: &Tag, length: usize, start: &[u8]) -> String {
    if (tag.group, tag.id) == (Group::Photo, 0x9101) && length == start.len() {
        let names = ["", "Y", "Cb", "Cr", "R", "G", "B"];
        let named: Option<Vec<&str>> = start
            .iter()
            .filter(|&&code| code != 0)
            .map(|&code| names.get(usize::from(code)).copied())
            .collect();
        if let Some(named) = named.filter(|named| !named.is_empty()) {
            return named.join(", ");
        }
    }
    if let (1, [code]) = (length, start) {
        return match meaning(tag.group, tag.id, (*code).into()) {
            Some(meaning) => format!("{meaning} ({code})"),
            None => code.to_string(),
        };
    }
    format!("{} bytes", grouped(length as u64))
}

/// What the GPS directory's letters mean.
fn letter(group: Group, id: u16, letter: &str) -> Option<&'static str> {
    if group != Group::Location {
        return None;
    }
    Some(match (id, letter) {
        (0x01 | 0x13, "N") => "North",
        (0x01 | 0x13, "S") => "South",
        (0x03 | 0x15, "E") => "East",
        (0x03 | 0x15, "W") => "West",
        (0x09, "A") => "Measuring",
        (0x09, "V") => "Interrupted",
        (0x0A, "2") => "Two-dimensional",
        (0x0A, "3") => "Three-dimensional",
        (0x0C, "K") => "km/h",
        (0x0C, "M") => "mph",
        (0x0C, "N") => "Knots",
        (0x0E | 0x10 | 0x17, "T") => "True north",
        (0x0E | 0x10 | 0x17, "M") => "Magnetic north",
        (0x19, "K") => "Kilometers",
        (0x19, "M") => "Miles",
        (0x19, "N") => "Nautical miles",
        _ => return None,
    })
}

/// What a code means, for the tags that hold one of a list.
fn meaning(group: Group, id: u16, code: u32) -> Option<&'static str> {
    let of = |names: &[&'static str]| names.get(code as usize).copied().filter(|n| !n.is_empty());
    if group == Group::Location {
        return match id {
            0x05 => of(&[
                "Above sea level",
                "Below sea level",
                "Above sea level",
                "Below sea level",
            ]),
            0x1E => of(&["Not corrected", "Corrected"]),
            _ => None,
        };
    }
    match id {
        0x0103 => match code {
            1 => Some("None"),
            6 | 7 => Some("JPEG"),
            _ => None,
        },
        0x0106 => match code {
            2 => Some("RGB"),
            6 => Some("YCbCr"),
            _ => None,
        },
        0x0112 => of(&[
            "",
            "Upright",
            "Mirrored",
            "Upside down",
            "Mirrored, upside down",
            "Mirrored, turn left to view",
            "Turn right to view",
            "Mirrored, turn right to view",
            "Turn left to view",
        ]),
        0x0128 | 0xA210 => of(&["", "None", "Inch", "Centimeter"]),
        0x0213 => of(&["", "Centered", "Co-sited"]),
        0x8822 => of(&[
            "Not defined",
            "Manual",
            "Normal program",
            "Aperture priority",
            "Shutter priority",
            "Creative program",
            "Action program",
            "Portrait",
            "Landscape",
        ]),
        0x8830 => of(&[
            "Unknown",
            "Standard output sensitivity",
            "Recommended exposure index",
            "ISO speed",
        ]),
        0x9207 => match code {
            255 => Some("Other"),
            _ => of(&[
                "Unknown",
                "Average",
                "Center-weighted average",
                "Spot",
                "Multi-spot",
                "Pattern",
                "Partial",
            ]),
        },
        0x9208 => match code {
            9 => Some("Fine weather"),
            10 => Some("Cloudy"),
            11 => Some("Shade"),
            17 => Some("Standard light A"),
            18 => Some("Standard light B"),
            19 => Some("Standard light C"),
            20 => Some("D55"),
            21 => Some("D65"),
            22 => Some("D75"),
            23 => Some("D50"),
            255 => Some("Other"),
            _ => of(&["Unknown", "Daylight", "Fluorescent", "Tungsten", "Flash"]),
        },
        // Bit 5: there is no flash. Bit 0: it fired.
        0x9209 => Some(if code & 0x20 != 0 {
            "No flash"
        } else if code & 1 != 0 {
            "Fired"
        } else {
            "Off"
        }),
        0xA001 => match code {
            1 => Some("sRGB"),
            2 => Some("Adobe RGB"),
            0xFFFF => Some("Uncalibrated"),
            _ => None,
        },
        0xA217 => of(&[
            "",
            "Not defined",
            "One-chip color area",
            "Two-chip color area",
            "Three-chip color area",
            "Color sequential area",
            "",
            "Trilinear",
            "Color sequential linear",
        ]),
        0xA300 => of(&["", "Film scanner", "Print scanner", "Digital camera"]),
        0xA301 => of(&["", "Directly photographed"]),
        0xA401 => of(&["Normal", "Custom"]),
        0xA402 => of(&["Auto", "Manual", "Auto bracket"]),
        0xA403 => of(&["Auto", "Manual"]),
        0xA406 => of(&["Standard", "Landscape", "Portrait", "Night"]),
        0xA407 => of(&[
            "None",
            "Low gain up",
            "High gain up",
            "Low gain down",
            "High gain down",
        ]),
        0xA408 => of(&["Normal", "Soft", "Hard"]),
        0xA409 => of(&["Normal", "Low", "High"]),
        0xA40A => of(&["Normal", "Soft", "Hard"]),
        0xA40C => of(&["Unknown", "Macro", "Close view", "Distant view"]),
        0xA460 => of(&[
            "Unknown",
            "Not combined",
            "Combined",
            "Combined while shooting",
        ]),
        _ => None,
    }
}
