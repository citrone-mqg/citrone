//! While a key is held (C, a pad's right stick pressed) the game shows the values the options had
//! when the menu opened: the same view without the changes and, let go, with them. Only what shows
//! on the next frame is compared; an option that makes the picture again or reads the disk would
//! make the two sides two moments. Nothing is written.

use std::time::Instant;

use hle_core::i18n::{format, text};
use hle_game::settings::{Target, When};

use super::look::compact;
use super::{Pick, State, confirm, menu};

const KEY: u8 = 0x43;
const BUTTON: u32 = 0x2000;

#[derive(Default)]
pub(super) struct Before {
    /// The options' values as the menu opened, by their place in the state.
    opened: Vec<Pick>,
    /// The key was down at the last look.
    down: bool,
    /// The options that have that value again while the key is held.
    held: Vec<usize>,
}

/// Whether a change of an option shows on the next frame, and is one of the picture.
fn compares(key: &str, target: Target, when: When) -> bool {
    when == When::Now
        && key != "frame_rate"
        && matches!(
            target,
            Target::Field { .. } | Target::Sharpening | Target::Exposure | Target::HudPlacement | Target::HudScale
        )
}

/// The options changed since the menu opened that can be compared.
fn changed(s: &State) -> Vec<usize> {
    s.opts
        .iter()
        .zip(&s.menu.before.opened)
        .enumerate()
        .filter(|(_, (opt, before))| {
            opt.env.is_none() && opt.wanted != **before && compares(opt.def.key, opt.def.target, opt.when(s.live))
        })
        .map(|(o, _)| o)
        .collect()
}

/// The menu opens. (A key already down is not a press.)
pub(super) fn opened(s: &mut State) {
    s.menu.before = Before { opened: s.opts.iter().map(|o| o.wanted).collect(), down: true, held: Vec::new() };
}

/// Whether there is something to compare.
pub(super) fn some(s: &State) -> bool {
    !changed(s).is_empty()
}

/// The key's share of a poll: none if it is not held, else whether the panel is to be painted again.
/// While it is held nothing else is taken.
pub(super) fn poll(s: &mut State, pad_buttons: u32, vks: &[u8]) -> Option<bool> {
    let down = pad_buttons == BUTTON || vks.contains(&KEY);
    let was = std::mem::replace(&mut s.menu.before.down, down);
    if !s.menu.before.held.is_empty() {
        if !down {
            let_go(s);
        }
        return Some(!down);
    }
    // (A question about a value on trial, or a search, has the run's values in its hands.)
    if !down || was || !compact::on() || confirm::question(s).is_some() || super::culprit::on(s) {
        return None;
    }
    let held = changed(s);
    if held.is_empty() {
        s.menu.notes.push(text("before.none").to_owned(), false, Instant::now());
        return Some(true);
    }
    for &o in &held {
        let before = s.menu.before.opened[o];
        confirm::run_with(s, o, before);
    }
    s.menu.before.held = held;
    Some(true)
}

/// The values chosen again.
pub(super) fn let_go(s: &mut State) {
    for o in std::mem::take(&mut s.menu.before.held) {
        let chosen = s.opts[o].wanted;
        confirm::run_with(s, o, chosen);
    }
}

/// What the game shows while the key is held.
pub(super) fn words(s: &State) -> Option<String> {
    let before = &s.menu.before;
    let values: Vec<String> = before
        .held
        .iter()
        .map(|&o| {
            let opt = &s.opts[o];
            format!("{}: {}", menu::setting_label(opt.def), opt.display_text(before.opened[o]))
        })
        .collect();
    (!values.is_empty()).then(|| format("before.now", &[&values.join(", ")]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_shows_on_the_next_frame_is_compared() {
        let compared = |key: &str| {
            let def = hle_game::settings::SETTINGS.iter().find(|s| s.key == key).expect(key);
            compares(def.key, def.target, def.when)
        };
        for key in ["gamma", "exposure", "upscaler_sharpening", "motion_blur_scale", "rt_directional_shadows"] {
            assert!(compared(key), "{key}");
        }
        // The picture made again, the swap chain, the disk, the next start, and no picture at all.
        for key in ["upscaler", "taa", "frame_generation", "texture_detail", "resolution", "first_person", "language", "frame_rate"] {
            assert!(!compared(key), "{key}");
        }
    }
}
