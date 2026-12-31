//! The settings menu (the default): a graphite panel along the left edge of the picture, from top
//! to bottom, the game in view beside it. At its head the title's frame rate and what the last
//! change did to it, the screen and the card's memory ([`head`]); under them the six sections as
//! tabs (Smoothness, Image, Shadows, Controls, Screen, Game), the rows of the one picked, what the
//! row in hand does and when a change of it shows; at the foot, the keys of the device in use.
//! Held, V (View on a pad) takes the menu out of the way. Ctrl+F (the left stick pressed) looks for a
//! row by its name ([`finding`]); the mouse does what the keys do ([`pointed`]).
//!
//! The rows are the ones a player needs in the game (study of 2026-12-09, chosen by the user);
//! the rest is the launcher's. None is hidden: one that does nothing as the others stand, or on
//! this PC, is dimmed and says why, and where something it lacks can be turned on, a key does it
//! (`super::super::reasons`).
//!
//! What the panel shows ([`View`]) is read here under the state's lock; [`paint`] lays it out and
//! draws it, on the overlay's own thread.
//!
//! Switches: `HLE_MENU=look` gives back the full menu in the new look, `HLE_MENU=classic` (or
//! `HLE_UI=classic`) the menu as the file's style has it (the classic panel by default).

pub(in crate::settings) mod finding;
mod head;
mod paint;
pub(in crate::settings) mod pointed;

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use hle_core::i18n::format;
use hle_game::settings::{Page, When};
use hle_gpu::overlay;

use super::super::menu::{self, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RESET_ALL, RIGHT, UP};
use super::super::confirm::Ask;
use super::super::{State, before, confirm, culprit, extra, file, notes, pointer, reasons, saved, styles};
use super::{Canvas, Item, Line, Section, Tab, rows, t, values_of};
use head::{Head, Meter};

/// The sections and their rows, as `look`'s layout writes them: an option's key, `+` one of the
/// layer's (`extra::STARTS`), `*` one of the menu's own.
const LAYOUT: &[(&str, &[&str])] = &[
    (
        "compact.tab.smooth",
        &["upscaler", "upscaler_mode", "+fsr_version", "frame_generation", "frame_generator", "frame_rate", "antilag2", "reflex", "sync_interval"],
    ),
    (
        "compact.tab.image",
        &["+picture_style", "upscaler_sharpening", "exposure", "gamma", "motion_blur", "motion_blur_scale", "texture_detail", "crowd_density", "traffic_density", "taa", "scaling_mode", "*culprit"],
    ),
    // (Read by the title, their effect on this host not measured: the user tries them live.)
    (
        "compact.tab.shadows",
        &[
            "directional_shadow_quality",
            "shadow_soft_shadows",
            "rt_directional_shadows",
            "directional_screen_space_shadow_quality",
            "rt_local_shadows",
            "shadow_alpha_shadow_quality",
            "shadow_grass_shadows",
        ],
    ),
    (
        "compact.tab.controls",
        &[
            "first_person",
            "+controls",
            "+sensitivity",
            "+invert_y",
            "+wheel_invert",
            "+stick_left",
            "+stick_right",
            "+stick_curve",
            "+stick_dead_zone",
            "+ds_triggers",
            "+ds_trigger_strength",
            "+ds_lightbar",
            "+ds_haptics",
            "+haptics_gain",
        ],
    ),
    ("compact.tab.screen", &["+panel_shown", "+panel_corner", "+panel_wait_detail", "+display_mode"]),
    ("compact.tab.game", &["*restart", "*quit"]),
];

static SWITCH: AtomicU8 = AtomicU8::new(0);

/// Whether the menu is this one: not when `HLE_MENU` is `look` or `classic`, or `HLE_UI`
/// is `classic`.
pub(in crate::settings) fn on() -> bool {
    match SWITCH.load(Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let var = |k: &str| std::env::var(k).unwrap_or_default().trim().to_ascii_lowercase();
            let menu = var("HLE_MENU");
            let on = !matches!(menu.as_str(), "look" | "classic" | "full") && var("HLE_UI") != "classic";
            SWITCH.store(if on { 2 } else { 1 }, Relaxed);
            tracing::info!(on, "settings: the compact F10 menu (HLE_MENU=look or classic for the full one)");
            on
        }
    }
}

/// The menu's sections and their rows; during a search one, of the rows found.
pub(super) fn tabs(s: &State) -> Vec<Tab> {
    let all = all_tabs(s);
    match &s.menu.look.own.finding {
        Some(finding) => vec![finding::found(s, finding, &all)],
        None => all,
    }
}

/// Every section and its rows.
fn all_tabs(s: &State) -> Vec<Tab> {
    let find = |key: &str| s.opts.iter().position(|o| o.def.key == key);
    LAYOUT
        .iter()
        .map(|&(name, keys)| Tab {
            name,
            sections: vec![Section {
                title: name,
                items: keys
                    .iter()
                    .filter_map(|&k| match k {
                        "*restart" => Some(Item::Restart),
                        "*quit" => Some(Item::Quit),
                        "*culprit" => Some(Item::Culprit),
                        _ => match k.strip_prefix('+') {
                            Some(key) => extra::start(key).map(Item::Start),
                            None => find(k)
                                .filter(|&o| matches!(s.opts[o].def.page, Page::Picture | Page::Untested))
                                .map(Item::Opt),
                        },
                    })
                    .collect(),
            }],
        })
        // (A section with no row is not listed: moving in it would have nowhere to go.)
        .filter(|tab| !tab.sections[0].items.is_empty())
        .collect()
}

/// The card's maker, read once (DXGI, a few milliseconds): `AMD`, `NVIDIA`, `Intel` or `other`.
pub(in crate::settings) fn maker() -> &'static str {
    static MAKER: OnceLock<&'static str> = OnceLock::new();
    MAKER.get_or_init(|| hle_gpu::cardscan::first_card().map_or("other", |c| c.vendor_name()))
}

/// The value an option has as it stands (the environment's, else the one chosen), if any.
pub(in crate::settings) fn value(s: &State, key: &str) -> Option<f64> {
    s.opts.iter().find(|o| o.def.key == key).and_then(super::value_of)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pad {
    Xbox,
    PlayStation,
}

/// Whether a PlayStation pad is there: the one used last, else one that is connected. Asking
/// which is connected walks the HID devices, so that answer is kept for 2 s: the menu asks at
/// every press.
pub(in crate::settings) fn playstation_pad() -> bool {
    use crate::modules::gameinput::last_used::{self, Device};
    if last_used::last() == Some(Device::PlayStation) {
        return true;
    }
    static KNOWN: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, there)) = *known
        && at.elapsed() < Duration::from_secs(2)
    {
        return there;
    }
    let there = crate::modules::gameinput::playstation_pad_present();
    *known = Some((Instant::now(), there));
    there
}

/// The kind of pad: the one used last (`gameinput::last_used`), else the one connected.
fn pad_kind() -> Pad {
    use crate::modules::gameinput::last_used::{self, Device};
    if last_used::last() != Some(Device::Xbox) && playstation_pad() { Pad::PlayStation } else { Pad::Xbox }
}

/// Whether a change of a start option shows at once, not from the next start on.
fn live(key: &str) -> bool {
    matches!(key, "display_mode" | "ds_trigger_strength" | "ds_lightbar" | "haptics_gain" | "sensitivity" | "invert_y" | "wheel_invert" | "vehicle_auto_center")
        || key.starts_with("panel_")
        || key.starts_with("stick_")
        || key == styles::KEY
        || (key == "ds_haptics" && crate::modules::gameinput::dualsense_haptics_live())
}

// ---------------------------------------------------------------- while it is open

/// How long a row just changed stays lit.
const LIT: Duration = Duration::from_millis(700);

/// What the menu keeps while it is open.
#[derive(Default)]
pub(in crate::settings) struct Own {
    meter: Meter,
    /// The start options' values as this run has them (as the menu first opened, before it could
    /// change any) and as they stand, by their place in `extra::STARTS`.
    starts: Vec<[usize; 2]>,
    /// The section's rows and their values as last looked at ([`notice`]).
    seen: Vec<(Item, usize)>,
    /// The rows lit, each with whether it changed by itself, and until when.
    lit: Vec<(Item, bool)>,
    lit_until: Option<Instant>,
    /// The performance counter's size as last looked at: F9 changes it under the menu.
    counter: u32,
    /// The search by name, while one is under way.
    finding: Option<finding::Finding>,
    /// What the pointer has begun on the panel.
    pointed: pointed::Pointed,
}

/// The rows of the section picked.
fn section(s: &State) -> Vec<Item> {
    let tabs = tabs(s);
    tabs.get(s.menu.look.tab.min(tabs.len().saturating_sub(1))).map(rows).unwrap_or_default()
}

/// The row in hand.
pub(in crate::settings) fn in_hand(s: &State) -> Option<Item> {
    let list = section(s);
    let at = s.menu.look.row.get(s.menu.look.tab).copied().unwrap_or(0);
    list.get(at.min(list.len().saturating_sub(1))).copied()
}

/// The settings were read for this run: what every start option has now is what the run goes by, and one
/// changed later (here, or by the launcher while the game runs) waits for the next start.
pub(in crate::settings) fn begun(s: &mut State) {
    s.menu.look.own.starts = (0..extra::STARTS.len()).map(|i| [extra::current(s, i); 2]).collect();
}

/// The menu opens.
pub(in crate::settings) fn opened(s: &mut State) {
    if !on() {
        return;
    }
    before::opened(s);
    finding::dropped(s);
    // (What the pointer did as the menu closed is not for this one.)
    pointer::take();
    if s.menu.look.own.starts.is_empty() {
        begun(s);
    }
    // (What the launcher wrote meanwhile.)
    let mut starts = std::mem::take(&mut s.menu.look.own.starts);
    for (i, start) in starts.iter_mut().enumerate() {
        start[1] = extra::current(s, i);
    }
    s.menu.look.own = Own {
        meter: Meter::open(Instant::now()),
        starts,
        counter: overlay::perf::size() as u32,
        ..Own::default()
    };
    notice(s, &[]);
}

/// The rows of `now` whose value is not the one of `before`.
fn changed(before: &[(Item, usize)], now: &[(Item, usize)]) -> Vec<Item> {
    now.iter().filter(|(item, at)| before.iter().any(|(i, was)| i == item && was != at)).map(|r| r.0).collect()
}

/// Looks at the section's values again after a press (or F7, or F9): a row that changed is lit,
/// and one the press did not ask for (`asked`) is named too.
pub(in crate::settings) fn notice(s: &mut State, asked: &[Item]) {
    if !on() {
        return;
    }
    styles::settle(s);
    let now: Vec<(Item, usize)> = section(s).iter().filter_map(|i| values_of(s, i).map(|v| (*i, v.1))).collect();
    let before = std::mem::replace(&mut s.menu.look.own.seen, now);
    let own = &mut s.menu.look.own;
    for &(item, at) in &own.seen {
        if let Item::Start(i) = item
            && let Some(start) = own.starts.get_mut(i)
        {
            start[1] = at;
        }
    }
    let changed = changed(&before, &own.seen);
    if changed.is_empty() {
        return;
    }
    if changed.iter().any(|&item| matches!(item, Item::Opt(o) if !matches!(s.opts[o].when(s.live), When::Start(_)))) {
        own.meter.changed();
    }
    own.lit = changed.iter().map(|&item| (item, !asked.contains(&item))).collect();
    own.lit_until = Some(Instant::now() + LIT);
    let itself: Vec<&str> = own.lit.iter().filter(|l| l.1).filter_map(|l| label(&s.opts, l.0)).collect();
    if !itself.is_empty() && s.menu.note.is_none() {
        s.menu.note = Some(format("compact.also", &[&itself.join(", ")]));
    }
}

/// An option's name, or a start option's.
fn label(opts: &[super::super::Opt], item: Item) -> Option<&str> {
    match item {
        Item::Opt(o) => Some(menu::setting_label(opts[o].def)),
        Item::Start(i) => Some(extra::words(&extra::STARTS[i], "label")),
        _ => None,
    }
}

/// While nothing is pressed: the figures of the head once a second, and a row lit goes back. The
/// panel is painted again only where one of them changed. True if the rows are to be read again.
pub(in crate::settings) fn tick(s: &mut State, now: Instant) -> bool {
    if !on() {
        return false;
    }
    let asked = confirm::tick(s, now);
    let noted = notes::gather(s) | s.menu.notes.tick(now);
    if asked || noted {
        return true;
    }
    let own = &mut s.menu.look.own;
    let over = own.lit_until.is_some_and(|until| now >= until);
    if over {
        own.lit_until = None;
        own.lit.clear();
    }
    let second = own.meter.tick(now);
    if !over && !second {
        return false;
    }
    if second {
        let counter = overlay::perf::size() as u32;
        if std::mem::replace(&mut own.counter, counter) != counter {
            notice(s, &[]);
            return true;
        }
    }
    again(&s.menu.look.own.meter.head(), over);
    false
}

/// Whether a direction held may go faster over the row in hand: not where each step has the title
/// make the picture again.
pub(in crate::settings) fn quickens(s: &State, direction: u32) -> bool {
    on() && (direction & (UP | DOWN) != 0
        || !matches!(in_hand(s), Some(Item::Opt(o)) if s.opts[o].when(s.live) == When::Reset))
}

/// A press. On a row that cannot be used, confirm turns on what it lacks where it can, and the rest
/// is refused with the reason; else `look`'s own share.
pub(super) fn act_on(s: &mut State, act: u32) {
    pointed::forget(s);
    // (A question about a change on trial, or the search's, goes first.)
    if confirm::take(s, act) || culprit::take(s, act) {
        return;
    }
    if let Some(act) = finding::take(s, act) {
        confirm::listen(s, true);
        press(s, act);
        confirm::listen(s, false);
    }
    notes::gather(s);
}

fn press(s: &mut State, act: u32) {
    let moves = act & (UP | DOWN | PREV_PAGE | NEXT_PAGE | RESET_ALL) != 0;
    let look = &s.menu.look;
    let (asking, choosing) = (look.ask_reset, look.choosing.is_some());
    let hand = in_hand(s);
    if !asking
        && !choosing
        && !moves
        && act & (LEFT | RIGHT | CONFIRM) != 0
        && let Some(why) = hand.and_then(|item| reasons::of(s, item))
    {
        match why.fix.filter(|_| act & CONFIRM != 0) {
            Some(fix) => {
                let changed = fix.apply(s);
                notice(s, changed.as_slice());
            }
            None => s.menu.note = Some(why.text),
        }
        return;
    }
    let asked = if asking { section(s) } else { hand.into_iter().collect() };
    super::take(s, act);
    if asking && act & CONFIRM != 0 {
        // (`look`'s share is the options; the question is of every row of the section.)
        for item in &asked {
            if let Item::Start(i) = *item
                && !extra::fixed(i)
            {
                let default = extra::default_of(&extra::STARTS[i]);
                if extra::current(s, i) != default {
                    extra::set(s, i, default);
                }
            }
        }
    }
    notice(s, &asked);
}

// ---------------------------------------------------------------- what it shows

/// What a row lit says: changed by the press, or by itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Lit {
    Asked,
    Itself,
}

/// A row of the section.
#[derive(Clone, Default)]
struct Row {
    label: String,
    value: String,
    /// The values it goes through, the place of the one it has and that of its default. One value
    /// alone is something to press (Restart, Quit), or a value fixed elsewhere.
    values: Vec<String>,
    at: usize,
    default: Option<usize>,
    /// Something to press.
    button: bool,
    /// Why it cannot be used: it is dimmed.
    off: Option<String>,
    /// What confirm turns on then, where something it lacks can be.
    fix: Option<String>,
    /// Changed, and why the change waits for the next start.
    waits: Option<String>,
    lit: Option<Lit>,
}

/// What the panel shows, read under the state's lock.
#[derive(Clone)]
struct View {
    chinese: bool,
    title: String,
    head: Head,
    /// How many changes wait for the next start, in words.
    waiting: Option<String>,
    tabs: Vec<String>,
    tab: usize,
    /// The search under way, in the tabs' place.
    search: Option<finding::Found>,
    rows: Vec<Row>,
    picked: usize,
    /// What the row in hand does.
    about: String,
    /// What comes after a change of it (or of what it lacks), and whether that is at the next start.
    effect: Option<(String, bool)>,
    /// Choosing from the values of the row in hand: the one the cursor is on.
    choosing: Option<usize>,
    /// A question in place of the rows: whether to keep a change, the search's, or whether to set the
    /// section back to its defaults.
    asking: Option<Ask>,
    note: Option<String>,
    /// There are changes to see the picture without.
    compares: bool,
    pad: bool,
    /// A PlayStation pad: its symbols (✕ ○ □ △) in place of A B X Y.
    playstation: bool,
    text: f32,
    words: Words,
}

/// The words at the foot.
#[derive(Clone)]
struct Words {
    change: String,
    open: String,
    choose: String,
    default: String,
    all: String,
    see: String,
    close: String,
    back: String,
    before: String,
    find: finding::Labels,
}

impl Words {
    fn now() -> Words {
        let [change, open, choose, default, all, see, close, back, before] = [
            "compact.foot.change",
            "compact.foot.open",
            "compact.foot.choose",
            "compact.foot.default",
            "compact.foot.all",
            "compact.foot.see",
            "compact.foot.close",
            "look.foot.back",
            "compact.foot.before",
        ]
        .map(|key| t(key).to_owned());
        Words { change, open, choose, default, all, see, close, back, before, find: finding::Labels::now() }
    }
}

/// Why a changed row waits for the next start; none for a row that does not.
fn waits(s: &State, item: Item) -> Option<&'static str> {
    match item {
        Item::Opt(o) => match s.opts[o].when(s.live) {
            When::Start(why) if s.opts[o].env.is_none() && s.opts[o].wanted != s.opts[o].running => Some(why),
            _ => None,
        },
        Item::Start(i) => {
            let [run, now] = s.menu.look.own.starts.get(i).copied()?;
            (run != now && !live(extra::STARTS[i].key) && !extra::fixed(i)).then_some(READ_ONCE)
        }
        _ => None,
    }
}

/// A start option's reason to wait: the message key of its words.
const READ_ONCE: &str = "compact.wait.once";

/// The words of a reason to wait, whole or (`short`) for a row.
fn waits_for(why: &str, short: bool) -> String {
    match file::start_reason_key(why) {
        Some(key) if short => t(&format!("{key}.short")).to_owned(),
        Some(key) => t(key).to_owned(),
        None => t(why).to_owned(),
    }
}

/// What comes after a change of `item`, and whether that is at the next start; none where neither
/// is to be said.
fn effect(s: &State, item: Item) -> Option<(String, bool)> {
    let next = |why: &str| (format("compact.when.next_why", &[&waits_for(why, false)]), true);
    let now = |key: &str| (t(key).to_owned(), false);
    Some(match item {
        Item::Opt(o) => {
            let opt = &s.opts[o];
            match opt.when(s.live) {
                When::Now => now("compact.when.now"),
                When::Reset => now("compact.when.pause"),
                When::Start(why) => {
                    let (mut words, at_next) = next(why);
                    if opt.wanted != opt.running {
                        words = format!("{words} {}", format("menu.status.this_run", &[&opt.display_text(opt.running)]));
                    }
                    (words, at_next)
                }
            }
        }
        Item::Start(i) if live(extra::STARTS[i].key) => now("compact.when.now"),
        Item::Start(_) => next(READ_ONCE),
        _ => return None,
    })
}

/// [`effect`] for the row in hand: on one that cannot be used, what turning on what it lacks does.
fn effect_in_hand(s: &State, item: Item) -> Option<(String, bool)> {
    let Some(why) = reasons::of(s, item) else { return effect(s, item) };
    let fix = why.fix?;
    let (words, at_next) = match fix.item(s) {
        Some(item) => effect(s, item)?,
        None => (t("compact.when.now").to_owned(), false),
    };
    Some((format!("{}. {words}", t(fix.words)), at_next))
}

/// The question that stands, if any.
fn asking(s: &State) -> Option<Ask> {
    confirm::question(s).or_else(|| culprit::question(s)).or_else(|| {
        s.menu.look.ask_reset.then(|| Ask {
            title: t("look.reset.title").to_owned(),
            text: t("look.reset.text").to_owned(),
            keys: vec![(CONFIRM, t("look.reset.yes").to_owned()), (menu::BACK, t("look.reset.no").to_owned())],
            left: None,
        })
    })
}

fn view(s: &State) -> View {
    let full = super::view(s);
    let tabs = tabs(s);
    let look = &s.menu.look;
    let tab = look.tab.min(tabs.len() - 1);
    let items = rows(&tabs[tab]);
    let picked = look.row.get(tab).copied().unwrap_or(0).min(items.len().saturating_sub(1));
    let lines = full.lines.iter().filter_map(|line| match line {
        Line::Row { label, value, values, .. } => Some((label, value, values)),
        Line::Heading(_) => None,
    });
    let out: Vec<Row> = lines
        .zip(&items)
        .map(|((label, value, values), &item)| {
            let at = look.own.seen.iter().find(|r| r.0 == item).map(|r| r.1);
            // (One the pointer holds the mark of shows the value it is over.)
            let held = pointed::held(s, item).filter(|&to| to < values.len());
            let (at, value) = held.map_or((at, value), |to| (Some(to), &values[to]));
            let why = reasons::of(s, item);
            let fix = why.as_ref().and_then(|w| w.fix).map(|fix| t(fix.words).to_owned());
            let off = why.map(|w| w.text);
            Row {
                label: label.clone(),
                value: value.clone(),
                values: values.clone(),
                at: at.unwrap_or(0),
                default: at.map(|_| match item {
                    Item::Start(i) => extra::default_of(&extra::STARTS[i]),
                    _ => 0,
                }),
                button: matches!(item, Item::Restart | Item::Quit | Item::Culprit),
                waits: waits(s, item).filter(|_| off.is_none()).map(|why| format("compact.wait.row", &[&waits_for(why, true)])),
                off,
                fix,
                lit: look.own.lit.iter().find(|l| l.0 == item).map(|l| if l.1 { Lit::Itself } else { Lit::Asked }),
            }
        })
        .collect();
    let waiting = all_tabs(s).iter().flat_map(rows).filter(|&item| waits(s, item).is_some()).count();
    let hand = items.get(picked).copied();
    View {
        chinese: full.chinese,
        title: full.title,
        head: look.own.meter.head(),
        waiting: match waiting {
            0 => None,
            1 => Some(t("compact.head.waits_one").to_owned()),
            n => Some(format("compact.head.waits", &[&n])),
        },
        // (What is searched for stands in their place.)
        tabs: if finding::writing(s) { Vec::new() } else { tabs.iter().map(|x| t(x.name).to_owned()).collect() },
        tab,
        search: finding::shown(s),
        rows: out,
        picked,
        // (The pause of a change that makes the picture again is `effect`'s to say.)
        about: match hand {
            Some(Item::Opt(o)) => menu::setting_about(s.opts[o].def).to_owned(),
            _ => full.help_text,
        },
        effect: hand.and_then(|item| effect_in_hand(s, item)),
        choosing: look.choosing,
        asking: asking(s),
        note: before::words(s)
            .or_else(|| s.menu.note.as_deref().map(saved::beside))
            .or_else(|| s.menu.notes.shown().map(str::to_owned)),
        compares: before::some(s),
        pad: full.pad,
        playstation: pad_kind() == Pad::PlayStation,
        text: full.text,
        words: Words::now(),
    }
}

/// What shows, for [`again`].
static SHOWN: Mutex<Option<View>> = Mutex::new(None);

fn put(v: View) {
    let shown = Arc::new(v.clone());
    overlay::show_painted_at_left(Arc::new(move |w, h| paint::paint(&shown, w, h)));
    *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
}

/// The panel as it shows, with the head's figures as they are now and, `unlit`, no row lit: painted
/// again only if that makes a difference.
fn again(head: &Head, unlit: bool) {
    let Some(mut v) = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let lit = unlit && v.rows.iter().any(|r| r.lit.is_some());
    if v.head == *head && !lit {
        return;
    }
    v.head = head.clone();
    if unlit {
        v.rows.iter_mut().for_each(|r| r.lit = None);
    }
    put(v);
}

/// Shows the menu from the next present on; false if it cannot be painted.
pub(super) fn show(s: &State) -> bool {
    // (Whether GDI paints at all, asked once.)
    static PAINTS: OnceLock<bool> = OnceLock::new();
    if s.opts.is_empty() || !*PAINTS.get_or_init(|| Canvas::new(8, 8, false).is_some()) {
        return false;
    }
    put(view(s));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_has_its_words() {
        for (name, _) in LAYOUT {
            assert_ne!(t(name), *name, "{name} has no English text");
        }
        for key in [
            "compact.foot.open",
            "compact.foot.change",
            "compact.foot.choose",
            "compact.foot.close",
            "compact.foot.default",
            "compact.foot.all",
            "compact.foot.see",
            "compact.foot.before",
            "before.none",
            "before.now",
            "confirm.title",
            "confirm.text",
            "confirm.keep",
            "confirm.no",
            "confirm.kept",
            "confirm.back",
            "culprit.label",
            "culprit.value",
            "culprit.about",
            "culprit.none",
            "culprit.stopped",
            "culprit.not_here",
            "culprit.title",
            "culprit.text",
            "culprit.right",
            "culprit.wrong",
            "culprit.stop",
            "culprit.found",
            "culprit.found_text",
            "culprit.leave",
            "culprit.restore",
            "saved.now",
            "saved.minutes",
            "saved.hours",
            "saved.days",
            "compact.when.now",
            "compact.when.pause",
            "compact.when.next_why",
            "compact.why.fixed",
            "compact.why.nvidia",
            "compact.why.amd",
            "compact.why.generation_off",
            "compact.why.upscaler_off",
            "compact.why.upscaler_on",
            "compact.why.dualsense",
            "compact.head.fps",
            "compact.head.fps_made",
            "compact.head.gain",
            "compact.head.memory",
            "compact.head.waits",
            "compact.head.waits_one",
            "compact.also",
            "compact.wait.row",
            READ_ONCE,
            "compact.search.title",
        ]
        .into_iter()
        .chain(finding::Labels::KEYS)
        {
            assert!(hle_core::i18n::lookup(key).is_some(), "{key}");
        }
    }

    #[test]
    fn every_row_of_the_sections_is_there() {
        for (name, keys) in LAYOUT {
            for key in *keys {
                let there = match key.strip_prefix('+') {
                    Some(start) => extra::start(start).is_some(),
                    None => key.starts_with('*') || hle_game::settings::SETTINGS.iter().any(|s| s.key == *key),
                };
                assert!(there, "{name}: {key}");
            }
        }
    }

    #[test]
    fn a_row_is_lit_when_its_value_changed_and_not_when_the_section_did() {
        let (a, b, c) = (Item::Opt(1), Item::Opt(2), Item::Start(1));
        assert_eq!(changed(&[(a, 0), (b, 3), (c, 1)], &[(a, 0), (b, 2), (c, 0)]), [b, c]);
        assert!(changed(&[(a, 0)], &[(b, 1), (c, 1)]).is_empty());
        assert!(changed(&[], &[(a, 1)]).is_empty());
    }
}
