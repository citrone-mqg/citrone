//! A change that may spoil the picture or end the game (what upscales and how, what generates
//! frames, the window) is on trial at first: it runs at once, and it is written once the game has
//! gone on with it for [`TIME`], at a yes, or as the menu closes. The value before comes back only
//! when the player says so. A game that ends or hangs meanwhile starts with the old one, as the
//! files never had the new (and [`tick`] goes on only while the title asks for input).
//!
//! Also here: a value given to the run alone ([`run_with`]), by which the look at the values of
//! before (`super::before`) and the search (`super::culprit`) go too.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use hle_core::i18n::{format, text};
use hle_game::settings::When;

use super::look::{Item, compact};
use super::menu::{self, BACK, CONFIRM, LEFT, RESET, RIGHT};
use super::{Pick, QUEUED, State, extra};

/// The options asked about, where a change of them shows in this run. The output's size is not one:
/// it is taken at the start, and the window shows a picture of any size whole.
const ASKS: [&str; 5] = ["upscaler", "upscaler_mode", "scaling_mode", "frame_generation", "frame_generator"];
/// The start option of the window, which is asked about too.
const WINDOW: &str = "display_mode";

const TIME: Duration = Duration::from_secs(10);
/// The most one look at the clock takes off: while the title makes its picture again it asks for no
/// input, and the time in which nothing can be seen or answered is not the player's.
const LOOK: Duration = Duration::from_millis(250);

/// A question in place of the rows.
#[derive(Clone)]
pub(super) struct Ask {
    pub(super) title: String,
    pub(super) text: String,
    /// The answers: the menu's action of each and its word.
    pub(super) keys: Vec<(u32, String)>,
    /// The seconds there are to answer, and what part of the time that is.
    pub(super) left: Option<(u64, f32)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Row {
    /// An option, by its place in the state.
    Opt(usize),
    Window,
}

/// A change that runs and is not written.
#[derive(Clone, Copy, Debug)]
struct Trial {
    row: Row,
    /// The value the file has, as the row counts them (an option's as [`menu::index`]).
    before: usize,
    left: Duration,
    last: Instant,
}

impl Trial {
    fn pass(&mut self, now: Instant) {
        self.left = self.left.saturating_sub(now.duration_since(self.last).min(LOOK));
        self.last = now;
    }

    fn seconds(&self) -> u64 {
        self.left.as_millis().div_ceil(1000) as u64
    }
}

#[derive(Default)]
pub(super) struct Confirm {
    /// The change being made comes from the menu that shows the question ([`listen`]).
    listening: bool,
    trial: Option<Trial>,
}

impl Confirm {
    /// Whether `row`'s change from `before` to `to` is on trial, so not to be written. Changed again
    /// it is still held against the first value; back at that one there is nothing to ask.
    fn hold(&mut self, row: Row, before: usize, to: usize, now: Instant) -> bool {
        // (Another row's is written at once. So is the default, always safe: it is asked about only on
        // the way through a row's values.)
        if self.trial.map_or(to == 0, |t| t.row != row) {
            return false;
        }
        let before = self.trial.map_or(before, |t| t.before);
        self.trial = (before != to).then_some(Trial { row, before, left: TIME, last: now });
        true
    }
}

/// The changes about to be made are the player's in the menu that shows the question, or no longer
/// are: only those are asked about.
pub(super) fn listen(s: &mut State, on: bool) {
    s.menu.confirm.listening = on;
}

/// Whether the change of option `o` from `before` to the value it has now is on trial.
pub(super) fn holds(s: &mut State, o: usize, before: Pick) -> bool {
    let opt = &s.opts[o];
    if !ASKS.contains(&opt.def.key) || !s.menu.confirm.listening || matches!(opt.when(s.live), When::Start(_)) {
        return false;
    }
    let to = menu::index(opt.wanted);
    s.menu.confirm.hold(Row::Opt(o), menu::index(before), to, Instant::now())
}

/// As [`holds`], of the start option `key` and two of its values.
pub(super) fn holds_start(s: &mut State, key: &str, before: usize, to: usize) -> bool {
    let confirm = &mut s.menu.confirm;
    key == WINDOW && before != to && confirm.listening && confirm.hold(Row::Window, before, to, Instant::now())
}

/// The window was switched by the player's own key: that is an answer.
pub(super) fn window_switched(s: &mut State) {
    if s.menu.confirm.trial.is_some_and(|t| t.row == Row::Window) {
        s.menu.confirm.trial = None;
    }
}

/// The run given option `o`'s value `to`, at once; the file and the menu's row stay as they are.
/// Nothing for an option read at the start.
pub(super) fn run_with(s: &mut State, o: usize, to: Pick) {
    let opt = &mut s.opts[o];
    let when = opt.when(s.live);
    if matches!(when, When::Start(_)) {
        return;
    }
    if opt.def.target.in_block() {
        opt.queued = Some(to);
        QUEUED.store(true, Ordering::Release);
    } else {
        opt.running = to;
        super::ours(opt.def.target, to.map(|i| opt.def.choices[i].value));
    }
    if when == When::Reset {
        hle_gpu::note_reset_asked();
    }
}

/// The menu's row of a trial.
fn item(row: Row) -> Option<Item> {
    match row {
        Row::Opt(o) => Some(Item::Opt(o)),
        Row::Window => extra::start(WINDOW).map(Item::Start),
    }
}

/// The name of a row and of its value `at`.
fn words(s: &State, row: Row, at: usize) -> (String, String) {
    match row {
        Row::Opt(o) => (menu::setting_label(s.opts[o].def).to_owned(), s.opts[o].display_text(menu::pick(at))),
        Row::Window => {
            let value = extra::start(WINDOW).and_then(|i| extra::STARTS[i].values.get(at));
            let value = value.map_or("", |v| extra::name(v.1));
            (text("look.start.display_mode.label").to_owned(), value.to_owned())
        }
    }
}

/// The value a row has now.
fn now_at(s: &State, row: Row) -> usize {
    match row {
        Row::Opt(o) => menu::index(s.opts[o].wanted),
        Row::Window => extra::start(WINDOW).map_or(0, |i| extra::current(s, i)),
    }
}

/// Yes, or nothing said against it: written, as any other change.
fn keep(s: &mut State) {
    let Some(trial) = s.menu.confirm.trial.take() else { return };
    let (label, value) = words(s, trial.row, now_at(s, trial.row));
    match trial.row {
        Row::Opt(o) => {
            let opt = &s.opts[o];
            let to = opt.wanted.map_or("default", |i| opt.def.choices[i].text);
            s.file.set(opt.def.key, to, opt.def.page);
            let saved = match super::save(&s.path, &s.file.text()) {
                Ok(()) => format!("written to {}", s.path.display()),
                Err(e) => format!("not written to {} ({e})", s.path.display()),
            };
            super::changes::note(s.opts[o].def.key, to);
            println!("settings       menu: {} {to} kept; {saved}", s.opts[o].def.key);
        }
        Row::Window => {
            let to = menu::value(s, WINDOW);
            menu::set_value(s, WINDOW, to.as_deref());
            super::changes::note(WINDOW, to.as_deref().unwrap_or("windowed"));
            println!("settings       menu: {WINDOW} kept");
        }
    }
    s.menu.notes.push(format("confirm.kept", &[&label, &value]), false, Instant::now());
}

/// No, or a title that ends: the value before.
fn back(s: &mut State) {
    let Some(trial) = s.menu.confirm.trial.take() else { return };
    let (label, value) = words(s, trial.row, trial.before);
    // (A run that ends has the file's value again at its next start.)
    let ending = crate::modules::lifecycle::title_ending();
    match trial.row {
        Row::Opt(o) => {
            let to = menu::pick(trial.before);
            s.opts[o].wanted = to;
            if !ending {
                run_with(s, o, to);
            }
            println!("settings       menu: {} not kept, back to {}", s.opts[o].def.key, s.opts[o].text(to));
        }
        Row::Window => {
            let to = extra::start(WINDOW).map_or("", |i| extra::STARTS[i].values[trial.before].0);
            menu::try_value(s, WINDOW, (trial.before != 0).then_some(to));
            if !ending {
                hle_gpu::set_borderless(to == "borderless");
            }
            println!("settings       menu: {WINDOW} not kept, back to {to}");
        }
    }
    if let Some(item) = item(trial.row) {
        compact::notice(s, &[item]);
    }
    s.menu.notes.push(format("confirm.back", &[&label, &value]), true, Instant::now());
}

/// Whether the row on trial is the one in hand (it is not after a key that turned on what another
/// row lacks).
fn in_hand(s: &State) -> bool {
    s.menu.confirm.trial.is_some_and(|t| item(t.row) == compact::in_hand(s))
}

/// A press while the question stands: the answer, or another value of the same row (which goes on
/// to the row). True if there is nothing left of it to take.
pub(super) fn take(s: &mut State, act: u32) -> bool {
    if s.menu.confirm.trial.is_none() {
        return false;
    }
    if act & CONFIRM != 0 {
        keep(s);
    } else if act & BACK != 0 {
        back(s);
    } else {
        return act & !(LEFT | RIGHT | RESET) != 0 || !in_hand(s);
    }
    true
}

/// The time goes on. True if the panel is to be painted again: another second, or the end of it.
pub(super) fn tick(s: &mut State, now: Instant) -> bool {
    let Some(trial) = &mut s.menu.confirm.trial else { return false };
    let said = trial.seconds();
    trial.pass(now);
    let (over, changed) = (trial.left.is_zero(), trial.seconds() != said);
    if over {
        keep(s);
    }
    changed
}

/// The menu closes: the player saw the picture and goes on with it. (Not as the title ends.)
pub(super) fn closed(s: &mut State) {
    if crate::modules::lifecycle::title_ending() { back(s) } else { keep(s) }
}

/// The question, while a change is on trial.
pub(super) fn question(s: &State) -> Option<Ask> {
    let trial = s.menu.confirm.trial?;
    let (label, value) = words(s, trial.row, now_at(s, trial.row));
    let (_, before) = words(s, trial.row, trial.before);
    let mut keys = vec![(CONFIRM, text("confirm.keep").to_owned()), (BACK, text("confirm.no").to_owned())];
    if in_hand(s) {
        keys.push((LEFT | RIGHT, text("compact.foot.change").to_owned()));
    }
    Some(Ask {
        title: format("confirm.title", &[&label, &value]),
        text: format("confirm.text", &[&before]),
        keys,
        left: Some((trial.seconds(), trial.left.as_secs_f32() / TIME.as_secs_f32())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_asked_about_is_one_the_menu_has() {
        for key in ASKS {
            assert!(hle_game::settings::SETTINGS.iter().any(|s| s.key == key), "{key}");
        }
        assert!(extra::start(WINDOW).is_some());
    }

    #[test]
    fn a_change_is_held_against_the_value_the_file_has() {
        let (row, now) = (Row::Opt(3), Instant::now());
        let mut c = Confirm::default();
        assert!(c.hold(row, 1, 2, now));
        assert!(c.hold(row, 2, 4, now));
        assert_eq!(c.trial.map(|t| t.before), Some(1));
        // Back where it began: nothing to ask, and nothing to write.
        assert!(c.hold(row, 4, 1, now));
        assert!(c.trial.is_none());
    }

    #[test]
    fn the_default_and_another_row_are_not_asked_about() {
        let now = Instant::now();
        let mut c = Confirm::default();
        assert!(!c.hold(Row::Opt(3), 2, 0, now));
        assert!(c.trial.is_none());
        assert!(c.hold(Row::Opt(3), 2, 1, now));
        assert!(!c.hold(Row::Window, 0, 1, now));
        assert_eq!(c.trial.map(|t| t.row), Some(Row::Opt(3)));
        // Gone through on the way: the file still has the first.
        assert!(c.hold(Row::Opt(3), 1, 0, now));
        assert_eq!(c.trial.map(|t| t.before), Some(2));
    }

    #[test]
    fn the_time_nothing_can_be_answered_in_does_not_count() {
        let start = Instant::now();
        let mut t = Trial { row: Row::Window, before: 0, left: TIME, last: start };
        assert_eq!(t.seconds(), 10);
        // The title made its picture again for four seconds.
        t.pass(start + Duration::from_secs(4));
        assert_eq!(t.left, TIME - LOOK);
        assert_eq!(t.seconds(), 10);
        // Asked every 10 ms, it is the clock's own time.
        let from = start + Duration::from_secs(4);
        (1..=975).for_each(|n| t.pass(from + Duration::from_millis(10 * n)));
        assert!(t.left.is_zero());
        assert_eq!(t.seconds(), 0);
    }
}
