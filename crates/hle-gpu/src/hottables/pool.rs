//! Pieces of memory of one size, handed out one at a time and given back a
//! holder's worth at a time, by many threads. The piece given back last is
//! the next one handed out: it is the one the processor's caches still hold.
//! One never handed out before is taken only when none is free, so there are
//! as many in use as were ever held at once.
//!
//! No thread waits for another here. The threads that give back run below
//! the ones that take, and may lose their processor at any instruction: one
//! that lost it inside a lock would stop every thread that wants a piece.
//!
//! This file asks for nothing of the rest of the crate (where the addresses
//! are is told, [`Pool::place`]): a test program can be made of it alone.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};

/// Bytes of a piece: 256 view descriptors.
pub const PIECE: u64 = 8 << 10;

/// On lines of memory of its own: whoever takes or gives back writes it, and
/// what would lie beside it is read again and again by every thread.
#[repr(align(128))]
struct Alone<T>(T);

/// Up to `MOST` pieces, one behind the other in one range of addresses.
pub struct Pool<const MOST: usize> {
    /// The range's first address (0: none yet).
    start: AtomicU64,
    /// The most pieces to hand out, all there are or fewer.
    most: AtomicU32,
    /// Pieces handed out at least once: the first so many.
    used: AtomicU32,
    /// The pieces given back, as a chain: the first one's number plus one in
    /// the low half (0: none), a count of the chain's changes in the high
    /// half. The count is what makes an exchange fail in a thread that looked
    /// at the chain before other threads took its first piece, took more, and
    /// gave the first one back.
    head: Alone<AtomicU64>,
    /// The piece behind each in its chain, its number plus one (0: none):
    /// the chain of `head`, or of its holder's ([`Held`]).
    next: [AtomicU32; MOST],
    /// Who holds each piece (0: nobody).
    owner: [AtomicU64; MOST],
}

/// The pieces of one holder, the one it took last first. Whoever has it is
/// alone with it: it goes back whole ([`Pool::give_back`]).
#[derive(Default)]
pub struct Held {
    /// Numbers plus one (0: none).
    first: u32,
    last: u32,
    count: u32,
}

impl Held {
    pub fn count(&self) -> u32 {
        self.count
    }
}

impl<const MOST: usize> Pool<MOST> {
    pub const fn new() -> Self {
        Pool {
            start: AtomicU64::new(0),
            most: AtomicU32::new(0),
            used: AtomicU32::new(0),
            head: Alone(AtomicU64::new(0)),
            next: [const { AtomicU32::new(0) }; MOST],
            owner: [const { AtomicU64::new(0) }; MOST],
        }
    }

    /// Bytes of all the pieces.
    pub const fn bytes() -> u64 {
        MOST as u64 * PIECE
    }

    /// Where the pieces are, [`Self::bytes`] of memory, and how many of them
    /// to hand out at the most: told once. None is handed out before.
    pub fn place(&self, start: u64, most: u32) {
        self.most.store(most.min(MOST as u32), Relaxed);
        self.start.store(start, Release);
    }

    /// How far into the pieces `address` lies, if it lies in them.
    #[inline]
    pub fn offset(&self, address: u64) -> Option<u64> {
        let start = self.start.load(Acquire);
        let offset = address.wrapping_sub(start);
        (start != 0 && offset < Self::bytes()).then_some(offset)
    }

    /// The address of a piece.
    pub fn address(&self, piece: u32) -> u64 {
        self.start.load(Relaxed) + u64::from(piece) * PIECE
    }

    /// Who holds the piece that the byte at `offset` ([`Self::offset`]) lies
    /// in (0: nobody).
    #[inline]
    pub fn owner(&self, offset: u64) -> u64 {
        self.owner[(offset / PIECE) as usize].load(Relaxed)
    }

    /// Pieces handed out at least once so far.
    pub fn used(&self) -> u32 {
        self.used.load(Relaxed)
    }

    /// A piece for `owner` (not 0), added to what it holds; none when all are
    /// held, or there is no memory yet.
    pub fn take(&self, owner: u64, held: &mut Held) -> Option<u32> {
        debug_assert!(owner != 0);
        let piece = self.pop().or_else(|| self.fresh())?;
        let at = piece as usize;
        self.owner[at].store(owner, Relaxed);
        self.next[at].store(held.first, Relaxed);
        held.first = piece + 1;
        if held.count == 0 {
            held.last = piece + 1;
        }
        held.count += 1;
        Some(piece)
    }

    /// Adds all that `other` has to what `held` has.
    pub fn join(&self, held: &mut Held, other: &mut Held) {
        let Held { first, last, count } = std::mem::take(other);
        if count == 0 {
            return;
        }
        self.next[last as usize - 1].store(held.first, Relaxed);
        if held.count == 0 {
            held.last = last;
        }
        held.first = first;
        held.count += count;
    }

    /// Gives back all that `held` has: how many pieces.
    pub fn give_back(&self, held: &mut Held) -> u32 {
        let Held { first, last, count } = std::mem::take(held);
        if count == 0 {
            return 0;
        }
        // Nobody's, before anybody can take them.
        let mut piece = first;
        for _ in 0..count {
            let at = piece as usize - 1;
            self.owner[at].store(0, Relaxed);
            piece = self.next[at].load(Relaxed);
        }
        debug_assert!(piece == 0);
        self.push(first, last);
        count
    }

    /// The first piece of the chain.
    fn pop(&self) -> Option<u32> {
        let mut head = self.head.0.load(Acquire);
        loop {
            let first = head as u32;
            if first == 0 {
                return None;
            }
            // (Its holder's by now, if another thread was faster: the
            // exchange fails then, by the count.)
            let next = self.next[first as usize - 1].load(Relaxed);
            match self.head.0.compare_exchange_weak(head, changed(head, next), Acquire, Acquire) {
                Ok(_) => return Some(first - 1),
                Err(now) => head = now,
            }
        }
    }

    /// A piece never handed out.
    fn fresh(&self) -> Option<u32> {
        if self.start.load(Acquire) == 0 {
            return None;
        }
        let most = self.most.load(Relaxed);
        self.used.fetch_update(Relaxed, Relaxed, |used| (used < most).then(|| used + 1)).ok()
    }

    /// Puts a chain, from `first` to `last` (numbers plus one), before the
    /// one there is. All its holder read and wrote in the pieces is over for
    /// whoever takes one next (the exchange releases, [`Self::pop`]'s
    /// acquires).
    fn push(&self, first: u32, last: u32) {
        let mut head = self.head.0.load(Relaxed);
        loop {
            self.next[last as usize - 1].store(head as u32, Relaxed);
            match self.head.0.compare_exchange_weak(head, changed(head, first), Release, Relaxed) {
                Ok(_) => return,
                Err(now) => head = now,
            }
        }
    }
}

/// A chain's head after a change: `first` (its number plus one) in front,
/// one more change counted.
fn changed(head: u64, first: u32) -> u64 {
    (head >> 32).wrapping_add(1) << 32 | u64::from(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pool whose addresses are numbers only: nothing is written there.
    fn pool<const MOST: usize>() -> Box<Pool<MOST>> {
        let pool = Box::new(Pool::new());
        pool.place(1 << 20, u32::MAX);
        pool
    }

    #[test]
    fn the_piece_given_back_last_is_handed_out_first() {
        let pool = pool::<16>();
        let (mut a, mut b) = (Held::default(), Held::default());
        let of = |held: &mut Held, owner| pool.take(owner, held).unwrap();
        assert_eq!([of(&mut a, 1), of(&mut a, 1), of(&mut b, 2)], [0, 1, 2]);
        assert_eq!([pool.owner(0), pool.owner(PIECE), pool.owner(2 * PIECE + 5), pool.owner(3 * PIECE)], [1, 1, 2, 0]);
        assert_eq!(pool.give_back(&mut a), 2);
        assert_eq!([a.count(), pool.owner(0) as u32, pool.owner(PIECE) as u32], [0, 0, 0]);
        // The one it took last, then the one before; then one never used.
        assert_eq!([of(&mut b, 2), of(&mut b, 2), of(&mut b, 2)], [1, 0, 3]);
        assert_eq!(pool.used(), 4);
        // Given back once: nothing is left to give.
        assert_eq!([pool.give_back(&mut a), pool.give_back(&mut b), pool.give_back(&mut b)], [0, 4, 0]);
    }

    #[test]
    fn what_two_have_goes_back_as_one() {
        let pool = pool::<8>();
        let (mut all, mut part) = (Held::default(), Held::default());
        let of = |held: &mut Held| pool.take(3, held).unwrap();
        // Nothing to nothing; some to nothing; nothing to some; some to some.
        pool.join(&mut all, &mut part);
        assert_eq!(all.count(), 0);
        assert_eq!([of(&mut part), of(&mut part)], [0, 1]);
        pool.join(&mut all, &mut part);
        pool.join(&mut all, &mut part);
        assert_eq!([all.count(), part.count()], [2, 0]);
        assert_eq!([of(&mut part), of(&mut part), of(&mut part)], [2, 3, 4]);
        pool.join(&mut all, &mut part);
        assert_eq!([all.count(), part.count(), pool.owner(4 * PIECE) as u32], [5, 0, 3]);
        assert_eq!([pool.give_back(&mut part), pool.give_back(&mut all)], [0, 5]);
        // Each is there once, the unused behind them.
        let pieces: Vec<u32> = (0..8).map(|_| of(&mut all)).collect();
        assert_eq!(pieces, [4, 3, 2, 1, 0, 5, 6, 7]);
        pool.give_back(&mut all);
    }

    /// With every piece held there is none for whoever asks, who does without;
    /// one given back is there for the next.
    #[test]
    fn there_are_no_more_than_there_are() {
        let pool = pool::<10>();
        let (mut held, mut other) = (Held::default(), Held::default());
        let mut pieces: Vec<u32> = (0..9).map(|_| pool.take(7, &mut held).unwrap()).collect();
        pieces.push(pool.take(8, &mut other).unwrap());
        assert_eq!([pool.take(7, &mut held), pool.take(8, &mut other)], [None, None]);
        assert_eq!([held.count(), other.count(), pool.used()], [9, 1, 10]);
        pieces.sort_unstable();
        assert_eq!(pieces, (0..10).collect::<Vec<u32>>());
        assert_eq!(pool.give_back(&mut other), 1);
        assert_eq!([pool.take(7, &mut held), pool.take(7, &mut held)], [Some(9), None]);
        assert_eq!(pool.give_back(&mut held), 10);
        // Fewer if so told.
        let pool = Box::new(Pool::<10>::new());
        pool.place(PIECE, 3);
        let pieces: Vec<Option<u32>> = (0..4).map(|_| pool.take(7, &mut held)).collect();
        assert_eq!(pieces, [Some(0), Some(1), Some(2), None]);
        assert_eq!([pool.give_back(&mut held), pool.used()], [3, 3]);
        assert_eq!(pool.offset(10 * PIECE), Some(9 * PIECE));
    }

    #[test]
    fn a_pool_without_a_place_has_nothing() {
        let pool = Box::new(Pool::<4>::new());
        let mut held = Held::default();
        assert_eq!(pool.take(1, &mut held), None);
        assert_eq!([pool.offset(0), pool.offset(PIECE)], [None, None]);
        pool.place(PIECE, 4);
        let offsets = [PIECE - 1, PIECE, 5 * PIECE - 1, 5 * PIECE].map(|address| pool.offset(address));
        assert_eq!(offsets, [None, Some(0), Some(4 * PIECE - 1), None]);
        assert_eq!(pool.take(1, &mut held).map(|piece| pool.address(piece)), Some(PIECE));
        pool.give_back(&mut held);
    }

    /// Threads that take, write, hand over and give back at once: nobody
    /// finds another's bytes in a piece it holds, and all come back.
    #[test]
    fn many_threads_never_share_a_piece() {
        const PIECES: usize = 48;
        static POOL: Pool<PIECES> = Pool::new();
        static MEMORY: [AtomicU64; PIECES] = [const { AtomicU64::new(0) }; PIECES];
        POOL.place(PIECE, PIECES as u32);
        std::thread::scope(|s| {
            let (send, receive) = std::sync::mpsc::channel::<(u64, Held, Vec<u32>)>();
            let receive = std::sync::Arc::new(std::sync::Mutex::new(receive));
            for thread in 0..4u64 {
                let send = send.clone();
                s.spawn(move || {
                    for turn in 0..4_000u64 {
                        let owner = 1 + turn * 4 + thread;
                        let (mut held, mut pieces) = (Held::default(), Vec::new());
                        for _ in 0..1 + turn % 5 {
                            let Some(piece) = POOL.take(owner, &mut held) else { continue };
                            assert_eq!(MEMORY[piece as usize].swap(owner, Relaxed), 0, "a piece somebody holds");
                            pieces.push(piece);
                        }
                        send.send((owner, held, pieces)).unwrap();
                    }
                });
            }
            drop(send);
            for _ in 0..4 {
                let receive = receive.clone();
                s.spawn(move || {
                    loop {
                        let next = receive.lock().unwrap().recv();
                        let Ok((owner, mut held, pieces)) = next else { return };
                        for &piece in &pieces {
                            assert_eq!(POOL.owner(u64::from(piece) * PIECE), owner);
                            assert_eq!(MEMORY[piece as usize].swap(0, Relaxed), owner, "another's bytes");
                        }
                        assert_eq!(POOL.give_back(&mut held) as usize, pieces.len());
                    }
                });
            }
        });
        // All there: each once.
        let mut held = Held::default();
        let mut all: Vec<u32> = (0..PIECES).map(|_| POOL.take(1, &mut held).unwrap()).collect();
        assert_eq!(POOL.take(1, &mut held), None);
        all.sort_unstable();
        assert_eq!(all, (0..PIECES as u32).collect::<Vec<u32>>());
    }
}
