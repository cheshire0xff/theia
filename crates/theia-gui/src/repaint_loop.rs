//! A warning when egui asks for frame after frame while nothing happens.
//!
//! A layout that changes what it lays out never settles. A grid that only
//! just overflows shows the scroll bar, fits beside it, hides it and
//! overflows again, so it swaps between two layouts every frame, too fast
//! for a screenshot to catch. While nothing else asks for frames, every one
//! comes from egui asking for the next straight away. Once that has gone on
//! for [`LONGEST`], the warning names the code that kept asking.
//!
//! Spinners ask for every frame while something loads, so frames only they
//! asked for are waiting, not a loop.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// How long egui may ask for one frame after another with nothing else
/// asking. Its animations finish well within this.
const LONGEST: Duration = Duration::from_secs(2);

/// What [`crate::app`] calls a frame egui asked for straight away.
pub const EGUI_NOW: &str = "egui";
/// And a frame egui asked for after a delay, such as the text cursor's
/// blink. It neither starts a loop nor ends one.
pub const EGUI_LATER: &str = "egui later";

#[derive(Default)]
pub struct RepaintLoop {
    /// Since the frame before this run's first: when the frames began.
    since: Option<Instant>,
    frames: u32,
    /// egui's requests in this run, by where they were made.
    causes: BTreeMap<String, u32>,
    warned: bool,
    /// Whether egui asked for this frame straight away.
    egui_now: bool,
    /// Whether anything other than egui asked for this frame: input, a
    /// decoded image, a resize.
    outside: bool,
}

impl RepaintLoop {
    /// Something asked for a frame.
    pub fn asked(&mut self, why: &'static str) {
        match why {
            EGUI_NOW => self.egui_now = true,
            EGUI_LATER => {}
            _ => self.outside = true,
        }
    }

    /// A frame was drawn at `now`, egui saying `causes` asked for it.
    /// Returns a warning the first time a run of frames egui asked for
    /// straight away has lasted too long.
    pub fn frame(&mut self, now: Instant, causes: &[egui::RepaintCause]) -> Option<String> {
        let waiting = causes
            .iter()
            .all(|cause| file_name(cause.file) == "spinner.rs");
        let looping = self.egui_now && !self.outside && !waiting;
        self.egui_now = false;
        self.outside = false;
        if !looping {
            *self = Self {
                since: Some(now),
                ..Self::default()
            };
            return None;
        }
        let since = *self.since.get_or_insert(now);
        self.frames += 1;
        for cause in causes {
            let key = format!("{}:{} {}", file_name(cause.file), cause.line, cause.reason)
                .trim_end()
                .to_owned();
            *self.causes.entry(key).or_default() += 1;
        }
        let lasted = now - since;
        if self.warned || lasted < LONGEST {
            return None;
        }
        self.warned = true;
        let mut causes: Vec<_> = self.causes.iter().collect();
        causes.sort_by(|a, b| b.1.cmp(a.1));
        let causes: Vec<String> = causes
            .iter()
            .map(|(cause, count)| format!("{cause} ({count})"))
            .collect();
        Some(format!(
            "egui asked for {} frames in {:.1} s with nothing happening, so something \
             it lays out may not settle; asked by {}",
            self.frames,
            lasted.as_secs_f64(),
            causes.join(", ")
        ))
    }
}

/// A source file's name, not its whole path.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cause(file: &'static str, line: u32) -> egui::RepaintCause {
        egui::RepaintCause {
            file,
            line,
            reason: "".into(),
        }
    }

    /// Draw frames 7 ms apart for `seconds`, each asked for by `asked`
    /// with egui's `causes`; returns the warnings.
    fn run(
        watch: &mut RepaintLoop,
        start: Instant,
        seconds: f32,
        asked: &[&'static str],
        causes: &[egui::RepaintCause],
    ) -> Vec<String> {
        let mut warnings = Vec::new();
        let mut at = Duration::ZERO;
        while at <= Duration::from_secs_f32(seconds) {
            for why in asked {
                watch.asked(why);
            }
            warnings.extend(watch.frame(start + at, causes));
            at += Duration::from_millis(7);
        }
        warnings
    }

    #[test]
    fn frames_egui_keeps_asking_for_are_warned_of_once() {
        let mut watch = RepaintLoop::default();
        let start = Instant::now();
        let bar = [cause("C:\\egui\\src\\containers\\scroll_area.rs", 1524)];
        let warnings = run(&mut watch, start, 5.0, &[EGUI_NOW], &bar);
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].contains("scroll_area.rs:1524"),
            "{}",
            warnings[0]
        );
    }

    #[test]
    fn the_text_cursor_blinking_does_not_end_a_loop() {
        let mut watch = RepaintLoop::default();
        let start = Instant::now();
        let bar = [cause("scroll_area.rs", 1524)];
        let warnings = run(&mut watch, start, 3.0, &[EGUI_NOW, EGUI_LATER], &bar);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn input_animations_and_spinners_are_not_loops() {
        let mut watch = RepaintLoop::default();
        let start = Instant::now();
        let bar = [cause("scroll_area.rs", 1524)];
        // Frames for input, however many, are no loop.
        assert!(run(&mut watch, start, 5.0, &["CursorMoved", EGUI_NOW], &bar).is_empty());
        // Nor is a spinner going while a folder is read.
        let spinner = [cause("spinner.rs", 40)];
        assert!(run(&mut watch, start, 5.0, &[EGUI_NOW], &spinner).is_empty());
        // An animation stops before it's a loop, and the next starts over.
        let fade = [cause("animation_manager.rs", 80)];
        for second in 0..5 {
            let at = start + Duration::from_secs(second);
            assert!(run(&mut watch, at, 0.5, &[EGUI_NOW], &fade).is_empty());
            watch.asked("KeyboardInput");
            assert!(watch.frame(at + Duration::from_millis(600), &[]).is_none());
        }
    }
}
