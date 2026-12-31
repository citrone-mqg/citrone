//! `HLE_TRIAL_CYCLE=<milliseconds>` (off): within one run, switches that can
//! change while the title runs go on and off by themselves, one of them at a
//! present every so many milliseconds. Separate runs differ by some ±5 ms
//! with nothing changed; stretches side by side in one place do not.
//!
//! The switches that take part are those of these set on for the run:
//! - `HLE_DEFER_LISTS=1`: off, the title's own threads translate what they
//!   record (as `auto` does; the calls are still written down first);
//! - `HLE_LIGHT_TABLES=1`: a host list keeps what it began with;
//! - `HLE_AHEAD_TOGETHER=1`: a submission keeps what it began with;
//! - `HLE_HEAP_PASS_SPREAD=1`: a pass keeps what it began with, and its other
//!   threads take their level for it as they begin;
//! - `HLE_OBJECTS_EARLY=1`: a submission keeps what it began with;
//! - `HLE_HEAP_HOLD_ONCE=1`, `HLE_LEAN_LISTS=1`, `HLE_STREAM_REUSE=1` and
//!   `HLE_TABLE_ONE_READ=1`, those of them that are on, as one switch: a heap
//!   pass, a host list, a stream's piece and a table's list keep what they
//!   began with;
//! - `HLE_LIST_PRIORITY=above`: the threads that translate change level at the
//!   step itself ([`crate::turns::lists_relevel`]);
//! - `HLE_TABLE_WORDS_AT_BIND=1` and `HLE_HOT_TABLES=1`, those of them that are
//!   on, as one switch: a table's list asks as it begins, and each table as the
//!   title makes it (one that has its memory keeps it until its list is
//!   translated, whatever the switch does meanwhile).
//! - `HLE_SORT_DRAWS=1`: a list asks where the title sets its targets, and keeps the answer until the next ones.
//!
//! `HLE_TRIAL_ONLY=<name+name>` (their names: `defer`, `light`, `together`,
//! `spread`, `early`, `lean`, `behind`, `hot`, `order`) lets only those
//! go round; the
//! others set on stay on all run long, and their bits stay in every state.
//!
//! The states go round every combination, each once a round, one switch
//! changing at a step; which switch changes most often is shuffled each round
//! (a fixed seed). So over whole rounds each switch is on half of the time, and
//! as often with any other on as with it off. The picture is the same in all of them.
//! What was on in each frame is a column of the frame book
//! (`crate::framebook`), and the card's time between lists is summed by
//! state (`crate::cardzones`).

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The switches, a bit each in a state.
pub(crate) const DEFER: u16 = 1;
pub(crate) const LIGHT: u16 = 2;
pub(crate) const TOGETHER: u16 = 4;
pub(crate) const SPREAD: u16 = 8;
pub(crate) const EARLY: u16 = 16;
pub(crate) const LEAN: u16 = 32;
pub(crate) const BEHIND: u16 = 64;
// (128 is left out: with it every switch on would be 255, which the frame book
// and its readers write and take for no cycle.)
pub(crate) const HOT: u16 = 256;
pub(crate) const ORDER: u16 = 512;
/// Their names in `HLE_TRIAL_ONLY` and in the cycle's first line.
const NAMES: [(&str, u16); 9] = [
    ("defer", DEFER),
    ("light", LIGHT),
    ("together", TOGETHER),
    ("spread", SPREAD),
    ("early", EARLY),
    ("lean", LEAN),
    ("behind", BEHIND),
    ("hot", HOT),
    ("order", ORDER),
];
/// States there are (those with the bit left out among them never come).
pub(crate) const STATES: usize = 2 * ORDER as usize;

/// The first part of a step, not to be counted: frames of the state before are still on their way.
pub(crate) const SETTLE: Duration = Duration::from_millis(500);

/// While [`ORDER`] goes round, draws have timestamps of their own (`crate::cardzones`) this long from a step's start and
/// no longer, in the steps made in the title's order alone: they cost the two orders differently, and what is so marked
/// is not counted ([`SETTLE`]; what is left of it is for the frames still on their way).
const NAMED: Duration = Duration::from_millis(350);

/// The shortest step: twice what is not counted of one.
const LEAST_MS: u64 = 1000;

const SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// The milliseconds of a step in a value of `HLE_TRIAL_CYCLE`, if the cycle is on.
fn parse(value: Option<&str>) -> Option<Duration> {
    let ms = value?.trim().parse::<u64>().ok().filter(|&ms| ms > 0)?;
    Some(Duration::from_millis(ms.max(LEAST_MS)))
}

/// The switches a value of `HLE_TRIAL_ONLY` lets go round (all of them with
/// none), and what it names that is not one.
fn only(value: Option<&str>) -> (u16, Vec<&str>) {
    let said: Vec<&str> = value.unwrap_or("").split(['+', ',', ';', ' ']).map(str::trim).filter(|n| !n.is_empty()).collect();
    if said.is_empty() {
        return (u16::MAX, said);
    }
    let bit = |name: &str| NAMES.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|&(_, bit)| bit);
    let bits = said.iter().filter_map(|&n| bit(n)).fold(0, |all, b| all | b);
    (bits, said.into_iter().filter(|&n| bit(n).is_none()).collect())
}

/// The names of the switches in `bits`, for the log.
fn names(bits: u16) -> String {
    let names: Vec<&str> = NAMES.iter().filter(|&&(_, bit)| bits & bit != 0).map(|&(name, _)| name).collect();
    if names.is_empty() { "none".to_owned() } else { names.join(",") }
}

/// What is on in this step, while the cycle runs ([`RUNS`]); all of them otherwise.
static NOW: AtomicU16 = AtomicU16::new(u16::MAX);
static RUNS: AtomicBool = AtomicBool::new(false);
/// Whether this step's first part is over.
static SETTLED: AtomicBool = AtomicBool::new(false);
/// Whether draws are timed by program now ([`names_draws`]); by their targets otherwise.
static DRAWS_NAMED: AtomicBool = AtomicBool::new(true);
/// Frames presented in each state since the last [`take_frames`], first parts of steps left out.
static FRAMES: [AtomicU64; STATES] = [const { AtomicU64::new(0) }; STATES];

/// Whether switch `bit`, set on for the run, is on now.
#[inline]
pub(crate) fn holds(bit: u16) -> bool {
    NOW.load(Relaxed) & bit != 0
}

/// Whether the card's time tells draws apart by program now ([`NAMED`]): always, unless their order goes round.
#[inline]
pub(crate) fn draws_named() -> bool {
    DRAWS_NAMED.load(Relaxed)
}

/// [`draws_named`] in a step of `state` that has lasted `lasted`, where `levers` go round.
fn names_draws(levers: &[u16], state: u16, lasted: Duration) -> bool {
    !levers.contains(&ORDER) || (state & ORDER == 0 && lasted < NAMED)
}

/// The state now, while the cycle runs and past its step's first part.
pub(crate) fn counted_state() -> Option<u16> {
    (RUNS.load(Relaxed) && SETTLED.load(Relaxed)).then(|| NOW.load(Relaxed))
}

/// The switches on now (all bits while no cycle runs).
pub(crate) fn told() -> u16 {
    NOW.load(Relaxed)
}

/// How long the step has lasted at `now`.
pub(crate) fn lasted(now: Instant) -> Duration {
    let cycle = CYCLE.lock().unwrap_or_else(|e| e.into_inner());
    cycle.as_ref().map_or(Duration::ZERO, |c| now.saturating_duration_since(c.since))
}

/// Whether the cycle runs.
pub(crate) fn runs() -> bool {
    RUNS.load(Relaxed)
}

/// The frames of each state since the last call.
pub(crate) fn take_frames() -> [u64; STATES] {
    std::array::from_fn(|i| FRAMES[i].swap(0, Relaxed))
}

/// A walk round the combinations of `levers`.
struct Walk {
    levers: Vec<u16>,
    seed: u64,
    /// The levers as this round changes them: the first every other step, the next every fourth, and so on.
    order: Vec<u16>,
    /// Steps done of this round.
    at: usize,
    state: u16,
}

impl Walk {
    /// `held`: the switches set on that do not go round. Their bits are in
    /// every state: [`holds`] looks at the state alone, and one left out of it
    /// would be off all run long.
    fn new(levers: Vec<u16>, held: u16, seed: u64) -> Walk {
        let state = levers.iter().fold(held, |all, &bit| all | bit);
        let mut walk = Walk { order: levers.clone(), levers, seed, at: 0, state };
        walk.shuffle();
        walk
    }

    fn shuffle(&mut self) {
        self.order.clone_from(&self.levers);
        for i in (1..self.order.len()).rev() {
            // xorshift64
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 7;
            self.seed ^= self.seed << 17;
            self.order.swap(i, ((self.seed >> 32) % (i as u64 + 1)) as usize);
        }
    }

    /// The next state: one lever changed (a Gray code, whose last step comes back to where it began).
    fn step(&mut self) -> u16 {
        let round = 1usize << self.order.len();
        self.at += 1;
        let which = (self.at.trailing_zeros() as usize).min(self.order.len() - 1);
        self.state ^= self.order[which];
        if self.at == round {
            self.at = 0;
            self.shuffle();
        }
        self.state
    }
}

struct Cycle {
    walk: Walk,
    step: Duration,
    since: Instant,
    steps: u64,
    /// The frame time file's row the step began at.
    row: Option<u64>,
}

static CYCLE: Mutex<Option<Cycle>> = Mutex::new(None);

/// The step's length, if the cycle is asked for.
fn asked() -> Option<Duration> {
    static ASKED: OnceLock<Option<Duration>> = OnceLock::new();
    *ASKED.get_or_init(|| parse(std::env::var("HLE_TRIAL_CYCLE").ok().as_deref()))
}

/// The switches set on for the run.
fn set() -> u16 {
    [
        (DEFER, crate::list::thin_always()),
        (LIGHT, crate::draw::light_tables_set()),
        (TOGETHER, crate::host::ahead_together_set()),
        (SPREAD, crate::draw::heap_pass_spread_set()),
        (EARLY, crate::host::objects_early_set()),
        (LEAN, crate::draw::heap_hold_once_set() || crate::lean::set() || crate::list::thin_reuse_set() || crate::tablefill::one_read_set()),
        (BEHIND, crate::list::thin_on() && crate::turns::behind_set()),
        (HOT, crate::draw::words_at_bind_set() || (crate::list::thin_on() && crate::hottables::set())),
        (ORDER, crate::list::thin_on() && crate::list::thin_orders()),
    ]
    .into_iter()
    .fold(0, |all, (bit, on)| if on { all | bit } else { all })
}

/// Of the switches in `set`, those that go round where `only` may, and the rest.
fn parted(set: u16, only: u16) -> (Vec<u16>, u16) {
    let levers: Vec<u16> = NAMES.iter().map(|&(_, bit)| bit).filter(|bit| set & only & bit != 0).collect();
    (levers, set & !only)
}

/// At each present, after its row of the frame time file is written.
pub(crate) fn presented(now: Instant) {
    let Some(step) = asked() else { return };
    let mut cycle = CYCLE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = cycle.as_mut() else {
        let asked = std::env::var("HLE_TRIAL_ONLY").ok();
        let (only, unknown) = only(asked.as_deref());
        if !unknown.is_empty() {
            tracing::warn!(
                unknown = unknown.join(","),
                known = names(u16::MAX),
                "trial cycle: HLE_TRIAL_ONLY names switches it does not know; they are left out"
            );
        }
        let (levers, held) = parted(set(), only);
        let goes = |bit: u16| levers.contains(&bit);
        // (The readers of a run count the switches of `state:` and the true and false after it.)
        tracing::info!(
            step_ms = step.as_millis() as u64,
            not_counted_ms = SETTLE.as_millis() as u64,
            defer_lists = goes(DEFER),
            light_tables = goes(LIGHT),
            ahead_together = goes(TOGETHER),
            heap_pass_spread = goes(SPREAD),
            objects_early = goes(EARLY),
            lean = goes(LEAN),
            behind = goes(BEHIND),
            hot = goes(HOT),
            order = goes(ORDER),
            held = names(held),
            "trial cycle: switches go on and off by themselves, one a step (HLE_TRIAL_CYCLE), those in `held` stay on; \
             state: 1 deferred lists, 2 light tables, 4 sends together, 8 heap pass spread, 16 objects early, 32 lean \
             lists, 64 translators behind, 256 hot tables, 512 draws in order"
        );
        if levers.is_empty() {
            tracing::warn!("trial cycle: none of the switches it changes is on: nothing changes");
        }
        if levers.contains(&ORDER) && crate::cardzones::times() {
            tracing::info!(
                "trial cycle: draws are timed by program (HLE_CARD_TIMES) only in the first {} ms of the steps in the \
                 title's order, which are not counted (such timestamps cost the two orders differently); by their \
                 targets in the rest",
                NAMED.as_millis()
            );
        }
        let walk = Walk::new(levers, held, SEED);
        DRAWS_NAMED.store(names_draws(&walk.levers, walk.state, Duration::ZERO), Relaxed);
        NOW.store(walk.state, Relaxed);
        RUNS.store(!walk.levers.is_empty(), Relaxed);
        *cycle = Some(Cycle { walk, step, since: now, steps: 0, row: crate::frametimes::rows() });
        return;
    };
    if c.walk.levers.is_empty() {
        return;
    }
    let lasted = now.saturating_duration_since(c.since);
    DRAWS_NAMED.store(names_draws(&c.walk.levers, c.walk.state, lasted), Relaxed);
    if lasted >= SETTLE {
        if SETTLED.swap(true, Relaxed) {
            FRAMES[usize::from(c.walk.state) % STATES].fetch_add(1, Relaxed);
        }
    }
    if lasted < c.step {
        return;
    }
    let row = crate::frametimes::rows();
    let na = |r: Option<u64>| r.map_or("na".to_owned(), |r| r.to_string());
    // The fixed form its reader parses. (The book has the same by frame.)
    tracing::info!(
        "trial cycle: step={} state={} first_frame={} last_frame={} ms={:.0}",
        c.steps,
        c.walk.state,
        na(c.row),
        na(row.map(|r| r.saturating_sub(1))),
        lasted.as_secs_f64() * 1e3
    );
    let state = c.walk.step();
    c.steps += 1;
    (c.since, c.row) = (now, row);
    SETTLED.store(false, Relaxed);
    DRAWS_NAMED.store(names_draws(&c.walk.levers, state, Duration::ZERO), Relaxed);
    NOW.store(state, Relaxed);
    if c.walk.levers.contains(&DEFER) {
        crate::list::thin_defer(state & DEFER != 0);
    }
    if c.walk.levers.contains(&BEHIND) {
        crate::turns::lists_relevel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_given_milliseconds_and_never_too_short() {
        for off in [None, Some(""), Some("0"), Some("x"), Some("-3")] {
            assert_eq!(parse(off), None, "{off:?}");
        }
        assert_eq!(parse(Some(" 2000 ")), Some(Duration::from_secs(2)));
        assert_eq!(parse(Some("5")), Some(Duration::from_millis(LEAST_MS)));
        assert!(Duration::from_millis(LEAST_MS) >= 2 * SETTLE);
    }

    #[test]
    fn draws_are_timed_by_program_only_where_nothing_is_counted() {
        let ms = Duration::from_millis;
        // Their order does not go round: as with no cycle.
        assert!(names_draws(&[SPREAD, HOT], SPREAD, ms(1900)) && names_draws(&[], u16::MAX, ms(0)));
        let levers = [HOT, ORDER];
        assert!(names_draws(&levers, HOT, ms(0)) && names_draws(&levers, 0, NAMED - ms(1)));
        assert!(!names_draws(&levers, HOT, NAMED) && !names_draws(&levers, HOT | ORDER, ms(0)));
        // A frame counted may hold lists of the three before it.
        assert!(NAMED + ms(3 * 50) <= SETTLE);
    }

    #[test]
    fn a_round_has_every_state_once_and_changes_one_switch_a_step() {
        for levers in [vec![LIGHT], vec![DEFER, TOGETHER], vec![DEFER, LIGHT, TOGETHER], vec![SPREAD, EARLY]] {
            let round = 1usize << levers.len();
            let mask = levers.iter().fold(0, |a, b| a | b);
            let mut walk = Walk::new(levers.clone(), 0, SEED);
            assert_eq!(walk.state, mask, "all on, as set, at the start");
            for _ in 0..50 {
                let mut seen = Vec::new();
                for _ in 0..round {
                    let before = walk.state;
                    let after = walk.step();
                    assert_eq!((before ^ after).count_ones(), 1);
                    assert_eq!(after & !mask, 0);
                    seen.push(after);
                }
                seen.sort_unstable();
                seen.dedup();
                assert_eq!(seen.len(), round);
            }
        }
    }

    #[test]
    fn every_switch_is_the_one_changed_most_in_some_round() {
        let mut walk = Walk::new(vec![DEFER, LIGHT, TOGETHER], 0, SEED);
        let mut first = std::collections::HashSet::new();
        for _ in 0..60 {
            first.insert(walk.order[0]);
            for _ in 0..1 << 3 {
                walk.step();
            }
        }
        assert_eq!(first.len(), 3);
    }

    /// A switch set on and left out of the round is on in every state (it is what [`holds`]
    /// looks at, what the frames are counted by and what each step's line says), the ones that go
    /// round are on half of the time, and one that is not set on never is.
    #[test]
    fn a_switch_left_out_of_the_round_stays_on_all_run_long() {
        let on = DEFER | TOGETHER | SPREAD | EARLY;
        let (bits, unknown) = only(Some("spread, Early"));
        assert!(unknown.is_empty());
        let (levers, held) = parted(on, bits);
        assert_eq!((levers.clone(), held), (vec![SPREAD, EARLY], DEFER | TOGETHER));
        let mut walk = Walk::new(levers, held, SEED);
        assert_eq!(walk.state, on, "all on, as set, at the start");
        let (mut spread, mut early, mut seen) = (0, 0, std::collections::BTreeSet::new());
        for _ in 0..400 {
            let state = walk.step();
            assert_eq!((state & held, state & LIGHT), (held, 0));
            assert!(usize::from(state) < STATES);
            spread += u32::from(state & SPREAD != 0);
            early += u32::from(state & EARLY != 0);
            seen.insert(state);
        }
        assert_eq!((spread, early), (200, 200));
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), [5, 13, 21, 29]);
        // Three at a time: every one of the eight states, each as often.
        let (bits, _) = only(Some("spread+early+lean"));
        let (levers, held) = parted(on | LEAN, bits);
        let mut walk = Walk::new(levers, held, SEED);
        let mut seen = std::collections::BTreeMap::new();
        for _ in 0..800 {
            *seen.entry(walk.step()).or_insert(0) += 1;
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), [5, 13, 21, 29, 37, 45, 53, 61].map(|state| (state, 100)));
    }

    #[test]
    fn without_a_choice_all_that_are_on_go_round() {
        for none in [None, Some(""), Some(" , ")] {
            assert_eq!(only(none), (u16::MAX, vec![]));
        }
        assert_eq!(parted(DEFER | EARLY, u16::MAX), (vec![DEFER, EARLY], 0));
        assert_eq!(only(Some("spread+sprae")), (SPREAD, vec!["sprae"]));
        // A name that is not one never lets the rest go round in its place.
        assert_eq!(only(Some("sprae")), (0, vec!["sprae"]));
        assert_eq!(parted(DEFER | SPREAD, 0), (vec![], DEFER | SPREAD));
        assert_eq!((names(SPREAD | EARLY), names(0)), ("spread,early".to_owned(), "none".to_owned()));
    }

    /// The frame book writes 255 while no cycle runs.
    #[test]
    fn no_state_is_the_number_of_no_cycle() {
        let every = NAMES.iter().fold(0, |all, &(_, bit)| all | bit);
        assert_ne!(every & 255, 255);
        assert!(usize::from(every) < STATES);
        assert_eq!(every.count_ones() as usize, NAMES.len());
    }

    #[test]
    fn with_no_cycle_a_switch_set_on_is_on() {
        for (_, bit) in NAMES {
            assert!(holds(bit));
        }
        // A bit each: the readers of a run know the switches by them.
        assert_eq!(NAMES.map(|(_, bit)| bit), [1, 2, 4, 8, 16, 32, 64, 256, 512]);
        assert_eq!(counted_state(), None);
    }
}
