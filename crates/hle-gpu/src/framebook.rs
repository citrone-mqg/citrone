//! The frame book (`HLE_FRAME_BOOK=1`, off by default): a line for every
//! present with what was done since the one before, so that a slow frame can
//! be laid beside what came with it. `1` writes beside the frame time file
//! (`HLE_FRAMETIMES`, "frametimes" in its name made "frame-book"), anything
//! else is the file to write. Tab separated, names in the first line; flushed
//! every second, as the frame times are.
//!
//! Sums are of what ended between two presents, on any thread: what the
//! title's threads or ours do for the frame after is in the line of the one
//! they did it in. Off, each place that counts costs one load.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// What is summed between two presents, a column each ([`NAMES`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Sum {
    /// The title's threads asleep until a fence passed: microseconds, waits.
    FenceUs,
    Fences,
    /// Geometry pieces made on the CPU for the copy queue: pieces, bytes, microseconds.
    GeoCopies,
    GeoBytes,
    GeoUs,
    /// The stage that sends them ahead of a submission, nanoseconds (with
    /// `HLE_OPT_COPY_BATCH` they go in the stage of all buffer copies: `BufSendNs`).
    GeoSendNs,
    /// The title's texture events, their copies, bytes detiled, the stage's nanoseconds.
    TexEvents,
    TexCopies,
    TexBytes,
    TexSendNs,
    /// Mip handles: textures grown and shrunk, levels copied from the texture
    /// shown, taken from those kept, not found anywhere, reads, their bytes, kept ones dropped.
    MipsGrown,
    MipsShrunk,
    MipsShown,
    MipsKept,
    MipsNew,
    MipsReads,
    MipsReadBytes,
    MipsDropped,
    /// All other buffer copies on the copy queue.
    BufCopies,
    BufBytes,
    /// The stages that take, order and send them, nanoseconds.
    BufSendNs,
    /// DirectStorage requests run, and their bytes.
    Reads,
    ReadBytes,
    /// Bottom ray structures built, updated; top ones built.
    RayBuilds,
    RayUpdates,
    RayTops,
    /// Host pipelines made (refused and put off ones not), and the microseconds of the threads that asked for them.
    Pipelines,
    PipelineUs,
    /// `Host::submit` from its lock to its end, all its stages: nanoseconds, submissions.
    SubmitNs,
    Submits,
    /// Threads of ours translating lists: microseconds, thread cycles, chunks.
    ListsUs,
    ListsCycles,
    ListsChunks,
    /// The title's threads translating by themselves (state without bit 1): the same.
    OwnUs,
    OwnCycles,
    OwnChunks,
    /// The title waiting for a list's translation: microseconds (without what it translated itself
    /// meanwhile, which is in `OwnUs`), waits, and lists it did itself.
    ListWaitUs,
    ListWaits,
    ListOwn,
    /// Waits for submissions to land: at our limit of lists in the air, and all others.
    LimitUs,
    LandUs,
    /// `ExecuteCommandLists` calls to the graphics queue; the layer's short
    /// sends that went in the call behind them, and by themselves.
    Calls,
    AheadIn,
    AheadAlone,
    /// Anti-Lag 2's delay at the start of a tick (`crate::antilag`), microseconds.
    LagUs,
    /// Of `MipsKept`: those a store of the default ceiling would have let go before, and their bytes.
    MipsFar,
    MipsFarBytes,
    /// Uploads into title texture objects (`Host::object_send`): copies, bytes.
    ObjCopies,
    ObjBytes,
    /// The title's three waits between its update thread and its render thread (`hle_system`
    /// `waits`, `HLE_FRAME_WAITS=1`), microseconds: the update thread's for the drawing to be done;
    /// the render thread's for the go, and for the frame to be closed; and how many of the three.
    MainWaitDrawUs,
    DrawWaitGoUs,
    DrawWaitFrameUs,
    FrameWaits,
    /// DirectStorage status entries written; the reads and bytes behind them; the microseconds from
    /// the title's Submit to each, summed, and the longest; the most bytes behind one.
    DiskSignals,
    DiskReads,
    DiskBytes,
    DiskUs,
    DiskMostUs,
    DiskMostBytes,
    /// The submitting thread waiting for lists another thread translates, microseconds (what it
    /// translated itself left out), and the list it waited longest for: microseconds, its chunks,
    /// those not translated when the wait began, how long it had been translated by then, and how
    /// long it had stood in the queue before a thread took it.
    SendWaitUs,
    WorstUs,
    WorstChunks,
    WorstLeft,
    WorstBegunUs,
    WorstQueuedUs,
    /// From the end of a submission on the card to where the relay tells the title of it,
    /// microseconds, and how many (graphics queue; with `HLE_CARD_TIMES`).
    RelayLateUs,
    RelayLands,
    /// The heap pass (`crate::draw` `heap_buffers`), once a frame: microseconds, slots looked at.
    PassUs,
    PassSlots,
    /// Whole objects (`crate::shadow::straight_cut`): written by the submitting thread itself, the
    /// microseconds its cuts took (writing them and waiting for those being written), and those a
    /// submission told of as it began (`HLE_OBJECTS_EARLY`).
    ObjectsOwn,
    ObjectsUs,
    ObjectsEarly,
    /// The longest piece of a list translated, and the longest `Host::submit`: microseconds.
    ChunkMostUs,
    SubmitMostUs,
    /// DirectStorage decoding and writing into place, microseconds over the threads that do it.
    DiskWriteUs,
    /// Game saves asked for, and the microseconds from the title's call to the disk of those that ended.
    Saves,
    SaveUs,
    /// A present waiting for a memory value a queue stands at (`HLE_PRESENT_GATE_WAIT_MS`),
    /// microseconds; and those it ran a queue on without.
    GateUs,
    GateUnmet,
}

const SUMS: usize = 79;

const NAMES: [&str; SUMS] = [
    "fence_us", "fences", "geo_copies", "geo_bytes", "geo_us", "geo_send_ns", "tex_events", "tex_copies", "tex_bytes",
    "tex_send_ns", "mips_grown", "mips_shrunk", "mips_shown", "mips_kept", "mips_new", "mips_reads", "mips_read_bytes",
    "mips_dropped", "buf_copies", "buf_bytes", "buf_send_ns", "reads", "read_bytes", "ray_builds", "ray_updates", "ray_tops",
    "pipelines", "pipeline_us", "submit_ns", "submits", "lists_us", "lists_cycles", "lists_chunks", "own_us",
    "own_cycles", "own_chunks", "list_wait_us", "list_waits", "list_own", "limit_us", "land_us", "calls", "ahead_in",
    "ahead_alone", "lag_us", "mips_far", "mips_far_bytes", "obj_copies", "obj_bytes",
    "main_wait_draw_us", "draw_wait_go_us", "draw_wait_frame_us", "frame_waits", "disk_signals", "disk_reads",
    "disk_bytes", "disk_us", "disk_most_us", "disk_most_bytes", "send_wait_us", "worst_us", "worst_chunks", "worst_left",
    "worst_begun_us", "worst_queued_us", "relay_late_us", "relay_lands", "pass_us", "pass_slots", "objects_own",
    "objects_us", "objects_early", "chunk_most_us", "submit_most_us", "disk_write_us", "saves", "save_us", "gate_us",
    "gate_unmet",
];
const _: () = assert!(Sum::GateUnmet as usize + 1 == SUMS);

/// The columns before the sums.
const FIRST: &str = "row\tunix_ms\tus\tstate\tstate_ms\tdraws\tviews\tcard_idle_us\tplace";

/// What tells where the player is ([`place_from`]).
static PLACE: OnceLock<fn() -> Option<u8>> = OnceLock::new();

/// What tells where the player is, asked at every present while the book is kept: 0 a menu,
/// the map or no player, 1 on foot, 2 at the wheel, 3 flying, 4 a passenger; none (-1) where
/// it is not known. (`hle_system::vehicle::place`, set by the program: this crate is below it.)
pub fn place_from(told: fn() -> Option<u8>) {
    let _ = PLACE.set(told);
}

static VALUES: [AtomicU64; SUMS] = [const { AtomicU64::new(0) }; SUMS];

/// 0 not read yet, 1 off, 2 on.
static STATE: AtomicU8 = AtomicU8::new(0);

struct Book {
    out: std::io::BufWriter<std::fs::File>,
    flushed: Instant,
    line: String,
    /// Totals kept elsewhere, as of the line before: draws, views moved, the card idle.
    last: [u64; 3],
}

static OUT: Mutex<Option<Book>> = Mutex::new(None);

/// The list waited longest for since the last present: the five columns from [`Sum::WorstUs`] on.
static WORST: Mutex<[u64; 5]> = Mutex::new([0; 5]);

/// The card's times by the book's rows ([`card`]), beside the book: "card-book" for "frame-book".
static CARD: Mutex<Option<std::io::BufWriter<std::fs::File>>> = Mutex::new(None);

/// The card book's file for the book's.
fn card_file(book: &Path) -> Option<PathBuf> {
    let name = book.file_name()?.to_str()?;
    Some(book.with_file_name(if name.contains("frame-book") {
        name.replace("frame-book", "card-book")
    } else {
        format!("card-book-{name}")
    }))
}

/// The file for a value of `HLE_FRAME_BOOK`, given the frame time file.
fn file_of(value: Option<&str>, frametimes: Option<&Path>) -> Option<PathBuf> {
    let value = value?.trim();
    match value.to_ascii_lowercase().as_str() {
        "" | "0" | "off" | "false" | "no" => None,
        "1" | "on" | "true" | "yes" => {
            let beside = frametimes?;
            let name = beside.file_name()?.to_str()?;
            let name = if name.contains("frametimes") {
                name.replace("frametimes", "frame-book")
            } else {
                format!("frame-book-{name}")
            };
            Some(beside.with_file_name(name))
        }
        _ => Some(PathBuf::from(value)),
    }
}

/// Whether the book is kept.
#[inline]
pub fn on() -> bool {
    match STATE.load(Relaxed) {
        0 => begin(),
        state => state == 2,
    }
}

#[cold]
fn begin() -> bool {
    static BEGUN: OnceLock<bool> = OnceLock::new();
    *BEGUN.get_or_init(|| {
        let value = std::env::var("HLE_FRAME_BOOK").ok();
        let frametimes = std::env::var_os("HLE_FRAMETIMES").filter(|v| !v.is_empty()).map(PathBuf::from);
        let path = file_of(value.as_deref(), frametimes.as_deref());
        if path.is_none() && value.as_deref().is_some_and(|v| matches!(v.trim(), "1" | "on" | "true" | "yes")) {
            tracing::warn!("frame book (HLE_FRAME_BOOK=1): no frame time file (HLE_FRAMETIMES) to write beside; not kept");
        }
        let beside = path.as_deref().and_then(card_file);
        let file = path.and_then(|path| {
            let file = std::fs::OpenOptions::new().create(true).append(true).open(&path);
            match file {
                Ok(file) => Some(file),
                Err(error) => {
                    tracing::warn!(%error, "frame book: its file could not be opened; not kept");
                    None
                }
            }
        });
        let on = file.is_some();
        if let Some(file) = file {
            let mut out = std::io::BufWriter::with_capacity(64 << 10, file);
            let _ = writeln!(out, "{FIRST}\t{}", NAMES.join("\t"));
            *OUT.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(Book { out, flushed: Instant::now(), line: String::new(), last: [0; 3] });
            if crate::cardzones::times() {
                let card = beside.and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
                *CARD.lock().unwrap_or_else(|e| e.into_inner()) = card.map(|file| {
                    let mut out = std::io::BufWriter::new(file);
                    let _ = writeln!(out, "row\tlists_us\tunsent_us\tsent_us\tinside_us\tsubmissions");
                    out
                });
            }
            tracing::info!("frame book: a line for every present (HLE_FRAME_BOOK)");
        }
        STATE.store(if on { 2 } else { 1 }, Relaxed);
        on
    })
}

/// Adds `n` to a sum of the line being filled.
#[inline]
pub fn add(sum: Sum, n: u64) {
    if on() {
        VALUES[sum as usize].fetch_add(n, Relaxed);
    }
}

/// [`add`] of the microseconds since `since`.
#[inline]
pub fn add_since(sum: Sum, since: Instant) {
    if on() {
        VALUES[sum as usize].fetch_add(since.elapsed().as_micros() as u64, Relaxed);
    }
}

/// Raises a sum of the line being filled to `n` if it is less.
#[inline]
pub(crate) fn most(sum: Sum, n: u64) {
    if on() {
        VALUES[sum as usize].fetch_max(n, Relaxed);
    }
}

/// Microseconds since the first look at this clock, from 1; 0 while no book is kept.
#[inline]
pub(crate) fn us() -> u64 {
    static FIRST: OnceLock<Instant> = OnceLock::new();
    if !on() {
        return 0;
    }
    FIRST.get_or_init(Instant::now).elapsed().as_micros() as u64 + 1
}

/// The submitting thread waited `waited[0]` microseconds for a list; the rest as the columns from
/// [`Sum::WorstUs`] on.
pub(crate) fn list_waited(waited: [u64; 5]) {
    if !on() || waited[0] == 0 {
        return;
    }
    add(Sum::SendWaitUs, waited[0]);
    let mut worst = WORST.lock().unwrap_or_else(|e| e.into_inner());
    if waited[0] > worst[0] {
        *worst = waited;
    }
}

/// A DirectStorage status entry was written, `reads` reads of `bytes` bytes behind it, submitted at `since`.
pub fn disk_signal(reads: u64, bytes: u64, since: Instant) {
    if !on() {
        return;
    }
    let us = since.elapsed().as_micros() as u64;
    add(Sum::DiskSignals, 1);
    add(Sum::DiskReads, reads);
    add(Sum::DiskBytes, bytes);
    add(Sum::DiskUs, us);
    most(Sum::DiskMostUs, us);
    most(Sum::DiskMostBytes, bytes);
}

/// The graphics queue's time by the row of the book its submissions were sent in, in ticks of `hz`:
/// the lists, before a submission until it was sent, from then to its start, between its lists; and
/// the submissions. From the card's own timestamps, so no thread's waking is in it. A row whose
/// lists landed on both sides of a report has two lines, to be added up.
pub(crate) fn card(rows: &std::collections::BTreeMap<u64, [u64; 5]>, hz: u64) {
    let mut out = CARD.lock().unwrap_or_else(|e| e.into_inner());
    let Some(out) = out.as_mut() else { return };
    let us = |ticks: u64| (ticks as f64 * 1e6 / hz as f64).round() as u64;
    for (row, &[lists, unsent, sent, inside, submissions]) in rows {
        let _ = writeln!(out, "{row}\t{}\t{}\t{}\t{}\t{submissions}", us(lists), us(unsent), us(sent), us(inside));
    }
    let _ = out.flush();
}

/// A stage of `Host::submit` took `ns` (`crate::submitzones`, with its stages timed).
pub(crate) fn stage(stage: usize, ns: u64) {
    use crate::submitzones::Place;
    if !on() {
        return;
    }
    add(Sum::SubmitNs, ns);
    const PIECES: usize = Place::PiecesSend as usize;
    const TEXTURES: usize = Place::TextureSend as usize;
    const SMALL: usize = Place::SmallSend as usize;
    const TAKEN: usize = Place::FeedTake as usize;
    const ORDERED: usize = Place::FeedOrder as usize;
    const RECORDED: usize = Place::CopiesRecorded as usize;
    match stage {
        PIECES => add(Sum::GeoSendNs, ns),
        TEXTURES => add(Sum::TexSendNs, ns),
        SMALL | TAKEN | ORDERED | RECORDED => add(Sum::BufSendNs, ns),
        _ => {}
    }
}

/// The time now where the book is kept.
#[inline]
pub fn clock() -> Option<Instant> {
    on().then(Instant::now)
}

/// This thread's cycles so far (0: not told).
pub(crate) fn thread_cycles() -> u64 {
    let mut cycles = 0;
    // SAFETY: this thread's own pseudo handle and a local out value.
    let told = unsafe {
        windows::Win32::System::WindowsProgramming::QueryThreadCycleTime(
            windows::Win32::System::Threading::GetCurrentThread(),
            &mut cycles,
        )
    };
    if told.is_ok() { cycles } else { 0 }
}

/// At each present, after its row of the frame time file and before the trial cycle moves on.
/// `us`: the time since the present before; `totals`: draws, views moved and the
/// card's idle microseconds since the start; `state_for`: since the cycle's last change.
pub(crate) fn presented(us: u64, totals: [Option<u64>; 3], state_for: std::time::Duration) {
    if !on() {
        return;
    }
    let mut out = OUT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(book) = out.as_mut() else { return };
    let row = crate::frametimes::rows().map_or(-1, |r| r as i64 - 1);
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    // (255: no cycle runs. No state is that number: `crate::trialcycle`.)
    let state = if crate::trialcycle::runs() { crate::trialcycle::told() } else { 255 };
    // (-1: a total that cannot be told now.)
    let [draws, views, idle] = std::array::from_fn(|i| match totals[i] {
        Some(total) => total.saturating_sub(std::mem::replace(&mut book.last[i], total)) as i64,
        None => -1,
    });
    let mut line = std::mem::take(&mut book.line);
    line.clear();
    let place = PLACE.get().and_then(|told| told()).map_or(-1, i64::from);
    let _ = write!(line, "{row}\t{unix}\t{us}\t{state}\t{}\t{draws}\t{views}\t{idle}\t{place}", state_for.as_millis());
    let worst = std::mem::take(&mut *WORST.lock().unwrap_or_else(|e| e.into_inner()));
    for (i, value) in worst.into_iter().enumerate() {
        VALUES[Sum::WorstUs as usize + i].store(value, Relaxed);
    }
    for value in &VALUES {
        let _ = write!(line, "\t{}", value.swap(0, Relaxed));
    }
    line.push('\n');
    let _ = book.out.write_all(line.as_bytes());
    book.line = line;
    if book.flushed.elapsed().as_secs() >= 1 {
        let _ = book.out.flush();
        book.flushed = Instant::now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_and_named_after_the_frame_times() {
        let times = Path::new("logs/frametimes-20260101-000000.txt");
        for off in [None, Some(""), Some("0"), Some("off")] {
            assert_eq!(file_of(off, Some(times)), None);
        }
        assert_eq!(file_of(Some("1"), Some(times)), Some(PathBuf::from("logs/frame-book-20260101-000000.txt")));
        assert_eq!(file_of(Some("1"), Some(Path::new("a/t.txt"))), Some(PathBuf::from("a/frame-book-t.txt")));
        assert_eq!(file_of(Some("1"), None), None);
        assert_eq!(file_of(Some("b.tsv"), None), Some(PathBuf::from("b.tsv")));
    }

    #[test]
    fn every_column_has_a_name_of_its_own() {
        let mut names: Vec<&str> = FIRST.split('\t').chain(NAMES).collect();
        let all = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all);
        assert_eq!(all, 9 + SUMS);
    }
}
