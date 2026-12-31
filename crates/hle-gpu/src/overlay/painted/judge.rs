//! What the counter says about its figures: colours, what holds the rate back, the warnings, and
//! how a few facts are written. All of it plain functions of what they are given; who calls them
//! ([`super::watch`]) gives them play only ([`crate::playtime`]).

use hle_core::palette::{self, Rgb};

use crate::hostmem::Pool;

/// How a figure is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Level {
    #[default]
    Plain,
    Warn,
    Bad,
}

impl Level {
    /// The colour of a figure at this level.
    pub(super) fn colour(self) -> Rgb {
        match self {
            Level::Plain => palette::TEXT,
            Level::Warn => palette::WARN,
            Level::Bad => palette::BAD,
        }
    }
}

/// The highest cap that is one: past it the title runs free.
const CAPS_BELOW: u32 = 1000;

/// The title's own rate, never the one shown with generated frames: to look at under 30 (29 as
/// written), bad under 20, and back a little above each so that it does not blink. With the title
/// capped at 30 its rate never is above it, and 30 is back.
pub(super) fn speed(was: Level, fps: f32, cap: u32) -> Level {
    let back = if (1..=32).contains(&cap) { 29.7 } else { 32.0 };
    if fps < 19.5 || (was == Level::Bad && fps < 22.0) {
        Level::Bad
    } else if fps < 29.5 || (was != Level::Plain && fps < back) {
        Level::Warn
    } else {
        Level::Plain
    }
}

/// The card's memory: to look at from 85 % of the budget; bad past `target`, which the layer aims
/// to stay under, or when near the budget what the card keeps in the PC's memory grows.
pub(super) fn memory(was: Level, used: u64, budget: u64, target: u64, shared_grows: bool) -> Level {
    let part = |percent: u64| budget / 100 * percent;
    if used > target || (shared_grows && used >= part(85)) || (was == Level::Bad && used > target / 100 * 99) {
        Level::Bad
    } else if used >= part(85) || (was != Level::Plain && used >= part(83)) {
        Level::Warn
    } else {
        Level::Plain
    }
}

/// How much the memory shared with the card must grow over the samples kept to be growing: less is
/// the title's own coming and going.
const GROWS_BY: u64 = 128 << 20;

/// Whether the last of `samples` is well above the least before it.
pub(super) fn grows(samples: impl DoubleEndedIterator<Item = u64>) -> bool {
    let mut samples = samples.rev();
    let last = samples.next().unwrap_or(0);
    samples.min().is_some_and(|least| last >= least + GROWS_BY)
}

/// What holds the title's rate back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Limit {
    /// The frame-rate cap, this many frames a second.
    Cap(u32),
    /// The card's memory is full.
    Memory,
    /// The card has no time left.
    Card,
    /// None of the others: said as likely, not as known.
    Processor,
}

/// What holds back a title running at `fps` under `cap` (0: none known), the card `busy` percent of
/// the time. None where the card's share is not known and neither the cap nor the memory is it.
pub(super) fn limit(fps: f32, cap: u32, memory_full: bool, busy: Option<f32>) -> Option<Limit> {
    if (1..CAPS_BELOW).contains(&cap) && fps >= cap as f32 * 0.97 {
        Some(Limit::Cap(cap))
    } else if memory_full {
        Some(Limit::Memory)
    } else {
        busy.map(|b| if b >= 95.0 { Limit::Card } else { Limit::Processor })
    }
}

impl Limit {
    /// Its name, and what to do about it.
    pub(super) fn said(self) -> (String, &'static str) {
        let text = hle_core::i18n::text;
        match self {
            Limit::Cap(cap) => (hle_core::i18n::format("perf.limit.cap", &[&cap]), text("perf.limit.cap.about")),
            Limit::Memory => (text("perf.limit.memory").to_owned(), text("perf.limit.memory.about")),
            Limit::Card => (text("perf.limit.card").to_owned(), text("perf.limit.card.about")),
            Limit::Processor => (text("perf.limit.processor").to_owned(), text("perf.limit.processor.about")),
        }
    }
}

/// An answer that changes only once the new one has held for [`HOLDS_S`].
#[derive(Debug)]
pub(super) struct Steady<T> {
    said: Option<T>,
    next: Option<T>,
    since: f64,
}

const HOLDS_S: f64 = 3.0;

impl<T: Copy + PartialEq> Steady<T> {
    pub(super) fn new() -> Steady<T> {
        Steady { said: None, next: None, since: 0.0 }
    }

    /// What to say at `now` (seconds), `seen` being what it looks like.
    pub(super) fn tell(&mut self, now: f64, seen: Option<T>) -> Option<T> {
        if seen != self.next {
            (self.next, self.since) = (seen, now);
        } else if now - self.since >= HOLDS_S {
            self.said = seen;
        }
        self.said
    }
}

/// A thing gone wrong that lasts, said in words under the figures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Warning {
    /// The card's memory is past what the layer aims for, and spills into the PC's.
    Memory,
    /// Pipelines are being made while one plays.
    Shaders,
    /// Frames are generated from too few of the title's.
    FewFrames,
}

impl Warning {
    pub(super) fn text(self) -> &'static str {
        hle_core::i18n::text(match self {
            Warning::Memory => "perf.warn.memory",
            Warning::Shaders => "perf.warn.shaders",
            Warning::FewFrames => "perf.warn.few_frames",
        })
    }
}

/// When a warning shows: not before its cause has lasted, then for a while at least, and not again
/// at once after it is gone.
#[derive(Debug)]
pub(super) struct Alarm {
    /// How long the cause must last, seconds.
    lasts: f64,
    since: Option<f64>,
    shown: Option<f64>,
    quiet_until: f64,
}

/// The least a warning shows, and the least between two showings, seconds.
const SHOWS_S: f64 = 4.0;
const QUIET_S: f64 = 30.0;

impl Alarm {
    pub(super) fn after(lasts: f64) -> Alarm {
        Alarm { lasts, since: None, shown: None, quiet_until: 0.0 }
    }

    /// Whether it shows at `now` (seconds): `on` is its cause, `stays` the looser one that keeps
    /// it once shown.
    pub(super) fn tell(&mut self, now: f64, on: bool, stays: bool) -> bool {
        if let Some(at) = self.shown {
            if stays || now - at < SHOWS_S {
                return true;
            }
            *self = Alarm { quiet_until: now + QUIET_S, ..Alarm::after(self.lasts) };
        }
        if !on || now < self.quiet_until {
            self.since = None;
            return false;
        }
        if now - *self.since.get_or_insert(now) >= self.lasts {
            self.shown = Some(now);
        }
        self.shown.is_some()
    }
}

/// Generated frames smear the edges of what moves when the title gives fewer than these a second:
/// the rate that brings the warning, and the one that ends it.
pub(super) const FEW_FRAMES: [f32; 2] = [40.0, 43.0];

/// The graph's height in ms: the least of a few that holds the longest frame, so that it stays
/// where it is from one picture to the next.
pub(super) fn graph_top(longest: f32) -> f32 {
    [40.0, 200.0 / 3.0, 100.0].into_iter().find(|&t| longest <= t).unwrap_or(200.0)
}

/// Over which time a frame is a hitch: half again as long as the middle one of `times`.
pub(super) fn hitch_over(times: &[f32]) -> f32 {
    let mut sorted = times.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted.get(sorted.len() / 2).map_or(f32::MAX, |middle| middle * 1.5)
}

/// The kinds the card's memory is shown by, in the order of [`palette::KINDS`]: textures, ray
/// tracing, and all the rest.
pub(super) fn kind(pool: Pool) -> usize {
    match pool {
        Pool::Streamed | Pool::Textures | Pool::AliasPool => 0,
        Pool::RayTracing => 1,
        Pool::Copies
        | Pool::FedHeap
        | Pool::Geometry
        | Pool::Bind
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics => 2,
    }
}

/// `used` bytes of the card's memory by [`kind`], from the pools' own: what no pool names is with
/// the rest, and the three together are `used`.
pub(super) fn kinds(pools: &[(Pool, u64)], used: u64) -> [u64; 3] {
    let of = |k: usize| pools.iter().filter(|p| kind(p.0) == k).map(|p| p.1).sum::<u64>();
    // (The system's count and ours are not of the same moment.)
    let textures = of(0).min(used);
    let rays = of(1).min(used - textures);
    [textures, rays, used - textures - rays]
}

/// "1706x960 > FSR > 2560x1440", and the output's own size after it where that is another. None
/// where a size is not known.
pub(super) fn chain([from, to]: [[u32; 2]; 2], by: &str, output: Option<(u32, u32)>) -> Option<String> {
    let known = |[w, h]: [u32; 2]| (w > 0 && h > 0).then(|| format!("{w}x{h}"));
    let mut said = format!("{} > {by} > {}", known(from)?, known(to)?);
    if let Some((w, h)) = output.filter(|&(w, h)| [w, h] != to) {
        said.push_str(&format!(" > {w}x{h}"));
    }
    Some(said)
}

/// The card's name and its driver's version, from the log's line on the card (`crate::host`); no
/// version where the system gave none.
pub(super) fn card_and_driver(line: &str) -> Option<(String, Option<String>)> {
    let (name, rest) = line.split_once(" (vendor ")?;
    let driver = rest.split_once("), driver ").and_then(|(_, d)| d.split(',').next());
    let driver = driver.filter(|d| d.starts_with(|c: char| c.is_ascii_digit()));
    Some((name.trim().to_owned(), driver.map(str::to_owned)))
}

/// A build's name as a player reads it: `v2026.12.30.1839-amd` is `2026.12.30.1839`.
pub(super) fn version(build: &str) -> &str {
    let bare = build.strip_suffix("-amd").unwrap_or(build);
    bare.strip_prefix('v').filter(|v| v.starts_with(|c: char| c.is_ascii_digit())).unwrap_or(bare)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rate_changes_colour_and_does_not_blink() {
        use Level::*;
        assert_eq!([60.0, 29.6, 29.0, 19.0].map(|fps| speed(Plain, fps, 60)), [Plain, Plain, Warn, Bad]);
        // Back at 32 and 22, not at 30 and 20.
        assert_eq!([30.5, 31.9, 32.0].map(|fps| speed(Warn, fps, 60)), [Warn, Warn, Plain]);
        assert_eq!([20.5, 22.0].map(|fps| speed(Bad, fps, 60)), [Bad, Warn]);
        // Capped at 30 it is never above it.
        assert_eq!(speed(Warn, 29.9, 30), Plain);
    }

    #[test]
    fn the_memory_warns_near_the_budget_and_past_the_target() {
        use Level::*;
        const GB: u64 = 1 << 30;
        let (budget, target) = (16 * GB, 15 * GB);
        let at = |was, used, grows| memory(was, used, budget, target, grows);
        assert_eq!(at(Plain, 13 * GB, false), Plain);
        assert_eq!(at(Plain, 14 * GB, false), Warn);
        assert_eq!(at(Plain, 15 * GB + 1, false), Bad);
        // What spills matters near the budget; far from it, it is the title's own staging.
        assert_eq!(at(Plain, 14 * GB, true), Bad);
        assert_eq!(at(Plain, 8 * GB, true), Plain);
        assert_eq!(at(Warn, 13 * GB + (GB / 2), false), Warn);
        assert_eq!(at(Bad, 15 * GB - 1, false), Bad);
        assert_eq!(at(Bad, 14 * GB, false), Warn);
    }

    #[test]
    fn shared_memory_grows_when_it_ends_well_above_its_least() {
        const MB: u64 = 1 << 20;
        assert!(!grows([].into_iter()));
        assert!(!grows([500 * MB].into_iter()));
        assert!(!grows([500 * MB, 560 * MB, 600 * MB].into_iter()));
        assert!(grows([700 * MB, 500 * MB, 640 * MB].into_iter()));
        assert!(!grows([500 * MB, 900 * MB, 510 * MB].into_iter()));
    }

    #[test]
    fn what_holds_the_rate_back_is_told_in_order() {
        assert_eq!(limit(59.0, 60, true, Some(99.0)), Some(Limit::Cap(60)));
        assert_eq!(limit(50.0, 60, true, Some(99.0)), Some(Limit::Memory));
        assert_eq!(limit(50.0, 60, false, Some(96.0)), Some(Limit::Card));
        assert_eq!(limit(50.0, 60, false, Some(80.0)), Some(Limit::Processor));
        // No cap (none known, or the engine's top one), and a card whose share is not known.
        assert_eq!(limit(1000.0, 1000, false, Some(96.0)), Some(Limit::Card));
        assert_eq!(limit(50.0, 0, false, None), None);
    }

    #[test]
    fn an_answer_changes_only_after_it_held() {
        let mut s = Steady::new();
        assert_eq!(s.tell(0.0, Some(1)), None);
        assert_eq!(s.tell(2.9, Some(1)), None);
        assert_eq!(s.tell(3.0, Some(1)), Some(1));
        // A moment of another one changes nothing.
        assert_eq!(s.tell(3.5, Some(2)), Some(1));
        assert_eq!(s.tell(4.0, Some(1)), Some(1));
        assert_eq!(s.tell(7.5, None), Some(1));
        assert_eq!(s.tell(10.5, None), None);
    }

    #[test]
    fn a_warning_waits_shows_for_a_while_and_does_not_come_back_at_once() {
        let mut a = Alarm::after(3.0);
        assert!(!a.tell(0.0, true, true));
        assert!(!a.tell(1.0, false, false));
        assert!(!a.tell(2.0, true, true));
        assert!(!a.tell(4.9, true, true));
        assert!(a.tell(5.0, true, true));
        // Its cause gone, it is still read.
        assert!(a.tell(6.0, false, false));
        // The looser cause keeps it.
        assert!(a.tell(20.0, false, true));
        assert!(!a.tell(21.0, false, false));
        assert!(!a.tell(30.0, true, true));
        assert!(!a.tell(51.5, true, true));
        assert!(a.tell(54.5, true, true));
    }

    #[test]
    fn the_graph_has_a_few_heights() {
        assert_eq!([10.0, 40.0, 41.0, 70.0, 150.0, 900.0].map(graph_top), [40.0, 40.0, 200.0 / 3.0, 100.0, 200.0, 200.0]);
        assert_eq!(hitch_over(&[20.0, 10.0, 90.0]), 30.0);
        assert_eq!(hitch_over(&[]), f32::MAX);
    }

    #[test]
    fn the_kinds_of_memory_make_up_all_that_is_in_use() {
        let pools = [(Pool::Streamed, 40), (Pool::RayTracing, 20), (Pool::Copies, 10), (Pool::AliasPool, 5)];
        assert_eq!(kinds(&pools, 100), [45, 20, 35]);
        assert_eq!(kinds(&pools, 50), [45, 5, 0]);
    }

    #[test]
    fn the_chain_says_the_sizes_it_knows() {
        let sizes = [[1706, 960], [2560, 1440]];
        assert_eq!(chain(sizes, "FSR", Some((2560, 1440))).as_deref(), Some("1706x960 > FSR > 2560x1440"));
        assert_eq!(chain(sizes, "FSR", None).as_deref(), Some("1706x960 > FSR > 2560x1440"));
        assert_eq!(
            chain(sizes, "DLSS", Some((3840, 2160))).as_deref(),
            Some("1706x960 > DLSS > 2560x1440 > 3840x2160")
        );
        assert_eq!(chain([[0, 0], [2560, 1440]], "FSR", None), None);
    }

    #[test]
    fn the_card_line_gives_the_card_and_its_driver() {
        let line = "AMD Radeon RX 7800 XT (vendor 0x1002, device 0x747e), driver 32.0.21025.1024, 16368 MB of its own memory, \
                    the system's budget for this process 15500 MB";
        assert_eq!(card_and_driver(line), Some(("AMD Radeon RX 7800 XT".into(), Some("32.0.21025.1024".into()))));
        let none = "AMD Radeon RX 7800 XT (vendor 0x1002, device 0x747e), driver version not given by the system, 16368 MB of \
                    its own memory";
        assert_eq!(card_and_driver(none), Some(("AMD Radeon RX 7800 XT".into(), None)));
        assert_eq!(card_and_driver("the adapter of the host device is not named by the system"), None);
        assert_eq!(["v2026.12.30.1839-amd", "1.0.0", "vnext"].map(version), ["2026.12.30.1839", "1.0.0", "vnext"]);
    }
}
