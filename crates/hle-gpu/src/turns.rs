//! Whose turn it is on a processor, when more threads are ready than there
//! are processors.
//!
//! In the city every processor of a 12-core CPU is in use most of the time.
//! In a trace there (2026-12-11, Ryzen 9 5900X, 48 s of driving) the threads
//! the frame was waiting for stood ready without a processor for ~87 ms of
//! each second: behind the title's 14 job threads, which run at `HIGHEST`,
//! and behind other programs, which used three processors on average (one of them a tool of the recording). Three groups of
//! threads stood there below the job threads although the frame waits for
//! them: the one that installs streamed resources (`crate::pieces::installing`),
//! those that record lists (`HLE_OPT_RECORD_PRIORITY`), and ours that
//! translate what those recorded ([`translator`]).

/// Whether a switch that is on by default was not turned off.
fn on_unless_off(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// Whether a switch that is off by default was turned on.
fn off_unless_on(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// Called first by each thread of ours that translates the title's lists:
/// raises it to the level `HLE_LIST_PRIORITY` says ([`list_level`]):
/// `THREAD_PRIORITY_HIGHEST` by default, `above` for
/// `THREAD_PRIORITY_ABOVE_NORMAL`, `0` leaves it at normal.
///
/// When the title's own threads translate (`HLE_DEFER_LISTS=auto` tries
/// both), the same work runs at the level of its recording or submitting
/// threads. At normal, the threads that took it over stood ready behind the
/// job threads (690 ms of each second over the eight of them in the trace),
/// and the submission, which waits for them, translated in their place two
/// recordings of three it waited for (a run's log, 2026-12-14).
///
/// At HIGHEST they stand level with the title's job threads and take their
/// turns: in one trace of a city scene the job threads stood ready
/// 17.7 ms of each frame with them at HIGHEST and 3.3 ms with them at
/// normal. `above` is between: below the job threads (+2), above the
/// recording (0) and drawing (-1) threads. Whether a level makes frames
/// shorter is not proven: separate runs differ by some 5 ms either way with
/// nothing changed (2026-12-19); `HLE_LIST_PRIORITY_CYCLE`
/// ([`crate::prioritycycle`]) compares them within one run.
///
/// With `HLE_CORES=split` the drawing half has 12 processors for 18 threads:
/// eight that record, eight of these, the drawing one and the submitting one.
/// With `HLE_OPT_RECORD_PRIORITY=1` all stand at HIGHEST, and one that records
/// and wakes waits until another's turn ends, 2 to 10 ms, a translator's as a
/// rule. The frame waits for what records; what these make is wanted by the
/// card only. `above` puts them one step behind, and them alone: the helpers of
/// a heap pass and the objects' threads stay at HIGHEST (the thread that leads
/// the pass is one of these and goes behind with them).
/// The switch `behind` of `crate::trialcycle` compares it within a run.
pub(crate) fn translator(first: bool) {
    let mut raised = awaited();
    if behind_set() {
        if let Some(runner) = Runner::of_this_thread() {
            // (Known first, then put at the level: a step of the cycle meanwhile finds it.)
            TRANSLATORS.lock().unwrap_or_else(|e| e.into_inner()).push(runner);
            raised = runner.put(lists_level);
        } else {
            tracing::warn!("deferred lists: a thread that translates stays at HIGHEST, Windows gave no handle to it");
        }
        if first && !crate::host::drawing_threads_placed() {
            tracing::warn!(
                "deferred lists: HLE_LIST_PRIORITY=above without HLE_CORES=split puts the threads that translate behind the title's fourteen job threads too"
            );
        }
    }
    if first {
        let level = if raised { lists_level().word() } else { "normal" };
        tracing::info!(raised, level, "deferred lists: the level of the threads that translate (HLE_LIST_PRIORITY)");
    }
}

/// The level `HLE_LIST_PRIORITY` gives the threads a submission waits for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ListLevel {
    /// `0` or `off`: left at normal.
    Normal,
    /// `above`: `THREAD_PRIORITY_ABOVE_NORMAL`.
    Above,
    /// Unset or anything else: `THREAD_PRIORITY_HIGHEST`, as the title's job threads.
    Highest,
}

impl ListLevel {
    fn from_setting(value: Option<&str>) -> ListLevel {
        match value.map(|v| v.trim().to_ascii_lowercase()) {
            Some(v) if v == "above" => ListLevel::Above,
            Some(v) if !on_unless_off(Some(&v)) => ListLevel::Normal,
            _ => ListLevel::Highest,
        }
    }

    fn word(self) -> &'static str {
        match self {
            ListLevel::Normal => "normal",
            ListLevel::Above => "above",
            ListLevel::Highest => "highest",
        }
    }
}

/// `HLE_LIST_PRIORITY`, read once.
pub(crate) fn list_level() -> ListLevel {
    static LEVEL: std::sync::OnceLock<ListLevel> = std::sync::OnceLock::new();
    *LEVEL.get_or_init(|| ListLevel::from_setting(std::env::var("HLE_LIST_PRIORITY").ok().as_deref()))
}

/// Raises the calling thread of ours, which a submission waits for, to the
/// level wanted now ([`wanted`]): whether it did. Called first by each such
/// thread: with `HLE_LIST_PRIORITY_CYCLE` it is known from then on, and
/// follows the phases. With `HLE_CORES=split` it is bound here too, beside the
/// title's drawing threads ([`crate::host::drawing_thread`]).
pub(crate) fn awaited() -> bool {
    crate::host::drawing_thread();
    // (With `HLE_KEEP_BOOST_CYCLE` only its boost follows the phases.)
    if crate::prioritycycle::boost_changes()
        && let Some(runner) = Runner::of_this_thread()
        && crate::prioritycycle::ours_unboosted()
    {
        runner.unboost();
    }
    if crate::prioritycycle::levels_change()
        && let Some(runner) = Runner::of_this_thread()
    {
        return runner.put_at_level();
    }
    let level = wanted();
    level != ListLevel::Normal && set_this_thread(level)
}

/// For a thread that called [`awaited`] first: to that level again, or (not
/// `up`) to normal while its switch is off for a step of `crate::trialcycle`.
pub(crate) fn awaited_again(up: bool) {
    set_this_thread(if up { wanted() } else { ListLevel::Normal });
}

/// The level now: the phase's with `HLE_LIST_PRIORITY_CYCLE`, else
/// `HLE_LIST_PRIORITY`'s, whose `above` is for the threads that translate alone
/// ([`lists_level`]).
fn wanted() -> ListLevel {
    use crate::prioritycycle::{levels_held, phase};
    level_of(phase().map(|p| p.highest()), levels_held(), list_level(), false)
}

/// The level now of a thread that translates: one step behind with
/// `HLE_LIST_PRIORITY=above` ([`behind_set`]), as long as `crate::trialcycle`
/// holds that switch.
fn lists_level() -> ListLevel {
    use crate::prioritycycle::{levels_held, phase};
    let behind = crate::trialcycle::holds(crate::trialcycle::BEHIND);
    level_of(phase().map(|p| p.highest()), levels_held(), list_level(), behind)
}

/// `phase`: whether a phase of `HLE_LIST_PRIORITY_CYCLE` is one at HIGHEST;
/// `held`: `HLE_LEVER_CYCLE` runs, which measures something else; `behind`: a
/// thread that may stand one step behind now.
fn level_of(phase: Option<bool>, held: bool, set: ListLevel, behind: bool) -> ListLevel {
    match phase {
        Some(true) => ListLevel::Highest,
        Some(false) => ListLevel::Above,
        None if held => ListLevel::Highest,
        None if set == ListLevel::Above && !behind => ListLevel::Highest,
        None => set,
    }
}

/// Whether the threads that translate stand one step behind those that record:
/// `HLE_LIST_PRIORITY=above`, and no cycle of `crate::prioritycycle` that sets
/// the levels itself.
pub(crate) fn behind_set() -> bool {
    list_level() == ListLevel::Above
        && !crate::prioritycycle::levels_change()
        && !crate::prioritycycle::levels_held()
}

/// The threads that translate, with [`behind_set`]: for [`lists_relevel`].
static TRANSLATORS: std::sync::Mutex<Vec<&'static Runner>> = std::sync::Mutex::new(Vec::new());

/// A step of `crate::trialcycle` turned `behind`: the threads that translate to
/// their level, none left raised by the boost.
pub(crate) fn lists_relevel() {
    for runner in TRANSLATORS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        runner.put(lists_level);
    }
}

#[cfg(windows)]
fn set_this_thread(level: ListLevel) -> bool {
    // SAFETY: the pseudo-handle of this thread.
    set_thread(unsafe { windows_sys::Win32::System::Threading::GetCurrentThread() } as usize, level)
}

#[cfg(windows)]
fn set_thread(handle: usize, level: ListLevel) -> bool {
    use windows_sys::Win32::System::Threading::{
        SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL,
    };
    let priority = match level {
        ListLevel::Normal => THREAD_PRIORITY_NORMAL,
        ListLevel::Above => THREAD_PRIORITY_ABOVE_NORMAL,
        ListLevel::Highest => THREAD_PRIORITY_HIGHEST,
    };
    // SAFETY: the pseudo-handle of this thread, or a runner's own, never closed.
    let done = unsafe { SetThreadPriority(handle as windows_sys::Win32::Foundation::HANDLE, priority) != 0 };
    if !done {
        crate::prioritycycle::SET_FAILED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    done
}

#[cfg(not(windows))]
fn set_this_thread(_level: ListLevel) -> bool {
    false
}

#[cfg(not(windows))]
fn set_thread(_handle: usize, _level: ListLevel) -> bool {
    false
}

/// This thread at `THREAD_PRIORITY_HIGHEST`, the level of the title's job
/// threads, until the guard goes: around a lock that threads the frame
/// waits for take too. One put off its processor inside keeps all of them
/// waiting for as long as it stands behind the job threads; at their level it
/// takes its turn with them, so that happens less, not never. A thread at that
/// level or above is left as it is; the level it had is given back, not a fixed one
/// (some callers run on threads of the title's).
#[must_use]
pub(crate) struct Raised(#[cfg_attr(not(windows), allow(dead_code))] Option<i32>);

/// [`Raised`], from now on.
pub(crate) fn raised() -> Raised {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
        };
        // SAFETY: the pseudo-handle of this thread. (An unreadable priority
        // is `i32::MAX`: left alone.)
        unsafe {
            let was = GetThreadPriority(GetCurrentThread());
            Raised(
                (was < THREAD_PRIORITY_HIGHEST && SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) != 0)
                    .then_some(was),
            )
        }
    }
    #[cfg(not(windows))]
    Raised(None)
}

#[cfg(windows)]
impl Drop for Raised {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
        if let Some(was) = self.0 {
            // SAFETY: the pseudo-handle of this thread: the guard is not sent to another (a caller's local).
            unsafe { SetThreadPriority(GetCurrentThread(), was) };
        }
    }
}

#[cfg(all(test, windows))]
mod raised_tests {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_HIGHEST,
        THREAD_PRIORITY_TIME_CRITICAL,
    };

    #[test]
    fn a_thread_goes_back_to_the_level_it_had() {
        // SAFETY: the pseudo-handle of this thread.
        let now = || unsafe { GetThreadPriority(GetCurrentThread()) };
        std::thread::spawn(move || {
            for was in [THREAD_PRIORITY_BELOW_NORMAL, 0, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL] {
                // SAFETY: as above.
                assert_ne!(unsafe { SetThreadPriority(GetCurrentThread(), was) }, 0);
                {
                    let _raised = super::raised();
                    assert_eq!(now(), was.max(THREAD_PRIORITY_HIGHEST));
                    // Raised twice: the inner one leaves it as it is.
                    drop(super::raised());
                    assert_eq!(now(), was.max(THREAD_PRIORITY_HIGHEST));
                }
                assert_eq!(now(), was);
            }
        })
        .join()
        .unwrap();
    }
}

/// The phase changed (`HLE_LIST_PRIORITY_CYCLE`): every known thread to its
/// level, none left raised by the boost.
pub(crate) fn relevel() {
    for runner in RUNNERS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        runner.put_at_level();
    }
}

/// Phase C of `HLE_KEEP_BOOST_CYCLE`: no known thread of ours is boosted by
/// Windows when it wakes.
pub(crate) fn unboost_ours() {
    for runner in RUNNERS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        runner.unboost();
    }
}

/// How many known threads of ours Windows says are without that boost.
pub(crate) fn unboosted_ours() -> usize {
    RUNNERS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|r| r.unboosted()).count()
}

/// `HLE_LIST_BOOST=1` (off; only with `HLE_LIST_PRIORITY=above`), or phase C
/// of `HLE_LIST_PRIORITY_CYCLE`: a thread of ours that translates a list a
/// submission waits for is raised to `THREAD_PRIORITY_HIGHEST` until it ends
/// that run of the list ([`Runner`]). Meant for scenes where the machine is
/// full and a translator would stand without a processor while the
/// submission waits for it; not proven to shorten frames (see
/// [`translator`]).
pub(crate) fn list_boost() -> bool {
    match crate::prioritycycle::phase() {
        Some(phase) => phase.boosts(),
        None => {
            !crate::prioritycycle::levels_held()
                && boost_set()
                && crate::trialcycle::holds(crate::trialcycle::BEHIND)
        }
    }
}

/// Whether [`list_boost`] can be on at some time of this run.
pub(crate) fn boost_possible() -> bool {
    crate::prioritycycle::levels_change() || (!crate::prioritycycle::levels_held() && boost_set())
}

fn boost_set() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let asked = off_unless_on(std::env::var("HLE_LIST_BOOST").ok().as_deref());
        let on = asked && list_level() == ListLevel::Above;
        if on {
            tracing::info!("deferred lists: a translator a submission waits for goes up to HIGHEST until its list's run ends (HLE_LIST_BOOST)");
        } else if asked {
            tracing::warn!("HLE_LIST_BOOST is only for HLE_LIST_PRIORITY=above; it stays off");
        }
        on
    })
}

/// The threads of ours with a [`Runner`], for [`relevel`].
static RUNNERS: std::sync::Mutex<Vec<&'static Runner>> = std::sync::Mutex::new(Vec::new());

/// A thread of ours a submission waits for, as another thread can set its
/// level: its own handle and whether the boost raised it. The level is
/// chosen and set under the lock, so the last one set is the one wanted.
pub(crate) struct Runner {
    handle: usize,
    raised: std::sync::Mutex<bool>,
}

impl Runner {
    /// The calling thread's, made at its first call and known to
    /// [`relevel`] (never freed: these threads live as long as the process).
    /// `None` if its handle could not be had.
    pub(crate) fn of_this_thread() -> Option<&'static Runner> {
        thread_local! {
            static MINE: std::cell::OnceCell<Option<&'static Runner>> = const { std::cell::OnceCell::new() };
        }
        MINE.with(|mine| {
            *mine.get_or_init(|| {
                let runner = Runner::for_this_thread();
                RUNNERS.lock().unwrap_or_else(|e| e.into_inner()).extend(runner);
                runner
            })
        })
    }

    #[cfg(windows)]
    fn for_this_thread() -> Option<&'static Runner> {
        use windows_sys::Win32::Foundation::DuplicateHandle;
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, GetCurrentThread, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_LIMITED_INFORMATION,
        };
        let mut handle = std::ptr::null_mut();
        // SAFETY: this thread's pseudo-handle duplicated into a real one of this process.
        let ok = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                GetCurrentThread(),
                GetCurrentProcess(),
                &mut handle,
                THREAD_SET_LIMITED_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION,
                0,
                0,
            )
        } != 0;
        ok.then(|| &*Box::leak(Box::new(Runner { handle: handle as usize, raised: std::sync::Mutex::new(false) })))
    }

    #[cfg(not(windows))]
    fn for_this_thread() -> Option<&'static Runner> {
        None
    }

    /// From another thread: raises it to HIGHEST unless it is raised
    /// already or the boost went off meanwhile; whether this call raised it.
    pub(crate) fn raise(&self) -> bool {
        let mut raised = self.raised.lock().unwrap_or_else(|e| e.into_inner());
        if *raised || !list_boost() || !set_thread(self.handle, ListLevel::Highest) {
            return false;
        }
        *raised = true;
        crate::prioritycycle::RAISED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        true
    }

    /// On the thread itself, one that translates, at the end of a run: back to
    /// the level wanted now if it was raised.
    pub(crate) fn lower_if_raised(&self) {
        let mut raised = self.raised.lock().unwrap_or_else(|e| e.into_inner());
        if std::mem::take(&mut *raised) {
            set_thread(self.handle, lists_level());
        }
    }

    /// Windows's own boost at a wake turned off for this thread.
    fn unboost(&self) {
        #[cfg(windows)]
        // SAFETY: the runner's own handle, never closed.
        if unsafe { windows_sys::Win32::System::Threading::SetThreadPriorityBoost(self.handle as _, 1) } == 0 {
            crate::prioritycycle::SET_FAILED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Whether Windows says that boost is off for this thread.
    fn unboosted(&self) -> bool {
        #[cfg(windows)]
        {
            let mut disabled = 0;
            // SAFETY: the runner's own handle, never closed, and a local to fill.
            unsafe {
                windows_sys::Win32::System::Threading::GetThreadPriorityBoost(self.handle as _, &mut disabled) != 0
                    && disabled != 0
            }
        }
        #[cfg(not(windows))]
        false
    }

    /// To the level wanted now, raised or not: whether that is above normal.
    fn put_at_level(&self) -> bool {
        self.put(wanted)
    }

    /// To the level `now` says, asked under the lock, raised or not: whether
    /// that is above normal.
    fn put(&self, now: fn() -> ListLevel) -> bool {
        let mut raised = self.raised.lock().unwrap_or_else(|e| e.into_inner());
        *raised = false;
        let level = now();
        set_thread(self.handle, level) && level != ListLevel::Normal
    }
}

#[cfg(test)]
#[test]
fn the_list_level_reads_above_and_keeps_its_default() {
    assert_eq!(ListLevel::from_setting(None), ListLevel::Highest);
    assert_eq!(ListLevel::from_setting(Some("1")), ListLevel::Highest);
    assert_eq!(ListLevel::from_setting(Some("on")), ListLevel::Highest);
    assert_eq!(ListLevel::from_setting(Some("0")), ListLevel::Normal);
    assert_eq!(ListLevel::from_setting(Some(" OFF ")), ListLevel::Normal);
    assert_eq!(ListLevel::from_setting(Some("above")), ListLevel::Above);
    assert_eq!(ListLevel::from_setting(Some(" Above ")), ListLevel::Above);
}

/// `above` moves the threads that translate and no other, for as long as the
/// trial cycle holds it; every other setting is the same for all.
#[cfg(test)]
#[test]
fn above_is_for_the_threads_that_translate_alone() {
    use ListLevel::{Above, Highest, Normal};
    assert_eq!(level_of(None, false, Above, true), Above);
    assert_eq!(level_of(None, false, Above, false), Highest);
    for behind in [true, false] {
        assert_eq!(level_of(None, false, Highest, behind), Highest);
        assert_eq!(level_of(None, false, Normal, behind), Normal);
        for set in [Normal, Above, Highest] {
            assert_eq!(level_of(None, true, set, behind), Highest, "held while another lever is measured");
            assert_eq!(level_of(Some(true), false, set, behind), Highest);
            assert_eq!(level_of(Some(false), false, set, behind), Above);
        }
    }
}

/// Whether the process is to stand ahead of other programs in play
/// (`HLE_PLAY_AHEAD_OF_OTHERS=1`; off).
fn ahead_of_others() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| off_unless_on(std::env::var("HLE_PLAY_AHEAD_OF_OTHERS").ok().as_deref()))
}

/// What is told that the world is drawn, and that it no longer is
/// (`hle-system`'s placement, `HLE_CORES=split`). Not set in any other mode.
static ON_WORLD_DRAWN: std::sync::OnceLock<fn(bool)> = std::sync::OnceLock::new();

/// Sets what is told, at each change, that the world is drawn (true) or that
/// it no longer is (false: a menu, a load, a title that shows no picture).
pub fn on_world_drawn(told: fn(bool)) {
    let _ = ON_WORLD_DRAWN.set(told);
}

/// The world is drawn (`drawn`), or it is not: told at each change
/// ([`on_world_drawn`]). Two threads say so, the one that presents (at each
/// window of the frame meter) and the one that follows the pipelines (when the
/// title shows no picture), so it is told under the lock too: what was told
/// last is what was said last.
pub(crate) fn world_drawn(drawn: bool) {
    static LAST: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    let Some(told) = ON_WORLD_DRAWN.get() else { return };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last != drawn {
        *last = drawn;
        told(drawn);
    }
}

/// The world is drawn (`playing`), or no longer: with
/// `HLE_PLAY_AHEAD_OF_OTHERS=1` the process is in the "above normal" class
/// while it is, so that other programs at normal take the processors the
/// title leaves, not those it waits for. The order among the process's own
/// threads stays (each moves up by two, those at `TIME_CRITICAL` and `IDLE`
/// stay). Not in menus and loads: there the pipeline workers fill every
/// processor and the rest of the PC must keep its turn. A process started in
/// another class than normal is left as it is.
pub(crate) fn playing(playing: bool) {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    static AHEAD: AtomicBool = AtomicBool::new(false);
    if !ahead_of_others() || AHEAD.load(Relaxed) == playing {
        return;
    }
    if AHEAD.swap(playing, Relaxed) == playing {
        return;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetPriorityClass, NORMAL_PRIORITY_CLASS, SetPriorityClass,
        };
        let (from, to) = if playing {
            (NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS)
        } else {
            (ABOVE_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS)
        };
        // SAFETY: plain calls on this process's pseudo-handle.
        let done = unsafe { GetPriorityClass(GetCurrentProcess()) == from && SetPriorityClass(GetCurrentProcess(), to) != 0 };
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::info!(
                raised = done,
                "processors: the game goes ahead of other programs while the world is drawn (HLE_PLAY_AHEAD_OF_OTHERS)"
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_read_as_documented() {
        assert!(on_unless_off(None) && on_unless_off(Some("")) && on_unless_off(Some("1")));
        assert!(!on_unless_off(Some("0")) && !on_unless_off(Some(" Off ")));
        assert!(!off_unless_on(None) && !off_unless_on(Some("")) && !off_unless_on(Some("0")));
        assert!(off_unless_on(Some("1")) && off_unless_on(Some(" on ")));
    }

    /// A raised translator is at the job threads' level, and in the raised
    /// class the order of a process's threads stays.
    #[cfg(windows)]
    #[test]
    fn a_translator_is_raised() {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_HIGHEST};
        let level = std::thread::spawn(|| {
            translator(false);
            // SAFETY: the pseudo-handle of this thread.
            unsafe { GetThreadPriority(GetCurrentThread()) }
        });
        let level = level.join().unwrap();
        if on_unless_off(std::env::var("HLE_LIST_PRIORITY").ok().as_deref()) {
            assert_eq!(level, THREAD_PRIORITY_HIGHEST);
        }
    }
}

#[cfg(all(test, windows))]
#[test]
fn a_runner_goes_to_each_level_and_back() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL,
    };
    std::thread::spawn(|| {
        // SAFETY: this thread's pseudo-handle.
        let now = || unsafe { GetThreadPriority(GetCurrentThread()) };
        let runner = Runner::of_this_thread().expect("a handle");
        assert!(std::ptr::eq(runner, Runner::of_this_thread().unwrap()), "one a thread");
        assert!(RUNNERS.lock().unwrap().iter().any(|r| std::ptr::eq(*r, runner)), "known to relevel");
        for (level, is) in [
            (ListLevel::Above, THREAD_PRIORITY_ABOVE_NORMAL),
            (ListLevel::Highest, THREAD_PRIORITY_HIGHEST),
            (ListLevel::Normal, THREAD_PRIORITY_NORMAL),
        ] {
            assert!(set_thread(runner.handle, level));
            assert_eq!(now(), is);
        }
        // Raised by a boost, then put back at the level wanted (none of the
        // switches set here: HIGHEST).
        *runner.raised.lock().unwrap() = true;
        runner.lower_if_raised();
        assert!(!*runner.raised.lock().unwrap());
        assert_eq!(now(), THREAD_PRIORITY_HIGHEST);
        // A phase's end leaves none raised.
        *runner.raised.lock().unwrap() = true;
        relevel();
        assert!(!*runner.raised.lock().unwrap());
        // A step of the trial cycle: the threads that translate, and only them.
        assert!(runner.put(|| ListLevel::Above));
        lists_relevel();
        assert_eq!(now(), THREAD_PRIORITY_ABOVE_NORMAL, "not one of them");
        TRANSLATORS.lock().unwrap().push(runner);
        *runner.raised.lock().unwrap() = true;
        lists_relevel();
        assert!(!*runner.raised.lock().unwrap());
        assert_eq!(now(), THREAD_PRIORITY_HIGHEST);
        assert!(!runner.raise(), "no boost, no raise");
    })
    .join()
    .unwrap();
}
