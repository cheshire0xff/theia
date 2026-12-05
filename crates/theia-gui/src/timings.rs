//! `--timings`: once a second while anything happens, how many events the
//! window had and how long they and the frames took, to find what holds the
//! window up. Moves of the window are counted on their own: the gaps
//! between them and the steps they make show whether the app kept up with
//! the pointer. Frames are counted by what asked for them, egui's own
//! requests by where in the code they came from. An event or frame that is
//! slow by itself is logged at once.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use tracing::info;
use winit::dpi::PhysicalPosition;
use winit::event::WindowEvent;

use crate::gpu::FrameTimes;

/// An event handled slower than this is logged by itself.
const SLOW_EVENT: Duration = Duration::from_millis(4);
/// A frame slower than this is logged by itself.
const SLOW_FRAME: Duration = Duration::from_millis(20);
/// The upper ends of the buckets the gaps between moves are counted in, in
/// milliseconds; the last bucket is everything longer.
const GAP_BUCKETS: [u64; 5] = [2, 5, 10, 20, 50];

/// Where a frame's time went.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameParts {
    /// Building the UI, and acting on it.
    pub ui: Duration,
    /// Turning the UI into triangles.
    pub tessellate: Duration,
    pub gpu: FrameTimes,
    pub total: Duration,
}

#[derive(Default)]
pub struct Timings {
    /// When the second being counted began.
    since: Option<Instant>,
    moves: u32,
    last_move: Option<(Instant, PhysicalPosition<i32>)>,
    gaps: [u32; GAP_BUCKETS.len() + 1],
    longest_gap: Duration,
    biggest_step: i32,
    events: u32,
    handling: Duration,
    longest_event: Option<(Duration, &'static str)>,
    frames: u32,
    drawing: Duration,
    longest_frame: Option<FrameParts>,
    /// What asked for the next frame since the last.
    asked: Vec<&'static str>,
    /// Frames by what asked for them.
    reasons: BTreeMap<String, u32>,
    /// egui's requests, by where they were made.
    egui_causes: BTreeMap<String, u32>,
}

impl Timings {
    /// An event, `kind`, took `took` to handle.
    pub fn event(&mut self, kind: &'static str, took: Duration) {
        self.begin();
        self.events += 1;
        self.handling += took;
        if self.longest_event.is_none_or(|(longest, _)| took > longest) {
            self.longest_event = Some((took, kind));
        }
        if took > SLOW_EVENT {
            info!("timings: slow event {kind}: {}", ms(took));
        }
    }

    /// The window moved to `to`.
    pub fn moved(&mut self, to: PhysicalPosition<i32>) {
        self.begin();
        let now = Instant::now();
        self.moves += 1;
        if let Some((at, from)) = self.last_move {
            let gap = now - at;
            // A pause of a second is the pointer resting, not a gap.
            if gap < Duration::from_secs(1) {
                let bucket = GAP_BUCKETS
                    .iter()
                    .position(|&end| gap < Duration::from_millis(end))
                    .unwrap_or(GAP_BUCKETS.len());
                self.gaps[bucket] += 1;
                self.longest_gap = self.longest_gap.max(gap);
            }
            let step = (to.x - from.x).abs().max((to.y - from.y).abs());
            self.biggest_step = self.biggest_step.max(step);
        }
        self.last_move = Some((now, to));
    }

    /// Something asked for a frame.
    pub fn asked(&mut self, why: &'static str) {
        if !self.asked.contains(&why) {
            self.asked.push(why);
        }
    }

    /// What egui says asked for the frame being drawn.
    pub fn egui_causes(&mut self, causes: &[egui::RepaintCause]) {
        for cause in causes {
            // The file's name, not its whole path.
            let file = cause.file.rsplit(['/', '\\']).next().unwrap_or(cause.file);
            let key = format!("{file}:{} {}", cause.line, cause.reason)
                .trim_end()
                .to_owned();
            *self.egui_causes.entry(key).or_default() += 1;
        }
    }

    /// A frame was drawn.
    pub fn frame(&mut self, parts: FrameParts) {
        self.begin();
        self.frames += 1;
        // A frame nothing here asked for: the system's.
        let reason = if self.asked.is_empty() {
            "system".to_owned()
        } else {
            self.asked.join("+")
        };
        self.asked.clear();
        *self.reasons.entry(reason).or_default() += 1;
        self.drawing += parts.total;
        if self
            .longest_frame
            .is_none_or(|longest| parts.total > longest.total)
        {
            self.longest_frame = Some(parts);
        }
        if parts.total > SLOW_FRAME {
            info!("timings: slow frame {}", describe(&parts));
        }
    }

    /// Log the second counted, once it has passed.
    pub fn report_when_due(&mut self) {
        let Some(since) = self.since else {
            return;
        };
        let elapsed = since.elapsed();
        if elapsed < Duration::from_secs(1) {
            return;
        }
        let mut line = format!("timings over {}:", ms(elapsed));
        if self.moves > 0 {
            let buckets: Vec<String> = self
                .gaps
                .iter()
                .enumerate()
                .map(|(index, count)| match GAP_BUCKETS.get(index) {
                    Some(end) => format!("<{end}ms {count}"),
                    None => format!(">={}ms {count}", GAP_BUCKETS[GAP_BUCKETS.len() - 1]),
                })
                .collect();
            line += &format!(
                " {} moves (gaps {}; longest {}; biggest step {} px);",
                self.moves,
                buckets.join(", "),
                ms(self.longest_gap),
                self.biggest_step
            );
        }
        line += &format!(" {} events, {} handling", self.events, ms(self.handling));
        if let Some((took, kind)) = self.longest_event {
            line += &format!(" (longest {kind} {})", ms(took));
        }
        line += &format!("; {} frames, {} drawing", self.frames, ms(self.drawing));
        if let Some(parts) = self.longest_frame {
            line += &format!(" (longest {})", describe(&parts));
        }
        if !self.reasons.is_empty() {
            line += &format!("; asked by {}", counts(&self.reasons));
        }
        if !self.egui_causes.is_empty() {
            line += &format!("; egui's: {}", counts(&self.egui_causes));
        }
        info!("{line}");
        let last_move = self.last_move;
        let asked = std::mem::take(&mut self.asked);
        *self = Self {
            last_move,
            asked,
            ..Self::default()
        };
    }

    fn begin(&mut self) {
        self.since.get_or_insert_with(Instant::now);
    }
}

/// A short name for a window event.
pub fn kind(event: &WindowEvent) -> &'static str {
    match event {
        WindowEvent::Moved(_) => "Moved",
        WindowEvent::Resized(_) => "Resized",
        WindowEvent::CursorMoved { .. } => "CursorMoved",
        WindowEvent::CursorEntered { .. } => "CursorEntered",
        WindowEvent::CursorLeft { .. } => "CursorLeft",
        WindowEvent::MouseInput { .. } => "MouseInput",
        WindowEvent::MouseWheel { .. } => "MouseWheel",
        WindowEvent::KeyboardInput { .. } => "KeyboardInput",
        WindowEvent::ModifiersChanged(_) => "ModifiersChanged",
        WindowEvent::Focused(_) => "Focused",
        WindowEvent::Occluded(_) => "Occluded",
        WindowEvent::ScaleFactorChanged { .. } => "ScaleFactorChanged",
        WindowEvent::RedrawRequested => "RedrawRequested",
        _ => "other",
    }
}

fn describe(parts: &FrameParts) -> String {
    format!(
        "{}: ui {}, tessellate {}, acquire {}, draw {}, present {}",
        ms(parts.total),
        ms(parts.ui),
        ms(parts.tessellate),
        ms(parts.gpu.acquire),
        ms(parts.gpu.draw),
        ms(parts.gpu.present)
    )
}

/// Counts, the most first: "egui 239, CursorMoved 2".
fn counts(counts: &BTreeMap<String, u32>) -> String {
    let mut sorted: Vec<_> = counts.iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(a.1));
    sorted
        .iter()
        .map(|(what, count)| format!("{what} {count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn ms(duration: Duration) -> String {
    format!("{:.1} ms", duration.as_secs_f64() * 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_is_reported_and_starts_over() {
        let mut timings = Timings::default();
        timings.moved(PhysicalPosition::new(0, 0));
        timings.moved(PhysicalPosition::new(3, -7));
        timings.event("Moved", Duration::from_micros(50));
        assert_eq!(timings.moves, 2);
        assert_eq!(timings.biggest_step, 7);
        assert_eq!(timings.gaps.iter().sum::<u32>(), 1);
        // Not yet a second: kept.
        timings.report_when_due();
        assert_eq!(timings.events, 1);
        timings.since = Some(Instant::now() - Duration::from_secs(2));
        timings.report_when_due();
        assert_eq!(timings.events, 0);
        assert!(timings.since.is_none());
        // The last move stays, so the next gap is measured from it.
        assert!(timings.last_move.is_some());
    }

    #[test]
    fn frames_are_counted_by_what_asked() {
        let mut timings = Timings::default();
        timings.asked("egui");
        timings.asked("egui");
        timings.frame(FrameParts::default());
        timings.frame(FrameParts::default());
        timings.asked("CursorMoved");
        timings.asked("egui");
        timings.frame(FrameParts::default());
        assert_eq!(timings.reasons["egui"], 1);
        assert_eq!(timings.reasons["system"], 1);
        assert_eq!(timings.reasons["CursorMoved+egui"], 1);
        assert_eq!(
            counts(&timings.reasons),
            "CursorMoved+egui 1, egui 1, system 1"
        );
    }
}
