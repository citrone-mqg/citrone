//! Finds the option that spoils the picture: the options changed from their default go back to it,
//! then half of them and half of that at a time have their value again, and each time the player
//! says whether the picture is right. Only the options that take effect while the title runs are
//! looked at.
//!
//! The files are not touched until the end, and then only if the player leaves the option found at
//! its default: whatever ends the game meanwhile, the next start has every value as it was.

use std::time::Instant;

use hle_core::i18n::{format, text};
use hle_game::settings::{Target, When};

use super::confirm::{self, Ask};
use super::look::{Item, compact};
use super::menu::{self, BACK, CONFIRM, RESET};
use super::{Pick, State};

/// One among many, looked for by halves.
#[derive(Debug)]
struct Search {
    /// It is one of these.
    left: Vec<usize>,
    /// Those of them that have their value now, the rest being at their default; none at first.
    on: Vec<usize>,
    /// The questions so far, the one that stands included.
    asked: u32,
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    Ask,
    Found(usize),
    /// The picture is wrong with all of them at their default.
    NotHere,
}

impl Search {
    fn over(all: Vec<usize>) -> Search {
        Search { left: all, on: Vec::new(), asked: 1 }
    }

    /// The questions there can be among `n`.
    fn most(n: usize) -> u32 {
        1 + n.next_power_of_two().trailing_zeros()
    }

    /// The picture is right, or wrong, as things stand.
    fn answer(&mut self, right: bool) -> Next {
        if self.on.is_empty() {
            if !right {
                return Next::NotHere;
            }
        } else if right {
            let on = std::mem::take(&mut self.on);
            self.left.retain(|o| !on.contains(o));
        } else {
            self.left = std::mem::take(&mut self.on);
        }
        if let [one] = self.left[..] {
            return Next::Found(one);
        }
        self.on = self.left[..self.left.len() / 2].to_vec();
        self.asked += 1;
        Next::Ask
    }
}

struct Hunt {
    /// Every option looked at.
    all: Vec<usize>,
    search: Search,
    /// The one, once found: it is at its default, the others have their values.
    found: Option<usize>,
}

#[derive(Default)]
pub(super) struct Culprit {
    hunt: Option<Hunt>,
}

/// Whether an option may be what spoils the picture, and can be tried while the title runs.
fn may_spoil(target: Target, when: When) -> bool {
    !matches!(when, When::Start(_)) && !matches!(target, Target::Language | Target::FirstPerson)
}

/// The options changed from their default that are looked at.
fn suspects(s: &State) -> Vec<usize> {
    s.opts
        .iter()
        .enumerate()
        .filter(|(_, opt)| opt.env.is_none() && opt.wanted.is_some() && may_spoil(opt.def.target, opt.when(s.live)))
        .map(|(o, _)| o)
        .collect()
}

/// Whether a search is under way.
pub(super) fn on(s: &State) -> bool {
    s.menu.culprit.hunt.is_some()
}

/// The search begins, with every option looked at back at its default.
pub(super) fn start(s: &mut State) {
    let all = suspects(s);
    if all.is_empty() {
        s.menu.notes.push(text("culprit.none").to_owned(), false, Instant::now());
        return;
    }
    let names: Vec<&str> = all.iter().map(|&o| s.opts[o].def.key).collect();
    println!("settings       menu: looking for the option that spoils the picture among {}", names.join(", "));
    arrange(s, &all, &[]);
    s.menu.culprit.hunt = Some(Hunt { search: Search::over(all.clone()), all, found: None });
}

/// Of the options `all`, those in `on` run with their value, the others with their default.
fn arrange(s: &mut State, all: &[usize], on: &[usize]) {
    for &o in all {
        let opt = &s.opts[o];
        let to: Pick = if on.contains(&o) { opt.wanted } else { None };
        // (What waits for the title's next frame counts as given.)
        if opt.queued.unwrap_or(opt.running) != to {
            confirm::run_with(s, o, to);
        }
    }
}

/// Every option runs with its value again.
fn restore(s: &mut State, all: &[usize]) {
    arrange(s, all, all);
}

/// A press while a search is under way: an answer, or nothing. False without one.
pub(super) fn take(s: &mut State, act: u32) -> bool {
    let Some(mut hunt) = s.menu.culprit.hunt.take() else { return false };
    if let Some(o) = hunt.found {
        if act & CONFIRM != 0 {
            // Written, as any other change.
            menu::change(s, o, None);
            compact::notice(s, &[Item::Opt(o)]);
        } else if act & BACK != 0 {
            restore(s, &hunt.all);
        } else {
            s.menu.culprit.hunt = Some(hunt);
        }
        return true;
    }
    let right = act & CONFIRM != 0;
    if !right && act & RESET == 0 {
        if act & BACK != 0 {
            restore(s, &hunt.all);
            s.menu.notes.push(text("culprit.stopped").to_owned(), false, Instant::now());
        } else {
            s.menu.culprit.hunt = Some(hunt);
        }
        return true;
    }
    match hunt.search.answer(right) {
        Next::Ask => arrange(s, &hunt.all, &hunt.search.on),
        Next::Found(o) => {
            println!("settings       menu: it is {}", s.opts[o].def.key);
            let others: Vec<usize> = hunt.all.iter().copied().filter(|&other| other != o).collect();
            arrange(s, &hunt.all, &others);
            hunt.found = Some(o);
        }
        Next::NotHere => {
            println!("settings       menu: it is none of them");
            restore(s, &hunt.all);
            s.menu.notes.push(text("culprit.not_here").to_owned(), true, Instant::now());
            return true;
        }
    }
    s.menu.culprit.hunt = Some(hunt);
    true
}

/// The menu closes in the middle of it: every option has its value again.
pub(super) fn closed(s: &mut State) {
    let Some(hunt) = s.menu.culprit.hunt.take() else { return };
    // (A run that ends starts with the file's values anyway.)
    if !crate::modules::lifecycle::title_ending() {
        restore(s, &hunt.all);
        s.menu.notes.push(text("culprit.stopped").to_owned(), true, Instant::now());
    }
}

/// The question that stands.
pub(super) fn question(s: &State) -> Option<Ask> {
    let hunt = s.menu.culprit.hunt.as_ref()?;
    let key = |act: u32, word: &str| (act, text(word).to_owned());
    if let Some(o) = hunt.found {
        let opt = &s.opts[o];
        let (label, value) = (menu::setting_label(opt.def), opt.display_text(opt.wanted));
        return Some(Ask {
            title: format("culprit.found", &[&label]),
            text: format("culprit.found_text", &[&value]),
            keys: vec![key(CONFIRM, "culprit.leave"), key(BACK, "culprit.restore")],
            left: None,
        });
    }
    let (all, on) = (hunt.all.len(), hunt.search.on.len());
    Some(Ask {
        title: text("culprit.title").to_owned(),
        text: format("culprit.text", &[&(all - on), &all, &hunt.search.asked, &Search::most(all)]),
        keys: vec![key(CONFIRM, "culprit.right"), key(RESET, "culprit.wrong"), key(BACK, "culprit.stop")],
        left: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The questions it takes to find `one` of `n`.
    fn asked(n: usize, one: usize) -> u32 {
        let mut search = Search::over((0..n).collect());
        for _ in 0..64 {
            // The picture is right while the one has its default.
            let right = !search.on.contains(&one);
            match search.answer(right) {
                Next::Ask => assert!(!search.on.is_empty() && search.on.len() < search.left.len()),
                Next::Found(found) => {
                    assert_eq!(found, one, "of {n}");
                    return search.asked;
                }
                Next::NotHere => panic!("{one} of {n} not found"),
            }
        }
        panic!("no end for {one} of {n}");
    }

    #[test]
    fn it_finds_the_one_in_as_many_questions_as_it_says() {
        for n in 1..=40 {
            let most = (0..n).map(|one| asked(n, one)).max();
            assert_eq!(most, Some(Search::most(n)), "{n}");
        }
    }

    #[test]
    fn a_picture_wrong_with_every_default_is_none_of_them() {
        assert_eq!(Search::over(vec![4, 7, 9]).answer(false), Next::NotHere);
        assert_eq!(Search::over(vec![4]).answer(true), Next::Found(4));
    }

    #[test]
    fn only_options_that_can_be_tried_in_the_run_are_looked_at() {
        let looked_at = |key: &str| {
            let def = hle_game::settings::SETTINGS.iter().find(|s| s.key == key).expect(key);
            may_spoil(def.target, def.when)
        };
        for key in ["upscaler", "taa", "gamma", "shadow_soft_shadows", "frame_generation"] {
            assert!(looked_at(key), "{key}");
        }
        for key in ["resolution", "rt_local_shadows", "language", "first_person"] {
            assert!(!looked_at(key), "{key}");
        }
    }
}
