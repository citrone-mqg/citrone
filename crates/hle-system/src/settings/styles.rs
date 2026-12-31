//! The picture's styles: gamma, exposure and sharpening set together, each by its own option, and
//! the player's own values kept to come back to. No colour is changed: the layer has no pass for
//! that.
//!
//! The menu's file keeps the style that is on and the player's values, written before the first of
//! them is changed. A value the player changes while a style is on is the player's from then on;
//! once all of a style's are, no style is on.

use hle_game::settings::SETTINGS;

use super::{Pick, State, menu, parse};

/// The row's key (`super::extra::STARTS`), and in the menu's file the style that is on.
pub(super) const KEY: &str = "picture_style";
/// In the menu's file: the player's values, in [`OPTIONS`]' order.
const OWN: &str = "picture_style_own";

/// What a style sets.
const OPTIONS: [&str; 3] = ["gamma", "exposure", "upscaler_sharpening"];

/// A pick for each of [`OPTIONS`].
type Set = [Pick; 3];

/// The styles by the row's values after the first (which is none: the player's own), and what each
/// sets, as the settings file has it. A higher gamma makes the shadows lighter; 15 is the title's.
const STYLES: [(&str, [&str; 3]); 3] =
    [("cinema", ["13", "-0.25", "default"]), ("neon", ["12", "+0.25", "0.6"]), ("night", ["18", "default", "0.3"])];

fn pick_of(key: &str, text: &str) -> Option<Pick> {
    SETTINGS.iter().find(|d| d.key == key).and_then(|d| parse(d, text))
}

fn style(i: usize) -> Set {
    std::array::from_fn(|n| pick_of(OPTIONS[n], STYLES[i].1[n]).flatten())
}

/// The options' values as the settings file has them now.
fn now(s: &State) -> Set {
    OPTIONS.map(|key| s.opts.iter().find(|o| o.def.key == key).and_then(|o| o.wanted))
}

/// The style the menu's file names.
fn kept(s: &State) -> Option<usize> {
    let name = menu::value(s, KEY)?;
    STYLES.iter().position(|style| style.0 == name)
}

/// The player's values as the menu's file has them.
fn read(text: &str) -> Set {
    let mut texts = text.split(',').map(str::trim);
    std::array::from_fn(|n| texts.next().and_then(|text| pick_of(OPTIONS[n], text)).flatten())
}

/// What [`read`] reads.
fn written(set: Set) -> String {
    let texts: [&str; 3] = std::array::from_fn(|n| {
        let choices = SETTINGS.iter().find(|d| d.key == OPTIONS[n]).map(|d| d.choices).unwrap_or_default();
        set[n].and_then(|i| choices.get(i)).map_or("default", |c| c.text)
    });
    texts.join(", ")
}

/// Whether a style is still on: one of the values it sets is.
fn on(style: Set, now: Set) -> bool {
    style.iter().zip(&now).any(|(style, now)| style.is_some() && style == now)
}

/// The player's values under a style: those kept, but for the ones changed since.
fn own(style: Set, now: Set, kept: Set) -> Set {
    std::array::from_fn(|n| if now[n] == style[n] { kept[n] } else { now[n] })
}

/// The row's value: 0 the player's own, else the style that is on.
pub(super) fn current(s: &State) -> usize {
    kept(s).filter(|&i| on(style(i), now(s))).map_or(0, |i| i + 1)
}

/// The row given its value `to`.
pub(super) fn set(s: &mut State, to: usize) {
    let now = now(s);
    let own = match kept(s) {
        Some(i) => own(style(i), now, read(&menu::value(s, OWN).unwrap_or_default())),
        None => now,
    };
    let chosen = to.checked_sub(1).filter(|&i| i < STYLES.len());
    if let Some(i) = chosen {
        menu::set_value(s, OWN, Some(&written(own)));
        menu::set_value(s, KEY, Some(STYLES[i].0));
    }
    for (key, pick) in OPTIONS.into_iter().zip(chosen.map_or(own, style)) {
        // (One fixed by a variable stays as it is.)
        if let Some(o) = s.opts.iter().position(|o| o.def.key == key)
            && s.opts[o].env.is_none()
        {
            menu::change(s, o, pick);
        }
    }
    if chosen.is_none() {
        forget(s);
    }
    println!("settings       menu: {KEY} -> {}", chosen.map_or("the player's own", |i| STYLES[i].0));
}

/// After a press: a style none of whose values is on any more is taken out of the menu's file.
pub(super) fn settle(s: &mut State) {
    if current(s) == 0 && menu::value(s, KEY).is_some() {
        forget(s);
    }
}

fn forget(s: &mut State) {
    for key in [KEY, OWN] {
        if menu::value(s, key).is_some() {
            menu::set_value(s, key, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_sets_what_the_options_have() {
        for (name, texts) in STYLES {
            for (key, text) in OPTIONS.iter().zip(texts) {
                assert!(pick_of(key, text).is_some(), "{name}: {key} = {text}");
            }
        }
        let row = &super::super::extra::STARTS[super::super::extra::start(KEY).expect("a row")];
        assert!(row.values.iter().skip(1).map(|v| v.0).eq(STYLES.iter().map(|style| style.0)));
        // No two are the same picture.
        assert!((0..3).all(|i| (0..i).all(|j| style(i) != style(j))));
    }

    #[test]
    fn the_players_values_are_written_as_they_are_read() {
        for set in [[None; 3], style(0), style(1), style(2), [Some(20), None, Some(5)]] {
            assert_eq!(read(&written(set)), set);
        }
        assert_eq!(read(""), [None; 3]);
        assert_eq!(read("15, nonsense"), [Some(15), None, None]);
    }

    #[test]
    fn a_value_changed_under_a_style_is_the_players() {
        let (cinema, mine) = (style(0), [Some(20), Some(8), Some(3)]);
        assert_eq!(own(cinema, cinema, mine), mine);
        let mut tuned = cinema;
        tuned[0] = Some(9);
        assert_eq!(own(cinema, tuned, mine), [Some(9), Some(8), Some(3)]);
        assert!(on(cinema, tuned));
        tuned[1] = None;
        assert!(!on(cinema, tuned), "what a style leaves alone does not keep it on");
    }

    #[test]
    fn the_players_values_come_back_after_the_styles() {
        let dir = std::env::temp_dir().join(format!("hle-styles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let mut s = State {
            path: dir.join("settings.ini"),
            file: super::super::file::File::parse(&super::super::file::default_text()),
            opts: SETTINGS
                .iter()
                .map(|def| super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
                .collect(),
            menu: Default::default(),
            manager: None,
            live: false,
            applied: false,
        };
        let gamma = s.opts.iter().position(|o| o.def.key == "gamma").expect("gamma");
        menu::change(&mut s, gamma, Some(20));
        let mine = now(&s);
        set(&mut s, 1);
        let first = (current(&s), now(&s), menu::value(&s, OWN));
        set(&mut s, 2);
        let second = (current(&s), now(&s), menu::value(&s, OWN));
        set(&mut s, 0);
        let back = (current(&s), now(&s), menu::value(&s, KEY), menu::value(&s, OWN));
        // Every value set by hand: the style goes, and the file forgets it.
        set(&mut s, 1);
        for (key, pick) in OPTIONS.into_iter().zip([Some(1), Some(1), Some(1)]) {
            let o = s.opts.iter().position(|o| o.def.key == key).expect("an option");
            menu::change(&mut s, o, pick);
        }
        settle(&mut s);
        let after = (current(&s), menu::value(&s, KEY), menu::value(&s, OWN));
        set(&mut s, 0);
        for key in OPTIONS {
            let o = s.opts.iter().position(|o| o.def.key == key).expect("an option");
            menu::change(&mut s, o, None);
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(first, (1, style(0), Some("20, default, default".to_owned())));
        assert_eq!(second, (2, style(1), Some("20, default, default".to_owned())));
        assert_eq!(back, (0, mine, None, None));
        assert_eq!(after, (0, None, None));
    }
}
