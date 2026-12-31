//! `HLE_LEAN_LISTS=1` (opt-in, read once): small pieces of the work a list
//! and its submission cost, done with fewer writes, copies and allocations.
//! What the card is told and what the reports say stay the same; off, each
//! place does as it did before the switch.
//!
//! - The pipelines a list binds, kept for reports alone, are noted by number
//!   and not by name ([`Bound`]).
//! - A pipeline's first bind is asked before it is written
//!   (`crate::pipeline::bound`).
//! - What a queue holds is taken off its front without moving the rest up,
//!   and parts sent as one are brought together once (`crate::queue`,
//!   [`join`]).
//! - The vectors a submission fills have their room from the start
//!   (`crate::list`, `crate::sparse`).
//! - The bytes a readback object is compared in are not zeroed before they
//!   are read over (`crate::copyback::readbacks`).

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};

/// Whether `HLE_LEAN_LISTS` is on now (module comment): the trial cycle turns
/// it off and on (`crate::trialcycle`). Whoever asks keeps the answer for the
/// piece of work it is about.
pub(crate) fn on() -> bool {
    set() && crate::trialcycle::holds(crate::trialcycle::LEAN)
}

/// Whether it is on for the run, cycle or not. Said only when on.
pub(crate) fn set() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = hle_core::switch::on("HLE_LEAN_LISTS");
        if on {
            tracing::info!("lists and submissions with fewer writes and copies (HLE_LEAN_LISTS)");
        }
        on
    })
}

/// The names given a number so far, and the number of each. None ever goes:
/// a report may ask for a pipeline the title released long ago. As many as
/// there are sets of shaders, not pipelines: a name says only its shaders.
#[derive(Default)]
struct Names {
    all: Vec<&'static str>,
    numbers: HashMap<&'static str, u32>,
}

static NAMES: Mutex<Option<Names>> = Mutex::new(None);

/// The number of `name`, one for the whole run: equal names have the same.
pub(crate) fn number(name: &str) -> u32 {
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let names = names.get_or_insert_with(Names::default);
    if let Some(&number) = names.numbers.get(name) {
        return number;
    }
    let (name, number): (&'static str, u32) = (Box::leak(name.into()), names.all.len() as u32);
    names.all.push(name);
    names.numbers.insert(name, number);
    number
}

/// The pipelines a list binds, for reports ([`Bound::names`]): each by its
/// name, or by the [`number`] of its name.
#[derive(Default)]
pub(crate) struct Bound {
    names: BTreeSet<String>,
    /// Some may be there twice, until the vector is full.
    numbers: Vec<u32>,
}

impl Bound {
    /// The least room for numbers: most lists bind fewer pipelines.
    const LEAST: usize = 64;

    pub(crate) fn by_name(&mut self, name: &str) {
        if !self.names.contains(name) {
            self.names.insert(name.to_owned());
        }
    }

    /// One store, in memory the list keeps over its resets. Only a full
    /// vector is looked through: the numbers there twice go, and it grows if
    /// that left it more than half full, so it stays within four times the
    /// pipelines of the list.
    pub(crate) fn by_number(&mut self, number: u32) {
        if self.numbers.len() == self.numbers.capacity() {
            self.numbers.sort_unstable();
            self.numbers.dedup();
            if self.numbers.len() * 2 >= self.numbers.capacity() {
                self.numbers.reserve_exact(self.numbers.capacity().max(Self::LEAST));
            }
        }
        self.numbers.push(number);
    }

    /// The names, each once and in order: the same set whichever way they
    /// were noted.
    pub(crate) fn names(&self) -> BTreeSet<String> {
        let mut names = self.names.clone();
        if !self.numbers.is_empty() {
            let table = NAMES.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(table) = table.as_ref() {
                names.extend(self.numbers.iter().filter_map(|&n| table.all.get(n as usize)).map(|name| name.to_string()));
            }
        }
        names
    }

    pub(crate) fn clear(&mut self) {
        self.names.clear();
        self.numbers.clear();
    }
}

/// Puts `more`, in order, behind `first`: `all` things in the end. Each is
/// moved once, however many vectors there are.
pub(crate) fn join<T>(first: &mut Vec<T>, more: Vec<Vec<T>>, all: usize) {
    if first.capacity() < all {
        let mut joined = Vec::with_capacity(all);
        joined.append(first);
        *first = joined;
    }
    for mut part in more {
        first.append(&mut part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noted by number, by name or both, a list's pipelines read the same as
    /// the set of names kept before; and the numbers do not pile up.
    #[test]
    fn pipelines_by_number_read_as_the_set_of_names() {
        let mut state = 0x0dd0_11ed_beef_cafe_u64;
        let mut next = |n: u64| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        let names: Vec<String> = (0..500).map(|i| format!("[vertex {:x}, pixel {:x}]", i * 7919 % 499, i / 2)).collect();
        let mut bound = Bound::default();
        for _ in 0..400 {
            let mut before = BTreeSet::new();
            let kinds = 1 + next(300);
            for _ in 0..next(2000) {
                let name = &names[next(kinds) as usize];
                if next(20) == 0 {
                    bound.by_name(name);
                } else {
                    bound.by_number(number(name));
                }
                before.insert(name.clone());
            }
            assert_eq!(bound.names(), before);
            assert_eq!(format!("{:?}", bound.names()), format!("{before:?}"));
            assert!(bound.numbers.capacity() <= Bound::LEAST.max(4 * 300), "{}", bound.numbers.capacity());
            bound.clear();
            assert!(bound.names().is_empty());
        }
    }

    #[test]
    fn a_name_keeps_its_number() {
        let (a, b) = (number("lean test: a"), number("lean test: b"));
        assert_ne!(a, b);
        assert_eq!((number("lean test: a"), number("lean test: b")), (a, b));
    }

    #[test]
    fn joined_in_order() {
        for spare in [0, 100] {
            let mut first = Vec::with_capacity(3 + spare);
            first.extend([1, 2, 3]);
            join(&mut first, vec![vec![4], vec![], vec![5, 6]], 6);
            assert_eq!(first, [1, 2, 3, 4, 5, 6]);
        }
    }
}
