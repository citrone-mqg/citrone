//! The host's pads read when they are used, beside the poll thread's reads
//! every 8 ms ([`super::POLL`]).
//!
//! `HLE_PAD_FRESH=1` (off by default): when the title asks for a pad's
//! current reading, which it does once a frame, the host is asked first if
//! it was last asked over [`LEAST_US`] ago. The title then gets the pad as
//! it is at that moment, not as it was up to a poll before (4.3 ms in the
//! middle, 8.9 at worst, measured in play). `crate::stickhook` reads the
//! pad the same way for the view, whether this switch is on or not.
//!
//! Such a read makes new readings of pads the title knows, and nothing
//! else. What comes and goes (with the callbacks that tell the title), the
//! keyboard, the mouse and the settings menu stay the poll's: a pad that is
//! new or gone, and the buttons that open the menu, wait for it.
//!
//! A read waits for nothing: while the poll is at its own, or the thread
//! that looks for new pads is asking about the empty slots (which keeps
//! XInput from answering), none is made, and the title gets the last one
//! made, recorded by the poll or not yet. Like the poll's it asks about no
//! empty slot, which can take the host up to 67 ms, but for the one request
//! that finds a pad gone.

use std::sync::{LazyLock, Mutex, TryLockError};
use std::time::Instant;

use super::stats::Samples;
use super::{
    Device, DEVICES, HUB, Hub, PADS, PadState, PadsRead, State, Value, lock, menu_poll_state, now, with_keys,
};

/// The host is not asked again within this time (microseconds).
const LEAST_US: u64 = 1_000;

fn switched_on(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// Whether the title's own requests read the pad again: `HLE_PAD_FRESH=1`.
pub(super) fn on() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| switched_on(std::env::var("HLE_PAD_FRESH").ok().as_deref()));
    *ON
}

/// Whether the host, last asked at `at`, is asked again at `now`.
fn due(now: u64, at: u64) -> bool {
    now.saturating_sub(at) >= LEAST_US
}

/// A stick of `pad` as the title keeps it: x, and y counted down.
fn title_stick(pad: &PadState, left: bool) -> [f32; 2] {
    if left { [pad.left_x, -pad.left_y] } else { [pad.right_x, -pad.right_y] }
}

impl Hub {
    /// Gives the title the host's pads as they are now: reads them, unless
    /// they were read just before or the host is busy.
    pub(super) fn refresh(&self) {
        let latest = *lock(&self.latest);
        if due(now(), latest.at) {
            self.read_again();
        } else {
            self.record(latest);
        }
    }

    /// The read of [`Hub::refresh`]; whether the title got anything newer.
    fn read_again(&self) -> bool {
        let source = match self.source.try_lock() {
            Ok(source) => Some(source),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        let Some(mut source) = source.filter(|source| !source.busy()) else {
            counted(|t| t.busy += 1);
            // (Let go of before the state is taken.)
            let latest = *lock(&self.latest);
            return self.record(latest);
        };
        let asked = Instant::now();
        let read = self.read_pads(&mut **source);
        drop(source);
        counted(|t| t.took.add_duration(asked.elapsed()));
        self.record(read)
    }

    /// Gives the title the pads of `read`, unless it has those or later
    /// ones; whether it did.
    fn record(&self, read: PadsRead) -> bool {
        // The poll decides who gets the buttons that open the settings menu.
        let opens_menu = menu_poll_state(&read.pads, &[]).0 & crate::settings::TOGGLE != 0;
        if opens_menu || hle_gpu::pipeline::holding_input() {
            return false;
        }
        self.state().refresh(&self.devices, read)
    }
}

impl State {
    /// Records `read`, which no poll has recorded: new readings of the pads
    /// the title knows, with what the keys and the mouse gave them at the
    /// last poll. Whether it was recorded: a later read stands, and while
    /// the title gets no input nothing changes.
    fn refresh(&mut self, devices: &[Device; DEVICES], read: PadsRead) -> bool {
        if self.blocked || read.number <= self.read.number {
            return false;
        }
        self.read = read;
        let now = now();
        let mut events = Vec::new();
        for (slot, pad) in read.pads.into_iter().enumerate() {
            if let Some(pad) = pad
                && self.slots[slot].connected
            {
                let pad = with_keys(pad, &self.typed[slot]);
                self.update(devices, slot, Some(Value::Pad(pad)), now, &mut events);
            }
        }
        debug_assert!(events.is_empty(), "a pad came or went between two polls");
        true
    }

    /// The host slot, `first` before the others, one of whose last readings
    /// had the stick exactly at `raw` (as [`title_stick`]).
    fn slot_of(&self, raw: [f32; 2], left: bool, first: usize) -> Option<usize> {
        let had = |slot: &usize| {
            self.slots[*slot].connected
                && self.slots[*slot].history.iter().rev().any(|r| match &r.value {
                    Value::Pad(pad) => title_stick(pad, left) == raw,
                    Value::Keys(_) => false,
                })
        };
        std::iter::once(first).filter(|&slot| slot < PADS).chain(0..PADS).find(had)
    }

    /// The stick in the newest reading of `slot`; `None` while the title
    /// gets nothing from it.
    fn stick(&self, slot: usize, left: bool) -> Option<Stick> {
        if self.blocked || !self.slots[slot].connected {
            return None;
        }
        match &self.slots[slot].history.back()?.value {
            Value::Pad(pad) => Some(Stick {
                raw: title_stick(pad, left),
                newer_us: self.read.at.saturating_sub(self.given[slot]),
            }),
            Value::Keys(_) => None,
        }
    }
}

/// A stick of a host pad as it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stick {
    /// Its position before any dead zone, as the title keeps it: x, and y
    /// counted down, each -1 to 1.
    pub(crate) raw: [f32; 2],
    /// How much later the pad was read than for the current reading the
    /// title got last (microseconds).
    pub(crate) newer_us: u64,
}

/// The host slot of the pad whose stick the title has at `raw`: one of its
/// last readings had exactly that. `first` is asked before the others.
pub(crate) fn slot_of(raw: [f32; 2], left: bool, first: usize) -> Option<usize> {
    HUB.state().slot_of(raw, left, first)
}

/// The left or right stick of the pad in host slot `slot`, read now (see
/// [`Hub::refresh`]); `None` while the title gets no input from it.
pub(crate) fn stick_now(slot: usize, left: bool) -> Option<Stick> {
    HUB.refresh();
    HUB.state().stick(slot, left)
}

/// What the trial line counts since the last one (`HLE_TRIAL_LOG=1`).
#[derive(Default)]
struct Trial {
    /// How old the pad's state was in the current pad readings the title
    /// got (microseconds), and how old it would have been with the poll's
    /// reads alone.
    age: Samples,
    age_polled: Samples,
    /// Reads made beside the poll's: how long they took; those not made
    /// because the host was busy.
    took: Samples,
    busy: u64,
}

static TRIAL: LazyLock<Mutex<Trial>> = LazyLock::new(Mutex::default);

fn counted(count: impl FnOnce(&mut Trial)) {
    if hle_core::logging::trial_log() {
        count(&mut lock(&TRIAL));
    }
}

/// The title got a current pad reading of a state read at `at`; the poll
/// read the pads last at `polled`.
pub(super) fn handed(at: u64, polled: u64) {
    counted(|t| {
        let now = now();
        t.age.add(now.saturating_sub(at));
        t.age_polled.add(now.saturating_sub(polled));
    });
}

/// The trial's line (`hle_gpu::on_every_report`).
pub(super) fn report() {
    let mut t = lock(&TRIAL);
    let t = &mut *t;
    if t.age.count() == 0 {
        return;
    }
    tracing::info!(
        "pad read when the title asks (HLE_PAD_FRESH {}): {} pad readings given to the title, their state {} ms old \
         (median/worst; {} with the poll's reads alone); {} reads of the host beside the poll's, for this and for the \
         view, {} ms each, {} left out because the host was busy",
        if on() { "on" } else { "off" },
        t.age.count(),
        t.age.ms(),
        t.age_polled.ms(),
        t.took.count(),
        t.took.ms(),
        std::mem::take(&mut t.busy),
    );
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, MutexGuard};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    use super::super::{
        A, GAMEPAD_KIND, KeyState, MENU, POLLING_TESTS, Reading, Rumbler, S_OK, Source, VIEW, current_reading,
    };
    use super::*;

    /// A host whose pads the test sets, and how often it was read.
    #[derive(Clone, Default)]
    struct Fake {
        pads: Arc<Mutex<[Option<PadState>; PADS]>>,
        reads: Arc<AtomicU64>,
        busy: Arc<AtomicBool>,
        /// The hub the title asks while this host is asked about the keys,
        /// and what it got for slot 0.
        asks: Arc<Mutex<Option<&'static Hub>>>,
        got: Arc<Mutex<Vec<Option<PadState>>>>,
    }

    impl Source for Fake {
        fn pad(&mut self, slot: usize) -> Option<PadState> {
            if slot == 0 {
                self.reads.fetch_add(1, Ordering::Relaxed);
            }
            lock(&self.pads)[slot]
        }
        fn keys(&mut self) -> Vec<KeyState> {
            if let Some(hub) = *lock(&self.asks) {
                hub.refresh();
                lock(&self.got).push(asked(hub, 0));
            }
            Vec::new()
        }
        fn busy(&self) -> bool {
            self.busy.load(Ordering::Relaxed)
        }
        fn rumbler(&self) -> Rumbler {
            Box::new(|_, _, _| {})
        }
    }

    impl Fake {
        fn set(&self, slot: usize, pad: Option<PadState>) {
            lock(&self.pads)[slot] = pad;
        }
    }

    fn turned(x: f32, y: f32) -> PadState {
        PadState { right_x: x, right_y: y, ..Default::default() }
    }

    /// A hub polled once with `pad` in slot 0, and what keeps the other
    /// tests off what its polls read.
    fn hub(pad: PadState) -> (MutexGuard<'static, ()>, &'static Hub, Fake) {
        let alone = lock(&POLLING_TESTS);
        let fake = Fake::default();
        fake.set(0, Some(pad));
        let hub = Hub::new(Box::new(fake.clone()));
        hub.poll();
        (alone, hub, fake)
    }

    /// What the title's request for `slot`'s current reading gives.
    fn asked(hub: &'static Hub, slot: usize) -> Option<PadState> {
        let mut out = std::ptr::null();
        if current_reading(&hub.object, GAMEPAD_KIND, &hub.devices[slot], &mut out) != S_OK {
            return None;
        }
        // SAFETY: a reading the hub just gave us a reference to.
        let reading = unsafe { &*out.cast::<Reading>() };
        let pad = match &reading.value {
            Value::Pad(pad) => Some(*pad),
            Value::Keys(_) => None,
        };
        super::super::reading_release(reading);
        pad
    }

    #[test]
    fn the_host_is_asked_again_only_after_a_while() {
        assert!(!due(5_000, 5_000));
        assert!(!due(5_999, 5_000));
        assert!(due(6_000, 5_000));
        // A read recorded later than `now` was taken: just read.
        assert!(!due(5_000, 5_400));
        assert!(switched_on(Some(" 1 ")));
        assert!(!switched_on(Some("0")) && !switched_on(Some("yes")) && !switched_on(None));
    }

    #[test]
    fn a_read_between_two_polls_shows_the_title_the_pad_as_it_is() {
        let (_alone, hub, fake) = hub(turned(0.0, 0.0));
        fake.set(0, Some(turned(0.5, 0.25)));
        assert_eq!(asked(hub, 0), Some(turned(0.0, 0.0)));
        assert!(hub.read_again());
        assert_eq!(asked(hub, 0), Some(turned(0.5, 0.25)));
        // The next poll finds the same state and makes no second reading of it.
        let made = hub.state().slots[0].sequence;
        hub.poll();
        assert_eq!(hub.state().slots[0].sequence, made);
    }

    #[test]
    fn a_pad_that_comes_or_goes_waits_for_the_poll() {
        let (_alone, hub, fake) = hub(turned(0.5, 0.0));
        fake.set(1, Some(turned(0.0, 1.0)));
        assert!(hub.read_again());
        assert!(!hub.state().slots[1].connected);
        assert_eq!(asked(hub, 1), None);
        hub.poll();
        assert_eq!(asked(hub, 1), Some(turned(0.0, 1.0)));
        fake.set(0, None);
        assert!(hub.read_again());
        // Still there for the title, at its last state.
        assert_eq!(asked(hub, 0), Some(turned(0.5, 0.0)));
        hub.poll();
        assert_eq!(asked(hub, 0), None);
    }

    #[test]
    fn the_buttons_that_open_the_menu_wait_for_the_poll() {
        let (_alone, hub, fake) = hub(PadState { buttons: VIEW, ..Default::default() });
        fake.set(0, Some(PadState { buttons: VIEW | MENU, ..Default::default() }));
        assert!(!hub.read_again());
        assert_eq!(asked(hub, 0).unwrap().buttons, VIEW);
        // Nor from a poll that has not come to deciding it yet.
        hub.read_pads(&mut **lock(&hub.source));
        hub.refresh();
        assert_eq!(asked(hub, 0).unwrap().buttons, VIEW);
    }

    #[test]
    fn while_the_title_gets_no_input_a_read_gives_it_none() {
        let (_alone, hub, fake) = hub(turned(0.0, 0.0));
        hub.state().blocked = true;
        fake.set(0, Some(PadState { buttons: A, ..turned(1.0, 0.0) }));
        assert!(!hub.read_again());
        assert_eq!(asked(hub, 0), Some(turned(0.0, 0.0)));
        assert_eq!(hub.state().stick(0, false), None);
    }

    #[test]
    fn a_read_does_not_wait_for_the_polls_own() {
        let (_alone, hub, fake) = hub(turned(0.0, 0.0));
        fake.set(0, Some(turned(1.0, 0.0)));
        let source = lock(&hub.source);
        let recorded = std::thread::scope(|s| s.spawn(|| hub.read_again()).join().unwrap());
        assert!(!recorded);
        drop(source);
        assert_eq!(asked(hub, 0), Some(turned(0.0, 0.0)));
        assert_eq!(fake.reads.load(Ordering::Relaxed), 1);
        // Nor for anything else the host has under way.
        fake.busy.store(true, Ordering::Relaxed);
        assert!(!hub.read_again());
        assert_eq!(fake.reads.load(Ordering::Relaxed), 1);
        fake.busy.store(false, Ordering::Relaxed);
        assert!(hub.read_again());
        assert_eq!(asked(hub, 0), Some(turned(1.0, 0.0)));
    }

    #[test]
    fn a_request_while_the_poll_asks_about_the_keys_gets_the_pads_it_read() {
        let (_alone, hub, fake) = hub(turned(0.0, 0.0));
        *lock(&fake.asks) = Some(hub);
        fake.set(0, Some(turned(0.5, 0.0)));
        hub.poll();
        assert_eq!(*lock(&fake.got), [Some(turned(0.5, 0.0))]);
        // The poll records the same read, and makes no second reading of it.
        assert_eq!((asked(hub, 0), hub.state().slots[0].sequence), (Some(turned(0.5, 0.0)), 2));
    }

    #[test]
    fn a_poll_that_was_overtaken_brings_no_older_state_back() {
        let (_alone, hub, fake) = hub(turned(0.1, 0.0));
        // The poll has read the pad, but not recorded it yet ...
        let late = hub.read_pads(&mut **lock(&hub.source));
        // ... when the pad moves and is read for the title.
        fake.set(0, Some(turned(0.9, 0.0)));
        fake.set(2, Some(turned(0.0, 0.3)));
        assert!(hub.read_again());
        let events = hub.state().poll(&hub.devices, late, Vec::new(), false);
        assert!(events.is_empty());
        assert_eq!(asked(hub, 0), Some(turned(0.9, 0.0)));
        // The pad the later read found is there from this poll on.
        assert_eq!(asked(hub, 2), Some(turned(0.0, 0.3)));
        // And the other way round: an older read changes nothing.
        fake.set(0, Some(turned(0.2, 0.0)));
        let old = hub.read_pads(&mut **lock(&hub.source));
        fake.set(0, Some(turned(0.3, 0.0)));
        hub.poll();
        assert!(!hub.state().refresh(&hub.devices, old));
        assert_eq!(asked(hub, 0), Some(turned(0.3, 0.0)));
    }

    #[test]
    fn the_keys_of_the_last_poll_stay_on_top_of_the_pad() {
        let (_alone, hub, fake) = hub(turned(0.0, 0.0));
        hub.state().typed[0] = PadState { buttons: A, right_x: -1.0, ..Default::default() };
        fake.set(0, Some(PadState { buttons: VIEW, ..turned(0.4, 0.2) }));
        assert!(hub.read_again());
        assert_eq!(asked(hub, 0), Some(PadState { buttons: A | VIEW, ..turned(-1.0, 0.2) }));
    }

    #[test]
    fn a_stick_is_found_by_its_exact_position_and_read_as_the_title_keeps_it() {
        let (_alone, hub, fake) = hub(turned(0.25, 0.5));
        fake.set(1, Some(PadState { left_x: 0.75, left_y: -0.5, ..Default::default() }));
        hub.poll();
        fake.set(0, Some(turned(0.3, 0.6)));
        hub.poll();
        let state = hub.state();
        // An earlier reading still names its pad; y is counted down.
        assert_eq!(state.slot_of([0.25, -0.5], false, 0), Some(0));
        assert_eq!(state.slot_of([0.3, -0.6], false, 3), Some(0));
        assert_eq!(state.slot_of([0.75, 0.5], true, 0), Some(1));
        assert_eq!(state.slot_of([0.25, 0.5], false, 0), None);
        // Both sticks at rest: the slot asked for first.
        assert_eq!(state.slot_of([0.0, 0.0], true, 0), Some(0));
        assert_eq!(state.slot_of([0.0, 0.0], false, 1), Some(1));
        assert_eq!(state.slot_of([0.0, 0.0], true, 9), Some(0));
        assert_eq!(state.stick(0, false).unwrap().raw, [0.3, -0.6]);
        assert_eq!(state.stick(1, true).unwrap().raw, [0.75, 0.5]);
        assert_eq!(state.stick(2, true), None);
    }

    #[test]
    fn a_stick_read_now_is_newer_than_the_titles_by_the_time_between_the_reads() {
        let (_alone, hub, fake) = hub(turned(0.0, 0.0));
        assert_eq!(asked(hub, 0), Some(turned(0.0, 0.0)));
        assert_eq!(hub.state().stick(0, false).unwrap().newer_us, 0);
        let given = hub.state().given[0];
        std::thread::sleep(std::time::Duration::from_millis(3));
        fake.set(0, Some(turned(0.5, 0.0)));
        assert!(hub.read_again());
        let state = hub.state();
        let stick = state.stick(0, false).unwrap();
        assert_eq!(stick.raw, [0.5, 0.0]);
        assert_eq!(stick.newer_us, state.read.at - given);
        assert!(stick.newer_us >= 3_000, "{}", stick.newer_us);
    }
}
