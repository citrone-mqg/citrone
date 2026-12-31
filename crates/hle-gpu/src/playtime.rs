//! Which of the title's frames are play, told from each frame's draws: a menu (the title's, the
//! pause menu) draws some 15 a frame, a load under 20, the map 600 to 1300 and up to 2300 while it
//! is moved, the world 2000 to 17000. Menus and the map run at about twice the world's rate, so a
//! match's average with them in it is too high: 56 fps for 39 and 55 for 47 in two matches written
//! down frame by frame (2026-12-26 and 2026-12-30, 47 and 49 minutes).
//!
//! No single count of draws parts the map from the world's quiet places, so there are two: the
//! world goes under [`WORLD_LEAVES`] and is back at [`WORLD_BACK`], or after [`CALM_US`] at
//! [`WORLD_CALM`] or more. On those matches every pair tried from 1000/2500 to 1300/3000 gives the
//! same average within 0.2 fps; one count of 1000 for both left a minute of the map in.
//!
//! Left out: those frames, the ones with the F10 menu open ([`set_menu`]), the [`BEFORE_US`]
//! before the world goes (the press that opened the menu and its hitch) and the [`AFTER_US`] after
//! it is back (the hitch and the fade in). What is left makes the log's `in play:` line, beside
//! each frame line, and the F9 panel's lows.
//!
//! A frame costs a few comparisons and a push; no lock is taken but the meter's own.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Draws a frame under which the world goes, and from which it is back.
const WORLD_LEAVES: u64 = 1300;
const WORLD_BACK: u64 = 2500;
/// Draws a frame that, kept up for [`CALM_US`], are a quiet place of the world and not the map.
const WORLD_CALM: u64 = 1600;
const CALM_US: u64 = 10_000_000;
/// Frames in a row that must say otherwise before the telling changes: a frame's draws are those
/// recorded between two presents, and one short of them is not a menu.
const IN_A_ROW: u32 = 3;
const BEFORE_US: u64 = 250_000;
const AFTER_US: u64 = 1_000_000;

static MENU: AtomicBool = AtomicBool::new(false);
static IN_PLAY: AtomicBool = AtomicBool::new(false);

/// The F10 menu was opened or closed.
pub fn set_menu(open: bool) {
    MENU.store(open, Relaxed);
}

/// Whether the frame now is play.
pub(crate) fn in_play() -> bool {
    IN_PLAY.load(Relaxed)
}

/// Frame times of a while, in buckets of [`STEP_US`]: enough for the lows of hours of play.
struct Times {
    frames: u64,
    us: u64,
    longest: u32,
    buckets: Vec<u32>,
    /// Those past the last bucket, as they are.
    long: Vec<u32>,
}

const STEP_US: u32 = 50;
const BUCKETS: usize = 2000;

impl Times {
    fn new() -> Times {
        Times { frames: 0, us: 0, longest: 0, buckets: vec![0; BUCKETS], long: Vec::new() }
    }

    fn add(&mut self, us: u32) {
        self.frames += 1;
        self.us += u64::from(us);
        self.longest = self.longest.max(us);
        match self.buckets.get_mut((us / STEP_US) as usize) {
            Some(b) => *b += 1,
            None => self.long.push(us),
        }
    }

    fn fps(&self) -> f64 {
        if self.us == 0 { 0.0 } else { self.frames as f64 * 1e6 / self.us as f64 }
    }

    /// The rate of the slowest `one_in`th of the frames (100: the 1 % low), by their mean time.
    fn low(&self, one_in: u64) -> f64 {
        let want = self.frames.div_ceil(one_in);
        if want == 0 {
            return 0.0;
        }
        let mut long = self.long.clone();
        long.sort_unstable_by(|a, b| b.cmp(a));
        let (mut left, mut us) = (want, 0.0);
        for &t in long.iter().take(want as usize) {
            us += f64::from(t);
            left -= 1;
        }
        for (k, &n) in self.buckets.iter().enumerate().rev() {
            if left == 0 {
                break;
            }
            let n = u64::from(n).min(left);
            us += n as f64 * (k as f64 + 0.5) * f64::from(STEP_US);
            left -= n;
        }
        want as f64 * 1e6 / us
    }
}

/// The telling, and what it left in: since the last line and in the whole run.
pub(crate) struct Play {
    world: bool,
    /// Frames in a row that say otherwise.
    against: u32,
    /// Away from the world: how long the draws have been a quiet place's.
    calm_us: u64,
    /// Since the world is back.
    back_us: u64,
    /// The world's last frames, not counted yet: the world may be about to go.
    held: VecDeque<u32>,
    held_us: u64,
    /// Since the last line.
    frames: u64,
    us: u64,
    longest: u32,
    run: Times,
}

impl Play {
    pub(crate) fn new() -> Play {
        Play {
            world: false,
            against: 0,
            calm_us: 0,
            back_us: 0,
            held: VecDeque::new(),
            held_us: 0,
            frames: 0,
            us: 0,
            longest: 0,
            run: Times::new(),
        }
    }

    /// A frame that took `us`, with `draws` drawn in it.
    pub(crate) fn frame(&mut self, us: u32, draws: u64) {
        // (With the F10 menu open the world is drawn behind it, and is not play.)
        self.told(us, if MENU.load(Relaxed) { 0 } else { draws });
        IN_PLAY.store(self.world, Relaxed);
    }

    fn told(&mut self, us: u32, draws: u64) {
        let otherwise = if self.world { draws < WORLD_LEAVES } else { draws >= WORLD_BACK };
        self.against = if otherwise { self.against + 1 } else { 0 };
        self.calm_us = if self.world || draws < WORLD_CALM { 0 } else { self.calm_us + u64::from(us) };
        if self.against >= IN_A_ROW || self.calm_us >= CALM_US {
            self.world = !self.world;
            (self.against, self.calm_us, self.back_us) = (0, 0, 0);
            self.held.clear();
            self.held_us = 0;
        }
        if !self.world {
            return;
        }
        if self.back_us < AFTER_US {
            self.back_us += u64::from(us);
            return;
        }
        self.held.push_back(us);
        self.held_us += u64::from(us);
        while let Some(&first) = self.held.front()
            && self.held_us - u64::from(first) >= BEFORE_US
        {
            self.held.pop_front();
            self.held_us -= u64::from(first);
            self.frames += 1;
            self.us += u64::from(first);
            self.longest = self.longest.max(first);
            self.run.add(first);
        }
    }

    /// The log's line: play since the last one, and since the start. `None` while there was none
    /// in the whole run (the launcher then says so).
    pub(crate) fn line(&mut self) -> Option<String> {
        let (frames, us, longest) = (self.frames, self.us, self.longest);
        (self.frames, self.us, self.longest) = (0, 0, 0);
        (self.run.frames > 0).then(|| {
            format!(
                "in play: {frames} frames in {:.3} s, longest {:.1} ms; so far {} frames in {:.3} s, {:.1} fps, 1% low \
                 {:.1} fps, 0.1% low {:.1} fps, longest {:.1} ms (menus, the map and loads left out)",
                us as f64 / 1e6,
                f64::from(longest) / 1e3,
                self.run.frames,
                self.run.us as f64 / 1e6,
                self.run.fps(),
                self.run.low(100),
                self.run.low(1000),
                f64::from(self.run.longest) / 1e3,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORLD: u64 = 7000;
    const PAUSE: u64 = 15;

    fn some(p: &mut Play, frames: u32, us: u32, draws: u64) {
        (0..frames).for_each(|_| p.told(us, draws));
    }

    #[test]
    fn a_menu_opened_for_two_seconds_does_not_raise_the_average() {
        let mut p = Play::new();
        some(&mut p, 1000, 20_000, WORLD);
        some(&mut p, 240, 8_333, PAUSE);
        some(&mut p, 1000, 20_000, WORLD);
        assert!((p.run.fps() - 50.0).abs() < 1e-9, "{}", p.run.fps());
        // A second after each return and the last quarter before each end are left out, no more.
        assert!((1860..=1880).contains(&p.run.frames), "{}", p.run.frames);
        assert_eq!(p.run.longest, 20_000);
    }

    #[test]
    fn the_map_stays_out_while_it_is_moved_and_a_quiet_place_stays_in() {
        let mut p = Play::new();
        some(&mut p, 1000, 20_000, WORLD);
        let before = p.run.frames;
        // The map: opened (700), moved (2300, 1900 for eight seconds), left alone (1100).
        for (frames, draws) in [(200, 700), (100, 2300), (900, 1900), (300, 1100)] {
            some(&mut p, frames, 9_000, draws);
        }
        assert!(p.run.frames <= before + 1 && !p.world);
        // The world again, then a quiet place of it for twenty seconds.
        some(&mut p, 200, 20_000, WORLD);
        some(&mut p, 1000, 20_000, 2100);
        assert!(p.world);
        assert!(p.run.frames > before + 1100, "{}", p.run.frames);
        assert!((p.run.fps() - 50.0).abs() < 1e-9, "{}", p.run.fps());
    }

    #[test]
    fn a_match_that_starts_in_a_quiet_place_is_counted_after_a_while() {
        let mut p = Play::new();
        some(&mut p, 2000, 20_000, 1800);
        assert!(p.world);
        assert!((1400..1450).contains(&p.run.frames), "{}", p.run.frames);
    }

    #[test]
    fn the_hitches_that_open_and_close_a_menu_are_left_out_and_the_plays_own_is_not() {
        let mut p = Play::new();
        some(&mut p, 200, 20_000, WORLD);
        some(&mut p, 1, 90_000, WORLD);
        some(&mut p, 200, 20_000, WORLD);
        some(&mut p, 1, 370_000, WORLD);
        some(&mut p, 50, 8_333, PAUSE);
        some(&mut p, 1, 400_000, WORLD);
        some(&mut p, 200, 20_000, WORLD);
        assert_eq!(p.run.longest, 90_000);
    }

    #[test]
    fn a_frame_or_two_short_of_draws_is_still_the_world() {
        let mut p = Play::new();
        some(&mut p, 100, 20_000, WORLD);
        some(&mut p, 2, 20_000, PAUSE);
        some(&mut p, 100, 20_000, WORLD);
        assert!(p.world);
        assert!(p.run.frames > 130, "{}", p.run.frames);
    }

    /// `cargo test --release -p hle-gpu playtime -- --ignored --nocapture`: what a frame costs.
    #[test]
    #[ignore = "a measure, not a check"]
    fn what_a_frame_costs() {
        let mut p = Play::new();
        let (n, t) = (10_000_000u32, std::time::Instant::now());
        for i in 0..n {
            p.frame(std::hint::black_box(18_000 + i % 4000), std::hint::black_box(7000));
        }
        let frame = t.elapsed().as_nanos() as f64 / f64::from(n);
        let t = std::time::Instant::now();
        (0..1000).for_each(|_| drop(std::hint::black_box(p.line())));
        println!("{frame:.1} ns a frame; {:.1} us a line (one in five seconds)", t.elapsed().as_nanos() as f64 / 1e6);
    }

    #[test]
    fn the_lows_are_the_mean_of_the_slowest() {
        let mut t = Times::new();
        (0..990).for_each(|_| t.add(10_025));
        (0..9).for_each(|_| t.add(40_025));
        t.add(400_000);
        // 1 %: nine of 40.025 ms and one of 400; 0.1 %: the one.
        assert!((t.low(100) - 1e6 / ((9.0 * 40_025.0 + 400_000.0) / 10.0)).abs() < 1e-6, "{}", t.low(100));
        assert!((t.low(1000) - 2.5).abs() < 1e-9);
        assert_eq!(Times::new().low(100), 0.0);
    }

    #[test]
    fn the_line_starts_anew_and_the_run_goes_on() {
        let mut p = Play::new();
        assert_eq!(p.line(), None);
        some(&mut p, 300, 20_000, WORLD);
        let first = p.line().expect("play");
        assert!(first.starts_with("in play: 235 frames in 4.700 s, longest 20.0 ms; so far 235 frames in 4.700 s, 50.0 fps, "), "{first}");
        assert!(first.ends_with("1% low 49.9 fps, 0.1% low 49.9 fps, longest 20.0 ms (menus, the map and loads left out)"), "{first}");
        some(&mut p, 100, 8_333, PAUSE);
        assert!(p.line().expect("the run's").starts_with("in play: 1 frames in 0.020 s, "));
        some(&mut p, 100, 8_333, PAUSE);
        let menu = p.line().expect("the run's");
        assert!(menu.starts_with("in play: 0 frames in 0.000 s, longest 0.0 ms; so far 236 frames in 4.720 s, 50.0 fps, "), "{menu}");
    }
}
