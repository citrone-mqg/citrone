//! What the counter is drawn from ([`Snapshot`]), and the look its three stages share.

use hle_core::palette::{self, Rgb};

use super::super::panels;
use super::canvas::{self, Canvas, Ink};
use super::judge::{Level, Limit, Warning};

/// The card's memory, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Memory {
    pub(super) used: u64,
    pub(super) budget: u64,
    /// What the layer aims to stay under (`crate::cardmem`).
    pub(super) target: u64,
    /// The PC's memory the card uses.
    pub(super) shared: u64,
    /// What is in use, by [`super::judge::kind`].
    pub(super) kinds: [u64; 3],
    pub(super) level: Level,
}

/// The figures of the moment.
#[derive(Clone, Debug, Default)]
pub(super) struct Snapshot {
    /// The output's height.
    pub(super) height: u32,
    /// The title's own frames a second over the last second (none yet: too few frames).
    pub(super) fps: Option<f32>,
    pub(super) speed: Level,
    /// The frames a second the screen is given with the generated ones, and whether that is reckoned
    /// and not counted.
    pub(super) shown: Option<(f32, bool)>,
    /// Of the last minute of play: the mean time of the slowest hundredth and of the slowest
    /// thousandth of the frames, and the longest one, ms.
    pub(super) lows: Option<[f32; 3]>,
    /// The last frames' times, ms, oldest first.
    pub(super) times: Vec<f32>,
    /// How busy the card and the processor are, percent, and the megabytes a frame copies.
    pub(super) card: Option<f32>,
    pub(super) processor: Option<f32>,
    pub(super) copied: Option<f32>,
    pub(super) memory: Option<Memory>,
    /// The process's own committed memory.
    pub(super) commit: u64,
    pub(super) chain: Option<String>,
    /// What is on: the upscaler, generated frames, HDR, ray tracing.
    pub(super) labels: Vec<String>,
    /// Pipelines ready, being made now and queued behind them.
    pub(super) pipelines: [u64; 3],
    pub(super) limit: Option<Limit>,
    pub(super) warnings: Vec<Warning>,
    /// The card's name, and its driver's version with ours.
    pub(super) maker: Option<(String, String)>,
}

/// The reference's height: layouts are drawn for a screen of this many pixels and scaled to the
/// screen's own.
const REF_H: f32 = 941.0;

/// Pixels a unit on a screen `height` high.
pub(super) fn scale(height: u32) -> f32 {
    (height as f32 / REF_H).max(0.5) * panels::scale()
}

/// The accent's strip at the left of every stage, and where what is written starts.
const STRIP: f32 = 3.0;
pub(super) const LEFT: f32 = 18.0;
pub(super) const PAD: f32 = 13.0;
/// How round the card's corners are.
const RADIUS: f32 = 9.0;

/// A card `w` x `h` units on which a stage is drawn: the ground chosen in the menu at its strength,
/// round, and the accent's strip beside the first line, whose middle is at `mid`.
pub(super) fn card(w: f32, h: f32, k: f32, mid: f32, tall: f32) -> Canvas {
    let mut c = Canvas::new(w, h, k);
    let solid = panels::opacity();
    c.card(RADIUS, panels::background(), solid);
    c.halo = (1.0 - solid * 0.8).clamp(0.0, 1.0);
    c.round((LEFT - STRIP) / 2.0 - 1.0, mid - tall / 2.0, STRIP, tall, STRIP / 2.0, palette::ACCENT, 1.0);
    c
}

/// A figure and the room it always takes, at least that of `room`: it ends at the same place with
/// two digits or three, and moves nothing.
pub(super) struct Field {
    pub(super) text: String,
    pub(super) room: &'static str,
    pub(super) ink: Ink,
}

impl Field {
    pub(super) fn width(&self, k: f32) -> f32 {
        canvas::width(k, self.ink, &self.text).max(canvas::width(k, self.ink, self.room))
    }

    /// Drawn from `x`; returns the room it took.
    pub(super) fn draw(&self, c: &mut Canvas, x: f32, mid: f32) -> f32 {
        let room = self.width(c.k);
        c.text_to(x + room, mid, self.ink, &self.text);
        room
    }
}

/// A frame rate as written, or its place while there is none.
pub(super) fn rate(fps: Option<f32>) -> String {
    fps.map_or_else(|| "--".to_owned(), |fps| format!("{fps:.0}"))
}

/// A frame time: a decimal under 100 ms.
pub(super) fn time(ms: f32) -> String {
    if ms < 99.95 { format!("{ms:.1}") } else { format!("{ms:.0}") }
}

/// The rate shown with the generated frames, marked where it is reckoned.
pub(super) fn shown((fps, reckoned): (f32, bool)) -> String {
    format!("{}{fps:.0}", if reckoned { "~" } else { "" })
}

pub(super) fn gb(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1u32 << 30)
}

/// A warning's mark: a dot in the colour of what is to be looked at.
pub(super) fn mark(c: &mut Canvas, x: f32, mid: f32, across: f32, colour: Rgb) {
    c.round(x, mid - across / 2.0, across, across, across / 2.0, colour, 1.0);
}
