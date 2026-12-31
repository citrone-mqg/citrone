//! The search by name over the menu's sections: while one is under way the menu has one section, of
//! the rows whose names answer what is written. Out of it the menu goes on at the row found, in its
//! own section.

use super::super::super::search::{self, ERASE, SEARCH, Search};
use super::super::super::{State, confirm, culprit, extra};
use super::super::{Item, Section, Tab, rows, t};
use super::menu::{BACK, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RESET, RESET_ALL, RIGHT, UP};
use super::{all_tabs, in_hand, label, notice, on};

/// A search and where the menu was before it.
pub(super) struct Finding {
    search: Search,
    tab: usize,
    row: Vec<usize>,
}

/// What the panel shows of it.
#[derive(Clone)]
pub(super) struct Found {
    pub(super) query: String,
    /// The letter in hand on the grid; none while the rows are in hand.
    pub(super) letter: Option<usize>,
}

/// The words of the search: at the foot, on the grid, and where nothing is written or found.
#[derive(Clone)]
pub(super) struct Labels {
    pub(super) search: String,
    pub(super) write: String,
    pub(super) erase: String,
    pub(super) letters: String,
    pub(super) rows: String,
    pub(super) space: String,
    pub(super) name: String,
    pub(super) none: String,
}

impl Labels {
    pub(super) const KEYS: [&str; 8] = [
        "compact.foot.search",
        "compact.foot.write",
        "compact.foot.erase",
        "compact.foot.letters",
        "compact.foot.rows",
        "compact.search.space",
        "compact.search.name",
        "compact.search.none",
    ];

    pub(super) fn now() -> Labels {
        let [search, write, erase, letters, rows, space, name, none] = Labels::KEYS.map(|key| t(key).to_owned());
        Labels { search, write, erase, letters, rows, space, name, none }
    }
}

/// Whether a search is under way: the keyboard writes.
pub(in crate::settings) fn writing(s: &State) -> bool {
    s.menu.look.own.finding.is_some()
}

/// What shows of the search under way.
pub(super) fn shown(s: &State) -> Option<Found> {
    let search = &s.menu.look.own.finding.as_ref()?.search;
    Some(Found { query: search.query.clone(), letter: search.letter })
}

/// The actions of a poll, those of the keys that write taken out.
pub(in crate::settings) fn actions(s: &State, held: u32, pad_buttons: u32, vks: &[u8]) -> u32 {
    if on() { search::actions(writing(s), held, pad_buttons, vks) } else { held }
}

/// The keyboard's share of a poll. True if the panel is to be painted again.
pub(in crate::settings) fn typed(s: &mut State, vks: &[u8]) -> bool {
    let read = !busy(s);
    let Some(finding) = s.menu.look.own.finding.as_mut() else { return false };
    if !finding.search.keys(vks, read) {
        return false;
    }
    finding.search.letter = None;
    s.menu.look.pad = false;
    written(s);
    true
}

/// Whether a press is for a value being chosen or for a question.
fn busy(s: &State) -> bool {
    let look = &s.menu.look;
    look.choosing.is_some() || look.ask_reset || confirm::question(s).is_some() || culprit::on(s)
}

/// What is written changed: the rows are others.
fn written(s: &mut State) {
    s.menu.look.row = vec![0];
    notice(s, &[]);
}

/// The section of the rows found among those of `all`.
pub(super) fn found(s: &State, finding: &Finding, all: &[Tab]) -> Tab {
    const NAME: &str = "compact.search.title";
    let items = all.iter().flat_map(rows).filter(|&item| answers(s, item, &finding.search.query)).collect();
    Tab { name: NAME, sections: vec![Section { title: NAME, items }] }
}

/// Whether a row's name answers what is written: the one it shows, the English one or its key's.
fn answers(s: &State, item: Item, query: &str) -> bool {
    let (shown, own, key) = match item {
        Item::Opt(o) => (label(&s.opts, item).unwrap_or(""), s.opts[o].def.label, s.opts[o].def.key),
        Item::Start(i) => (label(&s.opts, item).unwrap_or(""), "", extra::STARTS[i].key),
        Item::Restart => (t("look.restart.label"), "", "restart"),
        Item::Quit => (t("look.quit.label"), "", "quit"),
        Item::Culprit => (t("culprit.label"), "", ""),
        _ => ("", "", ""),
    };
    search::answers(query, &[shown, own, key])
}

/// The search opens, at its letters if the player has a pad in hand.
fn open(s: &mut State) {
    let look = &mut s.menu.look;
    let letter = look.pad.then_some(0);
    look.own.finding = Some(Finding {
        search: Search::at(letter),
        tab: std::mem::take(&mut look.tab),
        row: std::mem::take(&mut look.row),
    });
    s.menu.note = None;
    written(s);
}

/// The menu as it was before the search, if one was left open.
pub(super) fn dropped(s: &mut State) {
    if let Some(finding) = s.menu.look.own.finding.take() {
        (s.menu.look.tab, s.menu.look.row) = (finding.tab, finding.row);
    }
}

/// The search closes: with something written, at the row in hand in its own section.
fn close(s: &mut State) {
    let asked = s.menu.look.own.finding.as_ref().is_some_and(|f| !f.search.query.is_empty());
    let hand = in_hand(s).filter(|_| asked);
    dropped(s);
    let tabs = all_tabs(s);
    let place = tabs.iter().enumerate().find_map(|(tab, x)| {
        let row = rows(x).iter().position(|&item| Some(item) == hand)?;
        Some((tab, row))
    });
    if let Some((tab, row)) = place {
        let look = &mut s.menu.look;
        look.row.resize(tabs.len(), 0);
        look.tab = tab;
        look.row[tab] = row;
    }
    s.menu.note = None;
    notice(s, &[]);
}

/// Whether the letters are in hand.
pub(super) fn at_letters(s: &State) -> bool {
    s.menu.look.own.finding.as_ref().is_some_and(|f| f.search.letter.is_some())
}

/// The letter `at` of the grid pressed.
pub(super) fn letter(s: &mut State, at: usize) {
    let Some(finding) = s.menu.look.own.finding.as_mut() else { return };
    finding.search.letter = Some(at);
    if finding.search.press() {
        written(s);
    }
}

/// The search's share of a press; the rest of it is given back, if any.
pub(super) fn take(s: &mut State, act: u32) -> Option<u32> {
    let rest = act & !(SEARCH | ERASE);
    if busy(s) {
        return (rest != 0).then_some(rest);
    }
    let (pad, none) = (s.menu.look.pad, in_hand(s).is_none());
    let Some(finding) = s.menu.look.own.finding.as_mut() else {
        if act & SEARCH != 0 {
            open(s);
            return None;
        }
        return (rest != 0).then_some(rest);
    };
    if act & (SEARCH | BACK) != 0 {
        close(s);
        return None;
    }
    let search = &mut finding.search;
    if act & ERASE != 0 {
        if search.erase() {
            written(s);
        }
        return None;
    }
    // (The arrows of a keyboard go through the rows: it writes with its letters.)
    if !pad {
        search.letter = None;
    }
    if let Some(at) = search.letter {
        let changed = if act & (UP | DOWN | LEFT | RIGHT) != 0 {
            search.letter = Some(search::go(at, act));
            false
        } else if act & CONFIRM != 0 {
            search.press()
        } else if act & RESET != 0 {
            search.erase()
        } else {
            if act & RESET_ALL != 0 {
                search.letter = None;
            }
            false
        };
        if changed {
            written(s);
        }
        return None;
    }
    if act & RESET_ALL != 0 {
        search.letter = pad.then_some(0);
        return None;
    }
    // One section, and perhaps no row.
    let rest = rest & !(PREV_PAGE | NEXT_PAGE);
    (rest != 0 && !none).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::super::menu::TOGGLE;
    use super::*;

    #[test]
    fn the_searchs_own_actions_are_not_the_menus() {
        let all = [UP, DOWN, LEFT, RIGHT, CONFIRM, BACK, PREV_PAGE, NEXT_PAGE, RESET, RESET_ALL, TOGGLE, SEARCH, ERASE];
        assert_eq!(all.iter().fold(0u32, |sum, act| sum | act).count_ones() as usize, all.len());
    }
}
