//! The performance counter, in a corner of the output or in the middle of its top. F9 ([`key`],
//! `hle_system`'s gameinput) goes through its stages ([`Size`]): only the frame rate, one line
//! (with the frame time, the 1 % low, the card and its memory), the full panel, and off. Shown from
//! the start with `HLE_PERF_OVERLAY` (`fps`; `mini`, `small` or `line`; `1`, `medium` or `full`).
//! What it shows is gathered and painted by [`super::painted`], on a thread of its own.
//!
//! Hidden, a present reads one atomic here (and, at most every 50 ms, F9: [`poll_key`]). Shown,
//! each of the title's frames at the host's present leaves its time in a ring of atomics
//! ([`frame`]): no lock, no allocation, no question to the system. The rest are figures counted
//! elsewhere and kept here as atomics: the presents, the frame line's second, the upscaler's
//! sizes, the ray structures.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// The counter's stage: off, only the frame rate, one line, or the full panel. The settings menu
/// lists them in this order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Off = 0,
    Fps = 1,
    Line = 2,
    Full = 3,
}

/// How many sizes there are: F9 goes to the next one, and from the last to off.
pub const SIZES: u32 = 4;

impl Size {
    pub fn of(n: u32) -> Size {
        match n % SIZES {
            1 => Size::Fps,
            2 => Size::Line,
            3 => Size::Full,
            _ => Size::Off,
        }
    }

    /// The size `HLE_PERF_OVERLAY` asks for (the words of before F9 had three sizes hold).
    fn asked(value: &str) -> Size {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "0" | "off" => Size::Off,
            "fps" => Size::Fps,
            "mini" | "small" | "line" => Size::Line,
            _ => Size::Full,
        }
    }
}

/// Presses of F9 so far (the size is this modulo [`SIZES`], [`Size::of`]), with the environment's
/// start size; [`UNREAD`] until the environment was read.
static TOGGLES: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;

/// [`TOGGLES`], read from the environment the first time.
fn toggles() -> u32 {
    let t = TOGGLES.load(Ordering::Acquire);
    if t != UNREAD {
        return t;
    }
    let start = Size::asked(&std::env::var("HLE_PERF_OVERLAY").unwrap_or_default());
    let _ = TOGGLES.compare_exchange(UNREAD, start as u32, Ordering::AcqRel, Ordering::Acquire);
    TOGGLES.load(Ordering::Acquire)
}

/// The counter's size now.
pub fn size() -> Size {
    Size::of(toggles())
}

/// Whether F9 is held, as last seen.
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// F9 seen held or not (by the title's input or by [`poll_key`]): a press shows the next size.
pub fn key(held: bool) {
    if HELD.swap(held, Ordering::AcqRel) != held && held {
        toggle();
    }
}

/// The time since the counter's first look at the clock, in microseconds, at least 1.
fn micros() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64 + 1
}

/// F9 read while the game's window has the focus, at most every [`POLL_EVERY_US`]: the title does not
/// poll its input at every moment (at the start, while it loads), and a press then was lost. (A
/// press is held for longer than that, and the queries are system calls: not made at each present.)
fn poll_key() {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = micros();
    let last = LAST.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < POLL_EVERY_US {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0u32;
    // SAFETY: plain queries of the foreground window and the key's state.
    let ours = unsafe {
        let window = GetForegroundWindow();
        !window.is_invalid() && GetWindowThreadProcessId(window, Some(&mut pid)) != 0 && pid == std::process::id()
    };
    if ours {
        // SAFETY: as above.
        key(unsafe { GetAsyncKeyState(0x78) } as u16 & 0x8000 != 0);
    }
}

/// The time between two readings of F9 by [`poll_key`].
const POLL_EVERY_US: u64 = 50_000;

/// The next size: the frame rate, the line, the full panel, off, and the frame rate again.
pub fn toggle() {
    toggles();
    // Under the painter's lock, so that a picture being made as the counter is hidden is not
    // shown after.
    let painter = super::painted::lock();
    let now = Size::of(TOGGLES.fetch_add(1, Ordering::AcqRel).wrapping_add(1));
    if now == Size::Off {
        SESSIONS.fetch_add(1, Ordering::AcqRel);
        super::hide_corner();
    }
    super::painted::wake(&painter);
}

/// Shows the counter at `size` from now on (the settings menu): as F9 would after enough presses.
pub fn set_size(size: Size) {
    let t = toggles();
    let painter = super::painted::lock();
    let ahead = (size as u32 + SIZES - t % SIZES) % SIZES;
    if ahead == 0 {
        return;
    }
    TOGGLES.store(t + ahead, Ordering::Release);
    if size == Size::Off {
        SESSIONS.fetch_add(1, Ordering::AcqRel);
        super::hide_corner();
    }
    super::painted::wake(&painter);
}

/// Sessions of the counter so far: one more each time it is turned off, so that its history starts
/// anew when it shows again but not from size to size, whichever way the size is chosen.
static SESSIONS: AtomicU32 = AtomicU32::new(0);

pub(super) fn session() -> u32 {
    SESSIONS.load(Ordering::Acquire)
}

/// Frame generation now: frames shown for each of the title's (0: off), its name, and whether
/// Streamline presents the generated frames (our presents then count only the title's). The
/// driver's own frame generation is not here: it adds its frames after our present, where nothing
/// in the process can count them.
pub(super) fn generation() -> (u32, &'static str, bool) {
    if crate::slfg::live() {
        let n = crate::slfg::shown_per_frame();
        return if n > 1 { (n, "DLSS", true) } else { (0, "", true) };
    }
    match crate::dlssfg::running() {
        Some(g) => (crate::dlssfg::generated_each() + 1, g.name(), false),
        None => (0, "", false),
    }
}

/// Swap chain presents so far, on either path (the title's frames, and
/// frame generation's own with them).
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// The swap chain presents so far.
pub(super) fn presents() -> u64 {
    PRESENTS.load(Ordering::Relaxed)
}

/// The frame line's figures of its last second, as f32 bits (NaN before
/// the first): the card's busy share in percent (NaN too while it is not
/// known), and the megabytes of title memory a frame copied.
static BUSY: AtomicU32 = AtomicU32::new(u32::MAX);
static COPIED: AtomicU32 = AtomicU32::new(u32::MAX);

/// The frame line's figures of the second just counted (`host`'s meter).
pub(crate) fn second(busy_percent: Option<f64>, copied_mb: f64) {
    BUSY.store((busy_percent.unwrap_or(f64::NAN) as f32).to_bits(), Ordering::Relaxed);
    COPIED.store((copied_mb as f32).to_bits(), Ordering::Relaxed);
}

/// The figures [`second`] gave last: the card's busy share and the megabytes a frame copied.
pub(super) fn last_second() -> [Option<f32>; 2] {
    [&BUSY, &COPIED].map(|v| Some(f32::from_bits(v.load(Ordering::Relaxed))).filter(|v| !v.is_nan()))
}

/// The upscaler's last run: the size it was given and the size it made (each `width << 32 |
/// height`), and how many runs there were.
static UPSCALED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// The upscaler ran, from `render` to `upscale` pixels.
pub(crate) fn upscaled(render: [u32; 2], upscale: [u32; 2]) {
    let packed = |[w, h]: [u32; 2]| u64::from(w) << 32 | u64::from(h);
    UPSCALED[0].store(packed(render), Ordering::Relaxed);
    UPSCALED[1].store(packed(upscale), Ordering::Relaxed);
    UPSCALED[2].fetch_add(1, Ordering::Relaxed);
}

/// What [`upscaled`] was told last, and how many times it was.
pub(super) fn last_upscaled() -> ([[u32; 2]; 2], u64) {
    let sizes = [0, 1].map(|i| {
        let v = UPSCALED[i].load(Ordering::Relaxed);
        [(v >> 32) as u32, v as u32]
    });
    (sizes, UPSCALED[2].load(Ordering::Relaxed))
}

/// Top-level ray structures built so far: the world as the rays see it, built for each frame that
/// traces any.
static RAY_TOPS: AtomicU64 = AtomicU64::new(0);

/// A top-level ray structure was built.
pub(crate) fn rays_built() {
    RAY_TOPS.fetch_add(1, Ordering::Relaxed);
}

/// The top-level ray structures built so far.
pub(super) fn ray_tops() -> u64 {
    RAY_TOPS.load(Ordering::Relaxed)
}

/// The last frames' times in microseconds, each with [`PLAY`] if the frame was play
/// ([`crate::playtime`]): written by the present, read by the painter a few times a second. At a
/// thousand frames a second it holds four of them.
static FRAMES: [AtomicU32; RING] = [const { AtomicU32::new(0) }; RING];
const RING: usize = 4096;
const PLAY: u32 = 1 << 31;
/// Frames written into [`FRAMES`] so far.
static WRITTEN: AtomicU64 = AtomicU64::new(0);

/// One of the title's frames reached the host's present (on either
/// path).
pub(crate) fn frame() {
    poll_key();
    let t = toggles();
    if Size::of(t) == Size::Off {
        return;
    }
    note(session(), micros(), crate::playtime::in_play());
    super::painted::begin();
}

/// A frame of `session` ended at `now`. The first of a session has no frame before it: the time
/// the counter was off is not one.
fn note(session: u32, now: u64, play: bool) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    static NOTED_IN: AtomicU32 = AtomicU32::new(u32::MAX);
    let last = LAST.swap(now, Ordering::Relaxed);
    if NOTED_IN.swap(session, Ordering::Relaxed) != session {
        return;
    }
    let us = now.saturating_sub(last).min(u64::from(PLAY - 1)) as u32;
    let at = WRITTEN.load(Ordering::Relaxed);
    FRAMES[at as usize % RING].store(us | if play { PLAY } else { 0 }, Ordering::Relaxed);
    WRITTEN.store(at + 1, Ordering::Release);
}

/// Frames noted so far: where a reader that starts now goes on from.
pub(super) fn noted() -> u64 {
    WRITTEN.load(Ordering::Acquire)
}

/// Gives `each` the frames noted since `from` (their time in ms, and whether they were play),
/// oldest first, and moves `from` past them.
pub(super) fn since(from: &mut u64, mut each: impl FnMut(f32, bool)) {
    let to = noted();
    // (A reader that slept through the ring takes its newest half.)
    if to.saturating_sub(*from) > RING as u64 / 2 {
        *from = to - RING as u64 / 2;
    }
    while *from < to {
        let v = FRAMES[*from as usize % RING].load(Ordering::Relaxed);
        each((v & !PLAY) as f32 / 1000.0, v & PLAY != 0);
        *from += 1;
    }
}

/// Frame times (ms) for the 1% low, 0.1% low, and longest frame: the mean
/// duration of the slowest fraction of title frames.
pub(super) fn frame_lows(times: impl ExactSizeIterator<Item = f32>) -> Option<[f32; 3]> {
    let count = times.len();
    if count < 100 {
        return None;
    }
    let mut samples: Vec<_> = times.collect();
    let one = count.div_ceil(100);
    let tenth = count.div_ceil(1000);
    let descending = |a: &f32, b: &f32| b.total_cmp(a);
    samples.select_nth_unstable_by(one - 1, descending);
    let tail = &mut samples[..one];
    tail.sort_unstable_by(descending);
    Some([tail.iter().sum::<f32>() / one as f32, tail[..tenth].iter().sum::<f32>() / tenth as f32, tail[0]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_lows_match_the_sorted_tail_across_cutoffs_and_ties() {
        for n in [0usize, 99, 100, 101, 200, 999, 1000, 1001, 3600] {
            let mut times: Vec<_> = (0..n).map(|i| (i * 37 % 53 + 5) as f32).collect();
            let got = frame_lows(times.iter().copied());
            if n < 100 {
                assert_eq!(got, None);
                continue;
            }
            times.sort_by(|a, b| b.total_cmp(a));
            let mean = |k: usize| times[..k].iter().sum::<f32>() / k as f32;
            assert_eq!(got, Some([mean(n.div_ceil(100)), mean(n.div_ceil(1000)), times[0]]));
        }
    }

    #[test]
    fn f9_goes_through_the_three_stages_and_off() {
        let round: Vec<Size> = (0..=SIZES).map(Size::of).collect();
        assert_eq!(round, [Size::Off, Size::Fps, Size::Line, Size::Full, Size::Off]);
        for n in 0..SIZES {
            assert_eq!(Size::of(n) as u32, n);
        }
    }

    #[test]
    fn the_words_of_before_still_name_a_size() {
        for (word, size) in [
            ("", Size::Off),
            ("0", Size::Off),
            (" OFF ", Size::Off),
            ("fps", Size::Fps),
            ("mini", Size::Line),
            ("small", Size::Line),
            ("line", Size::Line),
            ("1", Size::Full),
            ("Medium ", Size::Full),
            ("full", Size::Full),
        ] {
            assert_eq!(Size::asked(word), size, "{word:?}");
        }
    }

    /// (The only test that writes the ring.)
    #[test]
    fn frames_are_read_once_and_the_time_off_is_not_one() {
        let mut from = noted();
        let read = |from: &mut u64| {
            let mut got = Vec::new();
            since(from, |ms, play| got.push((ms, play)));
            got
        };
        note(7, 1_000_000, true);
        note(7, 1_016_000, true);
        note(7, 1_056_000, false);
        assert_eq!(read(&mut from), [(16.0, true), (40.0, false)]);
        assert!(read(&mut from).is_empty());
        // Off for nine seconds.
        note(8, 10_000_000, true);
        note(8, 10_010_000, true);
        assert_eq!(read(&mut from), [(10.0, true)]);
        // Slept through: the newest half.
        (1..=RING as u64).for_each(|i| note(8, 10_010_000 + i * 1000, true));
        assert_eq!(read(&mut from).len(), RING / 2);
    }

    #[test]
    fn the_upscalers_sizes_are_kept_whole() {
        upscaled([1706, 960], [2560, 1440]);
        let (sizes, runs) = last_upscaled();
        assert_eq!(sizes, [[1706, 960], [2560, 1440]]);
        assert!(runs > 0);
    }
}
