//! Difference in the compare view (FR-6.4): which of a comparison's images
//! can be measured against its original, and their maps, each worked out on
//! a thread of its own so the window never waits.
//! docs/design/README.md, Difference in Compare, describes it.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use theia_codecs::{DecodedImage, Difference, DifferenceMap, Pair, THUMBNAIL_MAX};
use theia_core::color::Luminance;
use theia_render_wgpu::gfx::difference_map::GfxMap;
use tracing::{debug, warn};

use crate::compare::Comparison;
use crate::loader::panic_message;
use crate::views::Current;

/// A copy and its original, and how they lie on each other: all that a map
/// depends on. Equal ones have the same map.
#[derive(Clone)]
pub struct Couple {
    copy: Arc<DecodedImage>,
    original: Arc<DecodedImage>,
    /// As in [`Pair::shift`].
    shift: [i32; 2],
    sdr_white_nits: f32,
}

impl Couple {
    pub fn pair(&self) -> Pair<'_> {
        Pair {
            copy: &self.copy,
            original: &self.original,
            shift: self.shift,
            sdr_white_nits: self.sdr_white_nits,
        }
    }

    /// Whether these are the same two images, however they lie on each
    /// other and at whichever SDR white.
    fn same_images(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.copy, &other.copy) && Arc::ptr_eq(&self.original, &other.original)
    }

    /// Whether SDR white changes the light in either image, as it does in
    /// SDR files and in Ultra HDR.
    fn follows_sdr_white(&self) -> bool {
        [&self.copy, &self.original]
            .iter()
            .any(|image| image.color.luminance() == Luminance::Relative)
    }
}

impl PartialEq for Couple {
    fn eq(&self, other: &Self) -> bool {
        self.same_images(other)
            && self.shift == other.shift
            && (self.sdr_white_nits == other.sdr_white_nits || !self.follows_sdr_white())
    }
}

impl fmt::Debug for Couple {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Couple")
            .field("copy", &self.copy.path)
            .field("original", &self.original.path)
            .field("shift", &self.shift)
            .field("sdr_white_nits", &self.sdr_white_nits)
            .finish()
    }
}

/// What Difference makes of one of a comparison's images.
#[derive(Clone, Debug, PartialEq)]
pub enum Standing {
    /// The others are measured against it.
    Original,
    /// It can be measured.
    Copy(Couple),
    /// It or the original is still being read.
    Loading,
    /// This image, itself or the original, can't be read.
    Unreadable(usize),
    /// Its size and the original's differ.
    OtherSize([u32; 2], [u32; 2]),
    /// Its scale from its options and the original's differ.
    OtherScale(f32, f32),
}

/// What Difference makes of the image at `index`. `current` gives an image
/// as far as it has arrived.
pub fn standing<'a>(
    comparison: &Comparison,
    index: usize,
    sdr_white_nits: f32,
    current: impl Fn(usize) -> Current<'a>,
) -> Standing {
    let (original_index, _) = comparison.original();
    if index == original_index {
        return Standing::Original;
    }
    let (copy, original) = match (current(index), current(original_index)) {
        (Current::Failed(_), _) => return Standing::Unreadable(index),
        (_, Current::Failed(_)) => return Standing::Unreadable(original_index),
        (Current::Ready(copy), Current::Ready(original)) => (&copy.image, &original.image),
        _ => return Standing::Loading,
    };
    let sizes = [copy, original].map(|image| [image.width, image.height]);
    if sizes[0] != sizes[1] {
        return Standing::OtherSize(sizes[0], sizes[1]);
    }
    let [copy_at, original_at] =
        [index, original_index].map(|index| comparison.images[index].alignment);
    if copy_at.scale != original_at.scale {
        return Standing::OtherScale(copy_at.scale, original_at.scale);
    }
    Standing::Copy(Couple {
        copy: Arc::clone(copy),
        original: Arc::clone(original),
        shift: [0, 1].map(|axis| (copy_at.offset[axis] - original_at.offset[axis]).round() as i32),
        sdr_white_nits,
    })
}

/// The maps a comparison needs: those of the images on screen, and those
/// of the others, which the strip shows, first of the one the details show.
/// None before Difference was on. They stay while it is off again, so
/// switching is instant.
pub fn wanted<'a>(
    comparison: &Comparison,
    sdr_white_nits: f32,
    current: impl Fn(usize) -> Current<'a>,
) -> [Vec<Couple>; 2] {
    let mut wanted = [Vec::new(), Vec::new()];
    if !comparison.difference_seen {
        return wanted;
    }
    let on_screen = comparison
        .flipped()
        .into_iter()
        .chain(comparison.on_screen());
    let all = [comparison.picked]
        .into_iter()
        .chain(0..comparison.images.len());
    for (part, index) in on_screen
        .map(|index| (0, index))
        .chain(all.map(|index| (1, index)))
    {
        if let Standing::Copy(couple) = standing(comparison, index, sdr_white_nits, &current)
            && !wanted.iter().flatten().any(|other| *other == couple)
        {
            wanted[part].push(couple);
        }
    }
    wanted
}

/// A couple that has been measured.
pub struct Measured {
    of: Couple,
    /// What its map adds up to, or why it couldn't be measured.
    pub difference: Result<Difference, String>,
    /// The map, ready to draw, and as small as a thumbnail for the strip's
    /// preview. The views' tests have neither.
    pub map: Option<GfxMap>,
    pub small: Option<GfxMap>,
}

/// The maps worked out so far, the oldest first.
#[derive(Default)]
pub struct Maps(Vec<Measured>);

/// What measuring a couple gives, with its map and the small one, or why it
/// failed.
type Worked = Result<(Difference, DifferenceMap, DifferenceMap), String>;

impl Maps {
    /// What measuring a couple gave, once it is done. While an image is
    /// moved by hand, or SDR white changes, the couple's last one stays
    /// until the next is ready: otherwise the picture would flash between
    /// the two.
    pub fn of(&self, couple: &Couple) -> Option<&Measured> {
        self.place(couple).map(|place| &self.0[place])
    }

    /// Whether a couple has been measured just as it is.
    pub fn has(&self, couple: &Couple) -> bool {
        self.0.iter().any(|measured| measured.of == *couple)
    }

    /// Where what [`Self::of`] gives is.
    fn place(&self, couple: &Couple) -> Option<usize> {
        let exact = self.0.iter().position(|measured| measured.of == *couple);
        let same_images = |measured: &Measured| measured.of.same_images(couple);
        exact.or_else(|| self.0.iter().rposition(same_images))
    }

    /// Let go of all that [`Self::of`] doesn't give for one of `wanted`.
    fn keep<'a>(&mut self, wanted: impl Iterator<Item = &'a Couple>) {
        let kept: Vec<_> = wanted.map(|couple| self.place(couple)).collect();
        let mut places = 0..;
        self.0.retain(|_| kept.contains(&places.next()));
    }

    /// Add a couple's, with its maps as `upload` puts them on the GPU.
    pub fn add(
        &mut self,
        of: Couple,
        worked: Worked,
        upload: impl Fn(&DifferenceMap) -> Option<GfxMap>,
    ) {
        let (difference, map, small) = match worked {
            Ok((difference, map, small)) => (Ok(difference), upload(&map), upload(&small)),
            Err(error) => (Err(error), None, None),
        };
        self.0.push(Measured {
            of,
            difference,
            map,
            small,
        });
    }
}

/// Works out the maps, one at a time: each keeps every core busy, and
/// while an image is being moved by hand most are out of date once they are
/// done.
pub struct Mapper {
    pub maps: Maps,
    /// The couple being measured.
    busy: Option<Couple>,
    sender: Sender<Worked>,
    results: Receiver<Worked>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Mapper {
    /// `wake` is called when a map is done, for [`Self::receive`].
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (sender, results) = channel();
        Self {
            maps: Maps::default(),
            busy: None,
            sender,
            results,
            wake: Arc::new(wake),
        }
    }

    /// Let go of maps that no one of `wanted` needs, and start on a missing
    /// one, unless another is being worked out. Those on screen go before
    /// the others. Among them it is the first that has none, or else the one
    /// whose last map is the oldest, so that images moved together take
    /// turns.
    pub fn want(&mut self, wanted: [Vec<Couple>; 2]) {
        self.maps.keep(wanted.iter().flatten());
        if self.busy.is_some() {
            return;
        }
        let missing = |couples: Vec<Couple>| {
            couples
                .into_iter()
                .filter(|couple| !self.maps.has(couple))
                .min_by_key(|couple| self.maps.place(couple))
        };
        let Some(couple) = wanted.into_iter().find_map(missing) else {
            return;
        };
        let sender = self.sender.clone();
        let wake = Arc::clone(&self.wake);
        let measured = couple.clone();
        let spawned = std::thread::Builder::new()
            .name("theia-difference".to_owned())
            .spawn(move || {
                let worked = work_out(&measured);
                // The images may be let go of now.
                drop(measured);
                if sender.send(worked).is_ok() {
                    wake();
                }
            });
        match spawned {
            Ok(_) => self.busy = Some(couple),
            Err(error) => {
                warn!(%error, "the difference thread did not start");
                self.maps.add(couple, Err(error.to_string()), |_| None);
            }
        }
    }

    /// Take in the map that is done. `upload` puts it on the GPU.
    pub fn receive(&mut self, upload: impl Fn(&DifferenceMap) -> Option<GfxMap>) {
        while let Ok(worked) = self.results.try_recv() {
            if let Some(couple) = self.busy.take() {
                self.maps.add(couple, worked, &upload);
            }
        }
    }
}

/// Measure a couple, turning a panic into an error.
pub fn work_out(couple: &Couple) -> Worked {
    let start = Instant::now();
    let work = || {
        let (difference, map) = couple.pair().measure();
        let small = map.small(THUMBNAIL_MAX);
        (difference, map, small)
    };
    let worked = catch_unwind(AssertUnwindSafe(work)).map_err(|panic| {
        let message = panic_message(panic.as_ref());
        warn!(?couple, %message, "measuring the difference failed");
        message
    });
    debug!(?couple, elapsed = ?start.elapsed(), "difference measured");
    worked
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Duration;

    use theia_codecs::{Samples, SourceFormat, SourceInfo};
    use theia_core::color::{ColorDescription, ColorOrigin, Primaries, Transfer};

    use super::*;
    use crate::loader::LoadedImage;

    const WHITE: f32 = 203.0;

    fn image(size: [u32; 2], transfer: Transfer) -> LoadedImage {
        let pixels = (size[0] * size[1]) as usize;
        LoadedImage {
            image: Arc::new(DecodedImage {
                path: PathBuf::new(),
                width: size[0],
                height: size[1],
                samples: Samples::U8([90, 120, 60, 255].repeat(pixels)),
                color: ColorDescription::new(
                    Primaries::REC2020,
                    transfer,
                    ColorOrigin::FormatDefault,
                ),
                gain_map: None,
                source: SourceInfo::new(SourceFormat::Png, 8),
            }),
            file_bytes: 0,
            decode_time: Duration::ZERO,
        }
    }

    fn comparison(count: usize) -> Comparison {
        let paths = (0..count).map(|index| PathBuf::from(format!("{index}.png")));
        Comparison::new(paths).expect("images")
    }

    /// An image can be measured once both are read and lie pixel on pixel.
    #[test]
    fn an_image_is_measured_where_its_pixels_meet_the_originals() {
        let [a, b, small] = [[8, 6], [8, 6], [4, 6]].map(|size| image(size, Transfer::Pq));
        let mut comparison = comparison(3);
        let mut images = [
            Current::Ready(&a),
            Current::Ready(&b),
            Current::Ready(&small),
        ];
        let at = |comparison: &Comparison, images: &[Current<'_>; 3], index| {
            standing(comparison, index, WHITE, |index| images[index])
        };
        assert_eq!(at(&comparison, &images, 0), Standing::Original);
        assert!(matches!(at(&comparison, &images, 1), Standing::Copy(_)));
        let sizes = Standing::OtherSize([4, 6], [8, 6]);
        assert_eq!(at(&comparison, &images, 2), sizes);

        // Moved by hand, by whole pixels.
        comparison.images[0].alignment.offset = [-1.0, 0.0];
        comparison.images[1].alignment.offset = [1.6, -2.4];
        let Standing::Copy(couple) = at(&comparison, &images, 1) else {
            panic!("a copy");
        };
        assert_eq!(couple.shift, [3, -2]);
        comparison.images[1].alignment.scale = 1.5;
        assert_eq!(at(&comparison, &images, 1), Standing::OtherScale(1.5, 1.0));

        images[1] = Current::Loading;
        assert_eq!(at(&comparison, &images, 1), Standing::Loading);
        images[1] = Current::Failed("cut short");
        assert_eq!(at(&comparison, &images, 1), Standing::Unreadable(1));
        images[0] = Current::Failed("cut short");
        assert_eq!(at(&comparison, &images, 2), Standing::Unreadable(0));
    }

    /// SDR white matters only where an image's light is relative to it.
    #[test]
    fn only_relative_light_follows_sdr_white() {
        let [pq, hlg, linear] = [Transfer::Pq, Transfer::Hlg, Transfer::LinearScrgb]
            .map(|transfer| image([4, 4], transfer).image);
        let couple = |copy: &Arc<DecodedImage>, sdr_white_nits| Couple {
            copy: Arc::clone(copy),
            original: Arc::clone(&pq),
            shift: [0, 0],
            sdr_white_nits,
        };
        assert_eq!(couple(&linear, 80.0), couple(&linear, 203.0));
        assert_ne!(couple(&hlg, 80.0), couple(&hlg, 203.0));
        assert_ne!(couple(&linear, 80.0), couple(&hlg, 80.0));
    }

    /// Nothing is worked out until Difference is on. Then what is on screen
    /// comes first, and it all stays while Difference is off again.
    #[test]
    fn the_images_on_screen_are_measured_first() {
        let images: Vec<LoadedImage> = (0..5).map(|_| image([4, 4], Transfer::Pq)).collect();
        let mut comparison = comparison(5);
        comparison.layout = Some(crate::compare::Layout::Split);
        comparison.choose_side(1, 3);
        comparison.picked = 4;
        let order = |comparison: &Comparison| {
            let wanted = wanted(comparison, WHITE, |index| Current::Ready(&images[index]));
            let place = |couple: &Couple| {
                let same = |loaded: &LoadedImage| Arc::ptr_eq(&loaded.image, &couple.copy);
                images.iter().position(same).expect("one of them")
            };
            wanted.map(|couples| couples.iter().map(place).collect::<Vec<_>>())
        };
        assert_eq!(order(&comparison), [vec![], vec![]]);
        comparison.toggle_difference();
        // The fifth image is left out, but the strip shows it, and here the
        // details do too.
        assert_eq!(order(&comparison), [vec![3], vec![4, 1, 2]]);
        comparison.toggle_difference();
        assert_eq!(order(&comparison), [vec![3], vec![4, 1, 2]]);
        comparison.choose_original(3);
        assert_eq!(order(&comparison), [vec![0], vec![4, 1, 2]]);
        comparison.picked = 0;
        assert_eq!(order(&comparison), [vec![0], vec![1, 2, 4]]);
    }

    /// The mapper wakes the window for each map, one after the other, and
    /// lets go of those no one wants.
    #[test]
    fn maps_come_one_at_a_time() {
        let (sender, woken) = mpsc::channel();
        let mut mapper = Mapper::new(move || {
            sender.send(()).ok();
        });
        let original = image([40, 30], Transfer::Pq).image;
        let [first, second] = [0, 1].map(|_| Couple {
            copy: image([40, 30], Transfer::Pq).image,
            original: Arc::clone(&original),
            shift: [0, 0],
            sdr_white_nits: WHITE,
        });
        let wanted = || [vec![first.clone(), second.clone()], vec![]];
        let share = |mapper: &Mapper, couple: &Couple| {
            let measured = mapper.maps.of(couple)?;
            Some(
                measured
                    .difference
                    .as_ref()
                    .expect("measured")
                    .clear_share(),
            )
        };
        mapper.want(wanted());
        mapper.want(wanted());
        woken.recv_timeout(Duration::from_secs(10)).expect("a map");
        mapper.receive(|_| None);
        assert_eq!(share(&mapper, &first), Some(0.0));
        assert_eq!(share(&mapper, &second), None);

        mapper.want(wanted());
        // Unwanted by the time it arrives: it goes at the next look.
        mapper.want([vec![first.clone()], vec![]]);
        woken.recv_timeout(Duration::from_secs(10)).expect("a map");
        mapper.receive(|_| None);
        mapper.want([vec![first.clone()], vec![]]);
        assert_eq!(share(&mapper, &first), Some(0.0));
        assert_eq!(share(&mapper, &second), None);
        mapper.want(Default::default());
        assert_eq!(share(&mapper, &first), None);
        // The images are free again.
        assert_eq!(Arc::strong_count(&original), 3, "ours and the couples'");
        assert!(woken.try_recv().is_err(), "nothing else was worked out");
    }

    /// While images are moved, each keeps its last map until the next one is
    /// ready, and those on screen take turns. The others wait for them.
    #[test]
    fn a_moved_image_keeps_its_last_map() {
        let (sender, woken) = mpsc::channel();
        let mut mapper = Mapper::new(move || {
            sender.send(()).ok();
        });
        let [original, one, other, off_screen] =
            [0; 4].map(|_| image([40, 30], Transfer::Pq).image);
        let moved = |shift: i32| {
            let [one, other, off_screen] = [&one, &other, &off_screen].map(|copy| Couple {
                copy: Arc::clone(copy),
                original: Arc::clone(&original),
                shift: [shift, 0],
                sdr_white_nits: WHITE,
            });
            [vec![one, other], vec![off_screen]]
        };
        // Which shifts the maps shown for the three are of.
        let shown = |mapper: &Mapper, shift: i32| -> Vec<Option<i32>> {
            let of = |couple: &Couple| mapper.maps.of(couple).map(|measured| measured.of.shift[0]);
            moved(shift).iter().flatten().map(of).collect()
        };
        let next = |mapper: &mut Mapper| {
            woken.recv_timeout(Duration::from_secs(10)).expect("a map");
            mapper.receive(|_| None);
        };
        for _ in 0..3 {
            mapper.want(moved(0));
            next(&mut mapper);
        }
        assert_eq!(shown(&mapper, 0), [Some(0); 3]);

        // Moved on while the first is measured at 1.
        mapper.want(moved(1));
        for shifts in [[0, 0, 0], [1, 0, 0], [1, 2, 0], [2, 2, 0], [2, 2, 2]] {
            mapper.want(moved(2));
            assert_eq!(shown(&mapper, 2), shifts.map(Some));
            if mapper.busy.is_some() {
                next(&mut mapper);
            }
        }
        assert_eq!(mapper.maps.0.len(), 3, "the old ones are gone");
        assert!(mapper.busy.is_none(), "nothing is left to measure");
    }

    /// An image whose samples are cut short fails, and says so once.
    #[test]
    fn a_failure_is_kept() {
        let couple = |samples| {
            let mut copy = image([4, 4], Transfer::Pq).image;
            Arc::get_mut(&mut copy).expect("ours alone").samples = samples;
            Couple {
                copy,
                original: image([4, 4], Transfer::Pq).image,
                shift: [0, 0],
                sdr_white_nits: WHITE,
            }
        };
        assert!(work_out(&couple(Samples::U8(vec![0; 64]))).is_ok());
        let short = couple(Samples::U8(vec![0; 8]));
        let mut maps = Maps::default();
        maps.add(short.clone(), work_out(&short), |_| None);
        assert!(maps.of(&short).expect("measured").difference.is_err());
    }
}
