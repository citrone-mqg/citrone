//! The new look's rows for what the layer reads at its start from
//! elsewhere than the settings file: the start options kept in the menu's
//! own file (read by `hle run` before the title starts, the environment
//! and the command line going first), the mouse and camera lines of
//! `controls.ini` (read by `crate::modules::gameinput`), and NVIDIA's
//! shader heap (read at the start, set by `hle nv-profile` as
//! Administrator).

use std::sync::Mutex;

use super::State;
use super::{changes, menu};
use crate::modules::gameinput::mouse;

/// Where a start option is kept.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Store {
    /// The menu's own file, by its key.
    Menu,
    /// `controls.ini`, by its key.
    Controls,
    /// Nowhere of its own: it sets options of the settings file, which keep what it set.
    Options,
}

/// A row the layer takes at its next start.
pub(super) struct Start {
    pub(super) key: &'static str,
    pub(super) store: Store,
    /// Its values as kept and the message key of each one's name (or the
    /// name itself when it has no key); the first is the default.
    pub(super) values: &'static [(&'static str, &'static str)],
    /// The variable or option of the command line that goes first.
    pub(super) first: Option<&'static str>,
}

const OFF_ON: &[(&str, &str)] = &[("0", "menu.choice.off"), ("1", "menu.choice.on")];
const ON_OFF: &[(&str, &str)] = &[("1", "menu.choice.on"), ("0", "menu.choice.off")];

/// How fast a stick answers, against how the title has it.
const STICK_SPEEDS: &[(&str, &str)] = &[
    ("50", "50%"),
    ("60", "60%"),
    ("70", "70%"),
    ("80", "80%"),
    ("90", "90%"),
    ("100", "100%"),
    ("110", "110%"),
    ("120", "120%"),
    ("130", "130%"),
    ("140", "140%"),
    ("150", "150%"),
];

/// Every start option, by its key in `LAYOUT` (`+key`).
pub(super) const STARTS: &[Start] = &[
    Start {
        key: "vehicle_auto_center",
        store: Store::Controls,
        values: &[("1", "menu.choice.on"), ("auto", "menu.choice.auto"), ("0", "menu.choice.off")],
        first: Some("HLE_VEHICLE_AUTO_CENTER"),
    },
    Start {
        key: "sensitivity",
        store: Store::Controls,
        values: &[("1", "1"), ("0.25", "0.25"), ("0.5", "0.5"), ("0.75", "0.75"), ("1.25", "1.25"), ("1.5", "1.5"), ("2", "2"), ("3", "3")],
        first: Some("HLE_MOUSE_SENS"),
    },
    Start { key: "invert_y", store: Store::Controls, values: OFF_ON, first: Some("HLE_MOUSE_INVERT_Y") },
    Start { key: "wheel_invert", store: Store::Controls, values: OFF_ON, first: Some("HLE_WHEEL_SCROLL_INVERT") },
    Start {
        key: "controls",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("mnk", "look.controls.mnk"), ("pad", "look.controls.pad")],
        first: Some("HLE_CONTROLS"),
    },
    Start {
        key: "prompts",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("xbox", "Xbox"), ("playstation", "PlayStation"), ("keys", "look.prompts.keys")],
        first: Some("HLE_PROMPTS"),
    },
    Start {
        key: "ds_triggers",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("1", "menu.choice.on"), ("0", "menu.choice.off")],
        first: Some("HLE_DS_TRIGGERS"),
    },
    Start {
        key: "ds_trigger_strength",
        store: Store::Menu,
        values: &[
            ("strong", "look.intensity.strong"),
            ("medium", "look.intensity.medium"),
            ("weak", "look.intensity.weak"),
            ("off", "menu.choice.off"),
        ],
        first: Some("HLE_DS_TRIGGER_STRENGTH"),
    },
    Start {
        key: "ds_lightbar",
        store: Store::Menu,
        values: &[
            ("dynamic", "look.lightbar.dynamic"),
            ("off", "menu.choice.off"),
            ("blue", "look.lightbar.blue"),
            ("red", "look.lightbar.red"),
            ("amber", "look.lightbar.amber"),
            ("magenta", "look.lightbar.magenta"),
            ("white", "look.lightbar.white"),
        ],
        first: Some("HLE_DS_LIGHTBAR"),
    },
    Start {
        key: "ds_haptics",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("1", "menu.choice.on"), ("0", "menu.choice.off")],
        first: Some("HLE_DS_HAPTICS"),
    },
    Start {
        key: "haptics_gain",
        store: Store::Menu,
        values: &[
            ("8", "+8 dB"),
            ("0", "0 dB"),
            ("4", "+4 dB"),
            ("6", "+6 dB"),
            ("10", "+10 dB"),
            ("12", "+12 dB"),
            ("14", "+14 dB"),
        ],
        first: Some("HLE_HAPTICS_GAIN_DB"),
    },
    // (The sticks: at once, `crate::modules::gameinput::sticks` reads the pads with them.)
    Start { key: "stick_left", store: Store::Menu, values: STICK_SPEEDS, first: None },
    Start { key: "stick_right", store: Store::Menu, values: STICK_SPEEDS, first: None },
    Start {
        key: "stick_curve",
        store: Store::Menu,
        values: &[
            ("quick", "look.stick.quick"),
            ("even", "look.stick.even"),
            ("fine", "look.stick.fine"),
            ("finer", "look.stick.finer"),
        ],
        first: None,
    },
    Start {
        key: "stick_dead_zone",
        store: Store::Menu,
        values: &[("0", "look.stick.dead.game"), ("5", "+5%"), ("10", "+10%"), ("15", "+15%"), ("20", "+20%"), ("30", "+30%")],
        first: None,
    },
    // (The upscaler's FidelityFX context is the title's, made again only when its renderer is:
    // the version is taken at the next start, never live.)
    Start {
        key: "fsr_version",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("4", "FSR 4"), ("3.1", "FSR 3.1")],
        first: Some("HLE_FSR_VERSION"),
    },
    Start { key: "mfg_unlocker", store: Store::Menu, values: OFF_ON, first: Some("HLE_MFG_UNLOCKER") },
    Start {
        key: "fg_backend",
        store: Store::Menu,
        values: &[("ngx", "look.fg_backend.hle"), ("streamline", "Streamline")],
        first: Some("HLE_FG_BACKEND"),
    },
    Start {
        key: "perf_overlay",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("fps", "look.perf.fps"), ("mini", "look.perf.line"), ("1", "look.perf.full")],
        first: Some("HLE_PERF_OVERLAY"),
    },
    Start { key: "advisor", store: Store::Menu, values: ON_OFF, first: Some("HLE_NO_ADVISOR") },
    Start {
        key: "panel_shown",
        store: Store::Menu,
        // (In the order of `hle_gpu::overlay::perf::Size`: a value's index is its size.)
        values: &[("0", "menu.choice.off"), ("fps", "look.perf.fps"), ("mini", "look.perf.line"), ("1", "look.perf.full")],
        first: None,
    },
    Start {
        key: "panel_scale",
        store: Store::Menu,
        values: &[("50", "50%"), ("60", "60%"), ("70", "70%"), ("80", "80%"), ("90", "90%"), ("100", "100%"), ("110", "110%"), ("120", "120%"), ("130", "130%"), ("140", "140%"), ("150", "150%")],
        first: Some("HLE_PANEL_SCALE"),
    },
    Start {
        key: "panel_corner",
        store: Store::Menu,
        values: &[
            ("top-left", "look.corner.top_left"),
            ("top-center", "look.corner.top_center"),
            ("top-right", "look.corner.top_right"),
            ("bottom-left", "look.corner.bottom_left"),
            ("bottom-right", "look.corner.bottom_right"),
        ],
        first: Some("HLE_PANEL_CORNER"),
    },
    Start {
        key: "panel_opacity",
        store: Store::Menu,
        values: &[("75", "75%"), ("100", "100%"), ("0", "0%"), ("25", "25%"), ("50", "50%")],
        first: Some("HLE_PANEL_OPACITY"),
    },
    Start {
        key: "panel_color",
        store: Store::Menu,
        values: &[("graphite", "look.color.graphite"), ("black", "look.color.black")],
        first: Some("HLE_PANEL_COLOR"),
    },
    Start { key: "panel_small_detail", store: Store::Menu, values: ON_OFF, first: Some("HLE_PANEL_SMALL_DETAIL") },
    // (How much the card of the wait for the pipelines says: `hle_gpu::overlay::WaitDetail`.)
    Start {
        key: "panel_wait_detail",
        store: Store::Menu,
        values: &[("minimal", "look.wait.minimal"), ("normal", "look.wait.normal"), ("full", "look.wait.full")],
        first: Some("HLE_WAIT_DETAIL"),
    },
    Start {
        key: "display_mode",
        store: Store::Menu,
        values: &[("windowed", "look.display.windowed"), ("borderless", "look.display.borderless")],
        first: Some("HLE_DISPLAY_MODE"),
    },
    Start { key: "stretch", store: Store::Menu, values: OFF_ON, first: Some("HLE_STRETCH") },
    Start {
        key: "stream_budget",
        store: Store::Menu,
        values: &[("", "menu.value.default"), ("2000", "2000 MB"), ("3000", "3000 MB"), ("4000", "4000 MB"), ("5000", "5000 MB"), ("6000", "6000 MB")],
        first: Some("--stream-budget"),
    },
    Start {
        key: "card_budget",
        store: Store::Menu,
        values: &[("", "menu.value.default"), ("4096", "4096 MB"), ("6144", "6144 MB"), ("8192", "8192 MB"), ("10240", "10240 MB"), ("12288", "12288 MB")],
        first: Some("--card-budget"),
    },
    Start {
        key: "graphics_preset",
        store: Store::Menu,
        values: &[
            ("performance", "menu.choice.performance"),
            ("restore", "look.preset.performance.restore"),
        ],
        first: None,
    },
    // (Set and read by `super::styles`, whose styles these are.)
    Start {
        key: super::styles::KEY,
        store: Store::Options,
        values: &[
            ("own", "look.style.own"),
            ("cinema", "look.style.cinema"),
            ("neon", "look.style.neon"),
            ("night", "look.style.night"),
        ],
        first: None,
    },
];

pub(super) fn start(key: &str) -> Option<usize> {
    STARTS.iter().position(|s| s.key == key)
}

/// A value's name as shown.
pub(super) fn name(text: &'static str) -> &'static str {
    hle_core::i18n::lookup(text).unwrap_or(text)
}

/// The value of an option of `controls.ini` as the game has it now, in this row's words (a
/// sensitivity between two of them: the nearer).
fn controls_value(o: &Start) -> Option<usize> {
    let word = match o.key {
        "sensitivity" => return nearest(o, f64::from(mouse::look_sensitivity())),
        "invert_y" => if mouse::look_invert_y() { "1" } else { "0" },
        "wheel_invert" => if mouse::wheel_invert() { "1" } else { "0" },
        "vehicle_auto_center" => mouse::vehicle_auto_center_mode().ini_value(),
        _ => return None,
    };
    o.values.iter().position(|(v, _)| *v == word)
}

/// The value of `o` nearest to the number `to`.
fn nearest(o: &Start, to: f64) -> Option<usize> {
    let far = |i: &usize| o.values[*i].0.parse::<f64>().map_or(f64::MAX, |v| (v - to).abs());
    (0..o.values.len()).min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// An option of `controls.ini` given to the game at once and written.
fn set_controls_value(key: &str, to: &str) -> Result<(), String> {
    match key {
        "sensitivity" => mouse::set_sensitivity(to.parse().map_err(|_| format!("{to} is no number"))?),
        "invert_y" => mouse::set_invert_y(to == "1"),
        "wheel_invert" => mouse::set_wheel_invert(to == "1"),
        "vehicle_auto_center" => mouse::set_vehicle_auto_center_mode(mouse::AutoCenterMode::parse(to).unwrap_or_default()),
        _ => return Err(format!("no option {key}")),
    }
    .map(|_| ())
}

/// The index of a start option's value as kept (0, the default, when not kept).
pub(super) fn current(s: &State, i: usize) -> usize {
    if STARTS[i].key == "graphics_preset" {
        return usize::from(performance_backup_available(s));
    }
    let o = &STARTS[i];
    if o.key == "panel_shown" {
        // (What shows now: F9 changes it too.)
        return hle_gpu::overlay::perf::size() as usize;
    }
    let kept = match o.store {
        Store::Menu => menu::value(s, o.key),
        Store::Controls => return controls_value(o).unwrap_or_else(|| default_of(o)),
        Store::Options => return super::styles::current(s),
    };
    kept.and_then(|k| o.values.iter().position(|(v, _)| *v == k)).unwrap_or_else(|| default_of(o))
}

/// The value an option has when the file has none: the first, but for the panels' size, the
/// amount the wait's card says and the sticks' speeds and curve, whose defaults are in the middle
/// so that the smaller ones come before them.
pub(super) fn default_of(o: &Start) -> usize {
    let word = match o.key {
        "panel_scale" => "100",
        "panel_wait_detail" => "normal",
        "stick_left" | "stick_right" => "100",
        "stick_curve" => "even",
        _ => return 0,
    };
    o.values.iter().position(|(v, _)| *v == word).unwrap_or(0)
}

/// What the launcher passed for an option of the menu's own file, which is not in it: the rows show
/// it as the value there is. (Kept in the run; written with the next change.) Nothing for a start by
/// hand, whose variables fix their rows ([`fixed`]).
pub(super) fn give_passed(s: &mut State) {
    if !changes::taken() {
        return;
    }
    for o in STARTS.iter().filter(|o| o.store == Store::Menu) {
        let Some(text) = o.first.and_then(passed) else { continue };
        if let Some(i) = meant(o, &text) {
            menu::try_value(s, o.key, (i != default_of(o)).then_some(o.values[i].0));
        }
    }
    if super::menu::console_passed() {
        let now = crate::console::current() == crate::console::Console::SeriesS;
        menu::try_value(s, "console", Some(if now { "series-s" } else { "series-x" }));
    }
}

/// The text the environment (not from the menu's file) or the command line has for `first`.
fn passed(first: &'static str) -> Option<String> {
    if first.starts_with("--") {
        let mut args = std::env::args().skip_while(|a| a != first && !a.starts_with(&format!("{first}=")));
        let found = args.next()?;
        return found.split_once('=').map(|(_, v)| v.to_owned()).or_else(|| args.next());
    }
    let menus = SET_BY_MENU.lock().unwrap_or_else(|e| e.into_inner()).contains(&first);
    std::env::var(first).ok().filter(|v| !v.trim().is_empty() && !menus)
}

/// The value of `o` a variable's text means: its own word, or another the variable takes for it.
fn meant(o: &Start, text: &str) -> Option<usize> {
    let text = text.trim().to_ascii_lowercase();
    let at = |word: &str| o.values.iter().position(|(v, _)| *v == word);
    let word = match (o.key, text.as_str()) {
        ("advisor", _) => return at(if matches!(text.as_str(), "" | "0") { "1" } else { "0" }),
        ("perf_overlay", "small" | "line") => "mini",
        ("perf_overlay", "medium" | "full" | "on") => "1",
        ("display_mode", "window") => "windowed",
        (_, word) => word,
    };
    at(word)
        .or_else(|| match word {
            "on" | "true" | "yes" => at("1"),
            "off" | "false" | "no" => at("0"),
            _ => None,
        })
        .or_else(|| word.parse().ok().and_then(|n: f64| o.values.iter().position(|(v, _)| v.parse::<f64>().is_ok_and(|v| (v - n).abs() < 1e-4))))
        // An amount of memory between two of the list: the row says the nearest, not the default.
        .or_else(|| word.parse().ok().filter(|_| matches!(o.key, "stream_budget" | "card_budget")).and_then(|n| nearest(o, n)))
}

/// The option at its default in the file it is kept in; whether it was not.
pub(super) fn back_to_default(s: &mut State, i: usize) -> bool {
    let o = &STARTS[i];
    match o.store {
        Store::Menu if menu::value(s, o.key).is_some() => {
            menu::set_value(s, o.key, None);
            true
        }
        Store::Controls => mouse::back_to_default(o.key),
        _ => false,
    }
}

/// Whether what goes first (the environment, the command line) fixes the option: not when the
/// launcher that passed it takes back what is changed here.
pub(super) fn fixed(i: usize) -> bool {
    if changes::taken() {
        return false;
    }
    match STARTS[i].first {
        Some(first) if first.starts_with("--") => std::env::args().any(|a| a == first || a.starts_with(&format!("{first}="))),
        Some(var) => std::env::var_os(var).is_some_and(|v| !v.is_empty()) && !SET_BY_MENU.lock().unwrap_or_else(|e| e.into_inner()).contains(&var),
        None => false,
    }
}

/// The variables `hle run` set from the menu's file (not fixed by the user).
static SET_BY_MENU: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Notes that `var` was set from the menu's file at the start.
pub fn set_by_menu(var: &'static str) {
    SET_BY_MENU.lock().unwrap_or_else(|e| e.into_inner()).push(var);
}

/// The sticks' shape as the menu's file has it, given to the reader of the pads: at the start, and
/// at each change.
pub(super) fn give_sticks(s: &State) {
    let [left, right, curve, dead] = ["stick_left", "stick_right", "stick_curve", "stick_dead_zone"]
        .map(|key| start(key).map_or("", |i| STARTS[i].values[current(s, i)].0));
    crate::modules::gameinput::sticks::set(left, right, curve, dead);
}

/// The counter's size `to` kept as the one from the start (`perf_overlay`, whose values are `panel_shown`'s).
fn keep_counter(s: &mut State, to: usize) {
    let o = &STARTS[start("perf_overlay").expect("the counter at the start")];
    menu::set_value(s, o.key, (to != default_of(o)).then_some(o.values[to].0));
    changes::note(o.key, o.values[to].0);
}

/// A start option's words: its name (`label`), or what it does (`about`). The counter is kept by the compact
/// menu alone ([`set`]), which says so.
pub(super) fn words(o: &Start, what: &str) -> &'static str {
    let key = if o.key == "panel_shown" && super::look::compact::on() {
        format!("compact.counter.{what}")
    } else {
        format!("look.start.{}.{what}", o.key)
    };
    hle_core::i18n::lookup(&key).unwrap_or_default()
}

/// A start option set to its value `to` and kept.
pub(super) fn set(s: &mut State, i: usize, to: usize) {
    let o = &STARTS[i];
    let value = o.values[to].0;
    if o.key == "panel_shown" {
        // At once. The full menu keeps none of it: the counter at the start has a row there, `perf_overlay`. The
        // compact one has this row alone, so what is chosen here is the next starts' too (F9 is for this game).
        hle_gpu::overlay::perf::set_size(hle_gpu::overlay::perf::Size::of(to as u32));
        if super::look::compact::on() && start("perf_overlay").is_some_and(|i| !fixed(i)) {
            keep_counter(s, to);
        }
        println!("settings       menu: panel_shown -> {}", name(o.values[to].1));
        return;
    }
    let before = current(s, i);
    match o.store {
        // (On trial: written when it is kept.)
        Store::Menu if super::confirm::holds_start(s, o.key, before, to) => {
            menu::try_value(s, o.key, (to != default_of(o)).then_some(value));
        }
        Store::Menu => {
            menu::set_value(s, o.key, (to != default_of(o) && !value.is_empty()).then_some(value));
            changes::note(o.key, value);
        }
        // (Told by the store itself, which the keys of the game change too.)
        Store::Controls => {
            if let Err(e) = set_controls_value(o.key, value) {
                println!("settings       menu: controls.ini not written ({e})");
            }
        }
        // (At once, by each option's own way.)
        Store::Options => return super::styles::set(s, to),
    }
    if o.store == Store::Controls {
        println!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if o.key == "panel_wait_detail" {
        // At once: the card reads it at its next look.
        hle_gpu::overlay::set_wait_detail(value);
        println!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if o.key.starts_with("panel_") {
        // At once: the panels read it at their next painting.
        hle_gpu::overlay::panels::set(o.key, value);
        println!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if o.key.starts_with("stick_") {
        give_sticks(s);
        println!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if o.key == "display_mode" {
        // Also at once, as Alt+Enter does.
        let now = hle_gpu::set_borderless(value == "borderless");
        println!("settings       menu: display_mode -> {}{}", name(o.values[to].1), if now { "" } else { " at the next start" });
        return;
    }
    if o.key == "ds_trigger_strength" {
        crate::modules::gameinput::set_dualsense_trigger_intensity(value);
        println!("settings       menu: ds_trigger_strength -> {}", name(o.values[to].1));
        return;
    }
    if o.key == "ds_lightbar" {
        crate::modules::gameinput::set_dualsense_lightbar((value != "dynamic").then_some(value));
        println!("settings       menu: ds_lightbar -> {}", name(o.values[to].1));
        return;
    }
    if o.key == "ds_haptics" {
        let now = crate::modules::gameinput::set_dualsense_haptics(value);
        println!(
            "settings       menu: ds_haptics -> {}{}",
            name(o.values[to].1),
            if now { "" } else { " at the next start" }
        );
        return;
    }
    if o.key == "haptics_gain" {
        if let Ok(db) = value.parse::<f32>() {
            crate::modules::gameinput::set_dualsense_haptics_gain_db(db);
        }
        println!("settings       menu: haptics_gain -> {}", name(o.values[to].1));
        return;
    }
    println!("settings       menu: {} at the next start -> {}", o.key, name(o.values[to].1));
}

/// Alt+Enter switched the window (`hle_gpu::on_alt_enter`): the display
/// mode is kept as the menu's row keeps it, so the row shows what is on the
/// screen and the next start opens in it. Nothing is kept while the
/// environment or the command line fixes the option, as it goes first at the
/// next start anyway.
pub(super) fn alt_enter_switched(s: &mut State, borderless: bool) {
    let Some(i) = STARTS.iter().position(|o| o.key == "display_mode") else {
        return;
    };
    if fixed(i) {
        return;
    }
    let o = &STARTS[i];
    let wanted = if borderless { "borderless" } else { "windowed" };
    let to = o.values.iter().position(|(v, _)| *v == wanted).unwrap_or(0);
    if current(s, i) == to {
        return;
    }
    super::confirm::window_switched(s);
    menu::set_value(s, o.key, (to != 0).then_some(o.values[to].0));
    changes::note(o.key, o.values[to].0);
    println!("settings       Alt+Enter: display_mode -> {} (kept for the next start)", name(o.values[to].1));
}

const PERFORMANCE_SETTINGS: &[(&str, &str)] = &[
    ("upscaler_mode", "ultra performance"),
    ("texture_detail", "2 levels down"),
];
const PERFORMANCE_BACKUP_MARKER: &str = "performance_preset_backup";

fn performance_backup_key(key: &str) -> String {
    format!("{PERFORMANCE_BACKUP_MARKER}_{key}")
}

pub(super) fn performance_backup_available(s: &State) -> bool {
    menu::value(s, PERFORMANCE_BACKUP_MARKER).as_deref() == Some("1")
}

/// Apply only the two graphics options with a documented, direct performance
/// trade-off. Save their previous values in menu_style.ini for later restore.
pub(super) fn apply_performance_preset(s: &mut State) {
    let had_backup = performance_backup_available(s);
    let targets: Vec<(usize, &str, super::Pick)> = PERFORMANCE_SETTINGS
        .iter()
        .filter_map(|&(key, value)| {
            let index = s.opts.iter().position(|o| o.def.key == key)?;
            let opt = &s.opts[index];
            if opt.env.is_some() {
                return None;
            }
            Some((index, key, super::parse(opt.def, value)?))
        })
        .collect();

    if targets.is_empty() {
        s.menu.note = Some(hle_core::i18n::text("look.preset.performance.fixed").to_owned());
        return;
    }

    if !had_backup {
        for &(index, key, _) in &targets {
            let opt = &s.opts[index];
            let previous = opt.wanted.map_or_else(
                || "default".to_owned(),
                |i| opt.def.choices[i].text.to_owned(),
            );
            menu::set_value(s, &performance_backup_key(key), Some(&previous));
        }
        menu::set_value(s, PERFORMANCE_BACKUP_MARKER, Some("1"));
    }

    for (index, _, value) in targets {
        menu::change(s, index, value);
    }
    s.menu.note = Some(hle_core::i18n::text("look.preset.performance.applied").to_owned());
}

/// Restore the exact values captured before the first preset application.
pub(super) fn restore_performance_preset(s: &mut State) {
    if !performance_backup_available(s) {
        s.menu.note = Some(hle_core::i18n::text("look.preset.performance.no_backup").to_owned());
        return;
    }

    let previous: Vec<(usize, super::Pick)> = PERFORMANCE_SETTINGS
        .iter()
        .filter_map(|&(key, _)| {
            let value = menu::value(s, &performance_backup_key(key))?;
            let index = s.opts.iter().position(|o| o.def.key == key)?;
            Some((index, super::parse_kept(&mut s.opts[index], &value)?))
        })
        .collect();

    for (index, value) in previous {
        menu::change(s, index, value);
    }
    for &(key, _) in PERFORMANCE_SETTINGS {
        menu::set_value(s, &performance_backup_key(key), None);
    }
    menu::set_value(s, PERFORMANCE_BACKUP_MARKER, None);
    s.menu.note = Some(hle_core::i18n::text("look.preset.performance.restored").to_owned());
}

pub(super) fn toggle_performance_preset(s: &mut State) {
    if performance_backup_available(s) {
        restore_performance_preset(s);
    } else {
        apply_performance_preset(s);
    }
}

// ---------------------------------------------------------------- restart

/// Starts hle again with the same command line and ends this run. The
/// variables `hle run` set from the menu's file are left out, so the new
/// run reads that file again, and so is what the launcher passed for an
/// option changed since ([`changes::for_restart`]). False if the new run could not be started:
/// this run goes on, and nothing of its end (the pipelines' save) is done.
pub(super) fn restart() -> bool {
    restart_with(crate::modules::lifecycle::spawn_after_us, || {
        let most = std::time::Duration::from_secs(20);
        // The menu goes, as at Quit (`menu::quit`): what the end waits for is all the picture says.
        hle_gpu::overlay::hide();
        crate::modules::gameinput::shutdown();
        crate::modules::xgamesave::finish();
        hle_gpu::pipeline::end_window(most, true);
        hle_gpu::pipeline::save_pipeline_cache_at_close(most);
        std::process::exit(0);
    })
}

/// [`restart`] with the new run's start (`spawn`) and this run's end
/// (`end`, which does not return) given. `end` runs only once the new run
/// has started, so a restart that fails leaves the pipelines' save to a
/// later exit.
fn restart_with(
    spawn: impl FnOnce(std::process::Command) -> std::io::Result<std::process::Child>,
    end: impl FnOnce(),
) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut cmd = std::process::Command::new(exe);
    changes::for_restart(&mut cmd, std::env::args_os().skip(1).collect());
    for var in SET_BY_MENU.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        cmd.env_remove(var);
    }
    // The new run waits for this one to end (30 s at most) before it
    // reads anything, so the compiled host pipelines are kept after it has
    // started and before this run ends, with more time for the queued ones
    // than an exit under a console's deadline has.
    match spawn(cmd) {
        Ok(_) => {
            println!("settings       menu: restarting");
            end();
            true
        }
        Err(e) => {
            println!("settings       menu: restart not started ({e})");
            false
        }
    }
}

// ------------------------------------------------------------ shader heap

/// NVIDIA's shader heap for hle.exe as read at the start: none if it
/// could not be read (no NVIDIA driver), else the profile's size in MiB
/// (none: the driver's default, 512).
static HEAP: Mutex<Option<Option<u32>>> = Mutex::new(None);

/// The shader heap as `hle run` read it at the start; said in the log, as
/// device-removed reports need it (the driver's 512 MiB default is a known
/// cause of 0x887A0005, #2925).
pub fn shader_heap_is(read: Option<Option<u32>>) {
    if let Some(line) = heap_line(read) {
        println!("nvidia         {line}");
    }
    *HEAP.lock().unwrap_or_else(|e| e.into_inner()) = read;
}

/// The log's line for the heap read at the start (`None`: no NVIDIA driver,
/// nothing to say).
fn heap_line(read: Option<Option<u32>>) -> Option<String> {
    Some(match read? {
        None => "shader heap: 512 MiB, the driver's default (`hle nv-profile` raises it)".to_owned(),
        Some(mb) => format!("shader heap: {mb} MiB, from the driver profile"),
    })
}

pub(super) fn heap() -> Option<Option<u32>> {
    *HEAP.lock().unwrap_or_else(|e| e.into_inner())
}

/// The sizes `hle nv-profile` sets.
pub(super) const HEAPS: [u32; 2] = [1024, 2048];

/// The heap's size asked of `hle nv-profile` in this run, if any.
static ASKED: Mutex<Option<u32>> = Mutex::new(None);

pub(super) fn asked() -> Option<u32> {
    *ASKED.lock().unwrap_or_else(|e| e.into_inner())
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: *mut std::ffi::c_void,
        verb: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
}

/// Runs `hle nv-profile --mb <mb>` as Administrator (Windows asks first)
/// for hle.exe and the title's executable. True if it was started.
pub(super) fn set_heap(mb: u32) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut params = format!("nv-profile --mb {mb}");
    // `hle run <title exe> ...`: the title's executable by its name.
    if let Some(title) = std::env::args().nth(2).as_deref().and_then(|a| std::path::Path::new(a).file_name().map(|n| n.to_string_lossy().into_owned()))
        && title.to_ascii_lowercase().ends_with(".exe")
    {
        params.push_str(&format!(" --exe \"{title}\""));
    }
    let wide = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, file, params) = (wide("runas"), wide(&exe.to_string_lossy()), wide(&params));
    // SAFETY: zero-ended strings that live through the call; no window.
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), params.as_ptr(), std::ptr::null(), 0) };
    let started = r > 32;
    if started {
        *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(mb);
    }
    println!("settings       menu: shader heap {mb} MiB {}", if started { "asked as Administrator" } else { "not asked (refused)" });
    started
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_restart_whose_new_run_is_not_started_does_not_end_this_run() {
        let mut ended = false;
        let restarted = super::restart_with(|_| Err(std::io::Error::from_raw_os_error(8)), || ended = true);
        assert!(!restarted);
        assert!(!ended, "the pipelines' save is left to a later exit");
    }

    use super::*;

    #[test]
    fn the_counter_chosen_in_the_compact_menu_is_the_one_from_the_start() {
        let dir = std::env::temp_dir().join(format!("hle-counter-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let mut s = State {
            path: dir.join("settings.ini"),
            file: super::super::file::File::parse(&super::super::file::default_text()),
            opts: Vec::new(),
            menu: Default::default(),
            manager: None,
            live: false,
            applied: false,
        };
        let row = super::start("perf_overlay").expect("a row");
        for (to, kept) in [(2, Some("mini")), (3, Some("1")), (0, None)] {
            super::keep_counter(&mut s, to);
            assert_eq!(menu::value(&s, "perf_overlay").as_deref(), kept);
            assert_eq!(super::current(&s, row), to);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_counters_rows_name_its_sizes_in_order() {
        use hle_gpu::overlay::perf::{SIZES, Size};
        for key in ["perf_overlay", "panel_shown"] {
            let values = super::STARTS[super::start(key).expect("a row")].values;
            assert_eq!(values.len(), SIZES as usize, "{key}");
            assert_eq!(values.iter().map(|v| v.0).collect::<Vec<_>>(), ["0", "fps", "mini", "1"], "{key}");
        }
        assert_eq!([0, 1, 2, 3].map(Size::of), [Size::Off, Size::Fps, Size::Line, Size::Full]);
        // The ground's colours are the counter's own, its default first.
        let colours = super::STARTS[super::start("panel_color").expect("a row")].values;
        assert!(colours.iter().map(|v| v.0).eq(hle_gpu::overlay::panels::COLOURS.iter().map(|c| c.0)));
    }

    #[test]
    fn an_option_whose_default_is_in_the_middle_has_it() {
        for (key, word) in [
            ("panel_scale", "100"),
            ("panel_wait_detail", "normal"),
            ("panel_corner", "top-left"),
            ("stick_left", "100"),
            ("stick_right", "100"),
            ("stick_curve", "even"),
            ("stick_dead_zone", "0"),
        ] {
            let o = &STARTS[start(key).expect("a row")];
            assert_eq!(o.values[default_of(o)].0, word, "{key}");
        }
    }

    /// The heap's size reaches the log at the start (#2925), and nothing is
    /// said without an NVIDIA driver.
    #[test]
    fn heap_line_says_the_size_and_nothing_without_an_nvidia_driver() {
        assert_eq!(heap_line(None), None);
        assert_eq!(
            heap_line(Some(None)).as_deref(),
            Some("shader heap: 512 MiB, the driver's default (`hle nv-profile` raises it)")
        );
        assert_eq!(heap_line(Some(Some(2048))).as_deref(), Some("shader heap: 2048 MiB, from the driver profile"));
    }

    #[test]
    fn performance_preset_only_uses_known_picture_settings() {
        for &(key, value) in PERFORMANCE_SETTINGS {
            let setting = hle_game::settings::SETTINGS
                .iter()
                .find(|setting| setting.key == key)
                .unwrap();
            assert_eq!(
                setting.page,
                hle_game::settings::Page::Picture,
                "{key} must remain a tested picture setting"
            );
            assert!(super::super::parse(setting, value).is_some(), "{key} must offer {value}");
        }
    }

    /// Alt+Enter keeps the mode it switched to in the menu's file, the way
    /// the menu's row does: borderless written, windowed (the default) taken
    /// out, and a switch to what is already kept writes nothing.
    #[test]
    fn alt_enter_keeps_the_display_mode_for_the_next_start() {
        if fixed(STARTS.iter().position(|o| o.key == "display_mode").expect("display_mode")) {
            return; // HLE_DISPLAY_MODE set where the tests run: the option is fixed
        }
        let dir = std::env::temp_dir().join(format!("hle-extra-alt-enter-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let mut s = State {
            path: dir.join("settings.ini"),
            file: super::super::file::File::parse(""),
            opts: Vec::new(),
            menu: super::super::menu::Menu::default(),
            manager: None,
            live: false,
            applied: false,
        };
        let kept = |s: &State| menu::value(s, "display_mode");
        alt_enter_switched(&mut s, true);
        let after_on = kept(&s);
        let file_on = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        alt_enter_switched(&mut s, true);
        let after_again = kept(&s);
        alt_enter_switched(&mut s, false);
        let after_off = kept(&s);
        let file_off = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(after_on.as_deref(), Some("borderless"));
        assert!(file_on.contains("display_mode = borderless"), "{file_on:?}");
        assert_eq!(after_again.as_deref(), Some("borderless"));
        assert_eq!(after_off, None);
        assert!(!file_off.contains("display_mode"), "{file_off:?}");
    }

    /// What the launcher passes for an option is one of its row's values, so the row shows it.
    #[test]
    fn the_words_the_launcher_passes_are_values_of_the_rows() {
        for (key, text, word) in [
            ("controls", "mnk", "mnk"),
            ("prompts", "playstation", "playstation"),
            ("ds_triggers", "0", "0"),
            ("ds_haptics", "1", "1"),
            ("fsr_version", "3.1", "3.1"),
            ("perf_overlay", "fps", "fps"),
            ("perf_overlay", "mini", "mini"),
            ("perf_overlay", "medium", "1"),
            ("display_mode", "windowed", "windowed"),
            ("display_mode", "borderless", "borderless"),
            ("stretch", "1", "1"),
            ("advisor", "1", "0"),
            ("stream_budget", "3000", "3000"),
            ("sensitivity", "1.50", "1.5"),
            ("vehicle_auto_center", "off", "0"),
        ] {
            let o = &STARTS[start(key).expect("a row")];
            assert_eq!(meant(o, text).map(|i| o.values[i].0), Some(word), "{key}={text}");
        }
        assert_eq!(meant(&STARTS[start("controls").expect("a row")], "wheel"), None);
    }

    #[test]
    fn a_sensitivity_between_two_values_shows_the_nearer() {
        let o = &STARTS[start("sensitivity").expect("a row")];
        for (at, word) in [(1.0, "1"), (1.1, "1"), (1.2, "1.25"), (0.05, "0.25"), (9.0, "3")] {
            assert_eq!(nearest(o, at).map(|i| o.values[i].0), Some(word), "{at}");
        }
    }

    #[test]
    fn every_start_option_has_a_default_first_and_distinct_values() {
        for o in STARTS {
            let mut seen: Vec<&str> = Vec::new();
            for (v, _) in o.values {
                assert!(!seen.contains(v), "{}: {v} twice", o.key);
                seen.push(v);
            }
        }
    }
}
