//! List calls that only write down their arguments (`HLE_DEFER_LISTS=1`);
//! what they mean is worked out by threads of ours, beside the title's.
//!
//! Why: the title's render workers spend most of their time inside our
//! translation of its list calls. An xperf at a heavy spot (12/07,
//! hle-r4-720p): six recording threads about 55% busy each, 72% of their
//! time inside hle and the driver below it, 28% in the title's own code;
//! the title's submitting thread hands them a phase of work and waits for
//! all of them (66% of its time), so the frame is that loop, while the rest
//! of a 36-thread processor sits idle. On the console such a call writes a
//! few words into the list's memory and the card reads them when the list
//! runs. So it is here now: a call appends its arguments (and copies of what
//! they point at) to a stream of words; threads of ours run the stream, call
//! by call and in order, through the list methods there were before, on a
//! list of ours ([`Recording::back`]) the title never sees. They begin while
//! the title still records (every [`CHUNK`] words are handed over), many
//! lists at a time. A submission waits until its lists are translated
//! (`crate::queue` takes the lists of ours in their place).
//!
//! The design is community work's thin lists, made
//! for hle's lists without its line of submissions: the title's submitting
//! thread waits at its submission, and translates the list itself if no
//! thread of ours has begun it.
//!
//! What may be looked at later than before, and why that is all right: all
//! that the console's card looks at when the list runs (descriptor heaps,
//! tables, constants, upload memory, indirect arguments) must stay as it is
//! until the list has run. What D3D12 reads at the call is copied at the
//! call: the arrays and structures passed, and the render target, depth and
//! clear views, whose slots may be written again right after. What the
//! title's thread told us just before the call (a table it filled,
//! `crate::tablefill::noted`; a root view's size, `crate::rootsize`) is
//! taken at the call. A rewrite of a global block's table, once a frame,
//! first waits until what was handed over before it is translated
//! ([`drain`]): the rewrite puts a null entry there for a moment.
//!
//! What only these threads read need not stay longer than they do: with
//! `HLE_HOT_TABLES` a table filled for a draw lies in memory that is used
//! again once its list is translated ([`table_memory`]).
//!
//! A method not written down here still works: its function reaches the
//! list through `with_state` / `host_list`, which wait until the stream so
//! far is translated and give it the list of ours ([`for_external`]).
//!
//! `HLE_DEFER_LISTS=auto`: lists are written down, and whether threads of
//! ours or the title's own translate them is tried and chosen while the
//! title runs ([`adapt`]).
//!
//! Translating threads: the logical processors less two, at most 8 (the
//! best of 4, 8, 16 and 32 at a heavy spot; more contend inside
//! translation).

use super::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use crate::draw::{IndexView, VertexView};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

/// Words after which a stream is handed to the translating threads (384:
/// the best of 128, 384, 1024 and 4096 at a heavy spot).
const CHUNK: usize = 384;

fn chunk() -> usize {
    CHUNK
}

/// Translating threads with a lock of their own of each table ([`LOCKS`]);
/// more share the last.
const MOST_THREADS: usize = 32;

/// Whether list calls are only written down (`HLE_DEFER_LISTS=1` or
/// `auto`, with a host device). This build's default is `auto` (no A/B: the
/// engine tries both ways and says its pick in the log); `0` turns it off.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let set = std::env::var("HLE_DEFER_LISTS").ok().map(|v| v.trim().to_ascii_lowercase());
        let asked = Some(set.clone().filter(|v| !v.is_empty()).unwrap_or_else(|| "auto".to_owned()));
        let auto = asked.as_deref() == Some("auto");
        if !(auto || asked.as_deref() == Some("1")) {
            if !matches!(asked.as_deref(), Some("0" | "off" | "false" | "no")) {
                tracing::warn!(asked = asked.as_deref(), "HLE_DEFER_LISTS: not one of 0, 1, auto; off for this run");
            } else {
                tracing::info!("deferred lists: off (HLE_DEFER_LISTS=0)");
            }
            return false;
        }
        // Asked for but no host device yet: said, so a tester does not take a run without it
        // for one with it (a community tester; every caller today comes after the device).
        if crate::host::host().is_none() {
            tracing::warn!(asked = asked.as_deref(), default = set.is_none(), "HLE_DEFER_LISTS asked for before the host device was made: off for this run");
            return false;
        }
        let _ = AUTO.set(auto);
        start();
        crate::cpulever::LISTS_ON.store(true, Relaxed);
        true
    })
}

mod adapt;

/// `HLE_DEFER_LISTS=auto` ([`adapt`]).
static AUTO: OnceLock<bool> = OnceLock::new();
/// Whether threads of ours translate what is handed over now (always with
/// `HLE_DEFER_LISTS=1`; as [`adapt`] decides with `auto`).
static DEFERRING: AtomicBool = AtomicBool::new(true);
static ADAPT: Mutex<Option<adapt::Adapt>> = Mutex::new(None);

pub(crate) fn deferring() -> bool {
    DEFERRING.load(Relaxed)
}

/// Whether threads of ours translate for the whole run (`HLE_DEFER_LISTS=1`, not `auto`).
pub(crate) fn always() -> bool {
    on() && !AUTO.get().copied().unwrap_or(false)
}

/// Who translates from now on (`crate::trialcycle`, with [`always`] only).
pub(crate) fn defer(ours: bool) {
    DEFERRING.store(ours, Relaxed);
}

/// A frame the title presented (`crate::host`'s meter): with
/// `HLE_DEFER_LISTS=auto`, tells [`adapt`], which may switch who translates.
pub(crate) fn frame(now: std::time::Instant) {
    if !AUTO.get().copied().unwrap_or(false) {
        return;
    }
    let mut adapt = held(&ADAPT);
    let adapt = adapt.get_or_insert_with(|| {
        tracing::info!("deferred lists (auto): trying threads of ours and the title's own in turn");
        if learn() {
            let prior = learned_file()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|t| adapt::Learned::parse(&t))
                .unwrap_or_default();
            tracing::info!(
                pairs = prior.pairs,
                ours_better_in = prior.wins,
                score_ours_over_titles = format_args!("{:.3}", prior.ratio()),
                "deferred lists (auto): this PC's tally from the runs before (HLE_DEFER_LEARN=0 turns it off)"
            );
            adapt::Adapt::learning(now, prior.capped(adapt::LEARNED_PRIOR))
        } else {
            adapt::Adapt::new(now)
        }
    });
    let verdict = adapt.frame(now, crate::draw::drawn());
    DEFERRING.store(adapt.defer(), Relaxed);
    if verdict.is_some()
        && let Some(learned) = adapt.learned()
        && let Some(path) = learned_file()
    {
        // Small, once a trial (12 s at least); a failure only loses the tally.
        let _ = std::fs::write(path, learned.to_text());
    }
    static ON: OnceLock<bool> = OnceLock::new();
    if let Some(v) = verdict
        && hle_core::logging::report_on(&ON, "HLE_LOG_DEFER_LISTS")
    {
        tracing::info!(
            ours = v.defer,
            pairs = v.pairs,
            ours_better_in = v.wins,
            score_ours_over_titles = format_args!("{:.3}", v.ratio),
            from_this_pcs_tally = v.learned,
            "deferred lists (auto): {} translate for the next {} s",
            if v.defer { "threads of ours" } else { "the title's threads" },
            v.keep.as_secs(),
        );
    }
}

/// `HLE_DEFER_LEARN`: on unless `0` (or `off`/`false`/`no`): `auto` keeps a
/// tally of this PC's trials ([`adapt::Learned`]) and follows it where a trial
/// decides nothing. Read once.
fn learn() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("HLE_DEFER_LEARN")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    })
}

/// Where the tally is kept: beside the pipeline cache (this PC's), if one is used.
/// Where `HLE_CORES=split` is in force, in a file of its own: there the threads
/// of ours and the title's share other processors, and what wins there says
/// nothing about a run without it.
fn learned_file() -> Option<std::path::PathBuf> {
    let name = if crate::host::drawing_threads_placed() {
        "defer-lists-learned-split.txt"
    } else {
        "defer-lists-learned.txt"
    };
    crate::pipeline::cache_folder().map(|d| d.join(name))
}

fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `HLE_STREAM_REUSE=1` (opt-in, read once): a stream goes back to [`WORDS`]
/// as soon as its calls are made, so the next one written is the one read
/// last, still in the processor's caches; and a call's barrier groups are
/// written into the stream with no small vectors on the way. Without it a
/// list's streams all wait for its end: 1.7 MB of them went round in a frame
/// of the city, each cold when its turn came. Nothing made of a stream names
/// a place in it after its call: every call's values are copied where they
/// are kept (the views the targets name: `State::target_views`), and D3D12
/// reads its arrays during the call. (`State::target_handles` holds places
/// in streams, never read through: a diagnostics count hashes them.) Said
/// only when on.
/// The trial cycle turns it off and on (`crate::trialcycle`): each piece of a
/// stream asks once.
fn stream_reuse() -> bool {
    stream_reuse_set() && crate::trialcycle::holds(crate::trialcycle::LEAN)
}

/// Whether [`stream_reuse`] is on for the run, cycle or not.
pub(crate) fn stream_reuse_set() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = hle_core::switch::on("HLE_STREAM_REUSE");
        if on {
            tracing::info!("deferred lists: a stream is used again as soon as it is translated (HLE_STREAM_REUSE)");
        }
        on
    })
}

/// What a title list keeps: the recording being written and its words not
/// handed over yet.
#[derive(Default)]
pub(super) struct Front {
    recording: Option<Arc<Recording>>,
    words: Vec<u64>,
    closed: bool,
    submitted: bool,
    /// Blocks [`allocate_upload`] handed out while nothing was recorded (the
    /// list closed): kept until the next reset, as without the deferral.
    unrecorded: Vec<Vec<u8>>,
    /// Where its next tables lie ([`table_memory`]): what is left of the last
    /// piece the recording was given; and the pieces it was given since the
    /// last words were handed over, which go with those that bind the tables.
    hot: crate::hottables::Rest,
    pieces: crate::hottables::Pieces,
}

impl Drop for Front {
    fn drop(&mut self) {
        self.leave();
    }
}

impl Front {
    /// Lets go of the recording there is: one never submitted is not run
    /// any further (its calls are passed over).
    fn leave(&mut self) {
        if let Some(recording) = self.recording.take()
            && !self.submitted
        {
            recording.abandoned.store(true, Release);
        }
        self.words.clear();
        self.hot.over();
        // (Only words that nobody will read bind the tables in these.)
        self.pieces = Default::default();
    }

    /// Begins a recording, with `pipeline` bound.
    pub(super) fn begin(&mut self, kind: u32, pipeline: This) {
        self.leave();
        let recording = Arc::new(Recording::new(kind));
        self.recording = Some(recording);
        self.unrecorded.clear();
        self.closed = false;
        self.submitted = false;
        if stream_reuse_set() && self.words.capacity() == 0 {
            // (Given back when the list was closed: [`Self::close`].)
            self.words = fresh_stream();
        }
        self.put(RESET, &[pipeline as u64]);
    }

    #[inline]
    fn put(&mut self, op: u64, args: &[u64]) {
        if self.closed || self.recording.is_none() {
            return;
        }
        self.words.push(op | (args.len() as u64) << 16);
        self.words.extend_from_slice(args);
        if self.words.len() >= chunk() {
            self.hand_over();
        }
    }

    /// [`Self::put`] of some words and then the bytes of some things.
    fn put_with(&mut self, op: u64, args: &[u64], blobs: &[&[u8]]) {
        if self.closed || self.recording.is_none() {
            return;
        }
        let at = self.words.len();
        self.words.push(0);
        self.words.extend_from_slice(args);
        for blob in blobs {
            let from = self.words.len();
            self.words.resize(from + blob.len().div_ceil(8), 0);
            // SAFETY: the words just made hold the bytes; plain data.
            unsafe {
                std::ptr::copy_nonoverlapping(blob.as_ptr(), self.words.as_mut_ptr().add(from).cast(), blob.len())
            };
        }
        let len = (self.words.len() - at - 1) as u64;
        self.words[at] = op | len << 16;
        if self.words.len() >= chunk() {
            self.hand_over();
        }
    }

    /// `groups` and their records, as [`Self::put_with`] writes them for
    /// [`barrier_groups`], straight into the stream ([`stream_reuse`]).
    fn put_groups(&mut self, groups: &[Group]) {
        if self.closed || self.recording.is_none() {
            return;
        }
        let at = self.words.len();
        self.words.extend_from_slice(&[0, groups.len() as u64, 1]);
        self.words.extend(groups.iter().map(Group::head));
        for g in groups {
            let bytes = g.bytes();
            let from = self.words.len();
            self.words.resize(from + bytes.len().div_ceil(8), 0);
            // SAFETY: the words just made hold the bytes; plain data.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.words.as_mut_ptr().add(from).cast(), bytes.len())
            };
        }
        let len = (self.words.len() - at - 1) as u64;
        self.words[at] = BARRIER_GROUPS | len << 16;
        if self.words.len() >= chunk() {
            self.hand_over();
        }
    }

    fn hand_over(&mut self) {
        let Some(recording) = &self.recording else { return };
        if self.words.is_empty() {
            return;
        }
        let words = std::mem::replace(&mut self.words, fresh_stream());
        recording.handed.fetch_add(1, Release);
        let schedule = {
            let mut inner = held(&recording.inner);
            inner.chunks.push_back(words);
            inner.hot.join(&mut self.pieces);
            !std::mem::replace(&mut inner.scheduled, true)
        };
        if !schedule {
            // A thread (of ours, or the title's) is on it and takes this
            // chunk too, in order.
            return;
        }
        // Not deferring: translated here, at once, as without the deferral
        // ([`adapt`]). Not while this thread rewrites a global table: the
        // translation would wait for the rewrite it is inside.
        if !deferring() && !REWRITING.get() {
            recording.clone().run_guarded();
            return;
        }
        recording.queued_at.store(crate::framebook::us(), Relaxed);
        held(&READY).push_back(recording.clone());
        WORK.notify_one();
    }

    /// Memory for a table of `entries` descriptors that the list is about to
    /// bind ([`table_memory`]): behind the one before, in the piece that is in
    /// or in another; none if there is none to be had.
    fn table(&mut self, entries: u32) -> Option<u64> {
        use crate::hottables::{Rest, Why, elsewhere};
        let Some(recording) = self.recording.as_ref().filter(|_| !self.closed) else {
            return elsewhere(Why::Closed);
        };
        if !Rest::fits(entries) {
            return elsewhere(Why::Size);
        }
        if let Some(at) = self.hot.table(entries) {
            return Some(at);
        }
        if !self.hot.next(recording.serial, &mut self.pieces) {
            return elsewhere(Why::Full);
        }
        self.hot.table(entries)
    }

    fn close(&mut self) {
        if self.closed {
            return;
        }
        self.put(CLOSE, &[]);
        self.closed = true;
        self.hot.over();
        self.hand_over();
        if stream_reuse() {
            // Nothing is written until the next reset, a frame away: a list
            // that kept the stream it was just given would find it cold.
            give_back_one(std::mem::take(&mut self.words));
        }
    }
}

/// Streams' memory to use again.
static WORDS: Mutex<Pool> = Mutex::new(Pool::new());

/// The most bytes of streams [`WORDS`] keeps: a stream is usually made with
/// `chunk() + 256` words (5 KiB), so 1,024 of them are 5 MiB. Without a
/// ceiling in bytes, 1,024 streams grown to `16 * CHUNK` words would be kept
/// for good (48 MiB).
const POOL_BYTES: usize = 8 << 20;

/// Streams kept to use again, at most 1,024 and [`POOL_BYTES`].
struct Pool {
    streams: Vec<Vec<u64>>,
    bytes: usize,
}

impl Pool {
    const fn new() -> Self {
        Pool { streams: Vec::new(), bytes: 0 }
    }

    fn take(&mut self) -> Option<Vec<u64>> {
        let s = self.streams.pop()?;
        self.bytes -= s.capacity() * 8;
        Some(s)
    }

    /// Keeps `s` if it fits; else it is freed.
    fn keep(&mut self, mut s: Vec<u64>) {
        let bytes = s.capacity() * 8;
        if self.streams.len() < 1024 && s.capacity() <= 16 * CHUNK && self.bytes + bytes <= POOL_BYTES {
            s.clear();
            self.bytes += bytes;
            self.streams.push(s);
        }
    }
}

/// A stream to write: the one given back last, or a new one.
fn fresh_stream() -> Vec<u64> {
    held(&WORDS).take().unwrap_or_else(|| Vec::with_capacity(chunk() + 256))
}

/// A stream nobody reads any more ([`stream_reuse`]): the next one written.
/// (One without memory is not kept: whoever took it would have to grow it.)
fn give_back_one(stream: Vec<u64>) {
    if stream.capacity() != 0 {
        held(&WORDS).keep(stream);
    }
}

fn give_back(streams: Vec<Vec<u64>>) {
    let mut words = held(&WORDS);
    for s in streams {
        words.keep(s);
    }
}

/// Recordings with words to translate, waiting for a thread.
static READY: Mutex<VecDeque<Arc<Recording>>> = Mutex::new(VecDeque::new());
static WORK: Condvar = Condvar::new();


/// Lists of ours no recording uses.
static BACKS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// A title list's calls, handed over in chunks, and the list of ours they
/// are made on.
pub(crate) struct Recording {
    kind: u32,
    /// Its number, no other's in the run: who holds its tables' memory
    /// (`crate::hottables`).
    serial: u64,
    inner: Mutex<Inner>,
    /// Translated to its end.
    done: AtomicBool,
    /// Told when chunks are translated and when it is done.
    moved: Condvar,
    abandoned: AtomicBool,
    /// Chunks handed over, and translated.
    handed: AtomicU64,
    translated: AtomicU64,
    /// The thread of ours running it now (`HLE_LIST_BOOST`; null: none).
    runner: std::sync::atomic::AtomicPtr<crate::turns::Runner>,
    /// When it was last put in [`READY`] and last taken from it by a thread of ours
    /// (`crate::framebook::us`; 0: no frame book).
    queued_at: AtomicU64,
    taken_at: AtomicU64,
}

#[derive(Default)]
struct Inner {
    chunks: VecDeque<Vec<u64>>,
    /// Streams translated, kept until the end (with [`stream_reuse`] none
    /// is: no command names a place in one after its call).
    kept: Vec<Vec<u64>>,
    /// The memory of the tables its chunks bind ([`table_memory`]), until it
    /// is translated to its end; one never closed gives it back when it is
    /// dropped.
    hot: crate::hottables::Pieces,
    /// It is among [`READY`] or being translated.
    scheduled: bool,
    /// The list of ours (0: none yet).
    back: usize,
    /// That list was closed by the stream.
    closed: bool,
    /// Draws held back to be made in another order ([`sort_draws_set`]; none before the first chunk and after the last).
    sorter: Option<Box<Sorter>>,
}

/// `HLE_SORT_DRAWS=1`: draws that leave the same picture in any order (`crate::pipeline::any_order`: nothing blends,
/// the nearest point stays), at most [`WAITING`] with nothing else between them, are made state by state of the card
/// and in one pipeline by pipeline. A change of what the card keeps apart from the programs takes one of its few
/// contexts, and the next draws wait where none is free. Each draw is made with the settings it had, and every other
/// call keeps its place among them.
pub(crate) fn sort_draws_set() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = hle_core::switch::on("HLE_SORT_DRAWS");
        if on {
            tracing::info!("perf: opaque draws are made in order of the card's state and of pipeline (HLE_SORT_DRAWS)");
        }
        on
    })
}

/// Draws that may wait together.
const WAITING: usize = 64;
/// Draws one after the other that stay where they are before the rest of the pass is left as it comes.
const STAYING: u32 = 16;
/// Settings kept before those nothing names are left out.
const KEPT: usize = 1024;
/// A setting's place: pipeline, topology, index buffer, stencil reference, then the root slots.
const PIPELINE: usize = 0;
const TOPOLOGY: usize = 1;
const INDICES: usize = 2;
const STENCIL: usize = 3;
const ROOT: usize = 4;
const ROOTS: usize = 16;
const PLACES: usize = ROOT + ROOTS;
/// The setting in force in each place: its number in `Sorter::sets` (0: none since the sorter began).
type Snap = [u32; PLACES];

/// A call's words: settings have four at most, draws eight.
type Words<const N: usize> = ([u64; N], u32);
fn words<const N: usize>(all: &[u64]) -> Option<Words<N>> {
    let mut own = [0; N];
    own.get_mut(..all.len())?.copy_from_slice(all);
    Some((own, all.len() as u32))
}
/// (All of them, then only as many as there are: a copy of a known size is a few moves.)
fn put_words<const N: usize>(out: &mut Vec<u64>, (own, len): &Words<N>) {
    let end = out.len() + *len as usize;
    out.extend_from_slice(own);
    out.truncate(end);
}

/// What a place holds: a call of the stream, or the constants the title's calls left in a root slot.
#[derive(Clone, Copy, Default)]
struct Setting {
    call: Words<4>,
    /// The slot's values in `Sorter::values`, from its first.
    at: u32,
    len: u32,
    /// Constants: those known, a bit each (the others are what they were as the sorter began). 0: a call.
    known: u64,
    /// Constants begun over a call: that call's number, told first, as it empties the slot. 0: none.
    over: u32,
    /// A call that binds a table.
    table: bool,
}

/// A draw that waits: its settings, and its call.
struct Draw {
    settings: Snap,
    call: Words<8>,
    /// Its place: the state it leaves the card in, its pipeline, its turn, eight bits each.
    rank: u32,
}

#[derive(Default)]
struct Sorter {
    on: bool,
    /// Occlusion queries open: what they count hangs on the order.
    queries: u32,
    /// A quad mask is in force: it lasts until the title's next pipeline, and draws with it stay where they are.
    quad: bool,
    values: Vec<u32>,
    sets: Vec<Setting>,
    now: Snap,
    told: Snap,
    /// Per root slot the table the title bound last, whatever else the slot had since, and the one told last
    /// (`State::set_table_noted` keeps a slot's table too, and knows one bound again with no fill by it alone).
    tables: [u32; ROOTS],
    tables_told: [u32; ROOTS],
    /// Settings up to this number are in use (a draw's, or told): what comes next is written beside them.
    used: u32,
    /// Settings after this number were made since the last call told in its place: a call of the stream may leave
    /// others in force than the last told.
    since: u32,
    /// Of the pipeline in force: its address, `any_order` and `kept_state` (asked for at its first draw).
    pipeline: Option<(u64, u64, u64)>,
    /// Draws that stayed where they are since the last that waited.
    staying: u32,
    waiting: Vec<Draw>,
    /// `any_order` of the draws that wait; places where the settings in force cannot be told in place of the first's.
    key: u64,
    apart: u32,
    /// The states and the pipelines of the draws that wait, each by its first draw, after the ones made last.
    states: Vec<(u64, u64)>,
    pipelines: Vec<u64>,
    /// For [`COUNTED`], until the list is closed.
    counts: [u64; 6],
}

/// Rows of draws made, the draws in them, and how often the card's state and the pipeline changed within the rows: as
/// the title has them, as they were made.
static COUNTED: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// The report's line (with `HLE_CARD_TIMES`), while [`sort_draws_set`].
pub(crate) fn sorted_report(frames: f64) {
    if sort_draws_set() {
        let [rows, draws, states, states_made, pipelines, pipelines_made] =
            COUNTED.each_ref().map(|n| n.swap(0, Relaxed) as f64 / frames);
        tracing::info!(
            "opaque draws in order (HLE_SORT_DRAWS), per frame over {frames:.0} frames: {draws:.0} draws in {rows:.0} \
             rows; within them the card's state changed {states_made:.0} times ({states:.0} in the title's order), the \
             pipeline {pipelines_made:.0} times ({pipelines:.0})"
        );
    }
}

/// Values two a word, as the stream has them.
fn dwords(words: &[u64]) -> &[u32] {
    // SAFETY: plain data, twice as many of half the size.
    unsafe { std::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 2) }
}

/// Whether a call draws, and that alone (an indirect one: its signature has one argument, a draw or a mesh one).
fn is_draw(op: u64, w: &[u64]) -> bool {
    op == Plain::EXECUTE_INDIRECT as u64 && matches!(arguments(w), &[[0 | 1 | 10, ..]])
        || [Plain::DRAW, Plain::DRAW_INDEXED, Plain::DISPATCH_MESH, Plain::DISPATCH_MESH_X].into_iter().any(|p| p as u64 == op)
}
/// The arguments of an indirect call's signature.
fn arguments(w: &[u64]) -> &[[u32; 4]] {
    crate::signature::layout(w[0] as This).map_or(&[], |(_, arguments)| arguments)
}

/// Whether a pass has a depth view that its draws write through, as `State::set_targets` binds it. (With no such view
/// there, one whose texture has no copy on the card, or one that is read only, nothing keeps the nearest: the last draw
/// made shows.)
fn writes_depth(w: &[u64]) -> bool {
    let view = w.get(3 + w[0] as usize * RECORD..).unwrap_or(&[]);
    w[2] != 0
        && view.len() >= RECORD
        && crate::descriptor::dsv_record(view.as_ptr() as u64).is_some_and(|view| {
            // (1: depth is read only.)
            view.depth_desc().is_none_or(|d| d.Flags.0 & 1 == 0)
                && crate::resource::host_resource(view.resource).is_some()
        })
}

/// Sorters whose lists are closed: their memory serves the next ones.
static SORTERS: Mutex<Vec<Box<Sorter>>> = Mutex::new(Vec::new());

impl Sorter {
    /// For a list that begins.
    fn fresh() -> Box<Self> {
        let mut sorter = held(&SORTERS).pop().unwrap_or_default();
        (sorter.on, sorter.queries) = (false, 0);
        sorter
    }
    /// Its list is closed.
    fn spare(mut self: Box<Self>) {
        for (all, n) in COUNTED.iter().zip(std::mem::take(&mut self.counts)) {
            all.fetch_add(n, Relaxed);
        }
        held(&SORTERS).push(self);
    }

    /// A chunk of the stream, in the order it is to be made. Draws may stay behind for the next chunk; the
    /// list's close, like any call that is neither a setting nor such a draw, brings them all out before it.
    fn feed(&mut self, stream: &[u64]) -> Vec<u64> {
        let mut out = fresh_stream();
        let mut rest = stream;
        while let Some(&head) = rest.first() {
            let all;
            (all, rest) = rest.split_at((1 + (head >> 16) as usize).min(rest.len()));
            let (op, w) = (head & 0xffff, &all[1..]);
            // (An upload block is told at once, and once.)
            if self.on && op != UPLOAD {
                let draws = is_draw(op, w);
                if draws && self.waits(all, &mut out) || !draws && self.sets_something(op, all) {
                    continue;
                }
                self.settle(&mut out);
                // (A pass of draws that blend, say: nothing to win by following it.)
                self.staying += u32::from(draws);
                self.on &= self.staying < STAYING;
                // (One that also sets something leaves what this sorter does not know.)
                self.on &= op != Plain::EXECUTE_INDIRECT as u64 || arguments(w).len() == 1;
            }
            out.extend_from_slice(all);
            // (Kind 2, a timestamp, only ends.)
            if op == Plain::BEGIN_QUERY as u64 && w[1] != 2 {
                self.queries += 1;
            } else if op == Plain::END_QUERY as u64 && w[1] != 2 {
                self.queries = self.queries.saturating_sub(1);
            } else if op == Plain::QUAD_MASK as u64 {
                self.quad = true;
            } else if op == TARGETS {
                // (It may go on and off within the run, `crate::trialcycle`: from one pass to the next.)
                self.begin(crate::trialcycle::holds(crate::trialcycle::ORDER) && writes_depth(w));
            }
        }
        out
    }

    /// The title sets its targets: nothing waits. What it set before stays in force, known only where draws were
    /// sorted up to here.
    fn begin(&mut self, on: bool) {
        self.staying = 0;
        if std::mem::replace(&mut self.on, on) && on {
            return;
        }
        self.values.clear();
        self.sets.clear();
        self.sets.push(Setting::default());
        (self.now, self.told) = Default::default();
        (self.tables, self.tables_told) = Default::default();
        (self.used, self.since, self.pipeline, self.quad) = (0, 0, None, false);
    }

    /// Takes a call that sets something. `false`: no such call, or one to be told in its place; the pass may go
    /// on as the title has it from there (`self.on`).
    fn sets_something(&mut self, op: u64, all: &[u64]) -> bool {
        const CONSTANT: u64 = Plain::GRAPHICS_CONSTANT as u64;
        const VIEW: u64 = Plain::GRAPHICS_VIEW as u64;
        const SET_PIPELINE: u64 = Plain::SET_PIPELINE as u64;
        const SET_TOPOLOGY: u64 = Plain::TOPOLOGY as u64;
        const STENCIL_REF: u64 = Plain::STENCIL_REF as u64;
        let w = &all[1..];
        let place = match op {
            GRAPHICS_CONSTANTS => return self.constants(w[0] & 0xffff_ffff, w[0] >> 32, w[1], dwords(&w[2..])),
            CONSTANT => return self.constants(w[0], w[2], 1, &[w[1] as u32]),
            VIEW => ROOT as u64 + w[0],
            TABLE | ROOT_VIEW if w[0] & 1 == 0 => ROOT as u64 + (w[0] >> 32),
            SET_PIPELINE => PIPELINE as u64,
            SET_TOPOLOGY => TOPOLOGY as u64,
            STENCIL_REF => STENCIL as u64,
            INDEX_BUFFER => INDICES as u64,
            _ => return false,
        };
        let p = place as usize;
        if place >= PLACES as u64 {
            self.on = false;
            return false;
        }
        // A table bound with no fill before it, and not the one its slot has: known only if it is persistent.
        if op == TABLE && w[0] & 2 == 0 {
            let last = self.tables[p - ROOT];
            if last != 0 && self.sets[last as usize].call.0[2] == w[1] {
                self.now_has(p, last);
                return true;
            }
            if crate::tablefill::unfilled(w[1]) == crate::tablefill::Described::None {
                self.on = false;
                return false;
            }
        }
        let Some(call) = words(all) else {
            self.on = false;
            return false;
        };
        let number = self.adds(p, Setting { call, table: op == TABLE, ..Default::default() });
        if op == TABLE {
            self.tables[p - ROOT] = number;
        } else if p == PIPELINE {
            (self.pipeline, self.quad) = (None, false);
        }
        true
    }

    fn adds(&mut self, p: usize, setting: Setting) -> u32 {
        let number = self.sets.len() as u32;
        self.sets.push(setting);
        self.now_has(p, number);
        number
    }

    /// Setting `number` is in force at `p`. Draws may change places only while none leans on what another's
    /// settings left: each place holds a call, or constants of which the same are known.
    fn now_has(&mut self, p: usize, number: u32) {
        self.now[p] = number;
        if let Some(first) = self.waiting.first() {
            let shape = |n: u32| {
                let s = &self.sets[n as usize];
                (n != 0, s.known, s.over != 0)
            };
            let apart = shape(first.settings[p]) != shape(number);
            self.apart = self.apart & !(1 << p) | u32::from(apart) << p;
        }
    }

    /// Constants of a root slot from `from` on.
    fn constants(&mut self, slot: u64, from: u64, count: u64, values: &[u32]) -> bool {
        if slot >= ROOTS as u64 || count == 0 || from.saturating_add(count) > 64 || values.len() < count as usize {
            self.on = false;
            return false;
        }
        let (p, from, count) = (ROOT + slot as usize, from as usize, count as usize);
        let was = self.now[p];
        let mut s = self.sets[was as usize];
        let known = s.known | (u64::MAX >> (64 - count)) << from;
        if was <= self.used || known != s.known {
            let (at, len) = (self.values.len(), 64 - known.leading_zeros());
            self.values.extend_from_within(if s.known != 0 { s.at as usize..(s.at + s.len) as usize } else { 0..0 });
            self.values.resize(at + len as usize, 0);
            let over = if s.known != 0 { s.over } else { was };
            s = Setting { at: at as u32, len, known, over, ..Default::default() };
            self.adds(p, s);
        }
        let at = s.at as usize + from;
        self.values[at..at + count].copy_from_slice(&values[..count]);
        true
    }

    /// Takes a draw that may change places with its neighbours; `false`: it stays where it is.
    fn waits(&mut self, all: &[u64], out: &mut Vec<u64>) -> bool {
        if self.queries != 0 || self.quad || self.now[PIPELINE] == 0 {
            return false;
        }
        let (pipeline, key, kept) = *self.pipeline.get_or_insert_with(|| {
            let this = self.sets[self.now[PIPELINE] as usize].call.0[1];
            let (key, kept) = crate::pipeline::any_order(this as This);
            (this, key, kept)
        });
        if key == 0 {
            // (Asked again at the next draw: its pipeline may be made by then.)
            self.pipeline = None;
            return false;
        }
        let Some(call) = words(all) else { return false };
        if !self.waiting.is_empty() && (key != self.key || self.apart != 0 || self.waiting.len() == WAITING) {
            self.flush(out);
        }
        if self.waiting.is_empty() {
            (self.key, self.apart) = (key, 0);
        }
        let state = (kept, if self.now[STENCIL] == 0 { u64::MAX } else { self.sets[self.now[STENCIL] as usize].call.0[1] });
        let rank = place_of(&mut self.states, state) << 16 | place_of(&mut self.pipelines, pipeline) << 8;
        self.used = self.sets.len() as u32 - 1;
        self.staying = 0;
        self.waiting.push(Draw { settings: self.now, call, rank: rank | self.waiting.len() as u32 });
        true
    }

    /// The draws that wait, state by state and in one pipeline by pipeline: those of the last draw made first, then
    /// each by its first draw, and the title's order within a pipeline.
    fn flush(&mut self, out: &mut Vec<u64>) {
        let mut order = [0; WAITING];
        let count = self.waiting.len();
        for (o, d) in order.iter_mut().zip(&self.waiting) {
            *o = d.rank;
        }
        let changes = |ranks: &[u32], bits: u32| ranks.windows(2).filter(|w| w[0] >> bits != w[1] >> bits).count() as u64;
        let (states, pipelines) = (changes(&order[..count], 16), changes(&order[..count], 8));
        order[..count].sort_unstable();
        let made = (changes(&order[..count], 16), changes(&order[..count], 8));
        for (n, more) in self.counts.iter_mut().zip([1, count as u64, states, made.0, pipelines, made.1]) {
            *n += more * u64::from(count != 0);
        }
        let waiting = std::mem::take(&mut self.waiting);
        for o in &order[..count] {
            let draw = &waiting[(o & 0xff) as usize];
            self.tell(out, &draw.settings);
            put_words(out, &draw.call);
        }
        if let Some(last) = order[..count].last() {
            let (state, pipeline) = (self.states[(last >> 16) as usize], self.pipelines[(last >> 8 & 0xff) as usize]);
            self.states.clear();
            self.states.push(state);
            self.pipelines.clear();
            self.pipelines.push(pipeline);
        }
        self.waiting = waiting;
        self.waiting.clear();
        if self.sets.len() > KEPT {
            self.forget();
        }
    }

    /// Leaves out the settings nothing names any more (no draw waits): the others keep their order.
    fn forget(&mut self) {
        let mut named: Vec<u32> = [0].into_iter().chain(self.now).chain(self.told).chain(self.tables).chain(self.tables_told).collect();
        named.extend_from_within(..);
        let count = named.len() / 2;
        for n in &mut named[count..] {
            *n = self.sets[*n as usize].over;
        }
        named.sort_unstable();
        named.dedup();
        let mut end = 0;
        for (to, &from) in named.iter().enumerate() {
            let mut s = self.sets[from as usize];
            self.values.copy_within(s.at as usize..(s.at + s.len) as usize, end);
            s.at = end as u32;
            end += s.len as usize;
            s.over = named.partition_point(|&n| n < s.over) as u32;
            self.sets[to] = s;
        }
        self.sets.truncate(named.len());
        self.values.truncate(end);
        let places = self.now.iter_mut().chain(&mut self.told).chain(&mut self.tables).chain(&mut self.tables_told);
        for n in places {
            *n = named.partition_point(|&k| k < *n) as u32;
        }
        // (All that is left is in use, or told.)
        self.used = named.len() as u32 - 1;
        self.since = named.partition_point(|&k| k <= self.since) as u32 - 1;
    }

    /// The draws that wait, then everything as the title has it now: each slot's table, and the settings in force.
    fn settle(&mut self, out: &mut Vec<u64>) {
        self.flush(out);
        for slot in 0..ROOTS {
            if self.tables[slot] != self.tables_told[slot] {
                self.tell_call(out, ROOT + slot, self.tables[slot]);
            }
        }
        let now = self.now;
        self.tell(out, &now);
        self.used = self.sets.len() as u32 - 1;
        self.since = self.used;
    }

    /// The settings `want`, where they are not the last told.
    fn tell(&mut self, out: &mut Vec<u64>, want: &Snap) {
        let mut places = 0u32;
        for p in 0..PLACES {
            places |= u32::from(want[p] != self.told[p] && want[p] != 0) << p;
        }
        while places != 0 {
            let p = places.trailing_zeros() as usize;
            places &= places - 1;
            let (new, old) = (&self.sets[want[p] as usize], &self.sets[self.told[p] as usize]);
            if new.known == 0 {
                if self.told[p] > self.since && old.known == 0 && !new.table && new.call == old.call {
                    self.told[p] = want[p];
                } else {
                    self.tell_call(out, p, want[p]);
                }
                continue;
            }
            // Constants: only those that differ, where the slot has been constants since the same call, and none more than
            // these (the title may have made that call again since, and those are gone).
            let (new, old) = (*new, *old);
            let mut differ = new.known;
            if old.known != 0 && old.over == new.over && old.known & !new.known == 0 {
                let (a, b) = (&self.values[old.at as usize..][..old.len as usize], &self.values[new.at as usize..]);
                let same = |(a, b): (&u32, &u32)| a == b;
                let from = a.iter().zip(b).take_while(|&v| same(v)).count();
                let to = from + a[from..].iter().zip(&b[from..]).rposition(|v| !same(v)).map_or(0, |i| i + 1);
                // (Beyond what the slot was told, all of it.)
                differ &= !(old.known & (below(from) | !below(to)));
            } else if new.over != 0 && self.told[p] != new.over {
                self.tell_call(out, p, new.over);
            }
            self.told[p] = want[p];
            while differ != 0 {
                // From the first to the last, or up to the first not known.
                let from = differ.trailing_zeros() as usize;
                let run = from + (!(new.known >> from)).trailing_zeros().min(64 - from as u32) as usize;
                let to = 64 - (differ & below(run)).leading_zeros() as usize;
                differ &= !below(to);
                let values = &self.values[new.at as usize..][from..to];
                let words = (to - from).div_ceil(2) as u64 + 2;
                out.extend_from_slice(&[
                    GRAPHICS_CONSTANTS | words << 16,
                    (p - ROOT) as u64 | (from as u64) << 32,
                    (to - from) as u64,
                ]);
                out.extend(values.chunks(2).map(|v| u64::from(v[0]) | v.get(1).map_or(0, |&v| u64::from(v) << 32)));
            }
        }
    }

    fn tell_call(&mut self, out: &mut Vec<u64>, p: usize, number: u32) {
        let s = &self.sets[number as usize];
        if s.table {
            self.tables_told[p - ROOT] = number;
        }
        put_words(out, &s.call);
        self.told[p] = number;
    }
}

/// The bits below `n`, 64 at most.
fn below(n: usize) -> u64 {
    if n < 64 { (1 << n) - 1 } else { u64::MAX }
}

/// Where `what` stands among `all`: at the end, if it is new there.
fn place_of<T: PartialEq>(all: &mut Vec<T>, what: T) -> u32 {
    let at = all.iter().rposition(|w| *w == what).unwrap_or_else(|| {
        all.push(what);
        all.len() - 1
    });
    at as u32
}

impl Recording {
    fn new(kind: u32) -> Self {
        static SERIALS: AtomicU64 = AtomicU64::new(1);
        Recording {
            kind,
            serial: SERIALS.fetch_add(1, Relaxed),
            inner: Mutex::default(),
            done: AtomicBool::new(false),
            moved: Condvar::new(),
            abandoned: AtomicBool::new(false),
            handed: AtomicU64::new(0),
            translated: AtomicU64::new(0),
            runner: std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
            queued_at: AtomicU64::new(0),
            taken_at: AtomicU64::new(0),
        }
    }

    fn done(&self) -> bool {
        self.done.load(Acquire)
    }

    /// The list of ours it went to (null: none yet).
    fn back(&self) -> This {
        held(&self.inner).back as This
    }

    /// Takes it out of [`READY`] if no thread has taken it yet: the caller
    /// translates it ([`Self::run`]).
    fn claim(self: &Arc<Self>) -> bool {
        let mut ready = held(&READY);
        match ready.iter().position(|r| Arc::ptr_eq(r, self)) {
            Some(i) => {
                ready.remove(i);
                true
            }
            None => false,
        }
    }

    /// Waits until the chunks handed over so far are translated (and with
    /// `whole`, until it is done); translates it here if no thread of ours
    /// has taken it. The microseconds it translated here (with the detail or the frame book).
    fn wait(self: &Arc<Self>, whole: bool) -> u64 {
        let target = self.handed.load(Acquire);
        let mut since: Option<std::time::Instant> = None;
        // Of the wait, what this thread translated itself (with the detail or the frame book).
        let mut own_us = 0u64;
        // `HLE_LIST_BOOST`: the thread running it raised once a wait.
        let mut boost_tried = false;
        // The wait's time, for the CPU lever's line (`crate::cpulever`).
        let counted = |since: Option<std::time::Instant>, own_us: u64| {
            if let Some(since) = since {
                let us = since.elapsed().as_micros() as u64;
                crate::cpulever::LIST_WAITS[0].fetch_add(1, Relaxed);
                crate::cpulever::LIST_WAITS[1].fetch_add(us, Relaxed);
                crate::framebook::add(crate::framebook::Sum::ListWaits, 1);
                crate::framebook::add(crate::framebook::Sum::ListWaitUs, us.saturating_sub(own_us));
                if crate::cpulever::detail() {
                    crate::cpulever::thread_us(crate::cpulever::TH_WAIT, us.saturating_sub(own_us));
                    crate::cpulever::thread_us(crate::cpulever::TH_SELF, own_us);
                }
            }
        };
        loop {
            let finished = if whole { self.done() } else { self.translated.load(Acquire) >= target };
            if finished {
                counted(since, own_us);
                return own_us;
            }
            since.get_or_insert_with(std::time::Instant::now);
            if self.claim() {
                crate::cpulever::LIST_WAITS[2].fetch_add(1, Relaxed);
                crate::framebook::add(crate::framebook::Sum::ListOwn, 1);
                let own = (crate::cpulever::detail() || crate::framebook::on()).then(std::time::Instant::now);
                self.run_guarded();
                if let Some(own) = own {
                    own_us += own.elapsed().as_micros() as u64;
                }
                continue;
            }
            if !boost_tried {
                boost_tried = true;
                if crate::turns::list_boost() {
                    let runner = self.runner.load(Acquire);
                    // SAFETY: runners are never freed.
                    let which = match unsafe { runner.as_ref() } {
                        None => 1,
                        Some(r) if r.raise() => 0,
                        Some(_) => 2,
                    };
                    crate::cpulever::LIST_BOOSTS[which].fetch_add(1, Relaxed);
                }
            }
            let inner = held(&self.inner);
            let finished = if whole { self.done() } else { self.translated.load(Acquire) >= target };
            if finished {
                counted(since, own_us);
                return own_us;
            }
            // (Timed: a chunk handed after the check is told too, but a
            // claim of ours races the thread that takes it.)
            drop(self.moved.wait_timeout(inner, std::time::Duration::from_millis(2)));
        }
    }

    /// [`Self::wait`] of the submitting thread for the whole list, for the frame book
    /// (`crate::framebook::list_waited`).
    fn wait_sending(self: &Arc<Self>) {
        let since = crate::framebook::us();
        if since == 0 {
            self.wait(true);
            return;
        }
        let chunks = self.handed.load(Acquire);
        let left = chunks.saturating_sub(self.translated.load(Acquire));
        let own_us = self.wait(true);
        let waited = (crate::framebook::us() - since).saturating_sub(own_us);
        let (queued, taken) = (self.queued_at.load(Relaxed), self.taken_at.load(Relaxed));
        // (Taken before it was last queued: this thread took it from the queue itself.)
        let (begun, stood) = if queued != 0 && taken >= queued { (since.saturating_sub(taken), taken - queued) } else { (0, 0) };
        crate::framebook::list_waited([waited, chunks, left, begun, stood]);
    }

    fn run_guarded(self: &Arc<Self>) {
        // A thread of ours says it runs it (`HLE_LIST_BOOST`), and is put
        // back at its level after, panic or not.
        let me = RUNNER.get();
        if let Some(me) = me {
            self.runner.store(std::ptr::from_ref(me).cast_mut(), Release);
        }
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.run())).is_err();
        if let Some(me) = me {
            self.runner.store(std::ptr::null_mut(), Release);
            me.lower_if_raised();
        }
        if failed {
            crate::host::fail(format_args!("a thread that translates lists panicked"));
        }
    }

    /// Translates what there is.
    fn run(self: &Arc<Self>) {
        use crate::framebook::{self, Sum};
        let Some(began) = framebook::clock() else {
            self.run_chunks();
            return;
        };
        let cycles = framebook::thread_cycles();
        let chunks = self.run_chunks();
        let sums = if TRANSLATOR.get() {
            [Sum::ListsUs, Sum::ListsCycles, Sum::ListsChunks]
        } else {
            [Sum::OwnUs, Sum::OwnCycles, Sum::OwnChunks]
        };
        framebook::add_since(sums[0], began);
        framebook::add(sums[1], framebook::thread_cycles().saturating_sub(cycles));
        framebook::add(sums[2], chunks);
    }

    /// [`Self::run`]; the chunks translated.
    fn run_chunks(self: &Arc<Self>) -> u64 {
        let mut chunks = 0;
        loop {
            let (chunk, back, sorter) = {
                let mut inner = held(&self.inner);
                let Some(chunk) = inner.chunks.pop_front() else {
                    inner.scheduled = false;
                    self.moved.notify_all();
                    return chunks;
                };
                if inner.back == 0 {
                    inner.back = back_list(self.kind) as usize;
                }
                let sorter = (sort_draws_set() && !self.abandoned.load(Acquire))
                    .then(|| inner.sorter.take().unwrap_or_else(Sorter::fresh));
                (chunk, inner.back as This, sorter)
            };
            // (A global table is read under [`reading`], at each draw.)
            let t = (crate::cpulever::detail() || crate::framebook::on()).then(std::time::Instant::now);
            crate::cpulever::IN_LIST.with(|c| c.set(true));
            let (_calls, closed) = crate::hottables::reading(self.serial, || match sorter {
                None => translate(back, &chunk, &self.abandoned),
                // Let go of by the title: nothing it names is looked at any more, and the draws that waited are not made.
                Some(_) if self.abandoned.load(Acquire) => translate(back, &chunk, &self.abandoned),
                Some(mut sorter) => {
                    let sorted = sorter.feed(&chunk);
                    let made = translate(back, &sorted, &self.abandoned);
                    if made.1 {
                        sorter.spare();
                    } else {
                        held(&self.inner).sorter = Some(sorter);
                    }
                    if stream_reuse() {
                        give_back_one(sorted);
                    } else {
                        held(&self.inner).kept.push(sorted);
                    }
                    made
                }
            });
            chunks += 1;
            crate::cpulever::IN_LIST.with(|c| c.set(false));
            if let Some(t) = t {
                let us = t.elapsed().as_micros() as u64;
                crate::cpulever::TRANSLATE[0].fetch_add(1, Relaxed);
                crate::cpulever::TRANSLATE[1].fetch_add(us, Relaxed);
                crate::cpulever::TRANSLATE[2].fetch_max(us, Relaxed);
                crate::framebook::most(crate::framebook::Sum::ChunkMostUs, us);
            }
            // This thread alone has the stream, and has read it to its end:
            // the pool's lock hands it on to whoever writes it next.
            let chunk = if stream_reuse() {
                give_back_one(chunk);
                None
            } else {
                Some(chunk)
            };
            let mut inner = held(&self.inner);
            inner.kept.extend(chunk);
            self.translated.fetch_add(1, Release);
            if closed {
                inner.closed = true;
                let kept = std::mem::take(&mut inner.kept);
                // Its tables were read for the last time: the next list the
                // title writes may put its own there.
                let tables = std::mem::take(&mut inner.hot);
                self.done.store(true, Release);
                drop(inner);
                drop(tables);
                give_back(kept);
            }
            self.moved.notify_all();
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let inner = self.inner.get_mut().unwrap_or_else(|e| e.into_inner());
        give_back(inner.chunks.drain(..).chain(std::mem::take(&mut inner.kept)).collect());
        if inner.back != 0 {
            if !inner.closed {
                // Left in the middle.
                super::close(inner.back as This);
            }
            const BACKS_MOST: usize = 256;
            let keep = {
                let mut backs = held(&BACKS);
                (backs.len() < BACKS_MOST).then(|| backs.push(inner.back)).is_some()
            };
            if !keep {
                // SAFETY: `back_list` made it with `Box::into_raw`; nobody uses it.
                unsafe { drop(Box::from_raw(inner.back as *mut List)) };
            }
        }
    }
}

/// A list of ours, closed (opened by its stream's first call, a reset).
fn back_list(kind: u32) -> This {
    if let Some(back) = held(&BACKS).pop() {
        // SAFETY: a list of ours nobody uses.
        unsafe { (*(back as *mut List)).kind = kind };
        return back as This;
    }
    Box::into_raw(super::back_list_boxed(kind)).cast_const().cast()
}

thread_local! {
    /// This thread is one of ours that translates.
    static TRANSLATOR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// This thread of ours, as a waiting submission raises it (`HLE_LIST_BOOST`).
    static RUNNER: std::cell::Cell<Option<&'static crate::turns::Runner>> = const { std::cell::Cell::new(None) };
}

/// Whether this thread is one of ours that translates.
pub(super) fn ours() -> bool {
    TRANSLATOR.get()
}

fn threads() -> usize {
    let cpus = std::thread::available_parallelism().map_or(8, |n| n.get());
    // All but two, at most 8 (the best of 4, 8, 16 and 32 at a heavy spot
    // on 36 logical CPUs, round 7; more contend inside translation). Up to 12
    // logical CPUs all but two: on 6 cores / 12 threads 10 beat 8 in every
    // pair and 12 tied 10, and 4 lost the whole gain (community work).
    let most = if cpus <= 12 { 10 } else { 8 };
    cpus.saturating_sub(2).clamp(1, most)
}

fn start() {
    let n = threads();
    for i in 0..n {
        let worker = move || {
            crate::turns::translator(i == 0);
            TRANSLATOR.set(true);
            if crate::turns::boost_possible() {
                RUNNER.set(crate::turns::Runner::of_this_thread());
            }
            SHARD.set(i.min(MOST_THREADS - 1));
            loop {
                let recording = {
                    let mut ready = held(&READY);
                    loop {
                        if let Some(r) = ready.pop_front() {
                            break r;
                        }
                        ready = WORK.wait(ready).unwrap_or_else(|e| e.into_inner());
                    }
                };
                recording.taken_at.store(crate::framebook::us(), Relaxed);
                recording.run_guarded();
            }
        };
        if let Err(e) = std::thread::Builder::new().name(format!("hle-list-{i}")).spawn(worker) {
            tracing::warn!(error = %e, "deferred lists: a thread less to translate them");
        }
    }
    tracing::info!(threads = n, "deferred lists: list calls are written down and translated by threads of ours (HLE_DEFER_LISTS=1, or auto: as tried)");
}

/// The front of a title list whose calls are written down.
fn front<'a>(this: This) -> &'a mut Front {
    // SAFETY: the title passes one of our lists; a list is recorded by one
    // thread at a time.
    unsafe { &mut (*this.cast_mut().cast::<List>()).thin }
}

/// Whether `this` is a title list whose calls are written down.
pub(crate) fn is_front(this: This) -> bool {
    if this.is_null() {
        return false;
    }
    // SAFETY: an object whose first field is its function table.
    let table = unsafe { this.cast::<*const ()>().read() };
    table == super::THIN_FUNCTIONS.0.as_ptr().cast() || table == super::NEWER_THIN_FUNCTIONS.0.as_ptr().cast()
}

/// The list of ours to use for `this` now, for a call made outside the
/// stream (a method not written down, an upscaler's or a ray tracing
/// build's recording): what was handed over before is translated first, so
/// the call takes its place in order. `this` itself if it is not a title
/// list written down; null if it has no recording.
pub(crate) fn for_external(this: This) -> This {
    if !is_front(this) {
        return this;
    }
    let front = front(this);
    if sort_draws_set() {
        front.put(SORT_HERE, &[]);
    }
    front.hand_over();
    let Some(recording) = front.recording.clone() else {
        return std::ptr::null();
    };
    recording.wait(false);
    recording.back()
}

/// Memory for a table of `entries` view descriptors that the calling thread
/// is about to fill and bind on list `this`, which it records: the table
/// stands there until the list's recording is translated to its end or let
/// go of (`crate::hottables`). None: the title finds it memory of its own,
/// as it does without the switch, for a list that is not written down, whose
/// calls the title's thread translates now, or that records nothing; and
/// with no memory of ours to be had.
pub(crate) fn table_memory(this: This, entries: u32) -> Option<u64> {
    use crate::hottables::{Why, elsewhere};
    if !crate::hottables::on() {
        return None;
    }
    if !is_front(this) {
        return elsewhere(Why::List);
    }
    if !deferring() {
        return elsewhere(Why::Undeferred);
    }
    front(this).table(entries)
}

/// The list a submission of `this` will name in its place ([`submitted`]):
/// the list of ours of its recording so far (no wait), else `this`.
pub(crate) fn submitted_as(this: This) -> This {
    if !is_front(this) {
        return this;
    }
    match &front(this).recording {
        Some(recording) => recording.back(),
        None => this,
    }
}

/// The lists of ours for the title lists of a submission, in order, each
/// translated to its end (lists not written down as they are).
pub(crate) fn submitted(lists: &[This]) -> Vec<This> {
    let mut out = Vec::with_capacity(lists.len());
    for &l in lists {
        if !is_front(l) {
            out.push(l);
            continue;
        }
        let front = front(l);
        front.close();
        front.submitted = true;
        let Some(recording) = front.recording.clone() else { continue };
        if !recording.done() {
            recording.wait_sending();
        }
        let back = recording.back();
        if !back.is_null() {
            out.push(back);
        }
    }
    out
}

/// Before the title rewrites a global block's table (once a frame): while the
/// returned guard lives, each persistent table this thread writes is kept from
/// the draws being translated, from its first write on ([`table_writing`]).
/// The caller lets one rewrite run at a time (the front end's lock): a rewrite
/// takes tables' locks in the order it writes them. (Waiting first for
/// everything handed over to be translated cost the title's threads ~119 ms a
/// frame at a heavy spot.)
pub(crate) fn drain() -> Option<Rewriting> {
    on().then(Rewriting::begin)
}

/// The title's persistent tables: 62 global blocks, two frame halves each. A
/// set of them is a `u128`; more tables would share locks.
const TABLES: usize = 128;

/// Per persistent table, a lock per translating thread (and one for the
/// others), each on its own cache line: a draw being translated reads a table
/// under its thread's ([`reading`]); a rewrite takes them all. With one lock
/// for all tables every draw stayed out of any rewrite: in a trace of a heavy
/// spot, seven or eight of eight translating threads stood at it a quarter of
/// the time a submission waited for them. A draw holds one table's lock at a
/// time and waits for no other, so a rewrite may take them in any order.
#[repr(align(64))]
struct Shard(std::sync::RwLock<()>);
const SHARDS: usize = MOST_THREADS + 1;
static LOCKS: [[Shard; SHARDS]; TABLES] = [const { [const { Shard(std::sync::RwLock::new(())) }; SHARDS] }; TABLES];

/// The locks a table has in use: one for each translating thread and one for
/// the others.
fn lanes() -> usize {
    static LANES: OnceLock<usize> = OnceLock::new();
    *LANES.get_or_init(|| threads().min(MOST_THREADS) + 1)
}

thread_local! {
    /// This thread's lock of each table.
    static SHARD: std::cell::Cell<usize> = const { std::cell::Cell::new(MOST_THREADS) };
    /// A rewrite is under way on this thread (what it hands over then goes to
    /// threads of ours, whatever [`adapt`] says), the tables it has locked,
    /// and their locks.
    static REWRITING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LOCKED: std::cell::Cell<u128> = const { std::cell::Cell::new(0) };
    static HELD: std::cell::RefCell<Vec<std::sync::RwLockWriteGuard<'static, ()>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// A rewrite of a global table under way on this thread (not `Send`: the locks
/// it takes are the thread's).
pub(crate) struct Rewriting(std::marker::PhantomData<*const ()>);

impl Rewriting {
    fn begin() -> Self {
        REWRITING.set(true);
        Rewriting(std::marker::PhantomData)
    }
}

impl Drop for Rewriting {
    fn drop(&mut self) {
        REWRITING.set(false);
        LOCKED.set(0);
        HELD.with_borrow_mut(Vec::clear);
    }
}

/// Whether this thread is rewriting a global table.
pub(crate) fn rewriting() -> bool {
    REWRITING.get()
}

/// Persistent table `i` is about to be written on this thread: in a rewrite,
/// no draw reads it until the rewrite ends.
pub(crate) fn table_writing(i: u32) {
    if i as usize >= TABLES {
        // Tables past the locks' count share them (more waiting, no lock missed): said once.
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!(table = i, locks = TABLES, "deferred lists: a table past the lock count; it shares a lock"));
    }
    let table = i as usize % TABLES;
    if !REWRITING.get() || LOCKED.get() >> table & 1 != 0 {
        return;
    }
    HELD.with_borrow_mut(|held| {
        held.extend(LOCKS[table][..lanes()].iter().map(|s| s.0.write().unwrap_or_else(|e| e.into_inner())));
    });
    LOCKED.set(LOCKED.get() | 1 << table);
}

/// Around a draw's reading of persistent table `i` (`crate::draw`), with
/// calls written down: not while it is rewritten.
pub(crate) fn reading(i: u32) -> Option<std::sync::RwLockReadGuard<'static, ()>> {
    if !on() {
        return None;
    }
    let lane = SHARD.get().min(lanes() - 1);
    Some(LOCKS[i as usize % TABLES][lane].0.read().unwrap_or_else(|e| e.into_inner()))
}

// ---------------------------------------------------------------------------
// The words of a call.

/// An argument as a word.
trait Word: Copy {
    fn word(self) -> u64;
    fn unword(w: u64) -> Self;
}
macro_rules! words {
    ($($t:ty),*) => { $(impl Word for $t {
        #[inline]
        fn word(self) -> u64 { self as u64 }
        #[inline]
        fn unword(w: u64) -> Self { w as $t }
    })* };
}
words!(u8, u32, i32, u64, This);
impl Word for f32 {
    #[inline]
    fn word(self) -> u64 {
        u64::from(self.to_bits())
    }
    #[inline]
    fn unword(w: u64) -> Self {
        f32::from_bits(w as u32)
    }
}

/// The methods whose arguments are all plain values: the one the title
/// calls, and the call made of it later.
macro_rules! plain {
    ($($op:ident $name:ident = $was:path, ($($a:ident: $t:ty),*);)*) => {
        #[allow(clippy::upper_case_acronyms, non_camel_case_types)]
        #[repr(u64)]
        enum Plain { $($op),* , END }
        $(extern "system" fn $name(this: This $(, $a: $t)*) {
            front(this).put(Plain::$op as u64, &[$(Word::word($a)),*]);
        })*
        /// Whether `op` was one of them; made on `list`.
        #[inline]
        fn run_plain(op: u64, list: This, w: &[u64]) -> bool {
            match op {
                $(n if n == Plain::$op as u64 => {
                    let mut words = w.iter();
                    $(let $a: $t = Word::unword(words.next().copied().unwrap_or(0));)*
                    let _ = words;
                    let _ = $was(list $(, $a)*);
                })*
                _ => return false,
            }
            true
        }
    };
}

plain! {
    TOPOLOGY topology = state::topology, (v: u32);
    STENCIL_REF stencil_ref = state::stencil_ref, (v: u32);
    DEPTH_BOUNDS depth_bounds = state::depth_bounds, (min: f32, max: f32);
    QUAD_MASK quad_mask = state::quad_mask, (mask: u64);
    COMPUTE_CONSTANT compute_constant = state::compute_constant, (slot: u32, value: u32, offset: u32);
    GRAPHICS_CONSTANT graphics_constant = state::graphics_constant, (slot: u32, value: u32, offset: u32);
    COMPUTE_VIEW compute_view = state::compute_view, (slot: u32, address: u64);
    GRAPHICS_VIEW graphics_view = state::graphics_view, (slot: u32, address: u64);
    SET_PIPELINE set_pipeline = super::set_pipeline, (pipeline: This);
    DRAW draw = state::draw, (vertices: u32, instances: u32, first: u32, first_instance: u32);
    DRAW_INDEXED draw_indexed = state::draw_indexed, (indices: u32, instances: u32, first: u32, base: i32, first_instance: u32);
    DISPATCH dispatch = state::dispatch, (x: u32, y: u32, z: u32);
    DISPATCH_X dispatch_x = super::dispatch_x, (x: u32, y: u32, z: u32, flags: u32);
    DISPATCH_MESH dispatch_mesh = state::dispatch_mesh, (x: u32, y: u32, z: u32);
    DISPATCH_MESH_X dispatch_mesh_x = state::dispatch_mesh_x, (x: u32, flags: u64, indirect: u64, payload: u64);
    COPY_BUFFER copy_buffer_region = super::copy_buffer_region, (dst: This, dst_offset: u64, src: This, src_offset: u64, len: u64);
    COPY_RESOURCE copy_resource = super::copy_resource, (dst: This, src: This);
    COPY_RESOURCE_X copy_resource_x = super::copy_resource_x, (dst: This, src: This, flags: u32);
    COPY_MEMORY copy_memory = super::copy_memory, (dst: u64, src: u64, len: u64, flags: u32);
    RESOLVE resolve = super::resolve, (dst: This, dst_sub: u32, src: This, src_sub: u32, format: u32);
    BEGIN_QUERY begin_query = super::begin_query, (heap: This, kind: u32, index: u32);
    END_QUERY end_query = super::end_query, (heap: This, kind: u32, index: u32);
    RESOLVE_QUERIES resolve_queries = super::resolve_queries, (heap: This, kind: u32, first: u32, count: u32, buffer: This, offset: u64);
    EXECUTE_INDIRECT execute_indirect = super::execute_indirect, (signature: This, max: u32, arguments: This, offset: u64, count: This, count_offset: u64);
    WRITE32 write32 = super::write32, (address: u64, value: u32, flush: u32, flags: u32);
    WRITE64 write64 = super::write64, (address: u64, value: u64, flush: u32, flags: u32);
    WAIT_VALUE wait_value = super::wait_value, (address: u64, comparison: u32, reference: u32, mask: u32, flags: u32);
    WAIT_VALUE64 wait_value64 = super::wait_value64, (address: u64, comparison: u32, reference: u64, flags: u32);
    SYNC_CACHE sync_cache = super::sync_cache, (flags: u32, control: u32, address: u64, size: u64);
    SYNC_WAIT sync_wait = super::sync_wait, (flags: u32, control: u32, address: u64, size: u64);
}

const fn after(n: u64) -> u64 {
    Plain::END as u64 + n
}
const RESET: u64 = after(0);
const CLOSE: u64 = after(1);
const UPLOAD: u64 = after(2);
const BARRIER: u64 = after(3);
const BARRIER_GROUPS: u64 = after(4);
const VIEWPORTS: u64 = after(5);
const SCISSORS: u64 = after(6);
const BLEND_FACTOR: u64 = after(7);
const HEAPS: u64 = after(8);
const COMPUTE_CONSTANTS: u64 = after(9);
const GRAPHICS_CONSTANTS: u64 = after(10);
const INDEX_BUFFER: u64 = after(11);
const VERTEX_BUFFERS: u64 = after(12);
const TARGETS: u64 = after(13);
const CLEAR_RTV: u64 = after(14);
const CLEAR_DSV: u64 = after(15);
const COPY_TEXTURE: u64 = after(16);
const TABLE: u64 = after(17);
const ROOT_VIEW: u64 = after(18);
/// Nothing to make: what waits in the sorter goes out before it ([`for_external`]).
const SORT_HERE: u64 = after(22);
// after(19) .. after(21): UAV clears and discards, recorded where the list has them (not in this line:
// its list table leaves those methods unimplemented, so they are not written down).

/// The bytes of `count` things at `items` (none if null).
fn bytes_of<'a, T>(items: *const T, count: usize) -> &'a [u8] {
    if items.is_null() || count == 0 {
        return &[];
    }
    // SAFETY: the title passes `count` items.
    unsafe { std::slice::from_raw_parts(items.cast(), count * size_of::<T>()) }
}

/// Where the things are in a stream (null for none).
fn at<T>(w: &[u64], from: usize, count: usize) -> *const T {
    if count == 0 || from >= w.len() { std::ptr::null() } else { w[from..].as_ptr().cast() }
}

/// [`at`] where an empty array is not null.
fn at_or<T>(w: &[u64], from: usize) -> *const T {
    // SAFETY: at most one past the end.
    unsafe { w.as_ptr().add(from.min(w.len())).cast() }
}

/// A render target or depth view's record: as large as `RtvRecord` (the
/// title's view slots are 128 bytes apart).
const RECORD: usize = size_of::<crate::descriptor::RtvRecord>().div_ceil(8);
fn record(handle: u64) -> [u64; RECORD] {
    let mut words = [0u64; RECORD];
    if handle != 0 {
        // SAFETY: a view slot the title passes (larger than a record).
        unsafe {
            std::ptr::copy_nonoverlapping(
                handle as *const u8,
                words.as_mut_ptr().cast(),
                size_of::<crate::descriptor::RtvRecord>(),
            )
        };
    }
    words
}

// ---------------------------------------------------------------------------
// The methods that write their calls down.

extern "system" fn list_close(this: This) -> HRESULT {
    front(this).close();
    S_OK
}
extern "system" fn list_reset(this: This, allocator: This, pipeline: This) -> HRESULT {
    if allocator.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the title passes one of our lists.
    let kind = unsafe { (*this.cast::<List>()).kind };
    // (The list of ours is reset by the thread that translates it: without this
    // line the title's own thread was raised only once it had translated a list
    // itself, for a ray tracing build as a rule.)
    super::recording_priority();
    front(this).begin(kind, pipeline);
    S_OK
}
extern "system" fn list_reset_x(this: This, allocator: This, pipeline: This, _flags: u32) -> HRESULT {
    list_reset(this, allocator, pipeline)
}

/// A block handed out by [`allocate_upload`]: ours until the list of ours
/// takes it (its stream's `UPLOAD`).
struct Upload(Vec<u8>, u64, u64);

/// As [`super::allocate_upload`]: the block is made now (the title writes
/// it at once); the list of ours keeps it and its state is told its range
/// in order.
extern "system" fn allocate_upload(this: This, size: u32, alignment: u32) -> *mut u8 {
    let (size, align) = (u64::from(size), (alignment as usize).max(16));
    let Some(len) = usize::try_from(size).ok().and_then(|s| s.checked_add(align)) else {
        return std::ptr::null_mut();
    };
    if this.is_null() || !align.is_power_of_two() {
        return std::ptr::null_mut();
    }
    let f = front(this);
    let mut block = vec![0u8; len];
    let start = block.as_mut_ptr();
    // SAFETY: the offset is below `align`, so `size` bytes fit after it.
    let place = unsafe { start.add(start.align_offset(align)) };
    if f.closed || f.recording.is_none() {
        // Not null: without the deferral a block is handed out whatever the
        // list's state, and the title reads through what it is given.
        f.unrecorded.push(block);
        return place;
    }
    // (Moving the vector keeps its heap block where it is.)
    let upload = Box::new(Upload(block, place as u64, size));
    f.put(UPLOAD, &[Box::into_raw(upload) as u64]);
    place
}

extern "system" fn barrier(this: This, count: u32, barriers: *const Barrier) -> u32 {
    if !barriers.is_null() {
        front(this).put_with(BARRIER, &[u64::from(count)], &[bytes_of(barriers, count as usize)]);
    }
    0
}

/// `D3D12_BARRIER_GROUP` as the title builds it (`crate::barriers`): its
/// records' size by kind (global, texture, buffer).
#[repr(C)]
#[derive(Clone, Copy)]
struct Group {
    kind: u32,
    count: u32,
    records: *const u8,
}
const _: () = assert!(size_of::<Group>() == 16);
impl Group {
    /// Its kind and count as the stream has them.
    fn head(&self) -> u64 {
        u64::from(self.kind) | u64::from(self.count) << 32
    }

    /// Its records (none of a kind unknown).
    fn bytes(&self) -> &[u8] {
        bytes_of(self.records, group_record_size(self.kind).unwrap_or(0) * self.count as usize)
    }
}
fn group_record_size(kind: u32) -> Option<usize> {
    match kind {
        0 => Some(16),
        1 => Some(64),
        2 => Some(40),
        _ => None,
    }
}
/// The most groups and records a call has (as `crate::barriers` reads them).
const MOST_GROUPS: u32 = 256;
const MOST_RECORDS: u32 = 1024;

/// The groups and their records copied: `(count, carried)`, then per group
/// its kind and count, then the records. Not carried (a group of a kind
/// unknown, too many): null groups, which `crate::barriers` takes as a full
/// barrier.
extern "system" fn barrier_groups(this: This, count: u32, groups: *const u8) {
    let carried = !groups.is_null() && count > 0 && count <= MOST_GROUPS && {
        // SAFETY: the title passes `count` groups.
        let gs = unsafe { std::slice::from_raw_parts(groups.cast::<Group>(), count as usize) };
        gs.iter().all(|g| {
            group_record_size(g.kind).is_some() && (g.count == 0 || (!g.records.is_null() && g.count <= MOST_RECORDS))
        })
    };
    if !carried {
        front(this).put(BARRIER_GROUPS, &[u64::from(count), 0]);
        return;
    }
    // SAFETY: as above.
    let gs = unsafe { std::slice::from_raw_parts(groups.cast::<Group>(), count as usize) };
    if stream_reuse() {
        front(this).put_groups(gs);
        return;
    }
    let mut heads: Vec<u64> = Vec::with_capacity(gs.len());
    let mut blobs: Vec<&[u8]> = Vec::with_capacity(gs.len());
    for g in gs {
        heads.push(u64::from(g.kind) | u64::from(g.count) << 32);
        let size = group_record_size(g.kind).unwrap_or(0);
        blobs.push(bytes_of(g.records, size * g.count as usize));
    }
    let mut args = vec![u64::from(count), 1];
    args.extend_from_slice(&heads);
    front(this).put_with(BARRIER_GROUPS, &args, &blobs);
}

extern "system" fn viewports(this: This, count: u32, items: *const D3D12_VIEWPORT) {
    let count = if items.is_null() { 0 } else { count };
    front(this).put_with(VIEWPORTS, &[u64::from(count)], &[bytes_of(items, count as usize)]);
}
extern "system" fn scissors(this: This, count: u32, items: *const RECT) {
    let count = if items.is_null() { 0 } else { count };
    front(this).put_with(SCISSORS, &[u64::from(count)], &[bytes_of(items, count as usize)]);
}
extern "system" fn blend_factor(this: This, factor: *const [f32; 4]) {
    let given = !factor.is_null();
    front(this).put_with(BLEND_FACTOR, &[u64::from(given)], &[bytes_of(factor, usize::from(given))]);
}
extern "system" fn heaps(this: This, count: u32, items: *const This) {
    let count = if items.is_null() { 0 } else { count };
    front(this).put_with(HEAPS, &[u64::from(count)], &[bytes_of(items, count as usize)]);
}
fn constants(this: This, op: u64, slot: u32, count: u32, values: *const u32, offset: u32) {
    let count = if values.is_null() { 0 } else { count };
    front(this).put_with(
        op,
        &[u64::from(slot) | u64::from(offset) << 32, u64::from(count)],
        &[bytes_of(values, count as usize)],
    );
}
extern "system" fn compute_constants(this: This, slot: u32, count: u32, values: *const u32, offset: u32) {
    constants(this, COMPUTE_CONSTANTS, slot, count, values, offset);
}
extern "system" fn graphics_constants(this: This, slot: u32, count: u32, values: *const u32, offset: u32) {
    constants(this, GRAPHICS_CONSTANTS, slot, count, values, offset);
}

/// A table bound: with the layout of the fill this thread made just before
/// (`crate::tablefill::noted`, taken now: it is this thread's).
fn bind_table(this: This, compute: bool, slot: u32, handle: u64) {
    let noted = crate::tablefill::noted(handle);
    front(this).put(
        TABLE,
        &[u64::from(compute) | u64::from(noted.is_some()) << 1 | u64::from(slot) << 32, handle, noted.unwrap_or(0)],
    );
}
extern "system" fn compute_table(this: This, slot: u32, handle: u64) {
    bind_table(this, true, slot, handle);
}
extern "system" fn graphics_table(this: This, slot: u32, handle: u64) {
    bind_table(this, false, slot, handle);
}

/// A root shader resource or unordered access view: with the size the
/// engine's setter stored on this thread (`crate::rootsize`, taken now).
fn root_view(this: This, compute: bool, uav: bool, slot: u32, address: u64) {
    let size = state::root_size(compute, uav, slot, address);
    front(this).put(ROOT_VIEW, &[u64::from(compute) | u64::from(slot) << 32, address, size]);
}
extern "system" fn compute_srv(this: This, slot: u32, address: u64) {
    root_view(this, true, false, slot, address);
}
extern "system" fn graphics_srv(this: This, slot: u32, address: u64) {
    root_view(this, false, false, slot, address);
}
extern "system" fn compute_uav(this: This, slot: u32, address: u64) {
    root_view(this, true, true, slot, address);
}
extern "system" fn graphics_uav(this: This, slot: u32, address: u64) {
    root_view(this, false, true, slot, address);
}

extern "system" fn index_buffer(this: This, view: *const IndexView) {
    let given = !view.is_null();
    front(this).put_with(INDEX_BUFFER, &[u64::from(given)], &[bytes_of(view, usize::from(given))]);
}
extern "system" fn vertex_buffers(this: This, start: u32, count: u32, views: *const VertexView) {
    let given = !views.is_null();
    front(this).put_with(
        VERTEX_BUFFERS,
        &[u64::from(start) | u64::from(count) << 32, u64::from(given)],
        &[bytes_of(views, if given { count as usize } else { 0 })],
    );
}
extern "system" fn targets(this: This, count: u32, handles: *const u64, one_range: i32, depth: *const u64) {
    let count = if handles.is_null() { 0 } else { (count as usize).min(8) };
    // SAFETY: the title passes a handle or null.
    let depth = unsafe { depth.as_ref() }.copied().unwrap_or(0);
    let mut records = [0u64; RECORD * 9];
    let mut present = 0u64;
    for i in 0..count {
        // SAFETY: the title passes `count` handles, or the first of a range
        // of views 128 bytes apart.
        let handle = unsafe { if one_range != 0 { *handles + 128 * i as u64 } else { *handles.add(i) } };
        present |= u64::from(handle != 0) << i;
        records[i * RECORD..(i + 1) * RECORD].copy_from_slice(&record(handle));
    }
    records[count * RECORD..(count + 1) * RECORD].copy_from_slice(&record(depth));
    let records = &records[..(count + 1) * RECORD];
    front(this).put_with(
        TARGETS,
        &[count as u64, present, u64::from(depth != 0)],
        &[bytes_of(records.as_ptr(), records.len())],
    );
}
extern "system" fn clear_rtv(this: This, handle: u64, color: *const [f32; 4], count: u32, rects: *const Rect) {
    if handle == 0 || color.is_null() {
        return;
    }
    let count = if rects.is_null() { 0 } else { count };
    let view = record(handle);
    front(this).put_with(
        CLEAR_RTV,
        &[u64::from(count)],
        &[bytes_of(view.as_ptr(), RECORD), bytes_of(color, 1), bytes_of(rects, count as usize)],
    );
}
extern "system" fn clear_dsv(
    this: This,
    handle: u64,
    flags: u32,
    depth: f32,
    stencil: u8,
    count: u32,
    rects: *const Rect,
) {
    if handle == 0 {
        return;
    }
    let count = if rects.is_null() { 0 } else { count };
    let view = record(handle);
    front(this).put_with(
        CLEAR_DSV,
        &[u64::from(count), u64::from(flags) | u64::from(stencil) << 32, Word::word(depth)],
        &[bytes_of(view.as_ptr(), RECORD), bytes_of(rects, count as usize)],
    );
}
extern "system" fn copy_texture_region(
    this: This,
    dst: *const CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: *const CopyLocation,
    source_box: *const [u32; 6],
) {
    if dst.is_null() || src.is_null() {
        return;
    }
    let boxed = !source_box.is_null();
    front(this).put_with(
        COPY_TEXTURE,
        &[u64::from(x) | u64::from(y) << 32, u64::from(z) | u64::from(boxed) << 32],
        &[bytes_of(dst, 1), bytes_of(src, 1), bytes_of(source_box, usize::from(boxed))],
    );
}
#[allow(clippy::too_many_arguments)] // the method's own arguments
extern "system" fn copy_texture_region_x(
    this: This,
    dst: *const CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: *const CopyLocation,
    source_box: *const [u32; 6],
    _flags: u32,
) {
    copy_texture_region(this, dst, x, y, z, src, source_box);
}

// ---------------------------------------------------------------------------
// The calls made of the words.

/// Makes the calls of a stream on `list`: how many, and whether the last
/// one closed it. A recording let go of passes its calls over (all but
/// its reset and close, and the upload blocks it took).
fn translate(list: This, stream: &[u64], abandoned: &AtomicBool) -> (u64, bool) {
    let (mut i, mut calls, mut closed) = (0, 0, false);
    let mut skip = abandoned.load(Acquire);
    while i < stream.len() {
        let (op, len) = (stream[i] & 0xffff, (stream[i] >> 16) as usize);
        let w = &stream[i + 1..(i + 1 + len).min(stream.len())];
        i += 1 + len;
        calls += 1;
        if calls % 64 == 0 {
            skip = abandoned.load(Acquire);
        }
        if op == UPLOAD {
            // SAFETY: made by `allocate_upload`, named once.
            let Upload(block, place, size) = *unsafe { Box::from_raw(w[0] as *mut Upload) };
            // SAFETY: a list of ours, which this thread translates.
            let back = unsafe { &mut *list.cast_mut().cast::<List>() };
            back.uploads.lock().unwrap_or_else(|e| e.into_inner()).push(block);
            if back.host.is_some() && !skip {
                back.state.lock().unwrap_or_else(|e| e.into_inner()).upload_block(place, size);
            }
            continue;
        }
        if skip && op != CLOSE && op != RESET {
            continue;
        }
        if run_plain(op, list, w) {
            continue;
        }
        let n = w.first().map_or(0, |&n| n as usize);
        match op {
            RESET => {
                // (Only whether there is an allocator is looked at.)
                let allocator: This = std::ptr::NonNull::<u64>::dangling().as_ptr().cast_const().cast();
                super::reset(list, allocator, w[0] as This);
            }
            CLOSE => {
                super::close(list);
                closed = true;
            }
            BARRIER => {
                super::barrier(list, n as u32, at_or(w, 1));
            }
            BARRIER_GROUPS => {
                let carried = w.get(1) == Some(&1);
                if !carried {
                    super::barrier_groups(list, n as u32, std::ptr::null());
                    continue;
                }
                let mut groups: Vec<Group> = Vec::with_capacity(n);
                let mut from = 2 + n;
                for k in 0..n {
                    let head = w[2 + k];
                    let (kind, count) = (head as u32, (head >> 32) as u32);
                    let bytes = group_record_size(kind).unwrap_or(0) * count as usize;
                    groups.push(Group { kind, count, records: at(w, from, bytes) });
                    from += bytes.div_ceil(8);
                }
                super::barrier_groups(list, n as u32, groups.as_ptr().cast());
            }
            VIEWPORTS => state::viewports(list, n as u32, at(w, 1, n)),
            SCISSORS => state::scissors(list, n as u32, at(w, 1, n)),
            BLEND_FACTOR => state::blend_factor(list, at(w, 1, n)),
            HEAPS => state::heaps(list, n as u32, at(w, 1, n)),
            COMPUTE_CONSTANTS => {
                state::compute_constants(list, w[0] as u32, w[1] as u32, at(w, 2, w[1] as usize), (w[0] >> 32) as u32)
            }
            GRAPHICS_CONSTANTS => {
                state::graphics_constants(list, w[0] as u32, w[1] as u32, at(w, 2, w[1] as usize), (w[0] >> 32) as u32)
            }
            TABLE => {
                let (compute, noted, slot) = (w[0] & 1 != 0, w[0] & 2 != 0, (w[0] >> 32) as u32);
                let (handle, layout) = (w[1], noted.then_some(w[2]));
                with_state(list, |_, s| s.set_table_noted(compute, slot, handle, layout));
            }
            ROOT_VIEW => {
                let (compute, slot) = (w[0] & 1 != 0, (w[0] >> 32) as u32);
                let (address, size) = (w[1], w[2]);
                with_state(list, |_, s| s.set_view(compute, slot, address, size));
            }
            INDEX_BUFFER => state::index_buffer(list, at(w, 1, n)),
            VERTEX_BUFFERS => {
                let views = if w[1] != 0 { at_or(w, 2) } else { std::ptr::null() };
                state::vertex_buffers(list, w[0] as u32, (w[0] >> 32) as u32, views);
            }
            TARGETS => {
                let mut handles = [0u64; 8];
                let place = |k: usize| w[3 + k * RECORD..].as_ptr() as u64;
                for (k, h) in handles.iter_mut().enumerate().take(n) {
                    if w[1] >> k & 1 != 0 {
                        *h = place(k);
                    }
                }
                let depth = if w[2] != 0 { place(n) } else { 0 };
                state::targets(list, n as u32, handles.as_ptr(), 0, &depth);
            }
            CLEAR_RTV => {
                super::clear_rtv(list, w[1..].as_ptr() as u64, at_or(w, 1 + RECORD), n as u32, at(w, 1 + RECORD + 2, n));
            }
            CLEAR_DSV => {
                super::clear_dsv(
                    list,
                    w[3..].as_ptr() as u64,
                    w[1] as u32,
                    Word::unword(w[2]),
                    (w[1] >> 32) as u8,
                    n as u32,
                    at(w, 3 + RECORD, n),
                );
            }
            COPY_TEXTURE => {
                let step = size_of::<CopyLocation>().div_ceil(8);
                let boxed = (w[1] >> 32) as usize;
                super::copy_texture_region(
                    list,
                    at_or(w, 2),
                    w[0] as u32,
                    (w[0] >> 32) as u32,
                    w[1] as u32,
                    at_or(w, 2 + step),
                    at(w, 2 + 2 * step, boxed),
                );
            }
            _ => {}
        }
    }
    (calls, closed)
}

/// The table of a list whose calls are written down: that of the others
/// with the methods that record replaced (slots as in [`super::METHODS`]).
pub(super) const fn table(newer: bool) -> [*const (); 160] {
    let mut f = super::list_table(newer);
    let mut i = 0;
    while i < MINE.len() {
        let (slot, method) = MINE[i];
        f[if newer { newer_slot(slot) } else { slot }] = method;
        i += 1;
    }
    if newer {
        f[142] = quad_mask as *const ();
        f[146] = barrier_groups as *const ();
        f[148] = allocate_upload as *const ();
    }
    f
}

const MINE: [(usize, *const ()); 56] = [
    (9, list_close as *const ()),
    (10, list_reset as *const ()),
    (12, draw as *const ()),
    (13, draw_indexed as *const ()),
    (14, dispatch as *const ()),
    (15, copy_buffer_region as *const ()),
    (16, copy_texture_region as *const ()),
    (17, copy_resource as *const ()),
    (19, resolve as *const ()),
    (20, topology as *const ()),
    (21, viewports as *const ()),
    (22, scissors as *const ()),
    (23, blend_factor as *const ()),
    (24, stencil_ref as *const ()),
    (25, set_pipeline as *const ()),
    (26, barrier as *const ()),
    (28, begin_query as *const ()),
    (29, end_query as *const ()),
    (30, resolve_queries as *const ()),
    (32, heaps as *const ()),
    (35, compute_table as *const ()),
    (36, graphics_table as *const ()),
    (37, compute_constant as *const ()),
    (38, graphics_constant as *const ()),
    (39, compute_constants as *const ()),
    (40, graphics_constants as *const ()),
    (41, compute_view as *const ()),
    (42, graphics_view as *const ()),
    (43, compute_srv as *const ()),
    (44, graphics_srv as *const ()),
    (45, compute_uav as *const ()),
    (46, graphics_uav as *const ()),
    (47, index_buffer as *const ()),
    (48, vertex_buffers as *const ()),
    (50, targets as *const ()),
    (51, clear_dsv as *const ()),
    (52, clear_rtv as *const ()),
    (59, execute_indirect as *const ()),
    (60, copy_memory as *const ()),
    (68, depth_bounds as *const ()),
    (69, write32 as *const ()),
    (70, write64 as *const ()),
    (71, wait_value as *const ()),
    (72, wait_value64 as *const ()),
    (78, dispatch_x as *const ()),
    (83, copy_texture_region_x as *const ()),
    (84, copy_resource_x as *const ()),
    (98, dispatch_mesh_x as *const ()),
    (127, dispatch_mesh as *const ()),
    (129, sync_cache as *const ()),
    (130, sync_wait as *const ()),
    (137, list_reset_x as *const ()),
    // (Kept as they are, written here so the table says so: they do not
    // touch the list.)
    (33, super::ignored_state as *const ()),
    (34, super::ignored_state as *const ()),
    (73, super::ignored_state as *const ()),
    (124, super::ignored_state as *const ()),
];

#[cfg(test)]
mod pool_tests {
    use super::*;

    #[test]
    fn the_pool_keeps_at_most_its_bytes() {
        let mut pool = Pool::new();
        // 1,024 streams grown to the most a stream may be kept at: 48 MiB
        // without the ceiling.
        for _ in 0..1024 {
            pool.keep(Vec::with_capacity(16 * CHUNK));
        }
        assert!(pool.bytes <= POOL_BYTES, "{} bytes kept", pool.bytes);
        assert_eq!(pool.bytes, pool.streams.iter().map(|s| s.capacity() * 8).sum::<usize>());
        // Bigger than a stream is kept at: freed.
        let before = pool.streams.len();
        let mut pool2 = Pool::new();
        pool2.keep(Vec::with_capacity(16 * CHUNK + 1));
        assert!(pool2.streams.is_empty() && pool2.bytes == 0);
        // Taking gives the bytes back, and room for another.
        let s = pool.take().expect("a stream kept");
        assert!(s.is_empty());
        assert_eq!(pool.streams.len(), before - 1);
        assert_eq!(pool.bytes, pool.streams.iter().map(|s| s.capacity() * 8).sum::<usize>());
        pool.keep(s);
        assert_eq!(pool.streams.len(), before);
        assert!(pool.bytes <= POOL_BYTES);
    }

    #[test]
    fn streams_of_the_usual_size_are_kept_as_before() {
        let mut pool = Pool::new();
        for _ in 0..2000 {
            pool.keep(Vec::with_capacity(chunk() + 256));
        }
        // The count, not the bytes, is what stops them (5 MiB < 8 MiB).
        assert_eq!(pool.streams.len(), 1024);
        assert!(pool.bytes <= POOL_BYTES);
        while pool.take().is_some() {}
        assert_eq!(pool.bytes, 0);
    }
}

#[cfg(test)]
mod stream_reuse_tests {
    use super::*;

    /// A front being written, with a stream long enough for the tests'
    /// barriers (nothing is handed over, so no list of ours is made).
    fn front() -> Front {
        let mut front = Front::default();
        front.recording = Some(Arc::new(Recording::new(0)));
        front
    }

    /// The words of barrier groups written straight into the stream are those
    /// the way through small vectors gives: every kind, groups of no records
    /// (a null place among them), several groups, records of odd length.
    #[test]
    fn groups_written_straight_are_the_same_words() {
        let records: Vec<u64> = (1..200u64).map(|i| i.wrapping_mul(0x9E37_79B9_7F4A_7C15)).collect();
        let place = |at: usize| records[at..].as_ptr().cast::<u8>();
        let group = |kind, count, records| Group { kind, count, records };
        let cases: [Vec<Group>; 5] = [
            vec![group(0, 1, place(0))],
            vec![group(1, 3, place(5))],
            vec![group(2, 5, place(40))],
            vec![group(1, 0, std::ptr::null()), group(2, 1, place(90)), group(0, 3, place(100))],
            vec![group(2, 1, place(1)), group(1, 2, place(20)), group(1, 1, place(60)), group(2, 0, place(0))],
        ];
        for gs in cases {
            let (mut straight, mut before) = (front(), front());
            straight.put_groups(&gs);
            let heads: Vec<u64> = gs.iter().map(Group::head).collect();
            let blobs: Vec<&[u8]> = gs.iter().map(Group::bytes).collect();
            let mut args = vec![gs.len() as u64, 1];
            args.extend_from_slice(&heads);
            before.put_with(BARRIER_GROUPS, &args, &blobs);
            assert_eq!(straight.words, before.words);
            assert!(!straight.words.is_empty());
        }
    }

    /// The stream given back last is the next one taken; one without memory
    /// is not kept.
    #[test]
    fn the_stream_given_back_last_is_taken_first() {
        let mut pool = Pool::new();
        let streams: Vec<Vec<u64>> = (0..5).map(|_| Vec::with_capacity(chunk() + 256)).collect();
        let places: Vec<*const u64> = streams.iter().map(|s| s.as_ptr()).collect();
        for s in streams {
            pool.keep(s);
        }
        for &place in places.iter().rev() {
            assert_eq!(pool.take().map(|s| s.as_ptr()), Some(place));
        }
        let before = held(&WORDS).streams.iter().filter(|s| s.capacity() == 0).count();
        give_back_one(Vec::new());
        assert_eq!(held(&WORDS).streams.iter().filter(|s| s.capacity() == 0).count(), before);
        assert_eq!(before, 0);
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;

    /// Methods of the list table that a list written down may keep as they
    /// are: they do not touch the list's host side, or only for PIX (a
    /// front list has no host list, so its markers are logged only).
    fn kept_as_is() -> [*const (); 11] {
        [
            super::super::list_query as *const (),
            super::super::list_release as *const (),
            object::parent_device as *const (),
            super::super::list_type as *const (),
            super::super::ignored_state as *const (),
            super::super::driver_hint as *const (),
            super::super::set_marker as *const (),
            super::super::begin_event as *const (),
            super::super::end_event as *const (),
            super::super::insert_gpu_marker as *const (),
            super::super::insert_timing_marker as *const (),
        ]
    }

    /// Every method the list table implements is written down by a list
    /// whose calls are written down, or is one of [`kept_as_is`]: a method
    /// added to the table later and not written down would reach the front
    /// list, which has no host list, and its call would be lost.
    #[test]
    fn every_implemented_list_method_is_written_down_or_kept_on_purpose() {
        let missing = object::d3d12_object(object::missing_table::<LIST, 160>());
        let kept = kept_as_is();
        for newer in [false, true] {
            let plain = super::super::list_table(newer);
            let thin = table(newer);
            for slot in 0..160 {
                if plain[slot] == missing[slot] {
                    assert_eq!(thin[slot], missing[slot], "slot {slot} (newer {newer}) is new in the thin table only");
                    continue;
                }
                if kept.contains(&plain[slot]) {
                    continue;
                }
                assert_ne!(
                    thin[slot], plain[slot],
                    "slot {slot} (newer {newer}): implemented by the list table but not written down (thin::MINE)"
                );
            }
        }
    }
}

#[cfg(test)]
mod table_lock_tests {
    use super::*;

    /// No lock of table `i` is held for writing.
    fn free(i: usize) -> bool {
        LOCKS[i][..lanes()].iter().all(|s| s.0.try_read().is_ok())
    }

    #[test]
    fn a_rewrite_keeps_draws_from_the_tables_it_writes_and_no_others() {
        // Outside a rewrite nothing is taken.
        table_writing(6);
        assert!(free(6));
        let rewrite = Rewriting::begin();
        assert!(free(6) && free(9));
        table_writing(6);
        table_writing(6);
        assert!(!free(6) && free(9));
        // A second table of the same rewrite (a block's setter binding another).
        table_writing(9);
        assert!(!free(6) && !free(9));
        drop(rewrite);
        assert!(free(6) && free(9) && !rewriting());
    }
}

#[cfg(test)]
mod table_memory_tests {
    use super::*;
    use crate::hottables::tests::{owner_of, placed};

    /// A front being written, and its recording, whose list of ours has no
    /// host side: its stream is translated with no card.
    fn recorded() -> (Front, Arc<Recording>) {
        let recording = Arc::new(Recording::new(0));
        held(&recording.inner).back = Box::into_raw(upload_tests::closed_list()) as usize;
        let mut front = Front::default();
        front.recording = Some(recording.clone());
        (front, recording)
    }

    /// A list's tables are its own from the title's fill until its recording
    /// is translated to its end, and no longer.
    #[test]
    fn a_lists_tables_stand_until_it_is_translated() {
        placed();
        let (mut front, recording) = recorded();
        let tables: Vec<u64> = (0..3).map(|_| front.table(200).unwrap()).collect();
        let its = || tables.iter().filter(|&&table| owner_of(table) == recording.serial).count();
        assert_eq!((front.pieces.count(), its()), (3, 3));
        // Handed over with the words that bind them. (As if a thread of ours
        // were on it already: it is left to this one.)
        held(&recording.inner).scheduled = true;
        front.close();
        let kept = || held(&recording.inner).hot.count();
        assert_eq!((front.pieces.count(), kept(), its()), (0, 3, 3));
        assert!(!recording.done());
        recording.run_guarded();
        assert!(recording.done());
        assert_eq!((kept(), its()), (0, 0));
        assert_eq!(front.table(1), None, "a closed list binds no more");
    }

    /// A list let go of unfinished gives every piece back: at once those it
    /// did not hand over, and the others once nobody has its recording.
    #[test]
    fn a_list_let_go_of_keeps_no_piece() {
        placed();
        let (mut front, recording) = recorded();
        let serial = recording.serial;
        let handed = front.table(10).unwrap();
        held(&recording.inner).hot.join(&mut front.pieces);
        let left = front.table(256).unwrap();
        assert_eq!([owner_of(handed), owner_of(left)], [serial; 2]);
        front.leave();
        assert_eq!(owner_of(handed), serial);
        assert_ne!(owner_of(left), serial);
        assert_eq!(front.table(1), None, "nothing is recorded");
        drop(recording);
        assert_ne!(owner_of(handed), serial);
    }

    /// A table that fits no piece is left to the title; the next one that
    /// does goes on behind the one before.
    #[test]
    fn a_table_too_big_for_a_piece_is_left_to_the_title() {
        placed();
        let (mut front, _recording) = recorded();
        let first = front.table(4).unwrap();
        assert_eq!([front.table(0), front.table(257)], [None, None]);
        assert_eq!(front.table(4), Some(first + 4 * 32));
        assert_eq!(front.pieces.count(), 1);
    }
}

#[cfg(test)]
mod upload_tests {
    use super::super::*;

    pub(super) fn closed_list() -> Box<List> {
        let mut list = Box::new(List {
            object: Object::new(&NEWER_LIST_FUNCTIONS),
            kind: 0,
            put: [0; 5],
            reserved: [0; 64],
            graphics_root_headers: [0; 128],
            compute_root_headers: [0; 128],
            pipeline_shadow: [0; 8],
            newer: [0; 256],
            uploads: Default::default(),
            host: None,
            state: Default::default(),
            earlier: Vec::new(),
            gate: Vec::new(),
            taken: std::sync::atomic::AtomicBool::new(false),
            worked: std::sync::atomic::AtomicBool::new(false),
            syncs: std::sync::atomic::AtomicU32::new(0),
            open_events: std::sync::Mutex::new(OpenEvents::default()),
            thin: thin::Front::default(),
        });
        list.thin.closed = true;
        list
    }

    /// A list closed (or never recorded) still gets a block, aligned and
    /// kept until its next reset, as without the deferral: the title reads
    /// through the pointer it is given.
    #[test]
    fn a_closed_list_still_gets_an_upload_block() {
        let list = closed_list();
        let this: This = (&*list as *const List).cast();
        let place = super::allocate_upload(this, 100, 256);
        assert!(!place.is_null());
        assert_eq!(place as usize % 256, 0);
        // SAFETY: 100 bytes were handed out.
        unsafe { std::ptr::write_bytes(place, 0xab, 100) };
        assert_eq!(list.thin.unrecorded.len(), 1);
        assert!(list.thin.words.is_empty(), "nothing is written down on a closed list");
    }
}
