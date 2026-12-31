//! Which of the host's processors the title runs on.
//!
//! The console is uniform: eight cores of one kind with two hardware
//! threads each, seven of them the title's, which are the fourteen
//! processors its masks count. The title places its threads by those
//! numbers with `SetThreadGroupAffinity`, its only placement call (the five
//! recording threads share 8 to 12). On the console that only keeps groups
//! of threads apart; it says nothing about which of a host's cores are the
//! better ones, and a host has kinds: cores with a larger shared cache, or
//! cores of a faster class.
//!
//! `HLE_CORES` says what is done:
//! - `fast`, the default: the threads that run the title are bound to the
//!   host's better cores ([`better`]), with the layer's threads that do a
//!   frame's work beside them, and the title's masks are not passed on: the
//!   host's scheduler spreads those threads over those cores. Every other
//!   thread runs on all the processors the process was started with, so
//!   that compiles and writes do not take processors from the title's
//!   threads while the others idle: the layer's pipeline workers, its
//!   writers and watchers, the emulated console units (storage, XMA), and
//!   the host libraries' threads (the host D3D12's, the card driver's, the
//!   host's thread pool). The process itself is not bound: a thread's mask
//!   must lie inside its process's. A new thread starts with its process's
//!   mask, not its creator's (on Windows; Wine's server does the same), so
//!   each thread is bound by itself, before it runs anything of its own:
//!   - the title's main thread first thing (`spawn_main`'s start, [`main_thread`]);
//!   - every thread a title image creates: the title's `CreateThread` is
//!     this module's, which creates it suspended and binds it ([`CreateThread`]);
//!   - the layer's threads that run title code (the task queues' workers,
//!     delayed deliveries and completions, input callbacks, suspend
//!     routines) as each starts ([`title_thread`]);
//!   - the layer's frame threads as each starts (`hle_gpu::on_frame_thread`).
//!
//!   A mask a title image gives a thread with `SetThreadAffinityMask` (the
//!   video library's, for its own threads: one console processor) is not
//!   passed on either ([`SetThreadAffinityMask`]): it would take the thread
//!   off those cores, or put it on one processor of them.
//!
//!   A thread the card driver starts from the host's own side under Proton
//!   is not a Windows thread: it takes its creator's mask (Linux), which is
//!   all of the process's processors unless a bound thread created it. A host
//!   whose cores are all alike to the process binds nothing. A CPU whose
//!   fastest cores sit under several third-level caches of one size (a
//!   symmetric multi-CCD part) counts as all alike: binding the title to one
//!   CCD gave more long frames while streaming (#1802).
//! - `ccd`: as `fast`, but on such a CPU the title's threads are bound to the
//!   first CCD that holds all of the console's processors (the placement of
//!   #1223, for CPU-bound runs that gain from one shared cache).
//! - `split`: for a CPU whose fastest cores sit under exactly two third-level
//!   caches of one size with at least [`HALF`] processors each. The threads
//!   that move the title's world for a frame, its main thread ([`main_thread`])
//!   and the workers of its two job groups that do a frame's jobs
//!   ([`frame_worker`]), are bound to the first half. The title's other
//!   threads (those that record and send what is drawn, streaming, sound), the
//!   layer's that run title code, its frame threads and those a submission
//!   waits for (`hle_gpu::on_drawing_thread`) are bound to the second. The two
//!   kinds of work mostly read and write memory of their own, and so each keeps
//!   its own in its cache. While the world is drawn every thread with no mask
//!   (the card driver's, the host libraries', the layer's compiles and
//!   writers) keeps to the second half too ([`world_drawn`]); in menus, in
//!   loads and while the title shows no picture those have all the processors,
//!   as in `fast`. Frames recorded in play and run again on a Ryzen 9 5900X
//!   took 3.3 to 4.1 ms less this way (2026-12-24); what it gives in play, and
//!   what it does to streaming and to loads, where the title's threads keep to
//!   their halves, is not known yet. On any other CPU, in a process whose
//!   threads were given CPU sets from outside, and in a build of the title whose
//!   job workers are not known ([`job_workers`]), as `fast`, and the log says
//!   why.
//! - `title`: the process is not bound, and a mask of console processors is
//!   translated: each console processor is one host core, taken in the
//!   host's order, and the thread may run on every hardware thread of the
//!   cores its mask names. (The call as it was put the five recording
//!   threads on two cores and a half on Windows, which numbers a core's two
//!   hardware threads next to each other: the other hardware thread of a
//!   recording thread's core busy for 76 to 84% of its running time, kernel
//!   traces.) A host that cannot give each console processor
//!   a core of its own gets no placement.
//! - `free`: nothing is bound and no mask is passed on.
#![allow(non_snake_case)]
// Title code calls this through its import table, passing pointers the real
// API would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, OnceLock};

use crate::modules::files::host;
use crate::{HleModule, hle_export};

/// `GROUP_AFFINITY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GroupAffinity {
    mask: usize,
    group: u16,
    reserved: [u16; 3],
}

/// Processors the console gives a title, numbered from 0.
const CONSOLE_PROCESSORS: usize = 14;

/// Why the host has no core for each console processor.
#[derive(Clone, Copy)]
enum NoCores {
    /// The host would not describe its cores.
    NotTold,
    /// Its processors are in more than one group: a thread's mask names
    /// processors of one group only.
    Groups,
    /// It has this many cores of its fastest kind, fewer than the console
    /// has processors.
    Few(usize),
}

/// The host's cores of its fastest kind in the host's order, as the mask of
/// each core's processors: the first [`CONSOLE_PROCESSORS`] of them, one
/// for each console processor.
fn cores() -> &'static Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    static CORES: OnceLock<Result<[u64; CONSOLE_PROCESSORS], NoCores>> = OnceLock::new();
    CORES.get_or_init(|| {
        let cores = host_cores();
        match &cores {
            Ok(cores) => tracing::info!(
                "thread placement: a console processor is a host core; console processors 0 to {} are the host's \
                 processors {}",
                CONSOLE_PROCESSORS - 1,
                cores.iter().map(|&core| listed(core)).collect::<Vec<_>>().join(", ")
            ),
            Err(why) => tracing::info!(
                "thread placement: the host has no core for each of the console's {CONSOLE_PROCESSORS} processors \
                 ({}); the title's placement of its threads is not passed on",
                match why {
                    NoCores::NotTold => "it would not describe its cores".to_owned(),
                    NoCores::Groups => "its processors are in more than one group".to_owned(),
                    NoCores::Few(cores) => format!("it has {cores} cores of its fastest kind"),
                }
            ),
        }
        cores
    })
}

/// `RelationProcessorCore`.
const CORE: u32 = 0;
/// `RelationCache`.
const CACHE: u32 = 2;

/// The host's description of itself by `relation`
/// (`GetLogicalProcessorInformationEx`): of each entry, its bytes.
fn described(relation: u32) -> Option<Vec<Vec<u8>>> {
    let describe = host!("kernel32.dll", "GetLogicalProcessorInformationEx": extern "system" fn(u32, *mut u8, *mut u32) -> i32);
    let mut len = 0u32;
    describe(relation, std::ptr::null_mut(), &mut len);
    // (In 8-byte words: the entries hold 8-byte masks.)
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    if len == 0 || describe(relation, words.as_mut_ptr().cast(), &mut len) == 0 {
        return None;
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).take(len as usize).collect();
    let mut entries = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let size = word(&bytes, at + 4, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return None;
        }
        if word(&bytes, at, 4) as u32 == relation {
            entries.push(bytes[at..at + size].to_vec());
        }
        at += size;
    }
    Some(entries)
}

/// The `n` bytes of `bytes` at `at` as a number.
fn word(bytes: &[u8], at: usize, n: usize) -> u64 {
    bytes[at..at + n].iter().rev().fold(0u64, |v, &b| v << 8 | u64::from(b))
}

/// The host's cores: of each, its efficiency class and its processors.
fn classed_cores() -> Result<Vec<(u8, u64)>, NoCores> {
    /// A `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` of a core with one group:
    /// relationship and size, flags, efficiency class, 20 reserved bytes,
    /// the group count at 30, the group's mask at 32 and its number at 40.
    const ENTRY: usize = 48;
    let mut found = Vec::new();
    for entry in described(CORE).ok_or(NoCores::NotTold)? {
        if entry.len() < ENTRY {
            return Err(NoCores::NotTold);
        }
        if word(&entry, 30, 2) != 1 || word(&entry, 40, 2) != 0 {
            return Err(NoCores::Groups);
        }
        found.push((entry[9], word(&entry, 32, 8)));
    }
    Ok(found)
}

/// The processors under the largest L3 cache(s), restricted to the fastest core class.
///
/// On symmetric multi-CCD CPUs the equally sized L3 domains are unioned (the
/// cores are all alike), unless `one_domain` (`HLE_CORES=ccd`): then the
/// lowest-numbered domain is picked when it can provide all console
/// processors; otherwise the union is kept.
fn largest_cache_mask(caches: &[(u64, u64)], fast: u64, one_domain: bool) -> u64 {
    let largest = caches
        .iter()
        .filter(|(_, mask)| *mask & fast != 0)
        .map(|(size, _)| *size)
        .max();
    let Some(largest) = largest else {
        return 0;
    };
    let mut masks: Vec<u64> = caches
        .iter()
        .filter(|(size, mask)| *size == largest && *mask & fast != 0)
        .map(|(_, mask)| *mask & fast)
        .collect();
    masks.sort_unstable();
    masks.dedup();
    masks.sort_unstable_by_key(|mask| mask.trailing_zeros());
    if one_domain
        && masks.len() > 1
        && let Some(mask) = masks
            .iter()
            .copied()
            .find(|mask| mask.count_ones() >= CONSOLE_PROCESSORS as u32)
    {
        return mask;
    }
    masks.into_iter().fold(0, |all, mask| all | mask)
}

/// The host's cores of the fastest class, as a mask of their processors, and
/// each third-level cache over them: its size and the processors under it.
/// `None` where the host does not describe its cores or has several processor
/// groups.
fn domains() -> Option<(u64, Vec<(u64, u64)>)> {
    /// A cache's entry: its level at 8, its size at 12, its processors'
    /// mask at 40 and their group at 48.
    const ENTRY: usize = 56;
    let cores = classed_cores().ok()?;
    let fastest = cores.iter().map(|core| core.0).max()?;
    let fast = cores.iter().filter(|core| core.0 == fastest).fold(0, |all, core| all | core.1);
    let caches = described(CACHE)
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry.len() >= ENTRY && entry[8] == 3 && word(entry, 48, 2) == 0)
        .map(|entry| (word(entry, 12, 4), word(entry, 40, 8)))
        .filter(|cache| cache.1 & fast != 0)
        .collect();
    Some((fast, caches))
}

/// The host's better cores, as a mask of their processors: of its cores of
/// the fastest class, those under the largest third-level cache where cache
/// sizes differ (or, with `HLE_CORES=ccd`, one sufficiently large domain
/// when equal-sized L3 caches span multiple CCDs); otherwise all of that class. `None` where the host
/// does not describe its cores or has several processor groups.
fn better() -> Option<u64> {
    let (fast, caches) = domains()?;
    let under = largest_cache_mask(&caches, fast, mode() == Mode::Ccd);
    Some(if under & fast != 0 { under & fast } else { fast })
}

/// The processors each half of a CPU has at least for [`Mode::Split`]: what it
/// was measured with (a 5900X), room for the main thread and thirteen workers.
const HALF: u32 = 12;

/// The two halves of a CPU whose fastest cores (`fast`) sit under exactly two
/// third-level caches of one size, each over [`HALF`] processors or more: the
/// simulation's, which is the first in the host's order, and everybody
/// else's.
fn halves(caches: &[(u64, u64)], fast: u64) -> Option<(u64, u64)> {
    let mut over: Vec<(u64, u64)> =
        caches.iter().map(|&(size, mask)| (size, mask & fast)).filter(|cache| cache.1 != 0).collect();
    over.sort_unstable_by_key(|cache| cache.1.trailing_zeros());
    over.dedup();
    match over[..] {
        [(first, simulation), (second, rest)]
            if first == second
                && simulation & rest == 0
                && simulation.count_ones() >= HALF
                && rest.count_ones() >= HALF =>
        {
            Some((simulation, rest))
        }
        _ => None,
    }
}

/// What `HLE_CORES` asks for (the module's text).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Fast,
    /// `fast`, with one CCD picked on a symmetric multi-CCD CPU.
    Ccd,
    /// The simulation on one half of a CPU of two equal ones, the rest on
    /// the other.
    Split,
    Title,
    Free,
}

/// The mode, read when first asked ([`start`]).
fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = parse_mode(std::env::var_os("HLE_CORES").as_deref());
        if mode == Mode::Free {
            tracing::info!("thread placement: HLE_CORES=free; nothing is bound");
        }
        mode
    })
}

/// `HLE_CORES` (`fast`, `ccd`, `split`, `title` or `free`), as
/// [`hle_core::switch::word`] reads it: anything else is [`Mode::Fast`].
fn parse_mode(value: Option<&std::ffi::OsStr>) -> Mode {
    match hle_core::switch::word_in("HLE_CORES", value, &["fast", "ccd", "split", "title", "free"]) {
        Some("title") => Mode::Title,
        Some("free") => Mode::Free,
        Some("ccd") => Mode::Ccd,
        Some("split") => Mode::Split,
        _ => Mode::Fast,
    }
}

/// Reads the mode and, in [`Mode::Fast`], which processors threads are
/// bound to, and has the layer's frame threads bound as they start (in
/// [`Mode::Split`] those a submission waits for too). Called once, before any
/// title code runs and after [`job_workers`].
pub fn start() {
    if let Some(places) = bound_to() {
        hle_gpu::on_frame_thread(frame_thread);
        if places.apart() {
            hle_gpu::on_drawing_thread(frame_thread);
            hle_gpu::on_world_drawn(world_drawn);
        }
        #[cfg(feature = "diagnostics")]
        hle_gpu::on_report(report);
    }
}

/// Where threads are bound, as masks of processors.
#[derive(Clone, Copy)]
struct Places {
    /// The title's main thread and its frame's job workers.
    simulation: usize,
    /// The title's other threads and the layer's. The same processors but
    /// in [`Mode::Split`].
    rest: usize,
}

impl Places {
    /// Whether the simulation has processors of its own ([`Mode::Split`]).
    fn apart(self) -> bool {
        self.simulation != self.rest
    }
}

/// The processors the title's threads and the layer's frame threads are
/// bound to (the module's text): in [`Mode::Fast`] the host's better cores
/// within the process's processors, where they are fewer than those; in
/// [`Mode::Split`] the host's two halves, or as [`Mode::Fast`] where it has
/// none; otherwise none, and nothing is bound.
fn bound_to() -> Option<Places> {
    static BOUND: OnceLock<Option<Places>> = OnceLock::new();
    *BOUND.get_or_init(|| {
        let together = || chosen().map(|mask| Places { simulation: mask, rest: mask });
        match mode() {
            Mode::Split => split().or_else(together),
            Mode::Fast | Mode::Ccd => together(),
            Mode::Title | Mode::Free => None,
        }
    })
}

/// The two halves of [`Mode::Split`]; `None`, and the log says why, where the
/// host or the title's build is not one for it.
fn split() -> Option<Places> {
    let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
    let get = host!("kernel32.dll", "GetProcessAffinityMask": extern "system" fn(*mut c_void, *mut usize, *mut usize) -> i32);
    let (mut allowed, mut system) = (0usize, 0usize);
    let told = get(process, &mut allowed, &mut system) != 0;
    let why = match domains().and_then(|(fast, caches)| halves(&caches, fast)) {
        _ if WORKERS.get().is_none() => "the job workers of this build of the title are not known".to_owned(),
        _ if !told => "the host would not say the process's processors".to_owned(),
        // (Another program's, to keep the process to some processors: ours would undo that.)
        _ if kept_to() != 0 => "the process's threads are kept to CPU sets already, from outside".to_owned(),
        None => format!(
            "the host's fastest cores are not under two third-level caches of one size with {HALF} processors each"
        ),
        Some((simulation, rest)) if (simulation | rest) & !(allowed as u64) != 0 => {
            format!("the process may only run on processors {}", listed(allowed as u64))
        }
        Some((simulation, rest)) => {
            tracing::info!(
                simulation = listed(simulation),
                rest = listed(rest),
                "thread placement: split (HLE_CORES); the title's main thread and its frame's job workers are bound to \
                 one half of the processors, its other threads and the layer's that a frame waits for to the other"
            );
            return Some(Places { simulation: simulation as usize, rest: rest as usize });
        }
    };
    tracing::warn!("thread placement: HLE_CORES=split is not for this run, as fast instead: {why}");
    None
}

fn chosen() -> Option<usize> {
    let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
    let get = host!("kernel32.dll", "GetProcessAffinityMask": extern "system" fn(*mut c_void, *mut usize, *mut usize) -> i32);
    let (mut allowed, mut system) = (0usize, 0usize);
    if get(process, &mut allowed, &mut system) == 0 {
        tracing::warn!("thread placement: the host would not say the process's processors; nothing is bound");
        return None;
    }
    let Some(better) = better() else {
        tracing::info!("thread placement: the host does not describe its cores in one group; nothing is bound");
        return None;
    };
    // (Inside what the process was started with.)
    let wanted = better & allowed as u64;
    if wanted == 0 || wanted == allowed as u64 {
        tracing::info!(
            processors = listed(allowed as u64),
            "thread placement: the host's cores are all alike to the process; nothing is bound"
        );
        return None;
    }
    tracing::info!(
        bound = listed(wanted),
        free = listed(allowed as u64),
        "thread placement: the title's threads and the layer's frame threads are bound to the host's better cores \
         as each starts; every other thread (pipeline compiles, the layer's writers, storage and XMA, the host \
         libraries' threads) runs on all of the process's processors"
    );
    Some(wanted as usize)
}

/// Whose a bound thread is.
#[derive(Clone, Copy)]
enum Side {
    /// The title's, but for [`Side::Simulation`]'s; the layer's that run
    /// title code.
    Title,
    /// The layer's.
    Layer,
    /// The title's main thread and, in [`Mode::Split`], its frame's job
    /// workers.
    Simulation,
}

/// Threads bound so far, by [`Side`]; and at [`REFUSED`] the binds the host
/// refused.
static BOUND_THREADS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
const REFUSED: usize = 3;

/// Binds `thread` to its side's processors ([`bound_to`]), if any.
fn bind(thread: *mut c_void, side: Side) {
    let Some(places) = bound_to() else { return };
    let mask = match side {
        Side::Simulation => places.simulation,
        Side::Title | Side::Layer => places.rest,
    };
    let set = host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize);
    if set(thread, mask) == 0 {
        if BOUND_THREADS[REFUSED].fetch_add(1, Relaxed) == 0 {
            tracing::warn!(
                error = %std::io::Error::last_os_error(),
                "thread placement: the host refused to bind a thread; it runs on all of the process's processors"
            );
        }
        return;
    }
    BOUND_THREADS[side as usize].fetch_add(1, Relaxed);
}

fn current_thread() -> *mut c_void {
    host!("kernel32.dll", "GetCurrentThread": extern "system" fn() -> *mut c_void)()
}

/// Binds the calling thread, one that runs title code, where the title's
/// threads run (the module's text). Called first by such a thread.
pub fn title_thread() {
    bind(current_thread(), Side::Title);
}

/// [`title_thread`] for the title's main thread, which moves its world:
/// called first by it (`spawn_main`'s start).
pub fn main_thread() {
    bind(current_thread(), Side::Simulation);
}

/// [`title_thread`] for a thread of the layer's that does a frame's work
/// (`hle_gpu::on_frame_thread`) or that a submission waits for
/// (`hle_gpu::on_drawing_thread`).
fn frame_thread() {
    bind(current_thread(), Side::Layer);
}

/// Where the title's threads start and where its job workers' loop is, in the
/// mapped image ([`job_workers`]).
static WORKERS: OnceLock<(usize, usize)> = OnceLock::new();

/// Tells where the title's own threads start (`entry`) and where the loop of
/// its job workers is (`work`), for [`Mode::Split`]. Called before [`start`],
/// and only when the code at both is known.
pub fn job_workers(entry: usize, work: usize) {
    let _ = WORKERS.set((entry, work));
}

/// Whether a thread the title is making, with this start and parameter, is a
/// worker of the two job groups that do a frame's jobs (0 and 1). `workers`
/// is where the title's threads start and where its workers' loop is
/// ([`WORKERS`]).
///
/// # Safety
/// `parameter` is what the title passes to a thread with this start.
unsafe fn frame_worker((entry, work): (usize, usize), start: *const c_void, parameter: *const c_void) -> bool {
    /// The workers' group's place in their slot, and a group's number in it.
    const GROUP: usize = 8;
    const NUMBER: usize = 0x10;
    if start as usize != entry || parameter.is_null() {
        return false;
    }
    // SAFETY: the title's record for a thread with this start: the function it
    // is to run and that function's argument.
    let [function, slot] = unsafe { parameter.cast::<[usize; 2]>().read_unaligned() };
    if function != work || slot == 0 {
        return false;
    }
    // SAFETY: the argument of the workers' loop is the worker's slot, which the
    // title fills before it makes the thread; its group has a number.
    unsafe {
        let group = ((slot + GROUP) as *const usize).read_unaligned();
        group != 0 && ((group + NUMBER) as *const u32).read_unaligned() <= 1
    }
}

/// The host's ids of the processors of `mask` as CPU sets; none where the host
/// has no CPU sets.
fn cpu_sets(mask: u64) -> Vec<u32> {
    /// A record (`SYSTEM_CPU_SET_INFORMATION`): its size at 0, its type at 4
    /// (0: a CPU set), the set's id at 8, its processor's group at 12 and
    /// number at 14.
    const RECORD: usize = 32;
    type Get = extern "system" fn(*mut u8, u32, *mut u32, *mut c_void, u32) -> i32;
    let Some(get) = crate::host::function("kernel32.dll", "GetSystemCpuSetInformation") else { return Vec::new() };
    // SAFETY: the host's function of that name has this signature.
    let get = unsafe { std::mem::transmute::<usize, Get>(get) };
    let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
    let mut len = 0u32;
    get(std::ptr::null_mut(), 0, &mut len, process, 0);
    // (In 8-byte words: the records hold 8-byte fields.)
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    if len == 0 || get(words.as_mut_ptr().cast(), len, &mut len, process, 0) == 0 {
        return Vec::new();
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).take(len as usize).collect();
    let mut ids = Vec::new();
    let mut at = 0;
    while at + RECORD <= bytes.len() {
        let size = word(&bytes, at, 4) as usize;
        if size < RECORD {
            break;
        }
        let (kind, group, processor) = (word(&bytes, at + 4, 4), word(&bytes, at + 12, 2), bytes[at + 14]);
        if kind == 0 && group == 0 && processor < 64 && mask >> processor & 1 == 1 {
            ids.push(word(&bytes, at + 8, 4) as u32);
        }
        at += size;
    }
    ids
}

/// How many CPU sets the process's threads that have no mask of their own are
/// kept to; 0 where they have every processor, or the host has no CPU sets.
fn kept_to() -> usize {
    type Get = extern "system" fn(*mut c_void, *mut u32, u32, *mut u32) -> i32;
    let Some(get) = crate::host::function("kernel32.dll", "GetProcessDefaultCpuSets") else { return 0 };
    // SAFETY: the host's function of that name has this signature.
    let get = unsafe { std::mem::transmute::<usize, Get>(get) };
    let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
    let mut count = 0u32;
    // (Given no room for their ids it says how many there are, and no more.)
    get(process, std::ptr::null_mut(), 0, &mut count);
    count as usize
}

/// Has the process's threads that have no mask of their own run on the CPU
/// sets `ids` alone, those there are and those to come; on every processor
/// with none. Whether the host did, by what it says after: one may answer yes
/// and do nothing. (A thread's mask goes before this: the bound threads stay
/// where they are.)
fn keep_to(ids: &[u32]) -> bool {
    type Set = extern "system" fn(*mut c_void, *const u32, u32) -> i32;
    let Some(set) = crate::host::function("kernel32.dll", "SetProcessDefaultCpuSets") else { return false };
    // SAFETY: the host's function of that name has this signature.
    let set = unsafe { std::mem::transmute::<usize, Set>(set) };
    let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
    let list = if ids.is_empty() { std::ptr::null() } else { ids.as_ptr() };
    set(process, list, ids.len() as u32) != 0 && kept_to() == ids.len()
}

/// In [`Mode::Split`], the world is drawn (`on`) or it no longer is
/// (`hle_gpu::on_world_drawn`): while it is, the threads with no mask of their
/// own (the card driver's, the host libraries', the layer's compiles and
/// writers) keep to the half the simulation leaves; in menus, in loads and
/// while the title shows no picture they have every processor again, which the
/// compiles there need.
fn world_drawn(on: bool) {
    /// The main thread and the workers of the job groups 0 (eight) and 1
    /// (five).
    const SIMULATION: u64 = 14;
    static SAID: std::sync::Once = std::sync::Once::new();
    let Some(places) = bound_to() else { return };
    let bound = BOUND_THREADS[Side::Simulation as usize].load(Relaxed);
    // (Other threads there than the known ones: nobody else is moved.)
    let ids = if on && bound == SIMULATION { cpu_sets(places.rest as u64) } else { Vec::new() };
    let done = keep_to(&ids);
    if !on {
        return;
    }
    SAID.call_once(|| {
        if bound != SIMULATION {
            tracing::warn!(
                bound,
                "thread placement: split: not the {SIMULATION} simulation threads this build of the title has; the \
                 threads that are not bound run on every processor"
            );
        } else if ids.is_empty() || !done {
            tracing::info!(
                bound,
                "thread placement: split: the simulation's threads are bound; the host keeps the threads that are not \
                 bound on every processor (no CPU sets)"
            );
        } else {
            tracing::info!(
                bound,
                processors = ids.len(),
                "thread placement: split: the simulation's threads are bound; while the world is drawn the threads \
                 that are not bound keep to the other half's processors"
            );
        }
    });
}

/// The report's line, when threads were bound since the last one.
#[cfg(feature = "diagnostics")]
fn report() {
    static SAID: Mutex<[u64; 4]> = Mutex::new([0; 4]);
    let now: [u64; 4] = std::array::from_fn(|i| BOUND_THREADS[i].load(Relaxed));
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if *said == now {
        return;
    }
    *said = now;
    tracing::debug!(
        "thread placement: bound to the better cores so far: {} title threads, {} of the layer's frame threads; \
         {} binds refused",
        now[Side::Title as usize] + now[Side::Simulation as usize],
        now[Side::Layer as usize],
        now[REFUSED]
    );
}

/// `CREATE_SUSPENDED`.
const CREATE_SUSPENDED: u32 = 4;

/// A title image's new thread, bound where the title's threads run (the
/// module's text) before it runs: created suspended, bound, then let go
/// unless the title asked for it suspended.
pub extern "system" fn CreateThread(
    attributes: *const c_void,
    stack: usize,
    start: *const c_void,
    parameter: *mut c_void,
    flags: u32,
    id: *mut u32,
) -> *mut c_void {
    let create = host!("kernel32.dll", "CreateThread": extern "system" fn(*const c_void, usize, *const c_void, *mut c_void, u32, *mut u32) -> *mut c_void);
    if bound_to().is_none() {
        return create(attributes, stack, start, parameter, flags, id);
    }
    let thread = create(attributes, stack, start, parameter, flags | CREATE_SUSPENDED, id);
    if thread.is_null() {
        return thread;
    }
    let side = match WORKERS.get() {
        // SAFETY: the title's own call.
        Some(&workers) if mode() == Mode::Split && unsafe { frame_worker(workers, start, parameter) } => Side::Simulation,
        _ => Side::Title,
    };
    bind(thread, side);
    if flags & CREATE_SUSPENDED == 0 {
        host!("kernel32.dll", "ResumeThread": extern "system" fn(*mut c_void) -> u32)(thread);
    }
    thread
}

/// A title image's mask for a thread: in [`Mode::Fast`] not passed on (the
/// module's text; the answer is the mask the thread is taken to have, the
/// better cores; the same in [`Mode::Split`], its half); in the other modes
/// the host's call as it is.
pub extern "system" fn SetThreadAffinityMask(thread: *mut c_void, mask: usize) -> usize {
    static SAID: std::sync::Once = std::sync::Once::new();
    match bound_to() {
        Some(places) => {
            SAID.call_once(|| {
                tracing::debug!(
                    asked = listed(mask as u64),
                    "thread placement: a title image places a thread with SetThreadAffinityMask; not passed on"
                )
            });
            places.rest
        }
        None => host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize)(thread, mask),
    }
}

fn host_cores() -> Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    // (efficiency class, the core's processors)
    let found = classed_cores()?;
    // On a host with two kinds of core, the faster kind (the higher class).
    let fastest = found.iter().map(|core| core.0).max().ok_or(NoCores::NotTold)?;
    let mut masks: Vec<u64> = found.iter().filter(|core| core.0 == fastest && core.1 != 0).map(|core| core.1).collect();
    masks.sort_unstable_by_key(|mask| mask.trailing_zeros());
    if masks.len() < CONSOLE_PROCESSORS {
        return Err(NoCores::Few(masks.len()));
    }
    Ok(std::array::from_fn(|k| masks[k]))
}

/// The processors of `mask` as text: "8-12", "0-7, 13".
fn listed(mask: u64) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut n = 0;
    while n < 64 {
        if mask >> n & 1 == 0 {
            n += 1;
            continue;
        }
        let first = n;
        while n < 64 && mask >> n & 1 == 1 {
            n += 1;
        }
        out.push(if n - 1 == first { format!("{first}") } else { format!("{first}-{}", n - 1) });
    }
    out.join(", ")
}

/// What the layer does with a mask the title places a thread with, in
/// [`Mode::Title`].
enum Placed {
    /// A mask of console processors: these host processors.
    Host(u64),
    /// A mask of console processors on a host with no core for each: the
    /// thread is not placed.
    Dropped,
    /// Not console processors (no processor, or one past the console's:
    /// the title's mask of "all", which it makes from the host's own
    /// count): to the host as it is.
    AsItIs,
}

fn placed(mask: u64) -> Placed {
    if mask == 0 || mask >> CONSOLE_PROCESSORS != 0 {
        return Placed::AsItIs;
    }
    match cores() {
        Ok(cores) => Placed::Host(
            (0..CONSOLE_PROCESSORS).filter(|k| mask >> k & 1 == 1).fold(0, |host, k| host | cores[k]),
        ),
        Err(_) => Placed::Dropped,
    }
}

/// Says each mask of console processors the title places threads with once,
/// with what became of it.
fn said(mask: u64, host: Option<u64>, done: bool) {
    static SAID: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.contains(&mask) {
        return;
    }
    said.push(mask);
    match host {
        Some(host) => tracing::debug!(
            console = listed(mask),
            host = listed(host),
            accepted = done,
            "thread placement: the title places a thread on console processors; it runs on the host's"
        ),
        None => tracing::debug!(console = listed(mask), "thread placement: the title places a thread on console processors; not passed on"),
    }
}

/// The title's placement of a thread: not passed on, or translated from the
/// console's processors to the host's, by the mode (the module's text).
pub extern "system" fn SetThreadGroupAffinity(
    thread: *mut c_void,
    affinity: *const GroupAffinity,
    previous: *mut GroupAffinity,
) -> i32 {
    let set = host!("kernel32.dll", "SetThreadGroupAffinity": extern "system" fn(*mut c_void, *const GroupAffinity, *mut GroupAffinity) -> i32);
    if affinity.is_null() {
        return set(thread, affinity, previous);
    }
    // SAFETY: the title passes a `GROUP_AFFINITY`.
    let asked = unsafe { affinity.read_unaligned() };
    let placed = if mode() == Mode::Title { placed(asked.mask as u64) } else { Placed::Dropped };
    match placed {
        Placed::AsItIs => set(thread, affinity, previous),
        Placed::Host(mask) => {
            // (The group as the title has it: it reads the thread's own
            // first, and the cores are all of group 0.)
            let host = GroupAffinity { mask: mask as usize, ..asked };
            let done = set(thread, &host, previous);
            said(asked.mask as u64, Some(mask), done != 0);
            done
        }
        Placed::Dropped => {
            said(asked.mask as u64, None, true);
            if previous.is_null() {
                return 1;
            }
            // What the thread has, as the call would have told it.
            let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
            get(thread, previous)
        }
    }
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "placement",
        dlls: &[
            "kernel32.dll",
            "kernelbase.dll",
            "api-ms-win-core-processtopology-*",
            "api-ms-win-core-processthreads-*",
        ],
        exports: vec![hle_export!(SetThreadGroupAffinity), hle_export!(SetThreadAffinityMask), hle_export!(CreateThread)],
    }
}

#[cfg(test)]
mod tests {
    use super::{CONSOLE_PROCESSORS, Mode, frame_worker, halves, largest_cache_mask, parse_mode};
    use std::ffi::{OsStr, c_void};

    #[test]
    fn cores_mode_reads_each_word_whatever_its_case() {
        let mode = |v: &str| parse_mode(Some(OsStr::new(v)));
        assert_eq!(parse_mode(None), Mode::Fast, "unset");
        assert_eq!(mode("fast"), Mode::Fast);
        assert_eq!(mode("title"), Mode::Title);
        assert_eq!(mode("free"), Mode::Free);
        assert_eq!(mode("ccd"), Mode::Ccd);
        assert_eq!(mode(" CCD"), Mode::Ccd);
        assert_eq!(mode("split"), Mode::Split);
        assert_eq!(mode("Split "), Mode::Split);
        assert_eq!(mode("FREE"), Mode::Free);
        assert_eq!(mode(" Title\r"), Mode::Title);
    }

    #[test]
    fn cores_mode_reads_empty_and_other_values_as_fast() {
        let mode = |v: &str| parse_mode(Some(OsStr::new(v)));
        for value in ["", " ", "fre", "freely", "1"] {
            assert_eq!(mode(value), Mode::Fast, "{value:?}");
        }
    }

    /// A 5950X / 7950X / 9950X: two CCDs of 8 cores (16 processors) under
    /// two 32 MiB caches.
    const FIRST: u64 = 0xffff;
    const SECOND: u64 = 0xffff_0000;

    #[test]
    fn symmetric_l3_domains_are_all_alike_by_default() {
        // #1802: binding the title to one CCD gave more long frames.
        assert_eq!(
            largest_cache_mask(&[(32, SECOND), (32, FIRST)], FIRST | SECOND, false),
            FIRST | SECOND
        );
    }

    #[test]
    fn symmetric_l3_domains_choose_one_console_sized_domain_with_ccd() {
        assert_eq!(
            largest_cache_mask(&[(32, SECOND), (32, FIRST)], FIRST | SECOND, true),
            FIRST
        );
    }

    #[test]
    fn symmetric_l3_domains_smaller_than_console_keep_the_union() {
        let first = 0x0fff;
        let second = 0x0fff_0000;
        for one_domain in [false, true] {
            assert_eq!(
                largest_cache_mask(&[(32, first), (32, second)], first | second, one_domain),
                first | second
            );
        }
    }

    #[test]
    fn symmetric_l3_tie_uses_the_exact_console_processor_threshold() {
        let fourteen = (1u64 << CONSOLE_PROCESSORS) - 1;
        let second_fourteen = fourteen << 16;
        assert_eq!(
            largest_cache_mask(&[(32, second_fourteen), (32, fourteen)], fourteen | second_fourteen, true),
            fourteen
        );

        let thirteen = (1u64 << (CONSOLE_PROCESSORS - 1)) - 1;
        let second_thirteen = thirteen << 16;
        assert_eq!(
            largest_cache_mask(&[(32, second_thirteen), (32, thirteen)], thirteen | second_thirteen, true),
            thirteen | second_thirteen
        );
    }

    #[test]
    fn unequal_l3_sizes_keep_the_largest_domain() {
        // An X3D part: the stacked-cache CCD, in either mode.
        for one_domain in [false, true] {
            assert_eq!(
                largest_cache_mask(&[(32, FIRST), (96, SECOND)], FIRST | SECOND, one_domain),
                SECOND
            );
        }
    }

    #[test]
    fn a_single_largest_l3_domain_keeps_existing_selection() {
        let larger_cache = 0x0fff;
        let smaller_cache = 0xffff_0000;
        for one_domain in [false, true] {
            assert_eq!(
                largest_cache_mask(&[(96, larger_cache), (32, smaller_cache)], larger_cache | smaller_cache, one_domain),
                larger_cache
            );
        }
    }

    #[test]
    fn selected_l3_mask_is_limited_to_the_fastest_class() {
        let first = 0xffff;
        let fastest = 0x00ff;
        assert_eq!(largest_cache_mask(&[(96, first)], fastest, false), fastest);
    }

    #[test]
    fn no_l3_cache_data_returns_an_empty_mask() {
        assert_eq!(largest_cache_mask(&[], u64::MAX, false), 0);
    }

    #[test]
    fn a_cpu_of_two_equal_halves_is_split_whatever_the_order_it_is_told_in() {
        // A 5900X: two halves of 6 cores (12 processors).
        let (first, second) = (0xfff, 0xff_f000);
        for caches in [[(32, first), (32, second)], [(32, second), (32, first)]] {
            assert_eq!(halves(&caches, first | second), Some((first, second)));
        }
        // A 5950X.
        assert_eq!(halves(&[(32, SECOND), (32, FIRST)], FIRST | SECOND), Some((FIRST, SECOND)));
        // The same cache told twice.
        assert_eq!(halves(&[(32, first), (32, first), (32, second)], first | second), Some((first, second)));
    }

    #[test]
    fn any_other_cpu_is_not_split() {
        // An X3D part: one cache larger.
        assert_eq!(halves(&[(96, FIRST), (32, SECOND)], FIRST | SECOND), None);
        // One cache, four, none told.
        assert_eq!(halves(&[(32, FIRST)], FIRST), None);
        assert_eq!(halves(&[(16, 0xf), (16, 0xf0), (16, 0xf00), (16, 0xf000)], 0xffff), None);
        assert_eq!(halves(&[], FIRST | SECOND), None);
        // Two halves too small: eight processors each, or twelve with their second threads off.
        assert_eq!(halves(&[(32, 0xff), (32, 0xff00)], 0xffff), None);
        assert_eq!(halves(&[(32, 0x3f), (32, 0xfc0)], 0xfff), None);
        // The second one over slower cores only, or over too few of the fastest.
        assert_eq!(halves(&[(32, FIRST), (32, SECOND)], FIRST), None);
        assert_eq!(halves(&[(32, FIRST), (32, SECOND)], FIRST | 0xff_0000), None);
    }

    #[test]
    fn a_frame_worker_is_known_by_its_loop_and_its_group() {
        const WORKERS: (usize, usize) = (0x1000, 0x2000);
        let worker = |start: usize, function: usize, group: Option<u32>| {
            // (A group's number is the u32 at 10h; the u32 after it, how many workers it has, is not read.)
            let group = group.map(|number| [0u64, 0, u64::from(number) | 8 << 32]);
            let slot = [0usize, group.as_ref().map_or(0, |g| g.as_ptr() as usize), 0, 0, 0, 0, 0, 0];
            let record = [function, slot.as_ptr() as usize];
            // SAFETY: a record, a slot and a group as the title's.
            unsafe { frame_worker(WORKERS, start as *const c_void, record.as_ptr().cast()) }
        };
        assert!(worker(0x1000, 0x2000, Some(0)) && worker(0x1000, 0x2000, Some(1)));
        // The slow jobs' group and the sound's.
        assert!(!worker(0x1000, 0x2000, Some(2)) && !worker(0x1000, 0x2000, Some(3)));
        assert!(!worker(0x1000, 0x2000, None), "no group");
        assert!(!worker(0x1000, 0x2008, Some(0)), "another function");
        assert!(!worker(0x1008, 0x2000, Some(0)), "another start");
        // SAFETY: nothing is read: no record, and one without a slot.
        unsafe {
            assert!(!frame_worker(WORKERS, 0x1000 as *const c_void, std::ptr::null()));
            assert!(!frame_worker(WORKERS, 0x1000 as *const c_void, [0x2000usize, 0].as_ptr().cast()));
        }
    }
}
