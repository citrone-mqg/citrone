//! The title's transient descriptor tables in a little memory that goes
//! round at once (`HLE_HOT_TABLES=1`, opt-in).
//!
//! On the console the card reads a table the title fills for a draw
//! (`crate::tablefill`) when the list runs, so the title finds each one
//! memory it does not touch again until the card is through with the frame.
//! Here the card never reads it. Its one reader is the thread that
//! translates the list's calls (`crate::list`'s `thin`), and it is through
//! with the table when the list is translated, a millisecond or two after
//! the fill. Kept the console's way, every table is written into memory that
//! was last used frames ago and is in no cache any more: 14,700 to 20,700
//! tables a frame in three recorded frames of the title, each written by one
//! core and read by another.
//!
//! With the switch, a table of a list that is written down gets its memory
//! here, from the front end's detour of the title's function that finds it
//! (`crate::tablefill::memory`): in pieces of 8 KB ([`pool`]) which the
//! list's recording holds, and gives back as soon as the list is translated
//! to its end or let go of. The next list's tables then lie where the last
//! one's were: in those frames at most some 570 pieces were held at a time.
//!
//! In every other case the title's own function finds the memory, as without
//! all this ([`Why`], counted).
//!
//! It rests on one thing: nobody reads a table once its list is translated.
//! So a draw's tables are looked at before they are read ([`looked_at`]): the
//! first one whose piece was given back, or is another recording's by then,
//! ends it for the run (said, and counted), and the tables made after that
//! are in the title's memory. The pieces' memory is never given back to the
//! system: such a read finds other records, never an address without memory.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

mod pool;

/// Bytes of a view's descriptor.
const RECORD: u64 = 32;

/// The most pieces there can be: 64 MB, fourteen times what was ever seen
/// held. The system finds a page its memory at its first use, so those never
/// used take none.
const MOST: usize = 8 << 10;
/// Bytes behind the last piece where nothing lies: a reader that goes on past
/// a table's end, up to the most entries a list of a table has
/// (`crate::draw`'s `LIST_MOST`), finds memory there, as in the title's heap.
const BEHIND: usize = (16 << 10) * RECORD as usize;

static POOL: pool::Pool<MOST> = pool::Pool::new();

/// A reader came too late ([`looked_at`]): no more tables here in this run.
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Whether tables get their memory here now. The trial cycle turns it off
/// and on (`crate::trialcycle`): each table asks once, and a list's tables
/// may lie in both kinds of memory.
pub(crate) fn on() -> bool {
    set() && !STOPPED.load(Relaxed) && crate::trialcycle::holds(crate::trialcycle::HOT)
}

/// Whether the switch is set: the front end detours the title's function only
/// then, before the title runs.
pub(crate) fn asked() -> bool {
    most() != 0
}

/// How many pieces this run may have at the most (read once): none without
/// the switch, every one with it. A number past 1 is a limit of its own, for
/// trying what becomes of the tables there is no piece for.
fn most() -> u32 {
    static ASKED: OnceLock<u32> = OnceLock::new();
    *ASKED.get_or_init(|| {
        const NAME: &str = "HLE_HOT_TABLES";
        match std::env::var(NAME).ok().and_then(|v| v.trim().parse::<u32>().ok()) {
            Some(limit) if limit > 1 => limit.min(MOST as u32),
            _ if hle_core::switch::on(NAME) => MOST as u32,
            _ => 0,
        }
    })
}

/// Whether [`on`] is on for the run, cycle or not: [`asked`], and the pieces
/// have their memory. It is asked for here, at the first table or at the
/// cycle's start: the layer has mapped by then what must lie at an address of
/// its own. Said only when on.
pub(crate) fn set() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = asked() && place(most());
        if on {
            tracing::info!(
                most = most(),
                "descriptor tables: a written down list's tables lie in memory used again as soon as the list is translated \
                 (HLE_HOT_TABLES)"
            );
        }
        on
    })
}

/// Finds the pieces their memory, for the run, and says how many of them may
/// be handed out.
fn place(most: u32) -> bool {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
    let bytes = pool::Pool::<MOST>::bytes() as usize + BEHIND;
    // SAFETY: new memory, ours, never released.
    let start = unsafe { VirtualAlloc(std::ptr::null(), bytes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
    if start.is_null() {
        tracing::warn!(
            bytes,
            error = std::io::Error::last_os_error().to_string(),
            "descriptor tables: no memory of ours for them; they stay in the title's (HLE_HOT_TABLES)"
        );
        return false;
    }
    POOL.place(start as u64, most);
    true
}

/// Why a table asked for here lies in the title's memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// Its list is none of the title's lists that are written down.
    List,
    /// The title's own thread translates the calls now (`HLE_DEFER_LISTS`
    /// off, or `auto` or the trial cycle with it off).
    Undeferred,
    /// Its list records nothing: closed, or never reset.
    Closed,
    /// It is bigger than a piece, or of no slots.
    Size,
    /// Every piece is held.
    Full,
}

const WHYS: usize = Why::Full as usize + 1;

/// What is counted, for the report. (On lines of memory of its own: what
/// every table asks would lie beside it.)
#[repr(align(128))]
struct Counted {
    /// Pieces handed out and given back, and tables that lay in them, since
    /// the last report.
    taken: AtomicU64,
    returned: AtomicU64,
    tables: AtomicU64,
    /// Tables in the title's memory since then, by [`Why`].
    elsewhere: [AtomicU64; WHYS],
    /// Pieces held now, and the most at once since then.
    held: AtomicU32,
    most_held: AtomicU32,
    /// Tables read too late in this run.
    late: AtomicU64,
}

static COUNTED: Counted = Counted {
    taken: AtomicU64::new(0),
    returned: AtomicU64::new(0),
    tables: AtomicU64::new(0),
    elsewhere: [const { AtomicU64::new(0) }; WHYS],
    held: AtomicU32::new(0),
    most_held: AtomicU32::new(0),
    late: AtomicU64::new(0),
};

/// A table that lies in the title's memory, and why: none.
#[cold]
pub(crate) fn elsewhere(why: Why) -> Option<u64> {
    COUNTED.elsewhere[why as usize].fetch_add(1, Relaxed);
    None
}

/// The pieces a recording's tables lie in: given back when this is dropped.
#[derive(Default)]
pub(crate) struct Pieces(pool::Held);

impl Pieces {
    /// Adds `others`, the same recording's.
    pub(crate) fn join(&mut self, others: &mut Pieces) {
        POOL.join(&mut self.0, &mut others.0);
    }

    #[cfg(test)]
    pub(crate) fn count(&self) -> u32 {
        self.0.count()
    }
}

impl Drop for Pieces {
    fn drop(&mut self) {
        // (Before they are given back: whoever takes one adds it again.)
        let count = self.0.count();
        if count != 0 {
            COUNTED.held.fetch_sub(count, Relaxed);
            COUNTED.returned.fetch_add(u64::from(POOL.give_back(&mut self.0)), Relaxed);
        }
    }
}

/// What is left of the piece a list's next tables lie in.
#[derive(Default)]
pub(crate) struct Rest {
    at: u64,
    end: u64,
    /// Tables that lay in it, and not counted yet.
    tables: u32,
}

impl Rest {
    /// Memory for a table of `entries` descriptors in what is left; none if
    /// it does not fit.
    #[inline]
    pub(crate) fn table(&mut self, entries: u32) -> Option<u64> {
        let bytes = u64::from(entries) * RECORD;
        if self.end - self.at < bytes {
            return None;
        }
        let at = self.at;
        self.at += bytes;
        self.tables += 1;
        Some(at)
    }

    /// Whether a piece can hold a table of `entries` descriptors.
    pub(crate) fn fits(entries: u32) -> bool {
        (1..=pool::PIECE / RECORD).contains(&u64::from(entries))
    }

    /// Goes on in a new piece, one more of `pieces`, those of the recording
    /// `owner`; false if there is none.
    pub(crate) fn next(&mut self, owner: u64, pieces: &mut Pieces) -> bool {
        self.over();
        let Some(piece) = POOL.take(owner, &mut pieces.0) else {
            return false;
        };
        COUNTED.taken.fetch_add(1, Relaxed);
        COUNTED.most_held.fetch_max(COUNTED.held.fetch_add(1, Relaxed) + 1, Relaxed);
        self.at = POOL.address(piece);
        self.end = self.at + pool::PIECE;
        true
    }

    /// Nothing is left: the list ended, or its piece is full.
    pub(crate) fn over(&mut self) {
        let Rest { tables, .. } = std::mem::take(self);
        if tables != 0 {
            COUNTED.tables.fetch_add(u64::from(tables), Relaxed);
        }
    }
}

thread_local! {
    /// The recording whose calls this thread makes now (0: none).
    static READER: Cell<u64> = const { Cell::new(0) };
}

/// `f`, which makes calls of the recording `owner`.
pub(crate) fn reading<R>(owner: u64, f: impl FnOnce() -> R) -> R {
    struct Before(u64);
    impl Drop for Before {
        fn drop(&mut self) {
            READER.set(self.0);
        }
    }
    let _before = Before(READER.replace(owner));
    f()
}

/// This thread is about to read the table at `table`. One that lies here
/// must lie in a piece still held, by the recording whose calls the thread
/// makes if it makes any's (a call made outside the stream reads as nobody:
/// `thin::for_external`).
#[inline]
pub(crate) fn looked_at(table: u64) {
    if let Some(at) = POOL.offset(table) {
        let (owner, reader) = (POOL.owner(at), READER.get());
        if owner == 0 || (reader != 0 && owner != reader) {
            late(table, owner, reader);
        }
    }
}

#[cold]
fn late(table: u64, owner: u64, reader: u64) {
    STOPPED.store(true, Relaxed);
    if COUNTED.late.fetch_add(1, Relaxed) < 8 {
        tracing::error!(
            table = format_args!("{table:#x}"),
            owner,
            reader,
            "descriptor tables: one is read after its memory was given back; from here on they lie in the title's memory \
             (HLE_HOT_TABLES; the first 8 are said)"
        );
    }
}

/// How far into the pieces `address` lies, if it is a table's here: what
/// stands for its place in the title's heap, where it has none
/// (`crate::descriptor::Heap::index`).
#[inline]
pub(crate) fn offset(address: u64) -> Option<u64> {
    POOL.offset(address)
}

/// The end of the piece that the table at `table` lies in, if it lies here.
#[inline]
pub(crate) fn end(table: u64) -> Option<u64> {
    POOL.offset(table).map(|at| table - at % pool::PIECE + pool::PIECE)
}

/// The report's line (with `HLE_CARD_TIMES`), while [`set`].
pub(crate) fn report(frames: f64) {
    if !set() {
        return;
    }
    let of = |count: &AtomicU64| count.swap(0, Relaxed) as f64 / frames;
    let [list, undeferred, closed, size, full] = COUNTED.elsewhere.each_ref().map(of);
    let held = COUNTED.held.load(Relaxed);
    let most_held = COUNTED.most_held.swap(held, Relaxed).max(held);
    tracing::info!(
        "descriptor tables in memory used again at once (HLE_HOT_TABLES), per frame over {frames:.0} frames: {:.1} tables \
         in {:.1} pieces of 8 KB, {:.1} given back; at most {most_held} held at once, {} of {} ever used; in the title's \
         memory: {list:.1} of lists not written down, {undeferred:.1} of lists not deferred, {closed:.1} of closed lists, \
         {size:.1} too big, {full:.1} for want of a piece; read too late in this run: {}",
        of(&COUNTED.tables),
        of(&COUNTED.taken),
        of(&COUNTED.returned),
        POOL.used(),
        most(),
        COUNTED.late.load(Relaxed),
    );
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Finds the pieces their memory, as the switch does.
    pub(crate) fn placed() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| assert!(place(MOST as u32)));
    }

    /// Who holds the piece the table at `table` lies in (0: nobody).
    pub(crate) fn owner_of(table: u64) -> u64 {
        POOL.owner(POOL.offset(table).unwrap())
    }

    #[test]
    fn tables_lie_one_behind_the_other_and_never_across_two_pieces() {
        placed();
        let (mut rest, mut pieces) = (Rest::default(), Pieces::default());
        assert_eq!(rest.table(1), None);
        // (Holders no recording of another test is.)
        assert!(rest.next(u64::MAX - 5, &mut pieces));
        let first = rest.table(100).unwrap();
        assert_eq!(first % pool::PIECE, 0);
        assert_eq!(rest.table(3), Some(first + 100 * RECORD));
        assert_eq!(rest.table(154), None);
        assert_eq!(rest.table(153), Some(first + 103 * RECORD));
        assert_eq!(rest.table(1), None);
        assert!(rest.next(u64::MAX - 5, &mut pieces));
        let second = rest.table(256).unwrap();
        assert!(second.abs_diff(first) >= pool::PIECE);
        // The memory is there: whole tables are written in both.
        for table in [first, second] {
            // SAFETY: a piece this test holds.
            unsafe { std::ptr::write_bytes(table as *mut u8, 0x5a, pool::PIECE as usize) };
            assert_eq!(end(table), Some(table + pool::PIECE));
            assert_eq!(end(table + pool::PIECE - RECORD), Some(table + pool::PIECE));
        }
        assert_eq!([Rest::fits(0), Rest::fits(1), Rest::fits(256), Rest::fits(257)], [false, true, true, false]);
        rest.over();
        assert_eq!(rest.table(1), None);
    }

    /// Behind the last piece there is memory to read, and no table.
    #[test]
    fn a_reader_past_the_last_table_finds_memory() {
        placed();
        let last = POOL.address(MOST as u32 - 1);
        assert_eq!(end(last), Some(last + pool::PIECE));
        assert_eq!(offset(last + pool::PIECE), None);
        for past in [0, BEHIND as u64 - RECORD] {
            // SAFETY: inside the memory of [`place`]; nobody writes there.
            let read = unsafe { ((last + pool::PIECE + past) as *const [u64; 4]).read_volatile() };
            assert_eq!(read, [0; 4]);
        }
    }

    #[test]
    fn a_piece_is_its_recordings_until_the_recording_lets_go() {
        placed();
        let (mut rest, mut pieces) = (Rest::default(), Pieces::default());
        assert!(rest.next(u64::MAX, &mut pieces));
        let table = rest.table(8).unwrap();
        assert_eq!(owner_of(table), u64::MAX);
        // Handed over with a chunk: still its.
        let mut recordings = Pieces::default();
        recordings.join(&mut pieces);
        drop(pieces);
        assert_eq!((owner_of(table), recordings.count()), (u64::MAX, 1));
        drop(recordings);
        assert_ne!(owner_of(table), u64::MAX);
        assert_eq!(offset(7), None);
    }

    /// Whoever makes a recording's calls reads as it, also from inside
    /// another's, and after a panic as before.
    #[test]
    fn a_reader_reads_as_the_recording_it_translates() {
        assert_eq!(READER.get(), 0);
        reading(3, || {
            assert_eq!(READER.get(), 3);
            reading(4, || assert_eq!(READER.get(), 4));
            assert_eq!(READER.get(), 3);
            assert!(std::panic::catch_unwind(|| reading(9, || panic!("of the test"))).is_err());
            assert_eq!(READER.get(), 3);
        });
        assert_eq!(READER.get(), 0);
    }
}
