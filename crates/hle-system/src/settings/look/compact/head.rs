//! The figures at the head of the menu, looked at once a second while it is open: the title's
//! frame rate and what the last change did to it, the screen, the card's memory
//! (`hle_gpu::overlay::facts`).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use hle_core::i18n::format;
use hle_gpu::overlay::facts::{self, Rate};

const EVERY: Duration = Duration::from_secs(1);
/// The looks a rate beside another is the mean of.
const OVER: usize = 5;
/// The looks left out after a change: the one it falls in and two more, for the picture to settle.
const SETTLE: u32 = 3;

/// What the last change did to the frame rate: the mean of the seconds after it against that of the
/// seconds before.
#[derive(Default)]
struct Gain {
    recent: VecDeque<f32>,
    before: Option<f32>,
    settle: u32,
    after: Vec<f32>,
}

fn mean(of: impl ExactSizeIterator<Item = f32>) -> f32 {
    let n = of.len().max(1) as f32;
    of.sum::<f32>() / n
}

impl Gain {
    /// A second of the world went by at `fps`.
    fn second(&mut self, fps: f32) {
        if self.settle > 0 {
            self.settle -= 1;
            return;
        }
        self.recent.push_back(fps);
        if self.recent.len() > OVER {
            self.recent.pop_front();
        }
        // (Once taken it stands: later the scene is another one, not the change.)
        if self.before.is_some() && self.after.len() < OVER {
            self.after.push(fps);
        }
    }

    /// An option changed that shows at once. One changed again before the first was measured is
    /// held against the same seconds.
    fn changed(&mut self) {
        if !self.recent.is_empty() {
            self.before = Some(mean(self.recent.iter().copied()));
        }
        self.recent.clear();
        self.after.clear();
        self.settle = SETTLE;
    }

    /// Frames a second won (or lost); none before there is a second on both sides.
    fn frames(&self) -> Option<i32> {
        let before = self.before.filter(|_| !self.after.is_empty())?;
        Some((mean(self.after.iter().copied()) - before).round() as i32)
    }
}

/// The head as it is written: the menu is painted again only when one of these changes.
#[derive(Clone, Default, PartialEq, Debug)]
pub(super) struct Head {
    /// The title's frame rate; empty out of its world.
    pub(super) fps: String,
    /// What the last change did to it, in words, and the frames won.
    pub(super) gain: Option<(String, i32)>,
    /// The screen, after the output's size (which the painting knows).
    pub(super) screen: Vec<String>,
    /// The card's memory in words, and the share of its budget in use, percent.
    pub(super) memory: Option<(String, u32)>,
}

/// A difference with its sign.
fn signed(n: i32) -> String {
    match n {
        0 => "±0".to_owned(),
        1.. => format!("+{n}"),
        _ => format!("−{}", n.unsigned_abs()),
    }
}

/// What the head is made of, while the menu is open.
#[derive(Default)]
pub(super) struct Meter {
    rate: Option<Rate>,
    fps: Option<f32>,
    gain: Gain,
    memory: Option<[u64; 2]>,
    hertz: Option<u32>,
    due: Option<Instant>,
}

impl Meter {
    /// The menu opens: the rate is counted from here, the monitor asked for.
    pub(super) fn open(now: Instant) -> Meter {
        Meter {
            rate: Some(Rate::start()),
            memory: facts::memory(),
            hertz: facts::refresh_rate(),
            due: Some(now + EVERY),
            ..Meter::default()
        }
    }

    /// Looks at the figures if a second went by since the last time.
    pub(super) fn tick(&mut self, now: Instant) -> bool {
        if self.due.is_none_or(|due| now < due) {
            return false;
        }
        self.due = Some(now + EVERY);
        self.fps = self.rate.as_mut().and_then(|r| r.look());
        if let Some(fps) = self.fps {
            self.gain.second(fps);
        }
        self.memory = facts::memory().or(self.memory);
        true
    }

    /// An option changed that shows at once.
    pub(super) fn changed(&mut self) {
        if let Some(fps) = self.rate.as_mut().and_then(|r| r.look()) {
            self.fps = Some(fps);
            self.gain.second(fps);
            // (The next look has a whole second of its own.)
            self.due = Some(Instant::now() + EVERY);
        }
        self.gain.changed();
    }

    pub(super) fn head(&self) -> Head {
        const GB: f64 = (1u64 << 30) as f64;
        // (The generated frames are not in it, and that is said.)
        let word = if facts::generated() { "compact.head.fps_made" } else { "compact.head.fps" };
        let mut screen: Vec<String> = self.hertz.iter().map(|hz| format!("{hz} Hz")).collect();
        screen.push(if facts::hdr() { "HDR" } else { "SDR" }.to_owned());
        Head {
            fps: self.fps.map(|fps| format(word, &[&fps.round()])).unwrap_or_default(),
            gain: self.gain.frames().map(|n| (format("compact.head.gain", &[&signed(n)]), n)),
            screen,
            memory: self.memory.filter(|m| m[1] > 0).map(|[used, budget]| {
                let gb = |b: u64| format!("{:.1}", b as f64 / GB);
                (format("compact.head.memory", &[&gb(used), &gb(budget)]), (used * 100 / budget).min(100) as u32)
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(gain: &mut Gain, fps: f32, n: usize) {
        (0..n).for_each(|_| gain.second(fps));
    }

    #[test]
    fn a_change_is_measured_against_the_seconds_before_it() {
        let mut gain = Gain::default();
        seconds(&mut gain, 90.0, 3);
        seconds(&mut gain, 50.0, OVER);
        assert_eq!(gain.frames(), None);
        gain.changed();
        // The seconds it takes to settle are not its own.
        seconds(&mut gain, 5.0, SETTLE as usize);
        assert_eq!(gain.frames(), None);
        seconds(&mut gain, 56.0, 1);
        assert_eq!(gain.frames(), Some(6));
        // Measured, it stands while the scene goes on.
        seconds(&mut gain, 56.0, OVER - 1);
        seconds(&mut gain, 80.0, 10);
        assert_eq!(gain.frames(), Some(6));
        // The next is held against the seconds right before it.
        gain.changed();
        seconds(&mut gain, 70.0, SETTLE as usize + 2);
        assert_eq!(gain.frames(), Some(-10));
    }

    #[test]
    fn steps_through_a_list_are_one_change() {
        let mut gain = Gain::default();
        seconds(&mut gain, 60.0, 2);
        gain.changed();
        seconds(&mut gain, 20.0, 1);
        gain.changed();
        seconds(&mut gain, 20.0, SETTLE as usize);
        seconds(&mut gain, 66.0, 1);
        assert_eq!(gain.frames(), Some(6));
    }

    #[test]
    fn a_change_with_no_second_before_it_says_nothing() {
        let mut gain = Gain::default();
        gain.changed();
        seconds(&mut gain, 60.0, 20);
        assert_eq!(gain.frames(), None);
    }

    #[test]
    fn a_difference_has_its_sign() {
        assert_eq!([6, 0, -4].map(signed), ["+6", "±0", "−4"]);
    }
}
