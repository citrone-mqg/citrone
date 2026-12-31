//! Host pipelines are made by workers, from the start on: every pipeline
//! the list of an earlier run names ([`listed`], `super::created`) and
//! every one the title creates is queued at once, and the title is kept at
//! its menu until the queue is empty ([`holding_input`]), with the count
//! across the top of the picture ([`progress`]). Translating a shader and
//! the host driver's compile take from milliseconds to seconds each, and
//! the title draws with any of its 84,000 pipelines with no word before:
//! made at the first draw, each held the title's thread for its making
//! (one run: 1,050 first uses in 19 minutes of driving, 809 made by
//! title threads).
//!
//! A draw or dispatch whose pipeline is still not made (a first run has no
//! list, and the title creates its second batch 23 s before its world)
//! asks for it ahead of the queue and waits ([`ready`]).
//!
//! By default, a graphics pipeline made before any draw asked for it is released as
//! soon as it is made ([`Pending::make`]): what its making leaves is its
//! cached blob on disk (`super::blobs`), compiled if the host had none or
//! refused the one it had, and the first draw with it makes it again from
//! that blob, in milliseconds, on the thread that asks ([`claim`]). Kept
//! alive, each of the 95,000 held its own cache of the driver's code and
//! its SPIR-V in the host's memory for the whole run (11.7 GB resident in
//! one run, the size of the blobs on disk), for the few thousand a
//! session draws with. Set `keep_graphics_pipelines = on` or
//! `HLE_KEEP_GRAPHICS_PIPELINES=1` to retain those pipelines through first use.
//!
//! A compute pipeline is kept from its making on, as the title holds its
//! own: it creates each of its few thousand before its world. They are the
//! slowest to make again from a blob, a thread that dispatches with one not
//! made makes it itself, and a dispatch dropped meanwhile loses what later
//! passes and frames read ([`Pending::lasting`]). With `HLE_DEFER_CACHED_COMPUTE=1`
//! and a supported title watchdog, an existing cached compute pipeline is
//! loaded on first dispatch. Newly compiled compute pipelines stay resident.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Shader;
use super::host::{GraphicsState, HostPipeline};

/// What a card is drawn with: the performance counter's own drawing (`crate::overlay`'s), read a
/// second time here because it is private to the counter's modules.
#[allow(clippy::duplicate_mod)]
#[path = "../overlay/painted/canvas.rs"]
mod canvas;

/// What a host pipeline is made from, and the host pipeline once made.
pub(crate) struct Pending {
    shaders: Vec<Arc<Shader>>,
    pub(crate) graphics: Option<Arc<GraphicsState>>,
    queue_state: AtomicU8,
    /// The worker making it now, as its index plus one; 0 while no worker
    /// is ([`Queue::pop`] sets it, the worker clears it when done): whose
    /// priority a thread that waits for it raises ([`boost_maker`]).
    maker: AtomicU32,
    made: OnceLock<Option<HostPipeline>>,
    /// What identifies it across runs (shader containers and state).
    key: String,
    /// The frame a draw or dispatch first asked for it in ([`first_ask`]).
    asked: AtomicU64,
    /// It was made with nothing asking for it and released
    /// ([`Pending::make`]): the title's creation of it queues it no more
    /// ([`queue`]), the first draw or dispatch with it does.
    warmed: AtomicBool,
    /// Created by the title during its world's load (after the menu's hold,
    /// before the render phases): made and kept, since the world draws it
    /// within seconds ([`created`]).
    world: AtomicBool,
    /// Created by the title in play (after its render phases), warmed and
    /// released at the menu: made and kept now, ahead of its first draw
    /// (`HLE_PLAY_AHEAD`, [`created`]).
    ahead: AtomicBool,
    /// When its last making began (`crate::host::now_ms`, plus one; 0 never):
    /// a long wait for it is the making since then plus its time in the queue.
    make_began_ms: AtomicU64,
    /// Put back in the queue once because another worker was making the
    /// same host pipeline (`super::blobs::deferring`): the next time, the
    /// worker waits.
    put_back: AtomicBool,
    /// Draws and dispatches dropped while it was being made: how many, the
    /// first and the last frame ([`note_dropped`]).
    #[cfg(feature = "diagnostics")]
    dropped: Mutex<Option<(u64, u64, u64)>>,
    /// A budgeted wait already dropped a draw or dispatch with this
    /// pipeline: never budget-drop it again (`ready` waits in full), so a
    /// one-time draw unknown to [`Pending::lasting`] can only be lost once
    /// per pipeline, not forever (#335).
    dropped_once: AtomicBool,
    /// The quad mask variant of this one's pipeline ([`Pending::quad_of`]),
    /// made with its graphics state.
    base: Option<Arc<Pending>>,
}

// SAFETY: D3D12 objects are free-threaded; the graphics state (whose input
// elements point into its own names) is only read after creation.
unsafe impl Send for Pending {}
// SAFETY: as above.
unsafe impl Sync for Pending {}

impl Pending {
    pub(crate) fn new(shaders: Vec<Arc<Shader>>, graphics: Option<Arc<GraphicsState>>) -> Pending {
        let described = graphics.as_deref().map(GraphicsState::describe);
        Self::new_described(shaders, graphics, described.as_deref().unwrap_or(""))
    }

    pub(crate) fn new_described(
        shaders: Vec<Arc<Shader>>,
        graphics: Option<Arc<GraphicsState>>,
        described: &str,
    ) -> Pending {
        let key = key_of_described(shaders.iter().map(|s| (s.stage, s.hash.as_str())), described);
        Pending {
            shaders,
            graphics,
            queue_state: AtomicU8::new(NOT_QUEUED),
            maker: AtomicU32::new(0),
            made: OnceLock::new(),
            key,
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            world: AtomicBool::new(false),
            ahead: AtomicBool::new(false),
            make_began_ms: AtomicU64::new(0),
            put_back: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            dropped_once: AtomicBool::new(false),
            base: None,
        }
    }

    /// What the quad mask variant of `base`'s host pipeline is made from
    /// (`super::quad_pipeline`): the same shaders and graphics state, and a key
    /// of its own.
    pub(crate) fn quad_of(base: &Arc<Pending>) -> Pending {
        Pending {
            shaders: base.shaders.clone(),
            graphics: None,
            queue_state: AtomicU8::new(NOT_QUEUED),
            maker: AtomicU32::new(0),
            made: OnceLock::new(),
            key: quad_key(&base.key),
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            world: AtomicBool::new(false),
            ahead: AtomicBool::new(false),
            make_began_ms: AtomicU64::new(0),
            put_back: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            dropped_once: AtomicBool::new(false),
            base: Some(base.clone()),
        }
    }

    /// What identifies it across runs ([`key_of`]).
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    /// Makes the host pipeline, and keeps it if it is a compute pipeline,
    /// if a draw has asked for it or if it cannot be made (which is kept
    /// as the answer); a graphics pipeline nothing has asked for is
    /// released, its blob on disk, and stands as not queued again. That
    /// choice is made under the queue's lock, where a first ask queues it
    /// ([`start`]): an ask before the choice is seen by it, and one after
    /// finds the pipeline not queued.
    fn make(&self) {
        if self.made.get().is_some() {
            return;
        }
        let _in_group = InGroup::enter(self.group());
        // The driver's compiler crashed on this pipeline before: never made,
        // without waking a worker (amdxc64.dll+0x861b9f).
        if is_bad_key(&self.key) {
            SKIPPED_BAD.fetch_add(1, Ordering::Relaxed);
            tracing::warn!(pipeline = %self.key, shaders = ?self.shaders, "pipeline: not made, the driver's compiler crashed on it before (HLE_WARM_BAD=0: the list is unread)");
            let _ = self.made.set(None);
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
            return;
        }
        if let Some(why) = left_out(&self.shaders) {
            tracing::info!(pipeline = %self.key, reason = why, "pipeline: left out");
            let _ = self.made.set(None);
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
            return;
        }
        let host = || match &self.base {
            None => HostPipeline::new(&self.shaders, self.graphics.as_deref(), false),
            Some(base) => {
                let made = HostPipeline::new(&self.shaders, base.graphics.as_deref(), true);
                if let Some(p) = &made {
                    tracing::debug!(shaders = ?self.shaders, pixel_stage_added = p.quad_stage, "quad mask variant: made");
                    #[cfg(feature = "diagnostics")]
                    crate::draw::quad_variant_made(p.quad_stage);
                }
                made
            }
        };
        // A graphics pipeline nothing has asked for is made only for its
        // blob (released below), so not at all when its blob is there
        // already (`super::blobs::unless_on_disk`): at a start after the
        // first, the listed ones were all read and created from their blobs
        // and released again, 102,687 in 43 to 47 s of the menu's hold
        // (two runs: 17 GB of blobs read). A draw asking for it
        // since makes it now; one asking later finds it released.
        // Only defer a cached compute pipeline when dispatch is guaranteed to wait.
        // The heartbeat may not yet be installed when the first warm-up workers start.
        static DEFER_COMPUTE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
            std::env::var("HLE_DEFER_CACHED_COMPUTE").as_deref() == Ok("1")
        });
        // In resident mode an existing blob must still become a live D3D12
        // object during warmup, including for a quad-mask variant. Graphics
        // pipelines that draws asked for in earlier runs (`drawn-pipelines.txt`)
        // are also kept resident unless opted out or Windows commit headroom is low.
        let compute = self.computes();
        let defer_compute = compute && *DEFER_COMPUTE && HEARTBEAT.load(Ordering::Relaxed) != 0 && waits_for_all();
        let keep_drawn = !compute && keep_drawn_pipeline(&self.key);
        // Loading draw history for the first time can publish a commit pause.
        let commit_low = DRAWN_COMMIT_LOW.load(Ordering::Relaxed);
        // A quad mask variant is kept once made, under the same commit
        // guard as the drawn ones: the runs list a few hundred
        // (`super::created::note_quad`) and make them while the title is
        // held; released there, each was made again at its first draw, and
        // drawn whole with its base pipeline until then ([`ready`]), which
        // shows (dithered clouds flickering).
        let keep_quad = !compute && keeps_quad_variant(self.base.is_some(), commit_low);
        // One the title created during its world's load (`HLE_KEEP_WORLD_LOAD`)
        // is made and kept too, as if a draw had asked for it, under the same
        // commit guard as the drawn ones and the quad mask variants.
        // So is one the title created in play (`HLE_PLAY_AHEAD`, [`created`]).
        let world = !compute
            && kept_under_commit_guard(
                self.world.load(Ordering::Relaxed) || self.ahead.load(Ordering::Relaxed),
                commit_low,
            );
        let always_keep = (compute && !defer_compute) || keep_graphics_pipelines();
        let guarded = keep_drawn || keep_quad || world;
        let keep_resident = always_keep || kept_under_commit_guard(guarded, commit_low);
        let warming = self.needs_blob_only(keep_resident);
        // A pipeline made only for its blob, whose blob the warm manifest
        // names and is on disk, is passed over without being described
        // (`super::manifest`): no translation, no root signature.
        let expected = if warming { super::manifest::expected(&self.key) } else { None };
        let decision = super::manifest::warm_decision(
            super::manifest::mode(),
            warming,
            expected.is_some(),
            expected.as_deref().is_some_and(super::blobs::on_disk),
        );
        let skip = decision == super::manifest::Warm::Skip;
        let warmed = warm_or_make(
            skip,
            || {
                forget_described();
                let (made, passed) = super::blobs::unless_on_disk(warming, host);
                let name = super::blobs::take_last_name();
                let checked = match (decision, expected.as_deref()) {
                    (super::manifest::Warm::Verify, Some(expected)) => {
                        super::manifest::verified(&self.key, expected, name.as_deref())
                    }
                    _ => true,
                };
                if made.is_some() || passed {
                    super::manifest::note(&self.key, name, super::samplers::take_run_own());
                } else if !checked {
                    super::manifest::forget(&self.key);
                }
                (made, passed)
            },
            || self.release_if_unasked(keep_resident),
            || {
                forget_described();
                let made = host();
                if made.is_some() {
                    let name = super::blobs::take_last_name();
                    super::manifest::note(&self.key, name, super::samplers::take_run_own());
                }
                made
            },
        );
        // Put back in the queue (another worker is making the same host
        // pipeline): neither made nor failed, the worker queues it again.
        if super::blobs::put_back_now() {
            return;
        }
        // Passed over and released: only now is it not made.
        let (passed_over, skipped) = passed_over_counted(skip, warmed.is_none());
        if passed_over {
            super::blobs::PASSED_OVER.fetch_add(1, Ordering::Relaxed);
        }
        if skipped {
            super::manifest::SKIPPED.fetch_add(1, Ordering::Relaxed);
        }
        let Some(made) = warmed else {
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
            return;
        };
        // A worker or the progress thread can pause retention while the driver builds.
        // A draw that asked meanwhile still wins under the queue lock in release_if_unasked.
        // `HLE_GUARD_RECHECK=0` keeps the earlier rule: what was meant to be
        // kept when the build started is kept, and the headroom is sampled on
        // every 64th kept graphics pipeline of any kind.
        let recheck = guard_recheck_enabled();
        let keep_finished = if recheck {
            always_keep
                || (made.is_some()
                    && retain_built_graphics(guarded, &GUARDED_BUILDS, &DRAWN_COMMIT_LOW, refresh_drawn_commit_guard))
        } else {
            keep_resident
        };
        // What the recheck did (for testers' logs): a pipeline the earlier rule would have kept,
        // let go because the pause came while it was being built. A line at the 1st, 2nd, 4th, ...
        if recheck && keep_resident && !keep_finished && made.is_some() {
            let n = RECHECK_LET_GO.fetch_add(1, Ordering::Relaxed) + 1;
            if n.is_power_of_two() {
                tracing::info!(
                    let_go = n,
                    "pipelines: guard paused during the build; not kept, as the earlier rule would have (HLE_GUARD_RECHECK=0 to keep them)"
                );
            }
        }
        if made.is_none() || !self.release_if_unasked(keep_finished) {
            if world && keep_finished && made.is_some() {
                WORLD_LOAD_KEPT.fetch_add(1, Ordering::Relaxed);
            }
            let kept = if compute { &KEPT_COMPUTE } else { &KEPT_FOR_DRAWS };
            let prev = kept.fetch_add(u64::from(made.is_some()), Ordering::Relaxed);
            if !recheck && guarded && made.is_some() && (prev + 1).is_multiple_of(DRAWN_COMMIT_CHECK_STRIDE) {
                refresh_drawn_commit_guard();
            }
            let _ = self.made.set(made);
        } else {
            RELEASED.fetch_add(1, Ordering::Relaxed);
            drop(made);
        }
        {
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
        }
        #[cfg(feature = "diagnostics")]
        if let Some((count, first, last)) = self.dropped.lock().unwrap_or_else(|e| e.into_inner()).take() {
            tracing::debug!(
                count,
                first,
                last,
                shaders = %self.named(),
                "pipeline: made after draws or dispatches with it were dropped while it was being made"
            );
        }
    }

    /// Leaves a disk-warmed pipeline available to be queued by its first
    /// draw. An ask racing the warmup observes this change under QUEUE.
    pub(super) fn release_if_unasked(&self, keep_resident: bool) -> bool {
        if keep_resident {
            return false;
        }
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if self.asked.load(Ordering::Relaxed) != u64::MAX {
            return false;
        }
        self.warmed.store(true, Ordering::Relaxed);
        self.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
        true
    }

    pub(super) fn needs_blob_only(&self, keep_resident: bool) -> bool {
        !keep_resident && self.asked.load(Ordering::Relaxed) == u64::MAX
    }

    /// What its making is expected to cost the driver, for the order of the
    /// compute lane (`HLE_SLOWEST_FIRST`): the bytes of the title's programs
    /// it is made of. Known when it is queued, before any translation, and
    /// the same across a change to the translator; the driver's time follows
    /// the host code's size (rank correlation 0.71 and 0.82 over the compute
    /// sets of two cold runs, `HLE_PIPELINE_TIMES`), and that the title's.
    fn cost(&self) -> u64 {
        self.shaders.iter().map(|s| s.container.len() as u64).sum()
    }

    /// Whether it is a compute pipeline.
    fn computes(&self) -> bool {
        matches!(self.shaders.as_slice(), [only] if only.stage == "compute")
    }

    /// Whether it is one of the title's large programs ([`BIG_PROGRAM`]): a
    /// compute pipeline the driver takes seconds to compile, counted apart on
    /// the wait card ([`wait_card::card`]).
    fn big(&self) -> bool {
        self.computes() && self.cost() >= BIG_PROGRAM
    }

    /// Its kind for the wait card's counts and time left ([`Group`]).
    fn group(&self) -> Group {
        if self.computes() {
            if self.big() { Group::Large } else { Group::Compute }
        } else if self.shaders.iter().any(|s| s.stage == "mesh") {
            Group::Mesh
        } else {
            Group::Graphics
        }
    }

    /// What its making is reckoned in for the time left: a compute pipeline's
    /// bytes of title program ([`Pending::cost`]: the driver's time follows
    /// them), one for a graphics pipeline.
    fn units(&self) -> u64 {
        if self.computes() { self.cost().max(1) } else { 1 }
    }

    /// What the host driver compiles for it, one key per shader ([`Queue::pop`]):
    /// the shared container (never freed), and the low bit for a quad mask
    /// variant's pixel stage, which is a program of its own.
    fn stage_keys(&self) -> impl Iterator<Item = usize> + '_ {
        let quad = self.base.is_some();
        self.shaders
            .iter()
            .map(move |s| Arc::as_ptr(s) as usize | usize::from(quad && s.stage == "pixel"))
    }


    /// Whether what a draw or dispatch with it would have written can be
    /// lost for good when it is dropped ([`wait_lasting`]): a dispatch's
    /// results are read by later passes and frames, and the title's
    /// decoration bake draws its characters' skin once, while it loads.
    fn lasting(&self) -> bool {
        self.computes()
            || self.shaders.iter().any(|s| crate::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str()))
    }

    /// Its shaders with the title's names for them, from their containers
    /// (diagnostics).
    #[cfg(feature = "diagnostics")]
    fn named(&self) -> String {
        let named: Vec<String> = self
            .shaders
            .iter()
            .map(|s| format!("{} {} {}", s.stage, s.hash, entry_name(&s.container).unwrap_or("?")))
            .collect();
        named.join(", ")
    }
}

/// What identifies a title pipeline across runs: its shaders, by stage and
/// container hash, and a preformatted `GraphicsState::describe()` string.
pub(crate) fn key_of_described<'a>(
    shaders: impl Iterator<Item = (&'a str, &'a str)>,
    described: &str,
) -> String {
    let mut key = blake3::Hasher::new();
    for (stage, hash) in shaders {
        key.update(stage.as_bytes());
        key.update(hash.as_bytes());
    }
    key.update(described.as_bytes());
    key.finalize().to_hex()[..32].to_owned()
}

/// What identifies a title pipeline across runs: its shaders, by stage and
/// container hash, and all its graphics state holds.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn key_of<'a>(shaders: impl Iterator<Item = (&'a str, &'a str)>, graphics: Option<&GraphicsState>) -> String {
    let described = graphics.map(GraphicsState::describe);
    key_of_described(shaders, described.as_deref().unwrap_or(""))
}

/// The title's name of a shader (`PS_<name>_<hash>_Wrapped`), as its
/// container holds it (diagnostics).
#[cfg(feature = "diagnostics")]
fn entry_name(container: &[u8]) -> Option<&str> {
    const END: &[u8] = b"_Wrapped";
    let end = container.windows(END.len()).position(|w| w == END)? + END.len();
    let start = container[..end]
        .iter()
        .rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
        .map_or(0, |i| i + 1);
    std::str::from_utf8(&container[start..end]).ok()
}

/// A draw or dispatch with `p` was dropped while it was being made
/// (diagnostics): its first such drop is said at once, with the shaders'
/// names; how many there were, and in which frames, when it is made. (The
/// frame lines' counts of drops by reason cover one second in five.)
#[cfg(feature = "diagnostics")]
pub(crate) fn note_dropped(p: &Pending) {
    let frame = crate::frame::current();
    let mut dropped = p.dropped.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((count, _, last)) = dropped.as_mut() {
        *count += 1;
        *last = frame;
        return;
    }
    *dropped = Some((1, frame, frame));
    drop(dropped);
    tracing::debug!(
        frame,
        lasting = p.lasting(),
        shaders = %p.named(),
        "pipeline: a draw or dispatch dropped while it is being made (the first with this pipeline)"
    );
}

/// Why a pipeline has no host pipeline (diagnostics): its shaders that do
/// not translate, else "refused" or "being made"; `None` if it has one.
#[cfg(feature = "diagnostics")]
pub(crate) fn missing(p: &Pending) -> Option<String> {
    match p.made.get() {
        Some(Some(_)) => None,
        None => Some("being made".into()),
        Some(None) => {
            let failed: Vec<String> = p
                .shaders
                .iter()
                .filter(|s| matches!(s.translated.get(), Some(None)))
                .map(|s| format!("{} {}", s.stage, s.hash))
                .collect();
            Some(if failed.is_empty() {
                format!("refused {:?}", p.shaders)
            } else {
                failed.join(" + ")
            })
        }
    }
}

static KEEP_GRAPHICS_PIPELINES: OnceLock<bool> = OnceLock::new();

// The resident gameplay run reached about 65 GiB of process private commit.
// Warn about comparable workloads at startup without imposing a hard limit.
const STARTUP_COMMIT_HEADROOM_BYTES: u64 = 64 << 30;
const LOW_COMMIT_HEADROOM_BYTES: u64 = 8 << 30;
/// Stop retaining additional previously-drawn graphics pipelines once Windows
/// commit headroom drops below 4 GiB so 16-32 GiB PCs cannot OOM.
const DRAWN_LOW_COMMIT_HEADROOM_BYTES: u64 = 4 << 30;
const DRAWN_COMMIT_CHECK_STRIDE: u64 = 64;
const COMMIT_SAMPLE_INTERVAL: Duration = Duration::from_secs(30);

static GUARDED_BUILDS: AtomicU64 = AtomicU64::new(0);
static DRAWN_COMMIT_LOW: AtomicBool = AtomicBool::new(false);
static DRAWN_COMMIT_WARNED: AtomicBool = AtomicBool::new(false);
/// Guarded pipelines `HLE_GUARD_RECHECK` let go that the earlier rule would have kept.
static RECHECK_LET_GO: AtomicU64 = AtomicU64::new(0);

fn parse_keep_drawn_pipelines(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

fn keep_drawn_pipelines_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        // The same reading as the preload run's own check (`preload_asked`),
        // so `HLE_PRELOAD=0 ` (cmd keeps the space) is a normal run here too.
        let preload = preload_asked(std::env::var("HLE_PRELOAD").ok().as_deref());
        !preload && parse_keep_drawn_pipelines(std::env::var("HLE_KEEP_DRAWN_PIPELINES").ok().as_deref())
    })
}

fn drawn_commit_headroom_low(headroom_bytes: u64) -> bool {
    headroom_bytes < DRAWN_LOW_COMMIT_HEADROOM_BYTES
}

/// Count only candidates subject to the commit guard. An ordinary draw on every
/// stride boundary of the overall graphics counter used to suppress every sample.
fn retain_built_graphics(
    guarded: bool,
    builds: &AtomicU64,
    low: &AtomicBool,
    refresh: impl FnOnce(),
) -> bool {
    if !guarded || low.load(Ordering::Relaxed) {
        return false;
    }
    let previous = builds.fetch_add(1, Ordering::Relaxed);
    if previous % DRAWN_COMMIT_CHECK_STRIDE == DRAWN_COMMIT_CHECK_STRIDE - 1 {
        refresh();
    }
    !low.load(Ordering::Relaxed)
}

/// `HLE_GUARD_RECHECK` (on unless `0`/`off`/`false`/`no`): a guarded
/// pipeline (drawn before, quad mask variant, world load) reads the commit
/// pause again when its build finishes, and the headroom is sampled on every
/// 64th guarded completion rather than every 64th kept graphics pipeline.
fn parse_guard_recheck(value: Option<&str>) -> bool {
    parse_keep_drawn_pipelines(value)
}

fn guard_recheck_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        let on = parse_guard_recheck(std::env::var("HLE_GUARD_RECHECK").ok().as_deref());
        tracing::info!(guard_recheck = on, "pipelines: commit guard rechecked at completion (HLE_GUARD_RECHECK)");
        on
    })
}

fn refresh_drawn_commit_guard() {
    if DRAWN_COMMIT_LOW.load(Ordering::Relaxed) {
        return;
    }
    if let Some(commit) = SystemCommit::sample()
        && drawn_commit_headroom_low(commit.headroom())
    {
        DRAWN_COMMIT_LOW.store(true, Ordering::Relaxed);
        if !DRAWN_COMMIT_WARNED.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                used_mib = commit.used >> 20,
                limit_mib = commit.limit >> 20,
                headroom_mib = commit.headroom() >> 20,
                floor_mib = DRAWN_LOW_COMMIT_HEADROOM_BYTES >> 20,
                "pipelines: Windows commit headroom fell below 4 GiB; pausing drawn-pipeline and quad mask variant retention to avoid OOM"
            );
        }
    }
}

fn drawn_before(key: &str) -> bool {
    static DRAWN: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    DRAWN
        .get_or_init(|| {
            refresh_drawn_commit_guard();
            let drawn = super::created::drawn();
            tracing::info!(
                count = drawn.len(),
                "pipelines: graphics pipelines draws asked for in earlier runs are kept resident (HLE_KEEP_DRAWN_PIPELINES=0 to disable)"
            );
            drawn
        })
        .contains(key)
}

/// The host pipeline [`Pending::make`] ends with for a pipeline, or `None`
/// if it was passed over for its blob and released ([`Pending::release_if_unasked`]).
///
/// `skip`: the warm manifest passes it over (`super::manifest::Warm::Skip`)
/// without describing it; otherwise `describe` makes it, loads it or passes
/// it over for its blob on disk (`super::blobs::unless_on_disk`), returning
/// what it made and whether it passed it over. Passed over either way, it is
/// released only if nothing asked for it meanwhile: the warming decision was
/// taken before (`Pending::needs_blob_only`), and a draw that asked since
/// then, under the queue's lock, makes `release` refuse, so the pipeline is
/// made here (`host`) rather than left unmade for a draw waiting for it.
fn warm_or_make<T>(
    skip: bool,
    describe: impl FnOnce() -> (Option<T>, bool),
    release: impl FnOnce() -> bool,
    host: impl FnOnce() -> Option<T>,
) -> Option<Option<T>> {
    let (made, passed) = if skip { (None, true) } else { describe() };
    if !passed {
        return Some(made);
    }
    if release() {
        return None;
    }
    Some(host())
}

/// Which counters a pipeline [`warm_or_make`] passed over adds to:
/// `super::blobs::PASSED_OVER`, and `super::manifest::SKIPPED` when the warm
/// manifest passed it over (`skip`). Neither unless it was `released`: one a
/// draw asked for meanwhile is made after all, and is counted as made.
fn passed_over_counted(skip: bool, released: bool) -> (bool, bool) {
    (released, released && skip)
}

/// Forgets what this thread's last description left for the warm manifest
/// (`super::blobs::take_last_name`, `super::samplers::take_run_own`), before
/// [`Pending::make`] describes a pipeline: what it notes is that pipeline's.
fn forget_described() {
    let _ = super::blobs::take_last_name();
    let _ = super::samplers::take_run_own();
}

/// Whether a quad mask variant is kept resident once made: yes, unless the
/// Windows commit headroom fell below the drawn-pipeline floor
/// ([`refresh_drawn_commit_guard`]), which pauses this retention as it does
/// the drawn pipelines'.
fn keeps_quad_variant(is_quad_variant: bool, commit_low: bool) -> bool {
    kept_under_commit_guard(is_quad_variant, commit_low)
}

/// Whether a pipeline `wanted` resident is kept: not while the Windows
/// commit headroom is below the drawn-pipeline floor
/// ([`refresh_drawn_commit_guard`]). The one guard of the quad mask variants
/// ([`keeps_quad_variant`]) and of the world's load (`HLE_KEEP_WORLD_LOAD`,
/// [`world_load_may_mark`]).
fn kept_under_commit_guard(wanted: bool, commit_low: bool) -> bool {
    wanted && !commit_low
}

fn keep_drawn_pipeline(key: &str) -> bool {
    keep_drawn_pipelines_enabled() && !DRAWN_COMMIT_LOW.load(Ordering::Relaxed) && drawn_before(key)
}

/// Sets the startup policy before any host pipelines are created.
pub fn configure_graphics_pipeline_residency(keep: bool) {
    if KEEP_GRAPHICS_PIPELINES.set(keep).is_ok() {
        tracing::info!(keep_graphics_pipelines = keep, "pipelines: graphics pipeline residency");
        if keep {
            if let Some(commit) = SystemCommit::sample() {
                commit.report(STARTUP_COMMIT_HEADROOM_BYTES, "startup");
            } else {
                tracing::warn!("resident graphics pipelines: could not read Windows system commit");
            }
        }
    }
}

fn keep_graphics_pipelines() -> bool {
    KEEP_GRAPHICS_PIPELINES.get().copied().unwrap_or(false)
}

struct SystemCommit {
    used: u64,
    limit: u64,
}

impl SystemCommit {
    fn sample() -> Option<Self> {
        let (used, limit) = crate::host::system_commit()?;
        Some(Self { used, limit })
    }

    fn headroom(&self) -> u64 {
        self.limit.saturating_sub(self.used)
    }

    fn report(&self, threshold: u64, phase: &str) {
        let used_mib = self.used >> 20;
        let limit_mib = self.limit >> 20;
        let headroom_mib = self.headroom() >> 20;
        if self.headroom() < threshold {
            tracing::warn!(
                phase, used_mib, limit_mib, headroom_mib,
                warning_below_mib = threshold >> 20,
                "resident graphics pipelines: Windows commit headroom is low. Close other apps, check the Windows page file, or disable pipeline retention and restart."
            );
        } else {
            tracing::info!(phase, used_mib, limit_mib, headroom_mib, "resident graphics pipelines: Windows system commit");
        }
    }
}

/// Graphics pipelines kept for draws, including those retained at warmup, compute
/// pipelines (all kept), and the graphics pipelines released as soon as
/// made because nothing had asked ([`Pending::make`]).
static KEPT_FOR_DRAWS: AtomicU64 = AtomicU64::new(0);
static KEPT_COMPUTE: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);

/// Signalled whenever a worker has made a pipeline.
static DONE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// Waiting allowed per title frame, over all threads.
const WAIT_BUDGET: Duration = Duration::from_millis(500);

/// Pipelines queued and not made yet.
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Pipelines queued and not made yet (for the frame line).
pub(crate) fn waiting() -> u64 {
    WAITING.load(Ordering::Relaxed)
}

/// `p`'s host pipeline if it is made: asks for nothing, waits for nothing.
pub(crate) fn made(p: &Pending) -> Option<&HostPipeline> {
    p.made.get()?.as_ref()
}

/// The host pipeline if it is made (or is made within the frame's budget);
/// queues it on first use.
pub(crate) fn ready(p: &Arc<Pending>) -> Option<&HostPipeline> {
    let frame = crate::frame::current();
    if p.asked.load(Ordering::Relaxed) == u64::MAX
        && p.asked.compare_exchange(u64::MAX, frame, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    {
        if let Some(base) = &p.base {
            // The next start makes the variant with its pipeline ([`listed`]).
            super::created::note_quad(&base.key);
        }
        if !p.computes() {
            // The next start keeps it resident once made ([`drawn_before`]).
            super::created::note_drawn(&p.key);
        }
        if p.ahead.load(Ordering::Relaxed) {
            note_play_ahead_asked(p.made.get().is_some());
        }
    }
    if p.made.get().is_none() {
        start(p, REQUESTED);
        match budgeted_wait(
            p.lasting(),
            p.base.is_some(),
            p.dropped_once.load(Ordering::Relaxed),
            pipeline_wait_budget(),
            quad_variant_waits(),
        ) {
            BudgetedWait::SkipQuadVariant => {
                // `quad_mask` variant: `draw::State::quad_pipeline` seamlessly falls
                // back to the already-compiled `base` pipeline while workers compile
                // this variant in the background. Spend 0 ms of the frame's wait
                // budget so normal pipelines keep the full budget.
            }
            BudgetedWait::Wait(budget) => {
                wait_budgeted(p, frame, budget);
                if p.made.get().is_none() {
                    // This pipeline has now lost a draw to the budget once;
                    // the next ask waits in full (below), so an unknown
                    // one-time draw can only be lost once, never forever.
                    p.dropped_once.store(true, Ordering::Relaxed);
                }
            }
            BudgetedWait::DefaultPath => {
                if waits_for_all() {
                    // Keep synchronous waits for every compute and skin-bake
                    // pipeline (`lasting()`) and during initial world load
                    // (`!PHASES_DONE` or `< 120` gameplay frames). Once in
                    // gameplay, non-lasting graphics pipelines skip their draws
                    // while they are made (one frame only with
                    // `HLE_ASYNC_PIPELINES=once`) so background workers make them
                    // without multi-second driving stalls.
                    // `HLE_ASYNC_PIPELINES=0` keeps every wait (as
                    // before PR #2673), and each skip is counted in the log.
                    let mode = async_pipelines();
                    let async_ok = mode != AsyncPipelines::Off
                        && should_skip_wait_in_play(
                            p.lasting(),
                            world_loaded(),
                            p.dropped_once.load(Ordering::Relaxed),
                            mode == AsyncPipelines::Repeat,
                        );
                    if async_ok {
                        note_skipped_wait();
                        p.dropped_once.store(true, Ordering::Relaxed);
                    } else {
                        wait_for(p, frame);
                    }
                } else {
                    wait(p, frame);
                    if p.made.get().is_none() && p.lasting() && p.asked.load(Ordering::Relaxed) == frame {
                        wait_lasting(p, frame);
                    }
                }
            }
        }
    }
    p.made.get()?.as_ref()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BudgetedWait {
    SkipQuadVariant,
    Wait(Duration),
    DefaultPath,
}

/// A quad mask variant that is not lasting is never waited for unless
/// `HLE_QUAD_VARIANT_WAIT=1` ([`quad_variant_waits`]), with or without a
/// wait budget: its draw has the base pipeline meanwhile
/// (`draw::State::quad_pipeline`). A lasting one (its pixel program bakes
/// into a target kept across frames) keeps the default wait: drawn whole
/// there, the pixels the mask leaves out would stay.
fn budgeted_wait(
    lasting: bool,
    is_quad_variant: bool,
    dropped_once: bool,
    budget: Option<Duration>,
    quad_variant_waits: bool,
) -> BudgetedWait {
    if lasting {
        return BudgetedWait::DefaultPath;
    }
    if is_quad_variant && !quad_variant_waits {
        return BudgetedWait::SkipQuadVariant;
    }
    match budget {
        Some(_) if !lasting && is_quad_variant => BudgetedWait::SkipQuadVariant,
        Some(d) if !lasting && !dropped_once => BudgetedWait::Wait(d),
        _ => BudgetedWait::DefaultPath,
    }
}

/// Whether a draw waits for its quad mask variant (`Pending::quad_of`)
/// being made, `HLE_QUAD_VARIANT_WAIT=1` (the earlier behaviour). By
/// default it does not: a variant not made yet is made on the thread that
/// waits for it, the title's, a graphics compile of up to 2.7 s in one run
/// at sea with the whole frame held. Drawn with its base pipeline meanwhile,
/// the draw covers the pixels the mask would leave out, for the frames until
/// the workers have made the variant.
fn quad_variant_waits() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("HLE_QUAD_VARIANT_WAIT").as_deref() == Ok("1");
        if on {
            tracing::info!("pipelines: draws wait for their quad mask variant being made (HLE_QUAD_VARIANT_WAIT)");
        }
        on
    })
}

fn parse_wait_budget(raw: Option<&str>) -> Option<Duration> {
    let ms = raw?.trim().parse::<u64>().ok()?;
    (ms > 0).then(|| Duration::from_millis(ms))
}

/// Opt-in per-frame wait budget (`HLE_PIPELINE_WAIT_MS=<ms>`) for
/// non-lasting graphics pipelines. Unset or 0 keeps the default wait path.
fn pipeline_wait_budget() -> Option<Duration> {
    static BUDGET: OnceLock<Option<Duration>> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let budget = parse_wait_budget(std::env::var("HLE_PIPELINE_WAIT_MS").ok().as_deref());
        if let Some(d) = budget {
            tracing::info!(
                budget_ms = d.as_millis() as u64,
                "pipelines: graphics pipelines use opt-in per-frame wait budget (HLE_PIPELINE_WAIT_MS)"
            );
        }
        budget
    })
}

/// Gameplay frames (>= 500 draws) rendered in the current world. Once a world
/// has finished loading (120 gameplay frames), non-lasting graphics pipelines
/// build asynchronously on background workers. Returning to a menu/loading
/// screen (3 consecutive <500-draw windows) resets the counter so a newly
/// loaded world/mission gets synchronous first-frame waits again.
static GAMEPLAY_FRAMES: AtomicU64 = AtomicU64::new(0);
static NON_GAMEPLAY_WINDOWS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn note_gameplay_frames(frames: u64) {
    NON_GAMEPLAY_WINDOWS.store(0, Ordering::Relaxed);
    GAMEPLAY_FRAMES.fetch_add(frames, Ordering::Relaxed);
    if world_loaded() {
        crate::turns::playing(true);
        crate::turns::world_drawn(true);
    }
}

pub(crate) fn note_non_gameplay_window() {
    // (From the first such window on: what a load compiles needs every processor.)
    crate::turns::world_drawn(false);
    if NON_GAMEPLAY_WINDOWS.fetch_add(1, Ordering::Relaxed) + 1 >= 3 {
        GAMEPLAY_FRAMES.store(0, Ordering::Relaxed);
        crate::turns::playing(false);
    }
}

pub(crate) fn world_loaded() -> bool {
    PHASES_DONE.load(Ordering::Relaxed) && GAMEPLAY_FRAMES.load(Ordering::Relaxed) >= 120
}

/// `HLE_ASYNC_PIPELINES`: unset (or anything else) repeated skips while a
/// pipeline is made, after the world is loaded: with one skip only, the next
/// frame waited for the whole making, up to 1.3 s on a mesh pipeline drawn for
/// the first time (5 such freezes in a run, none with repeated skips);
/// `once` one skipped wait a pipeline (PR #2673's default); `0`/`off`/`false`/
/// `no` every wait kept, as before PR #2673 (each fix can be turned off alone).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AsyncPipelines {
    Off,
    Once,
    Repeat,
}

fn async_pipelines_from(value: Option<&str>) -> AsyncPipelines {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("once") => AsyncPipelines::Once,
        Some("0" | "false" | "no" | "off") => AsyncPipelines::Off,
        _ => AsyncPipelines::Repeat,
    }
}

fn async_pipelines() -> AsyncPipelines {
    static MODE: OnceLock<AsyncPipelines> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = async_pipelines_from(std::env::var("HLE_ASYNC_PIPELINES").ok().as_deref());
        tracing::info!(?mode, "pipelines: waits in play after the world is loaded (HLE_ASYNC_PIPELINES)");
        mode
    })
}

/// Counts the waits skipped in play, said in the log at the 1st, 2nd, 4th,
/// 8th, ... skip.
fn note_skipped_wait() {
    static SKIPPED: AtomicU64 = AtomicU64::new(0);
    let n = SKIPPED.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::info!("pipelines: {n} waits in play skipped for a frame while the pipeline was made (HLE_ASYNC_PIPELINES)");
    }
}

fn should_skip_wait_in_play(lasting: bool, loaded: bool, dropped_once: bool, repeat_opt_in: bool) -> bool {
    !lasting && loaded && (repeat_opt_in || !dropped_once)
}

#[cfg(test)]
mod world_load_tests {
    use super::{
        GAMEPLAY_FRAMES, NON_GAMEPLAY_WINDOWS, PHASES_DONE, note_gameplay_frames, note_non_gameplay_window,
        should_skip_wait_in_play, world_loaded,
    };
    use std::sync::{Mutex, atomic::Ordering};

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    struct ResetGuard {
        prev_frames: u64,
        prev_non_gp: u64,
        prev_phases: bool,
    }

    impl Drop for ResetGuard {
        fn drop(&mut self) {
            GAMEPLAY_FRAMES.store(self.prev_frames, Ordering::Relaxed);
            NON_GAMEPLAY_WINDOWS.store(self.prev_non_gp, Ordering::Relaxed);
            PHASES_DONE.store(self.prev_phases, Ordering::Relaxed);
        }
    }

    #[test]
    fn world_loaded_resets_across_menu_and_world_reload() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _guard = ResetGuard {
            prev_frames: GAMEPLAY_FRAMES.swap(0, Ordering::Relaxed),
            prev_non_gp: NON_GAMEPLAY_WINDOWS.swap(0, Ordering::Relaxed),
            prev_phases: PHASES_DONE.swap(false, Ordering::Relaxed),
        };

        // Even >=120 high-draw frames before PHASES_DONE must not unlock async skips.
        note_gameplay_frames(150);
        assert!(!world_loaded());

        PHASES_DONE.store(true, Ordering::Relaxed);
        assert!(world_loaded());

        note_non_gameplay_window();
        note_non_gameplay_window();
        assert!(world_loaded());
        note_non_gameplay_window();
        assert!(!world_loaded());

        note_gameplay_frames(60);
        assert!(!world_loaded());
        note_gameplay_frames(60);
        assert!(world_loaded());
    }

    #[test]
    fn pending_non_lasting_pipeline_bounds_drops_unless_opted_in() {
        assert!(!should_skip_wait_in_play(false, false, false, false));
        assert!(!should_skip_wait_in_play(true, true, false, true));
        // `once`: bounded to first miss (dropped_once == false), waits on second use.
        assert!(should_skip_wait_in_play(false, true, false, false));
        assert!(!should_skip_wait_in_play(false, true, true, false));
        // Default (repeat): allows repeated async misses while pending.
        assert!(should_skip_wait_in_play(false, true, true, true));
    }

    #[test]
    fn the_switch_reads_off_once_and_repeat() {
        use super::{AsyncPipelines, async_pipelines_from};
        assert_eq!(async_pipelines_from(None), AsyncPipelines::Repeat);
        assert_eq!(async_pipelines_from(Some("")), AsyncPipelines::Repeat);
        assert_eq!(async_pipelines_from(Some(" Once ")), AsyncPipelines::Once);
        assert_eq!(async_pipelines_from(Some(" 0 ")), AsyncPipelines::Off);
        assert_eq!(async_pipelines_from(Some("OFF")), AsyncPipelines::Off);
        assert_eq!(async_pipelines_from(Some("1")), AsyncPipelines::Repeat);
        assert_eq!(async_pipelines_from(Some("on")), AsyncPipelines::Repeat);
    }

    /// `HLE_PLAY_AHEAD` is on unless turned off; one made ahead is queued
    /// even though it was warmed and released at the menu; the making's own
    /// time is told from when it began.
    #[test]
    fn play_ahead_reads_on_by_default_and_queues_a_warmed_one() {
        use super::{making_ms, parse_play_ahead, queue_skips_warmed};
        assert!(parse_play_ahead(None));
        assert!(parse_play_ahead(Some("1")));
        assert!(!parse_play_ahead(Some(" 0 ")));
        assert!(!parse_play_ahead(Some("Off")));
        assert!(queue_skips_warmed(true, false));
        assert!(!queue_skips_warmed(true, true));
        assert_eq!(making_ms(0, 500), 0);
        assert_eq!(making_ms(101, 350), 250);
    }
}

/// Whether a draw or dispatch whose pipeline is being made waits for it,
/// however long that takes: nothing is dropped for a pipeline that is
/// being made. On where the title's watchdog can be fed
/// ([`feed_watchdog_at`]: this build of the title); otherwise the frame's
/// budget ([`wait`]) and the waits past it ([`wait_lasting`]).
///
/// Two cold runs dropped the first frames of work the title
/// sets up once and then carries from frame to frame (hair strands, the
/// sky's and the lights' caches), and stayed wrong minutes after every
/// pipeline was made (hair broken, the scene darker); a warm run,
/// same build, dropped almost nothing and was right. A warm run's late
/// pipeline is rare (18 first drops in all of it) and costs one load or
/// compile (a tenth of a second mostly; graphics ones are made on the
/// waiting thread), so it is waited for too.
fn waits_for_all() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = HEARTBEAT.load(Ordering::Relaxed) != 0;
        tracing::info!(
            on,
            "pipelines: draws and dispatches wait for every pipeline being made, however long (where the title's \
             watchdog is fed)"
        );
        on
    })
}

/// The title's watchdog heartbeat (0: not known for this build).
static HEARTBEAT: AtomicUsize = AtomicUsize::new(0);

/// The title's watchdog heartbeat is at `at` (`hle_loader::watchdog_heartbeat`).
pub(crate) fn feed_watchdog_at(at: usize) {
    HEARTBEAT.store(at, Ordering::Relaxed);
    feeder();
}

/// Whether the watchdog is fed for the whole run and not only while a title
/// thread waits for a pipeline: with GPU-based validation on
/// (`HLE_D3D12_GBV` with the debug layer; [`crate::host::d3d12_gbv_on`]). Validation
/// patches every shader, a pipeline's first use then takes a third of a
/// second to a second with no title thread in [`wait_for`], and the
/// world's first frame outlasts the watchdog's 30 seconds (one run
/// was ended by the watchdog). A frame's time under validation
/// says nothing the watchdog should judge.
fn feeds_always() -> bool {
    crate::host::d3d12_gbv_on()
}

/// Title threads waiting in [`wait_for`] now.
static IN_WAIT: AtomicU64 = AtomicU64::new(0);

/// A stretch of time in which title threads waited for pipelines
/// ([`wait_for`]), from the first wait to the last one's end with less
/// than a second between waits.
struct Episode {
    began: Instant,
    frame: u64,
    /// Library loads and compiles so far when it began, and those made by
    /// title threads ([`MADE_HERE`]).
    made: u64,
    here: u64,
    waits: u64,
    longest: Duration,
    /// When the last wait ended (`None` while one is under way).
    ended: Option<Instant>,
    /// When it was last said while under way ([`tell_episode`]).
    told: Option<Instant>,
}

static EPISODE: Mutex<Option<Episode>> = Mutex::new(None);

/// Library loads and compiles so far.
fn made_so_far() -> u64 {
    super::blobs::MADE.load(Ordering::Relaxed) + super::blobs::LOADED.load(Ordering::Relaxed)
}

/// Episodes under a second, and their milliseconds (said in the
/// "host pipelines: all made" line).
static SHORT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Every microsecond a title thread spent in a pipeline wait scope, sampled
/// or not, including time in a compile past the frame's budget. Sequential
/// waits for one draw add up; the scopes do not nest.
static BLOCKED_US: AtomicU64 = AtomicU64::new(0);

/// [`BLOCKED_US`] in ms, for the log.
fn blocked_ms() -> f64 {
    BLOCKED_US.load(Ordering::Relaxed) as f64 / 1e3
}

/// Waits for `p` until it is made: on this thread if no worker has taken
/// it, else until the worker is done. The watchdog is fed meanwhile
/// ([`feeder`]).
///
/// A compute pipeline is made here too, not put at the front of the queue
/// for a worker: in one cold run a thread that waited hid the title's next
/// dispatch, so one pipeline was made at a time (240 compute
/// pipelines, one or two in flight, 7 of the 8 workers idle). With every
/// pipeline queued at creation ([`created`]) the workers are all busy, and
/// a pipeline put at the front waited for one of them to come free; made
/// here, the title's next need is a compiler of its own beside the
/// workers. (The budgeted waits leave compute to the workers: a compile
/// can take many seconds, and those waits can end.)
fn wait_for(p: &Arc<Pending>, frame: u64) {
    let _zone = hle_tracy::zone!("pipeline: wait until made");
    feeder();
    if IN_WAIT.fetch_add(1, Ordering::Relaxed) == 0 {
        let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
        match episode.as_mut() {
            Some(e) => e.ended = None,
            None => {
                *episode = Some(Episode {
                    began: Instant::now(),
                    frame,
                    made: made_so_far(),
                    here: MADE_HERE.load(Ordering::Relaxed),
                    waits: 0,
                    longest: Duration::ZERO,
                    ended: None,
                    told: None,
                })
            }
        }
    }
    let started = Instant::now();
    let here = claim(p);
    if here {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineMake, frame);
        make_here(p);
    } else {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineWait, frame);
        // A worker took it ([`claim`] saw it taken, and [`Queue::pop`] set
        // its maker under the same lock): it runs below normal, this thread
        // does not, so it is raised for as long as it makes it.
        boost_maker(p);
        let (lock, done) = &DONE;
        let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut said = Duration::from_secs(60);
        while p.made.get().is_none() {
            held = done.wait_timeout(held, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
            if started.elapsed() >= said {
                said *= 2;
                tracing::warn!(
                    s = started.elapsed().as_secs(),
                    being_made = waiting(),
                    shaders = ?p.shaders,
                    "pipeline: a draw or dispatch is still waiting for it"
                );
            }
        }
    }
    let waited = started.elapsed();
    BLOCKED_US.fetch_add(waited.as_micros() as u64, Ordering::Relaxed);
    if long_in_play(waited, holding_input()) {
        // Said for the first 16 and then at each power of two: which pipeline
        // a frame of the world stood for, and whether this thread made it.
        static SAID: AtomicU64 = AtomicU64::new(0);
        let nth = SAID.fetch_add(1, Ordering::Relaxed) + 1;
        if nth <= 16 || nth.is_power_of_two() {
            let (from_blob, compiled) = super::blobs::in_play_counts();
            tracing::info!(
                ms = waited.as_millis() as u64,
                // Its making alone (the rest of `ms` it stood in the queue or
                // behind the worker's priority), and whether it was made ahead.
                make_ms = making_ms(p.make_began_ms.load(Ordering::Relaxed), crate::host::now_ms()),
                ahead = p.ahead.load(Ordering::Relaxed),
                made_by_this_thread = here,
                compute = p.computes(),
                lasting = p.lasting(),
                shaders = ?p.shaders,
                nth,
                frame,
                pso = %p.key(),
                quad = p.base.is_some(),
                base_pso = p.base.as_ref().map(|base| base.key()),
                created_in_play = from_blob.n + compiled.n,
                created_in_play_from_blob = from_blob.n,
                from_blob_driver_ms = format_args!("{:.1}", from_blob.total_ms),
                from_blob_longest_ms = format_args!("{:.1}", from_blob.longest_ms),
                created_in_play_compiled = compiled.n,
                compiled_driver_ms = format_args!("{:.1}", compiled.total_ms),
                compiled_longest_ms = format_args!("{:.1}", compiled.longest_ms),
                blocked_ms_total = format_args!("{:.3}", blocked_ms()),
                "pipeline: a draw or dispatch waited for its pipeline in play"
            );
        }
    }
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = episode.as_mut() {
        e.waits += 1;
        e.longest = e.longest.max(waited);
        if IN_WAIT.fetch_sub(1, Ordering::Relaxed) == 1 {
            e.ended = Some(Instant::now());
        }
    } else {
        IN_WAIT.fetch_sub(1, Ordering::Relaxed);
    }
}

/// How long the making that began at `began` (`make_began_ms`) has taken by
/// `now`, in ms; 0 when none began.
fn making_ms(began: u64, now: u64) -> u64 {
    if began == 0 { 0 } else { now.saturating_sub(began - 1) }
}

/// A wait for a pipeline long enough to be seen as a hitch.
const LONG_WAIT: Duration = Duration::from_millis(250);

/// Whether a wait of `waited` is said in the log ([`wait_for`]): a long one
/// once the title has its input (while it is held at its menu every draw
/// waits for the pipelines being made, and the count across the top says so).
fn long_in_play(waited: Duration, holding: bool) -> bool {
    !holding && waited >= LONG_WAIT
}

/// Ends the episode if no wait is under way and the last ended a second
/// ago or more: said in a line if it took a second or more.
fn end_episode() {
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_ref() else { return };
    let Some(ended) = e.ended else { return };
    if IN_WAIT.load(Ordering::Relaxed) != 0 || ended.elapsed() < Duration::from_secs(1) {
        return;
    }
    let took = ended.duration_since(e.began);
    if took >= Duration::from_secs(1) {
        let (from_blob, compiled) = super::blobs::in_play_counts();
        tracing::debug!(
            frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
            first_frame = e.frame,
            s = format_args!("{:.1}", took.as_secs_f64()),
            pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
            created_in_play = from_blob.n + compiled.n,
            created_in_play_from_blob = from_blob.n,
            from_blob_driver_ms = format_args!("{:.1}", from_blob.total_ms),
            from_blob_longest_ms = format_args!("{:.1}", from_blob.longest_ms),
            created_in_play_compiled = compiled.n,
            compiled_driver_ms = format_args!("{:.1}", compiled.total_ms),
            compiled_longest_ms = format_args!("{:.1}", compiled.longest_ms),
            blocked_ms_total = format_args!("{:.3}", blocked_ms()),
            waits = e.waits,
            longest_s = format_args!("{:.1}", e.longest.as_secs_f64()),
            still_being_made = waiting(),
            "pipelines: title threads waited for pipelines being made"
        );
    } else {
        SHORT[0].fetch_add(1, Ordering::Relaxed);
        SHORT[1].fetch_add(took.as_millis() as u64, Ordering::Relaxed);
    }
    *episode = None;
}

/// Says an episode under way every 30 s (its end is said by
/// [`end_episode`]; in one run it never ended, and no single wait reached
/// the minute that [`wait_for`] warns at): how long so far, the pipelines
/// made meanwhile (by anyone: loaded or compiled), and who is making what.
fn tell_episode() {
    const EVERY: Duration = Duration::from_secs(30);
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_mut() else { return };
    if e.told.unwrap_or(e.began).elapsed() < EVERY {
        return;
    }
    e.told = Some(Instant::now());
    let workers = WORKERS.load(Ordering::Relaxed);
    let busy = BUSY.load(Ordering::Relaxed);
    tracing::debug!(
        s = e.began.elapsed().as_secs(),
        first_frame = e.frame,
        frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
        pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
        made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
        waits_ended = e.waits,
        title_threads_waiting = IN_WAIT.load(Ordering::Relaxed),
        title_threads_making = HERE_NOW.load(Ordering::Relaxed),
        workers_making = busy,
        workers_idle = workers.saturating_sub(busy),
        being_made = waiting(),
        "pipelines: title threads are waiting for pipelines being made (every 30 s while it lasts)"
    );
}

/// Starts, once, the thread that feeds the title's watchdog twice a second
/// while pipelines are queued or being made ([`WAITING`]) or a title thread
/// waits for one, or all the time ([`feeds_always`]) (its heartbeat changes,
/// as when the title advances: the watchdog ends the title after 30 seconds
/// without a change), and ends the wait episodes ([`end_episode`]).
///
/// While the queue is not empty, and not only while a title thread waits
/// in here: at its start the title maps its memory pool for some hundred
/// frames' worth of time without ending a frame, in no call of ours, and
/// that stretch grows with what the workers compile beside it (2.3 s with
/// every pipeline loaded from its blob in one run; with the blobs refused
/// and compiled anew, 88 s in another, and three more were ended by
/// the watchdog 30 s into it with no wait of ours under way).
fn feeder() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("hle-watchdog-feed".into()).spawn(|| {
            let mut fed = false;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let at = HEARTBEAT.load(Ordering::Relaxed);
                if at != 0
                    && (WAITING.load(Ordering::Relaxed) != 0
                        || IN_WAIT.load(Ordering::Relaxed) != 0
                        || AT_PHASES.load(Ordering::Relaxed)
                        || at_device()
                        || ending()
                        || feeds_always())
                {
                    // SAFETY: the heartbeat of this build of the title
                    // (`hle_loader::watchdog_heartbeat`), an aligned
                    // 8-byte value in its mapped data; the title only
                    // stores times there and compares them.
                    unsafe { (*(at as *const AtomicU64)).fetch_add(1, Ordering::Relaxed) };
                    FEEDS.fetch_add(1, Ordering::Relaxed);
                    if !fed {
                        fed = true;
                        if feeds_always() {
                            tracing::info!("title's watchdog: fed for the whole run (GPU-based validation is on)");
                        } else if at_device() {
                            tracing::info!(
                                "title's watchdog: fed while the host device is made (HLE_DEVICE_WATCHDOG_FEED=0 turns it off)"
                            );
                        } else {
                            tracing::info!("title's watchdog: fed while pipelines are being made");
                        }
                    }
                }
                end_episode();
                tell_episode();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "title's watchdog: no thread to feed it");
        }
    });
}

/// Times the watchdog was fed ([`feeder`]).
static FEEDS: AtomicU64 = AtomicU64::new(0);

/// When the host device began to be made ([`DeviceFeed`]), in ms since
/// [`device_epoch`] plus one; 0 while it is not being made.
static AT_DEVICE: AtomicU64 = AtomicU64::new(0);

/// The longest the watchdog is fed for one device creation: past this a
/// driver that has not returned is taken as hung, and the title's watchdog
/// may end the run as before.
const DEVICE_FEED_MAX: Duration = Duration::from_secs(300);

fn device_epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// `HLE_DEVICE_WATCHDOG_FEED`: whether the title's watchdog is fed while
/// the host device is made (default); `0` or `off` leaves it as before.
fn device_feed_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| device_feed_switch(std::env::var("HLE_DEVICE_WATCHDOG_FEED").ok().as_deref()))
}

fn device_feed_switch(value: Option<&str>) -> bool {
    !matches!(value.map(|v| v.trim().to_ascii_lowercase()).as_deref(), Some("0" | "off" | "false" | "no"))
}

/// Whether the feeder feeds for a device creation begun at `began` (ms
/// plus one, [`AT_DEVICE`]) when it is `now` ms: while it lasts, for at
/// most [`DEVICE_FEED_MAX`].
fn device_feeds(began: u64, now: u64) -> bool {
    began != 0 && now.saturating_sub(began - 1) < DEVICE_FEED_MAX.as_millis() as u64
}

/// Held while the host device is made (`D3D12CreateDevice`): the title's
/// watchdog is fed meanwhile ([`feeder`]).
///
/// The AMD driver opens its shader cache for the process inside
/// `D3D12CreateDevice`; after a long pause, with that cache (13 GB on one
/// PC) out of the system's file cache, it read it from the disk for 50 s
/// and more, while the title's main thread waited for its renderer and the
/// title's watchdog ended the run after 30 s (`+0x2215c35`, the first start
/// after an update; the second start made the device in 6 s).
pub struct DeviceFeed {
    on: bool,
}

impl DeviceFeed {
    /// From here until the returned value is dropped.
    pub fn begin() -> Self {
        let on = device_feed_on();
        if on {
            let now = device_epoch().elapsed().as_millis() as u64;
            AT_DEVICE.store(now + 1, Ordering::Relaxed);
            feeder();
        }
        Self { on }
    }
}

impl Drop for DeviceFeed {
    fn drop(&mut self) {
        if self.on {
            AT_DEVICE.store(0, Ordering::Relaxed);
        }
    }
}

/// Whether the feeder feeds for a host device being made now.
fn at_device() -> bool {
    device_feeds(AT_DEVICE.load(Ordering::Relaxed), device_epoch().elapsed().as_millis() as u64)
}

#[cfg(test)]
mod device_feed_tests {
    use super::*;

    #[test]
    fn the_device_feed_is_on_unless_turned_off() {
        assert!(device_feed_switch(None));
        assert!(device_feed_switch(Some("1")));
        assert!(device_feed_switch(Some("")));
        for off in ["0", "off", " OFF ", "false", "no"] {
            assert!(!device_feed_switch(Some(off)), "{off}");
        }
    }

    #[test]
    fn the_device_feed_lasts_while_the_device_is_made_up_to_its_limit() {
        // Not being made.
        assert!(!device_feeds(0, 10_000));
        // Begun at 0 ms (stored as 1), and at 5 s.
        assert!(device_feeds(1, 0));
        assert!(device_feeds(1, 60_000));
        assert!(device_feeds(5_001, 5_000 + 299_999));
        assert!(!device_feeds(5_001, 5_000 + 300_000));
    }
}

/// The waits past the frame's budget ([`wait_lasting`]) go only to work
/// the title asks for once (as first made they did not):
///
/// - Only in the frame a pipeline is first asked for. A program the title
///   runs every frame asks again in the next one and loses one frame's
///   output; one it runs once has no next frame. At world entry in one cold run
///   753 pipelines' lasting work and 562 others
///   were dropped in one frame; "made after drops" showed most of them
///   running every frame (CS_ComputeImposterTransform: 16,294 dispatches
///   dropped over 54 frames), and 15 of the 17 waits were lost, at
///   4 s a frame, until the 60 s the run had were gone.
/// - The pipeline waited for goes to the front of the queue: it waited
///   behind the 1,145 asked for before it, which a 4 s wait cannot outlast.
/// - In place of 60 s per run: waits bank a quarter of the time that
///   passes, up to this, so later once-work (a character baked as it
///   streams in) still finds some, and frames are held for no more than a
///   quarter of any long stretch.
const LASTING_BANK: Duration = Duration::from_secs(8);

/// Puts `p`, asked for and not taken by a worker yet, at the front of the queue.
fn bump(p: &Arc<Pending>) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if p.queue_state.load(Ordering::Relaxed) == REQUESTED {
        // The entry further back is passed over once a worker has taken it.
        queue.requested.push_front(p.clone());
    }
}

/// A draw or dispatch keeps what it would write when its pipeline is still
/// being made:
///
/// - A graphics pipeline no worker has taken yet is made by the title's
///   thread that waits for it, within the frame's wait ([`wait`]), not
///   behind the queued ones. In one run the workers were
///   at the compute programs a change had made new (1,757 queued), and the
///   decoration bake's first draw (`PS_BakeDecorations`) waited
///   its 500 ms for one of them to come free and was dropped: its pipeline
///   was made 0.8 s after its first bind, the driver's part in 11 ms.
///   Graphics pipelines took a driver at most 2.1 s in those runs
///   (90% under 0.45 s); compute pipelines up to 14 s (90% under 2.6 s),
///   and are left to the workers.
/// - A draw or dispatch whose loss lasts ([`Pending::lasting`]) waits on
///   past the frame's wait ([`wait_lasting`]).
///
/// Takes `p` from the queue for the calling thread to make, if it is queued
/// and no worker has taken it ([`Queue::pop`] passes it over then); whether
/// it did.
fn claim(p: &Pending) -> bool {
    let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let state = p.queue_state.load(Ordering::Relaxed);
    if state != QUEUED && state != REQUESTED {
        return false;
    }
    p.queue_state.store(MAKING, Ordering::Relaxed);
    true
}

/// Makes `p` on this thread ([`claim`]ed): counted as a worker counts it,
/// and the last one made says the queue ran out as a worker would (in one run
/// title threads made the last ones of world entry, and the "all
/// made" line after it never came).
///
/// Its creation is counted towards the in-play split
/// ([`super::blobs::in_play`]).
fn make_here(p: &Pending) {
    HERE_NOW.fetch_add(1, Ordering::Relaxed);
    p.make_began_ms.store(crate::host::now_ms() + 1, Ordering::Relaxed);
    super::blobs::in_play(|| p.make());
    HERE_NOW.fetch_sub(1, Ordering::Relaxed);
    MADE_HERE.fetch_add(1, Ordering::Relaxed);
    finished(p);
}

/// Pipelines made by the title's threads that waited for them ([`claim`]).
static MADE_HERE: AtomicU64 = AtomicU64::new(0);
/// Title threads making a pipeline now ([`make_here`]), workers making one
/// now, and workers started ([`workers`]).
static HERE_NOW: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
static WORKERS: AtomicU64 = AtomicU64::new(0);

/// Pipelines being made now, by workers and by title threads.
pub(crate) fn making_now() -> u64 {
    BUSY.load(Ordering::Relaxed) + HERE_NOW.load(Ordering::Relaxed)
}

/// What all of a frame's waits past its budget may take ([`wait_lasting`]).
const LASTING_FRAME: Duration = Duration::from_secs(4);

/// Waits on for `p` after the frame's budget ([`wait`]) when what its draw
/// or dispatch writes would be lost for good: up to [`LASTING_FRAME`] for
/// all of a frame's such waits together, and what is banked
/// ([`LASTING_BANK`]), so no frame is held anywhere near the title's watchdog (about 30 s
/// without its main thread advancing, `hle-loader` `hooks`). A compute
/// pipeline is waited for, not made here: one can take a driver many
/// seconds, and a wait can end.
fn wait_lasting(p: &Arc<Pending>, frame: u64) {
    let _zone = hle_tracy::zone!("pipeline: wait past the frame's budget");
    /// The frame `frame_spent` is of; what was taken of it; what is
    /// banked ([`LASTING_BANK`]) and when that was last counted.
    struct Spent {
        frame: u64,
        frame_spent: Duration,
        bank: Option<(Duration, Instant)>,
    }
    static SPENT: Mutex<Spent> = Mutex::new(Spent {
        frame: u64::MAX,
        frame_spent: Duration::ZERO,
        bank: None,
    });
    let left = {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame != frame {
            (spent.frame, spent.frame_spent) = (frame, Duration::ZERO);
        }
        let now = Instant::now();
        let (banked, at) = spent.bank.unwrap_or((LASTING_BANK, now));
        let room = (banked + now.duration_since(at) / 4).min(LASTING_BANK);
        spent.bank = Some((room, now));
        let left = LASTING_FRAME.saturating_sub(spent.frame_spent).min(room);
        spent.frame_spent += left;
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = banked.saturating_sub(left);
        }
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    if !p.computes() && claim(p) {
        make_here(p);
    } else {
        bump(p);
        until_made(p, left);
    }
    let whole = started.elapsed();
    BLOCKED_US.fetch_add(whole.as_micros() as u64, Ordering::Relaxed);
    let waited = whole.min(left);
    {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame == frame {
            spent.frame_spent = spent.frame_spent.saturating_sub(left - waited);
        }
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = (*banked + (left - waited)).min(LASTING_BANK);
        }
    }
    let kept = p.made.get().is_some();
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::debug!(
            frame,
            ms = waited.as_millis() as u64,
            kept,
            "pipeline: a draw or dispatch whose loss would last waited for it past the frame's budget (the first)"
        );
    });
    KEPT[usize::from(!kept)].fetch_add(1, Ordering::Relaxed);
    KEPT_MS.fetch_add(waited.as_millis() as u64, Ordering::Relaxed);
}

/// Waits past the frames' budgets ([`wait_lasting`]) that ended with the
/// pipeline made, and those that did not; and their milliseconds.
static KEPT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static KEPT_MS: AtomicU64 = AtomicU64::new(0);

/// Waits until `p` is made or `left` has passed. At each wake the worker
/// making it, once one has taken it, is raised to normal priority
/// ([`boost_maker`]), outside `DONE`'s lock; `made` is looked at under the
/// lock before each wait, and set before the lock is taken to notify, so no
/// notification is missed. A pipeline still queued when the wait begins has
/// no maker to raise, and the next wake may be its own completion: the
/// worker that takes it raises itself then, the ask being made before
/// ([`boost_on_pop`]).
fn until_made(p: &Pending, left: Duration) {
    let started = Instant::now();
    let (lock, done) = &DONE;
    loop {
        boost_maker(p);
        let held = lock.lock().unwrap_or_else(|e| e.into_inner());
        if p.made.get().is_some() {
            break;
        }
        let rest = left.saturating_sub(started.elapsed());
        if rest.is_zero() {
            break;
        }
        let _ = done.wait_timeout(held, rest).unwrap_or_else(|e| e.into_inner());
    }
}

/// The key of the quad mask variant of the pipeline with `key`.
fn quad_key(key: &str) -> String {
    blake3::hash(format!("{key} quad mask").as_bytes()).to_hex()[..32].to_owned()
}

/// Title pipelines by key: the title's creation of one the list named
/// gets the one queued or made already, and so does a second creation of
/// the same.
static SHARED: Mutex<Option<HashMap<String, Arc<Pending>>>> = Mutex::new(None);

/// The one pipeline with `p`'s key.
pub(crate) fn shared(p: Pending) -> Arc<Pending> {
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    shared.get_or_insert_with(HashMap::new).entry(p.key.clone()).or_insert_with(|| Arc::new(p)).clone()
}

/// Hands `p` to the workers unless it is queued or made, or one of its
/// shaders is skipped (`HLE_SKIP_PIPELINES`).
fn queue(p: &Arc<Pending>) {
    // One made and released already has its blob: its first draw makes it,
    // unless the title created it during its world's load: a blob on disk
    // is not a live pipeline, so that one is made and kept now.
    if queue_skips_warmed(
        p.warmed.load(Ordering::Relaxed),
        p.world.load(Ordering::Relaxed) || p.ahead.load(Ordering::Relaxed),
    ) {
        return;
    }
    if super::skipped_shader(&p.shaders).is_none() && !p.shaders.is_empty() {
        start(p, QUEUED);
    }
}

/// Whether [`queue`] leaves a pipeline to its first draw: one warmed from
/// its blob and released, unless it is kept for the world's load.
fn queue_skips_warmed(warmed: bool, world: bool) -> bool {
    warmed && !world
}

/// At the title's creation of a pipeline: the one with its key, queued for
/// the workers. The first creation starts the listed ones ([`listed`]).
pub(crate) fn created(p: Pending) -> Arc<Pending> {
    static LISTED: std::sync::Once = std::sync::Once::new();
    LISTED.call_once(listed);
    CREATED[usize::from(p.computes())].fetch_add(1, Ordering::Relaxed);
    let p = shared(p);
    // The world's load (after the menu's hold, before the render phases):
    // kept once made (`HLE_KEEP_WORLD_LOAD=1`, opt-in). Otherwise these
    // are made and let go with nothing asking, and the world's first frames
    // make them again at their draws (139 in the first second of one run, a
    // 1.6 s frame).
    if keep_world_load()
        && !p.computes()
        && in_world_load(
            PHASES_HOOKED.load(Ordering::Relaxed),
            HOLD.load(Ordering::Relaxed),
            PHASES_DONE.load(Ordering::Relaxed),
            HOLD_ENDED_MS.load(Ordering::Relaxed),
            crate::host::now_ms(),
        )
        && world_load_admits(&p)
    {
        p.world.store(true, Ordering::Relaxed);
    }
    // In play (`HLE_PLAY_AHEAD`): a creation of one warmed and released at
    // the menu is made and kept now, ahead of its first draw. Left alone, its
    // first draw made it whole (translation, root signature, the driver's
    // object from its blob) while the frame waited: 0.8 to 1.3 s each in one
    // run on an RX 7900 XTX, five times in six minutes of play.
    if play_ahead()
        && !p.computes()
        && PHASES_DONE.load(Ordering::Relaxed)
        && p.made.get().is_none()
        && !p.ahead.load(Ordering::Relaxed)
        && p.asked.load(Ordering::Relaxed) == u64::MAX
        && play_ahead_admits()
    {
        p.ahead.store(true, Ordering::Relaxed);
    }
    queue(&p);
    // `HLE_QUAD_PREWARM`: a creation before the render phases (the menu's
    // set, the world's load) has its quad mask variant queued with it, so
    // that the hold and the load make both, and keep it (`keeps_quad_variant`,
    // under the commit guard). Without it, on a start with no list of
    // variants (a new install) each variant's first draw finds none: drawn
    // whole with its base pipeline until the workers have made it
    // (`BudgetedWait::SkipQuadVariant`, the dithered fade-in flickering), or
    // made on the draw thread with `HLE_QUAD_VARIANT_WAIT=1`. `shared` and
    // the queue hand back the one already queued or made, so a variant is
    // never queued twice.
    if quad_prewarm()
        && !PHASES_DONE.load(Ordering::Relaxed)
        && let Some(g) = p.graphics.as_deref()
        && g.takes_quad_mask()
    {
        let q = shared(Pending::quad_of(&p));
        if q.made.get().is_none() {
            queue(&q);
            QUAD_AT_CREATION.fetch_add(1, Ordering::Relaxed);
        }
    }
    p
}

/// Pipelines made and kept because the title created them during its
/// world's load ([`Pending::world`]).
static WORLD_LOAD_KEPT: AtomicU64 = AtomicU64::new(0);

/// The most creations the world's load marks to keep: the world's first
/// second made 139 at their draws in one run, so this covers the entry burst
/// while bounding what an 8-12 GB card or a 16-32 GB PC holds extra.
const WORLD_LOAD_MAX: u64 = 256;

/// Creations the world's load has marked ([`world_load_admits`]).
static WORLD_LOAD_MARKED: AtomicU64 = AtomicU64::new(0);

/// Whether one more creation in the world's load may be marked to keep: not
/// past [`WORLD_LOAD_MAX`], and not once Windows commit headroom is low (the
/// same 4 GiB floor that pauses drawn-pipeline retention).
fn world_load_admits(p: &Pending) -> bool {
    if p.world.load(Ordering::Relaxed) {
        return true;
    }
    let marked = WORLD_LOAD_MARKED.load(Ordering::Relaxed);
    if marked.is_multiple_of(DRAWN_COMMIT_CHECK_STRIDE) {
        refresh_drawn_commit_guard();
    }
    if !world_load_may_mark(marked, DRAWN_COMMIT_LOW.load(Ordering::Relaxed)) {
        return false;
    }
    WORLD_LOAD_MARKED.fetch_add(1, Ordering::Relaxed) < WORLD_LOAD_MAX
}

/// [`world_load_admits`] for `marked` creations so far and the commit guard.
fn world_load_may_mark(marked: u64, commit_low: bool) -> bool {
    kept_under_commit_guard(marked < WORLD_LOAD_MAX, commit_low)
}

/// `HLE_PLAY_AHEAD`: a graphics pipeline the title creates in play, warmed
/// and released at the menu, is made and kept at its creation ([`created`]).
/// On unless `0`/`off`/`false`/`no`.
fn parse_play_ahead(value: Option<&str>) -> bool {
    !matches!(value.map(|v| v.trim().to_ascii_lowercase()).as_deref(), Some("0" | "off" | "false" | "no"))
}

fn play_ahead() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_play_ahead(std::env::var("HLE_PLAY_AHEAD").ok().as_deref());
        tracing::info!(on, max = PLAY_AHEAD_MAX, "pipelines: those the title creates in play are made ahead of their first draw (HLE_PLAY_AHEAD)");
        on
    })
}

/// The most in-play creations made ahead and kept: one run created 544 in
/// six minutes of play; this bounds what a long session holds extra.
const PLAY_AHEAD_MAX: u64 = 8192;

/// In-play creations marked to make ahead ([`play_ahead_admits`]).
static PLAY_AHEAD_MARKED: AtomicU64 = AtomicU64::new(0);
/// Of those, at their first draw or dispatch: made already, and not yet.
static PLAY_AHEAD_READY: AtomicU64 = AtomicU64::new(0);
static PLAY_AHEAD_LATE: AtomicU64 = AtomicU64::new(0);

/// Whether one more in-play creation may be made ahead and kept: not past
/// [`PLAY_AHEAD_MAX`], and not once Windows commit headroom is low (the
/// drawn pipelines' 4 GiB floor).
fn play_ahead_admits() -> bool {
    let marked = PLAY_AHEAD_MARKED.load(Ordering::Relaxed);
    if marked.is_multiple_of(DRAWN_COMMIT_CHECK_STRIDE) {
        refresh_drawn_commit_guard();
    }
    if !kept_under_commit_guard(marked < PLAY_AHEAD_MAX, DRAWN_COMMIT_LOW.load(Ordering::Relaxed)) {
        return false;
    }
    PLAY_AHEAD_MARKED.fetch_add(1, Ordering::Relaxed) < PLAY_AHEAD_MAX
}

/// At the first draw or dispatch of one made ahead ([`ready`]): whether it
/// was made by then, said at the 1st, 2nd, 4th, ... first draw.
fn note_play_ahead_asked(made: bool) {
    let (counter, other) = if made { (&PLAY_AHEAD_READY, &PLAY_AHEAD_LATE) } else { (&PLAY_AHEAD_LATE, &PLAY_AHEAD_READY) };
    let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
    let all = n + other.load(Ordering::Relaxed);
    if all.is_power_of_two() {
        tracing::info!(
            marked = PLAY_AHEAD_MARKED.load(Ordering::Relaxed),
            drawn = all,
            ready = PLAY_AHEAD_READY.load(Ordering::Relaxed),
            late = PLAY_AHEAD_LATE.load(Ordering::Relaxed),
            "pipelines (HLE_PLAY_AHEAD): created in play and made ahead; at their first draw, made already (ready) or not yet (late)"
        );
    }
}

/// Whether `HLE_KEEP_WORLD_LOAD` keeps the pipelines made for the world's
/// load: opt-in, only when it is `1`.
fn parse_keep_world_load(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

fn keep_world_load() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_keep_world_load(std::env::var("HLE_KEEP_WORLD_LOAD").ok().as_deref()))
}

/// The detour of the title's render-phase build is placed
/// ([`render_phases_hooked`]): only then does [`wait_until_all_made`] run,
/// so only then can [`PHASES_DONE`] close the world-load window.
static PHASES_HOOKED: AtomicBool = AtomicBool::new(false);

/// When (host ms) the menu's hold ended; 0 while it has not.
static HOLD_ENDED_MS: AtomicU64 = AtomicU64::new(0);

/// The longest the world-load window stays open after the hold, in case the
/// render phases are never built (a title left at its menu).
const WORLD_LOAD_WINDOW_MS: u64 = 600_000;

/// The menu's hold ended: opens the world-load window ([`in_world_load`]).
/// The clock is read only with `HLE_KEEP_WORLD_LOAD=1`.
fn note_hold_ended() {
    if keep_world_load() {
        HOLD_ENDED_MS.store(crate::host::now_ms().max(1), Ordering::Relaxed);
    }
}

/// Called when the detour of the title's render-phase build is placed.
pub(crate) fn render_phases_hooked() {
    PHASES_HOOKED.store(true, Ordering::Relaxed);
}

/// Whether a creation now falls in the world's load: the render-phase
/// detour is placed, the hold is over, the phases are not built yet, and
/// the hold ended less than [`WORLD_LOAD_WINDOW_MS`] ago. Without the
/// detour nothing would close the window, so it never opens.
fn in_world_load(hooked: bool, hold: bool, phases_done: bool, hold_ended_ms: u64, now_ms: u64) -> bool {
    hooked && !hold && !phases_done && hold_ended_ms != 0 && now_ms.saturating_sub(hold_ended_ms) < WORLD_LOAD_WINDOW_MS
}

/// Queues every pipeline the list of earlier runs names
/// (`super::created`), on a thread of its own, and starts the progress
/// ([`progress`]). The title creates its first pipelines in its first
/// seconds, before its menu; from then the workers have the whole set, the
/// second batch included, which the title itself creates only when its
/// world loads.
///
/// Prewarm quad mask variants ([`Pending::quad_of`]) only for pipeline
/// keys a previous draw requested. Many pipelines share render targets
/// with fading draws but never use the mask. A first request for a new
/// variant is handled by [`ready`], including its usual cache lookup.
/// `HLE_QUAD_PREWARM=1` ([`quad_prewarm`]) adds the variant of every
/// pipeline that can take the mask.
fn listed() {
    HOLD.store(true, Ordering::Relaxed);
    let spawned = std::thread::Builder::new().name("hle-pipelines-listed".into()).spawn(|| {
        let began = Instant::now();
        // Before any listed pipeline is queued: those it names are then
        // passed over undescribed (`Pending::make`).
        super::manifest::load();
        let with_variant = super::created::quads();
        let [mut queued, mut variants] = [0u64; 2];
        // What is read here is also what the first save of the list needs
        // of the files (`super::created::seed`), so that the blobs' writer
        // does not read and key them again; only when both read whole.
        let read = super::blobs::dir().map(|dir| super::created::read_listed(dir, |pending| {
            let p = shared(pending);
            queue(&p);
            queued += 1;
            // `HLE_QUAD_PREWARM=1`: also every pipeline that can take the
            // quad sample mask (the title's dithered fade-in), not only those
            // an earlier run's draw asked a variant of. An unseen variant is
            // not ready at its first fade-in draw: since v1.2.1 that draw is
            // drawn whole with the base pipeline until the workers have made
            // it (by default), or waits for it to be compiled on the draw
            // thread, 0.3-1.8 s each (83 of one run's 93 in-play compiles),
            // with `HLE_QUAD_VARIANT_WAIT=1`. Prewarmed, it is made here and
            // kept (`keeps_quad_variant`), so it is ready. Guessing is why it
            // is opt-in: #109 narrowed the startup prewarm to the variants
            // used before, as guessed ones caused real creations on warm
            // starts. `takes_quad_mask` keeps the guess to pipelines that can
            // take the mask at all.
            if let Some(g) = p.graphics.as_deref()
                && (with_variant.contains(p.key()) || (quad_prewarm() && g.takes_quad_mask()))
            {
                queue(&shared(Pending::quad_of(&p)));
                variants += 1;
            }
            p
        }));
        let without_shader = match read {
            Some(Ok(read)) => {
                let n = read.without_shader;
                super::created::seed(read);
                n
            }
            Some(Err(e)) => {
                tracing::warn!(error = %e, "pipelines: the listed creations could not be read");
                0
            }
            None => 0,
        };
        tracing::info!(
            listed = queued + without_shader,
            queued,
            quad_mask_variants = variants,
            without_a_stored_shader = without_shader,
            ms = began.elapsed().as_millis() as u64,
            "pipelines: those of the title's creations in earlier runs are queued"
        );
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread to queue the listed ones");
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    }
    progress();
}

/// `HLE_QUAD_PREWARM=1`: [`listed`] and [`created`] also prewarm the quad
/// mask variant of every pipeline that can take the mask
/// (`GraphicsState::takes_quad_mask`), not only those a draw asked for in an
/// earlier run. Opt-in: community work (#109) narrowed the startup prewarm to
/// previously used variants because guessing caused real creations on warm
/// starts. Since v1.2.1 every quad mask variant made is kept resident while
/// the commit headroom holds (`keeps_quad_variant`), so the guessed ones cost
/// memory too; the drawn-pipeline commit guard pauses that.
fn quad_prewarm() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_quad_prewarm(std::env::var("HLE_QUAD_PREWARM").ok().as_deref());
        if on {
            tracing::info!("pipelines (HLE_QUAD_PREWARM): quad mask variants of every depth-tested triangle pipeline are prewarmed");
        }
        on
    })
}

/// The value of `HLE_QUAD_PREWARM`: on only for `1`.
fn parse_quad_prewarm(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// Quad mask variants queued with their pipeline's creation before the
/// render phases (`HLE_QUAD_PREWARM`).
static QUAD_AT_CREATION: AtomicU64 = AtomicU64::new(0);

/// Whether [`listed`] has queued all it had.
static LISTED_QUEUED: AtomicBool = AtomicBool::new(false);

/// Whether the title is kept at its menu ([`holding_input`]).
static HOLD: AtomicBool = AtomicBool::new(false);

/// Whether the player has ended the run ([`run_ends`]).
static ENDING: AtomicBool = AtomicBool::new(false);

/// When the run ends at the latest, by `crate::host::now_ms` ([`run_ends`]).
static ENDS_BY: AtomicU64 = AtomicU64::new(0);

/// Whether the card of the end says how to end at once ([`say_end_now`]).
static SAYS_END_NOW: AtomicBool = AtomicBool::new(false);

/// Whether the player ends the run without what is still to be written ([`end_now`]).
static END_NOW: AtomicBool = AtomicBool::new(false);

/// The player ends the run: no worker makes anything more, the blobs' writer goes ahead
/// (`super::blobs::writer_level`), the title's watchdog is fed ([`feeder`]) and the card, in the
/// middle of the picture now, says what is still to be written ([`saving_look`]). The run ends in
/// `most` at the latest.
pub(super) fn run_ends(most: Duration) {
    let by = crate::host::now_ms().saturating_add(most.as_millis() as u64).max(1);
    // (The window closed while the F10 menu restarts the game asks too: the first one's time stands.)
    let _ = ENDS_BY.compare_exchange(0, by, Ordering::Relaxed, Ordering::Relaxed);
    ENDING.store(true, Ordering::Release);
}

/// Asked to end once more: the card says how to end at once and what that costs, nothing else.
pub(super) fn say_end_now() {
    SAYS_END_NOW.store(true, Ordering::Release);
}

/// Told so, asked once more: what is still to be written is left (`super::blobs::drained`).
pub(super) fn end_now() {
    END_NOW.store(true, Ordering::Release);
}

/// [`END_NOW`].
pub(super) fn ends_now() -> bool {
    END_NOW.load(Ordering::Acquire)
}

/// [`ENDING`].
pub(super) fn ending() -> bool {
    ENDING.load(Ordering::Acquire)
}

/// Whether the title gets no input yet: from its first creation of a
/// pipeline until the workers' queue has been empty for [`HOLD_EMPTY`]
/// with the listed pipelines queued. The title's menu shows and its world
/// does not start; the menu's own first batch is created within 4 s of
/// the first creation (58,003 graphics pipelines), far
/// faster than the workers make it, so a queue that long empty has no
/// more coming before a button is pressed. Held once: the pipelines the title creates
/// later (the second batch of a first run, with no list; tens in play)
/// are made beside the title.
pub fn holding_input() -> bool {
    HOLD.load(Ordering::Acquire)
}

const HOLD_EMPTY: Duration = Duration::from_secs(3);

/// The title's render phases are built ([`wait_until_all_made`] returned):
/// its creations from then are in play.
static PHASES_DONE: AtomicBool = AtomicBool::new(false);

/// Whether the title stands in [`wait_until_all_made`] (its watchdog is
/// fed meanwhile, [`feeder`]).
static AT_PHASES: AtomicBool = AtomicBool::new(false);

/// Returns when no pipeline is queued or being made: called on the
/// title's thread where the title itself waits for all its pipeline jobs,
/// at the end of the routine that builds its render phases
/// (`frame_render_phases_create`).
/// That routine's constructors create the
/// title's second batch, some 23,500 pipelines, after the start is
/// pressed, and then wait with no limit for the console's compiles; here
/// a creation returns at once, so that wait is over at once and the world
/// started 23 s later with the batch still being made. In a run whose
/// list named the batch ([`listed`]) the queue is empty by then, and this
/// returns at once; in a first run the title stands on its loading screen
/// until the batch is made, the count at the top ([`progress`]).
pub fn wait_until_all_made() {
    let began = Instant::now();
    let waiting = WAITING.load(Ordering::Relaxed);
    feeder();
    AT_PHASES.store(true, Ordering::Relaxed);
    while WAITING.load(Ordering::Relaxed) > 0 {
        std::thread::sleep(Duration::from_millis(50));
    }
    AT_PHASES.store(false, Ordering::Relaxed);
    // Under the queue's lock with every worker woken: those past the in-play
    // count ([`play_workers`]) leave now, not at their next pipeline.
    publish_phase_flag(&QUEUE, &AVAILABLE, &PHASES_DONE, true);
    tracing::info!(
        queued_at_its_start = waiting,
        ms = began.elapsed().as_millis() as u64,
        "pipelines: the title's render phases are built, it was held until every queued pipeline was made"
    );
    if keep_world_load() {
        tracing::info!(
            world_load_kept = WORLD_LOAD_KEPT.load(Ordering::Relaxed),
            world_load_marked = WORLD_LOAD_MARKED.load(Ordering::Relaxed),
            "pipelines (HLE_KEEP_WORLD_LOAD): the world's load is over"
        );
    }
}

/// Pipelines made of those ever queued (by workers and by title threads).
static FINISHED: AtomicU64 = AtomicU64::new(0);

/// The size of a title compute program from which its pipeline is one of the
/// large ones the wait card counts apart ([`Pending::big`]). Of the title's
/// 2,682 compute programs 783 are this size or more (median 9 KiB, largest
/// 105 KiB). In a cold run of 12-09 (`HLE_PIPELINE_TIMES`, 1,560 compute
/// pipelines) the 766 with the largest host code took 99 % of the driver's
/// time for compute pipelines, and 2 of the others a second or more; no
/// graphics pipeline took 0.1 s. With the driver's own cache empty (a new
/// driver, 2026-12-17) the 965 largest took 11,416 s of the workers' time,
/// 183 s the longest, and 804 graphics pipelines 5.6 s.
const BIG_PROGRAM: u64 = 24 * 1024;

/// The kinds of pipeline the wait card counts apart, by what their making costs
/// ([`Pending::group`]). In the cold run of 2026-12-17 (a new driver, its cache
/// and ours empty: 100,070 pipelines in 24 minutes on 24 workers) the large
/// compute programs took the first 10.4 minutes, the 56,330 vertex and pixel
/// pipelines some seconds, and the 40,210 with a mesh stage (the world's
/// materials, the end of the title's list) the 12.6 minutes after them: the
/// card had counted the first alone, and its time left ended with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    /// Compute, title program of [`BIG_PROGRAM`] or more.
    Large = 0,
    /// Graphics with a mesh stage.
    Mesh = 1,
    /// The other compute pipelines.
    Compute = 2,
    /// The other graphics pipelines (vertex and pixel).
    Graphics = 3,
}

const GROUPS: usize = 4;

/// Per [`Group`]: queued and not made yet, made since the start, being made
/// now, the workers' time making those made (ns), and the units
/// ([`Pending::units`]) of those queued and of those made.
static GROUP_WAITING: [AtomicU64; GROUPS] = [const { AtomicU64::new(0) }; GROUPS];
static GROUP_FINISHED: [AtomicU64; GROUPS] = [const { AtomicU64::new(0) }; GROUPS];
static GROUP_NOW: [AtomicU64; GROUPS] = [const { AtomicU64::new(0) }; GROUPS];
static GROUP_BUSY_NS: [AtomicU64; GROUPS] = [const { AtomicU64::new(0) }; GROUPS];
static GROUP_UNITS_LEFT: [AtomicU64; GROUPS] = [const { AtomicU64::new(0) }; GROUPS];
static GROUP_UNITS_DONE: [AtomicU64; GROUPS] = [const { AtomicU64::new(0) }; GROUPS];

/// A pipeline being made: counted in [`GROUP_NOW`] until dropped, its time then
/// added to [`GROUP_BUSY_NS`].
struct InGroup {
    group: usize,
    began: Instant,
}

impl InGroup {
    fn enter(group: Group) -> Self {
        let group = group as usize;
        GROUP_NOW[group].fetch_add(1, Ordering::Relaxed);
        Self { group, began: Instant::now() }
    }
}

impl Drop for InGroup {
    fn drop(&mut self) {
        GROUP_NOW[self.group].fetch_sub(1, Ordering::Relaxed);
        let ns = u64::try_from(self.began.elapsed().as_nanos()).unwrap_or(u64::MAX);
        GROUP_BUSY_NS[self.group].fetch_add(ns, Ordering::Relaxed);
    }
}

/// `p` queued anew: counted in its group.
fn queued_in_group(p: &Pending) {
    let group = p.group() as usize;
    GROUP_WAITING[group].fetch_add(1, Ordering::Relaxed);
    GROUP_UNITS_LEFT[group].fetch_add(p.units(), Ordering::Relaxed);
}

/// One left the queue made.
fn finished(p: &Pending) {
    let group = p.group() as usize;
    let units = p.units();
    GROUP_FINISHED[group].fetch_add(1, Ordering::Relaxed);
    GROUP_UNITS_DONE[group].fetch_add(units, Ordering::Relaxed);
    let _ = GROUP_WAITING[group].fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
    let _ = GROUP_UNITS_LEFT[group].fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| Some(n.saturating_sub(units)));
    FINISHED.fetch_add(1, Ordering::Relaxed);
    if WAITING.fetch_sub(1, Ordering::Relaxed) == 1 {
        say_drained();
    }
}

/// A group's counts at one time ([`group_counts`]).
#[derive(Clone, Copy, Default)]
struct GroupCount {
    finished: u64,
    busy_ns: u64,
    units_done: u64,
}

/// What each group ([`Group`]) has made since the start, the workers' time it took and its units.
fn group_counts() -> [GroupCount; GROUPS] {
    std::array::from_fn(|g| GroupCount {
        finished: GROUP_FINISHED[g].load(Ordering::Relaxed),
        busy_ns: GROUP_BUSY_NS[g].load(Ordering::Relaxed),
        units_done: GROUP_UNITS_DONE[g].load(Ordering::Relaxed),
    })
}

/// Starts the thread that shows the queue's progress across the top of
/// the picture while pipelines are being made, a bar and "made / of" for
/// the batch since the queue was last empty (while the title is held, and
/// later for a batch of [`SHOWN_FROM`] or more), and that ends the hold.
fn progress() {
    let spawned = std::thread::Builder::new().name("hle-pipelines-progress".into()).spawn(|| {
        // What was finished when the batch began, and since when the queue is empty.
        let mut batch_from = FINISHED.load(Ordering::Relaxed);
        // When the batch began: the wait card's time left is told from its fifth second ([`wait_card::eta`]).
        let mut batch_began = Instant::now();
        // The wait card's time left as last shown (seconds, and the batch's age then).
        let mut eta: Option<(f64, Duration)> = None;
        let mut batch_made_from = super::blobs::MADE.load(Ordering::Relaxed);
        let mut batch_loaded_from = super::blobs::LOADED.load(Ordering::Relaxed);
        // Per group ([`Group`]) what was made, the workers' time and the units made when the
        // batch began; the workers making pipelines over the last [`PACE_WINDOW`]; the card's
        // title held steady ([`wait_card::steady`]); and the groups the log has said made.
        let mut groups_from = group_counts();
        let mut making: VecDeque<(Instant, u64)> = VecDeque::new();
        let mut title: Option<(&'static str, &'static str, Instant)> = None;
        let mut said = [false; GROUPS];
        // The time left as the card words it, and since when ([`wait_card::held`]); the shaders
        // translated and the pipelines whose blob was there already when the batch began.
        let mut told: Option<(String, Instant)> = None;
        let mut translated_from = super::KEPT[2].load(Ordering::Relaxed);
        let mut batch_passed_from = super::blobs::PASSED_OVER.load(Ordering::Relaxed);
        // The pipelines made since the start, and when that last changed or none was left
        // ([`wait_card::stuck`]).
        let mut last_made = (FINISHED.load(Ordering::Relaxed), Instant::now());
        let mut empty_since: Option<Instant> = None;
        // What the panel shows: it is drawn anew only when that changes.
        let mut shown: Option<Shown> = None;
        // (when, made of the batch then), over the last [`PACE_WINDOW`]:
        // the pace and the time left the panel shows.
        let mut pace: VecDeque<(Instant, u64)> = VecDeque::new();
        let mut last_commit_sample = Instant::now();
        let mut commit_warning_active = false;
        // Pipelines made in play ([`crate::host::still_bar`]): looked at more often while some
        // are, and since when a shown batch is all made while the title still shows no picture.
        let mut in_play_making = false;
        let mut in_play_rebuild = false;
        let mut done_still_since: Option<Instant> = None;
        // Since when the "Applying settings" panel shows ([`applying_shown`]), and that panel.
        let mut applying: Option<Instant> = None;
        let mut applying_card: Option<wait_card::Card> = None;
        // The card of what is made and not on the disk yet ([`saving_look`]).
        let mut saving: Option<Saving> = None;
        loop {
            let reset_recent = crate::host::reset_asked_within(Instant::now(), APPLYING_WINDOW);
            std::thread::sleep(if in_play_making || in_play_rebuild || reset_recent { PLAY_LOOK } else { Duration::from_millis(250) });
            still_workers_end(Instant::now());
            // The run ends once what is made is on the disk: over the title's last picture.
            if ending() {
                if crate::host::still_bar() {
                    let now = Instant::now();
                    let most = Duration::from_millis(ENDS_BY.load(Ordering::Relaxed).saturating_sub(crate::host::now_ms()));
                    saving_look(&mut saving, super::blobs::queued_writes(), super::blobs::failed_writes(), Some(most), now);
                    if saving.is_some()
                        && crate::host::title_still(now)
                        && let Some(host) = crate::host::host()
                    {
                        host.present_again();
                    }
                }
                continue;
            }
            // A title that shows no picture draws no world: the workers that make its pipelines
            // meanwhile, those started below too ([`still_workers`]), have every processor. (Seen
            // where [`crate::host::still_bar`] is on, as those are.)
            if crate::host::title_still(Instant::now()) {
                crate::turns::world_drawn(false);
            }
            if (keep_graphics_pipelines() || keep_drawn_pipelines_enabled())
                && last_commit_sample.elapsed() >= COMMIT_SAMPLE_INTERVAL
            {
                last_commit_sample = Instant::now();
                if let Some(commit) = SystemCommit::sample() {
                    if keep_graphics_pipelines() {
                        let low = commit.headroom() < LOW_COMMIT_HEADROOM_BYTES;
                        if low && !commit_warning_active {
                            commit.report(LOW_COMMIT_HEADROOM_BYTES, "running");
                        }
                        commit_warning_active = low;
                    }
                    if keep_drawn_pipelines_enabled() && drawn_commit_headroom_low(commit.headroom()) {
                        refresh_drawn_commit_guard();
                    }
                }
            }
            let waiting = WAITING.load(Ordering::Relaxed);
            let finished = FINISHED.load(Ordering::Relaxed);
            if waiting == 0 || finished != last_made.0 {
                last_made = (finished, Instant::now());
            }
            let made = finished.saturating_sub(batch_from);
            let of = made + waiting;
            let compiled = super::blobs::MADE.load(Ordering::Relaxed).saturating_sub(batch_made_from);
            let loaded = super::blobs::LOADED.load(Ordering::Relaxed).saturating_sub(batch_loaded_from);
            let loading_cache = loaded > 0 && loaded >= compiled;
            let hold = HOLD.load(Ordering::Relaxed);
            if waiting == 0 {
                let since = *empty_since.get_or_insert_with(Instant::now);
                if hold && LISTED_QUEUED.load(Ordering::Relaxed) && since.elapsed() >= HOLD_EMPTY {
                    note_hold_ended();
                    publish_phase_flag(&QUEUE, &AVAILABLE, &HOLD, false);
                    let (shader_cache_hits, shader_cache_misses) = crate::shader_cache::counts();
                    // The `_s` times are thread-seconds summed over every
                    // thread since the start, as in the "host pipelines: all
                    // made" line: they run past the wall time with workers
                    // side by side.
                    let secs = |ns: &AtomicU64| ns.load(Ordering::Relaxed) as f64 / 1e9;
                    tracing::info!(
                        made,
                        resident_graphics = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
                        loaded_with_blob = super::blobs::LOADED.load(Ordering::Relaxed),
                        skipped_with_blob = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
                        created_without_blob = super::blobs::MADE.load(Ordering::Relaxed),
                        manifest_skipped = super::manifest::SKIPPED.load(Ordering::Relaxed),
                        translating_s = format_args!("{:.1}", secs(&super::TRANSLATION_NS[0])),
                        waiting_for_translations_s = format_args!("{:.1}", secs(&super::TRANSLATION_NS[1])),
                        workers_making_s = format_args!("{:.1}", secs(&WORKER_NS[1])),
                        pipeline_queue_peak = HOLD_PEAK.load(Ordering::Relaxed),
                        blob_writer_queue_peak = super::blobs::queue_peak(),
                        shader_cache_hits,
                        shader_cache_misses,
                        worker_priority_boosts = BOOSTS.load(Ordering::Relaxed),
                        slowest_first = slowest_first(),
                        compute_put_ahead = SLOWEST_FIRST_AHEAD.load(Ordering::Relaxed),
                        "pipelines: every queued one is made, the title gets its input"
                    );
                    // The workers' time by kind ([`Group`]): where a first start's time went.
                    let made_in = |g: Group| GROUP_FINISHED[g as usize].load(Ordering::Relaxed);
                    let secs_in = |g: Group| format!("{:.1}", secs(&GROUP_BUSY_NS[g as usize]));
                    tracing::info!(
                        large_made = made_in(Group::Large),
                        large_s = secs_in(Group::Large),
                        mesh_made = made_in(Group::Mesh),
                        mesh_s = secs_in(Group::Mesh),
                        other_compute_made = made_in(Group::Compute),
                        other_compute_s = secs_in(Group::Compute),
                        vertex_pixel_made = made_in(Group::Graphics),
                        vertex_pixel_s = secs_in(Group::Graphics),
                        "pipelines: the workers' time by kind since the start"
                    );
                    if quad_prewarm() {
                        tracing::info!(
                            quad_variants_at_creation = QUAD_AT_CREATION.load(Ordering::Relaxed),
                            "pipelines (HLE_QUAD_PREWARM): quad mask variants queued with their pipeline's creation"
                        );
                    }
                    if preload_asked(std::env::var("HLE_PRELOAD").ok().as_deref()) {
                        preload_done(made);
                    }
                }
                if !HOLD.load(Ordering::Relaxed) {
                    // A rebuild in play all made while the title still shows no picture (it makes
                    // its upscaler after its pipelines): the panel stays, at 100 %, over the
                    // picture shown again, until the title shows one or [`DONE_KEPT`] has passed.
                    let now = Instant::now();
                    if done_still_since.is_none()
                        && let Some(Shown::Card(card)) = &mut shown
                    {
                        card.finish();
                        crate::overlay::show_painted_at_top(wait_card::painter(card.clone()));
                    }
                    let since = *done_still_since.get_or_insert(now);
                    if keep_done_panel(shown.is_some(), crate::host::still_bar(), crate::host::title_still(now), now - since) {
                        if let Some(host) = crate::host::host() {
                            host.present_again();
                        }
                        continue;
                    }
                    // A change of the F10 menu made the title reset its frame with no pipeline to
                    // make: it shows no picture for a few seconds (run 7: 1.4 to 4.2 s). Its last one
                    // again, under "Applying settings", until it shows one or the window has passed.
                    let still = crate::host::title_still(now);
                    let recent = crate::host::reset_asked_within(now, APPLYING_WINDOW);
                    if (shown.is_none() || applying.is_some()) && applying_shown(crate::host::still_bar(), still, recent) {
                        if applying.is_none() {
                            applying = Some(now);
                            applying_card = None;
                            covered(&mut saving);
                            if !wait_card::on() {
                                crate::overlay::show_at_top(applying_panel());
                            }
                        }
                        // (The title stands still: its bar may move.)
                        if wait_card::on() {
                            let card = wait_card::applying(wait_card::slide(crate::host::now_ms()));
                            if applying_card.as_ref() != Some(&card) {
                                crate::overlay::show_painted_at_top(wait_card::painter(card.clone()));
                                applying_card = Some(card);
                            }
                        }
                        if let Some(host) = crate::host::host() {
                            host.present_again();
                        }
                        continue;
                    }
                    if let Some(since) = applying.take() {
                        crate::overlay::hide_top();
                        if applying_report() {
                            tracing::info!(
                                still_ms = (now - since + crate::host::STILL_AFTER).as_millis() as u64,
                                "settings applied by the title's frame reset: the picture stood still (Applying settings shown)"
                            );
                        }
                    }
                    done_still_since = None;
                    in_play_rebuild = false;
                    in_play_making = false;
                    batch_from = FINISHED.load(Ordering::Relaxed);
                    batch_began = Instant::now();
                    eta = None;
                    batch_made_from = super::blobs::MADE.load(Ordering::Relaxed);
                    batch_loaded_from = super::blobs::LOADED.load(Ordering::Relaxed);
                    batch_passed_from = super::blobs::PASSED_OVER.load(Ordering::Relaxed);
                    translated_from = super::KEPT[2].load(Ordering::Relaxed);
                    told = None;
                    groups_from = group_counts();
                    making.clear();
                    title = None;
                    said = [false; GROUPS];
                    if shown.take().is_some() {
                        crate::overlay::hide_top();
                    }
                    pace.clear();
                    // All made, and not all on the disk yet: said until it is.
                    if crate::host::still_bar() {
                        saving_look(&mut saving, super::blobs::queued_writes(), super::blobs::failed_writes(), None, now);
                    }
                    continue;
                }
            } else {
                empty_since = None;
                done_still_since = None;
                // Pipelines to make after all: "Rebuilding shaders" takes the panel's place.
                if applying.take().is_some() {
                    shown = None;
                }
            }
            let in_play = !hold && crate::host::still_bar();
            let now = Instant::now();
            in_play_making = in_play;
            // Shown once the title stands still while they are made (a draw waits for one, or the
            // title makes its renderer again), whatever their number: the picture froze for them.
            // A larger batch is shown even while the title goes on. Once shown, until all are made.
            in_play_rebuild = in_play_shown(in_play, in_play_rebuild, of, crate::host::title_still(now));
            pace.push_back((now, made));
            while pace.front().is_some_and(|(at, _)| now.duration_since(*at) > PACE_WINDOW) {
                pace.pop_front();
            }
            // A rebuild in play lasts seconds: its pace and time left are told sooner.
            let after = if in_play { PLAY_PACE_AFTER } else { PACE_AFTER };
            let rate = pace_after(pace.front().copied(), now, made, after);
            let counts = group_counts();
            let work: [wait_card::Work; GROUPS] = std::array::from_fn(|g| wait_card::Work {
                made: counts[g].finished.saturating_sub(groups_from[g].finished),
                busy_s: counts[g].busy_ns.saturating_sub(groups_from[g].busy_ns) as f64 / 1e9,
                units_done: counts[g].units_done.saturating_sub(groups_from[g].units_done) as f64,
                units_left: GROUP_UNITS_LEFT[g].load(Ordering::Relaxed) as f64,
                prior_s: wait_card::PRIOR_S[g],
            });
            let groups: [wait_card::Part; GROUPS] = std::array::from_fn(|g| wait_card::Part {
                made: work[g].made,
                left: GROUP_WAITING[g].load(Ordering::Relaxed),
                now: GROUP_NOW[g].load(Ordering::Relaxed),
            });
            making.push_back((now, GROUP_NOW.iter().map(|n| n.load(Ordering::Relaxed)).sum()));
            while making.front().is_some_and(|(at, _)| now.duration_since(*at) > PACE_WINDOW) {
                making.pop_front();
            }
            let workers = making.iter().map(|(_, n)| *n as f64).sum::<f64>() / making.len().max(1) as f64;
            // The time left is told from the work left in each group, at what each costs the
            // workers ([`wait_card::seconds_left`]): the count alone (a few a second of 99,222 while
            // the large programs are made, thousands a second for the vertex and pixel ones) said
            // hours, then seconds, for a first start of 24 minutes.
            let age = batch_began.elapsed();
            let after_eta = if in_play { after } else { wait_card::ETA_AFTER };
            eta = match wait_card::seconds_left(&work, workers) {
                Some(left) => wait_card::eta_told(eta, age, made >= of, left, after_eta),
                None => wait_card::eta_after(eta, age, made, of, rate, after_eta),
            };
            // (The first two: the large programs and the mesh pipelines.)
            for (i, slow) in groups.iter().enumerate().take(Group::Mesh as usize + 1) {
                if slow.left == 0 && slow.made > 0 && !said[i] {
                    said[i] = true;
                    let busy_s = format_args!("{:.1}", work[i].busy_s);
                    let secs = format_args!("{:.1}", age.as_secs_f64());
                    if i == Group::Large as usize {
                        tracing::info!(
                            large_programs = slow.made,
                            secs,
                            workers_s = busy_s,
                            made,
                            of,
                            "pipelines: the batch's large programs are made (compute, title program of 24 KiB or more)"
                        );
                    } else {
                        tracing::info!(
                            mesh_pipelines = slow.made,
                            secs,
                            workers_s = busy_s,
                            made,
                            of,
                            "pipelines: the batch's mesh pipelines are made (graphics with a mesh stage: the world's materials)"
                        );
                    }
                }
            }
            let left_s = eta.map(|(secs, _)| secs);
            let per_s = pace_after(pace.iter().find(|(at, _)| now.duration_since(*at) <= SHOWN_PACE_WINDOW).copied(), now, made, after);
            let doing = wait_card::doing(
                in_play,
                loaded,
                compiled,
                super::TRANSLATING_NOW.load(Ordering::Relaxed),
                super::blobs::in_driver_now(),
            );
            let listed = LISTED_QUEUED.load(Ordering::Relaxed);
            let title_key = wait_card::steady(&mut title, wait_card::title(doing, hold, listed, made, of), now);
            // (Ours: drawn anew when what it shows changes; the classic panel with the count.)
            let key = if wait_card::on() {
                // A rebuild in play lasts seconds, and they are told.
                let words = left_s.map(|s| if hold { wait_card::say_left(s) } else { wait_card::say_seconds_left(s) });
                let facts = wait_card::Facts {
                    title: title_key,
                    hold,
                    listed,
                    made,
                    of,
                    groups,
                    translated: super::KEPT[2].load(Ordering::Relaxed).saturating_sub(translated_from),
                    translating: super::TRANSLATING_NOW.load(Ordering::Relaxed),
                    queued: super::blobs::queued_writes(),
                    refused: super::blobs::failed_writes(),
                    kept: loaded + super::blobs::PASSED_OVER.load(Ordering::Relaxed).saturating_sub(batch_passed_from),
                    compiled,
                    per_s,
                    told: wait_card::held(&mut told, words, now),
                    stuck: wait_card::stuck(now.saturating_duration_since(last_made.1)),
                    // Nothing moves while the player plays.
                    slide: (hold || crate::host::title_still(now)).then(|| wait_card::slide(crate::host::now_ms())),
                };
                Shown::Card(wait_card::card(&facts, crate::overlay::wait_detail()))
            } else {
                Shown::Counts(made, of, loading_cache)
            };
            if !(hold || in_play_rebuild) {
                if crate::host::still_bar() {
                    saving_look(&mut saving, super::blobs::queued_writes(), super::blobs::failed_writes(), None, now);
                }
            } else if shown.as_ref() != Some(&key) {
                covered(&mut saving);
                if shown.is_none() {
                    tracing::info!(made, of, hold, "pipelines: the progress panel shown at the top of the picture");
                }
                match &key {
                    Shown::Card(card) => crate::overlay::show_painted_at_top(wait_card::painter(card.clone())),
                    Shown::Counts(..) => crate::overlay::show_at_top(progress_panel(made, of, loading_cache, rate)),
                }
                shown = Some(key);
            }
            // The title shows no picture while it waits for them: its last one again, under the panel.
            if in_play_rebuild && shown.is_some() && crate::host::title_still(now) {
                if let Some(host) = crate::host::host() {
                    host.present_again();
                }
                still_workers();
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread for their progress, the title is not held at its menu");
        note_hold_ended();
        publish_phase_flag(&QUEUE, &AVAILABLE, &HOLD, false);
    }
}

/// From how many entries still to be written the card says so once nothing is left to make: more
/// than a second's work on a fast disk. A start that loads what it kept queues none.
const SAVING_FROM: u64 = 1000;

/// [`SAVING_FROM`] where the run ends: the picture stands still, so sooner.
pub(super) const CLOSING_FROM: u64 = 200;

/// How long the card says that all is saved.
const SAVED_KEPT: Duration = Duration::from_secs(3);

/// What [`progress`] shows while pipelines are made: the counts of the classic panel, or our card.
#[derive(PartialEq)]
enum Shown {
    Counts(u64, u64, bool),
    Card(wait_card::Card),
}

/// The card of [`saving_look`]: rows of text (`HLE_UI=classic`), or ours.
#[derive(PartialEq)]
enum SavingCard {
    Text(crate::overlay::Panel),
    Painted(wait_card::Card),
}

/// The card of what is made and still being written to the disk ([`saving_look`]).
struct Saving {
    /// The most entries queued while it showed: its bar's whole.
    from: u64,
    /// (when, queued then), over the last [`PACE_WINDOW`].
    pace: VecDeque<(Instant, u64)>,
    /// The entries the disk had refused when it first showed.
    failed: u64,
    /// Since when none is queued.
    saved: Option<Instant>,
    /// The time left as the card words it, and since when ([`wait_card::held`]).
    told: Option<(String, Instant)>,
    /// The card as last shown: drawn anew only when it says something else.
    card: Option<SavingCard>,
}

/// What the card says of the entries still queued for the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SavingSays {
    Nothing,
    Left,
    Saved,
}

/// [`SavingSays`] for `queued` entries: from `least` on, then until none is left, and that all is
/// saved for [`SAVED_KEPT`]. `shown`: whether the card shows; `saved_for`: since when it has said
/// that all is saved (a few entries more do not bring the count back).
fn saving_says(shown: bool, queued: u64, saved_for: Option<Duration>, least: u64) -> SavingSays {
    match saved_for {
        _ if queued >= least => SavingSays::Left,
        None if shown && queued > 0 => SavingSays::Left,
        None if shown => SavingSays::Saved,
        Some(since) if since < SAVED_KEPT => SavingSays::Saved,
        _ => SavingSays::Nothing,
    }
}

/// One look of [`progress`] at the `queued` entries still to be written, nothing left to make: the
/// card at the top of the picture, or in the middle where the run ends, shown, brought up to date or
/// taken away. `failed`: how many the
/// disk has refused since the start; with one more of them than when the card first showed, it goes
/// without a word that all is saved. `closing`: the run ends when they are written, and in this time
/// at the latest ([`run_ends`]).
fn saving_look(saving: &mut Option<Saving>, queued: u64, failed: u64, closing: Option<Duration>, now: Instant) {
    let saved_for = saving.as_ref().and_then(|s| s.saved).map(|at| now.saturating_duration_since(at));
    let least = if closing.is_some() { CLOSING_FROM } else { SAVING_FROM };
    let says = saving_says(saving.is_some(), queued, saved_for, least);
    let refused = saving.as_ref().map_or(0, |s| failed.saturating_sub(s.failed));
    if says == SavingSays::Saved && refused > 0 {
        tracing::warn!(refused, "pipelines: the disk refused some of the made ones, the next start makes them again");
    }
    if says == SavingSays::Nothing || (says == SavingSays::Saved && refused > 0) {
        if saving.take().is_some() {
            crate::overlay::hide_top();
        }
        return;
    }
    let s = saving.get_or_insert_with(|| {
        tracing::info!(queued, closing = closing.is_some(), "pipelines: made ones still to be written to the disk, the card says so");
        Saving { from: queued, failed, pace: VecDeque::new(), saved: None, told: None, card: None }
    });
    if says == SavingSays::Left {
        s.saved = None;
    } else if s.saved.is_none() {
        s.saved = Some(now);
        tracing::info!(written = s.from, "pipelines: every made one is on the disk");
    }
    s.from = s.from.max(queued);
    s.pace.push_back((now, queued));
    while s.pace.front().is_some_and(|(at, _)| now.duration_since(*at) > PACE_WINDOW) {
        s.pace.pop_front();
    }
    let per_s = s.pace.front().and_then(|&(at, then)| {
        let secs = now.duration_since(at).as_secs_f64();
        (secs >= PACE_AFTER.as_secs_f64() && then > queued).then(|| (then - queued) as f64 / secs)
    });
    let left = if says == SavingSays::Saved { 0 } else { queued };
    let end_now = SAYS_END_NOW.load(Ordering::Acquire);
    let card = if wait_card::on() {
        let words = wait_card::saving_left_s(closing, left, per_s).map(wait_card::say_seconds_left);
        SavingCard::Painted(wait_card::saving_card(
            &wait_card::SavingFacts {
                closing: closing.is_some(),
                end_now,
                from: s.from,
                left,
                refused,
                all_made: LISTED_QUEUED.load(Ordering::Relaxed)
                    && WAITING.load(Ordering::Relaxed) == 0
                    && super::TRANSLATING_NOW.load(Ordering::Relaxed) == 0,
                per_s,
                told: wait_card::held(&mut s.told, words, now),
            },
            crate::overlay::wait_detail(),
        ))
    } else {
        SavingCard::Text(wait_card::saving_panel(closing, s.from, left, per_s, end_now))
    };
    if s.card.as_ref() != Some(&card) {
        if closing.is_some() {
            crate::overlay::top_in_middle();
        }
        match &card {
            SavingCard::Text(panel) => crate::overlay::show_at_top(panel.clone()),
            SavingCard::Painted(card) => crate::overlay::show_painted_at_top(wait_card::painter(card.clone())),
        }
        s.card = Some(card);
    }
}

/// Another card took the place of [`saving_look`]'s: it is drawn anew after it, its count going on.
fn covered(saving: &mut Option<Saving>) {
    if let Some(s) = saving {
        s.card = None;
    }
}

/// How far back the pace of the progress panel looks.
const PACE_WINDOW: Duration = Duration::from_secs(12);

/// A batch smaller than this after the hold is not shown: a handful made in play would flash the bar.
const SHOWN_FROM: u64 = 10;

/// How often the progress is looked at during a rebuild in play: the picture shown again under the
/// panel ([`crate::host::Host::present_again`]) moves this often.
const PLAY_LOOK: Duration = Duration::from_millis(100);

/// Whether pipelines made in play show the panel: the bar is on and not at the hold (`in_play`),
/// and it shows already, or the title stands still while they are made (any number), or the batch
/// is [`SHOWN_FROM`] or more.
fn in_play_shown(in_play: bool, shown: bool, of: u64, title_still: bool) -> bool {
    in_play && (shown || title_still || of >= SHOWN_FROM)
}

/// How long after a change of the F10 menu asks for the title's frame reset a standstill of the
/// title shows "Applying settings": run 7's longest pause was 4.2 s after the change.
const APPLYING_WINDOW: Duration = Duration::from_secs(10);

/// Whether "Applying settings" shows: the bar is on (`HLE_REBUILD_BAR`), the title has shown no
/// picture for [`crate::host::STILL_AFTER`], and a frame reset was asked for within
/// [`APPLYING_WINDOW`]. (With pipelines to make, "Rebuilding shaders" shows instead.)
fn applying_shown(bar_on: bool, title_still: bool, reset_recent: bool) -> bool {
    bar_on && title_still && reset_recent
}

/// The line said once per pause, behind `HLE_APPLYING_REPORT=1` (or `HLE_LOG_REPORTS=1`).
fn applying_report() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    hle_core::logging::report_on(&ON, "HLE_APPLYING_REPORT")
}

/// "Applying settings" as rows of text (`HLE_UI=classic`): the words alone, nothing is counted.
fn applying_panel() -> crate::overlay::Panel {
    use crate::overlay::{Band, Panel, Row, Span, Tone};
    const COLUMNS: u16 = 54;
    Panel {
        columns: COLUMNS,
        rows: vec![Row {
            band: Band::Plain,
            spans: vec![Span { column: 0, text: hle_core::i18n::text("overlay.wait.applying").into(), tone: Tone::Text }],
        }],
    }
    .fit(COLUMNS)
}

/// How long the panel of a rebuild in play, all made, stays while the title still shows no picture.
const DONE_KEPT: Duration = Duration::from_secs(3);

/// Whether the panel of a rebuild in play, all made `done_for` ago, stays: it was shown, the bar is
/// on, the title still shows no picture, and not for longer than [`DONE_KEPT`].
fn keep_done_panel(shown: bool, bar_on: bool, title_still: bool, done_for: Duration) -> bool {
    shown && bar_on && title_still && done_for < DONE_KEPT
}

/// From when the pace is told: at the hold, two seconds of it; in play, where a rebuild lasts a
/// few seconds, one.
const PACE_AFTER: Duration = Duration::from_secs(2);
const PLAY_PACE_AFTER: Duration = Duration::from_secs(1);

/// How far back the pace the wait card shows ("52/s") looks: a few seconds,
/// so it follows the work live rather than the average since the start.
const SHOWN_PACE_WINDOW: Duration = Duration::from_secs(4);

/// The pace the wait card shows: pipelines made a second over the last
/// [`SHOWN_PACE_WINDOW`] of `pace` (when, made then; oldest first), once two
/// seconds of it are there: none before, rather than a number that is not one.
#[cfg(test)]
fn shown_pace(pace: &VecDeque<(Instant, u64)>, now: Instant, made: u64) -> Option<f64> {
    pace_of(pace.iter().find(|(at, _)| now.duration_since(*at) <= SHOWN_PACE_WINDOW).copied(), now, made)
}

/// Pipelines made a second since `first` (when, made then), once it is two
/// seconds back: none before.
#[cfg(test)]
fn pace_of(first: Option<(Instant, u64)>, now: Instant, made: u64) -> Option<f64> {
    pace_after(first, now, made, PACE_AFTER)
}

/// [`pace_of`], once `first` is `after` back.
fn pace_after(first: Option<(Instant, u64)>, now: Instant, made: u64, after: Duration) -> Option<f64> {
    let (at, then) = first?;
    let secs = now.duration_since(at).as_secs_f64();
    (secs >= after.as_secs_f64() && secs > 0.0).then(|| made.saturating_sub(then) as f64 / secs)
}

/// The time left at `rate` a second for `left` more, as the panel says it.
fn time_left(left: u64, rate: f64) -> String {
    say_seconds(left as f64 / rate)
}

/// A time left as the panels say it: "~40 s", "~6 min".
fn say_seconds(secs: f64) -> String {
    if secs < 60.0 { format!("~{:.0} s", secs.max(1.0)) } else { format!("~{:.0} min", (secs / 60.0).ceil()) }
}

/// The progress panel (slimmer, and with what the wait
/// needs): one line, what is being done on the left and the part done, the
/// count, the pace and the time left on the right, a thin bar under it,
/// amber while compiling and teal while loading the cache. Widened for a
/// title longer than the English one ([`crate::overlay::Panel::fit`]).
fn progress_panel(made: u64, of: u64, loading_cache: bool, rate: Option<f64>) -> crate::overlay::Panel {
    use crate::overlay::{Band, Panel, Row, Span, Tone};
    const COLUMNS: u16 = 54;
    const COMPILING: [u8; 3] = [242, 166, 59];
    const LOADING: [u8; 3] = [79, 209, 197];
    let key = if loading_cache { "overlay.loading_pipelines" } else { "overlay.compiling_pipelines" };
    let title = hle_core::i18n::text(key);
    let part = (made * 100).checked_div(of).unwrap_or(100);
    let mut count = format!("{part}%  {made}/{of}");
    if let Some(rate) = rate.filter(|r| *r >= 0.5) {
        count.push_str(&format!("  {rate:.0}/s  {}", time_left(of.saturating_sub(made), rate)));
    }
    let count_w = hle_core::i18n::display_width(&count) as u16;
    let filled = (made * u64::from(u16::MAX)).checked_div(of).map_or(u16::MAX, |f| f as u16);
    let colour = if loading_cache { LOADING } else { COMPILING };
    Panel {
        columns: COLUMNS,
        rows: vec![
            Row {
                band: Band::Plain,
                spans: vec![
                    Span { column: 0, text: title.into(), tone: Tone::Text },
                    Span { column: COLUMNS.saturating_sub(count_w), text: count, tone: Tone::Value },
                ],
            },
            Row { band: Band::Meter { parts: vec![(filled, colour)], mark: None, thick: 2 }, spans: Vec::new() },
        ],
    }
    .fit(COLUMNS)
}

/// The wait for the pipelines in our look: a small card with what is being done in two words, the
/// time left and three steps, always in this order: shaders, pipelines (with the two slow kinds
/// under them) and saved to disk, each with its count ("1,425 / 89,529   24 now") and its bar, or a
/// check mark once nothing of it is left. A total that is not known is not written: its bar has a
/// piece that moves instead. How much is said: [`WaitDetail`]. The card is decided here ([`card`],
/// [`saving_card`]) and painted off the present ([`painter`]). `HLE_UI=classic` shows the panels of
/// text as before.
mod wait_card {
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    use std::time::{Duration, Instant};

    use hle_core::i18n;
    use hle_core::palette::{self, Rgb};

    use super::canvas::{self, Canvas, Ink};
    use crate::overlay::{Band, Painter, Panel, Row, Span, Tone, WaitDetail};

    const COLUMNS: u16 = 54;

    static SWITCH: AtomicU8 = AtomicU8::new(0);

    pub(super) fn on() -> bool {
        match SWITCH.load(Relaxed) {
            1 => false,
            2 => true,
            _ => {
                let on = !std::env::var("HLE_UI").unwrap_or_default().trim().eq_ignore_ascii_case("classic");
                SWITCH.store(if on { 2 } else { 1 }, Relaxed);
                on
            }
        }
    }

    /// A kind of pipeline in the batch ([`super::Group`]): made, left to make, and being made now.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct Part {
        pub(super) made: u64,
        pub(super) left: u64,
        pub(super) now: u64,
    }

    /// The kinds' names, in [`super::Group`]'s order: the first two are the slow ones.
    const PARTS: [&str; super::GROUPS] =
        ["overlay.wait.big", "overlay.wait.mesh", "overlay.wait.compute", "overlay.wait.graphics"];

    /// One group's work in the batch ([`seconds_left`]): made, the workers' seconds they took,
    /// their units ([`super::Pending::units`]) made and left, and what a unit cost before any is
    /// made ([`PRIOR_S`]).
    #[derive(Clone, Copy, Debug, Default)]
    pub(super) struct Work {
        pub(super) made: u64,
        pub(super) busy_s: f64,
        pub(super) units_done: f64,
        pub(super) units_left: f64,
        pub(super) prior_s: f64,
    }

    /// Workers' seconds a unit, per [`super::Group`], from the cold run of 2026-12-17 (a new
    /// driver, both caches empty, 24 workers, 34,342 s of their time): the 783 large programs
    /// (47,330,872 bytes) some 14,500 s of the 10.4 minutes of compute, the 1,899 other compute
    /// programs (12,301,896 bytes) the rest of them, the 40,210 mesh pipelines 12.6 minutes
    /// (18,144 s), the 56,330 vertex and pixel ones some 576 s. Only their ratios count once a
    /// group is made ([`seconds_left`]).
    pub(super) const PRIOR_S: [f64; 4] = [14_500.0 / 47_330_872.0, 0.451, 470.0 / 12_301_896.0, 0.0102];

    /// Made in a group before its own pace is taken: fewer say little (the largest programs come
    /// first).
    const SEEN_FROM: u64 = 8;

    /// The wall seconds the batch's work left takes `workers` (those making pipelines, on average
    /// over the last looks): per group its units left at what a unit has cost it in this batch, or
    /// for a group none of which is made yet at its [`PRIOR_S`] scaled as the groups made compare
    /// with theirs (a start that loads what it kept costs a thousandth of a cold one). `None`
    /// with nothing left.
    pub(super) fn seconds_left(work: &[Work; 4], workers: f64) -> Option<f64> {
        let seen = |w: &&Work| w.made >= SEEN_FROM && w.busy_s > 0.0 && w.units_done > 0.0;
        let (busy, reckoned) =
            work.iter().filter(seen).fold((0.0, 0.0), |(b, r), w| (b + w.busy_s, r + w.prior_s * w.units_done));
        let scale = if reckoned > 0.0 { (busy / reckoned).clamp(1e-4, 1e3) } else { 1.0 };
        let left: f64 = work
            .iter()
            .map(|w| w.units_left * if seen(&w) { w.busy_s / w.units_done } else { w.prior_s * scale })
            .sum();
        (work.iter().any(|w| w.units_left > 0.0)).then(|| left / workers.max(1.0))
    }

    /// The time left shown, from [`seconds_left`]'s reckoning (`left`): from a batch's `after` on,
    /// told again at each look and damped as [`eta_after`]; none once all are made (`done`).
    pub(super) fn eta_told(
        prev: Option<(f64, std::time::Duration)>,
        age: std::time::Duration,
        done: bool,
        left: f64,
        after: std::time::Duration,
    ) -> Option<(f64, std::time::Duration)> {
        if age < after || done || !left.is_finite() {
            return None;
        }
        Some((damped(prev, age, Some(left))?.max(1.0), age))
    }

    /// The time shown runs down with the clock and moves a third of the way to each new reckoning.
    fn damped(prev: Option<(f64, std::time::Duration)>, age: std::time::Duration, now: Option<f64>) -> Option<f64> {
        let ran_down = prev.map(|(secs, at)| (secs - age.saturating_sub(at).as_secs_f64()).max(0.0));
        match (ran_down, now) {
            (Some(p), Some(n)) => Some(p + (n - p) / 3.0),
            (p, n) => p.or(n),
        }
    }

    /// Loading the kept ones while they are most of the batch, compiling otherwise (a first start
    /// compiles them all, a batch with both says what most of it is).
    pub(super) fn key(loaded: u64, compiled: u64) -> &'static str {
        if loaded > 0 && loaded >= compiled { "overlay.wait.loading" } else { "overlay.wait.compiling" }
    }

    /// What the workers do now: in play "Rebuilding pipelines"; "Translating shaders" while more
    /// of our translations run than pipeline creations in the driver (`translating`,
    /// `in_driver`); else loading or compiling pipelines ([`key`]).
    pub(super) fn doing(in_play: bool, loaded: u64, compiled: u64, translating: u64, in_driver: u64) -> &'static str {
        if in_play {
            "overlay.wait.rebuilding"
        } else if translating > in_driver {
            "overlay.wait.translating"
        } else {
            key(loaded, compiled)
        }
    }

    /// The title at the hold with nothing in the queue: the list of earlier runs still being read,
    /// or all made; else `doing` ([`doing`]).
    pub(super) fn title(doing: &'static str, hold: bool, listed: bool, made: u64, of: u64) -> &'static str {
        match (hold && made >= of, listed) {
            (true, false) => "overlay.wait.reading",
            (true, true) if of > 0 => "overlay.wait.ready",
            _ => doing,
        }
    }

    /// How long another title must hold before it is shown: the workers go from one step to the
    /// next many times a second, and the title would flicker.
    pub(super) const STEADY: std::time::Duration = std::time::Duration::from_secs(1);

    /// The title shown: `now_key` ([`doing`]) once it has held for [`STEADY`]. `state`: the one
    /// shown, the one that would take its place, and since when.
    pub(super) fn steady(
        state: &mut Option<(&'static str, &'static str, std::time::Instant)>,
        now_key: &'static str,
        now: std::time::Instant,
    ) -> &'static str {
        let s = state.get_or_insert((now_key, now_key, now));
        if now_key != s.1 {
            (s.1, s.2) = (now_key, now);
        }
        if s.1 != s.0 && now.duration_since(s.2) >= STEADY {
            s.0 = s.1;
        }
        s.0
    }

    /// The time left the card shows: from a batch's [`ETA_AFTER`] on, told again at each look and
    /// damped. Told from the recent pace (`rate`, the last [`super::PACE_WINDOW`]) and never more
    /// than the batch's own average so far would take: the slowest pipelines are made first
    /// (`HLE_SLOWEST_FIRST`), so those left are on average no slower than those made, and the
    /// first pace alone said hours for a few minutes' work (2026-12-09: "1 % · ~907 min"). Damped:
    /// the time shown runs down with the clock and moves a third of the way to each new reckoning.
    /// `prev` and the result: (seconds left, the batch's age then).
    #[cfg(test)]
    pub(super) fn eta(
        prev: Option<(f64, std::time::Duration)>,
        age: std::time::Duration,
        made: u64,
        of: u64,
        rate: Option<f64>,
    ) -> Option<(f64, std::time::Duration)> {
        eta_after(prev, age, made, of, rate, ETA_AFTER)
    }

    /// [`eta`] told from a batch's `after` on (a rebuild in play: sooner).
    pub(super) fn eta_after(
        prev: Option<(f64, std::time::Duration)>,
        age: std::time::Duration,
        made: u64,
        of: u64,
        rate: Option<f64>,
        after: std::time::Duration,
    ) -> Option<(f64, std::time::Duration)> {
        if age < after || made >= of {
            return None;
        }
        let left = of.saturating_sub(made) as f64;
        let recent = rate.filter(|r| *r > 0.0).map(|r| left / r);
        let average = (made > 0).then(|| age.as_secs_f64() / made as f64 * left);
        let now = match (recent, average) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        Some((damped(prev, age, now)?.max(1.0), age))
    }

    pub(super) const ETA_AFTER: std::time::Duration = std::time::Duration::from_secs(5);

    /// What sets the parts of the line apart: spaces only.
    const GAP: &str = "   ";

    /// The count (numbers, no percentage: the user, 2026-12-17), the pace a second (`per_s`, none
    /// in a batch's first seconds) and the time left (`left_s`, "estimating..." until there is
    /// one), set apart by [`GAP`]; pace and time left only while some are still to make.
    pub(super) fn count(made: u64, of: u64, per_s: Option<f64>, left_s: Option<f64>, language: &str) -> String {
        let mut count = format!("{} / {}", grouped(made, language), grouped(of, language));
        if made < of {
            if let Some(per_s) = per_s.filter(|r| r.is_finite() && *r >= 0.0) {
                count.push_str(&format!("{GAP}{}/s", grouped(per_s.round() as u64, language)));
            }
            let eta = left_s.map_or_else(|| hle_core::i18n::text("overlay.wait.estimating").to_owned(), super::say_seconds);
            count.push_str(&format!("{GAP}{eta}"));
        }
        count
    }

    /// A count with its thousands set apart as the language writes them (25,120 · 25.120 · 25 120).
    pub(super) fn grouped(n: u64, language: &str) -> String {
        let sep = match language.split('-').next().unwrap_or("") {
            "it" | "de" | "es" | "pt" | "tr" => '.',
            "fr" | "pl" | "ru" => ' ',
            _ => ',',
        };
        let digits = n.to_string();
        let mut out = String::with_capacity(digits.len() + digits.len() / 3);
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(sep);
            }
            out.push(c);
        }
        out
    }

    /// The bar's part done, in 65,535ths.
    fn filled(made: u64, of: u64) -> u16 {
        (made * u64::from(u16::MAX)).checked_div(of).map_or(u16::MAX, |v| v as u16)
    }

    /// [`saving_card`] as rows of text (`HLE_UI=classic`): the
    /// title and the count of those written, the pace and the time left over a bar in the ice of
    /// what is kept; under it that the player can play but not close the game yet or, `closing`,
    /// that it closes by itself, in that time at the latest: no longer one is said. `end_now`: and
    /// then how to close it at once, and what that costs. With none of `from` left: that all is
    /// saved, alone.
    pub(super) fn saving_panel(
        closing: Option<std::time::Duration>,
        from: u64,
        left: u64,
        per_s: Option<f64>,
        end_now: bool,
    ) -> Panel {
        let (title, note) = match (closing.is_some(), left) {
            (true, _) => ("overlay.wait.closing", Some("overlay.wait.closing_note")),
            (false, 0) => ("overlay.wait.saved", None),
            (false, _) => ("overlay.wait.saving", Some("overlay.wait.saving_note")),
        };
        let left_s = saving_left_s(closing, left, per_s);
        let written = from.saturating_sub(left);
        let count = count(written, from, per_s, left_s, hle_core::i18n::language());
        let count_w = hle_core::i18n::display_width(&count) as u16;
        let mut rows = vec![
            Row {
                band: Band::Plain,
                spans: vec![
                    Span { column: 0, text: hle_core::i18n::text(title).into(), tone: Tone::Text },
                    Span { column: COLUMNS.saturating_sub(count_w), text: count, tone: Tone::Rgb(palette::ICE) },
                ],
            },
            Row { band: Band::Meter { parts: vec![(filled(written, from), palette::ICE)], mark: None, thick: 3 }, spans: Vec::new() },
        ];
        let at_once = (closing.is_some() && end_now).then_some(("overlay.wait.closing_now", Tone::Text));
        for (note, tone) in note.map(|n| (n, Tone::Dim)).into_iter().chain(at_once) {
            let text = hle_core::i18n::text(note).into();
            rows.push(Row { band: Band::Plain, spans: vec![Span { column: 0, text, tone }] });
        }
        Panel { columns: COLUMNS, rows }.fit(if closing.is_some() { CLOSING_COLUMNS } else { COLUMNS })
    }

    /// The least width of the card of a game that closes: room for its count at the longest, so
    /// that it does not move about in the middle of the picture while it counts.
    const CLOSING_COLUMNS: u16 = 62;

    /// The seconds the `left` entries take the disk at `per_s` a second, no more than the run still
    /// has where it is `closing`; none while there is no pace.
    pub(super) fn saving_left_s(closing: Option<Duration>, left: u64, per_s: Option<f64>) -> Option<f64> {
        let most = closing.map_or(f64::INFINITY, |c| c.as_secs_f64());
        per_s.filter(|r| *r > 0.0 && left > 0).map(|r| (left as f64 / r).min(most))
    }

    /// The time left at the hold: whole minutes, then that less than one is left.
    pub(super) fn say_left(secs: f64) -> String {
        if secs < 60.0 { i18n::text("overlay.wait.under_minute").to_owned() } else { say_seconds_left(secs) }
    }

    /// The time left where it is a matter of seconds: "~18 s left".
    pub(super) fn say_seconds_left(secs: f64) -> String {
        i18n::format("overlay.wait.left", &[&super::say_seconds(secs)])
    }

    /// How long the time left stands before it says another one.
    pub(super) const TOLD_KEPT: Duration = Duration::from_secs(3);

    /// The words of the time left to show, for the `new` ones: those shown before (`state`, and
    /// since when) until they have stood for [`TOLD_KEPT`]. None at once when there is no time.
    pub(super) fn held(state: &mut Option<(String, Instant)>, new: Option<String>, now: Instant) -> Option<String> {
        let Some(new) = new else {
            *state = None;
            return None;
        };
        let stands = |(old, at): &(String, Instant)| *old == new || now.saturating_duration_since(*at) < TOLD_KEPT;
        if !state.as_ref().is_some_and(stands) {
            *state = Some((new, now));
        }
        state.as_ref().map(|s| s.0.clone())
    }

    /// How long nothing is finished before the card says so and tells no time: past the longest a
    /// single program has taken a driver (183 s).
    const STUCK_AFTER: Duration = Duration::from_secs(200);

    /// The minutes nothing was finished in, from [`STUCK_AFTER`] on.
    pub(super) fn stuck(idle: Duration) -> Option<u64> {
        (idle >= STUCK_AFTER).then(|| idle.as_secs() / 60)
    }

    /// The places of the piece that moves in a bar whose total is not known, and how long it stands
    /// at each.
    const PLACES: u64 = 16;
    const PLACE_MS: u64 = 250;

    /// Where that piece is at `ms`.
    pub(super) fn slide(ms: u64) -> u8 {
        (ms / PLACE_MS % PLACES) as u8
    }

    /// Where a step is.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum State {
        /// Not begun.
        Waits,
        /// Under way: its share in thousandths, none while its total is not known.
        Under(Option<u16>),
        /// Nothing of it is left.
        Done,
        /// The disk refused some of it.
        Refused,
    }

    /// A line of the card: a step, or a kind of pipeline under the second one (`part`).
    #[derive(Clone, Debug, PartialEq)]
    pub(super) struct Step {
        pub(super) name: &'static str,
        pub(super) part: bool,
        pub(super) state: State,
        /// "1,425 / 89,529", and the widest it gets while its total stands.
        pub(super) count: String,
        room: String,
        /// "24 now", or nothing.
        pub(super) now: String,
        colour: Rgb,
    }

    /// The card as it shows: painted anew only when one of these changes.
    #[derive(Clone, Debug, PartialEq)]
    pub(super) struct Card {
        detail: WaitDetail,
        /// In the middle of the picture, where the run ends.
        large: bool,
        pub(super) title: &'static str,
        /// The time left, or why none is told (`stuck`: nothing is finished any more).
        pub(super) told: String,
        pub(super) stuck: bool,
        /// Pipelines (or entries) a second ([`WaitDetail::Full`]).
        pub(super) rate: String,
        /// The mark's parts filled, of [`TENTHS`].
        pub(super) tenths: u8,
        /// The one bar and its share ([`WaitDetail::Minimal`]).
        pub(super) whole: State,
        pub(super) percent: Option<u64>,
        pub(super) steps: Vec<Step>,
        /// Under the steps; `true` for what the player must see.
        pub(super) notes: Vec<(String, bool)>,
        /// Where the piece that moves is, if a bar has one and nothing is played meanwhile.
        slide: Option<u8>,
    }

    impl Card {
        /// The pipelines are all made, and nothing is left to look at them for: the card says so.
        /// (What the disk still has to write stays as it was.)
        pub(super) fn finish(&mut self) {
            self.title = i18n::text("overlay.wait.ready");
            (self.told, self.stuck, self.rate) = (String::new(), false, String::new());
            (self.tenths, self.percent, self.whole) = (TENTHS, Some(100), State::Done);
            // (The last step is the disk's.)
            let made = self.steps.len().saturating_sub(1);
            for step in &mut self.steps[..made] {
                step.state = State::Done;
                step.now = String::new();
                if !step.room.is_empty() {
                    step.count = step.room.clone();
                }
            }
        }
    }

    /// What is known of the batch at one look.
    pub(super) struct Facts {
        /// The title's key ([`title`], held by [`steady`]).
        pub(super) title: &'static str,
        /// The title is held at its menu for them.
        pub(super) hold: bool,
        /// The list of earlier runs is queued: the total stands.
        pub(super) listed: bool,
        pub(super) made: u64,
        pub(super) of: u64,
        /// By [`super::Group`].
        pub(super) groups: [Part; super::GROUPS],
        /// Shaders translated (or read from their cache) in this batch, and being translated now.
        pub(super) translated: u64,
        pub(super) translating: u64,
        /// Entries still to be written, and those the disk refused since the start.
        pub(super) queued: u64,
        pub(super) refused: u64,
        /// Pipelines the disk had from before, and those compiled, in this batch.
        pub(super) kept: u64,
        pub(super) compiled: u64,
        pub(super) per_s: Option<f64>,
        /// The time left in words ([`held`]).
        pub(super) told: Option<String>,
        /// [`stuck`].
        pub(super) stuck: Option<u64>,
        pub(super) slide: Option<u8>,
    }

    /// The part done in thousandths, never the whole: that is [`State::Done`]'s.
    fn thousandths(done: u64, of: u64) -> u16 {
        (done * 1000).checked_div(of).map_or(0, |v| v.min(990) as u16)
    }

    /// The part done in percent: 99 at most until `all` is done.
    pub(super) fn percent(done: u64, of: u64, all: bool) -> u64 {
        if all { 100 } else { u64::from(thousandths(done, of)) / 10 }
    }

    /// The mark's parts: a citrus slice's.
    const TENTHS: u8 = 10;

    /// How many of them are filled: the last one only when `all` is done.
    pub(super) fn tenths(done: u64, of: u64, all: bool) -> u8 {
        if all { TENTHS } else { (thousandths(done, of) / 100) as u8 }
    }

    fn per_second(per_s: Option<f64>, language: &str) -> String {
        per_s
            .filter(|r| r.is_finite() && *r >= 0.5)
            .map_or_else(String::new, |r| format!("{}/s", grouped(r.round() as u64, language)))
    }

    fn done_of(done: u64, of: u64, language: &str) -> String {
        format!("{} / {}", grouped(done, language), grouped(of, language))
    }

    fn step(name: &'static str, state: State, colour: Rgb) -> Step {
        Step { name: i18n::text(name), part: false, state, count: String::new(), room: String::new(), now: String::new(), colour }
    }

    /// The card at one look while pipelines are made.
    pub(super) fn card(f: &Facts, detail: WaitDetail) -> Card {
        let language = i18n::language();
        let now = |n: u64| match n {
            0 => String::new(),
            n => i18n::format("overlay.wait.big_now", &[&grouped(n, language)]),
        };
        // (A shader is translated for a pipeline that waits for it: with none of those left, and
        // the list whole, none of these is.)
        let made = f.listed && f.of > 0 && f.made >= f.of;
        let translated = made && f.translating == 0;
        let saved = made && f.queued == 0 && f.refused == 0;
        let all = translated && saved;
        let under = |done: bool, begun: bool, share: Option<u16>| match (done, begun) {
            (true, _) => State::Done,
            (_, true) => State::Under(share),
            _ => State::Waits,
        };
        let share = f.listed.then(|| thousandths(f.made, f.of));
        let mut steps = Vec::new();
        if detail != WaitDetail::Minimal {
            // How many shaders the queue needs is not known: only those done.
            let mut shaders = step(
                "overlay.wait.step.shaders",
                under(translated, f.translated + f.translating > 0, None),
                palette::ACCENT,
            );
            if f.translated > 0 {
                shaders.count = grouped(f.translated, language);
            }
            shaders.now = now(f.translating);
            steps.push(shaders);

            let loading = f.title == "overlay.wait.loading";
            let mut pipelines = step(
                "overlay.wait.step.pipelines",
                under(made, f.of > 0 || !f.listed, share),
                if loading { palette::ICE } else { palette::ACCENT },
            );
            if f.listed && f.of > 0 {
                pipelines.count = done_of(f.made, f.of, language);
                pipelines.room = done_of(f.of, f.of, language);
            } else if f.made > 0 {
                pipelines.count = grouped(f.made, language);
            }
            pipelines.now = now(if made { 0 } else { f.groups.iter().map(|g| g.now).sum() });
            steps.push(pipelines);

            // The two slow kinds, or all of them; not one the batch has none of.
            let kinds = if detail == WaitDetail::Full { super::GROUPS } else { 2 };
            for (g, name) in f.groups.iter().zip(PARTS).take(kinds) {
                let of = g.made + g.left;
                if of == 0 {
                    continue;
                }
                let state = under(
                    f.listed && g.left == 0,
                    g.made + g.now > 0,
                    f.listed.then(|| thousandths(g.made, of)),
                );
                let mut part = step(name, state, palette::ZEST);
                part.part = true;
                if f.listed {
                    part.count = done_of(g.made, of, language);
                    part.room = done_of(of, of, language);
                } else {
                    part.count = grouped(g.made, language);
                }
                part.now = now(if g.left > 0 { g.now } else { 0 });
                steps.push(part);
            }

            let mut disk = step(
                "overlay.wait.step.saved",
                if f.refused > 0 { State::Refused } else { under(saved, f.queued + f.compiled > 0, None) },
                palette::ICE,
            );
            if f.refused > 0 {
                disk.count = i18n::format("overlay.wait.refused", &[&grouped(f.refused, language)]);
            } else if f.queued > 0 {
                disk.count = i18n::format("overlay.wait.to_write", &[&grouped(f.queued, language)]);
            }
            steps.push(disk);
        }

        let mut notes = Vec::new();
        let full = detail == WaitDetail::Full;
        if full && f.kept + f.compiled > 0 {
            let said = [grouped(f.kept, language), grouped(f.compiled, language)];
            notes.push((i18n::format("overlay.wait.kept", &[&said[0], &said[1]]), false));
        }
        if f.hold && !made && detail != WaitDetail::Minimal {
            notes.push((i18n::text("overlay.wait.cpu").to_owned(), false));
            notes.push((i18n::text("overlay.wait.keeps").to_owned(), false));
            if full && f.compiled > f.kept {
                notes.push((i18n::text("overlay.wait.first").to_owned(), false));
            }
        }

        let told = match (f.stuck, &f.told) {
            _ if f.made >= f.of => String::new(),
            (Some(minutes), _) => i18n::format("overlay.wait.stuck", &[&minutes]),
            (None, Some(told)) => told.clone(),
            (None, None) => i18n::text("overlay.wait.estimating").to_owned(),
        };
        let minimal = detail == WaitDetail::Minimal;
        let whole = if minimal { under(all, true, share) } else { State::Waits };
        Card {
            detail,
            large: false,
            title: i18n::text(f.title),
            told,
            stuck: f.stuck.is_some() && f.made < f.of,
            rate: if full && !made { per_second(f.per_s, language) } else { String::new() },
            tenths: if minimal || !f.listed { 0 } else { tenths(f.made, f.of, all) },
            whole,
            percent: (minimal && f.listed && f.of > 0).then(|| percent(f.made, f.of, all)),
            slide: f.slide.filter(|_| whole == State::Under(None) || steps.iter().any(|s| s.state == State::Under(None))),
            steps,
            notes,
        }
    }

    /// What is known at one look at what is still to be written ([`super::saving_look`]).
    pub(super) struct SavingFacts {
        /// The run ends when they are written.
        pub(super) closing: bool,
        /// Asked to end once more: how to do it at once is said.
        pub(super) end_now: bool,
        /// The most entries queued while the card showed, those left, and those the disk refused.
        pub(super) from: u64,
        pub(super) left: u64,
        pub(super) refused: u64,
        /// No pipeline waits and no shader is being translated.
        pub(super) all_made: bool,
        pub(super) per_s: Option<f64>,
        pub(super) told: Option<String>,
    }

    /// The card of what is made and still being written to the disk: the same three steps, the first
    /// two done, and what the player can do meanwhile; once none is left, that all is saved.
    pub(super) fn saving_card(f: &SavingFacts, detail: WaitDetail) -> Card {
        let language = i18n::language();
        let (title, note) = match (f.closing, f.left) {
            (true, _) => ("overlay.wait.closing", Some("overlay.wait.closing_note")),
            (false, 0) => ("overlay.wait.saved", None),
            (false, _) => ("overlay.wait.saving", Some("overlay.wait.saving_note")),
        };
        let written = f.from.saturating_sub(f.left).saturating_sub(f.refused);
        let saved = f.left == 0 && f.refused == 0;
        let state = match (saved, f.left) {
            (true, _) => State::Done,
            (false, 0) => State::Refused,
            _ => State::Under(Some(thousandths(written, f.from))),
        };
        let minimal = detail == WaitDetail::Minimal;
        let mut steps = Vec::new();
        if !minimal {
            // (Where the run ends some may be left unmade: no mark for them.)
            let before = if f.all_made { State::Done } else { State::Waits };
            steps.push(step("overlay.wait.step.shaders", before, palette::ACCENT));
            steps.push(step("overlay.wait.step.pipelines", before, palette::ACCENT));
            let mut disk = step("overlay.wait.step.saved", state, palette::ICE);
            disk.count = done_of(written, f.from, language);
            disk.room = done_of(f.from, f.from, language);
            steps.push(disk);
        }
        let mut notes = Vec::new();
        if f.refused > 0 {
            notes.push((i18n::format("overlay.wait.refused", &[&grouped(f.refused, language)]), true));
        }
        notes.extend(note.map(|n| (i18n::text(n).to_owned(), false)));
        if f.closing && f.end_now {
            notes.push((i18n::text("overlay.wait.closing_now").to_owned(), true));
        }
        let all = saved && f.all_made;
        Card {
            detail,
            large: f.closing,
            title: i18n::text(title),
            told: match &f.told {
                _ if f.left == 0 => String::new(),
                Some(told) => told.clone(),
                None => i18n::text("overlay.wait.estimating").to_owned(),
            },
            stuck: false,
            rate: if detail == WaitDetail::Full && f.left > 0 { per_second(f.per_s, language) } else { String::new() },
            tenths: if minimal { 0 } else { tenths(written, f.from, all) },
            whole: if minimal { state } else { State::Waits },
            percent: minimal.then(|| percent(written, f.from, saved)),
            steps,
            notes,
            slide: None,
        }
    }

    /// "Applying settings": nothing is counted, so its bar only says that it goes on.
    pub(super) fn applying(slide: u8) -> Card {
        Card {
            detail: WaitDetail::Minimal,
            large: false,
            title: i18n::text("overlay.wait.applying"),
            told: String::new(),
            stuck: false,
            rate: String::new(),
            tenths: 0,
            whole: State::Under(None),
            percent: None,
            steps: Vec::new(),
            notes: Vec::new(),
            slide: Some(slide),
        }
    }

    // The card's measures, in pixels of a picture 1440 rows high.
    /// Its width, and that of the smallest amount, unless its words need more.
    const ACROSS: f32 = 456.0;
    const ACROSS_MINIMAL: f32 = 340.0;
    const PAD: f32 = 14.0;
    const RADIUS: f32 = 10.0;
    /// The mark's size, and the room it takes with what follows.
    const MARK: f32 = 32.0;
    const MARK_ROOM: f32 = 44.0;
    const STEP_HIGH: f32 = 20.0;
    const PART_HIGH: f32 = 17.0;
    const NOTE_HIGH: f32 = 13.0;
    /// Before a step's name, for the sign of its state; a kind's name is further in.
    const SIGN: f32 = 18.0;
    const PART_IN: f32 = 10.0;
    /// Between two columns, and the least a bar keeps.
    const BETWEEN: f32 = 10.0;
    const BAR_LEAST: f32 = 44.0;
    /// The least pixels a unit has, for a picture of few rows, and how much larger the card is in the
    /// middle of the picture.
    const LEAST: f32 = 0.88;
    const LARGER: f32 = 1.5;
    /// How solid its ground is over the game.
    const SOLID: f32 = 0.94;

    /// A painter for the overlay that paints `card`.
    pub(super) fn painter(card: Card) -> Painter {
        std::sync::Arc::new(move |width: u32, height: u32| {
            let c = paint(&card, (width, height));
            Some((c.w, c.h, straight(&c.px)))
        })
    }

    /// Premultiplied RGBA bytes as straight-alpha pixels; a clear one has the ground's colour, which
    /// shows where the picture is copied and not blended.
    fn straight(px: &[u8]) -> Vec<[u8; 4]> {
        let [r, g, b] = palette::CARD;
        px.chunks_exact(4)
            .map(|p| match p[3] {
                0 => [r, g, b, 0],
                a => {
                    let un = |c: u8| ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8;
                    [un(p[0]), un(p[1]), un(p[2]), a]
                }
            })
            .collect()
    }

    fn name_ink(s: &Step) -> Ink {
        let colour = match s.state {
            State::Under(_) | State::Refused => palette::TEXT,
            State::Done => palette::SOFT,
            State::Waits => palette::MUTE,
        };
        if s.part { Ink::word(10.5, palette::MUTE) } else { Ink::word(12.0, colour) }
    }

    fn count_ink(s: &Step) -> Ink {
        let colour = if s.state == State::Refused { palette::WARN } else if s.part { palette::SOFT } else { palette::TEXT };
        Ink::figure(if s.part { 11.0 } else { 12.5 }, colour)
    }

    /// The card painted for an output of this size.
    pub(super) fn paint(card: &Card, (width, height): (u32, u32)) -> Canvas {
        let minimal = card.detail == WaitDetail::Minimal;
        let larger = if card.large { LARGER } else { 1.0 };
        let least = if minimal { ACROSS_MINIMAL } else { ACROSS };
        let k = ((height as f32 / 1440.0).max(LEAST) * larger).min(width as f32 * 0.9 / least);
        let wide = |ink: Ink, text: &str| if text.is_empty() { 0.0 } else { canvas::width(k, ink, text) };

        let title = Ink::word(14.0, palette::TEXT);
        let told = Ink::word(11.0, if card.stuck { palette::WARN } else { palette::SOFT });
        let share = Ink::figure(14.0, palette::TEXT);
        let rate = Ink::figure(12.0, palette::SOFT);
        let now = Ink::figure(11.0, palette::MUTE);
        let percent = card.percent.map(|p| format!("{p}%")).unwrap_or_default();

        // The columns: the names, the bars in what is left, the counts and what is made now. (The
        // last two have the room of their widest, so that no figure moves the bars.)
        let widest = |of: &dyn Fn(&Step) -> f32| card.steps.iter().map(of).fold(0.0, f32::max);
        let names = SIGN + widest(&|s: &Step| wide(name_ink(s), s.name) + if s.part { PART_IN } else { 0.0 });
        let counts = widest(&|s: &Step| wide(count_ink(s), &s.count).max(wide(count_ink(s), &s.room)));
        let counting = card.steps.iter().any(|s| !s.now.is_empty());
        let nows = widest(&|s: &Step| wide(now, &s.now)).max(if counting {
            wide(now, &i18n::format("overlay.wait.big_now", &[&"00"]))
        } else {
            0.0
        });
        let nows = if nows > 0.0 { nows + BETWEEN } else { 0.0 };
        let table = if card.steps.is_empty() { 0.0 } else { names + BETWEEN + BAR_LEAST + BETWEEN + counts + nows };
        let head = if minimal {
            let right = wide(share, &percent) + wide(told, &card.told);
            wide(title, card.title) + right + 2.0 * BETWEEN + 6.0
        } else {
            MARK_ROOM + wide(title, card.title).max(wide(told, &card.told)) + BETWEEN + wide(rate, &card.rate)
        };
        let inner = (least - 2.0 * PAD).max(table).max(head).ceil();

        let note = |strong: bool| Ink::word(10.0, if strong { palette::TEXT } else { palette::MUTE });
        let notes: Vec<(String, bool)> = card
            .notes
            .iter()
            .flat_map(|(text, strong)| canvas::wrapped(k, note(*strong), text, inner).into_iter().map(move |l| (l, *strong)))
            .collect();

        let head_high = if minimal { 18.0 + 6.0 + 5.0 } else { MARK };
        let steps_high: f32 = card.steps.iter().map(|s| if s.part { PART_HIGH } else { STEP_HIGH }).sum();
        let steps_high = if card.steps.is_empty() { 0.0 } else { steps_high + 5.0 };
        let notes_high = if notes.is_empty() { 0.0 } else { notes.len() as f32 * NOTE_HIGH + 4.0 };
        let mut c = Canvas::new(inner + 2.0 * PAD, 2.0 * PAD + head_high + steps_high + notes_high - 3.0, k);
        c.card(RADIUS, palette::CARD, SOLID);
        c.halo = 0.25;
        let right = PAD + inner;

        let mut y = PAD - 1.0;
        if minimal {
            c.text(PAD, y + 8.0, title, card.title);
            c.text_to(right, y + 8.0, told, &card.told);
            let gap = if card.told.is_empty() { 0.0 } else { wide(told, &card.told) + BETWEEN };
            c.text_to(right - gap, y + 8.0, share, &percent);
            bar(&mut c, (PAD, y + 23.0, inner, 5.0), card.whole, card.slide, palette::ACCENT);
        } else {
            slice(&mut c, PAD + MARK / 2.0, y + MARK / 2.0, MARK / 2.0, card.tenths);
            // (With no time to tell, the title alone in the middle.)
            let lines = if card.told.is_empty() { MARK / 2.0 } else { 8.0 };
            c.text(PAD + MARK_ROOM, y + lines, title, card.title);
            c.text(PAD + MARK_ROOM, y + 25.0, told, &card.told);
            c.text_to(right, y + 8.0, rate, &card.rate);
        }
        y += head_high + if card.steps.is_empty() { 0.0 } else { 5.0 };

        let bars = (PAD + names + BETWEEN, right - nows - counts - BETWEEN);
        for s in &card.steps {
            let high = if s.part { PART_HIGH } else { STEP_HIGH };
            let mid = y + high / 2.0;
            let x = PAD + if s.part { PART_IN } else { 0.0 };
            sign(&mut c, x + 6.0, mid, s.state, if s.part { 0.8 } else { 1.0 });
            c.text(x + SIGN, mid, name_ink(s), s.name);
            if matches!(s.state, State::Under(_)) {
                let thick = if s.part { 3.0 } else { 5.0 };
                bar(&mut c, (bars.0, mid - thick / 2.0, bars.1 - bars.0, thick), s.state, card.slide, s.colour);
            }
            c.text_to(right - nows, mid, count_ink(s), &s.count);
            c.text_to(right, mid, now, &s.now);
            y += high;
        }
        y += if notes.is_empty() { 0.0 } else { 4.0 };
        for (text, strong) in &notes {
            c.text(PAD, y + NOTE_HIGH / 2.0, note(*strong), text);
            y += NOTE_HIGH;
        }
        c
    }

    /// A bar in the box `x`, `y`, `w`, `h`: the part done, or, while its total is not known, a piece
    /// at one of [`PLACES`].
    fn bar(c: &mut Canvas, (x, y, w, h): (f32, f32, f32, f32), state: State, slide: Option<u8>, colour: Rgb) {
        c.round(x, y, w, h, h / 2.0, palette::DEEP, 1.0);
        let (from, to) = match (state, slide) {
            (State::Done, _) => (0.0, 1.0),
            (State::Under(Some(share)), _) => (0.0, f32::from(share) / 1000.0),
            (State::Under(None), Some(at)) => {
                const PIECE: f32 = 0.25;
                let from = f32::from(at) / (PLACES - 1) as f32 * (1.0 - PIECE);
                (from, from + PIECE)
            }
            _ => return,
        };
        let long = (to - from) * w;
        if long * c.k >= 1.0 {
            // (No shorter than it is high, or its ends would not be round.)
            let long = long.max(h);
            c.round((x + from * w).min(x + w - long), y, long, h, h / 2.0, colour, 1.0);
        }
    }

    /// The sign of a step's state around (`x`, `mid`): a check mark, a dot, or a ring.
    fn sign(c: &mut Canvas, x: f32, mid: f32, state: State, size: f32) {
        let mut dot = |r: f32, colour: Rgb| c.round(x - r, mid - r, 2.0 * r, 2.0 * r, r, colour, 1.0);
        match state {
            State::Waits => {
                dot(3.5 * size, palette::EDGE);
                dot(2.3 * size, palette::CARD);
            }
            State::Under(_) => dot(3.0 * size, palette::ACCENT),
            State::Refused => dot(3.5 * size, palette::WARN),
            State::Done => {
                let at = |dx: f32, dy: f32| (x + dx * size, mid + dy * size);
                stroke(c, at(-4.5, 0.2), at(-1.4, 3.4), 0.95 * size, palette::OK);
                stroke(c, at(-1.4, 3.4), at(4.8, -3.6), 0.95 * size, palette::OK);
            }
        }
    }

    /// `colour` at `alpha` over one pixel of the picture.
    fn put(c: &mut Canvas, x: i32, y: i32, colour: Rgb, alpha: f32) {
        if alpha <= 0.0 || x < 0 || y < 0 || x >= c.w as i32 || y >= c.h as i32 {
            return;
        }
        let a = alpha.min(1.0);
        let i = ((y as u32 * c.w + x as u32) * 4) as usize;
        let [r, g, b] = colour;
        for (p, v) in c.px[i..i + 4].iter_mut().zip([r, g, b, u8::MAX]) {
            *p = (f32::from(v) * a + f32::from(*p) * (1.0 - a)).round() as u8;
        }
    }

    /// A line from `a` to `b` with round ends, `half` units to either side.
    fn stroke(c: &mut Canvas, a: (f32, f32), b: (f32, f32), half: f32, colour: Rgb) {
        let k = c.k;
        let ((ax, ay), (bx, by), half) = ((a.0 * k, a.1 * k), (b.0 * k, b.1 * k), half * k);
        let (dx, dy) = (bx - ax, by - ay);
        let long = (dx * dx + dy * dy).max(1e-6);
        let reach = half + 1.0;
        for y in (ay.min(by) - reach).floor() as i32..=(ay.max(by) + reach).ceil() as i32 {
            for x in (ax.min(bx) - reach).floor() as i32..=(ax.max(bx) + reach).ceil() as i32 {
                let (px, py) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - ay);
                let along = ((px * dx + py * dy) / long).clamp(0.0, 1.0);
                let off = (px - along * dx).hypot(py - along * dy) - half;
                put(c, x, y, colour, 0.5 - off);
            }
        }
    }

    /// The mark: a slice of citrus around (`x`, `y`), its first `filled` parts of [`TENTHS`] in the
    /// accent, clockwise from the top.
    fn slice(c: &mut Canvas, x: f32, y: f32, r: f32, filled: u8) {
        const PART: f32 = std::f32::consts::TAU / TENTHS as f32;
        let k = c.k;
        let (cx, cy, r) = (x * k, y * k, r * k);
        let rind = (r * 0.11).max(1.0);
        let outer = r - rind - (r * 0.08).max(1.0);
        let (inner, gap) = (r * 0.12, (r * 0.05).max(0.5));
        for py in (cy - r).floor() as i32..=(cy + r).ceil() as i32 {
            for px in (cx - r).floor() as i32..=(cx + r).ceil() as i32 {
                let (dx, dy) = (px as f32 + 0.5 - cx, py as f32 + 0.5 - cy);
                let from = dx.hypot(dy);
                put(c, px, py, palette::ZEST, 0.5 - (from - r).max(r - rind - from));
                let turn = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU) / PART;
                let part = turn.floor();
                let side = (turn - part).min(part + 1.0 - turn) * PART;
                let off = (from - outer).max(inner - from).max(gap - from * side.sin());
                let colour = if (part as u8) < filled { palette::ACCENT } else { palette::EDGE };
                let solid = if (part as u8) < filled { 1.0 } else { 0.35 };
                put(c, px, py, colour, (0.5 - off).clamp(0.0, 1.0) * solid);
            }
        }
    }
}

/// Title pipelines created (with shaders): graphics and mesh, compute.
static CREATED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Waits for `p` while frame `frame` has budget left ([`WAIT_BUDGET`]).
///
/// The frame's budget is one for all threads together: a thread that
/// waits takes what is left of it and gives back what it did not use.
/// Counted only when a wait had ended, the budget was one per thread: each
/// of the title's five recording threads began its first wait of a frame
/// with nothing counted yet and waited the whole half second, 2.5 s of
/// waiting in every frame in which pipelines were being made (several runs:
/// "2504 ms waiting for pipelines" in each such frame).
fn run_with_frame_budget(
    spent_lock: &Mutex<(u64, Duration)>,
    budget: Duration,
    frame: u64,
    f: impl FnOnce(Duration),
) {
    let left = {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        if spent.0 != frame {
            *spent = (frame, Duration::ZERO);
        }
        let left = budget.saturating_sub(spent.1);
        spent.1 += left;
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    f(left);
    let whole = started.elapsed();
    BLOCKED_US.fetch_add(whole.as_micros() as u64, Ordering::Relaxed);
    let waited = whole.min(left);
    {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        // A frame that began meanwhile has its own budget.
        if spent.0 == frame {
            spent.1 = spent.1.saturating_sub(left - waited);
        }
    }
    #[cfg(feature = "diagnostics")]
    crate::copystat::add(crate::copystat::C::PipelineWaitUs, whole.as_micros() as u64);
}

fn wait(p: &Pending, frame: u64) {
    let _zone = hle_tracy::zone!("pipeline: wait in the frame's budget");
    // The frame the budget belongs to, and what was waited of it (or is
    // taken by a thread waiting now).
    static SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));
    run_with_frame_budget(&SPENT, WAIT_BUDGET, frame, |left| {
        // (A graphics pipeline takes a driver well under the budget mostly;
        // one made here can take longer, and the frame's budget is spent then.)
        if !p.computes() && claim(p) {
            make_here(p);
        } else {
            until_made(p, left);
        }
    });
}

/// Waits up to `budget` per title frame (shared across all threads) for a
/// worker to finish `p`, never calling `make_here()` on the title thread.
fn wait_budgeted(p: &Pending, frame: u64, budget: Duration) {
    let _zone = hle_tracy::zone!("pipeline: budgeted worker wait");
    static SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));
    run_with_frame_budget(&SPENT, budget, frame, |left| {
        until_made(p, left);
    });
}

/// Where a pipeline stands with the makers.
const NOT_QUEUED: u8 = 0;
/// Listed, or created by the title, and asked for by nothing yet.
const QUEUED: u8 = 1;
/// A draw or dispatch asks for it now ([`ready`]): ahead of the queued.
const REQUESTED: u8 = 2;
const MAKING: u8 = 3;

/// How far into the graphics lane [`Queue::pop`] looks for a pipeline
/// whose new shaders no other worker is compiling: a material's variants
/// run to more than 64 in the world's load (a model of the queue over its
/// 22,882 pipelines left 441 such starts at 64, 4 at 256).
const GRAPHICS_SCAN: usize = 256;

struct Queue {
    /// Compute pipelines, made ahead of the graphics variants: the slowest
    /// to make start with every worker free, not as the last few. (Each
    /// lane in the order queued: largest shaders first took a quarter
    /// longer, 2,164 s against 1,731 s for the whole set made anew.)
    ///
    /// `HLE_SLOWEST_FIRST` (on unless `0`, [`slowest_first`]): this lane is
    /// kept in the order of [`Pending::cost`], the largest first, so the
    /// driver's longest compiles do not start as the last few while the
    /// other workers stand idle. (The note above comes from community work, for both
    /// lanes sorted, before the hold had a worker a processor: in the cold
    /// run of 12-09 the compute set already began all at once, 23 workers on
    /// the largest for its first 20 s, and the last 7 s of 185 had 6 or fewer
    /// at work; laid out again largest first, its own times end ~8 s
    /// sooner.)
    compute_queued: VecDeque<Arc<Pending>>,
    /// Compute pipelines put back ([`Queue::put_back`]) while
    /// [`slowest_first`] orders the lane above: at its end, as before.
    compute_last: VecDeque<Arc<Pending>>,
    queued: VecDeque<Arc<Pending>>,
    requested: VecDeque<Arc<Pending>>,
    /// Every shader a popped pipeline had ([`Pending::stage_keys`]): the
    /// first pipeline with one has the driver compile it.
    started: BTreeSet<usize>,
    /// Of those, the ones the first pipeline is still being made with, and
    /// by which worker: until that worker pops again ([`Queue::done`]).
    compiling: Vec<(usize, usize)>,
}

impl Queue {
    const fn new() -> Self {
        Self {
            compute_queued: VecDeque::new(),
            compute_last: VecDeque::new(),
            queued: VecDeque::new(),
            requested: VecDeque::new(),
            started: BTreeSet::new(),
            compiling: Vec::new(),
        }
    }

    /// Queues a compute pipeline in its lane: last ([`slowest_first`] off),
    /// or after those of its [`Pending::cost`] or more, counting one put
    /// ahead of some queued before it ([`SLOWEST_FIRST_AHEAD`]).
    fn push_compute(&mut self, p: &Arc<Pending>, by_cost: bool) {
        if !by_cost {
            self.compute_queued.push_back(p.clone());
            return;
        }
        let cost = p.cost();
        let at = self.compute_queued.partition_point(|q| q.cost() >= cost);
        if at < self.compute_queued.len() {
            SLOWEST_FIRST_AHEAD.fetch_add(1, Ordering::Relaxed);
        }
        self.compute_queued.insert(at, p.clone());
    }

    /// Worker `worker` made what it popped last (or leaves).
    fn done(&mut self, worker: usize) {
        self.compiling.retain(|&(w, _)| w != worker);
    }

    /// Queues a pipeline, or puts a queued one among those asked for.
    /// Returns whether it is new to the queue, or `None` if nothing changed.
    fn push(&mut self, p: &Arc<Pending>, priority: u8) -> Option<bool> {
        let prev = p.queue_state.load(Ordering::Relaxed);
        if prev >= priority {
            return None;
        }
        p.queue_state.store(priority, Ordering::Relaxed);
        if priority == REQUESTED {
            self.requested.push_back(p.clone());
        } else if p.computes() {
            self.push_compute(p, slowest_first());
        } else {
            self.queued.push_back(p.clone());
        }
        Some(prev == NOT_QUEUED)
    }

    /// The next pipeline for worker `worker` to make, marked as being made
    /// by it ([`Pending::maker`]) under the queue's lock.
    fn pop(&mut self, worker: usize) -> Option<Arc<Pending>> {
        self.done(worker);
        // A requested entry can have been claimed by a title thread ([`claim`]).
        let requested = std::iter::from_fn(|| self.requested.pop_front())
            .find(|p| p.queue_state.load(Ordering::Relaxed) == REQUESTED);
        let requested_now = requested.is_some();
        // A queued entry can have been asked for since, and claimed.
        let p = requested
            .or_else(|| {
                std::iter::from_fn(|| self.compute_queued.pop_front())
                    .find(|p| p.queue_state.load(Ordering::Relaxed) == QUEUED)
            })
            .or_else(|| {
                std::iter::from_fn(|| self.compute_last.pop_front())
                    .find(|p| p.queue_state.load(Ordering::Relaxed) == QUEUED)
            })
            .or_else(|| self.pop_graphics())?;
        POPPED_ASKED.set(requested_now);
        for key in p.stage_keys() {
            if self.started.insert(key) {
                self.compiling.push((worker, key));
            }
        }
        p.queue_state.store(MAKING, Ordering::Relaxed);
        p.maker.store(worker_id(worker), Ordering::Release);
        Some(p)
    }

    /// Puts back a pipeline a worker took and did not make, another worker
    /// making the same host pipeline (`super::blobs::deferring`): queued
    /// again at the end, as if never taken; first among those asked for if a
    /// draw or dispatch asked for it meanwhile.
    fn put_back(&mut self, p: &Arc<Pending>) {
        p.make_began_ms.store(0, Ordering::Relaxed);
        if p.asked.load(Ordering::Relaxed) != u64::MAX {
            p.queue_state.store(REQUESTED, Ordering::Relaxed);
            self.requested.push_front(p.clone());
            return;
        }
        p.queue_state.store(QUEUED, Ordering::Relaxed);
        if p.computes() {
            // Ordered by cost, a large one put back would be the next taken
            // again, by a worker that then waits for the other's making.
            if slowest_first() {
                self.compute_last.push_back(p.clone());
            } else {
                self.compute_queued.push_back(p.clone());
            }
        } else {
            self.queued.push_back(p.clone());
        }
    }

    /// The first queued graphics pipeline none of whose shaders another
    /// worker is compiling for the first time, within [`GRAPHICS_SCAN`] of
    /// the front; else the front one. The host driver compiles each new
    /// shader at the pipeline it first comes with and reuses it whatever
    /// the partner or state (NVIDIA, cold cache: 5.0 s for a pipeline with
    /// a new mesh and pixel shader, 37 ms with both compiled), and the title
    /// creates a material's variants one after another. Taken in order, 12
    /// workers started 5,943 of the world load's 22,882 pipelines while one
    /// of their shaders was being compiled elsewhere, and the driver compiled
    /// it again: 8,354 s of process time; 7 such starts and 7,164 s (-14 %)
    /// with this (2,000 of them: 1,151-1,177 s against 856-907 s).
    /// Only the order changes, never what is made.
    fn pop_graphics(&mut self) -> Option<Arc<Pending>> {
        // A queued entry can have been asked for since, and claimed.
        while self.queued.front().is_some_and(|p| p.queue_state.load(Ordering::Relaxed) != QUEUED) {
            self.queued.pop_front();
        }
        let compiling = &self.compiling;
        let at = if compiling.is_empty() || !shader_once() {
            0
        } else {
            self.queued
                .iter()
                .take(GRAPHICS_SCAN)
                .position(|p| {
                    p.queue_state.load(Ordering::Relaxed) == QUEUED
                        && !p.stage_keys().any(|k| compiling.iter().any(|&(_, c)| c == k))
                })
                .unwrap_or(0)
        };
        self.queued.remove(at)
    }
}

/// `HLE_SHADER_ONCE`: on unless `0`. The graphics lane passes over a
/// pipeline whose new shader another worker is compiling for the first
/// time ([`Queue::pop_graphics`]); `0` takes the graphics lane in the order
/// queued, as before. Only the order changes: every pipeline is still made.
fn shader_once() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_slowest_first(std::env::var("HLE_SHADER_ONCE").ok().as_deref());
        tracing::info!(
            on,
            "pipelines: a graphics pipeline whose new shader another worker is compiling waits its turn (HLE_SHADER_ONCE=0 for the order queued)"
        );
        on
    })
}

/// `HLE_SLOWEST_FIRST`: on unless `0`. The compute lane of the queue is
/// kept largest [`Pending::cost`] first ([`Queue::push_compute`]); `0` is
/// the order queued, as before. Only the order changes: every listed
/// pipeline is still made at the menu, and the translation is the same.
fn slowest_first() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_slowest_first(std::env::var("HLE_SLOWEST_FIRST").ok().as_deref());
        tracing::info!(
            on,
            "pipelines: compute pipelines queued largest program first, the driver's longest compiles not left for last (HLE_SLOWEST_FIRST=0 for the order queued)"
        );
        on
    })
}

/// The value of `HLE_SLOWEST_FIRST`: off only for `0`.
fn parse_slowest_first(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

/// Compute pipelines [`Queue::push_compute`] put ahead of some queued
/// before them (`HLE_SLOWEST_FIRST`), for the hold's last line.
static SLOWEST_FIRST_AHEAD: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Whether the pipeline this worker last took ([`Queue::pop`]) was one
    /// a title thread asked for.
    static POPPED_ASKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());
static AVAILABLE: Condvar = Condvar::new();

/// Queues `p`, or puts it ahead of the queued for a draw that asks. Queue
/// changes and worker claims happen under the same lock.
fn start(p: &Arc<Pending>, priority: u8) {
    // An ask looks under the lock ([`Queue::push`]): a worker may be about
    // to release the pipeline it is making ([`Pending::make`]).
    if priority != REQUESTED && p.queue_state.load(Ordering::Relaxed) >= priority {
        return;
    }
    if !workers() {
        if p.queue_state.swap(MAKING, Ordering::Relaxed) == NOT_QUEUED {
            p.make();
        }
        return;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(new) = queue.push(p, priority) {
        if new {
            queued_in_group(p);
            let waiting = WAITING.fetch_add(1, Ordering::Relaxed) + 1;
            PEAK.fetch_max(waiting, Ordering::Relaxed);
            HOLD_PEAK.fetch_max(waiting, Ordering::Relaxed);
        }
        AVAILABLE.notify_one();
    }
}

/// The next pipeline for `worker`, or `None` once `retire()` says it
/// leaves ([`leaves_for_phase`]): looked at before every pop, wakes
/// included, so a worker past the count leaves at a phase change instead of
/// taking work or sleeping on.
fn next(worker: usize, retire: impl FnMut() -> bool) -> Option<Arc<Pending>> {
    wait_or_retire(&QUEUE, &AVAILABLE, retire, |queue| queue.pop(worker))
}

/// Waits on `available` under `queue` until `should_retire()` (then `None`,
/// nothing taken) or `pop` gives an item.
fn wait_or_retire<Q, T>(
    queue: &Mutex<Q>,
    available: &Condvar,
    mut should_retire: impl FnMut() -> bool,
    mut pop: impl FnMut(&mut Q) -> Option<T>,
) -> Option<T> {
    let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if should_retire() {
            return None;
        }
        if let Some(item) = pop(&mut q) {
            return Some(item);
        }
        q = available.wait(q).unwrap_or_else(|e| e.into_inner());
    }
}

/// Sets `flag` to `value` under `queue` and wakes every worker waiting on
/// `available`: none can miss the change before it waits, and one that
/// leaves on it cannot swallow a later `notify_one` (the menu's hold
/// ending, the render phases built).
fn publish_phase_flag<Q>(queue: &Mutex<Q>, available: &Condvar, flag: &AtomicBool, value: bool) {
    let _q = queue.lock().unwrap_or_else(|e| e.into_inner());
    flag.store(value, Ordering::Release);
    available.notify_all();
}

/// How many workers make pipelines: three quarters of the logical
/// processors, 2 to 24. A worker is busy for the whole of a compile (the
/// driver's compiler runs on the calling thread), and the whole set is
/// made while the title stands at its menu ([`holding_input`]), where it
/// has little to do itself. On a 32-thread PC (16 cores) the
/// driver's compiles run side by side, at a cost each: the 176 compute
/// pipelines over 0.2 s that one run made one or two at a time took 344 s
/// there, 427 s with eight in flight (1.24 times as long each)
/// and 710 s with 24 (an offline warm of that time on an empty cache, our
/// translation on the same threads, 2.06 times): 8 / 1.24 = 6.5 and
/// 24 / 2.06 = 11.7 compiles' worth at once. Offline, 32 threads made the
/// 83,579 listed pipelines anew in 253 s.
///
/// Fewer on a PC with less memory ([`default_workers_for`]), and more
/// while the title is held at its menu ([`hold_workers_for`]): those past
/// the first count leave when the hold ends. There, one a logical processor
/// (up to 24) in the end: the ones the installed memory alone would not let
/// take a pipeline only while enough of it is free ([`Share`]), unless
/// `HLE_HOLD_BY_RAM=0`.
/// On AMD the count in play is capped at 8: the driver's compiler (amdxc64)
/// crashes under parallel load (hle #208); the hold is not, unless
/// `HLE_AMD_HOLD_WIDE=0` ([`amd_default_counts`]). An explicit
/// `HLE_PRELOAD_THREADS` (or `HLE_PRELOAD_CPU`) value still wins:
/// `low`, `medium`, `high`, `max` or a number, the same count in both (in
/// play at most 8 on AMD).
///
/// `max` (`full`): while the title is held at its menu, where it draws
/// nothing else, as many workers as this PC takes: one a logical processor
/// (up to 32), as far as the memory free at that moment lets whatever comes
/// after ([`MAX_WORKER_MIB`] each, [`MAX_RESERVE_MIB`] left free, never fewer
/// than the default hold), the others while it stays free; the default count
/// in play, where the title's own threads need the processors ([`max_counts`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Counts {
    /// In play, until the world is loaded ([`play_workers`] from then on).
    steady: usize,
    /// While the title is held at its menu, whatever memory is free then.
    held: usize,
    /// The same, with those that take a pipeline only while memory is free ([`Share`]).
    all: usize,
}

/// The workers for `word` (`HLE_PRELOAD_THREADS`), on a PC with `logical` processors, `ram_gib` installed and
/// `free_mib` free. `wide`: `HLE_AMD_HOLD_WIDE`; `by_ram`: `HLE_HOLD_BY_RAM`.
fn counts_for(word: Option<&str>, logical: usize, ram_gib: Option<u64>, free_mib: Option<u64>, amd: bool, wide: bool, by_ram: bool) -> Counts {
    let (default, hold) = (default_workers_for(logical, ram_gib), hold_workers_for(logical, ram_gib));
    let asked = match word {
        Some("max" | "full") => {
            let (steady, held) = max_counts(logical, default, hold, free_mib, amd);
            return Counts { steady, held, all: if by_ram { held.max(logical.clamp(2, 32)) } else { held } };
        }
        Some("low") => Some((logical / 4).clamp(1, 32)),
        Some("medium" | "med") => Some((logical / 2).clamp(2, 32)),
        Some("high") => Some((logical * 3 / 4).clamp(2, 24)),
        Some(n) => n.parse::<usize>().ok().map(|v| v.clamp(1, 32)),
        None => None,
    };
    if let Some(n) = asked {
        return Counts { steady: if amd { n.min(8) } else { n }, held: n, all: n };
    }
    let (steady, held) = if amd { amd_default_counts(default, hold, wide) } else { (default, hold) };
    let more = by_ram && (wide || !amd);
    Counts { steady, held, all: if more { held.max(logical.clamp(2, AMD_HOLD_MOST)) } else { held } }
}

/// This PC's ([`counts_for`]), said in the log.
fn worker_count() -> Counts {
    let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
    let ram_gib = total_ram_gib();
    let free_mib = free_memory().map(|(ram, _)| ram);
    let env_val = std::env::var("HLE_PRELOAD_THREADS")
        .or_else(|_| std::env::var("HLE_PRELOAD_CPU"))
        .ok();
    let word = env_val.as_deref().map(|s| s.trim().to_ascii_lowercase());
    let amd = amd_host();
    let on = |name: &str| unless_off(std::env::var(name).ok().as_deref());
    let (wide, by_ram) = (on("HLE_AMD_HOLD_WIDE"), on("HLE_HOLD_BY_RAM"));
    let counts = counts_for(word.as_deref(), logical, ram_gib, free_mib, amd, wide, by_ram);
    tracing::info!(
        workers = counts.steady,
        while_held = counts.held,
        while_memory_is_free = counts.all,
        logical,
        ram_gib = ?ram_gib,
        free_mib = ?free_mib,
        amd,
        asked = word.as_deref().unwrap_or("nothing"),
        "host pipeline workers: started; while_held at the menu, up to while_memory_is_free with enough of it free \
         (HLE_HOLD_BY_RAM=0: never more than while_held; HLE_PRELOAD_THREADS wins; on AMD 8 at most in play, hle #208)"
    );
    if past_tested(counts.all) {
        tracing::warn!(
            workers = counts.all,
            tested = AMD_HOLD_MOST,
            "host pipeline workers: more than were tested at once; the driver's compiler may crash \
             (the compiler guard catches it; HLE_PRELOAD_THREADS=24 or fewer to stay within what was tested)"
        );
    }
    counts
}

/// The most workers tested making pipelines at once on an AMD card: the
/// default hold there stops at it ([`amd_default_counts`]), and `max` past
/// it says in the log that it was not tested ([`past_tested`]). Measured
/// 2026-12-10 on an RX 7900 XTX with 24 logical processors, the driver bench
/// (`hle-shader/tests/driver_times.rs`) on 86 giant compute programs as the
/// title has them, the driver's cache bypassed: no crash with 8, 12, 16 or 24
/// at once, and 8.0, 9.7, 10.6 and 11.4 compiles' worth of work at once
/// (849, 1049, 1282 and 1792 s of driver time summed). Run 2026-12-09 with
/// 23 and 24 workers at the menu, the compiler guard on: no crash either.
const AMD_HOLD_MOST: usize = 24;

/// The default counts `(in play, while held)` on an AMD card: in play at most
/// 8, as amdxc64 has crashed under parallel load in play (hle #208); while
/// the title is held at its menu, with `wide` (`HLE_AMD_HOLD_WIDE`, on unless
/// `0`), the hold every other card gets (by processors and memory, at most
/// [`AMD_HOLD_MOST`]), so a first start after a translator change waits less.
/// The compiler guard (`HLE_COMPILER_GUARD`) catches a crash there.
fn amd_default_counts(workers: usize, while_held: usize, wide: bool) -> (usize, usize) {
    let in_play = workers.min(8);
    let held = if wide { while_held.min(AMD_HOLD_MOST) } else { while_held.min(8) };
    (in_play, held.max(in_play))
}

/// Whether `while_held` workers are more than were tested at once ([`AMD_HOLD_MOST`]).
fn past_tested(while_held: usize) -> bool {
    while_held > AMD_HOLD_MOST
}

/// A variable that is on (`HLE_AMD_HOLD_WIDE`, `HLE_HOLD_BY_RAM`, `HLE_STILL_WORKERS`) unless `0`, `off`,
/// `false` or `no`.
fn unless_off(value: Option<&str>) -> bool {
    value.is_none_or(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// What one pipeline worker may take while the driver compiles:
/// measured 2026-12-08 on 24 threads and 32 GiB, a cold cache, the giant
/// compute set included: 17 workers took the process from 3.5 to 7.1 GB
/// private, about 210 MB a worker, so 320 MiB leaves a margin (it was 512,
/// which held this PC at 17 of its 24 processors).
const MAX_WORKER_MIB: u64 = 320;

/// The memory `max` leaves free: for Windows, other programs and the title,
/// which grows past its menu while the workers are still at work.
const MAX_RESERVE_MIB: u64 = 6 * 1024;

/// The RAM ([`free_memory`]) left free by the workers past those the installed memory lets ([`Share`]).
const SHARE_RAM_MIB: u64 = 3 * 1024;

/// What they leave to be committed (RAM and page file): past it an allocation of the title's would fail.
const SHARE_COMMIT_MIB: u64 = 4 * 1024;

/// How often one of them looks again: for memory, for a pipeline, for the hold's end.
const SHARE_LOOK: Duration = Duration::from_millis(200);

/// Whether `free` (RAM, commit) has room for one more of them, with `at_work` making a pipeline already: the
/// memory those have yet to take is counted whole ([`MAX_WORKER_MIB`]), so as many as look at once never
/// all go in on the same free memory.
fn has_room(free: Option<(u64, u64)>, at_work: usize) -> bool {
    let theirs = MAX_WORKER_MIB * (at_work as u64 + 1);
    free.is_some_and(|(ram, commit)| ram >= SHARE_RAM_MIB + theirs && commit >= SHARE_COMMIT_MIB + theirs)
}

/// Those of them with a pipeline in hand.
static SHARES: AtomicUsize = AtomicUsize::new(0);

/// Those alive, the pipelines they made and their looks that found too little memory free, said when the last leaves.
static SHARERS: AtomicUsize = AtomicUsize::new(0);
static SHARED_MADE: AtomicU64 = AtomicU64::new(0);
static SHARED_SHORT: AtomicU64 = AtomicU64::new(0);

/// Leave to make one pipeline more at once than the installed memory lets ([`memory_cap`]: a guess, made for a PC
/// with other programs open), given while enough of it is free; given back when that pipeline is made.
struct Share<'a>(&'a AtomicUsize);

impl<'a> Share<'a> {
    fn take(at_work: &'a AtomicUsize, free: Option<(u64, u64)>) -> Option<Self> {
        let others = at_work.fetch_add(1, Ordering::Relaxed);
        let share = Share(at_work);
        // (Without room it is dropped here: given back.)
        has_room(free, others).then_some(share)
    }
}

impl Drop for Share<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// [`next`] for such a worker. It never waits on [`AVAILABLE`]: a wake there is for a pipeline queued, and this one
/// may have no memory for it; it looks again by itself.
fn next_shared(worker: usize, mut retire: impl FnMut() -> bool) -> Option<(Arc<Pending>, Share<'static>)> {
    loop {
        let share = Share::take(&SHARES, free_memory());
        if share.is_none() {
            SHARED_SHORT.fetch_add(1, Ordering::Relaxed);
        }
        {
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            if retire() {
                return None;
            }
            if let Some(share) = share
                && let Some(p) = q.pop(worker)
            {
                return Some((p, share));
            }
        }
        std::thread::sleep(SHARE_LOOK);
    }
}

/// `HLE_PRELOAD_THREADS=max`: `(in play, while held)`. While held, one a
/// logical processor (2 to 32) as far as `free_mib`, the memory free at the
/// start, lets ([`MAX_WORKER_MIB`] each past [`MAX_RESERVE_MIB`]), never
/// fewer than `hold` (the default hold, by processors and installed memory);
/// unknown free memory, `hold`. In play, the default count (capped at 8 on
/// AMD as the default is), never more than while held.
fn max_counts(logical: usize, default: usize, hold: usize, free_mib: Option<u64>, amd: bool) -> (usize, usize) {
    let by_memory = free_mib.map_or(hold, |free| (free.saturating_sub(MAX_RESERVE_MIB) / MAX_WORKER_MIB) as usize);
    let while_held = logical.clamp(2, 32).min(by_memory).max(hold).max(2);
    let in_play = if amd { default.min(8) } else { default };
    (in_play.min(while_held), while_held)
}

/// The physical memory free now and what can still be committed, in MiB, or `None` if unavailable.
fn free_memory() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    // SAFETY: `dwLength` is initialized to the struct's exact size.
    if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 && mem.ullTotalPhys > 0 {
        Some((mem.ullAvailPhys >> 20, mem.ullAvailPageFile >> 20))
    } else {
        None
    }
}

/// Installed physical RAM in GiB (rounded down), or `None` if unavailable.
fn total_ram_gib() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    // SAFETY: `dwLength` is initialized to the struct's exact size.
    if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 && mem.ullTotalPhys > 0 {
        Some(mem.ullTotalPhys >> 30)
    } else {
        None
    }
}

/// Default pipeline compiler worker count: scaled to CPU threads AND capped by
/// physical RAM so concurrent D3D12 driver compiles (~400–600 MB working set each)
/// do not exhaust system memory or thrash the pagefile on 16–32 GiB PCs.
///
/// Measured on 12 threads with 32 GiB, the whole set made anew (83,961
/// pipelines, the driver's own cache empty): 8 workers 2,104 s and 9.9 GB
/// private at most, 9 workers 1,854 s and 9.5 GB, 12 workers 1,723 s and
/// 11.5 GB with 13 GB of the PC's memory still free.
fn default_workers_for(logical: usize, ram_gib: Option<u64>) -> usize {
    let cpu_target = (logical * 3 / 4).clamp(2, 24);
    cpu_target.min(memory_cap(ram_gib)).max(2)
}

/// The most workers a PC's memory lets compile at once, whatever is free of it.
fn memory_cap(ram_gib: Option<u64>) -> usize {
    // (A PC sold with n GiB reports a little under it: 31 for 32.)
    match ram_gib {
        Some(gb) if gb <= 16 => 4,
        Some(gb) if gb <= 24 => 6,
        Some(gb) if gb <= 32 => 12,
        Some(gb) if gb <= 64 => 16,
        Some(_) => 24,
        None => 8,
    }
}

/// How many workers make pipelines while the title is held at its menu
/// ([`holding_input`]): one for each logical processor, up to 24 and to what
/// the memory lets ([`memory_cap`]). The title draws its menu and nothing
/// else then, and the workers stay below its threads' priority.
fn hold_workers_for(logical: usize, ram_gib: Option<u64>) -> usize {
    logical.clamp(2, 24).min(memory_cap(ram_gib)).max(default_workers_for(logical, ram_gib))
}

/// Whether worker `index` leaves: one of those only the hold has
/// ([`hold_workers_for`]), once the hold is over.
#[cfg_attr(not(test), allow(dead_code))]
fn leaves(index: usize, steady: usize, holding: bool) -> bool {
    index >= steady && !holding
}

/// Whether worker `index` leaves now: none while the title is held at its
/// menu (it compiles with every worker, the whole set made there); after
/// the hold, those past `steady` while the world loads; once the render
/// phases are built ([`PHASES_DONE`]), those past `in_play`.
fn leaves_for_phase(index: usize, steady: usize, in_play: usize, holding: bool, phases_done: bool) -> bool {
    if holding {
        return false;
    }
    let cap = if phases_done { in_play } else { steady };
    index >= cap
}

/// Workers kept in play, once the world is loaded ([`PHASES_DONE`]):
/// `HLE_PLAY_WORKERS`, unset 2; `0` keeps the count as before (the steady
/// count in play too); a number is clamped 1..32. Fewer compiler threads
/// beside the title's own (the submitting thread) while it plays; the hold
/// at the menu is not touched.
fn play_workers() -> usize {
    static PLAY: OnceLock<usize> = OnceLock::new();
    *PLAY.get_or_init(|| parse_play_workers(std::env::var("HLE_PLAY_WORKERS").ok().as_deref()))
}

const PLAY_WORKERS_DEFAULT: usize = 2;

fn parse_play_workers(value: Option<&str>) -> usize {
    match value.map(str::trim) {
        None | Some("") => PLAY_WORKERS_DEFAULT,
        Some(v) => match v.parse::<usize>() {
            Ok(0) => usize::MAX,
            Ok(n) => n.clamp(1, 32),
            Err(_) => {
                tracing::warn!(value = v, "HLE_PLAY_WORKERS: not a number, the default {PLAY_WORKERS_DEFAULT} kept");
                PLAY_WORKERS_DEFAULT
            }
        },
    }
}

/// The in-play count: `play` ([`play_workers`]), never more than `steady`.
fn in_play_workers_for(steady: usize, play: usize) -> usize {
    steady.min(play)
}

/// Workers that left in play ([`leaves_for_phase`] with the phases built).
static PLAY_RETIRED: AtomicUsize = AtomicUsize::new(0);

/// The pipeline workers' stack size, if not the default (2 MiB).
///
/// The host driver compiles on these threads: under Wine, vkd3d-proton's
/// DXIL to SPIR-V translation recurses deep enough to pass 2 MiB on some of
/// the title's programs (taken from another GPL-3.0 tree).
/// `HLE_WORKER_STACK_MB=<n>` sets it (`0`: the default); unset, 64 MiB
/// under Wine, the default elsewhere. Reserved, not committed: it costs
/// address space, not memory.
fn worker_stack() -> Option<usize> {
    let mb = std::env::var("HLE_WORKER_STACK_MB").ok().and_then(|v| v.trim().parse::<usize>().ok());
    match mb {
        Some(0) => None,
        Some(mb) => Some(mb.min(1024) << 20),
        None => crate::host::on_wine().then_some(64 << 20),
    }
}

/// Starts the workers ([`worker_count`]) on first use.
fn workers() -> bool {
    static RUNNING: OnceLock<bool> = OnceLock::new();
    *RUNNING.get_or_init(|| {
        let mut running = false;
        guard_start();
        let counts = worker_count();
        let _ = ALL_WORKERS.set(counts);
        let Counts { steady, held, all } = counts;
        let in_play = in_play_workers_for(steady, play_workers());
        tracing::info!(
            steady,
            in_play,
            "host pipeline workers: in play, once the world is loaded (HLE_PLAY_WORKERS; 0 = the steady count)"
        );
        for i in 0..all {
            running |= spawn_worker_slot(Some((i, steady, in_play)), false, i >= held);
        }
        running
    })
}

/// Whether the workers run at normal priority while the title is held at
/// its menu ([`holding_input`]), and below normal only from then on.
/// `HLE_PIPELINE_HOLD_PRIORITY=normal|below`.
fn raise_in_hold() -> bool {
    static RAISE: OnceLock<bool> = OnceLock::new();
    *RAISE.get_or_init(|| parse_raise_in_hold(std::env::var("HLE_PIPELINE_HOLD_PRIORITY").ok().as_deref()))
}

fn parse_raise_in_hold(value: Option<&str>) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("normal" | "1") => true,
        Some("below" | "below_normal" | "0") => false,
        _ => RAISE_IN_HOLD_DEFAULT,
    }
}

const RAISE_IN_HOLD_DEFAULT: bool = false;

/// Whether a worker runs at normal priority for the pipeline it makes next.
fn raised_now(holding: bool, raise_in_hold: bool) -> bool {
    holding && raise_in_hold
}

/// Starts one pipeline worker. A worker the driver's compiler crashes under
/// never returns (see [`guard_start`]): `lost` replaces it with one of
/// these.
fn spawn_worker() -> bool {
    spawn_worker_slot(None, false, false)
}

/// The workers of the hold ([`worker_count`]): as many make pipelines while the title stands
/// still for them in play ([`still_workers`]).
static ALL_WORKERS: OnceLock<Counts> = OnceLock::new();

/// Whether every worker makes pipelines while the title stands still for them in play
/// (`HLE_STILL_WORKERS`, on unless `0`): the title draws nothing then, so the workers past those
/// of play ([`play_workers`], 2) take nothing from it. They leave once it shows a picture again.
fn still_workers_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| unless_off(std::env::var("HLE_STILL_WORKERS").ok().as_deref()))
}

/// How many workers to start for a title standing still: up to `all` alive, none past it.
fn still_workers_wanted(all: usize, alive: u64) -> usize {
    all.saturating_sub(usize::try_from(alive).unwrap_or(usize::MAX))
}

/// While the title stands still for pipelines in play: as many workers as at the hold, the ones
/// started here leaving once the title shows a picture again ([`spawn_worker_slot`] `still`).
fn still_workers() {
    if !still_workers_on() || !PHASES_DONE.load(Ordering::Acquire) {
        return;
    }
    let Some(counts) = ALL_WORKERS.get() else { return };
    let alive = WORKERS.load(Ordering::Relaxed);
    let first = usize::try_from(alive).unwrap_or(usize::MAX);
    for i in 0..still_workers_wanted(counts.all, alive) {
        if !spawn_worker_slot(None, true, first + i >= counts.held) {
            break;
        }
        STILL_STARTED.store(true, Ordering::Relaxed);
    }
}

/// Whether workers were started for a title standing still ([`still_workers`]) and not yet told
/// that it shows a picture again ([`still_workers_end`]).
static STILL_STARTED: AtomicBool = AtomicBool::new(false);

/// Once the title shows a picture again: every worker is woken, under the queue's lock as a phase
/// change is ([`publish_phase_flag`]), so those started for the stand-still leave now instead of
/// sleeping on until a later wake, which one of them would then take from a worker that stays.
fn still_workers_end(now: Instant) {
    if STILL_STARTED.load(Ordering::Relaxed) && !crate::host::title_still(now) {
        STILL_STARTED.store(false, Ordering::Relaxed);
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        AVAILABLE.notify_all();
    }
}

/// The slots of the workers that left by themselves, for the next ones started ([`take_slot`]).
static FREE_SLOTS: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());

fn free_slots() -> std::sync::MutexGuard<'static, BTreeSet<usize>> {
    FREE_SLOTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The slot of a new worker: the first one given back, else one no worker had. Every stand-still in play starts
/// workers that leave after it ([`still_workers`]): with a new slot each, those past the guard's ([`MAX_SLOTS`]) came
/// after a few of them, and a crash of the compiler under one ended the run. The slot of a worker the
/// compiler crashed under is never given back.
fn take_slot(free: &mut BTreeSet<usize>, next: &AtomicUsize) -> usize {
    free.pop_first().unwrap_or_else(|| next.fetch_add(1, Ordering::Relaxed))
}

/// Starts a worker in its own slot ([`take_slot`]): the slot names it to
/// the compiler guard ([`WORKER_SLOT`]), to the queue ([`next`], its maker
/// id in [`Pending::maker`]) and to the waiters that raise it
/// ([`register_worker`], [`PRIORITY_LOCKS`], [`BOOSTED`]). A replacement
/// for one the compiler crashed under takes a new slot, so a waiter never
/// raises the new worker for the pipeline the lost one was making.
/// `hold_role`: its index, the steady count and the in-play count, for one
/// that leaves when the hold ends or in play ([`leaves_for_phase`]); none
/// for a replacement.
/// `still`: one started while the title stands still in play ([`still_workers`]), that leaves at
/// its next look once the title shows a picture again.
/// `shares`: one past those the installed memory lets, at work only while enough of it is free ([`Share`]).
fn spawn_worker_slot(hold_role: Option<(usize, usize, usize)>, still: bool, shares: bool) -> bool {
    let slot = take_slot(&mut free_slots(), &NEXT_SLOT);
    if shares {
        SHARERS.fetch_add(1, Ordering::Relaxed);
    }
    let mut builder = std::thread::Builder::new().name(format!("hle-pipelines-{slot}"));
    if let Some(stack) = worker_stack() {
        builder = builder.stack_size(stack);
    }
    let spawned = builder.spawn(move || {
        WORKER_SLOT.set(slot);
        register_worker(slot);
        // Its lock and mark ([`PRIORITY_LOCKS`], [`BOOSTED`]); a
        // worker past them has its own, which no waiter raises by.
        let spare = (Mutex::new(()), AtomicU8::new(BOOST_NONE));
        let (lock, mark) = match (PRIORITY_LOCKS.get(slot), BOOSTED.get(slot)) {
            (Some(lock), Some(mark)) => (lock, mark),
            _ => (&spare.0, &spare.1),
        };
        let mut raised: Option<bool> = None;
        loop {
            // The run ends: what is made already is written first ([`run_ends`]).
            while ending() {
                std::thread::sleep(Duration::from_secs(1));
            }
            let asked = Instant::now();
            let retire = || {
                if still {
                    return !crate::host::title_still(Instant::now());
                }
                hold_role.is_some_and(|(i, steady, in_play)| {
                    leaves_for_phase(i, steady, in_play, holding_input(), PHASES_DONE.load(Ordering::Acquire))
                })
            };
            let taken = if shares {
                next_shared(slot, retire).map(|(p, share)| (p, Some(share)))
            } else {
                next(slot, retire).map(|p| (p, None))
            };
            // (The share is given back at the end of this turn, its pipeline made or put back.)
            let Some((p, share)) = taken else {
                // Its first compiles of shaders end with it ([`Queue::done`]).
                QUEUE.lock().unwrap_or_else(|e| e.into_inner()).done(slot);
                // One started for a stand-still may leave on a wake meant for a pipeline queued:
                // the wake goes on to another worker (a no-op with none waiting; a busy one takes
                // it at its next look).
                if still {
                    AVAILABLE.notify_one();
                }
                let left = WORKERS.fetch_sub(1, Ordering::Relaxed).saturating_sub(1);
                if shares && SHARERS.fetch_sub(1, Ordering::Relaxed) == 1 {
                    tracing::info!(
                        pipelines = SHARED_MADE.load(Ordering::Relaxed),
                        looks_without_memory = SHARED_SHORT.load(Ordering::Relaxed),
                        workers_left = left,
                        "host pipeline workers: those at work while memory is free have left (HLE_HOLD_BY_RAM; totals of the run)"
                    );
                }
                if !still && PHASES_DONE.load(Ordering::Acquire) && !holding_input() {
                    let retired = PLAY_RETIRED.fetch_add(1, Ordering::Relaxed) + 1;
                    tracing::info!(
                        retired_in_play = retired,
                        workers_left = left,
                        "host pipeline workers: one left in play (HLE_PLAY_WORKERS)"
                    );
                }
                // (The last thing it does: the next worker started may have it at once.)
                free_slots().insert(slot);
                return;
            };
            // A draw asked for it before this worker took it: a
            // title thread may be waiting for it since it was
            // queued, and found no maker to raise then
            // ([`until_made`] raises at each wake, and the next
            // wake may be this pipeline made). Raised from the
            // start, and set back after it ([`after_made`]).
            if boost_on_pop(lock, mark, &p, || set_own_thread_priority(true)) {
                BOOSTS.fetch_add(1, Ordering::Relaxed);
            }
            // Below the title's own threads (loading, recording),
            // but not while it is held at its menu, where it has
            // little to do ([`raise_in_hold`]); not over a raise
            // a waiter made meanwhile ([`set_own_priority`]).
            let want = raised_now(holding_input(), raise_in_hold());
            raised = set_own_priority(lock, mark, raised, want, |normal| {
                set_own_thread_priority(normal);
            });
            let began = Instant::now();
            BUSY.fetch_add(1, Ordering::Relaxed);
            // At the menu, one no title thread asked for, not put back
            // before: if another worker is making the same host pipeline,
            // put back in the queue and the next taken
            // (`super::blobs::deferring`).
            let may_put_back = holding_input() && !POPPED_ASKED.get() && !p.put_back.load(Ordering::Relaxed);
            let put_back;
            {
                // Cleared however `make` ends: no stale maker
                // for a waiter to raise.
                let _making = Making::new(&p.maker, worker_id(slot));
                // If the compiler crashes in here this thread never
                // returns: `lost` accounts for what follows for it.
                let _compile = Compile::begin(slot, &p);
                p.make_began_ms.store(crate::host::now_ms() + 1, Ordering::Relaxed);
                put_back = super::blobs::deferring(may_put_back, || p.make()).1;
            }
            BUSY.fetch_sub(1, Ordering::Relaxed);
            if put_back {
                p.put_back.store(true, Ordering::Relaxed);
                QUEUE.lock().unwrap_or_else(|e| e.into_inner()).put_back(&p);
                AVAILABLE.notify_one();
                raised = after_made(lock, mark, raised);
                continue;
            }
            // Raised by a waiter: only the worker sets itself
            // back, at its next pipeline ([`after_made`]).
            raised = after_made(lock, mark, raised);
            let ns = |d: Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
            WORKER_NS[0].fetch_add(ns(began - asked), Ordering::Relaxed);
            WORKER_NS[1].fetch_add(ns(began.elapsed()), Ordering::Relaxed);
            if share.is_some() {
                SHARED_MADE.fetch_add(1, Ordering::Relaxed);
            }
            finished(&p);
        }
    });
    if let Err(e) = spawned {
        if shares {
            SHARERS.fetch_sub(1, Ordering::Relaxed);
        }
        free_slots().insert(slot);
        tracing::warn!(error = %e, "host pipeline workers: one not started");
        false
    } else {
        WORKERS.fetch_add(1, Ordering::Relaxed);
        true
    }
}

/// Workers a waiting thread can raise ([`boost_maker`]); any past these
/// keep their own priority throughout.
const BOOSTABLE: usize = 64;

/// Each worker's thread, duplicated with only the rights to set and read
/// its priority ([`register_worker`]); 0 before it starts or if that
/// failed. Read, and closed when the slot's next worker comes, only under
/// the slot's lock ([`PRIORITY_LOCKS`]): a closed handle's value can be
/// reused for another object. A thread that left keeps a valid handle its
/// priority calls fail on.
static WORKER_HANDLES: [AtomicUsize; BOOSTABLE] = [const { AtomicUsize::new(0) }; BOOSTABLE];

/// Boost state per worker in [`BOOSTED`]: unboosted, provisionally
/// checking ownership under [`PRIORITY_LOCKS`], or raised to normal priority.
/// Separating `BOOST_CHECKING` from `BOOST_RAISED` keeps `after_made`
/// lock-free when unboosted without letting a stale waiter's provisional
/// check make a live waiter (or `boost_on_pop`) skip raising on its
/// lock-free fast path.
const BOOST_NONE: u8 = 0;
const BOOST_CHECKING: u8 = 1;
const BOOST_RAISED: u8 = 2;

/// Workers raised to normal priority by a thread waiting for the pipeline
/// they make ([`boost_maker`]), until they set themselves back
/// ([`after_made`]). Set and cleared only under the worker's lock
/// ([`PRIORITY_LOCKS`]); read without it only to skip taking it.
static BOOSTED: [AtomicU8; BOOSTABLE] = [const { AtomicU8::new(BOOST_NONE) }; BOOSTABLE];

/// Taken around each change of worker `i`'s priority and of its mark in
/// [`BOOSTED`], by the worker and by the threads that raise it: every
/// priority call on one worker is ordered by it, so a worker never sets
/// itself back over a raise it has not seen, and a raise never lands after
/// the worker is done with the pipeline it was for. Not taken by a worker
/// whose priority stays as it knows it, nor by a waiter that finds it marked.
static PRIORITY_LOCKS: [Mutex<()>; BOOSTABLE] = [const { Mutex::new(()) }; BOOSTABLE];

/// Worker `i`'s id in [`Pending::maker`]: its index plus one.
fn worker_id(i: usize) -> u32 {
    u32::try_from(i + 1).unwrap_or(u32::MAX)
}

/// Sets the calling worker's own priority: normal, or below normal.
/// Whether it was set.
fn set_own_thread_priority(normal: bool) -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL,
    };
    let priority = if normal { THREAD_PRIORITY_NORMAL } else { THREAD_PRIORITY_BELOW_NORMAL };
    // SAFETY: a plain call on our own thread's pseudo handle.
    unsafe { SetThreadPriority(GetCurrentThread(), priority) != 0 }
}

/// Keeps worker `i`'s thread handle for [`boost_maker`] (on the worker's own thread).
fn register_worker(i: usize) {
    use windows_sys::Win32::Foundation::{CloseHandle, DuplicateHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_LIMITED_INFORMATION,
    };
    let (Some(slot), Some(lock)) = (WORKER_HANDLES.get(i), PRIORITY_LOCKS.get(i)) else { return };
    let mut handle: HANDLE = std::ptr::null_mut();
    // SAFETY: duplicates this thread's pseudo handle into a real one, for
    // this process, with no options.
    let duplicated = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            GetCurrentThread(),
            GetCurrentProcess(),
            &mut handle,
            THREAD_SET_LIMITED_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION,
            0,
            0,
        )
    } != 0;
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let before = slot.swap(if duplicated { handle as usize } else { 0 }, Ordering::AcqRel);
    if before != 0 {
        // SAFETY: ours, of the slot's worker before this one, and read by a waiter only under the lock held.
        unsafe { CloseHandle(before as HANDLE) };
    }
    if !duplicated {
        tracing::debug!(worker = i, "host pipeline workers: no handle to raise one by, waits on it are not boosted");
    }
}

/// The worker a thread waiting for a pipeline raises: the one making it
/// (`maker`, its index plus one, [`Pending::maker`]), unless it is made or
/// past [`BOOSTABLE`].
fn boost_target(maker: u32, made: bool) -> Option<usize> {
    let i = usize::try_from(maker).ok()?.checked_sub(1)?;
    (!made && i < BOOSTABLE).then_some(i)
}

/// Raises a worker (`raise`) and marks it raised (`mark`), under its lock
/// (`lock`), if it is not marked yet and still makes the pipeline the raise
/// is for (`still_making`): whether it raised it. A `raise` that fails
/// (false) leaves it unmarked. Once at most, never retried: the worker
/// clears the mark and sets itself back only under the same lock
/// ([`after_made`], [`set_own_priority`]), so no raise lands unmarked after
/// it set itself back, and none outlasts the pipeline it was for.
///
/// `BOOST_CHECKING` is stored before `still_making` looks, as the worker
/// gives the pipeline up ([`Making`]) before it looks at the mark
/// ([`after_made`]), all sequentially consistent: either the worker sees
/// `!= BOOST_NONE` and waits for the lock to clear it, or `still_making`
/// sees the pipeline given up and the mark returns to `BOOST_NONE` with no
/// raise. Because the lock-free fast path only skips on `BOOST_RAISED`, a
/// stale waiter checking an already-finished pipeline never causes a
/// concurrent live waiter or `boost_on_pop` to skip raising.
fn raise_marked(
    lock: &Mutex<()>,
    mark: &AtomicU8,
    still_making: impl FnOnce() -> bool,
    raise: impl FnOnce() -> bool,
) -> bool {
    if mark.load(Ordering::Acquire) == BOOST_RAISED {
        return false;
    }
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if mark.load(Ordering::Relaxed) == BOOST_RAISED {
        return false;
    }
    mark.store(BOOST_CHECKING, Ordering::SeqCst);
    if still_making() && raise() {
        mark.store(BOOST_RAISED, Ordering::SeqCst);
        return true;
    }
    mark.store(BOOST_NONE, Ordering::SeqCst);
    false
}

/// A worker's priority as it knows it (`raised`, [`raised_now`]) after a
/// pipeline: forgotten if a waiter raised it meanwhile (`mark`), so the
/// worker sets it again before its next pipeline. Waiters only raise; only
/// the worker lowers itself. Its lock (`lock`) is taken only when
/// `mark != BOOST_NONE`.
fn after_made(lock: &Mutex<()>, mark: &AtomicU8, raised: Option<bool>) -> Option<bool> {
    if mark.load(Ordering::SeqCst) == BOOST_NONE {
        return raised;
    }
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if mark.swap(BOOST_NONE, Ordering::SeqCst) == BOOST_RAISED { None } else { raised }
}

/// Sets a worker's own priority (`set`, normal if true) to `want` for its
/// next pipeline, unless it has it already as it knows it (`raised`), or a
/// waiter raised it (`mark`): raised, it stays so until [`after_made`].
/// The priority it knows then. Under its lock (`lock`) only to change it,
/// so no waiter's raise falls between the look at the mark and the change.
fn set_own_priority(
    lock: &Mutex<()>,
    mark: &AtomicU8,
    raised: Option<bool>,
    want: bool,
    set: impl FnOnce(bool),
) -> Option<bool> {
    if raised == Some(want) {
        return raised;
    }
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if mark.load(Ordering::Relaxed) == BOOST_RAISED {
        return raised;
    }
    set(want);
    Some(want)
}

/// Raises a worker that just took `p` ([`Queue::pop`]) itself (`raise`), if
/// a draw asked for `p` before ([`ready`] marks the ask before it queues it,
/// under the queue's lock): whether it did ([`raise_marked`]). A thread that
/// waits for `p` and looks at its maker later ([`boost_maker`]) finds it
/// marked and leaves it.
fn boost_on_pop(lock: &Mutex<()>, mark: &AtomicU8, p: &Pending, raise: impl FnOnce() -> bool) -> bool {
    p.asked.load(Ordering::Relaxed) != u64::MAX && raise_marked(lock, mark, || true, raise)
}

/// Raises the worker making `p` (`raise`, given its index), through its
/// lock and mark in `locks` and `marks` ([`raise_marked`]): whether it did.
/// Its maker is looked at again under the lock, so a worker that finished
/// `p` or gave it up to another meanwhile is left as it is.
fn boost_maker_in(p: &Pending, locks: &[Mutex<()>], marks: &[AtomicU8], raise: impl FnOnce(usize) -> bool) -> bool {
    let target = || boost_target(p.maker.load(Ordering::SeqCst), p.made.get().is_some());
    let Some(i) = target() else { return false };
    let (Some(lock), Some(mark)) = (locks.get(i), marks.get(i)) else { return false };
    raise_marked(lock, mark, || target() == Some(i), || raise(i))
}

/// Raises the worker making `p` to normal priority, for a thread that waits
/// for it: a below-normal worker is otherwise preempted by the title's own
/// threads while the title's render thread waits on it (priority
/// inversion). Once per worker until it sets itself back ([`after_made`]);
/// never one that is done with `p` ([`boost_maker_in`]).
fn boost_maker(p: &Pending) {
    let raised = boost_maker_in(p, &PRIORITY_LOCKS, &BOOSTED, |i| {
        let handle = WORKER_HANDLES[i].load(Ordering::Acquire);
        // SAFETY: a handle of ours with the right to set the priority; the lock its slot is under is held here.
        handle != 0
            && unsafe {
                use windows_sys::Win32::System::Threading::{SetThreadPriority, THREAD_PRIORITY_NORMAL};
                SetThreadPriority(handle as windows_sys::Win32::Foundation::HANDLE, THREAD_PRIORITY_NORMAL) != 0
            }
    });
    if raised {
        BOOSTS.fetch_add(1, Ordering::Relaxed);
    }
}

/// Workers raised by a waiting thread ([`boost_maker`]), since the start.
static BOOSTS: AtomicU64 = AtomicU64::new(0);

/// Gives up a pipeline's maker (`slot`, [`Pending::maker`]) when the worker
/// whose id it holds (`id`, [`worker_id`]) is done with it, however
/// [`Pending::make`] ends. Left to another worker that took it since: one
/// released unasked ([`Pending::release_if_unasked`]) can be asked for,
/// queued and taken again before the worker that released it gets here.
struct Making<'a> {
    slot: &'a AtomicU32,
    id: u32,
}

impl<'a> Making<'a> {
    fn new(slot: &'a AtomicU32, id: u32) -> Self {
        Self { slot, id }
    }
}

impl Drop for Making<'_> {
    fn drop(&mut self) {
        // Sequentially consistent, before the worker looks at its mark
        // ([`raise_marked`]).
        let _ = self.slot.compare_exchange(self.id, 0, Ordering::SeqCst, Ordering::SeqCst);
    }
}

/// The workers' time since the start, in ns: waiting for a pipeline to
/// make, and making them (of which the translations' and the host's are
/// `TRANSLATION_NS` and the blobs' counts). Read by [`say_drained`].
static WORKER_NS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The most pipelines waiting at once since the workers last ran out.
static PEAK: AtomicU64 = AtomicU64::new(0);

/// The most pipelines waiting at once since the start: never reset, unlike
/// [`PEAK`] ([`say_drained`]); said when the hold ends ([`progress`]).
static HOLD_PEAK: AtomicU64 = AtomicU64::new(0);

/// The workers ran out of work: the "host pipelines: all made" line, after
/// a batch of 10 or more.
fn say_drained() {
    use super::blobs::{LOADED, MADE};
    if PEAK.swap(0, Ordering::Relaxed) >= 10 {
        let (from_blob, compiled) = super::blobs::in_play_counts();
        tracing::debug!(
            made = MADE.load(Ordering::Relaxed),
            loaded = LOADED.load(Ordering::Relaxed),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed),
            created_in_play = from_blob.n + compiled.n,
            created_in_play_from_blob = from_blob.n,
            from_blob_driver_ms = format_args!("{:.1}", from_blob.total_ms),
            from_blob_longest_ms = format_args!("{:.1}", from_blob.longest_ms),
            created_in_play_compiled = compiled.n,
            compiled_driver_ms = format_args!("{:.1}", compiled.total_ms),
            compiled_longest_ms = format_args!("{:.1}", compiled.longest_ms),
            blocked_ms_total = format_args!("{:.3}", blocked_ms()),
            kept_for_draws = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
            kept_compute = KEPT_COMPUTE.load(Ordering::Relaxed),
            released_unasked = RELEASED.load(Ordering::Relaxed),
            not_made_blob_on_disk = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
            lasting_waits_kept = KEPT[0].load(Ordering::Relaxed),
            lasting_waits_lost = KEPT[1].load(Ordering::Relaxed),
            lasting_wait_ms = KEPT_MS.load(Ordering::Relaxed),
            created_graphics = CREATED[0].load(Ordering::Relaxed),
            created_compute = CREATED[1].load(Ordering::Relaxed),
            skipped_compiler_crash_list = SKIPPED_BAD.load(Ordering::Relaxed),
            workers_lost_to_compiler_crashes = GUARD_CAUGHT.load(Ordering::Relaxed),
            short_wait_episodes = SHORT[0].load(Ordering::Relaxed),
            short_wait_episode_ms = SHORT[1].load(Ordering::Relaxed),
            watchdog_feeds = FEEDS.load(Ordering::Relaxed),
            resident_gb = format_args!("{:.1}", crate::host::private_resident() as f64 / 1e9),
            workers_waiting_s = WORKER_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            workers_making_s = WORKER_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            translating_s = super::TRANSLATION_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            waiting_for_translations_s =
                super::TRANSLATION_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            "host pipelines: all made"
        );
    }
}

/// Breakable-glass alpha prepass pixel shader that crashes AMD's `amdxc64`
/// shader compiler on RX 9060 XT / 9070 XT (RDNA 3/4). Skipped automatically
/// on AMD GPUs unless `HLE_AMD_GLASS_PREPASS=1`.
const AMD_GLASS_PREPASS: &str = "cad3ecfdcdcf2a7d";

/// Parses `HLE_LEAVE_OUT` hashes (with an optional `0x` prefix) and invalid entries.
fn parse_leave_out(value: Option<&str>) -> (Vec<String>, Vec<String>) {
    let mut hashes = Vec::new();
    let mut invalid = Vec::new();
    for raw in value.unwrap_or_default().split(',') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let hash = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
            .unwrap_or(token)
            .to_ascii_lowercase();
        if hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            if !hashes.contains(&hash) {
                hashes.push(hash);
            }
        } else {
            invalid.push(token.to_owned());
        }
    }
    (hashes, invalid)
}

/// Shader hashes whose pipelines are skipped via `HLE_LEAVE_OUT=<hash>[,...]`.
fn leave_out() -> &'static [String] {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(|| {
        let value = std::env::var("HLE_LEAVE_OUT").ok();
        let (hashes, invalid) = parse_leave_out(value.as_deref());
        if !invalid.is_empty() {
            tracing::warn!(
                invalid = ?invalid,
                valid = hashes.len(),
                "HLE_LEAVE_OUT ignored invalid shader hash entries"
            );
        }
        hashes
    })
}

fn amd_glass_left_out(shaders: &[Arc<Shader>]) -> bool {
    static KEEP: OnceLock<bool> = OnceLock::new();
    if *KEEP.get_or_init(|| std::env::var_os("HLE_AMD_GLASS_PREPASS").is_some_and(|v| v == "1")) {
        return false;
    }
    static IS_AMD: OnceLock<bool> = OnceLock::new();
    let is_amd = *IS_AMD.get_or_init(|| crate::host::host().is_some_and(|h| h.is_amd()));
    is_amd && shaders.iter().any(|s| s.hash.eq_ignore_ascii_case(AMD_GLASS_PREPASS))
}

fn left_out(shaders: &[Arc<Shader>]) -> Option<&'static str> {
    if !leave_out().is_empty() && shaders.iter().any(|s| leave_out().contains(&s.hash)) {
        return Some("named in HLE_LEAVE_OUT");
    }
    if amd_glass_left_out(shaders) {
        return Some("AMD amdxc64 breakable-glass prepass crash workaround (HLE_AMD_GLASS_PREPASS=1 keeps it)");
    }
    None
}

/// Compiler crashes and hangs recorded by the runtime guard, one per line
/// (`warm-bad.txt` beside the pipeline blobs). Ported from another
/// GPL-3.0 tree: recorded entries
/// use `<key> fp=<fingerprint> ...` so older binaries still see the key in
/// column one while translator updates retry them automatically; bare
/// `<key> ...` lines remain compatible and `#` begins a comment.
pub(crate) const WARM_BAD_FILE: &str = "warm-bad.txt";

/// Pipelines not made for being on the warm-bad list: the driver's compiler
/// crashed on them before.
static SKIPPED_BAD: AtomicU64 = AtomicU64::new(0);
/// Workers the driver's compiler crashed under and `lost` replaced.
static GUARD_CAUGHT: AtomicU64 = AtomicU64::new(0);

/// The keys of the pipelines the driver's compiler crashed or hung on.
/// Loaded on first use; `HLE_WARM_BAD=0` leaves the file unread.
static BAD_KEYS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Whether `warm-bad.txt` is ignored (`HLE_WARM_BAD=0`).
fn warm_bad_disabled() -> bool {
    std::env::var("HLE_WARM_BAD").is_ok_and(|v| v.trim() == "0")
}

/// Whether the host GPU is an AMD card (read-only use of the existing host
/// detector; `host.rs` is untouched by this lane).
fn amd_host() -> bool {
    static AMD: OnceLock<bool> = OnceLock::new();
    *AMD.get_or_init(|| crate::host::host().is_some_and(|h| h.is_amd()))
}

/// What a warm-bad entry depends on besides the title: the translator with
/// its settings, the crate build, the host vendor and its driver's version.
/// A translator or driver update retries guarded pipelines automatically;
/// bare-key lines apply regardless.
fn warm_fingerprint() -> String {
    let mut h = blake3::Hasher::new();
    let nvidia = crate::host::host().is_some() && hle_shader::emit::host_nvidia();
    for source in hle_shader::sources() {
        // (as the shader cache's key: without the NVIDIA-only code on any other host)
        let source = hle_shader::host_text::for_host(source, nvidia);
        h.update(&(source.len() as u64).to_le_bytes());
        h.update(source.as_bytes());
    }
    h.update(env!("CARGO_PKG_VERSION").as_bytes());
    h.update(&[u8::from(amd_host())]);
    h.update(&driver_version().to_le_bytes());
    h.finalize().to_hex()[..16].to_owned()
}

/// The host adapter's user-mode driver version (DXGI's
/// `CheckInterfaceSupport`), 0 when it is not told.
fn driver_version() -> i64 {
    static VERSION: OnceLock<i64> = OnceLock::new();
    *VERSION.get_or_init(|| {
        use windows::Win32::Graphics::Dxgi::*;
        use windows::core::Interface;
        let Some(host) = crate::host::host() else {
            return 0;
        };
        // SAFETY: plain factory and adapter queries for a live device.
        unsafe {
            CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
                .and_then(|factory| factory.EnumAdapterByLuid::<IDXGIAdapter1>(host.device.GetAdapterLuid()))
                .and_then(|adapter| adapter.CheckInterfaceSupport(&IDXGIDevice::IID))
                .unwrap_or(0)
        }
    })
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Formats a `warm-bad.txt` entry with the pipeline key in column one (so
/// older binaries still quarantine the key) and a tagged fingerprint so
/// translator updates retry it automatically.
fn format_bad_entry(key: &str, fingerprint: &str, reason: &str) -> String {
    if reason.is_empty() {
        format!("{key} fp={fingerprint}")
    } else {
        format!("{key} fp={fingerprint} {reason}")
    }
}

/// Pipeline keys from `warm-bad.txt` that apply to `fingerprint`.
///
/// Blank lines and `#` comments are ignored. Entries tagged with a
/// fingerprint (`<key> fp=<16-hex-fingerprint> ...`, or
/// `<16-hex-fingerprint> <32-hex-key> ...`) apply only when their
/// fingerprint matches `fingerprint`, so a translator update
/// automatically retries them. Legacy or manually added bare-key lines
/// (`<key> ...`) continue to apply regardless of fingerprint.
fn parse_bad_keys(text: &str, fingerprint: &str) -> HashSet<String> {
    let mut keys = HashSet::new();
    for line in text.lines() {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(first) = parts.next() else {
            continue;
        };
        if let Some(second) = parts.next() {
            if let Some(fp) = second.strip_prefix("fp=")
                && is_hex(fp, 16)
            {
                if fp == fingerprint {
                    keys.insert(first.to_owned());
                }
                continue;
            }
            if is_hex(first, 16) && is_hex(second, 32) {
                if first == fingerprint {
                    keys.insert(second.to_owned());
                }
                continue;
            }
        }
        keys.insert(first.to_owned());
    }
    keys
}

/// A first crash of `key`'s pipeline under `fingerprint`: a comment line, so
/// it leaves nothing out by itself ([`parse_bad_keys`] and older builds skip
/// `#` lines).
fn strike_line(key: &str, fingerprint: &str, shaders: &str) -> String {
    format!("# strike {key} fp={fingerprint} ended the compiler once: {shaders}")
}

/// Whether `listed` holds a strike for `key` under `fingerprint`.
fn has_strike(listed: &str, key: &str, fingerprint: &str) -> bool {
    let tag = format!("fp={fingerprint}");
    listed.lines().any(|line| {
        let mut parts = line.trim_start().strip_prefix("# strike ").into_iter().flat_map(str::split_whitespace);
        parts.next() == Some(key) && parts.next() == Some(tag.as_str())
    })
}

fn bad_keys<R>(f: impl FnOnce(&mut HashSet<String>) -> R) -> R {
    let mut keys = BAD_KEYS.lock().unwrap_or_else(|e| e.into_inner());
    let keys = keys.get_or_insert_with(|| {
        if warm_bad_disabled() {
            return Default::default();
        }
        let listed = super::blobs::dir()
            .and_then(|d| std::fs::read_to_string(d.join(WARM_BAD_FILE)).ok())
            .unwrap_or_default();
        if listed.is_empty() {
            return Default::default();
        }
        parse_bad_keys(&listed, &warm_fingerprint())
    });
    f(keys)
}

fn is_bad_key(key: &str) -> bool {
    bad_keys(|keys| keys.contains(key))
}

/// Whether the driver's compiler crashes are caught
/// (`HLE_COMPILER_GUARD=0`: not).
fn guard_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("HLE_COMPILER_GUARD").map_or(true, |v| v.trim() != "0"))
}

/// Worker threads that can be told apart by the guard, over the run.
const MAX_SLOTS: usize = 128;
/// Per worker slot: its compile crashed (set in the handler), where.
static CRASHED: [AtomicBool; MAX_SLOTS] = [const { AtomicBool::new(false) }; MAX_SLOTS];
static FAULT_ADDR: [AtomicU64; MAX_SLOTS] = [const { AtomicU64::new(0) }; MAX_SLOTS];
static FAULT_RIP: [AtomicU64; MAX_SLOTS] = [const { AtomicU64::new(0) }; MAX_SLOTS];
static NEXT_SLOT: AtomicUsize = AtomicUsize::new(0);
/// The event the handler signals (a Win32 handle).
static CRASH_EVENT: AtomicUsize = AtomicUsize::new(0);
/// What each slot's worker is making. Never locked by the handler.
static ACTIVE_JOBS: Mutex<Vec<Option<Arc<Pending>>>> = Mutex::new(Vec::new());

thread_local! {
    /// This worker's slot (`usize::MAX`: none).
    static WORKER_SLOT: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
    /// Whether this thread is inside the compile of a pipeline.
    static COMPILING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A worker's compile of `p`: noted for the guard while it lasts.
struct Compile {
    slot: usize,
}

impl Compile {
    fn begin(slot: usize, p: &Arc<Pending>) -> Compile {
        if slot < MAX_SLOTS && guard_on() {
            let mut jobs = ACTIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
            if jobs.len() < MAX_SLOTS {
                jobs.resize(MAX_SLOTS, None);
            }
            jobs[slot] = Some(p.clone());
            COMPILING.set(true);
        }
        Compile { slot }
    }
}

impl Drop for Compile {
    fn drop(&mut self) {
        if COMPILING.replace(false) && self.slot < MAX_SLOTS {
            let mut jobs = ACTIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(job) = jobs.get_mut(self.slot) {
                *job = None;
            }
        }
    }
}

/// Installs the handler for the driver's compiler crashing (AMD's does on an
/// RX 9070 XT, and not on the same pipelines in every run: an access of the
/// first pages in `amdxc64.dll`, hle #208) and the thread that deals with
/// what it left. The handler does the least there is: it notes where,
/// signals, and leaves the worker asleep for good. No allocation, no lock,
/// no file: the crash may have been under any of them. The watcher puts the
/// pipeline on the list of those left out (`warm-bad.txt`), says it is not
/// made and starts another worker.
fn guard_start() {
    use windows_sys::Win32::System::Diagnostics::Debug::AddVectoredExceptionHandler;
    use windows_sys::Win32::System::Threading::CreateEventW;
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !guard_on() {
        return;
    }
    ONCE.call_once(|| {
        // Only AMD's D3D12 compiler is known to crash so (#208): with no
        // `amdxc64.dll` in the process (other vendors, Wine/vkd3d) nothing
        // is caught, and where it is loaded only faults inside it are.
        let Some((base, end)) = amdxc_range() else {
            tracing::info!("the driver's compiler guard is not installed: amdxc64.dll is not loaded (not an AMD D3D12 driver)");
            return;
        };
        AMDXC_BASE.store(base, Ordering::Relaxed);
        AMDXC_END.store(end, Ordering::Release);
        // SAFETY: an unnamed auto-reset event, no security attributes.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if event.is_null() {
            tracing::warn!("no event for the driver's compiler crashes: they are not caught");
            return;
        }
        CRASH_EVENT.store(event as usize, Ordering::Release);
        let spawned = std::thread::Builder::new().name("hle-pipeline-watch".into()).spawn(watch);
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "no thread for the driver's compiler crashes: they are not caught");
            return;
        }
        // SAFETY: a handler that lives as long as the process.
        unsafe {
            AddVectoredExceptionHandler(1, Some(compiler_crashed));
        }
        tracing::info!("the driver's compiler crashing on a worker is caught (HLE_COMPILER_GUARD=0: not)");
    });
}

/// Where `amdxc64.dll` is mapped, `[base, end)`: set once by [`guard_start`]
/// before the handler is added, read by the handler without a lock.
static AMDXC_BASE: AtomicU64 = AtomicU64::new(0);
static AMDXC_END: AtomicU64 = AtomicU64::new(0);

/// The range `amdxc64.dll` is mapped at, if it is loaded.
fn amdxc_range() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::ProcessStatus::{K32GetModuleInformation, MODULEINFO};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let name: Vec<u16> = "amdxc64.dll".encode_utf16().chain([0]).collect();
    // SAFETY: a NUL-terminated name; the module, if found, stays loaded with
    // the device, and the query only fills `info`.
    unsafe {
        let module = GetModuleHandleW(name.as_ptr());
        if module.is_null() {
            return None;
        }
        let mut info: MODULEINFO = std::mem::zeroed();
        if K32GetModuleInformation(GetCurrentProcess(), module, &mut info, std::mem::size_of::<MODULEINFO>() as u32) == 0 {
            return None;
        }
        let base = info.lpBaseOfDll as u64;
        Some((base, base + u64::from(info.SizeOfImage)))
    }
}

/// The handler: a worker inside a compile read or wrote one of the first
/// pages, at an instruction of `amdxc64.dll`. See [`guard_start`].
unsafe extern "system" fn compiler_crashed(
    info: *mut windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_CONTINUE_SEARCH;
    use windows_sys::Win32::System::Threading::{SetEvent, Sleep};
    // SAFETY: the system passes a live record.
    unsafe {
        let record = &*(*info).ExceptionRecord;
        if record.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS
            || record.NumberParameters < 2
            || record.ExceptionInformation[1] >= 0x10000
        {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        if !COMPILING.try_with(|c| c.get()).unwrap_or(false) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        // Only a fault of AMD's compiler itself: any other code's access
        // violation is left to its own handlers (or to end the run).
        #[cfg(target_arch = "x86_64")]
        {
            let rip = (*(*info).ContextRecord).Rip;
            if rip < AMDXC_BASE.load(Ordering::Relaxed) || rip >= AMDXC_END.load(Ordering::Acquire) {
                return EXCEPTION_CONTINUE_SEARCH;
            }
        }
        let slot = WORKER_SLOT.try_with(|s| s.get()).unwrap_or(usize::MAX);
        if slot >= MAX_SLOTS {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let _ = COMPILING.try_with(|c| c.set(false));
        FAULT_ADDR[slot].store(record.ExceptionInformation[1] as u64, Ordering::Relaxed);
        #[cfg(target_arch = "x86_64")]
        // SAFETY: the system passes a live context.
        FAULT_RIP[slot].store((*(*info).ContextRecord).Rip, Ordering::Relaxed);
        CRASHED[slot].store(true, Ordering::Release);
        let event = CRASH_EVENT.load(Ordering::Acquire);
        if event != 0 {
            // SAFETY: the event lives as long as the process.
            SetEvent(event as windows_sys::Win32::Foundation::HANDLE);
        }
        loop {
            // SAFETY: a plain sleep.
            Sleep(u32::MAX - 1);
        }
    }
}

/// How long pipelines may be in the making with none created by the driver
/// since its compiler crashed before the run is ended ([`watch`]). The
/// longest compiles seen took 14 s.
const STUCK_AFTER_CRASH: Duration = Duration::from_secs(120);

/// The thread that deals with the workers the compiler crashed under.
///
/// A crashed worker sleeps inside the driver, holding whatever the driver
/// held there: if that is a lock of its own, every later creation waits on
/// it for good and the title stands frozen. So after a crash, pipelines
/// in the making with none created or loaded by the driver for
/// [`STUCK_AFTER_CRASH`] end the run as a host failure: the pipeline is on
/// `warm-bad.txt` already, and the next run passes over it.
fn watch() {
    use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    let created = || super::blobs::MADE.load(Ordering::Relaxed) + super::blobs::LOADED.load(Ordering::Relaxed);
    // Since the last crash: when, and the driver's creations then.
    let mut since: Option<(Instant, u64)> = None;
    loop {
        let event = CRASH_EVENT.load(Ordering::Acquire);
        let wait = if since.is_some() { 5_000 } else { INFINITE };
        // SAFETY: the event lives as long as the process.
        unsafe { WaitForSingleObject(event as windows_sys::Win32::Foundation::HANDLE, wait) };
        for slot in 0..MAX_SLOTS {
            if CRASHED[slot].swap(false, Ordering::AcqRel) {
                lost(slot);
                since = Some((Instant::now(), created()));
            }
        }
        if let Some((at, then)) = since {
            // Disarmed only by the driver creating or loading a pipeline
            // again: `lost` already took the crashed worker out of the busy
            // count, so nothing in the making right after a crash says
            // nothing about the driver's state. While nothing is in the
            // making the clock restarts, so a later compile that never
            // returns (the crash left a driver lock held) still ends the run.
            if created() != then {
                since = None;
            } else if making_now() == 0 {
                since = Some((Instant::now(), then));
            } else if at.elapsed() >= STUCK_AFTER_CRASH {
                crate::host::fail(format_args!(
                    "pipelines: none created in {} s since the driver's compiler crashed, with {} in the making: \
                     the driver is stuck where the crash left it. The pipeline it crashed on is in warm-bad.txt, \
                     and the next run passes over it (hle #208; HLE_COMPILER_GUARD=0: not caught)",
                    STUCK_AFTER_CRASH.as_secs(),
                    making_now()
                ));
            }
        }
    }
}

/// The worker at `slot` is gone with the pipeline it was making.
fn lost(slot: usize) {
    let job = {
        let mut jobs = ACTIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
        jobs.get_mut(slot).and_then(Option::take)
    };
    let Some(p) = job else {
        return;
    };
    GUARD_CAUGHT.fetch_add(1, Ordering::Relaxed);
    tracing::error!(
        key = p.key,
        shaders = ?p.shaders,
        rip = format_args!("{:#x}", FAULT_RIP[slot].load(Ordering::Relaxed)),
        address = format_args!("{:#x}", FAULT_ADDR[slot].load(Ordering::Relaxed)),
        "the driver's compiler crashed making a pipeline: it is left out, the worker is replaced (hle #208; HLE_COMPILER_GUARD=0: not caught)"
    );
    // Left out for the rest of this run either way.
    let known = bad_keys(|keys| !keys.insert(p.key.clone()));
    if !known
        && let Some(dir) = super::blobs::dir()
    {
        use std::io::Write;
        let path = dir.join(WARM_BAD_FILE);
        let fingerprint = warm_fingerprint();
        // These crashes depend on load and do not hit the same pipelines
        // every run, and a lasting pipeline left out stays broken in every
        // later run: the first crash is only a strike (a comment, which no
        // reader of the file takes as an entry); a second crash of the same
        // pipeline under the same fingerprint, in a later run, lists it.
        let listed = std::fs::read_to_string(&path).unwrap_or_default();
        let line = if has_strike(&listed, &p.key, &fingerprint) {
            format_bad_entry(&p.key, &fingerprint, &format!("ended the compiler in two runs: {:?}", p.shaders))
        } else {
            strike_line(&p.key, &fingerprint, &format!("{:?}", p.shaders))
        };
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "{line}");
        }
    }
    let _ = p.made.set(None);
    // Its first compiles of shaders end with it ([`Queue::done`]).
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).done(slot);
    std::sync::atomic::fence(Ordering::SeqCst);
    {
        let (lock, done) = &DONE;
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        done.notify_all();
    }
    // The crashed worker never comes back from its compile: drop its busy
    // and worker counts before replacing it, and count its queue slot done.
    BUSY.fetch_sub(1, Ordering::Relaxed);
    WORKERS.fetch_sub(1, Ordering::Relaxed);
    // Its group's count of those being made ([`InGroup`]) is never dropped by
    // the thread that crashed.
    let _ = GROUP_NOW[p.group() as usize].fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
    finished(&p);
    // Each crashed worker stays parked with what the driver allocated for
    // its compile (hundreds of MB), so replacements are bounded: past that
    // the run ends, saying so, rather than growing past the worker cap.
    let caught = GUARD_CAUGHT.load(Ordering::Relaxed);
    if caught > MAX_GUARD_REPLACEMENTS {
        crate::host::fail(format_args!(
            "pipelines: the driver's compiler crashed {caught} times in this run; each crash is noted in warm-bad.txt \
             and a pipeline that crashes it in two runs is left out from then on (hle #208; HLE_COMPILER_GUARD=0: \
             not caught)"
        ));
    } else if !spawn_worker() {
        tracing::warn!("no worker to take the place of the one the compiler crashed under");
    }
}

/// Workers [`lost`] replaces in one run before the run is ended.
const MAX_GUARD_REPLACEMENTS: u64 = 4;

/// `HLE_PRELOAD=1` (off unless set): the run only makes the pipelines the
/// list of earlier runs names, then leaves before any input, once the
/// list and the blobs are on disk; the next start finds them all and its
/// hold at the menu is short. `HLE_PRELOAD_FLUSH_S` (default 120): how long
/// it waits at most for the blob writer before leaving.
fn preload_done(made: u64) {
    super::blobs::save_created();
    // The blobs are written by their own thread: until it has none left.
    let limit = Duration::from_secs(flush_limit_s(std::env::var("HLE_PRELOAD_FLUSH_S").ok().as_deref()));
    let began = Instant::now();
    while !flushed(super::blobs::queued_writes(), began.elapsed(), limit) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let not_written = super::blobs::queued_writes();
    tracing::info!(made, blobs_not_written = not_written, "pipelines: preload done, leaving");
    std::process::exit(0);
}

const PRELOAD_FLUSH_S: u64 = 120;

/// Whether `HLE_PRELOAD`'s value asks for a preload run, which leaves
/// before any input: only `1` (or `on`, `true`, `yes`), case and
/// surrounding whitespace ignored. Anything else, empty and `0 ` (cmd
/// keeps the space in `set HLE_PRELOAD=0 && ...`) among them, is a
/// normal run.
fn preload_asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// `HLE_PRELOAD_FLUSH_S`'s value in seconds, [`PRELOAD_FLUSH_S`] when unset or not a number.
fn flush_limit_s(value: Option<&str>) -> u64 {
    value.and_then(|s| s.trim().parse().ok()).unwrap_or(PRELOAD_FLUSH_S)
}

/// Whether a preload run leaves: the blob writer has none queued (and had
/// a moment to be handed the last), or `limit` has passed. With a fixed
/// wait of 10 s a run of 12 workers left 5,722 of 74,632 blobs unwritten.
fn flushed(queued: u64, waited: Duration, limit: Duration) -> bool {
    waited >= limit || (queued == 0 && waited >= Duration::from_secs(1).min(limit))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_wait_card_says_what_it_does() {
        assert_eq!(wait_card::key(5, 0), "overlay.wait.loading");
        assert_eq!(wait_card::key(0, 5), "overlay.wait.compiling");
        // A batch with both says what most of it is.
        assert_eq!(wait_card::key(53, 1), "overlay.wait.loading");
        assert_eq!(wait_card::key(1, 53), "overlay.wait.compiling");
        assert_eq!(wait_card::key(0, 0), "overlay.wait.compiling");
        // In play a rebuild; translating while our translations outnumber the driver's creations.
        assert_eq!(wait_card::doing(true, 0, 5, 9, 0), "overlay.wait.rebuilding");
        assert_eq!(wait_card::doing(false, 0, 5, 9, 3), "overlay.wait.translating");
        assert_eq!(wait_card::doing(false, 0, 5, 3, 3), "overlay.wait.compiling");
        assert_eq!(wait_card::doing(false, 53, 1, 0, 24), "overlay.wait.loading");
        for key in [
            "overlay.wait.loading",
            "overlay.wait.compiling",
            "overlay.wait.estimating",
            "overlay.wait.rebuilding",
            "overlay.wait.translating",
            "overlay.wait.big",
            "overlay.wait.big_now",
            "overlay.wait.mesh",
            "overlay.wait.compute",
            "overlay.wait.graphics",
            "overlay.wait.reading",
            "overlay.wait.ready",
            "overlay.wait.step.shaders",
            "overlay.wait.step.pipelines",
            "overlay.wait.step.saved",
            "overlay.wait.to_write",
            "overlay.wait.refused",
            "overlay.wait.left",
            "overlay.wait.under_minute",
            "overlay.wait.stuck",
            "overlay.wait.cpu",
            "overlay.wait.keeps",
            "overlay.wait.kept",
            "overlay.wait.first",
        ] {
            assert!(hle_core::i18n::lookup(key).is_some(), "{key} has no words");
        }
    }

    #[test]
    fn the_wait_card_title_changes_once_it_holds_a_second() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut state = None;
        assert_eq!(wait_card::steady(&mut state, "overlay.wait.compiling", t0), "overlay.wait.compiling");
        // A quarter of a second of translations: not shown.
        assert_eq!(wait_card::steady(&mut state, "overlay.wait.translating", t0 + ms(250)), "overlay.wait.compiling");
        assert_eq!(wait_card::steady(&mut state, "overlay.wait.compiling", t0 + ms(500)), "overlay.wait.compiling");
        assert_eq!(wait_card::steady(&mut state, "overlay.wait.translating", t0 + ms(750)), "overlay.wait.compiling");
        // Held for a second: shown.
        assert_eq!(wait_card::steady(&mut state, "overlay.wait.translating", t0 + ms(1500)), "overlay.wait.compiling");
        assert_eq!(wait_card::steady(&mut state, "overlay.wait.translating", t0 + ms(1750)), "overlay.wait.translating");
    }

    /// A first start under way: 25,120 of 60,619 made.
    fn under_way() -> wait_card::Facts {
        let part = |made, left, now| wait_card::Part { made, left, now };
        wait_card::Facts {
            title: "overlay.wait.compiling",
            hold: true,
            listed: true,
            made: 25_120,
            of: 60_619,
            groups: [part(37, 746, 14), part(210, 3_910, 4), part(873, 1_026, 0), part(24_000, 29_817, 6)],
            translated: 9_412,
            translating: 7,
            queued: 3_100,
            refused: 0,
            kept: 120,
            compiled: 25_000,
            per_s: Some(52.4),
            told: Some(wait_card::say_left(355.0)),
            stuck: None,
            slide: Some(5),
        }
    }

    /// And with nothing left to do.
    fn all_done() -> wait_card::Facts {
        let groups = under_way().groups.map(|g| wait_card::Part { made: g.made + g.left, left: 0, now: 0 });
        wait_card::Facts {
            title: "overlay.wait.ready",
            made: 60_619,
            groups,
            translating: 0,
            queued: 0,
            told: None,
            ..under_way()
        }
    }

    fn states(card: &wait_card::Card) -> Vec<wait_card::State> {
        card.steps.iter().map(|s| s.state).collect()
    }

    #[test]
    fn the_wait_card_has_three_steps_and_the_slow_kinds() {
        use wait_card::State::{Done, Under, Waits};
        let language = hle_core::i18n::language();
        let of = |done, of| format!("{} / {}", wait_card::grouped(done, language), wait_card::grouped(of, language));
        let card = wait_card::card(&under_way(), WaitDetail::Normal);
        let names: Vec<&str> = card.steps.iter().map(|s| s.name).collect();
        let keys = ["step.shaders", "step.pipelines", "big", "mesh", "step.saved"].map(|k| format!("overlay.wait.{k}"));
        assert_eq!(names, keys.iter().map(|k| hle_core::i18n::text(k)).collect::<Vec<_>>());
        // The shaders' total and the disk's are not known: no share, and no total written.
        assert_eq!(states(&card), [Under(None), Under(Some(414)), Under(Some(47)), Under(Some(50)), Under(None)]);
        assert_eq!(card.steps[0].count, wait_card::grouped(9_412, language));
        assert_eq!(card.steps[1].count, of(25_120, 60_619));
        assert_eq!(card.steps[2].count, of(37, 783));
        assert_eq!(card.steps[2].now, hle_core::i18n::format("overlay.wait.big_now", &[&"14"]));
        assert_eq!(card.steps[1].now, hle_core::i18n::format("overlay.wait.big_now", &[&"24"]));
        // Every kind with the full amount, none with the least; a batch with no slow kind has no
        // line for one.
        assert_eq!(wait_card::card(&under_way(), WaitDetail::Full).steps.len(), 7);
        assert!(wait_card::card(&under_way(), WaitDetail::Minimal).steps.is_empty());
        let few = wait_card::Facts { groups: [wait_card::Part::default(); GROUPS], ..under_way() };
        assert_eq!(wait_card::card(&few, WaitDetail::Normal).steps.len(), 3);
        // While the list of earlier runs is read the total grows: it is not written.
        let reading = wait_card::Facts { listed: false, ..under_way() };
        let card = wait_card::card(&reading, WaitDetail::Normal);
        assert_eq!((card.steps[1].state, card.tenths), (Under(None), 0));
        assert_eq!(card.steps[1].count, wait_card::grouped(25_120, language));
        assert_eq!(wait_card::card(&reading, WaitDetail::Minimal).percent, None);
        // Nothing begun.
        let none = wait_card::Facts {
            made: 0,
            of: 0,
            groups: [wait_card::Part::default(); GROUPS],
            translated: 0,
            translating: 0,
            queued: 0,
            kept: 0,
            compiled: 0,
            ..under_way()
        };
        assert_eq!(states(&wait_card::card(&none, WaitDetail::Normal)), [Waits; 3]);
        assert_eq!(states(&wait_card::card(&all_done(), WaitDetail::Normal)), [Done; 5]);
        // Only compute programs of 24 KiB or more are large ones.
        assert_eq!(BIG_PROGRAM, 24 * 1024);
    }

    #[test]
    fn the_wait_card_is_whole_only_when_nothing_is_left() {
        use wait_card::State::{Done, Refused, Under};
        // One pipeline of a hundred thousand left: 99 %, nine parts of ten, no check mark.
        assert_eq!(wait_card::percent(99_999, 100_000, false), 99);
        assert_eq!(wait_card::tenths(99_999, 100_000, false), 9);
        assert_eq!((wait_card::percent(5, 5, true), wait_card::tenths(5, 5, true)), (100, 10));
        assert_eq!((wait_card::percent(0, 0, false), wait_card::tenths(0, 0, false)), (0, 0));
        let last = wait_card::Facts { made: 60_618, ..all_done() };
        let card = wait_card::card(&last, WaitDetail::Normal);
        assert!(!states(&card)[..2].contains(&Done));
        assert_eq!(card.tenths, 9);
        // All made, some still to be written: the first two steps are done, the whole is not.
        let writing = wait_card::Facts { queued: 12, ..all_done() };
        let card = wait_card::card(&writing, WaitDetail::Normal);
        assert_eq!((card.steps[1].state, card.steps[4].state, card.tenths), (Done, Under(None), 9));
        assert_eq!(wait_card::card(&writing, WaitDetail::Minimal).percent, Some(99));
        // The disk refused one: never saved, and never the whole.
        let refused = wait_card::Facts { refused: 1, ..all_done() };
        let card = wait_card::card(&refused, WaitDetail::Normal);
        assert_eq!((card.steps[4].state, card.tenths), (Refused, 9));
        let card = wait_card::card(&all_done(), WaitDetail::Normal);
        assert_eq!((card.tenths, card.told.as_str()), (10, ""));
        assert_eq!(wait_card::card(&all_done(), WaitDetail::Minimal).percent, Some(100));
    }

    #[test]
    fn a_wait_that_stands_still_says_so_and_tells_no_time() {
        let s = Duration::from_secs;
        // The longest program has taken 183 s: not yet.
        assert_eq!(wait_card::stuck(s(190)), None);
        assert_eq!(wait_card::stuck(s(200)), Some(3));
        assert_eq!(wait_card::stuck(s(600)), Some(10));
        let still = wait_card::Facts { stuck: Some(4), ..under_way() };
        for detail in [WaitDetail::Minimal, WaitDetail::Normal, WaitDetail::Full] {
            let card = wait_card::card(&still, detail);
            assert!(card.stuck);
            assert_eq!(card.told, hle_core::i18n::format("overlay.wait.stuck", &[&4]));
        }
    }

    #[test]
    fn the_time_left_stands_for_three_seconds() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut state = None;
        let mut at = |after: u64, new: Option<&str>| wait_card::held(&mut state, new.map(str::to_owned), t0 + ms(after));
        assert_eq!(at(0, Some("6")).as_deref(), Some("6"));
        assert_eq!(at(250, Some("7")).as_deref(), Some("6"));
        assert_eq!(at(2900, Some("5")).as_deref(), Some("6"));
        assert_eq!(at(3000, Some("5")).as_deref(), Some("5"));
        assert_eq!(at(3250, Some("4")).as_deref(), Some("5"));
        // None left to tell: none, at once; and the next one at once.
        assert_eq!(at(3500, None), None);
        assert_eq!(at(3750, Some("9")).as_deref(), Some("9"));
        // At the hold, less than a minute is said so and not counted.
        assert_eq!(wait_card::say_left(59.0), hle_core::i18n::text("overlay.wait.under_minute"));
        assert_eq!(wait_card::say_left(355.0), hle_core::i18n::format("overlay.wait.left", &[&"~6 min"]));
        assert_eq!(wait_card::say_seconds_left(18.0), hle_core::i18n::format("overlay.wait.left", &[&"~18 s"]));
    }

    #[test]
    fn at_the_hold_the_title_says_what_is_waited_for() {
        let doing = "overlay.wait.compiling";
        assert_eq!(wait_card::title(doing, true, false, 0, 0), "overlay.wait.reading");
        assert_eq!(wait_card::title(doing, true, false, 5, 90), doing);
        assert_eq!(wait_card::title(doing, true, true, 90, 90), "overlay.wait.ready");
        assert_eq!(wait_card::title(doing, true, true, 0, 0), doing);
        assert_eq!(wait_card::title(doing, false, true, 90, 90), doing);
    }

    #[test]
    fn a_bar_with_no_total_moves_and_the_others_do_not() {
        assert_eq!([0, 249, 250, 3_999, 4_000].map(wait_card::slide), [0, 0, 1, 15, 0]);
        // Nothing with no total: the same card whatever the clock.
        let at = |slide| wait_card::card(&wait_card::Facts { slide: Some(slide), ..under_way() }, WaitDetail::Minimal);
        assert_eq!(at(1), at(2));
        let at = |slide| wait_card::card(&wait_card::Facts { slide: Some(slide), ..under_way() }, WaitDetail::Normal);
        assert_ne!(at(1), at(2));
    }

    #[test]
    fn a_rebuild_all_made_ends_at_the_whole() {
        use wait_card::State::{Done, Under};
        for detail in [WaitDetail::Minimal, WaitDetail::Normal, WaitDetail::Full] {
            let mut card = wait_card::card(&under_way(), detail);
            card.finish();
            assert_eq!((card.title, card.told.as_str()), (hle_core::i18n::text("overlay.wait.ready"), ""));
            assert_eq!((card.tenths, card.percent), (10, Some(100)));
            if detail != WaitDetail::Minimal {
                let (disk, made) = card.steps.split_last().unwrap();
                assert!(made.iter().all(|s| s.state == Done && s.now.is_empty()), "{made:?}");
                assert_eq!(made[1].count, "60,619 / 60,619");
                assert!(matches!(disk.state, Under(_)));
            }
        }
        // Loaded and not compiled: its bar is the disk's colour, and it ends all the same.
        let mut card = wait_card::card(&wait_card::Facts { title: "overlay.wait.loading", ..under_way() }, WaitDetail::Normal);
        card.finish();
        assert_eq!(card.steps[1].state, Done);
    }

    /// What is still to be written, 12,250 of 41,750 left.
    fn writing(closing: bool) -> wait_card::SavingFacts {
        wait_card::SavingFacts {
            closing,
            end_now: false,
            from: 41_750,
            left: 12_250,
            refused: 0,
            all_made: true,
            per_s: Some(700.0),
            told: Some(wait_card::say_seconds_left(18.0)),
        }
    }

    #[test]
    fn the_saving_card_is_the_same_three_steps() {
        use wait_card::State::{Done, Refused, Under, Waits};
        let text = hle_core::i18n::text;
        let normal = |f: wait_card::SavingFacts| wait_card::saving_card(&f, WaitDetail::Normal);
        let card = normal(writing(false));
        assert_eq!(states(&card), [Done, Done, Under(Some(706))]);
        assert_eq!((card.title, card.tenths), (text("overlay.wait.saving"), 7));
        assert_eq!(card.notes, [(text("overlay.wait.saving_note").to_owned(), false)]);
        // All written: all three done, and nothing more to say.
        let card = normal(wait_card::SavingFacts { left: 0, told: None, ..writing(false) });
        assert_eq!((states(&card), card.tenths), (vec![Done; 3], 10));
        assert_eq!((card.title, card.told.as_str(), card.notes.len()), (text("overlay.wait.saved"), "", 0));
        // One the disk refused is not a written one, and is said.
        let card = normal(wait_card::SavingFacts { left: 0, refused: 1, ..writing(true) });
        assert_eq!((states(&card)[2], card.tenths), (Refused, 9));
        assert!(card.notes[0].1);
        // The run ends with some never made: no mark for those steps.
        let card = normal(wait_card::SavingFacts { all_made: false, ..writing(true) });
        assert_eq!(states(&card)[..2], [Waits, Waits]);
        // Asked to end once more: how to do it at once, whatever the amount.
        for detail in [WaitDetail::Minimal, WaitDetail::Normal, WaitDetail::Full] {
            let card = wait_card::saving_card(&wait_card::SavingFacts { end_now: true, ..writing(true) }, detail);
            assert_eq!(card.notes.last(), Some(&(text("overlay.wait.closing_now").to_owned(), true)));
        }
        // The seconds left are no more than the run still has.
        assert_eq!(wait_card::saving_left_s(None, 700, Some(100.0)), Some(7.0));
        assert_eq!(wait_card::saving_left_s(Some(Duration::from_secs(5)), 700, Some(100.0)), Some(5.0));
        assert_eq!(wait_card::saving_left_s(None, 700, None), None);
    }

    #[test]
    fn the_wait_card_is_small_and_keeps_its_width() {
        let size = |f: &wait_card::Facts, detail, output| {
            let c = wait_card::paint(&wait_card::card(f, detail), output);
            (c.w, c.h)
        };
        const SCREEN: (u32, u32) = (2560, 1440);
        let (w, h) = size(&under_way(), WaitDetail::Normal, SCREEN);
        assert!(w <= 460 && h <= 190, "{w}x{h}");
        let least = size(&under_way(), WaitDetail::Minimal, SCREEN);
        let most = size(&under_way(), WaitDetail::Full, SCREEN);
        assert!(least.0 < w && least.1 < h && most.1 > h, "{least:?} {w}x{h} {most:?}");
        // Other figures, the same card.
        let later = wait_card::Facts { made: 60_111, translated: 11_111, queued: 9, translating: 0, ..under_way() };
        assert_eq!(size(&later, WaitDetail::Normal, SCREEN), (w, h));
        // It fits a small picture.
        let small = size(&under_way(), WaitDetail::Full, (640, 480));
        assert!(small.0 <= 640 && small.1 <= 480, "{small:?}");
    }

    /// The card over a plain picture of two halves, as a picture file. (The part of the output
    /// around it: the rest is plain.)
    fn write_over(file: &std::path::Path, card: wait_card::Card, (w, h): (u32, u32), halves: [hle_core::palette::Rgb; 2]) {
        let (cw, ch, shown) = wait_card::painter(card)(w, h).expect("painted");
        let (pw, ph) = (cw + 80, ch + 80);
        let mut px: Vec<_> = (0..pw * ph).map(|i| halves[usize::from(i % pw >= pw / 2)]).collect();
        for y in 0..ch {
            for x in 0..cw {
                let [r, g, b, a] = shown[(y * cw + x) as usize];
                let under = &mut px[((y + 40) * pw + x + 40) as usize];
                *under = hle_core::palette::laid_on([r, g, b], f64::from(a) / 255.0, *under);
            }
        }
        let mut out = format!("P6 {pw} {ph} 255\n").into_bytes();
        out.extend(px.iter().flatten());
        std::fs::write(file, out).expect("written");
    }

    /// The card from the first look to the last entry written, one file a step, in the folder
    /// `film` of the one `HLE_PANEL_PICTURES` says, if there is one: the README's moving picture.
    #[test]
    fn wait_card_film() {
        let Some(dir) = std::env::var_os("HLE_PANEL_PICTURES").map(|d| std::path::Path::new(&d).join("film")) else {
            return;
        };
        if !dir.is_dir() {
            return;
        }
        const MAKING: u64 = 54;
        const WRITING: u64 = 12;
        let whole = all_done();
        let mut cards = Vec::new();
        for n in 0..=MAKING {
            // The small ones go first by the count, the large ones to the end.
            let part = |of: u64, ahead: u64| (of * (n * 100 + ahead * n.min(MAKING - n)) / (MAKING * 100)).min(of);
            let groups = [0, 1, 2, 3].map(|g| {
                let of = whole.groups[g].made;
                let made = part(of, [0, 20, 60, 30][g]);
                wait_card::Part { made, left: of - made, now: if made == of { 0 } else { [9, 4, 2, 9][g] } }
            });
            let made = groups.iter().map(|g| g.made).sum();
            cards.push(wait_card::Facts {
                made,
                of: groups.iter().map(|g| g.made + g.left).sum(),
                groups,
                translated: part(9_412, 80),
                translating: if n * 2 < MAKING { 7 } else { 0 },
                queued: 3_100,
                told: (n < MAKING).then(|| wait_card::say_left(860.0 * (MAKING - n) as f64 / MAKING as f64)),
                slide: Some((n % 16) as u8),
                ..if n == MAKING { all_done() } else { under_way() }
            });
        }
        let mut cards: Vec<_> = cards.iter().map(|f| wait_card::card(f, WaitDetail::Normal)).collect();
        cards.extend((0..=WRITING).map(|n| {
            let left = 41_750 * (WRITING - n) / WRITING;
            let told = (left > 0).then(|| wait_card::say_seconds_left(left as f64 / 700.0));
            wait_card::saving_card(&wait_card::SavingFacts { left, told, ..writing(false) }, WaitDetail::Normal)
        }));
        for (n, card) in cards.into_iter().enumerate() {
            write_over(&dir.join(format!("{n:03}.ppm")), card, (3840, 2160), [hle_core::palette::GROUND; 2]);
        }
    }

    /// The card at every amount and in every state over a plain picture, half dark and half bright,
    /// written where `HLE_PANEL_PICTURES` says (nothing is written without it).
    #[test]
    fn wait_card_pictures() {
        use hle_core::palette;
        let Some(dir) = std::env::var_os("HLE_PANEL_PICTURES") else {
            return;
        };
        let start = || wait_card::Facts {
            title: "overlay.wait.reading",
            listed: false,
            made: 0,
            of: 3_200,
            groups: [wait_card::Part { made: 0, left: 783, now: 24 }, wait_card::Part::default(), wait_card::Part::default(), wait_card::Part::default()],
            translated: 0,
            translating: 24,
            queued: 0,
            kept: 0,
            compiled: 0,
            per_s: None,
            told: None,
            ..under_way()
        };
        let large = || wait_card::Facts {
            made: 37,
            of: 783,
            groups: [wait_card::Part { made: 37, left: 746, now: 24 }, wait_card::Part::default(), wait_card::Part::default(), wait_card::Part::default()],
            translating: 0,
            queued: 0,
            stuck: Some(4),
            ..under_way()
        };
        for (amount, detail) in [("1-minimal", WaitDetail::Minimal), ("2-normal", WaitDetail::Normal), ("3-full", WaitDetail::Full)] {
            let cards = [
                ("1-start", wait_card::card(&start(), detail)),
                ("2-half", wait_card::card(&under_way(), detail)),
                ("3-large", wait_card::card(&large(), detail)),
                ("4-ready", wait_card::card(&wait_card::Facts { queued: 41_750, ..all_done() }, detail)),
                ("5-saving", wait_card::saving_card(&writing(false), detail)),
                ("6-saved", wait_card::saving_card(&wait_card::SavingFacts { left: 0, ..writing(false) }, detail)),
                ("7-closing", wait_card::saving_card(&wait_card::SavingFacts { end_now: true, ..writing(true) }, detail)),
                ("8-applying", wait_card::applying(5)),
            ];
            for (name, card) in cards {
                for (w, h) in [(1920u32, 1080u32), (2560, 1440), (3840, 2160)] {
                    let file = std::path::Path::new(&dir).join(format!("wait-{amount}-{name}-{w}x{h}.ppm"));
                    write_over(&file, card.clone(), (w, h), [palette::SOFT, palette::RAISED]);
                }
            }
        }
    }

    #[test]
    fn pipelines_are_grouped_by_what_their_making_costs() {
        let with = |shaders: Vec<Arc<Shader>>| Pending::new(shaders, None);
        let compute = |bytes: usize| {
            Arc::new(Shader {
                stage: "compute",
                hash: "c".to_owned(),
                container: vec![0u8; bytes].into(),
                translated: OnceLock::new(),
                quad: OnceLock::new(),
                lists: OnceLock::new(),
            })
        };
        assert_eq!(with(vec![compute(24 * 1024)]).group(), Group::Large);
        assert_eq!(with(vec![compute(24 * 1024 - 1)]).group(), Group::Compute);
        assert_eq!(with(vec![shader("mesh", "m"), shader("pixel", "p")]).group(), Group::Mesh);
        assert_eq!(with(vec![shader("amplification", "a"), shader("mesh", "m"), shader("pixel", "p")]).group(), Group::Mesh);
        assert_eq!(with(vec![shader("vertex", "v"), shader("pixel", "p")]).group(), Group::Graphics);
        // A compute pipeline is reckoned in its program's bytes, a graphics one as one.
        assert_eq!(with(vec![compute(30_000)]).units(), 30_000);
        assert_eq!(with(vec![shader("mesh", "m"), shader("pixel", "p")]).units(), 1);
    }

    #[test]
    fn the_time_left_is_told_from_each_groups_work() {
        let prior = wait_card::PRIOR_S;
        let at_start = |g: usize, units_left: f64| wait_card::Work { units_left, prior_s: prior[g], ..Default::default() };
        // The cold start of 2026-12-17 at its first look: 24 minutes on 24 workers (it took 23.9),
        // not the hours, then seconds, the count alone told.
        let cold = [at_start(0, 47_330_872.0), at_start(1, 40_210.0), at_start(2, 12_301_896.0), at_start(3, 56_330.0)];
        let left = wait_card::seconds_left(&cold, 24.0).unwrap();
        assert!((22.0 * 60.0..26.0 * 60.0).contains(&left), "{left}");
        // A start that loads what it kept: once some are made at a thousandth of the cost, the
        // groups none of which is made yet are reckoned at a thousandth too.
        let mut warm = cold;
        warm[0] = wait_card::Work {
            made: 100,
            busy_s: prior[0] * 6_000_000.0 / 1000.0,
            units_done: 6_000_000.0,
            units_left: 41_330_872.0,
            prior_s: prior[0],
        };
        let left = wait_card::seconds_left(&warm, 24.0).unwrap();
        assert!(left < 3.0, "{left}");
        // A group made at its own pace is told from it: the mesh pipelines twice as slow as the
        // last time say twice their part.
        let mut slower = cold;
        slower[0].units_left = 0.0;
        slower[2].units_left = 0.0;
        slower[3].units_left = 0.0;
        slower[1] = wait_card::Work { made: 1000, busy_s: 2.0 * prior[1] * 1000.0, units_done: 1000.0, ..slower[1] };
        let left = wait_card::seconds_left(&slower, 24.0).unwrap();
        assert!((left - 2.0 * prior[1] * 40_210.0 / 24.0).abs() < 1.0, "{left}");
        // Too few made to say: the prior. Nothing left: none.
        let mut few = cold;
        few[0] = wait_card::Work { made: 3, busy_s: 500.0, units_done: 180_000.0, ..few[0] };
        assert!((wait_card::seconds_left(&few, 24.0).unwrap() - wait_card::seconds_left(&cold, 24.0).unwrap()).abs() < 1.0);
        let none = [wait_card::Work::default(); 4];
        assert_eq!(wait_card::seconds_left(&none, 24.0), None);
        // Shown from the batch's fifth second, damped, none once all are made.
        let s = Duration::from_secs;
        assert_eq!(wait_card::eta_told(None, s(4), false, 600.0, wait_card::ETA_AFTER), None);
        assert_eq!(wait_card::eta_told(None, s(5), false, 600.0, wait_card::ETA_AFTER), Some((600.0, s(5))));
        assert_eq!(wait_card::eta_told(Some((600.0, s(5))), s(65), false, 300.0, wait_card::ETA_AFTER), Some((460.0, s(65))));
        assert_eq!(wait_card::eta_told(Some((600.0, s(5))), s(65), true, 300.0, wait_card::ETA_AFTER), None);
    }

    #[test]
    fn the_wait_card_titles_are_two_words_short() {
        // The user (2026-12-09): a short, essential title, no dividers. Read from the catalogs
        // themselves, whatever language the machine running the tests is in.
        let catalogs = [
            ("en", include_str!("../../../../locales/en.json")),
            ("it", include_str!("../../../../locales/it.json")),
            ("de", include_str!("../../../../locales/de.json")),
            ("es", include_str!("../../../../locales/es.json")),
            ("fr", include_str!("../../../../locales/fr.json")),
            ("pl", include_str!("../../../../locales/pl.json")),
            ("pt-BR", include_str!("../../../../locales/pt-BR.json")),
            ("ru", include_str!("../../../../locales/ru.json")),
            ("tr", include_str!("../../../../locales/tr.json")),
            ("zh-CN", include_str!("../../../../locales/zh-CN.json")),
            ("zh-TW", include_str!("../../../../locales/zh-TW.json")),
        ];
        let words = |json: &'static str, key: &str| -> &'static str {
            let at = json.find(&format!("\"{key}\": \"")).unwrap_or_else(|| panic!("{key} missing")) + key.len() + 5;
            &json[at..at + json[at..].find('"').unwrap()]
        };
        // Pipelines or shaders, as what the workers do (the user, 2026-12-17).
        assert_eq!(words(catalogs[0].1, "overlay.wait.compiling"), "Compiling pipelines");
        assert_eq!(words(catalogs[0].1, "overlay.wait.loading"), "Loading pipelines");
        assert_eq!(words(catalogs[0].1, "overlay.wait.rebuilding"), "Rebuilding pipelines");
        assert_eq!(words(catalogs[0].1, "overlay.wait.translating"), "Translating shaders");
        assert_eq!(words(catalogs[0].1, "overlay.wait.applying"), "Applying settings");
        for (language, json) in catalogs {
            // The lines under the saving card's bar: a sentence, no wider than the card.
            for key in ["overlay.wait.saving_note", "overlay.wait.closing_note", "overlay.wait.closing_now"] {
                let words = words(json, key);
                assert!(hle_core::i18n::display_width(words) <= 54, "{language}: {key} = {words}");
            }
            for key in [
                "overlay.wait.compiling",
                "overlay.wait.loading",
                "overlay.wait.rebuilding",
                "overlay.wait.translating",
                "overlay.wait.applying",
                "overlay.wait.saving",
                "overlay.wait.closing",
                "overlay.wait.saved",
                "overlay.wait.big",
                "overlay.wait.mesh",
            ] {
                let words = words(json, key);
                assert!(!words.contains('·') && !words.contains(','), "{language}: {key} = {words}");
                assert!(hle_core::i18n::display_width(words) <= 26, "{language}: {key} = {words}");
            }
            for gone in ["overlay.wait.first_start", "overlay.wait.mixed"] {
                assert!(!json.contains(gone), "{language} still has {gone}");
            }
        }
    }

    #[test]
    fn what_is_still_to_be_written_is_said_until_it_is_on_the_disk() {
        let ms = Duration::from_millis;
        // A normal start queues none, a rebuild in play a few hundred: nothing is said.
        let saving_says = |shown, queued, saved_for| super::saving_says(shown, queued, saved_for, SAVING_FROM);
        assert_eq!(saving_says(false, 0, None), SavingSays::Nothing);
        assert_eq!(saving_says(false, SAVING_FROM - 1, None), SavingSays::Nothing);
        // A first start leaves tens of thousands (41,750 on 2026-12-30): said down to the last one.
        assert_eq!(saving_says(false, 41_750, None), SavingSays::Left);
        assert_eq!(saving_says(true, 1, None), SavingSays::Left);
        // Then that all is saved, for three seconds, whatever few come meanwhile.
        assert_eq!(saving_says(true, 0, None), SavingSays::Saved);
        assert_eq!(saving_says(true, 0, Some(ms(2900))), SavingSays::Saved);
        assert_eq!(saving_says(true, 5, Some(ms(100))), SavingSays::Saved);
        assert_eq!(saving_says(true, 0, Some(SAVED_KEPT)), SavingSays::Nothing);
        assert_eq!(saving_says(true, 5, Some(SAVED_KEPT)), SavingSays::Nothing);
        // Many more: counted again.
        assert_eq!(saving_says(true, SAVING_FROM, Some(ms(100))), SavingSays::Left);
        // Where the run ends the picture stands still: said sooner.
        assert_eq!(super::saving_says(false, CLOSING_FROM, None, CLOSING_FROM), SavingSays::Left);
        assert_eq!(super::saving_says(false, CLOSING_FROM - 1, None, CLOSING_FROM), SavingSays::Nothing);
    }

    #[test]
    fn another_card_over_the_saving_one_does_not_start_its_count_again() {
        let now = Instant::now();
        let mut saving =
            Some(Saving { from: 40_000, failed: 0, pace: VecDeque::new(), saved: None, told: None, card: None });
        covered(&mut saving);
        assert_eq!(saving.as_ref().map(|s| (s.from, s.card.is_none())), Some((40_000, true)));
        // Under the thousand meanwhile: still said, down to the last one.
        assert_eq!(super::saving_says(saving.is_some(), 500, None, SAVING_FROM), SavingSays::Left);
        // The disk refused one: the card goes, and never says that all is saved.
        saving_look(&mut saving, 0, 1, None, now);
        assert!(saving.is_none());
    }

    #[test]
    fn the_saving_card_counts_what_is_written_and_says_what_to_do() {
        let text = |panel: &crate::overlay::Panel, row: usize, span: usize| panel.rows[row].spans[span].text.clone();
        // 41,750 to write, 12,250 left at 700 a second.
        let card = wait_card::saving_panel(None, 41_750, 12_250, Some(700.0), false);
        assert_eq!(card.rows.len(), 3);
        assert_eq!(text(&card, 0, 0), hle_core::i18n::text("overlay.wait.saving"));
        let (written, of) = (wait_card::grouped(29_500, hle_core::i18n::language()), wait_card::grouped(41_750, hle_core::i18n::language()));
        assert_eq!(text(&card, 0, 1), format!("{written} / {of}   700/s   ~18 s"));
        assert_eq!(text(&card, 2, 0), hle_core::i18n::text("overlay.wait.saving_note"));
        // The first seconds have no pace: no time left made up.
        let first = wait_card::saving_panel(None, 41_750, 41_750, None, false);
        assert!(text(&first, 0, 1).ends_with(hle_core::i18n::text("overlay.wait.estimating")));
        // At the close it says that the game closes by itself, to the end.
        let two = Some(Duration::from_secs(120));
        let closing = wait_card::saving_panel(two, 41_750, 12_250, Some(700.0), false);
        assert_eq!(closing.rows.len(), 3);
        assert_eq!(text(&closing, 0, 0), hle_core::i18n::text("overlay.wait.closing"));
        assert_eq!(text(&closing, 2, 0), hle_core::i18n::text("overlay.wait.closing_note"));
        assert_eq!(text(&wait_card::saving_panel(two, 41_750, 0, None, false), 0, 0), hle_core::i18n::text("overlay.wait.closing"));
        // Asked to close once more: a line on how to do it at once, under what it said before.
        let again = wait_card::saving_panel(two, 41_750, 12_250, Some(700.0), true);
        assert_eq!(again.rows[..3], closing.rows[..]);
        assert_eq!((again.rows.len(), text(&again, 3, 0)), (4, hle_core::i18n::text("overlay.wait.closing_now").to_owned()));
        assert_eq!(wait_card::saving_panel(None, 41_750, 12_250, Some(700.0), true), card);
        // It stands in the middle: the count grows and shrinks, the card keeps its width.
        for (from, left, per_s) in [(100_145, 100_145, None), (100_145, 54_915, Some(1_234.0)), (41_750, 9, Some(88.0))] {
            assert_eq!(wait_card::saving_panel(two, from, left, per_s, true).columns, closing.columns, "{left} of {from}");
        }
        // A slow disk, seven minutes of work: the game closes in two, and no more is said.
        assert!(text(&wait_card::saving_panel(two, 41_750, 41_750, Some(100.0), false), 0, 1).ends_with("~2 min"));
        // All written: said alone.
        let saved = wait_card::saving_panel(None, 41_750, 0, Some(700.0), false);
        assert_eq!((saved.rows.len(), text(&saved, 0, 0)), (2, hle_core::i18n::text("overlay.wait.saved").to_owned()));
        assert_eq!(text(&saved, 0, 1), format!("{of} / {of}"));
    }

    #[test]
    fn applying_settings_shows_only_for_a_reset_asked_while_the_title_stands_still() {
        assert!(applying_shown(true, true, true));
        // HLE_REBUILD_BAR=0 turns it off too.
        assert!(!applying_shown(false, true, true));
        // The title goes on: nothing to show.
        assert!(!applying_shown(true, false, true));
        // A standstill with no change of the menu (a load, a hitch): not ours to name.
        assert!(!applying_shown(true, true, false));
        assert!(APPLYING_WINDOW >= Duration::from_millis(4180), "run 7's longest pause");
        let panel = applying_panel();
        assert_eq!(panel.rows.len(), 1);
        // Ours: the words over a bar whose piece moves; no count, no share.
        let card = wait_card::applying(wait_card::slide(500));
        assert_eq!(card.title, hle_core::i18n::text("overlay.wait.applying"));
        assert_eq!((card.whole, card.percent, card.steps.len()), (wait_card::State::Under(None), None, 0));
        assert_ne!(card, wait_card::applying(wait_card::slide(750)));
    }

    #[test]
    fn a_rebuild_in_play_says_so_and_counts_sooner() {
        let s = Duration::from_secs;
        // In play the title is "Rebuilding pipelines", whatever the batch holds; at the hold as before.
        let title = |hold: bool| wait_card::title(wait_card::doing(!hold, 0, 26, 0, 0), hold, true, 26, 335);
        assert_eq!(title(false), "overlay.wait.rebuilding");
        assert_eq!(title(true), "overlay.wait.compiling");
        let play = wait_card::Facts { hold: false, title: title(false), made: 26, of: 335, slide: None, ..under_way() };
        let card = wait_card::card(&play, WaitDetail::Normal);
        assert_eq!(card.title, hle_core::i18n::text("overlay.wait.rebuilding"));
        assert_eq!(card.steps[1].count, "26 / 335");
        // What the hold alone says is not said, and nothing moves while the player plays.
        assert!(card.notes.is_empty());
        assert_eq!(card, wait_card::card(&play, WaitDetail::Normal));
        // The pace from the first second in play, from the second at the hold.
        let t0 = Instant::now();
        assert_eq!(pace_after(Some((t0, 0)), t0 + s(1), 150, PLAY_PACE_AFTER), Some(150.0));
        assert_eq!(pace_after(Some((t0, 0)), t0 + s(1), 150, PACE_AFTER), None);
        assert_eq!(pace_after(Some((t0, 0)), t0 + Duration::from_millis(500), 75, PLAY_PACE_AFTER), None);
        // The time left from the first second in play.
        assert_eq!(wait_card::eta_after(None, s(1), 100, 300, Some(100.0), PLAY_PACE_AFTER), Some((2.0, s(1))));
        assert_eq!(wait_card::eta_after(None, s(1), 100, 300, Some(100.0), wait_card::ETA_AFTER), None);
        // The format is the same essential line: spaces only, x / y, N/s, the time left.
        assert_eq!(wait_card::count(204, 222, Some(150.0), Some(1.0), "en"), "204 / 222   150/s   ~1 s");
    }

    #[test]
    fn a_rebuild_in_play_panel_comes_and_goes() {
        let s = Duration::from_secs;
        // All made while the title still shows no picture: the panel stays, up to three seconds.
        assert!(keep_done_panel(true, true, true, Duration::ZERO));
        assert!(keep_done_panel(true, true, true, Duration::from_millis(2900)));
        assert!(!keep_done_panel(true, true, true, s(3)));
        // The title shows a picture again: it goes at once.
        assert!(!keep_done_panel(true, true, false, Duration::ZERO));
        // Never shown, or the bar off (HLE_REBUILD_BAR=0): nothing stays.
        assert!(!keep_done_panel(false, true, true, Duration::ZERO));
        assert!(!keep_done_panel(true, false, true, Duration::ZERO));
        // A handful made in play while the title goes on is not shown; one the title stands
        // still for is, whatever their number (the user, 2026-12-09: whenever the game freezes
        // for them); once shown, until all are made; never at the hold or with the bar off.
        const { assert!(SHOWN_FROM > 1 && SHOWN_FROM <= 27, "run 5's smallest rebuild was 27") };
        assert!(!in_play_shown(true, false, 3, false));
        assert!(in_play_shown(true, false, 1, true));
        assert!(in_play_shown(true, false, SHOWN_FROM, false));
        assert!(in_play_shown(true, true, 1, false));
        assert!(!in_play_shown(false, true, 500, true));
        assert!(PLAY_LOOK < Duration::from_millis(250));
    }

    #[test]
    fn every_worker_while_the_title_stands_still_for_pipelines() {
        assert!(unless_off(None));
        assert!(!unless_off(Some("0")));
        assert!(!unless_off(Some(" off ")));
        assert!(unless_off(Some("1")));
        // As many as at the hold (24 on this PC), the 2 of play among them; none past it.
        assert_eq!(still_workers_wanted(24, 2), 22);
        assert_eq!(still_workers_wanted(24, 24), 0);
        assert_eq!(still_workers_wanted(24, 30), 0);
        assert_eq!(still_workers_wanted(8, u64::MAX), 0);
        // Those that leave give their slots to the next ones: however many stand-stills there are, the
        // guard has a slot for each worker. One the compiler crashed under keeps its own.
        let (mut free, next) = (BTreeSet::new(), AtomicUsize::new(24));
        free.extend(2..24);
        for _ in 0..1000 {
            let started: Vec<usize> = (0..22).map(|_| take_slot(&mut free, &next)).collect();
            assert!(started.iter().all(|&s| s < MAX_SLOTS) && free.is_empty());
            free.extend(started);
        }
        assert_eq!(next.load(Ordering::Relaxed), 24);
        assert_eq!(free.pop_first(), Some(2));
        assert_eq!((0..22).map(|_| take_slot(&mut free, &next)).max(), Some(24));
    }

    #[test]
    fn the_wait_card_pace_is_recent_and_none_at_first() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let mut pace = VecDeque::new();
        // Under two seconds in: no pace, not a made-up one.
        pace.push_back((t0, 0));
        pace.push_back((t0 + Duration::from_millis(1500), 30));
        assert_eq!(shown_pace(&pace, t0 + Duration::from_millis(1500), 30), None);
        // Two seconds in: what was made since the start of the window, a second.
        pace.push_back((t0 + s(2), 100));
        assert_eq!(shown_pace(&pace, t0 + s(2), 100), Some(50.0));
        // Slow at first, fast lately: the last few seconds say it, not the average from the start.
        for i in 3..=20u64 {
            let made = if i <= 10 { 100 + (i - 2) } else { 108 + (i - 10) * 200 };
            pace.push_back((t0 + s(i), made));
        }
        let shown = shown_pace(&pace, t0 + s(20), 2108).unwrap();
        assert!((shown - 200.0).abs() < 0.01, "{shown}");
        let average = pace_of(pace.front().copied(), t0 + s(20), 2108).unwrap();
        assert!(average < 110.0, "{average}");
    }

    #[test]
    fn the_wait_card_counts_in_the_language_and_tells_a_damped_time_left() {
        assert_eq!(wait_card::grouped(0, "en"), "0");
        assert_eq!(wait_card::grouped(999, "it"), "999");
        assert_eq!(wait_card::grouped(88883, "en"), "88,883");
        assert_eq!(wait_card::grouped(1234567, "it"), "1.234.567");
        assert_eq!(wait_card::grouped(60619, "pt-BR"), "60.619");
        assert_eq!(wait_card::grouped(60619, "fr"), "60 619");
        // Spaces only between the parts, the pace a second before the time left.
        assert_eq!(wait_card::count(25120, 60619, Some(52.4), Some(355.0), "en"), "25,120 / 60,619   52/s   ~6 min");
        assert_eq!(
            wait_card::count(1425, 89529, Some(1234.6), Some(11940.0), "it"),
            "1.425 / 89.529   1.235/s   ~199 min"
        );
        // A batch's first seconds: no pace shown, the time left still being reckoned.
        assert_eq!(
            wait_card::count(1, 100, None, None, "en"),
            format!("1 / 100   {}", hle_core::i18n::text("overlay.wait.estimating"))
        );
        assert_eq!(wait_card::count(1, 100, Some(f64::NAN), Some(9.0), "en"), "1 / 100   ~9 s");
        // Done: the count only, in numbers (no percentage).
        assert_eq!(wait_card::count(100, 100, Some(40.0), None, "en"), "100 / 100");
        for words in [wait_card::count(25120, 60619, Some(52.0), Some(355.0), "en"), wait_card::count(1, 2, None, None, "en")] {
            assert!(!words.contains('·'), "{words}");
        }
        let s = Duration::from_secs;
        // Nothing before 5 s; then told, even from the batch's average alone.
        assert_eq!(wait_card::eta(None, s(4), 10, 100, Some(1.0)), None);
        assert_eq!(wait_card::eta(None, s(5), 10, 100, None), Some((45.0, s(5))));
        // The slowest first (2026-12-09): 888 of 88,883 in 60 s, 0.1 a second lately. The recent
        // pace alone said ~907 min; the average so far bounds it (~99 min), and it comes down from there.
        let (first, _) = wait_card::eta(None, s(60), 888, 88883, Some(0.1)).unwrap();
        assert!((first / 60.0 - 99.0).abs() < 1.0, "{first}");
        // Faster later: each look moves a third of the way to the new reckoning, run down by the clock.
        let next = wait_card::eta(Some((first, s(60))), s(70), 3000, 88883, Some(400.0)).unwrap();
        let ran_down = first - 10.0;
        let now = (88883.0 - 3000.0) / 400.0;
        assert!((next.0 - (ran_down + (now - ran_down) / 3.0)).abs() < 0.01);
        assert!(next.0 < first);
        // No new reckoning: it runs down with the clock, never below a second; done: none.
        assert_eq!(wait_card::eta(Some((30.0, s(10))), s(20), 0, 100, None), Some((20.0, s(20))));
        assert_eq!(wait_card::eta(Some((3.0, s(10))), s(20), 0, 100, None), Some((1.0, s(20))));
        assert_eq!(wait_card::eta(Some((30.0, s(10))), s(20), 100, 100, Some(5.0)), None);
    }

    use super::*;
    use crate::overlay::WaitDetail;

    #[test]
    fn the_world_load_marks_at_most_its_cap_and_none_when_commit_is_low() {
        assert!(world_load_may_mark(0, false));
        assert!(world_load_may_mark(WORLD_LOAD_MAX - 1, false));
        assert!(!world_load_may_mark(WORLD_LOAD_MAX, false));
        assert!(!world_load_may_mark(0, true));
    }

    #[test]
    fn a_warmed_pipeline_is_queued_again_only_for_the_world_load() {
        assert!(!queue_skips_warmed(false, false));
        assert!(!queue_skips_warmed(false, true));
        assert!(queue_skips_warmed(true, false));
        assert!(!queue_skips_warmed(true, true));
    }

    #[test]
    fn world_load_window_needs_the_detour_and_closes() {
        let ended = 10_000;
        // Open: detour placed, hold over, phases not built, within the window.
        assert!(in_world_load(true, false, false, ended, ended + 5_000));
        // No detour (no hook for this build, or not placed): never opens.
        assert!(!in_world_load(false, false, false, ended, ended + 5_000));
        // Still at the menu's hold, or the hold never ended.
        assert!(!in_world_load(true, true, false, ended, ended + 5_000));
        assert!(!in_world_load(true, false, false, 0, 5_000));
        // The render phases are built: closed.
        assert!(!in_world_load(true, false, true, ended, ended + 5_000));
        // Past the time limit: closed.
        assert!(in_world_load(true, false, false, ended, ended + WORLD_LOAD_WINDOW_MS - 1));
        assert!(!in_world_load(true, false, false, ended, ended + WORLD_LOAD_WINDOW_MS));
    }

    #[test]
    fn keep_world_load_is_off_unless_one() {
        assert!(!parse_keep_world_load(None));
        assert!(parse_keep_world_load(Some("1")));
        assert!(parse_keep_world_load(Some(" 1 ")));
        assert!(!parse_keep_world_load(Some("")));
        assert!(!parse_keep_world_load(Some("junk")));
        assert!(!parse_keep_world_load(Some("0")));
        assert!(!parse_keep_world_load(Some(" 0 ")));
    }

    #[test]
    fn commit_headroom_saturates_at_zero() {
        let commit = SystemCommit { used: 60 << 30, limit: 64 << 30 };
        assert_eq!(commit.headroom(), 4 << 30);
        let over_limit = SystemCommit { used: 65 << 30, ..commit };
        assert_eq!(over_limit.headroom(), 0);
    }

    #[test]
    fn only_disk_warmed_unasked_pipelines_become_eligible_for_recreation() {
        let base = Arc::new(Pending::new(Vec::new(), None));
        let quad = Pending::quad_of(&base);
        for pipeline in [&*base, &quad] {
            pipeline.queue_state.store(MAKING, Ordering::Relaxed);
            assert!(!pipeline.release_if_unasked(true));
            assert!(!pipeline.warmed.load(Ordering::Relaxed));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), MAKING);

            pipeline.asked.store(0, Ordering::Relaxed);
            assert!(!pipeline.release_if_unasked(false));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), MAKING);

            pipeline.asked.store(u64::MAX, Ordering::Relaxed);
            assert!(pipeline.release_if_unasked(false));
            assert!(pipeline.warmed.load(Ordering::Relaxed));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), NOT_QUEUED);
        }
    }

    #[test]
    fn preload_runs_only_when_asked_for() {
        assert!(!preload_asked(None));
        // `set HLE_PRELOAD=0 && hle ...` in cmd keeps the space before `&&`.
        for off in ["0", "0 ", " 0", "", " ", "off", "OFF", "false", "no"] {
            assert!(!preload_asked(Some(off)), "{off:?}");
        }
        for on in ["1", " 1 ", "on", "True", "yes"] {
            assert!(preload_asked(Some(on)), "{on:?}");
        }
    }

    #[test]
    fn flush_limit_reads_a_padded_number() {
        assert_eq!(flush_limit_s(None), PRELOAD_FLUSH_S);
        assert_eq!(flush_limit_s(Some("30")), 30);
        assert_eq!(flush_limit_s(Some("30 ")), 30);
        assert_eq!(flush_limit_s(Some("soon")), PRELOAD_FLUSH_S);
    }

    #[test]
    fn parse_wait_budget_handles_opt_in_values() {
        assert_eq!(parse_wait_budget(None), None);
        assert_eq!(parse_wait_budget(Some("")), None);
        assert_eq!(parse_wait_budget(Some("0")), None);
        assert_eq!(parse_wait_budget(Some(" 0 ")), None);
        assert_eq!(parse_wait_budget(Some("-5")), None);
        assert_eq!(parse_wait_budget(Some("invalid")), None);
        assert_eq!(parse_wait_budget(Some("8")), Some(Duration::from_millis(8)));
        assert_eq!(parse_wait_budget(Some(" 12 ")), Some(Duration::from_millis(12)));
    }

    #[test]
    fn parse_quad_prewarm_is_on_only_for_one() {
        assert!(!parse_quad_prewarm(None));
        assert!(!parse_quad_prewarm(Some("")));
        assert!(!parse_quad_prewarm(Some("0")));
        assert!(!parse_quad_prewarm(Some("true")));
        assert!(!parse_quad_prewarm(Some("11")));
        assert!(parse_quad_prewarm(Some("1")));
        assert!(parse_quad_prewarm(Some(" 1 ")));
    }

    #[test]
    fn default_workers_are_capped_by_memory_and_never_exceed_the_processors_share() {
        // 12 threads: 9 by the processors, 8 with 32 GiB (reported as 31).
        assert_eq!(default_workers_for(12, Some(31)), 9);
        assert_eq!(default_workers_for(12, Some(32)), 9);
        assert_eq!(default_workers_for(24, Some(31)), 12);
        assert_eq!(default_workers_for(12, Some(15)), 4);
        assert_eq!(default_workers_for(12, Some(23)), 6);
        assert_eq!(default_workers_for(12, Some(63)), 9);
        assert_eq!(default_workers_for(12, None), 8);
        // A large PC keeps what it had without the cap.
        assert_eq!(default_workers_for(32, Some(63)), 16);
        assert_eq!(default_workers_for(32, Some(127)), 24);
        assert_eq!(default_workers_for(64, Some(255)), 24);
        // Never fewer than 2, and memory never raises the count.
        assert_eq!(default_workers_for(1, Some(7)), 2);
        assert_eq!(default_workers_for(4, Some(127)), 3);
    }

    fn pending(stage: &'static str, name: &str) -> Arc<Pending> {
        let shader = Arc::new(Shader {
            stage,
            hash: name.to_owned(),
            container: Default::default(),
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            lists: OnceLock::new(),
        });
        Arc::new(Pending::new(vec![shader], None))
    }

    fn drained(queue: &mut Queue) -> Vec<String> {
        std::iter::from_fn(|| queue.pop(0)).map(|p| p.shaders[0].hash.clone()).collect()
    }

    #[test]
    fn queue_makes_asked_first_then_compute_then_graphics() {
        let mut queue = Queue::new();
        let [v1, c1, v2, c2] =
            [pending("vertex", "v1"), pending("compute", "c1"), pending("vertex", "v2"), pending("compute", "c2")];
        for p in [&v1, &c1, &v2, &c2] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        // Queued again changes nothing; asked for, it goes ahead of all.
        assert_eq!(queue.push(&v1, QUEUED), None);
        assert_eq!(queue.push(&v2, REQUESTED), Some(false));
        assert_eq!(drained(&mut queue), ["v2", "c1", "c2", "v1"]);
        assert_eq!(v1.queue_state.load(Ordering::Relaxed), MAKING);
    }

    fn shader(stage: &'static str, name: &str) -> Arc<Shader> {
        Arc::new(Shader {
            stage,
            hash: name.to_owned(),
            container: Default::default(),
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            lists: OnceLock::new(),
        })
    }

    /// What worker `worker` pops, by its shaders' names.
    fn took(queue: &mut Queue, worker: usize) -> String {
        let p = queue.pop(worker).expect("a pipeline queued");
        p.shaders.iter().map(|s| s.hash.as_str()).collect::<Vec<_>>().join("+")
    }

    #[test]
    fn graphics_lane_passes_over_a_shader_another_worker_compiles_first() {
        let [m1, m2, m3, m4] = ["m1", "m2", "m3", "m4"].map(|n| shader("mesh", n));
        let [pa, pb, pc, pd, pe, pf, pg] = ["pa", "pb", "pc", "pd", "pe", "pf", "pg"].map(|n| shader("pixel", n));
        let of = |m: &Arc<Shader>, p: &Arc<Shader>| Arc::new(Pending::new(vec![m.clone(), p.clone()], None));
        let mut queue = Queue::new();
        let [a1, a2, b1, c1] = [of(&m1, &pa), of(&m1, &pb), of(&m2, &pc), of(&m3, &pd)];
        for p in [&a1, &a2, &b1, &c1] {
            queue.push(p, QUEUED);
        }
        assert_eq!(took(&mut queue, 0), "m1+pa");
        // m1 is being compiled by worker 0: a2 waits, not compiled twice.
        assert_eq!(took(&mut queue, 1), "m2+pc");
        // One asked for by a draw goes first all the same.
        let asked = of(&m1, &pe);
        queue.push(&asked, REQUESTED);
        assert_eq!(took(&mut queue, 2), "m1+pe");
        // Worker 0 made a1: m1 is compiled, a2 is next again, in order.
        assert_eq!(took(&mut queue, 0), "m1+pb");
        assert_eq!(took(&mut queue, 1), "m3+pd");
        // With none to pass to, the front one is made anyway.
        let [e1, e2] = [of(&m4, &pf), of(&m4, &pg)];
        queue.push(&e1, QUEUED);
        queue.push(&e2, QUEUED);
        assert_eq!(took(&mut queue, 0), "m4+pf");
        assert_eq!(took(&mut queue, 1), "m4+pg");
        assert!(queue.pop(2).is_none());
        // A quad mask variant shares its base's mesh program, not its pixel one.
        let quad = Pending::quad_of(&a1);
        let [base, variant] = [a1.stage_keys().collect::<Vec<_>>(), quad.stage_keys().collect::<Vec<_>>()];
        assert_eq!(base[0], variant[0]);
        assert_ne!(base[1], variant[1]);
    }

    #[test]
    fn a_pipeline_put_back_goes_last_or_first_if_asked_for_meanwhile() {
        let mut queue = Queue::new();
        let [c1, c2, c3] = [pending("compute", "c1"), pending("compute", "c2"), pending("compute", "c3")];
        for p in [&c1, &c2, &c3] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        let taken = queue.pop(0).unwrap();
        assert_eq!(taken.shaders[0].hash, "c1");
        queue.put_back(&taken);
        assert_eq!(taken.queue_state.load(Ordering::Relaxed), QUEUED);
        // Taken again, and asked for by a draw before it is put back.
        let taken = queue.pop(0).unwrap();
        assert_eq!(taken.shaders[0].hash, "c2");
        taken.asked.store(7, Ordering::Relaxed);
        queue.put_back(&taken);
        assert_eq!(drained(&mut queue), ["c2", "c3", "c1"]);
    }

    fn sized(name: &str, bytes: usize) -> Arc<Pending> {
        let shader = Arc::new(Shader {
            stage: "compute",
            hash: name.to_owned(),
            container: vec![0u8; bytes].into(),
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            lists: OnceLock::new(),
        });
        Arc::new(Pending::new(vec![shader], None))
    }

    #[test]
    fn slowest_first_reads_on_unless_zero() {
        assert!(parse_slowest_first(None));
        assert!(parse_slowest_first(Some("1")));
        assert!(parse_slowest_first(Some("")));
        assert!(!parse_slowest_first(Some("0")));
        assert!(!parse_slowest_first(Some(" 0 ")));
    }

    /// By cost, the largest first and those of one cost in the order queued;
    /// off, the order queued. Asked for still goes ahead of all, graphics
    /// after compute, and every one queued is made either way.
    #[test]
    fn compute_lane_by_cost_largest_first_and_off_keeps_the_order_queued() {
        for by_cost in [true, false] {
            let mut queue = Queue::new();
            let ps = [sized("s", 10), sized("l", 500), sized("m", 100), sized("m2", 100), sized("g", 900)];
            for p in &ps {
                p.queue_state.store(QUEUED, Ordering::Relaxed);
                queue.push_compute(p, by_cost);
            }
            let v = pending("vertex", "v");
            queue.push(&v, QUEUED);
            let want: &[&str] =
                if by_cost { &["g", "l", "m", "m2", "s", "v"] } else { &["s", "l", "m", "m2", "g", "v"] };
            assert_eq!(drained(&mut queue), want);
        }
    }

    /// One put back goes after every queued compute pipeline even when it
    /// is the largest: taken again at once, its worker would wait for the
    /// other's making.
    #[test]
    fn a_large_one_put_back_waits_behind_the_queued_compute() {
        let mut queue = Queue::new();
        let [big, small] = [sized("big", 900), sized("small", 10)];
        for p in [&big, &small] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        let taken = queue.pop(0).unwrap();
        assert_eq!(taken.shaders[0].hash, "big");
        queue.put_back(&taken);
        let v = pending("vertex", "v");
        queue.push(&v, QUEUED);
        assert_eq!(drained(&mut queue), ["small", "big", "v"]);
    }

    #[test]
    fn queue_passes_over_one_a_title_thread_claimed() {
        let mut queue = Queue::new();
        let [a, b] = [pending("compute", "a"), pending("compute", "b")];
        queue.push(&a, QUEUED);
        queue.push(&b, QUEUED);
        a.queue_state.store(MAKING, Ordering::Relaxed);
        assert_eq!(drained(&mut queue), ["b"]);
    }

    #[test]
    fn hold_priority_switch_parses() {
        assert!(parse_raise_in_hold(Some("normal")));
        assert!(parse_raise_in_hold(Some(" 1 ")));
        assert!(!parse_raise_in_hold(Some("Below")));
        assert!(!parse_raise_in_hold(Some(" 0 ")));
        // The default is below normal on every host: `normal` is opt-in only.
        // Literals, not `RAISE_IN_HOLD_DEFAULT`, so flipping the default fails.
        assert!(!parse_raise_in_hold(None));
        assert!(!parse_raise_in_hold(Some("")));
        assert!(!parse_raise_in_hold(Some("other")));
        assert!(!raised_now(true, parse_raise_in_hold(None)));
    }

    #[test]
    fn the_hold_has_a_worker_for_each_processor_within_the_memory_and_the_extra_leave_after() {
        assert_eq!(hold_workers_for(12, Some(31)), 12);
        assert_eq!(hold_workers_for(12, Some(15)), 4);
        assert_eq!(hold_workers_for(12, Some(23)), 6);
        assert_eq!(hold_workers_for(16, Some(31)), 12);
        assert_eq!(hold_workers_for(32, Some(63)), 16);
        assert_eq!(hold_workers_for(64, Some(255)), 24);
        assert_eq!(hold_workers_for(1, None), 2);
        for (logical, ram) in [(1, None), (4, Some(7)), (12, Some(31)), (32, Some(127)), (128, Some(15))] {
            assert!(hold_workers_for(logical, ram) >= default_workers_for(logical, ram), "{logical} {ram:?}");
        }
        // Workers 0..9 stay; 9..12 leave once the hold is over, not before.
        assert!(!leaves(8, 9, false));
        assert!(!leaves(9, 9, true));
        assert!(leaves(9, 9, false));
        assert!(leaves(11, 9, false));
    }

    #[test]
    fn play_workers_default_two_zero_as_before_and_a_number_clamped() {
        assert_eq!(parse_play_workers(None), 2);
        assert_eq!(parse_play_workers(Some("")), 2);
        assert_eq!(parse_play_workers(Some("0")), usize::MAX);
        assert_eq!(parse_play_workers(Some(" 3 ")), 3);
        assert_eq!(parse_play_workers(Some("99")), 32);
        assert_eq!(parse_play_workers(Some("x")), 2);
        assert_eq!(in_play_workers_for(8, 2), 2);
        assert_eq!(in_play_workers_for(1, 2), 1);
        assert_eq!(in_play_workers_for(8, usize::MAX), 8);
    }

    #[test]
    fn in_play_workers_leave_only_after_the_hold_and_the_phases() {
        // Held at the menu: every worker stays, the phases built or not.
        assert!(!leaves_for_phase(11, 8, 2, true, false));
        assert!(!leaves_for_phase(11, 8, 2, true, true));
        // World loading: 0..8 stay, 8+ leave.
        assert!(!leaves_for_phase(7, 8, 2, false, false));
        assert!(leaves_for_phase(8, 8, 2, false, false));
        // In play: 0..2 stay.
        assert!(!leaves_for_phase(1, 8, 2, false, true));
        assert!(leaves_for_phase(2, 8, 2, false, true));
        // HLE_PLAY_WORKERS=0: the steady count in play, as before.
        assert!(!leaves_for_phase(7, 8, in_play_workers_for(8, usize::MAX), false, true));
        assert!(leaves_for_phase(8, 8, in_play_workers_for(8, usize::MAX), false, true));
    }

    #[test]
    fn sleeping_excess_workers_retire_on_phase_done_with_no_subsequent_work() {
        use std::collections::VecDeque;
        use std::sync::{Arc, Barrier, Condvar, Mutex};

        let queue = Arc::new(Mutex::new(VecDeque::<u32>::new()));
        let available = Arc::new(Condvar::new());
        let phases_done = Arc::new(AtomicBool::new(false));
        let stop_all = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(Barrier::new(7)); // 6 workers + main
        let retired = Arc::new(Mutex::new(Vec::<usize>::new()));

        let mut handles = Vec::new();
        for idx in 0..6usize {
            let q = Arc::clone(&queue);
            let cv = Arc::clone(&available);
            let pd = Arc::clone(&phases_done);
            let sa = Arc::clone(&stop_all);
            let bar = Arc::clone(&entered);
            let ret = Arc::clone(&retired);
            handles.push(std::thread::spawn(move || {
                bar.wait();
                let claimed = wait_or_retire(
                    &q,
                    &cv,
                    || sa.load(Ordering::Acquire) || leaves_for_phase(idx, 6, 2, false, pd.load(Ordering::Acquire)),
                    |items| items.pop_front(),
                );
                assert_eq!(claimed, None, "no work was queued; worker {idx} must not claim anything");
                if idx >= 2 {
                    ret.lock().unwrap().push(idx);
                }
            }));
        }

        // Wait until all 6 workers have reached wait_or_retire and parked on the empty queue.
        entered.wait();
        std::thread::sleep(Duration::from_millis(30));

        // Publish phase transition with NO subsequent work queued.
        publish_phase_flag(&queue, &available, &phases_done, true);

        // Excess workers 2..6 must wake and retire promptly without any work arriving.
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let n = retired.lock().unwrap().len();
            if n == 4 {
                break;
            }
            assert!(Instant::now() < deadline, "expected 4 excess workers to retire, only {n} exited");
            std::thread::sleep(Duration::from_millis(5));
        }

        // Cleanly stop the 2 remaining eligible workers (0, 1) and join all threads.
        publish_phase_flag(&queue, &available, &stop_all, true);
        for h in handles {
            h.join().unwrap();
        }
        let mut r = retired.lock().unwrap().clone();
        r.sort_unstable();
        assert_eq!(r, vec![2, 3, 4, 5]);
    }

    #[test]
    fn hold_release_retires_hold_only_workers_so_notify_one_never_strands_work() {
        use std::collections::VecDeque;
        use std::sync::{Arc, Barrier, Condvar, Mutex};

        let queue = Arc::new(Mutex::new(VecDeque::<u32>::new()));
        let available = Arc::new(Condvar::new());
        let holding = Arc::new(AtomicBool::new(true));
        let stop_all = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(Barrier::new(7)); // 6 workers (steady=3, while_held=6) + main
        let retired = Arc::new(Mutex::new(Vec::<usize>::new()));
        let claimed = Arc::new(Mutex::new(Vec::<(usize, u32)>::new()));

        let mut handles = Vec::new();
        for idx in 0..6usize {
            let q = Arc::clone(&queue);
            let cv = Arc::clone(&available);
            let h = Arc::clone(&holding);
            let sa = Arc::clone(&stop_all);
            let bar = Arc::clone(&entered);
            let ret = Arc::clone(&retired);
            let log = Arc::clone(&claimed);
            handles.push(std::thread::spawn(move || {
                bar.wait();
                while let Some(item) = wait_or_retire(
                    &q,
                    &cv,
                    || sa.load(Ordering::Acquire) || leaves_for_phase(idx, 3, 2, h.load(Ordering::Acquire), false),
                    |items| items.pop_front(),
                ) {
                    log.lock().unwrap().push((idx, item));
                }
                if idx >= 3 {
                    ret.lock().unwrap().push(idx);
                }
            }));
        }

        entered.wait();
        std::thread::sleep(Duration::from_millis(30));

        // Release menu hold under the queue mutex and broadcast to all sleepers.
        publish_phase_flag(&queue, &available, &holding, false);

        // All 3 hold-only workers (3..6) must exit promptly.
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if retired.lock().unwrap().len() == 3 {
                break;
            }
            assert!(Instant::now() < deadline, "hold-only workers did not retire on hold release");
            std::thread::sleep(Duration::from_millis(5));
        }

        // Now enqueue a single item with notify_one(): an eligible steady worker (0..3)
        // must claim it immediately without getting stranded by a retiring hold-only worker.
        {
            let mut q = queue.lock().unwrap();
            q.push_back(42);
            available.notify_one();
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if claimed.lock().unwrap().len() == 1 {
                break;
            }
            assert!(Instant::now() < deadline, "single notify_one() item was stranded after hold release");
            std::thread::sleep(Duration::from_millis(5));
        }

        publish_phase_flag(&queue, &available, &stop_all, true);
        for h in handles {
            h.join().unwrap();
        }
        let log = claimed.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert!(log[0].0 < 3 && log[0].1 == 42);
    }

    #[test]
    fn post_transition_burst_is_claimed_only_by_in_play_workers() {
        use std::collections::VecDeque;
        use std::sync::{Arc, Barrier, Condvar, Mutex};

        let queue = Arc::new(Mutex::new(VecDeque::<u32>::new()));
        let available = Arc::new(Condvar::new());
        let phases_done = Arc::new(AtomicBool::new(false));
        let stop_all = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(Barrier::new(7)); // 6 workers + main
        let claimed_by = Arc::new(Mutex::new(Vec::<(usize, u32)>::new()));

        let mut handles = Vec::new();
        for idx in 0..6usize {
            let q = Arc::clone(&queue);
            let cv = Arc::clone(&available);
            let pd = Arc::clone(&phases_done);
            let sa = Arc::clone(&stop_all);
            let bar = Arc::clone(&entered);
            let log = Arc::clone(&claimed_by);
            handles.push(std::thread::spawn(move || {
                bar.wait();
                while let Some(item) = wait_or_retire(
                    &q,
                    &cv,
                    || sa.load(Ordering::Acquire) || leaves_for_phase(idx, 6, 2, false, pd.load(Ordering::Acquire)),
                    |items| items.pop_front(),
                ) {
                    log.lock().unwrap().push((idx, item));
                }
            }));
        }

        // Park all 6 workers on the empty queue before the phase transition.
        entered.wait();
        std::thread::sleep(Duration::from_millis(30));

        // Transition to in-play and immediately enqueue a burst of 8 non-zero items.
        {
            let mut q = queue.lock().unwrap();
            phases_done.store(true, Ordering::Release);
            for item in 1..=8u32 {
                q.push_back(item);
            }
            available.notify_all();
        }

        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if claimed_by.lock().unwrap().len() == 8 {
                break;
            }
            assert!(Instant::now() < deadline, "burst was not drained in time");
            std::thread::sleep(Duration::from_millis(5));
        }

        publish_phase_flag(&queue, &available, &stop_all, true);
        for h in handles {
            h.join().unwrap();
        }

        let log = claimed_by.lock().unwrap();
        assert_eq!(log.len(), 8);
        for &(worker, item) in log.iter() {
            assert!(worker < 2, "retired worker {worker} must not claim post-transition item {item}");
        }
        let mut items: Vec<u32> = log.iter().map(|&(_, item)| item).collect();
        items.sort_unstable();
        assert_eq!(items, (1..=8).collect::<Vec<_>>());
    }

    #[test]
    fn amd_hold_is_wide_unless_switched_off() {
        // 24 logical, 31 GiB: the hold of any card (12), 8 in play.
        let (d, h) = (default_workers_for(24, Some(31)), hold_workers_for(24, Some(31)));
        assert_eq!(amd_default_counts(d, h, true), (8, 12));
        assert_eq!(amd_default_counts(d, h, false), (8, 8));
        // A big PC: at most AMD_HOLD_MOST at the menu.
        assert_eq!(amd_default_counts(24, 24, true), (8, AMD_HOLD_MOST));
        // A small one keeps its own counts.
        assert_eq!(amd_default_counts(3, 4, true), (3, 4));
        assert_eq!(amd_default_counts(3, 4, false), (3, 4));
        assert!(!past_tested(24) && past_tested(25));
        assert!(unless_off(None));
        assert!(unless_off(Some("1")));
        for off in ["0", " off ", "FALSE", "no"] {
            assert!(!unless_off(Some(off)), "{off}");
        }
    }

    #[test]
    fn the_hold_has_a_worker_for_each_processor_while_memory_is_free() {
        let counts = |word, logical, ram, amd, wide, by_ram| {
            let c = counts_for(word, logical, Some(ram), Some(10 * 1024), amd, wide, by_ram);
            (c.steady, c.held, c.all)
        };
        // 12 threads and 16 GB (15 reported): 4 whatever is free, all 12 while memory is.
        assert_eq!(counts(None, 12, 15, false, true, true), (4, 4, 12));
        assert_eq!(counts(None, 12, 15, true, true, true), (4, 4, 12));
        assert_eq!(counts(None, 12, 15, false, true, false), (4, 4, 4));
        // 24 threads and 32 GB, AMD: 8 in play; as before without the memory's leave, 8 without the wide hold.
        assert_eq!(counts(None, 24, 31, true, true, true), (8, 12, 24));
        assert_eq!(counts(None, 24, 31, true, true, false), (8, 12, 12));
        assert_eq!(counts(None, 24, 31, true, false, true), (8, 8, 8));
        // Never more than were tested at once by itself; `max` one a processor, up to 32.
        assert_eq!(counts(None, 64, 255, false, true, true), (24, 24, 24));
        assert_eq!(counts(Some("max"), 32, 31, true, true, true), (8, 12, 32));
        assert_eq!(counts(Some("full"), 32, 31, true, true, false), (8, 12, 12));
        // A count asked for is that count, in play at most 8 on AMD.
        assert_eq!(counts(Some("16"), 24, 15, false, true, true), (16, 16, 16));
        assert_eq!(counts(Some("16"), 24, 15, true, true, true), (8, 16, 16));
        assert_eq!(counts(Some("4"), 24, 63, true, true, true), (4, 4, 4));
        assert_eq!(counts(Some("low"), 24, 31, true, true, true), (6, 6, 6));
        // A word of nobody's: as with none.
        assert_eq!(counts(Some("many"), 24, 31, true, true, true), counts(None, 24, 31, true, true, true));
        for logical in 1..80 {
            for ram in [7, 15, 23, 31, 63, 127] {
                for word in [None, Some("max"), Some("low"), Some("medium"), Some("high"), Some("7")] {
                    let (steady, held, all) = counts(word, logical, ram, logical % 2 == 0, true, true);
                    assert!(steady >= 1 && steady <= held && held <= all && all <= 32, "{word:?} {logical} {ram}");
                }
            }
        }
    }

    #[test]
    fn a_worker_more_goes_in_only_with_memory_for_it_and_for_those_before() {
        let one = MAX_WORKER_MIB;
        let free = |ram, commit| Some((SHARE_RAM_MIB + ram, SHARE_COMMIT_MIB + commit));
        assert!(!has_room(None, 0));
        assert!(has_room(free(one, one), 0));
        assert!(!has_room(free(one - 1, 9 * one), 0));
        assert!(!has_room(free(9 * one, one - 1), 0));
        // Five looking at once with room for three: three go in, and what they had is given back.
        let at_work = AtomicUsize::new(0);
        let look = || Share::take(&at_work, free(3 * one, 3 * one));
        let mut shares: Vec<_> = (0..5).filter_map(|_| look()).collect();
        assert_eq!((shares.len(), at_work.load(Ordering::Relaxed)), (3, 3));
        shares.pop();
        assert_eq!(at_work.load(Ordering::Relaxed), 2);
        shares.extend(look());
        assert_eq!(shares.len(), 3);
        drop(shares);
        assert_eq!(at_work.load(Ordering::Relaxed), 0);
        // This PC says what it has.
        assert!(free_memory().is_some_and(|(ram, commit)| ram > 0 && commit > 0));
    }

    #[test]
    fn max_threads_fill_the_hold_and_keep_the_default_in_play() {
        let gib = |g: u64| Some(g * 1024);
        // 24 logical, 31 GiB with 22 free, AMD card: 24 at the menu (32 fit), 8 in play.
        let (d, h) = (default_workers_for(24, Some(31)), hold_workers_for(24, Some(31)));
        assert_eq!(max_counts(24, d, h, gib(22), true), (8, 24));
        assert_eq!(max_counts(24, d, h, gib(22), false), (12, 24));
        // The same PC with 14 GiB free: all 24 fit past the 6 GiB left free;
        // with 10 GiB free, 12.
        assert_eq!(max_counts(24, d, h, gib(14), true), (8, 24));
        assert_eq!(max_counts(24, d, h, gib(10), true), (8, 12));
        // Little free memory: never fewer than the default hold.
        assert_eq!(max_counts(24, d, h, gib(7), true), (8, h));
        // Free memory unknown: the default hold.
        assert_eq!(max_counts(24, d, h, None, true), (8, h));
        // Past 32 processors, 32 at the menu; never fewer than 2.
        assert_eq!(max_counts(64, 24, 24, gib(200), false), (24, 32));
        assert_eq!(max_counts(1, 2, 2, gib(1), true), (2, 2));
        // In play never more than at the menu.
        assert_eq!(max_counts(4, 8, 4, gib(64), false), (4, 4));
        for (logical, ram, amd) in [(4, Some(7), true), (12, Some(31), false), (128, Some(255), true)] {
            for free in [None, gib(0), gib(8), gib(100)] {
                let hold = hold_workers_for(logical, ram);
                let (in_play, held) = max_counts(logical, default_workers_for(logical, ram), hold, free, amd);
                assert!(in_play <= held && held >= 2 && held >= hold && held <= 32, "{logical} {ram:?} {free:?} {amd}");
            }
        }
    }

    #[test]
    fn a_preload_run_leaves_when_the_writer_has_none_queued_or_at_its_limit() {
        let s = Duration::from_secs;
        assert!(!flushed(5, s(0), s(120)));
        assert!(!flushed(5, s(119), s(120)));
        assert!(flushed(5, s(120), s(120)));
        // Not in its first second: the last blobs may not be queued yet.
        assert!(!flushed(0, Duration::from_millis(500), s(120)));
        assert!(flushed(0, s(1), s(120)));
        assert!(flushed(0, s(0), s(0)));
    }

    #[test]
    fn a_wait_is_said_only_when_long_and_in_play() {
        assert!(long_in_play(LONG_WAIT, false));
        assert!(long_in_play(Duration::from_secs(5), false));
        assert!(!long_in_play(LONG_WAIT - Duration::from_millis(1), false));
        assert!(!long_in_play(Duration::from_secs(5), true));
    }

    #[test]
    fn workers_are_raised_only_while_the_title_is_held_and_only_if_asked() {
        assert!(raised_now(true, true));
        assert!(!raised_now(false, true));
        assert!(!raised_now(true, false));
        assert!(!raised_now(false, false));
    }

    #[test]
    fn guard_recheck_defaults_on_with_opt_out() {
        assert!(parse_guard_recheck(None));
        assert!(parse_guard_recheck(Some("1")));
        for off in ["0", "off", "FALSE", " no "] {
            assert!(!parse_guard_recheck(Some(off)));
        }
    }

    #[test]
    fn guarded_pipeline_completions_sample_even_with_interleaved_demand_and_honor_a_pause() {
        let builds = AtomicU64::new(0);
        let low = AtomicBool::new(false);
        // Guarded builds take the odd slots, ordinary draws all even slots.
        // The last guarded completion samples low headroom before retaining its PSO.
        for i in 1..=DRAWN_COMMIT_CHECK_STRIDE {
            let keep = retain_built_graphics(true, &builds, &low, || low.store(true, Ordering::Relaxed));
            assert_eq!(keep, i < DRAWN_COMMIT_CHECK_STRIDE);
            assert!(!retain_built_graphics(false, &builds, &low, || panic!("ordinary draw sampled")));
        }
        assert_eq!(builds.load(Ordering::Relaxed), DRAWN_COMMIT_CHECK_STRIDE);

        // A second speculative build already in flight sees the pause at completion.
        let keep = retain_built_graphics(true, &builds, &low, || panic!("already paused"));
        let unasked = pending("pixel", "background");
        assert!(unasked.release_if_unasked(keep));
        let demanded = pending("pixel", "a draw asked during the build");
        demanded.asked.store(1, Ordering::Relaxed);
        assert!(!demanded.release_if_unasked(keep));
    }

    #[test]
    fn drawn_pipeline_residency_defaults_on_with_opt_out_and_commit_guard() {
        assert!(parse_keep_drawn_pipelines(None));
        assert!(parse_keep_drawn_pipelines(Some("")));
        assert!(parse_keep_drawn_pipelines(Some("1")));
        assert!(parse_keep_drawn_pipelines(Some("on")));
        assert!(!parse_keep_drawn_pipelines(Some("0")));
        assert!(!parse_keep_drawn_pipelines(Some("off")));
        assert!(!parse_keep_drawn_pipelines(Some("FALSE")));
        assert!(!parse_keep_drawn_pipelines(Some(" no ")));

        assert!(drawn_commit_headroom_low(DRAWN_LOW_COMMIT_HEADROOM_BYTES - 1));
        assert!(!drawn_commit_headroom_low(DRAWN_LOW_COMMIT_HEADROOM_BYTES));
        assert!(!drawn_commit_headroom_low(16 << 30));
    }

    #[test]
    fn warm_bad_list_expires_with_fingerprint_and_skips_comments() {
        let k_stale = "a".repeat(32);
        let k_warm = "b".repeat(32);
        let k_no_reason = "c".repeat(32);
        let k_tab = "d".repeat(32);
        let k_fp_first = "e".repeat(32);
        let k_legacy = "f".repeat(32);
        let k_bare = "1".repeat(32);
        let k_bad_tag = "2".repeat(32);

        let warm_line = format_bad_entry(&k_warm, "8899aabbccddeeff", "hung for 180 s");
        assert_eq!(warm_line.split(' ').next(), Some(k_warm.as_str()));
        let stale_line = format_bad_entry(&k_stale, "0011223344556677", "exit code: 0xc0000005");
        let no_reason_line = format_bad_entry(&k_no_reason, "8899aabbccddeeff", "");
        assert_eq!(no_reason_line, format!("{k_no_reason} fp=8899aabbccddeeff"));

        let text = format!(
            "\n   \n# comment\n   # indented comment\n\
             {stale_line}\n\
             {warm_line}\n\
             {no_reason_line}\n\
             \t{k_tab}\tfp=8899aabbccddeeff\tended the compiler\n\
             8899aabbccddeeff {k_fp_first} legacy fp-first\n\
             {k_legacy} legacy crash\n\
             {k_bare}\n\
             manual-skip-key reason\n\
             {k_bad_tag} fp=nothex reason\n"
        );

        assert_eq!(
            parse_bad_keys(&text, "8899aabbccddeeff"),
            HashSet::from([
                k_warm,
                k_no_reason,
                k_tab,
                k_fp_first,
                k_legacy.clone(),
                k_bare.clone(),
                "manual-skip-key".to_owned(),
                k_bad_tag.clone(),
            ])
        );
        assert_eq!(
            parse_bad_keys(&text, "0011223344556677"),
            HashSet::from([
                k_stale,
                k_legacy.clone(),
                k_bare.clone(),
                "manual-skip-key".to_owned(),
                k_bad_tag.clone(),
            ])
        );
        assert_eq!(
            parse_bad_keys(&text, "ffffffffffffffff"),
            HashSet::from([k_legacy, k_bare, "manual-skip-key".to_owned(), k_bad_tag,])
        );
    }

    #[test]
    fn warm_fingerprint_is_stable_and_versioned() {
        let a = warm_fingerprint();
        let b = warm_fingerprint();
        assert_eq!(a.len(), 16);
        assert!(is_hex(&a, 16));
        assert_eq!(a, b);
    }

    #[test]
    fn a_first_compiler_crash_is_a_strike_that_leaves_nothing_out() {
        let key = "0123456789abcdef0123456789abcdef";
        let fp = "8899aabbccddeeff";
        let strike = strike_line(key, fp, "[\"aa\", \"bb\"]");
        // A strike alone quarantines nothing, for this reader and older ones.
        assert!(parse_bad_keys(&strike, fp).is_empty());
        assert!(has_strike(&strike, key, fp));
        // Another fingerprint or key: not the same strike.
        assert!(!has_strike(&strike, key, "0011223344556677"));
        assert!(!has_strike(&strike, "ffffffffffffffffffffffffffffffff", fp));
        // The second crash's entry, with the strike before it, lists the key.
        let both = format!("{strike}\n{}\n", format_bad_entry(key, fp, "ended the compiler in two runs"));
        assert_eq!(parse_bad_keys(&both, fp), HashSet::from([key.to_owned()]));
    }

    #[test]
    fn quad_mask_variants_skip_wait_budget_while_normal_pipelines_keep_dropped_once_guard() {
        let b = Some(Duration::from_millis(8));
        // With HLE_QUAD_VARIANT_WAIT=1, an unset budget keeps the default path.
        for lasting in [false, true] {
            for is_quad in [false, true] {
                for dropped_once in [false, true] {
                    assert_eq!(budgeted_wait(lasting, is_quad, dropped_once, None, true), BudgetedWait::DefaultPath);
                }
            }
        }
        // Lasting pipelines keep the default wait path.
        assert_eq!(budgeted_wait(true, false, false, b, true), BudgetedWait::DefaultPath);
        assert_eq!(budgeted_wait(true, true, false, b, true), BudgetedWait::DefaultPath);
        // Non-lasting quad_mask variants skip spending wait budget (base fallback).
        assert_eq!(budgeted_wait(false, true, false, b, true), BudgetedWait::SkipQuadVariant);
        assert_eq!(budgeted_wait(false, true, true, b, true), BudgetedWait::SkipQuadVariant);
        // Normal non-lasting pipelines spend budget once, then fall back to DefaultPath.
        assert_eq!(
            budgeted_wait(false, false, false, b, true),
            BudgetedWait::Wait(Duration::from_millis(8))
        );
        assert_eq!(budgeted_wait(false, false, true, b, true), BudgetedWait::DefaultPath);
    }

    #[test]
    fn quad_mask_variants_stay_resident_only_while_commit_headroom_holds() {
        assert!(keeps_quad_variant(true, false));
        // Low Windows commit headroom pauses their retention, as the drawn pipelines'.
        assert!(!keeps_quad_variant(true, true));
        assert!(!keeps_quad_variant(false, false));
        assert!(!keeps_quad_variant(false, true));
    }

    #[test]
    fn quad_mask_variants_are_not_waited_for_by_default() {
        let b = Some(Duration::from_millis(8));
        for budget in [None, b] {
            for dropped_once in [false, true] {
                assert_eq!(budgeted_wait(false, true, dropped_once, budget, false), BudgetedWait::SkipQuadVariant);
                // A lasting variant (a bake target) keeps the default wait.
                assert_eq!(budgeted_wait(true, true, dropped_once, budget, false), BudgetedWait::DefaultPath);
            }
        }
        // Other pipelines are unchanged by it.
        assert_eq!(budgeted_wait(false, false, false, None, false), BudgetedWait::DefaultPath);
        assert_eq!(budgeted_wait(true, false, false, None, false), BudgetedWait::DefaultPath);
        assert_eq!(
            budgeted_wait(false, false, false, b, false),
            BudgetedWait::Wait(Duration::from_millis(8))
        );
    }

    #[test]
    fn blocked_time_counts_the_whole_wait_past_the_frame_budget() {
        // A title thread making a pipeline itself does not stop at `left`:
        // the counter keeps the compile past the budget, which the clamped
        // value used for the give-back would drop.
        static SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));
        let before = BLOCKED_US.load(Ordering::Relaxed);
        run_with_frame_budget(&SPENT, Duration::from_millis(2), 42, |left| {
            assert!(left <= Duration::from_millis(2));
            std::thread::sleep(Duration::from_millis(20));
        });
        let added = BLOCKED_US.load(Ordering::Relaxed).saturating_sub(before);
        assert!(added >= 10_000, "only {added} us of a >=20 ms wait counted");
    }

    #[test]
    fn boost_targets_only_a_worker_making_a_pipeline_not_yet_made() {
        // No worker (queued, or a title thread makes it).
        assert_eq!(boost_target(0, false), None);
        assert_eq!(boost_target(1, false), Some(0));
        assert_eq!(boost_target(BOOSTABLE as u32, false), Some(BOOSTABLE - 1));
        // Made already: nothing to wait for.
        assert_eq!(boost_target(3, true), None);
        // Past the handles kept: left at its own priority.
        assert_eq!(boost_target(BOOSTABLE as u32 + 1, false), None);
        assert_eq!(boost_target(u32::MAX, false), None);
    }

    /// One worker's lock and mark ([`PRIORITY_LOCKS`], [`BOOSTED`]).
    fn priority_slot() -> (Mutex<()>, AtomicU8) {
        (Mutex::new(()), AtomicU8::new(BOOST_NONE))
    }

    /// Runs `f` on another thread while `lock` is held here: what it
    /// returned, or `None` if it waited for the lock (5 s).
    fn without_lock<T: Send>(lock: &Mutex<()>, f: impl FnOnce() -> T + Send) -> Option<T> {
        let held = lock.lock().unwrap();
        std::thread::scope(|s| {
            let (sent, got) = std::sync::mpsc::channel();
            s.spawn(move || {
                let _ = sent.send(f());
            });
            let got = got.recv_timeout(Duration::from_secs(5)).ok();
            drop(held);
            got
        })
    }

    #[test]
    fn boost_is_raised_once_and_only_the_worker_sets_itself_back() {
        let (lock, mark) = priority_slot();
        // Not raised, and at the priority it knows: the worker keeps it,
        // without taking its lock.
        assert_eq!(without_lock(&lock, || after_made(&lock, &mark, Some(false))), Some(Some(false)));
        let kept = without_lock(&lock, || set_own_priority(&lock, &mark, Some(false), false, |_| panic!("kept")));
        assert_eq!(kept, Some(Some(false)));
        // The first waiter raises it; later ones find it marked, and leave
        // it without taking the lock.
        let mut raises = 0;
        assert!(raise_marked(&lock, &mark, || true, || {
            raises += 1;
            true
        }));
        assert_eq!(raises, 1);
        let later = without_lock(&lock, || raise_marked(&lock, &mark, || true, || panic!("raised already")));
        assert_eq!(later, Some(false));
        // Raised: the worker does not set itself back over it...
        assert_eq!(set_own_priority(&lock, &mark, None, false, |_| panic!("raised by a waiter")), None);
        // ...until done with the pipeline: forgotten, so set again before
        // the next, and only once.
        assert_eq!(after_made(&lock, &mark, Some(false)), None);
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);
        assert_eq!(after_made(&lock, &mark, Some(false)), Some(false));
        let mut set = Vec::new();
        assert_eq!(set_own_priority(&lock, &mark, None, false, |normal| set.push(normal)), Some(false));
        assert_eq!(set, [false]);
        // A raise that fails (the thread is gone) leaves it unmarked.
        assert!(!raise_marked(&lock, &mark, || true, || false));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);
    }

    /// Each place the worker's finishing can fall around a waiter's raise:
    /// the raise is made at most once (`raise` is `FnOnce`), never retried,
    /// and never left on a worker that no longer knows it is raised.
    #[test]
    fn a_raise_never_retries_or_outlasts_the_pipeline_it_was_for() {
        let id = worker_id(0);
        let still = |maker: &AtomicU32| boost_target(maker.load(Ordering::SeqCst), false) == Some(0);

        // Finished before the waiter took the lock: no raise, no mark.
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(id);
        drop(Making::new(&maker, id));
        assert!(!raise_marked(&lock, &mark, || still(&maker), || panic!("no raise for a pipeline given up")));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);

        // Finished between the waiter's mark and its look: the worker sees
        // the mark and waits for the lock; the look sees the pipeline given
        // up, so no raise, and the mark is taken back before the worker
        // gets the lock. The worker keeps the priority it knows.
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(id);
        let (did, after) = std::thread::scope(|s| {
            let mut worker = None;
            let did = raise_marked(
                &lock,
                &mark,
                || {
                    assert_eq!(mark.load(Ordering::SeqCst), BOOST_CHECKING, "checking before the look");
                    assert!(lock.try_lock().is_err(), "looked at under the lock");
                    drop(Making::new(&maker, id));
                    worker = Some(s.spawn(|| after_made(&lock, &mark, Some(false))));
                    still(&maker)
                },
                || panic!("no raise for a pipeline given up"),
            );
            (did, worker.unwrap().join().unwrap())
        });
        assert_eq!((did, after), (false, Some(false)));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);

        // Finished during the raise: the worker waits for the lock, then
        // clears the mark and forgets its priority, so it sets itself back
        // before its next pipeline. Raised once.
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(id);
        let mut raises = 0;
        let (did, after) = std::thread::scope(|s| {
            let mut worker = None;
            let did = raise_marked(&lock, &mark, || still(&maker), || {
                raises += 1;
                drop(Making::new(&maker, id));
                worker = Some(s.spawn(|| after_made(&lock, &mark, Some(false))));
                true
            });
            (did, worker.unwrap().join().unwrap())
        });
        assert_eq!((did, after, raises), (true, None, 1));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);

        // The worker setting itself below normal for a pipeline while a
        // waiter raises it for that pipeline: whichever takes the lock
        // first, it ends raised and marked.
        for worker_first in [true, false] {
            let (lock, mark) = priority_slot();
            let normal = AtomicBool::new(true);
            let set = |n: bool| normal.store(n, Ordering::SeqCst);
            let raise = || {
                normal.store(true, Ordering::SeqCst);
                true
            };
            let raised = if worker_first {
                let raised = set_own_priority(&lock, &mark, None, false, set);
                assert!(raise_marked(&lock, &mark, || true, raise));
                raised
            } else {
                assert!(raise_marked(&lock, &mark, || true, raise));
                set_own_priority(&lock, &mark, None, false, set)
            };
            assert!(
                normal.load(Ordering::SeqCst) && mark.load(Ordering::SeqCst) == BOOST_RAISED,
                "worker_first={worker_first}"
            );
            // Set back after that pipeline.
            assert_eq!(after_made(&lock, &mark, raised), None);
            assert_eq!(set_own_priority(&lock, &mark, None, false, set), Some(false));
            assert!(!normal.load(Ordering::SeqCst));
        }
    }

    /// A stale waiter provisionally checking a finished pipeline must not make
    /// a concurrent live waiter (or `boost_on_pop`) skip raising the worker for
    /// its new pipeline on the lock-free fast path.
    #[test]
    fn a_stale_waiter_checking_does_not_skip_a_live_waiter() {
        let (lock, mark) = priority_slot();
        let raises = AtomicU64::new(0);
        let (in_check_tx, in_check_rx) = std::sync::mpsc::channel();
        let (live_entered_tx, live_entered_rx) = std::sync::mpsc::channel();
        let (live_done_tx, live_done_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let (stale_did, live_did) = std::thread::scope(|s| {
            let (lock, mark, raises) = (&lock, &mark, &raises);
            let stale = s.spawn(move || {
                raise_marked(
                    lock,
                    mark,
                    || {
                        in_check_tx.send(()).unwrap();
                        let _ = release_rx.recv_timeout(Duration::from_secs(5));
                        false
                    },
                    || panic!("stale waiter must not raise"),
                )
            });
            in_check_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(mark.load(Ordering::SeqCst), BOOST_CHECKING);
            let live = s.spawn(move || {
                live_entered_tx.send(()).unwrap();
                let did = raise_marked(
                    lock,
                    mark,
                    || true,
                    || {
                        raises.fetch_add(1, Ordering::SeqCst);
                        true
                    },
                );
                let _ = live_done_tx.send(did);
                did
            });
            live_entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            // While `stale` holds `lock` with `mark == BOOST_CHECKING`, `live` must wait on
            // `lock` rather than returning `false` on the lock-free fast path.
            assert_eq!(
                live_done_rx.recv_timeout(Duration::from_millis(30)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout),
                "live waiter returned early while stale waiter held BOOST_CHECKING"
            );
            release_tx.send(()).unwrap();
            let live_did = live_done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(live.join().unwrap(), live_did);
            (stale.join().unwrap(), live_did)
        });
        assert!(!stale_did);
        assert!(live_did, "live waiter must raise once stale waiter rolls back");
        assert_eq!(raises.load(Ordering::SeqCst), 1);
    }

    /// A worker making pipelines one after another against a waiter that
    /// raises it all the time: while it makes one, it is marked or at the
    /// priority it knows (a raise it does not know of would be kept for
    /// good); and once nothing raises it, it is back below normal.
    #[test]
    fn raises_and_set_backs_on_one_worker_never_leave_it_raised() {
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(0);
        let normal = AtomicBool::new(false);
        let stop = AtomicBool::new(false);
        let raises = AtomicU64::new(0);
        let started = std::sync::Barrier::new(2);
        let id = worker_id(0);
        let raised = std::thread::scope(|s| {
            let waiter = s.spawn(|| {
                started.wait();
                while !stop.load(Ordering::SeqCst) {
                    let target = || boost_target(maker.load(Ordering::SeqCst), false);
                    if target() == Some(0)
                        && raise_marked(&lock, &mark, || target() == Some(0), || {
                            normal.store(true, Ordering::SeqCst);
                            true
                        })
                    {
                        raises.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
            started.wait();
            let mut raised = None;
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut iter = 0u32;
            while iter < 20_000 || (raises.load(Ordering::Relaxed) == 0 && Instant::now() < deadline) {
                maker.store(id, Ordering::Release);
                raised = set_own_priority(&lock, &mark, raised, false, |n| normal.store(n, Ordering::SeqCst));
                {
                    let _making = Making::new(&maker, id);
                    if iter >= 20_000 && raises.load(Ordering::Relaxed) == 0 {
                        std::thread::yield_now();
                    }
                    let _held = lock.lock().unwrap();
                    assert!(
                        mark.load(Ordering::SeqCst) == BOOST_RAISED || raised == Some(normal.load(Ordering::SeqCst)),
                        "raised without the worker knowing it"
                    );
                }
                raised = after_made(&lock, &mark, raised);
                iter += 1;
            }
            stop.store(true, Ordering::SeqCst);
            waiter.join().unwrap();
            assert!(raises.load(Ordering::Relaxed) > 0, "the waiter raised it at least once");
            raised
        });
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE, "no mark outlasts the last pipeline");
        set_own_priority(&lock, &mark, raised, false, |n| normal.store(n, Ordering::SeqCst));
        assert!(!normal.load(Ordering::SeqCst), "back below normal");
    }

    /// A waiter that looked at the maker of the pipeline it waits for, but
    /// takes the worker's lock only after that worker finished it or gave
    /// it up to another: it leaves the worker as it is.
    #[test]
    fn a_waiter_leaves_a_worker_that_finished_or_gave_up_its_pipeline() {
        let locks = [const { Mutex::new(()) }; 4];
        let marks = [const { AtomicU8::new(BOOST_NONE) }; 4];
        for switched in [false, true] {
            let p = pending("pixel", "awaited");
            p.maker.store(worker_id(2), Ordering::Release);
            let raised = Mutex::new(Vec::new());
            let did = std::thread::scope(|s| {
                let held = locks[2].lock().unwrap();
                let waiter = s.spawn(|| {
                    boost_maker_in(&p, &locks, &marks, |i| {
                        raised.lock().unwrap().push(i);
                        true
                    })
                });
                // Time for the waiter to look and wait for the lock; one that
                // looks later finds the same and leaves worker 2 as well.
                std::thread::sleep(Duration::from_millis(20));
                if switched {
                    // Released unasked, asked for and taken by worker 3
                    // before worker 2's guard drops.
                    let _making = Making::new(&p.maker, worker_id(2));
                    p.maker.store(worker_id(3), Ordering::Release);
                } else {
                    let _ = p.made.set(None);
                    drop(Making::new(&p.maker, worker_id(2)));
                }
                drop(held);
                waiter.join().unwrap()
            });
            let raised = raised.into_inner().unwrap();
            assert_eq!(marks[2].load(Ordering::SeqCst), BOOST_NONE, "switched={switched}: worker 2 not raised");
            // A waiter that looked after the switch raises worker 3, which makes `p` now.
            assert!(raised.iter().all(|&i| switched && i == 3), "switched={switched}: {raised:?}");
            assert_eq!(did, !raised.is_empty());
            assert_eq!(p.maker.load(Ordering::Acquire), if switched { worker_id(3) } else { 0 });
            marks.iter().for_each(|m| m.store(BOOST_NONE, Ordering::SeqCst));
        }
        // Made before the first look: nothing to raise.
        let p = pending("pixel", "made");
        p.maker.store(worker_id(1), Ordering::Release);
        let _ = p.made.set(None);
        assert!(!boost_maker_in(&p, &locks, &marks, |_| panic!("made already")));
        // Past the slots: never raised.
        let past = pending("pixel", "past the slots");
        past.maker.store(worker_id(9), Ordering::Release);
        assert!(!boost_maker_in(&past, &locks, &marks, |_| panic!("no slot, no raise")));
    }

    /// A pipeline a draw asked for while it was still queued: a thread that
    /// waited for it from then (`wait_budgeted`, [`until_made`]) found no
    /// maker to raise, and might not wake again before it is made. The
    /// worker that takes it raises itself, once; the waiter then leaves it.
    #[test]
    fn a_worker_raises_itself_for_a_pipeline_asked_for_before_it_took_it() {
        let locks = [const { Mutex::new(()) }; 4];
        let boosted = [const { AtomicU8::new(BOOST_NONE) }; 4];
        let mut queue = Queue::new();
        let [asked, unasked] = [pending("pixel", "asked"), pending("vertex", "unasked")];
        // As `ready` does: the ask is marked, then the pipeline queued.
        asked.asked.store(7, Ordering::Relaxed);
        assert_eq!(queue.push(&unasked, QUEUED), Some(true));
        assert_eq!(queue.push(&asked, REQUESTED), Some(true));
        // A waiter now finds no maker.
        assert_eq!(boost_target(asked.maker.load(Ordering::Acquire), false), None);

        let first = queue.pop(2).unwrap();
        assert!(Arc::ptr_eq(&first, &asked));
        let mut raises = 0;
        assert!(
            boost_on_pop(&locks[2], &boosted[2], &first, || {
                raises += 1;
                true
            }),
            "raised at the pop"
        );
        assert_eq!(raises, 1);
        assert_eq!(boosted[2].load(Ordering::SeqCst), BOOST_RAISED);
        // The waiter's next look finds it raised already, and leaves it.
        assert_eq!(boost_target(first.maker.load(Ordering::Acquire), false), Some(2));
        assert!(!boost_maker_in(&first, &locks, &boosted, |_| panic!("raised already")));
        // Set back after it, as after a waiter's raise.
        assert_eq!(after_made(&locks[2], &boosted[2], Some(false)), None);
        assert_eq!(boosted[2].load(Ordering::SeqCst), BOOST_NONE);

        // One nothing asked for keeps the worker where it is.
        let second = queue.pop(1).unwrap();
        assert!(Arc::ptr_eq(&second, &unasked));
        assert!(!boost_on_pop(&locks[1], &boosted[1], &second, || panic!("not asked for")));
        assert_eq!(boosted[1].load(Ordering::SeqCst), BOOST_NONE);
    }

    /// The warm manifest passes a pipeline over for its blob (`warming`
    /// decided while nothing had asked for it); a draw that asks before it is
    /// released makes the release refuse, and the pipeline is made, not left
    /// unmade for the draw waiting for it.
    #[test]
    fn a_pipeline_the_manifest_passes_over_is_made_if_a_draw_asks_meanwhile() {
        let p = pending("pixel", "warm");
        let warming = p.needs_blob_only(false);
        assert!(warming);
        let skip = super::super::manifest::warm_decision(super::super::manifest::Mode::On, warming, true, true)
            == super::super::manifest::Warm::Skip;
        assert!(skip);
        // A draw asks after the decision ([`ready`]).
        p.asked.store(3, Ordering::Relaxed);
        let made = warm_or_make(
            skip,
            || panic!("passed over undescribed"),
            || p.release_if_unasked(false),
            || Some("host pipeline"),
        );
        assert_eq!(made, Some(Some("host pipeline")));
        assert!(!p.warmed.load(Ordering::Relaxed), "not released");

        // Nothing asked: released, nothing made.
        let q = pending("pixel", "warm unasked");
        let made = warm_or_make(true, || panic!("undescribed"), || q.release_if_unasked(false), || -> Option<&str> {
            panic!("not made")
        });
        assert_eq!(made, None);
        assert!(q.warmed.load(Ordering::Relaxed));
        assert_eq!(q.queue_state.load(Ordering::Relaxed), NOT_QUEUED);

        // Passed over for its blob on disk without the manifest: the same.
        let r = pending("pixel", "on disk");
        let made = warm_or_make(
            false,
            || {
                r.asked.store(4, Ordering::Relaxed);
                (None, true)
            },
            || r.release_if_unasked(false),
            || Some("host pipeline"),
        );
        assert_eq!(made, Some(Some("host pipeline")));
        // Made or refused without being passed over: as described.
        assert_eq!(warm_or_make(false, || (Some(1), false), || panic!("no release"), || panic!("no remake")), Some(Some(1)));
        assert_eq!(warm_or_make(false, || (None::<u8>, false), || panic!("no release"), || panic!("no remake")), Some(None));
    }

    /// A pipeline passed over counts as passed over (and as skipped by the
    /// manifest, if it was) only once released: refused because a draw asked
    /// meanwhile, it is made after all and counted by neither.
    #[test]
    fn a_pipeline_passed_over_is_counted_only_once_released() {
        for (skip, released, expected) in [
            (true, true, (true, true)),
            (false, true, (true, false)),
            (true, false, (false, false)),
            (false, false, (false, false)),
        ] {
            assert_eq!(passed_over_counted(skip, released), expected, "skip={skip} released={released}");
        }
        // Refused, then made: `warm_or_make` returns what it made, so
        // `Pending::make` never reaches the count.
        let p = pending("pixel", "refused then made");
        p.asked.store(1, Ordering::Relaxed);
        assert_eq!(warm_or_make(true, || panic!("undescribed"), || p.release_if_unasked(false), || Some(1)), Some(Some(1)));
    }

    /// One kept resident (the world's load, `HLE_KEEP_WORLD_LOAD`, or any
    /// other reason) is not made only for its blob, so the manifest never
    /// passes it over unless the commit guard clears retention.
    #[test]
    fn a_kept_pipeline_is_never_passed_over_by_the_manifest() {
        use super::super::manifest::{Mode, Warm, warm_decision};
        let p = pending("pixel", "world load");
        p.world.store(true, Ordering::Relaxed);
        let kept = kept_under_commit_guard(p.world.load(Ordering::Relaxed), false);
        assert!(!p.needs_blob_only(kept));
        for mode in [Mode::Off, Mode::On, Mode::Verify] {
            assert_eq!(warm_decision(mode, p.needs_blob_only(kept), true, true), Warm::Normal, "{mode:?}");
        }
        let under_pressure = kept_under_commit_guard(p.world.load(Ordering::Relaxed), true);
        assert!(p.needs_blob_only(under_pressure));
        assert_eq!(warm_decision(Mode::On, p.needs_blob_only(under_pressure), true, true), Warm::Skip);
    }

    #[test]
    fn a_popped_pipeline_names_its_worker_until_it_is_done() {
        let mut queue = Queue::new();
        let [v, c] = [pending("vertex", "v"), pending("compute", "c")];
        for p in [&v, &c] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        assert_eq!(v.maker.load(Ordering::Acquire), 0);
        let first = queue.pop(3).unwrap();
        assert!(Arc::ptr_eq(&first, &c));
        assert_eq!(c.maker.load(Ordering::Acquire), 4);
        assert_eq!(boost_target(c.maker.load(Ordering::Acquire), false), Some(3));
        {
            let _making = Making::new(&c.maker, worker_id(3));
        }
        assert_eq!(c.maker.load(Ordering::Acquire), 0);
        // Cleared on a panic out of `make` too.
        let second = queue.pop(0).unwrap();
        assert_eq!(second.maker.load(Ordering::Acquire), worker_id(0));
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _making = Making::new(&second.maker, worker_id(0));
            panic!("make failed");
        }));
        assert!(unwound.is_err());
        assert_eq!(v.maker.load(Ordering::Acquire), 0);
    }

    /// A worker that released its pipeline unasked ([`Pending::release_if_unasked`])
    /// can see it asked for, queued and taken by another worker before its
    /// own guard drops: the guard leaves the new worker's id, so a thread
    /// waiting for the pipeline raises the worker that makes it.
    #[test]
    fn a_departing_worker_clears_only_its_own_maker() {
        let mut queue = Queue::new();
        let p = pending("pixel", "released and taken again");
        assert_eq!(queue.push(&p, QUEUED), Some(true));
        let taken = queue.pop(2).unwrap();
        {
            let _making = Making::new(&taken.maker, worker_id(2));
            assert!(taken.release_if_unasked(false));
            taken.asked.store(5, Ordering::Relaxed);
            assert_eq!(queue.push(&taken, REQUESTED), Some(true));
            let again = queue.pop(5).unwrap();
            assert!(Arc::ptr_eq(&again, &taken));
        }
        assert_eq!(taken.maker.load(Ordering::Acquire), worker_id(5), "the successor's id is kept");
        assert_eq!(boost_target(taken.maker.load(Ordering::Acquire), false), Some(5));
        // The successor's own guard clears it.
        drop(Making::new(&taken.maker, worker_id(5)));
        assert_eq!(taken.maker.load(Ordering::Acquire), 0);
    }
}

#[cfg(test)]
mod leave_out_tests {
    use super::parse_leave_out;

    #[test]
    fn parses_prefixed_and_unprefixed_hashes_case_insensitively() {
        let (hashes, invalid) = parse_leave_out(Some(
            " 0xC10E7D95D8266D2A, 0X43FC2AF1F70920F1, c10e7d95d8266d2a, ",
        ));
        assert_eq!(hashes, [
            "c10e7d95d8266d2a",
            "43fc2af1f70920f1",
        ]);
        assert!(invalid.is_empty());
    }

    #[test]
    fn reports_non_hash_tokens_and_ignores_empty_entries() {
        let (hashes, invalid) = parse_leave_out(Some(" , all,not-a-hash,0x,1234, "));
        assert!(hashes.is_empty());
        assert_eq!(invalid, ["all", "not-a-hash", "0x", "1234"]);
        assert_eq!(parse_leave_out(None), (Vec::new(), Vec::new()));
        assert_eq!(parse_leave_out(Some(" , ")), (Vec::new(), Vec::new()));
    }
}
