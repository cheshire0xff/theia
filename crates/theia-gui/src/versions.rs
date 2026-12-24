//! The versions of a shot (docs/design/README.md, The Strip): the files of
//! the folder that show the same thing, matched by their names alone, or the
//! images of a set (sets.rs). ↑ and ↓ step through them in the image view.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use theia_sets::Image;

use crate::folder::{self, natural_order};

/// How versions of a shot are told: by a set, or else by their names. The
/// first that finds another file counts, in this order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rule {
    /// They are kept as a set, whatever their names.
    Set,
    /// The same number at the start, then a letter, as a comparison set is
    /// named: `01a lake.jxr` and `01b lake.jpg`.
    Number,
    /// The same whole name in another format: `shot.jxr` and `shot.png`.
    Name,
    /// The same text after the first `_`: `run4_lake.png` and
    /// `run5_lake.png`.
    Ending,
}

impl Rule {
    const BY_NAME: [Self; 3] = [Self::Number, Self::Name, Self::Ending];

    /// The part of a name, without its extension, that versions share.
    fn shared(self, name: &str) -> Option<&str> {
        match self {
            Self::Set => None,
            Self::Number => {
                let (number, rest) = name.split_at(name.len() - without_number(name).len());
                // One letter, not a word such as `2nd` or a code such as
                // `3f8a`.
                let mut rest = rest.chars();
                let letter = rest.next().is_some_and(|c| c.is_ascii_alphabetic());
                let word = rest.next().is_some_and(|c| c.is_ascii_alphanumeric());
                (!number.is_empty() && letter && !word).then_some(number)
            }
            Self::Name => Some(name),
            Self::Ending => {
                let (start, ending) = name.split_once('_')?;
                // Steam ends every capture in `_1`, after its date and time,
                // and nothing after a game's name and the time says what it
                // shows. A run may be named by its time alone.
                let run = start.starts_with(|c: char| c.is_ascii_digit())
                    && !without_number(ending).is_empty();
                let counts = run || time_after_date(start).is_none();
                (!ending.is_empty() && counts).then_some(ending)
            }
        }
    }

    /// What tells a file from its versions.
    fn caption(self, path: &Path) -> String {
        let name = name(path);
        let caption = match self {
            Self::Set => &name,
            Self::Number => without_number(&name),
            Self::Name => return folder::format_label(path),
            Self::Ending => name.split_once('_').map_or("", |(start, _)| start),
        };
        if caption.is_empty() {
            name.into_owned()
        } else {
            caption.to_owned()
        }
    }
}

/// The versions of an image, the image among them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Versions {
    pub rule: Rule,
    /// What their names share: "01", or "lake" of `run4_lake`. For a set, all
    /// their names, with a `/` between them, which no name has.
    pub shared: String,
    /// Their places among the folder's files, in the order ↑ and ↓ go
    /// through them, first to last.
    pub files: Vec<usize>,
    /// What tells each of them apart, in the same order: "run4".
    pub captions: Vec<String>,
    /// The image's own place in `files`.
    pub at: usize,
}

impl Versions {
    /// The versions of `files[index]`, or None when no other file is one.
    /// If it is one of those `before`, they are matched as they were, even
    /// where its own name would match another way first. `written` says when
    /// a file was written. It is asked only of versions that go by it.
    pub fn find(
        files: &[PathBuf],
        index: usize,
        before: Option<&Self>,
        mut written: impl FnMut(&Path) -> u64,
    ) -> Option<Self> {
        let image = name(files.get(index)?);
        let before = before
            .filter(|before| before.rule.shared(&image) == Some(before.shared.as_str()))
            .map(|before| before.rule);
        let mut rules = before.into_iter().chain(Rule::BY_NAME);
        let (rule, shared, mut found) = rules.find_map(|rule| {
            let shared = rule.shared(&image)?;
            let found: Vec<usize> = (0..files.len())
                .filter(|&file| rule.shared(&name(&files[file])) == Some(shared))
                .collect();
            let others = match rule {
                // A set has several letters. `4K_lake` and `4K_bridge` share
                // theirs, so they aren't one.
                Rule::Number => {
                    let own = letter(&image);
                    found.iter().any(|&file| letter(&name(&files[file])) != own)
                }
                Rule::Set | Rule::Name | Rule::Ending => found.len() > 1,
            };
            others.then_some((rule, shared, found))
        })?;
        let by_name = |a: usize, b: usize| {
            natural_order(&folder::file_name(&files[a]), &folder::file_name(&files[b]))
        };
        match rule {
            Rule::Set => {}
            // By letter.
            Rule::Number => found.sort_by(|&a, &b| by_name(a, b)),
            // As they are in the folder.
            Rule::Name => {}
            // The newest first. Written at the same moment, such as copies,
            // the later name counts as newer.
            Rule::Ending => {
                let mut timed: Vec<(u64, usize)> = found
                    .iter()
                    .map(|&file| (written(&files[file]), file))
                    .collect();
                timed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| by_name(b.1, a.1)));
                found = timed.into_iter().map(|(_, file)| file).collect();
            }
        }
        Some(Self {
            rule,
            shared: shared.to_owned(),
            at: found.iter().position(|&file| file == index)?,
            captions: captions(rule, files, &found),
            files: found,
        })
    }

    /// The images of a set that `files[index]` is in, in the set's order, or
    /// None when no other of them is among the files.
    pub fn of_set(files: &[PathBuf], index: usize, set: &[Image]) -> Option<Self> {
        let place = |image: &Image| files.iter().position(|file| *file == image.path);
        let there = set.iter().filter_map(|image| Some((place(image)?, image)));
        let (places, images): (Vec<usize>, Vec<&Image>) = there.unzip();
        let caption = |image: &&Image| match image.label.as_str() {
            "" => caption_beside(&image.path, images.iter().map(|other| &other.path)),
            label => label.to_owned(),
        };
        let names = images.iter().map(|image| folder::file_name(&image.path));
        (places.len() > 1).then_some(Self {
            rule: Rule::Set,
            shared: names.collect::<Vec<_>>().join("/"),
            at: places.iter().position(|&file| file == index)?,
            captions: images.iter().map(caption).collect(),
            files: places,
        })
    }

    /// What the names share, in short, for the strip's line: "lake".
    pub fn label(&self) -> &str {
        match self.rule {
            Rule::Set => "Set",
            Rule::Name => "Same name",
            Rule::Number | Rule::Ending => &self.shared,
        }
    }

    /// How the names match, for a tooltip: "names that end in “_lake”".
    pub fn how(&self) -> String {
        match self.rule {
            Rule::Set => "a set of this folder".to_owned(),
            Rule::Number => format!("names that start with “{}”", self.shared),
            Rule::Name => "the same name in another format".to_owned(),
            Rule::Ending => format!("names that end in “_{}”", self.shared),
        }
    }

    /// The file `by` places further on, staying within the versions.
    pub fn step(&self, by: isize) -> usize {
        let last = self.files.len() as isize - 1;
        self.files[(self.at as isize + by).clamp(0, last) as usize]
    }
}

/// What tells each version apart. Those left with the same words are one
/// version in two formats, so their formats follow.
fn captions(rule: Rule, files: &[PathBuf], found: &[usize]) -> Vec<String> {
    let mut captions: Vec<String> = found
        .iter()
        .map(|&file| rule.caption(&files[file]))
        .collect();
    let mut times: HashMap<String, usize> = HashMap::new();
    for caption in &captions {
        *times.entry(caption.clone()).or_default() += 1;
    }
    for (caption, &file) in captions.iter_mut().zip(found) {
        if times[caption] > 1 {
            add_format(caption, &files[file]);
        }
    }
    captions
}

fn add_format(caption: &mut String, path: &Path) {
    caption.push_str(" · ");
    caption.push_str(&folder::format_label(path));
}

/// A file's name without its extension.
fn name(path: &Path) -> Cow<'_, str> {
    path.file_stem().unwrap_or_default().to_string_lossy()
}

/// A name without the digits it starts with.
fn without_number(name: &str) -> &str {
    name.trim_start_matches(|c: char| c.is_ascii_digit())
}

/// The letter after the number a name starts with, whatever its case.
fn letter(name: &str) -> Option<char> {
    let letter = without_number(name).chars().next();
    letter.map(|letter| letter.to_ascii_lowercase())
}

/// The caption of `files[index]` among its folder's images: its name without
/// the extension, or for a capture named by date and time, only the time and
/// what follows it: "20.17.42" of `Game 2026.12.18 - 20.17.42.07.jxr`. Beside
/// the same shot in another format, its own format follows.
pub fn caption_in_folder(files: &[PathBuf], index: usize) -> String {
    let beside = [index.checked_sub(1), index.checked_add(1)];
    let beside = beside.into_iter().filter_map(|index| files.get(index?));
    caption_beside(&files[index], beside)
}

/// The caption an image has in its folder, beside `others` from anywhere.
pub fn caption_beside<'a>(path: &Path, others: impl IntoIterator<Item = &'a PathBuf>) -> String {
    let shot = name(path);
    let mut caption = time_after_date(&shot).unwrap_or_else(|| shot.to_string());
    let mut others = others.into_iter();
    if others.any(|other| name(other) == shot && other.extension() != path.extension()) {
        add_format(&mut caption, path);
    }
    caption
}

/// A date's numbers, two digits each: the year's halves, the month and the
/// day. Then a time's.
const DATE: [RangeInclusive<u8>; 4] = [19..=20, 0..=99, 1..=12, 1..=31];
const TIME: [RangeInclusive<u8>; 3] = [0..=23, 0..=59, 0..=59];

/// The time after the date in a name, and what follows it.
fn time_after_date(name: &str) -> Option<String> {
    let date = (0..name.len())
        .filter_map(|at| name.get(at..))
        .find_map(|text| after_numbers(text, &DATE))?;
    let start = date.trim_start_matches([' ', '-', '_', '.']);
    let after = after_numbers(start, &TIME)?;
    let time = &start[..start.len() - after.len()];
    // The hundredths of a second that NVIDIA's names go on with.
    let rest = after
        .strip_prefix('.')
        .map(without_number)
        .filter(|rest| after.len() - rest.len() == 3);
    Some(format!("{time}{}", rest.unwrap_or(after)))
}

/// What follows the numbers at the start of `text`, of two digits and in
/// their ranges, with a dot, a dash or nothing between them.
fn after_numbers<'a>(text: &'a str, ranges: &[RangeInclusive<u8>]) -> Option<&'a str> {
    let mut rest = text;
    for (index, range) in ranges.iter().enumerate() {
        if index > 0 {
            rest = rest.strip_prefix(['.', '-']).unwrap_or(rest);
        }
        let number = rest.get(..2)?;
        if !number.bytes().all(|byte| byte.is_ascii_digit())
            || !range.contains(&number.parse().ok()?)
        {
            return None;
        }
        rest = &rest[2..];
    }
    Some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names
            .iter()
            .map(|name| PathBuf::from("coast").join(name))
            .collect()
    }

    /// The versions of the file `name`, by name, with their captions. Files
    /// were written in the order given.
    fn versions(name: &str, names: &[&str]) -> Option<(Rule, Vec<(String, String)>)> {
        let files = paths(names);
        let index = names.iter().position(|other| *other == name).unwrap();
        let written = |path: &Path| files.iter().position(|file| file == path).unwrap() as u64;
        let versions = Versions::find(&files, index, None, written)?;
        assert_eq!(versions.files[versions.at], index, "itself among them");
        let named = versions
            .files
            .iter()
            .zip(&versions.captions)
            .map(|(&file, caption)| (names[file].to_owned(), caption.clone()))
            .collect();
        Some((versions.rule, named))
    }

    fn names(found: &[(String, String)]) -> Vec<&str> {
        found.iter().map(|(name, _)| name.as_str()).collect()
    }

    fn captions(found: &[(String, String)]) -> Vec<&str> {
        found.iter().map(|(_, caption)| caption.as_str()).collect()
    }

    #[test]
    fn a_comparison_set_goes_by_letter() {
        let folder = [
            "01c lake SDR peak500.jpg",
            "01a lake Ultra HDR.jpg",
            "02a bridge Ultra HDR.jpg",
            "01B lake SDR peak800.jpg",
            "02b bridge SDR peak800.jpg",
            "01 notes.jpg",
            "011a lake.jpg",
        ];
        let (rule, found) = versions("01B lake SDR peak800.jpg", &folder).unwrap();
        assert_eq!(rule, Rule::Number);
        assert_eq!(
            captions(&found),
            [
                "a lake Ultra HDR",
                "B lake SDR peak800",
                "c lake SDR peak500"
            ]
        );
        // Every file of a set finds the same set.
        for name in ["01a lake Ultra HDR.jpg", "01c lake SDR peak500.jpg"] {
            assert_eq!(versions(name, &folder).unwrap().1, found);
        }
        // Alone with its number.
        assert_eq!(versions("011a lake.jpg", &folder), None);
        assert_eq!(versions("01 notes.jpg", &folder), None);
    }

    /// A number then a word isn't a set.
    #[test]
    fn a_set_has_one_letter_after_its_number() {
        for name in ["2nd lake", "10 lake", "lake 01a", "a", "2e1", "3f8a", ""] {
            assert_eq!(Rule::Number.shared(name), None, "{name}");
        }
        for name in ["2a", "2b lake", "2C_lake", "2d-lake"] {
            assert_eq!(Rule::Number.shared(name), Some("2"), "{name}");
        }
    }

    /// A resolution or a scale is a number and a letter too, but the same
    /// letter: what follows says which files belong together.
    #[test]
    fn a_resolution_is_not_a_set() {
        let folder = [
            "1080p_lake.png",
            "1080p_bridge.png",
            "4K_lake.png",
            "4K_bridge.png",
            "4K tower.png",
            "4k town.png",
        ];
        let (rule, found) = versions("4K_lake.png", &folder).unwrap();
        assert_eq!(rule, Rule::Ending);
        assert_eq!(names(&found), ["4K_lake.png", "1080p_lake.png"]);
        assert_eq!(versions("4K tower.png", &folder), None);
        // One variant in two formats is a set only beside another.
        let copies = ["01a lake.jxr", "01a lake.png", "01b lake.png"];
        assert_eq!(versions(copies[0], &copies).unwrap().0, Rule::Number);
        assert_eq!(versions(copies[0], &copies[..2]).unwrap().0, Rule::Name);
    }

    #[test]
    fn a_shot_in_two_formats_keeps_the_folders_order() {
        let folder = ["shot 2.jxr", "shot 1.png", "shot 1.jxr", "shot 1b.png"];
        let (rule, found) = versions("shot 1.jxr", &folder).unwrap();
        assert_eq!(rule, Rule::Name);
        assert_eq!(names(&found), ["shot 1.png", "shot 1.jxr"]);
        assert_eq!(captions(&found), ["PNG", "JPEG XR"]);
        assert_eq!(versions("shot 2.jxr", &folder), None);
    }

    #[test]
    fn renders_of_a_view_go_newest_first() {
        let folder = [
            "run4_lake.png",
            "run4_bridge.png",
            "run10_lake.png",
            "run5_lake.png",
            "run5_bridge.png",
            "run5_lens test.png",
            "lake.png",
            "run6_.png",
        ];
        let (rule, found) = versions("run4_lake.png", &folder).unwrap();
        assert_eq!(rule, Rule::Ending);
        assert_eq!(captions(&found), ["run5", "run10", "run4"]);
        for name in ["run5_lens test.png", "lake.png", "run6_.png"] {
            assert_eq!(versions(name, &folder), None, "{name}");
        }
    }

    /// Every capture of Steam's ends in the same number, which says nothing
    /// about what it shows. A run's view may go by one.
    #[test]
    fn a_captures_number_is_not_what_it_shows() {
        let folder = [
            "20261218201742_1.jpg",
            "20261219093005_1.jpg",
            "Game 2026-12-20 10-11-12_1.png",
            "Game 2026-12-20 10-11-12_original.png",
            "Game 2026-12-21 13-14-15_original.png",
            "run4_1.png",
            "run5_1.png",
            "20261218-201742_lake.png",
            "20261219-093005_lake.png",
        ];
        for name in &folder[..5] {
            assert_eq!(versions(name, &folder), None, "{name}");
        }
        let (_, found) = versions("20261218-201742_lake.png", &folder).unwrap();
        assert_eq!(found.len(), 2, "runs named by their time");
        let (rule, found) = versions("run4_1.png", &folder).unwrap();
        assert_eq!(rule, Rule::Ending);
        assert_eq!(names(&found), ["run5_1.png", "run4_1.png"]);
    }

    /// Files copied in one go have one time, and those that can't be read
    /// none: the later name is taken as the newer.
    #[test]
    fn versions_written_at_once_go_by_name() {
        let files = paths(&["run9_lake.png", "run10_lake.png", "run2_lake.png"]);
        let versions = Versions::find(&files, 0, None, |_| 0).unwrap();
        assert_eq!(versions.captions, ["run10", "run9", "run2"]);
        assert_eq!(versions.at, 1);
    }

    /// The number counts before the format, and the format before the text
    /// after `_`.
    #[test]
    fn the_first_rule_that_finds_another_counts() {
        let folder = ["01a_lake.jxr", "01a_lake.png", "01b_lake.png"];
        let (rule, found) = versions("01a_lake.png", &folder).unwrap();
        assert_eq!(rule, Rule::Number);
        assert_eq!(
            captions(&found),
            ["a_lake · JPEG XR", "a_lake · PNG", "b_lake"],
            "one version in two formats says which"
        );
        let folder = ["run1_lake.jxr", "run1_lake.png", "run2_lake.png"];
        let (rule, found) = versions("run1_lake.png", &folder).unwrap();
        assert_eq!(rule, Rule::Name);
        assert_eq!(names(&found), ["run1_lake.jxr", "run1_lake.png"]);
        let (rule, found) = versions("run2_lake.png", &folder).unwrap();
        assert_eq!(rule, Rule::Ending);
        assert_eq!(captions(&found), ["run2", "run1 · PNG", "run1 · JPEG XR"]);
    }

    /// Only versions that go by time are asked for it.
    #[test]
    fn times_are_read_only_where_they_count() {
        let files = paths(&["01a.png", "01b.png", "shot.jxr", "shot.png"]);
        for index in 0..files.len() {
            let asked = |path: &Path| panic!("{} was asked for its time", path.display());
            assert!(Versions::find(&files, index, None, asked).is_some());
        }
    }

    #[test]
    fn stepping_stops_at_the_ends() {
        let files = paths(&["01a.png", "02a.png", "01b.png", "01c.png"]);
        let versions = Versions::find(&files, 2, None, |_| 0).unwrap();
        assert_eq!(versions.files, [0, 2, 3]);
        assert_eq!(
            [-5, -1, 0, 1, 5].map(|by| versions.step(by)),
            [0, 0, 2, 3, 3]
        );
    }

    #[test]
    fn the_line_says_what_matched_and_how() {
        for (names, label, how) in [
            (["01a.png", "01b.png"], "01", "names that start with “01”"),
            (
                ["shot.jxr", "shot.png"],
                "Same name",
                "the same name in another format",
            ),
            (
                ["run4_lake.png", "run5_lake.png"],
                "lake",
                "names that end in “_lake”",
            ),
        ] {
            let versions = Versions::find(&paths(&names), 0, None, |_| 0).unwrap();
            assert_eq!(versions.label(), label);
            assert_eq!(versions.how(), how);
        }
    }

    /// A caption in the folder: the name, or a capture's time.
    #[test]
    fn captures_are_captioned_by_their_time() {
        for (name, caption) in [
            ("run31_lake.png", "run31_lake"),
            (
                "Cyberpunk 2077 Screenshot 2026.12.18 - 20.17.42.07.jxr",
                "20.17.42",
            ),
            (
                "Cyberpunk 2077 Screenshot 2026.12.18 - 20.17.42.07 enhanced.jxr",
                "20.17.42 enhanced",
            ),
            // The Game Bar, the Snipping Tool, Spectacle and Steam.
            ("Alan Wake 2 2026-12-18 20-17-42.png", "20-17-42"),
            ("Screenshot 2026-12-18 201742.png", "201742"),
            ("Screenshot_20261218_201742.png", "201742"),
            ("20261218201742_1.jpg", "201742_1"),
            // A date alone, and numbers that aren't one.
            ("Trip 2026-12-18.jpg", "Trip 2026-12-18"),
            ("Trip 2026-12-18 lake 2.jpg", "Trip 2026-12-18 lake 2"),
            ("1318273645546372819.jpg", "1318273645546372819"),
            (
                "żółw 2026.12.18 - 20.17.4ż.png",
                "żółw 2026.12.18 - 20.17.4ż",
            ),
        ] {
            assert_eq!(caption_in_folder(&[name.into()], 0), caption, "{name}");
        }
    }

    /// In the folder a shot in two formats has its formats too, as their
    /// captions would be the same.
    #[test]
    fn a_shot_beside_its_copy_says_its_format() {
        let files = paths(&[
            "Game 2026.12.18 - 20.17.42.07.avif",
            "Game 2026.12.18 - 20.17.42.07.jxr",
            "Game 2026.12.18 - 20.17.42.55.jxr",
            "lake.png",
        ]);
        let captions: Vec<String> = (0..files.len())
            .map(|index| caption_in_folder(&files, index))
            .collect();
        assert_eq!(
            captions,
            ["20.17.42 · AVIF", "20.17.42 · JPEG XR", "20.17.42", "lake"]
        );
    }
}
