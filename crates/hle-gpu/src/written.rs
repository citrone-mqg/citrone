//! What the compute work of a host list may have stored into title buffers
//! with nothing ordering it yet, for the indirect executions that read it.
//!
//! The title orders the records it makes on the card before it executes them,
//! with a barrier between the dispatch that stores them and the draw. On one
//! path it does not: with its async compute off (as the layer runs it to
//! record on more than five threads), it counts the lit windows of the far
//! towers in the list that draws them, and declares the count done before the
//! dispatch that makes it instead of after. The draws behind it then read the
//! count now and then before it is there: for one frame every far window is
//! dark, on all the towers at once, at night, more or less often with the
//! distance (how long the count takes). Of some 8,000 indirect executions a
//! frame the diagnostics find 36 so.
//!
//! The layer orders those itself, whatever the program and the version of the
//! title: it keeps the ranges the dispatches of a host list may have stored
//! to since the last barrier that orders such stores before an indirect
//! execution, and where a record or its count lies in one of them it records
//! the wait the title left out ([`crate::barriers::Wait::WroteArguments`]),
//! once: the ranges are ordered from there. `HLE_INDIRECT_WAIT=0` leaves the
//! title's barriers as they are.
//!
//! Not seen, as by the diagnostics' count: a view the program picks from the
//! heap by an index it computes, or one of several it names by the first; a
//! root view past its first four bytes (nothing says how long an unordered
//! one is; the title uses none in play); a store by raw address; a store in
//! another host list; and what a draw's shaders store.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use hle_core::logging::trial_log;

/// Whether the waits are recorded: on unless `HLE_INDIRECT_WAIT` says no.
/// Read once.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("HLE_INDIRECT_WAIT").is_ok_and(|v| off(&v));
        if on && trial_log() {
            crate::on_every_report(report);
        }
        on
    })
}

/// Whether a switch's value turns it off.
fn off(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
}

/// The ranges of title memory the dispatches of a host list may have stored
/// to since the last ordering ([`Written::under`]), in order and apart.
#[derive(Default)]
pub(crate) struct Written {
    /// What the ranges stand under: the list (`HostList::id`) and its
    /// orderings so far (`HostList::orderings`). At another they are gone.
    under: (u64, u64),
    ranges: Vec<(u64, u64)>,
    /// Calls that noted stores, for [`Written::timed`].
    calls: u32,
}

impl Written {
    /// Nothing kept, at a reset of the title's list.
    pub(crate) fn clear(&mut self) {
        self.under = (0, 0);
        self.ranges.clear();
    }

    fn stand(&mut self, under: (u64, u64)) {
        if self.under != under {
            self.under = under;
            self.ranges.clear();
        }
    }

    /// `len` bytes at `from` may be stored to by a dispatch recorded under
    /// `under`.
    pub(crate) fn add(&mut self, under: (u64, u64), from: u64, len: u64) {
        self.stand(under);
        let to = from.saturating_add(len);
        if from >= to {
            return;
        }
        // The ranges it meets or touches become one with it.
        let first = self.ranges.partition_point(|r| r.1 < from);
        let count = self.ranges[first..].partition_point(|r| r.0 <= to);
        if count == 0 {
            self.ranges.insert(first, (from, to));
            return;
        }
        let last = first + count - 1;
        self.ranges[first] = (from.min(self.ranges[first].0), to.max(self.ranges[last].1));
        self.ranges.drain(first + 1..=last);
    }

    /// Whether a byte of the `len` at `from`, read by an indirect execution
    /// recorded under `under`, is in one of the ranges.
    pub(crate) fn meets(&mut self, under: (u64, u64), from: u64, len: u64) -> bool {
        self.stand(under);
        let first = self.ranges.partition_point(|r| r.1 <= from);
        self.ranges.get(first).is_some_and(|r| r.0 < from.saturating_add(len))
    }

    /// Runs `note`, which adds a dispatch's ranges; with the log on, one call
    /// in [`TIMED`] is timed for the report's line.
    pub(crate) fn timed(&mut self, note: impl FnOnce(&mut Self)) {
        if !trial_log() {
            return note(self);
        }
        self.calls = self.calls.wrapping_add(1);
        if self.calls.is_multiple_of(TIMED) {
            let started = std::time::Instant::now();
            note(self);
            NOTED.fetch_add(u64::from(TIMED), Relaxed);
            NOTE_NS.fetch_add(started.elapsed().as_nanos() as u64 * u64::from(TIMED), Relaxed);
        } else {
            note(self);
        }
        let held = self.ranges.len() as u64;
        if held > MOST.load(Relaxed) {
            MOST.fetch_max(held, Relaxed);
        }
    }
}

const TIMED: u32 = 32;
/// For the report's line, with the log on: dispatches noted and the time it
/// took (each of the timed ones stands for [`TIMED`]), the most ranges a list
/// held; the waits recorded, by the pipeline whose execution waited.
static NOTED: AtomicU64 = AtomicU64::new(0);
static NOTE_NS: AtomicU64 = AtomicU64::new(0);
static MOST: AtomicU64 = AtomicU64::new(0);
static WAITED: std::sync::Mutex<Vec<(String, u64)>> = std::sync::Mutex::new(Vec::new());

/// A wait was recorded before an execution of the pipeline `name`.
pub(crate) fn waited(name: &str) {
    if !trial_log() {
        return;
    }
    let mut waited = WAITED.lock().unwrap_or_else(|e| e.into_inner());
    match waited.iter_mut().find(|w| w.0 == name) {
        Some(w) => w.1 += 1,
        None => waited.push((name.to_owned(), 1)),
    }
}

/// The report's line with `HLE_TRIAL_LOG=1`: how often the wait was recorded
/// since the last one, and what keeping the ranges took.
fn report() {
    static FRAMES: AtomicU64 = AtomicU64::new(0);
    let now = crate::queue::presented();
    let frames = now.saturating_sub(FRAMES.swap(now, Relaxed)).max(1) as f64;
    let mut waited = std::mem::take(&mut *WAITED.lock().unwrap_or_else(|e| e.into_inner()));
    waited.sort_by_key(|w| std::cmp::Reverse(w.1));
    let all: u64 = waited.iter().map(|w| w.1).sum();
    let most: Vec<String> = waited.iter().take(4).map(|(name, n)| format!("{name} {:.2}", *n as f64 / frames)).collect();
    tracing::info!(
        "indirect records a dispatch stored with no barrier of the title's since: {:.2} waits a frame ({}); {:.0} \
         dispatches noted a frame, {:.3} ms of all threads together, at most {} ranges at once",
        all as f64 / frames,
        if most.is_empty() { "none".to_owned() } else { most.join("; ") },
        NOTED.swap(0, Relaxed) as f64 / frames,
        NOTE_NS.swap(0, Relaxed) as f64 / 1e6 / frames,
        MOST.swap(0, Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: (u64, u64) = (7, 0);

    fn with(ranges: &[(u64, u64)]) -> Written {
        let mut w = Written::default();
        for &(from, to) in ranges {
            w.add(A, from, to - from);
        }
        w
    }

    #[test]
    fn a_record_in_a_stored_range_is_met_and_one_beside_it_is_not() {
        let mut w = with(&[(0x1000, 0x1100), (0x3000, 0x3004)]);
        assert!(w.meets(A, 0x1000, 16));
        assert!(w.meets(A, 0x10f0, 16));
        assert!(w.meets(A, 0x0ff0, 0x11));
        assert!(w.meets(A, 0x3000, 4));
        assert!(w.meets(A, 0x0, 0x10000));
        assert!(!w.meets(A, 0x1100, 16));
        assert!(!w.meets(A, 0x0ff0, 0x10));
        assert!(!w.meets(A, 0x3004, 4));
        assert!(!w.meets(A, 0x2000, 16));
    }

    #[test]
    fn ranges_that_meet_or_touch_become_one() {
        assert_eq!(with(&[(10, 20), (20, 30)]).ranges, [(10, 30)]);
        assert_eq!(with(&[(20, 30), (10, 20)]).ranges, [(10, 30)]);
        assert_eq!(with(&[(10, 20), (40, 50), (15, 45)]).ranges, [(10, 50)]);
        assert_eq!(with(&[(10, 20), (12, 14)]).ranges, [(10, 20)]);
        assert_eq!(with(&[(12, 14), (10, 20)]).ranges, [(10, 20)]);
        assert_eq!(with(&[(50, 60), (10, 20), (30, 40)]).ranges, [(10, 20), (30, 40), (50, 60)]);
        assert_eq!(with(&[(10, 20), (30, 40), (50, 60), (0, 100)]).ranges, [(0, 100)]);
    }

    #[test]
    fn an_empty_range_and_one_at_the_end_of_the_addresses_do_no_harm() {
        let mut w = with(&[(5, 5)]);
        assert!(w.ranges.is_empty());
        w.add(A, u64::MAX - 4, 100);
        assert!(w.meets(A, u64::MAX - 1, 100));
        assert!(!w.meets(A, 0, 100));
    }

    #[test]
    fn an_ordering_or_another_list_empties_the_ranges() {
        let mut w = with(&[(0x1000, 0x2000)]);
        assert!(w.meets(A, 0x1800, 16));
        // The list's next ordering.
        assert!(!w.meets((7, 1), 0x1800, 16));
        // What was stored before it does not come back.
        assert!(!w.meets(A, 0x1800, 16));
        w.add((7, 1), 0x1000, 0x1000);
        assert!(w.meets((7, 1), 0x1800, 16));
        // Another list, at the same count of orderings.
        w.add((8, 1), 0x9000, 0x10);
        assert!(!w.meets((8, 1), 0x1800, 16));
        assert!(w.meets((8, 1), 0x9000, 16));
    }

    /// The same answers as a plain list of every range stored to.
    #[test]
    fn it_answers_as_every_range_kept_apart_would() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        for _ in 0..200 {
            let mut w = Written::default();
            let mut plain: Vec<(u64, u64)> = Vec::new();
            for _ in 0..60 {
                let (from, len) = (next(1000), next(40));
                w.add(A, from, len);
                if len > 0 {
                    plain.push((from, from + len));
                }
                let (at, bytes) = (next(1000), 1 + next(30));
                let met = plain.iter().any(|r| r.0 < at + bytes && at < r.1);
                assert_eq!(w.meets(A, at, bytes), met, "{at}+{bytes} in {plain:?}");
            }
            assert!(w.ranges.windows(2).all(|p| p[0].1 < p[1].0), "in order and apart: {:?}", w.ranges);
        }
    }

    #[test]
    fn the_switch_is_off_only_when_told() {
        for v in ["0", " 0 ", "off", "FALSE", "no"] {
            assert!(off(v), "{v}");
        }
        for v in ["1", "", "on", "2"] {
            assert!(!off(v), "{v}");
        }
    }
}
