//! One hold of all the host copies a heap pass's list may read, at the cost
//! of those that changed (`crate::draw` `Picks::given`,
//! `HLE_HEAP_HOLD_ONCE=1`).
//!
//! The views of a heap that shaders pick by index read some 6,300 host
//! copies, and each must live until the list of the pass that found it has
//! run. They are nearly the same at every pass, yet a hold of each, or a new
//! snapshot of them all whenever one had changed, wrote every copy's count:
//! memory nothing else had warm.
//!
//! Here the copies are held by a set kept from pass to pass ([`Standing`]),
//! and a list holds a [`Ticket`] of it, which names no copy. A copy that
//! leaves the set is handed to the tickets given out while it was in it, and
//! goes with the last of them. No other copy is touched, and there is no
//! order and no place to keep: a copy's change costs the same however many
//! there are, and however long the run.
//!
//! At any time the copies that were in the set when a ticket was given out
//! are those still in it that came before the ticket, and those handed to
//! the ticket: each is in one of the two.
//!
//! A set is changed by its owner alone, under the owner's lock. A ticket is
//! let go by whoever resets its list, on any thread; its own lock guards the
//! copies handed to it and nothing else is taken under it.

use std::collections::hash_map::Entry;
use std::sync::{Arc, Mutex, Weak};

/// What a list keeps until it has run: every copy that was in the set when
/// it was given out lives as long ([`Standing::ticket`]).
pub(crate) struct Ticket<T> {
    /// The tickets of the set given out before it.
    number: u64,
    /// Of its copies, those that have left the set since.
    left: Mutex<Vec<Arc<T>>>,
}

/// What a copy wants of a pass besides living until the pass's list has run.
/// It must never change for a copy: it is asked once, as the copy comes.
pub(crate) enum Kind<O> {
    Held,
    /// It is a buffer object's: the list's use of the object is noted while
    /// a write lock on the object is open.
    Object(Arc<O>),
    /// Its card buffer follows title memory: it is brought up to date.
    Mirrored,
}

/// The copies in a set that a pass looks at one by one, in no order.
pub(crate) struct Few<T, O> {
    /// The mirrored ones, each with the span its views cover.
    pub(crate) mirrored: Vec<(Arc<T>, u64, u64)>,
    /// The objects of those that are an object's, each with its copy's
    /// address. (The object itself: a look at one reads nothing of the copy.)
    pub(crate) objects: Vec<(Arc<O>, usize)>,
}

impl<T, O> Clone for Few<T, O> {
    fn clone(&self) -> Self {
        Self { mirrored: self.mirrored.clone(), objects: self.objects.clone() }
    }
}

/// Where a member is in [`Few`].
enum Place {
    Nowhere,
    Mirrored(usize),
    Object(usize),
}

struct Member<T> {
    copy: Arc<T>,
    /// The tickets given out before it came: a later one answers for it.
    since: u64,
    place: Place,
}

/// The copies the slots of a heap read now.
pub(crate) struct Standing<T, O> {
    kind: fn(&T) -> Kind<O>,
    /// By the copy's address.
    members: crate::host::FastMap<usize, Member<T>>,
    few: Arc<Few<T, O>>,
    /// The members gone since the last ticket, each with its `since`.
    gone: Vec<(Arc<T>, u64)>,
    /// The tickets given out and, as of the last one, not let go.
    out: Vec<Weak<Ticket<T>>>,
    /// The tickets given out so far.
    given: u64,
}

impl<T, O> Standing<T, O> {
    /// An empty set, with room for `room` copies; `kind` tells what each is.
    pub(crate) fn new(kind: fn(&T) -> Kind<O>, room: usize) -> Self {
        Self {
            kind,
            members: crate::host::FastMap::with_capacity_and_hasher(room, Default::default()),
            few: Arc::new(Few { mirrored: Vec::new(), objects: Vec::new() }),
            gone: Vec::new(),
            out: Vec::new(),
            given: 0,
        }
    }

    /// A slot reads `[from, to)` of `copy`, which none read.
    pub(crate) fn came(&mut self, copy: &Arc<T>, from: u64, to: u64) {
        let key = Arc::as_ptr(copy) as usize;
        let Entry::Vacant(at) = self.members.entry(key) else {
            // (In it already: the hold it has is the older one.)
            return self.moved(key, from, to);
        };
        let place = match (self.kind)(copy) {
            Kind::Held => Place::Nowhere,
            Kind::Object(object) => {
                let objects = &mut Arc::make_mut(&mut self.few).objects;
                objects.push((object, key));
                Place::Object(objects.len() - 1)
            }
            Kind::Mirrored => {
                let mirrored = &mut Arc::make_mut(&mut self.few).mirrored;
                mirrored.push((copy.clone(), from, to));
                Place::Mirrored(mirrored.len() - 1)
            }
        };
        at.insert(Member { copy: copy.clone(), since: self.given, place });
    }

    /// No slot reads the copy at `key` any more.
    pub(crate) fn went(&mut self, key: usize) {
        let Some(member) = self.members.remove(&key) else { return };
        // The last of its kind takes its place among the few. (They are
        // written where they are: a pass has let go of them by the next.)
        let moved = match member.place {
            Place::Nowhere => None,
            Place::Object(at) => {
                let objects = &mut Arc::make_mut(&mut self.few).objects;
                objects.swap_remove(at);
                objects.get(at).map(|(_, key)| *key)
            }
            Place::Mirrored(at) => {
                let mirrored = &mut Arc::make_mut(&mut self.few).mirrored;
                mirrored.swap_remove(at);
                mirrored.get(at).map(|(copy, ..)| Arc::as_ptr(copy) as usize)
            }
        };
        if let Some(moved) = moved.and_then(|key| self.members.get_mut(&key)) {
            moved.place = member.place;
        }
        self.gone.push((member.copy, member.since));
    }

    /// The slots that read the copy at `key` cover `[from, to)` of it now.
    pub(crate) fn moved(&mut self, key: usize, from: u64, to: u64) {
        if let Some(Member { place: Place::Mirrored(at), .. }) = self.members.get(&key) {
            let (_, first, last) = &mut Arc::make_mut(&mut self.few).mirrored[*at];
            (*first, *last) = (from, to);
        }
    }

    /// For the list of a pass: one hold of every copy in the set now, and
    /// those of them to look at one by one.
    pub(crate) fn ticket(&mut self) -> (Arc<Ticket<T>>, Arc<Few<T, O>>) {
        self.hand_over();
        let ticket = Arc::new(Ticket { number: self.given, left: Mutex::default() });
        self.given += 1;
        self.out.push(Arc::downgrade(&ticket));
        (ticket, self.few.clone())
    }

    /// Hands the members gone to the tickets not let go that answer for
    /// them; one that no such ticket answers for goes now.
    fn hand_over(&mut self) {
        self.out.retain(|ticket| {
            let Some(ticket) = ticket.upgrade() else { return false };
            let owed = self.gone.iter().filter(|(_, since)| *since <= ticket.number);
            ticket.left.lock().unwrap_or_else(|e| e.into_inner()).extend(owed.map(|(copy, _)| copy.clone()));
            true
        });
        self.gone.clear();
    }
}

impl<T, O> Drop for Standing<T, O> {
    /// The tickets not let go hold their copies by themselves from here on.
    fn drop(&mut self) {
        self.gone.extend(self.members.drain().map(|(_, member)| (member.copy, member.since)));
        self.hand_over();
    }
}

#[cfg(test)]
mod tests {
    use super::{Few, Kind, Standing, Ticket};
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::{Arc, Weak};

    /// A copy: its number, and the object it is of.
    struct Copy(u32, Arc<u32>);

    fn copy(id: u32) -> Arc<Copy> {
        Arc::new(Copy(id, Arc::new(id)))
    }

    /// One in five is mirrored, two in five are an object's.
    fn kind(copy: &Copy) -> Kind<u32> {
        match copy.0 % 5 {
            0 => Kind::Mirrored,
            1 | 2 => Kind::Object(copy.1.clone()),
            _ => Kind::Held,
        }
    }

    fn dice(state: &mut u64, sides: u32) -> u32 {
        *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*state >> 33) as u32 % sides
    }

    /// What `few` says, by the copies' numbers.
    fn said(few: &Few<Copy, u32>) -> (Vec<(u32, u64, u64)>, Vec<u32>) {
        let mut mirrored: Vec<_> = few.mirrored.iter().map(|(copy, from, to)| (copy.0, *from, *to)).collect();
        let mut objects: Vec<_> = few.objects.iter().map(|(object, _)| **object).collect();
        mirrored.sort_unstable();
        objects.sort_unstable();
        (mirrored, objects)
    }

    /// Over changes at random, a set dropped and made anew now and then, and
    /// tickets let go in any order: the few are those in the set, with their
    /// spans; and the copies alive are those in the set and those that were
    /// in it when a ticket not let go was given out, no fewer and no more.
    #[test]
    fn a_ticket_keeps_what_was_in_the_set_and_nothing_else() {
        let mut state = 0x7ac4_e7ed_5eed_0001u64;
        let mut set = Standing::new(kind, 0);
        // By number: the copy in the set, its span. Nothing else holds one.
        let mut now: BTreeMap<u32, (Weak<Copy>, u64, u64)> = BTreeMap::new();
        let mut out: Vec<(Arc<Ticket<Copy>>, BTreeSet<u32>)> = Vec::new();
        let mut made: Vec<(u32, Weak<Copy>)> = Vec::new();
        let (mut next, mut handed) = (0u32, 0);
        for round in 0..6000 {
            for _ in 0..dice(&mut state, 8) {
                let span = (u64::from(dice(&mut state, 50)), u64::from(50 + dice(&mut state, 50)));
                let any = now.keys().nth(dice(&mut state, 1 + now.len() as u32) as usize).copied();
                match (dice(&mut state, 3), any) {
                    // Gone; or gone and back at once, the same copy.
                    (0, Some(id)) => {
                        let (copy, from, to) = now.remove(&id).unwrap();
                        let copy = copy.upgrade().expect("a copy in the set lives");
                        set.went(Arc::as_ptr(&copy) as usize);
                        if dice(&mut state, 4) == 0 {
                            set.came(&copy, from, to);
                            now.insert(id, (Arc::downgrade(&copy), from, to));
                        }
                    }
                    (1, Some(id)) => {
                        let (copy, from, to) = now.get_mut(&id).unwrap();
                        (*from, *to) = span;
                        set.moved(copy.as_ptr() as usize, span.0, span.1);
                    }
                    _ => {
                        let copy = copy(next);
                        set.came(&copy, span.0, span.1);
                        now.insert(next, (Arc::downgrade(&copy), span.0, span.1));
                        made.push((next, Arc::downgrade(&copy)));
                        next += 1;
                    }
                }
            }
            if dice(&mut state, 100) == 0 {
                let copies: Vec<_> =
                    now.values().map(|(copy, from, to)| (copy.upgrade().unwrap(), *from, *to)).collect();
                set = Standing::new(kind, copies.len());
                copies.iter().for_each(|(copy, from, to)| set.came(copy, *from, *to));
            }
            let (ticket, few) = set.ticket();
            let of = |kind: u32| now.iter().filter(move |(id, _)| **id % 5 == kind);
            let mirrored: Vec<_> = of(0).map(|(id, (_, from, to))| (*id, *from, *to)).collect();
            let mut objects: Vec<_> = of(1).chain(of(2)).map(|(id, _)| *id).collect();
            objects.sort_unstable();
            assert_eq!(said(&few), (mirrored, objects), "round {round}");
            out.push((ticket, now.keys().copied().collect()));
            // Some lists stay out for long.
            while out.len() > 2 + dice(&mut state, 6) as usize {
                let at = dice(&mut state, out.len() as u32) as usize;
                let (ticket, _) = out.swap_remove(at);
                handed += ticket.left.lock().unwrap().len();
            }
            let owed: BTreeSet<u32> = out.iter().flat_map(|(_, of)| of).chain(now.keys()).copied().collect();
            let alive: BTreeSet<u32> = made.iter().filter(|(_, w)| w.strong_count() > 0).map(|(id, _)| *id).collect();
            assert_eq!(alive, owed, "round {round}");
            made.retain(|(_, copy)| copy.strong_count() > 0);
            // Nothing piles up: a set is as large as what is in it.
            assert_eq!(set.members.len(), now.len());
            assert!(set.gone.is_empty() && set.out.len() <= out.len() + 8, "{} tickets", set.out.len());
        }
        assert!(handed > 1000, "{handed} copies outlived the set in a ticket");
        drop(set);
        for (_, of) in &out {
            assert!(of.iter().all(|id| made.iter().any(|(at, copy)| at == id && copy.strong_count() > 0)));
        }
        drop(out);
        assert!(made.iter().all(|(_, copy)| copy.strong_count() == 0), "nothing is held for good");
    }

    /// The few of a pass still at work are not written over.
    #[test]
    fn the_few_a_pass_reads_stay_as_they_were() {
        let mut set = Standing::new(kind, 0);
        let copies: Vec<_> = (0..20).map(copy).collect();
        copies.iter().for_each(|copy| set.came(copy, 1, 2));
        let (_ticket, few) = set.ticket();
        let before = said(&few);
        copies.iter().skip(3).for_each(|copy| set.went(Arc::as_ptr(copy) as usize));
        set.moved(Arc::as_ptr(&copies[0]) as usize, 5, 9);
        assert_eq!(said(&few), before);
        assert_eq!(said(&set.ticket().1), (vec![(0, 5, 9)], vec![1, 2]));
    }

    /// Lists reset on another thread while the set changes.
    #[test]
    fn tickets_are_let_go_on_any_thread() {
        let (to, from) = std::sync::mpsc::channel::<(Arc<Ticket<Copy>>, Vec<Weak<Copy>>)>();
        let resets = std::thread::spawn(move || {
            let mut late = Vec::new();
            for given in from {
                late.push(given);
                if late.len() > 3 {
                    let (ticket, of) = late.remove(late.len() / 2);
                    assert!(of.iter().all(|copy| copy.strong_count() > 0), "let go before its list");
                    drop(ticket);
                }
            }
        });
        let mut state = 99;
        let mut set = Standing::new(kind, 0);
        let mut now: Vec<Weak<Copy>> = Vec::new();
        let mut made = Vec::new();
        for id in 0..20_000 {
            let copy = copy(id);
            set.came(&copy, 0, 1);
            now.push(Arc::downgrade(&copy));
            made.push(Arc::downgrade(&copy));
            if now.len() > 40 {
                let gone = now.swap_remove(dice(&mut state, 40) as usize);
                set.went(gone.as_ptr() as usize);
            }
            if id % 4 == 0 {
                to.send((set.ticket().0, now.clone())).unwrap();
            }
        }
        drop((set, to));
        resets.join().unwrap();
        assert!(made.iter().all(|copy| copy.strong_count() == 0));
    }
}
