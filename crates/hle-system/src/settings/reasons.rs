//! Why a row of the menu cannot be used, as the others stand or on this PC, and what turns on the
//! thing it lacks. The menu writes the reason under the row's name and gives the rest a key.
//!
//! Only what is missing is turned on. Where a row does nothing because something else is on (the
//! title's render scale under an upscaler), the reason is all there is: what to give up is the
//! player's choice, not a key's.

use hle_core::i18n::{format, text};
use hle_gpu::dlss;

use crate::modules::gameinput::mouse::{self, ControlsMode};

use super::look::{Item, compact};
use super::{State, extra, menu, parse};

/// Why a row cannot be used, in a few words, and what turns on what it lacks.
pub(super) struct Why {
    pub(super) text: String,
    pub(super) fix: Option<Fix>,
}

/// What turns on what a row lacks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Fix {
    /// The message key of what it does.
    pub(super) words: &'static str,
    act: Act,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Act {
    /// An option, by its key, to a value as the settings file has it.
    Opt(&'static str, &'static str),
    /// A start option to a value as the menu's file has it.
    Start(&'static str, &'static str),
    /// The mouse and keyboard, off in `controls.ini`.
    Mouse,
}

const UPSCALER_ON: Fix = Fix { words: "compact.fix.upscaler", act: Act::Opt("upscaler", "default") };
const FSR_ON: Fix = Fix { words: "compact.fix.fsr", act: Act::Opt("upscaler", "fsr") };
const GENERATION_ON: Fix = Fix { words: "compact.fix.generation", act: Act::Opt("frame_generation", "2x") };
const BLUR_ON: Fix = Fix { words: "compact.fix.blur", act: Act::Opt("motion_blur", "on") };
const TRIGGERS_ON: Fix = Fix { words: "compact.fix.triggers", act: Act::Start("ds_triggers", "auto") };
const HAPTICS_ON: Fix = Fix { words: "compact.fix.haptics", act: Act::Start("ds_haptics", "auto") };
/// The next start is to take the pad alone.
const MOUSE_AT_START: Fix = Fix { words: "compact.fix.mouse", act: Act::Start("controls", "auto") };
const MOUSE_ON: Fix = Fix { words: "compact.fix.mouse", act: Act::Mouse };

/// What answers the title's upscaler as the rows stand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Upscaler {
    Off,
    /// Asked for, and not there in this run.
    Missing,
    Dlss,
    Fsr,
    Ditto,
}

/// The upscaler for the value chosen (none: the default, DLSS where it is there, else FSR).
fn upscaler(chosen: Option<f64>, missing: impl Fn(u32) -> bool) -> Upscaler {
    let asked = match chosen {
        Some(v) => v as u32,
        None if missing(dlss::DLSS) => dlss::FSR,
        None => dlss::DLSS,
    };
    match asked {
        dlss::OWN => Upscaler::Off,
        asked if missing(asked) => Upscaler::Missing,
        dlss::DLSS => Upscaler::Dlss,
        dlss::FSR => Upscaler::Fsr,
        _ => Upscaler::Ditto,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mouse {
    On,
    /// The controls chosen are the pad's alone.
    PadOnly,
    /// Off in `controls.ini`.
    Off,
}

/// What a row's use goes by.
#[derive(Clone, Copy)]
struct Facts {
    /// The card's maker (asked only for the rows that go by it).
    maker: &'static str,
    upscaler: Upscaler,
    /// The upscaler's default has DLSS or FSR to take.
    default_there: bool,
    fsr_there: bool,
    /// Frame generation is chosen, and it runs.
    generation: bool,
    generating: bool,
    blur_off: bool,
    /// The frame rate has a cap.
    capped: bool,
    mouse: Mouse,
    dualsense: bool,
    triggers_off: bool,
    haptics_off: bool,
    /// The title's own numbers of people and of vehicles can be changed in this build of it.
    crowd: bool,
    traffic: bool,
}

/// Why the row `key` cannot be used: the message key of the reason, and what mends it.
fn why(key: &str, f: &Facts) -> Option<(&'static str, Option<Fix>)> {
    let upscales = !matches!(f.upscaler, Upscaler::Off | Upscaler::Missing);
    let no_upscaler = if f.upscaler == Upscaler::Off {
        ("compact.why.upscaler_off", f.default_there.then_some(UPSCALER_ON))
    } else {
        ("compact.why.upscaler_missing", None)
    };
    Some(match key {
        "reflex" if f.maker != "NVIDIA" => ("compact.why.nvidia", None),
        "antilag2" if f.maker != "AMD" => ("compact.why.amd", None),
        "antilag2" if f.generating => ("compact.why.generation_on", None),
        "upscaler_mode" | "frame_generation" | "upscaler_sharpening" if !upscales => no_upscaler,
        "upscaler_sharpening" if f.upscaler == Upscaler::Ditto => ("compact.why.ditto_sharpens", None),
        "fsr_version" if f.upscaler != Upscaler::Fsr => ("compact.why.fsr_only", f.fsr_there.then_some(FSR_ON)),
        "frame_generator" if !f.generation => ("compact.why.generation_off", Some(GENERATION_ON)),
        "frame_generator" if !upscales => no_upscaler,
        "scaling_mode" if upscales => ("compact.why.upscaler_on", None),
        "motion_blur_scale" if f.blur_off => ("compact.why.blur_off", Some(BLUR_ON)),
        "sync_interval" if f.capped => ("compact.why.capped", None),
        "sensitivity" | "invert_y" | "wheel_invert" if f.mouse == Mouse::PadOnly => {
            ("compact.why.mouse_off", Some(MOUSE_AT_START))
        }
        "sensitivity" | "invert_y" | "wheel_invert" if f.mouse == Mouse::Off => {
            ("compact.why.mouse_off", Some(MOUSE_ON))
        }
        key if of_dualsense(key) && !f.dualsense => ("compact.why.dualsense", None),
        "ds_trigger_strength" if f.triggers_off => ("compact.why.triggers_off", Some(TRIGGERS_ON)),
        "haptics_gain" if f.haptics_off => ("compact.why.haptics_off", Some(HAPTICS_ON)),
        "crowd_density" if !f.crowd => ("compact.why.build", None),
        "traffic_density" if !f.traffic => ("compact.why.build", None),
        _ => return None,
    })
}

/// Whether a row is of the DualSense alone.
fn of_dualsense(key: &str) -> bool {
    key.starts_with("ds_") || key == "haptics_gain"
}

/// A start option's value as the menu's file has it; none for one fixed elsewhere.
fn kept(s: &State, key: &str) -> Option<&'static str> {
    let i = extra::start(key)?;
    (!extra::fixed(i)).then(|| extra::STARTS[i].values[extra::current(s, i)].0)
}

fn mouse_as_chosen(s: &State) -> Mouse {
    let pad_now = mouse::controls_mode() == ControlsMode::Pad;
    let pad_only = kept(s, "controls").map_or(pad_now, |v| v == "pad");
    if pad_only {
        Mouse::PadOnly
    } else if !pad_now && !mouse::live_enabled() {
        Mouse::Off
    } else {
        Mouse::On
    }
}

/// The facts for the row `key`. What reads a file or asks a device is asked only for the rows that
/// go by it.
fn facts(s: &State, key: &str) -> Facts {
    let chosen = |k: &str| compact::value(s, k);
    // (With none chosen, the title's own where it is known.)
    let as_is = |k: &str| chosen(k).or_else(|| s.opts.iter().find(|o| o.def.key == k).and_then(|o| o.title));
    let off = |row: &str, by: &str| key == row && kept(s, by) == Some("0");
    Facts {
        maker: if matches!(key, "reflex" | "antilag2") { compact::maker() } else { "" },
        upscaler: upscaler(chosen("upscaler"), dlss::unavailable),
        default_there: !(dlss::unavailable(dlss::DLSS) && dlss::unavailable(dlss::FSR)),
        fsr_there: !dlss::unavailable(dlss::FSR),
        generation: chosen("frame_generation").is_some_and(|v| v != 0.0),
        generating: hle_gpu::overlay::facts::generated(),
        blur_off: as_is("motion_blur") == Some(0.0),
        capped: as_is("frame_rate").is_some_and(|v| v != 0.0),
        mouse: if matches!(key, "sensitivity" | "invert_y" | "wheel_invert") { mouse_as_chosen(s) } else { Mouse::On },
        dualsense: !of_dualsense(key) || compact::playstation_pad(),
        triggers_off: off("ds_trigger_strength", "ds_triggers"),
        haptics_off: off("haptics_gain", "ds_haptics"),
        crowd: crate::population::crowd_status().is_empty(),
        traffic: crate::population::traffic_status().is_empty(),
    }
}

/// Why `item` cannot be used on this PC or as the others stand; none where it can.
pub(super) fn of(s: &State, item: Item) -> Option<Why> {
    let fixed = |by: Option<&str>| Some(Why { text: format("compact.why.fixed", &[&by.unwrap_or_default()]), fix: None });
    let key = match item {
        Item::Opt(o) if s.opts[o].env.is_some() => return fixed(s.opts[o].def.env),
        Item::Opt(o) => s.opts[o].def.key,
        Item::Start(i) if extra::fixed(i) => return fixed(extra::STARTS[i].first),
        Item::Start(i) => extra::STARTS[i].key,
        _ => return None,
    };
    let (words, fix) = why(key, &facts(s, key))?;
    Some(Why { text: text(words).to_owned(), fix: fix.filter(|f| f.free(s)) })
}

impl Fix {
    /// The row it changes; none for the mouse's switch, which has none here.
    pub(super) fn item(self, s: &State) -> Option<Item> {
        match self.act {
            Act::Opt(key, _) => s.opts.iter().position(|o| o.def.key == key).map(Item::Opt),
            Act::Start(key, _) => extra::start(key).map(Item::Start),
            Act::Mouse => None,
        }
    }

    /// Whether what it changes can be changed here: not where a variable has fixed it.
    fn free(self, s: &State) -> bool {
        match self.item(s) {
            Some(Item::Opt(o)) => s.opts[o].env.is_none(),
            Some(Item::Start(i)) => !extra::fixed(i),
            _ => self.act == Act::Mouse,
        }
    }

    /// Does it, by the menu's own way of changing a row, and notes what is on now. The row changed.
    pub(super) fn apply(self, s: &mut State) -> Option<Item> {
        let item = self.item(s);
        let note = match (self.act, item) {
            (Act::Opt(_, to), Some(Item::Opt(o))) => {
                if let Some(pick) = parse(s.opts[o].def, to) {
                    menu::change(s, o, pick);
                }
                let opt = &s.opts[o];
                format!("{}: {}", menu::setting_label(opt.def), opt.display_text(opt.wanted))
            }
            (Act::Start(key, to), Some(Item::Start(i))) => {
                let values = extra::STARTS[i].values;
                let to = values.iter().position(|v| v.0 == to).unwrap_or(0);
                extra::set(s, i, to);
                format!("{}: {}", text(&format!("look.start.{key}.label")), extra::name(values[to].1))
            }
            _ => match mouse::set_live_enabled(true) {
                Ok(_) => text("compact.fix.mouse_done").to_owned(),
                Err(e) => format!("controls.ini: {e}"),
            },
        };
        s.menu.note = Some(note);
        item
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PC and rows with nothing in the way of any row but the render scale and Reflex.
    const FREE: Facts = Facts {
        maker: "AMD",
        upscaler: Upscaler::Fsr,
        default_there: true,
        fsr_there: true,
        generation: true,
        generating: false,
        blur_off: false,
        capped: false,
        mouse: Mouse::On,
        dualsense: true,
        triggers_off: false,
        haptics_off: false,
        crowd: true,
        traffic: true,
    };

    const ROWS: [&str; 19] = [
        "upscaler",
        "upscaler_mode",
        "fsr_version",
        "frame_generation",
        "frame_generator",
        "antilag2",
        "sync_interval",
        "upscaler_sharpening",
        "exposure",
        "motion_blur",
        "motion_blur_scale",
        "crowd_density",
        "traffic_density",
        "controls",
        "sensitivity",
        "ds_triggers",
        "ds_trigger_strength",
        "ds_haptics",
        "haptics_gain",
    ];

    #[test]
    fn a_row_with_nothing_in_its_way_has_no_reason() {
        for key in ROWS {
            assert_eq!(why(key, &FREE), None, "{key}");
        }
        assert_eq!(why("scaling_mode", &FREE), Some(("compact.why.upscaler_on", None)));
        assert_eq!(why("reflex", &FREE), Some(("compact.why.nvidia", None)));
    }

    #[test]
    fn a_row_that_lacks_something_has_what_turns_it_on() {
        let off = Facts { upscaler: Upscaler::Off, ..FREE };
        for key in ["upscaler_mode", "frame_generation", "frame_generator", "upscaler_sharpening"] {
            assert_eq!(why(key, &off), Some(("compact.why.upscaler_off", Some(UPSCALER_ON))), "{key}");
        }
        assert_eq!(why("scaling_mode", &off), None);
        // One thing after the other: the generation first, then the upscaler it goes by.
        let both = Facts { generation: false, ..off };
        assert_eq!(why("frame_generator", &both), Some(("compact.why.generation_off", Some(GENERATION_ON))));
        let dlss = Facts { upscaler: Upscaler::Dlss, ..FREE };
        assert_eq!(why("fsr_version", &dlss), Some(("compact.why.fsr_only", Some(FSR_ON))));
        assert_eq!(why("motion_blur_scale", &Facts { blur_off: true, ..FREE }).and_then(|w| w.1), Some(BLUR_ON));
        assert_eq!(why("invert_y", &Facts { mouse: Mouse::PadOnly, ..FREE }).and_then(|w| w.1), Some(MOUSE_AT_START));
        assert_eq!(why("invert_y", &Facts { mouse: Mouse::Off, ..FREE }).and_then(|w| w.1), Some(MOUSE_ON));
        assert_eq!(why("haptics_gain", &Facts { haptics_off: true, ..FREE }).and_then(|w| w.1), Some(HAPTICS_ON));
    }

    #[test]
    fn what_cannot_be_had_is_not_offered() {
        let nothing = Facts { upscaler: Upscaler::Off, default_there: false, fsr_there: false, ..FREE };
        assert_eq!(why("upscaler_mode", &nothing), Some(("compact.why.upscaler_off", None)));
        assert_eq!(why("fsr_version", &nothing), Some(("compact.why.fsr_only", None)));
        let missing = Facts { upscaler: Upscaler::Missing, ..nothing };
        assert_eq!(why("frame_generation", &missing), Some(("compact.why.upscaler_missing", None)));
        // The title's own scale is what is left then.
        assert_eq!(why("scaling_mode", &missing), None);
        let pad = Facts { dualsense: false, triggers_off: true, ..FREE };
        assert_eq!(why("ds_trigger_strength", &pad), Some(("compact.why.dualsense", None)));
        // Nothing is turned off for a row's sake.
        assert_eq!(why("antilag2", &Facts { generating: true, ..FREE }), Some(("compact.why.generation_on", None)));
    }

    #[test]
    fn the_default_upscaler_is_the_one_that_is_there() {
        assert_eq!(upscaler(None, |_| false), Upscaler::Dlss);
        assert_eq!(upscaler(None, |u| u == dlss::DLSS), Upscaler::Fsr);
        assert_eq!(upscaler(None, |_| true), Upscaler::Missing);
        assert_eq!(upscaler(Some(0.0), |_| false), Upscaler::Off);
        assert_eq!(upscaler(Some(3.0), |u| u == dlss::DLSS), Upscaler::Ditto);
        assert_eq!(upscaler(Some(3.0), |u| u == dlss::DITTO), Upscaler::Missing);
    }

    #[test]
    fn what_a_fix_sets_is_there_to_be_set() {
        for fix in [UPSCALER_ON, FSR_ON, GENERATION_ON, BLUR_ON, TRIGGERS_ON, HAPTICS_ON, MOUSE_AT_START, MOUSE_ON] {
            match fix.act {
                Act::Opt(key, to) => {
                    let def = hle_game::settings::SETTINGS.iter().find(|d| d.key == key).expect("an option");
                    assert!(parse(def, to).is_some(), "{key} = {to}");
                }
                Act::Start(key, to) => {
                    let start = &extra::STARTS[extra::start(key).expect("a start option")];
                    assert!(start.values.iter().any(|v| v.0 == to), "{key} = {to}");
                }
                Act::Mouse => {}
            }
            assert!(hle_core::i18n::lookup(fix.words).is_some(), "{}", fix.words);
        }
        for key in [
            "compact.fix.mouse_done",
            "compact.why.blur_off",
            "compact.why.build",
            "compact.why.capped",
            "compact.why.ditto_sharpens",
            "compact.why.fsr_only",
            "compact.why.generation_on",
            "compact.why.haptics_off",
            "compact.why.mouse_off",
            "compact.why.triggers_off",
            "compact.why.upscaler_missing",
        ] {
            assert!(hle_core::i18n::lookup(key).is_some(), "{key}");
        }
    }
}
