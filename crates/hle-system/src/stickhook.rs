//! The view and the pad's stick, build 1.0.2.1 only (RVAs from the
//! preferred base `0x140000000`; the image's BLAKE3 hash is checked, and
//! the bytes of the calls hooked). Two switches, both off by default:
//!
//! - `HLE_LOOK_FRESH=1`: the view turns by the stick as it is when the
//!   title uses it. The title reads the pad at the start of a frame and
//!   turns the view with it later in the same frame, 13 to 20 ms measured
//!   in play, by when the stick has moved on. Here the pad is read again at
//!   that moment.
//! - `HLE_LOOK_START=<times>` or `now`: how fast the view gets to the speed
//!   the stick asks for, in times the title's own rise (its camera
//!   acceleration setting; a third of it while aiming), or at once.
//!
//! How the first works. The title has two look readers, the usual one
//! (`+98a6d0`) and a twin beside it while aiming (`+4232ca0`). Each asks one
//! routine for its two look axes and gets minus their values, which the
//! title then takes through its curves, speeds and start. An axis is the
//! stick after the pad's dead zone, times a scale the title gives it, and 0
//! while the title has it switched off (menus, the weapon wheel). When that
//! routine returns, the two values are made again from the stick as it is
//! now: the same dead zone, sign and scale, and only for axes that are
//! switched on at that moment. All the title does after stays its own.
//!
//! Which stick it is, and with which sign, is learned from the title's own
//! values: they must be exactly those of one stick of one of its pads, and
//! that stick's raw position exactly one of the last readings we gave the
//! title (`gameinput::fresh`). Anything else (the mouse, a wheel, another
//! dead zone, a script) is left as the title made it.
//!
//! How the second works. The view's speed is a value that climbs to the
//! stick's by a rise per second and never past it (`+a054b0`), so any rise
//! is safe. The title writes the rise anew each frame, just before the
//! hooked call that reads it.

use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

use hle_loader::callhook::{self, Regs};

use crate::modules::gameinput::Samples;
use crate::modules::gameinput::fresh::{self, Stick as Fresh};
use crate::vehicle::BUILD_1_0_2_1;

/// The calls that fill the look axes, and what they call: `rcx` the reader,
/// `rdx` room for the two values.
const READERS: [(usize, usize); 2] = [(0x0098_a711, 0x0098_ab40), (0x0423_2ce1, 0x0423_2f00)];
/// `look_pull`'s call (`+e4e3d0`) that moves the view's speed on: `rcx` is
/// the ramp, inside the look block; `[rcx + 0x68]` points at its rise.
const RAMP_CALL: usize = 0x00e4_e4fa;
const RAMP: usize = 0x00e4_e680;
const RAMP_IN_BLOCK: u64 = 0x340;
const RISE_IN_BLOCK: u64 = 0x70;

const PADS: usize = 4;
const PAD_SIZE: usize = 0x4b0;
/// The rise that gets the view to the stick's speed within any frame (per second).
const AT_ONCE: f32 = 1e4;
/// Look axes the title's cameras can ask for at once, with room to spare.
const MOST_LINKS: usize = 8;

/// Where the title keeps what the hooks read.
#[derive(Clone, Copy, Debug)]
struct Title {
    /// The player's controls, which hold while two counts agree (`+512ae0`).
    controls: usize,
    controls_hold: [usize; 2],
    /// How the look readers ask for an axis' value (`+98ab40` hands it on to
    /// `+4db86a0`).
    flags: usize,
    pads: usize,
    pad_vtable: u64,
}

impl Title {
    fn at(base: usize) -> Title {
        Title {
            controls: base + 0x0a02_cf08,
            controls_hold: [base + 0x0a02_cf10, base + 0x0a95_835c],
            flags: base + 0x0a9b_3f50,
            pads: base + 0x09ab_1ce0,
            pad_vtable: (base + 0x065f_1cc0) as u64,
        }
    }
}

/// A look axis as the title has it now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Axis {
    on: bool,
    scale: f32,
}

/// A stick of one of the title's pads: its position before and after the
/// dead zone, and the dead zone's inner and outer part.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Stick {
    raw: [f32; 2],
    out: [f32; 2],
    inner: f32,
    outer: f32,
}

/// The title's pads, each its left and right stick.
type Pads = [Option<[Stick; 2]>; PADS];

/// The stick a pair of look axes comes from, and the sign each value has it
/// with (0: not told yet).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Link {
    pad: usize,
    left: bool,
    sign: [f32; 2],
}

impl Link {
    fn stick(&self, pads: &Pads) -> Option<Stick> {
        pads[self.pad].map(|sticks| sticks[usize::from(!self.left)])
    }
}

/// What the title's two values are.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Values {
    /// Both axes are switched off.
    Off,
    Stick(Link),
    Other,
}

/// How a use of the look axes ended.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Use {
    /// The view got the stick's newer position: how much newer it is
    /// (microseconds) and how far the stick had gone (1: its whole throw).
    Fresh { newer_us: u64, moved: f32 },
    /// The stick asks for what the title had: it is where it was, or still
    /// inside the dead zone.
    Same,
    Off,
    /// The title has 0 with the look stick at rest, and no push has told yet
    /// that it is that one.
    Rest,
    /// Not a pad's stick.
    Other,
    /// A stick whose position no reading of ours has, or with a dead zone
    /// that is not the title's usual.
    Unknown,
    /// The title gets no input from the pad now.
    Held,
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-6
}

/// The title's dead zone (`+1fede0`): nothing up to `inner`, all of it
/// `outer` before the edge, even in between, the direction kept.
fn shape(raw: [f32; 2], inner: f32, outer: f32) -> [f32; 2] {
    let length = (raw[0] * raw[0] + raw[1] * raw[1]).sqrt();
    let room = 1.0 - (inner + outer);
    if length.is_nan() || length < inner || length == 0.0 || room == 0.0 {
        return [0.0; 2];
    }
    let k = ((length - inner) / room).clamp(0.0, 1.0) / length;
    [raw[0] * k, raw[1] * k]
}

impl Stick {
    /// Whether [`shape`] makes this stick's position after the dead zone
    /// from the one before it.
    fn has_our_shape(&self) -> bool {
        let ours = shape(self.raw, self.inner, self.outer);
        (0..2).all(|i| (ours[i] - self.out[i]).abs() <= 1e-4)
    }

    /// The signs that make the title's values `had` this stick's, if any
    /// do. An axis at rest tells nothing: it keeps the sign it is `known`
    /// with. With both at rest only the stick known before is meant.
    fn signs(&self, had: [f32; 2], axes: &[Axis; 2], known: Option<[f32; 2]>) -> Option<[f32; 2]> {
        let mut sign = known.unwrap_or_default();
        let mut told = known.is_some();
        for i in (0..2).filter(|&i| axes[i].on) {
            let value = self.out[i] * axes[i].scale;
            if same(had[i], 0.0) && same(value, 0.0) {
                continue;
            }
            sign[i] = if same(had[i], -value) {
                -1.0
            } else if same(had[i], value) {
                1.0
            } else {
                return None;
            };
            told = true;
        }
        told.then_some(sign)
    }
}

/// Whose the title's values `had` are; `before` is the stick these axes
/// came from last.
fn values(had: [f32; 2], axes: &[Axis; 2], pads: &Pads, before: Option<Link>) -> Values {
    if !axes.iter().any(|a| a.on) {
        return Values::Off;
    }
    let all = (0..PADS).flat_map(|pad| [(pad, false), (pad, true)]);
    for (pad, left) in before.map(|l| (l.pad, l.left)).into_iter().chain(all) {
        let link = Link { pad, left, sign: [0.0; 2] };
        let known = before.filter(|l| (l.pad, l.left) == (pad, left)).map(|l| l.sign);
        if let Some(sign) = link.stick(pads).and_then(|s| s.signs(had, axes, known)) {
            return Values::Stick(Link { sign, ..link });
        }
    }
    Values::Other
}

/// The title's values `had` with the stick of `link` at `raw` instead.
fn turned(had: [f32; 2], axes: &[Axis; 2], link: &Link, stick: &Stick, raw: [f32; 2]) -> [f32; 2] {
    let out = shape(raw, stick.inner, stick.outer);
    std::array::from_fn(|i| {
        let value = link.sign[i] * out[i] * axes[i].scale;
        if axes[i].on && link.sign[i] != 0.0 && value.is_finite() { value } else { had[i] }
    })
}

/// The stick each pair of look axes came from last, by the axes' numbers.
#[derive(Default)]
struct Links(Vec<([i32; 2], Link)>);

impl Links {
    fn get(&self, axes: [i32; 2]) -> Option<Link> {
        self.0.iter().find(|(a, _)| *a == axes).map(|(_, link)| *link)
    }

    fn set(&mut self, axes: [i32; 2], link: Option<Link>) {
        let at = self.0.iter().position(|(a, _)| *a == axes);
        match (at, link) {
            (Some(i), Some(link)) => self.0[i].1 = link,
            (Some(i), None) => {
                self.0.swap_remove(i);
            }
            (None, Some(link)) => {
                if self.0.len() == MOST_LINKS {
                    self.0.remove(0);
                }
                self.0.push((axes, link));
            }
            (None, None) => {}
        }
    }
}

static LINKS: Mutex<Links> = Mutex::new(Links(Vec::new()));

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

/// # Safety
/// `at` is readable for a `T`.
unsafe fn read<T: Copy>(at: usize) -> T {
    // SAFETY: the caller's promise.
    unsafe { (at as *const T).read_unaligned() }
}

/// The two look axes `reader` asks for, by number, as the title has them
/// now: the same steps as `+98ab40` takes (`+512ae0` the controls, `+501bdd0`
/// an action by its number, `+501bc50` its values, `+4db86a0` on or off).
/// `None` when there are no controls, or their values come without signs.
///
/// # Safety
/// `title` is the running title's, and `reader` the look reader whose call
/// of `+98ab40` (or its twin) just returned on this thread.
unsafe fn look_axes(title: &Title, reader: u64) -> Option<([i32; 2], [Axis; 2])> {
    // SAFETY: what the title itself just read, on this thread; pointers are
    // checked before they are read through.
    unsafe {
        if read::<u32>(title.controls_hold[0]) != read::<u32>(title.controls_hold[1]) {
            return None;
        }
        let controls = read::<u64>(title.controls);
        let camera = read::<u64>(reader as usize + 0x48);
        let flags = read::<u32>(title.flags);
        if !ptr_ok(controls) || !ptr_ok(camera) || flags & 0x20 != 0 {
            return None;
        }
        let (controls, camera) = (controls as usize, camera as usize);
        let table = read::<u64>(controls + 0x308);
        let turn = read::<u8>(controls + 0x2a45);
        let numbers = [read::<i32>(camera + 0x30), read::<i32>(camera + 0x34)];
        let axes = numbers.map(|number| {
            let place = (controls + 0x2a50).wrapping_add_signed(number as isize * 4);
            let (index, its_turn) = (read::<u16>(place), read::<u8>(place + 2));
            let there = index != 0 && its_turn != 0 && its_turn == turn && ptr_ok(table);
            let entry = table as usize + usize::from(index) * 0x160;
            // An action that is not there is 0 to the title, whatever the
            // stick: it takes an empty one in its place, which is switched
            // off (`+99ff490`).
            if !there || read::<u8>(entry + 0x158) & 2 == 0 {
                return Axis::default();
            }
            let action = entry + 0xd0;
            let on = flags & 8 != 0
                || (read::<u8>(action + 0x46) ^ 1) & read::<u8>(action + 0x45) != 0
                || read::<u32>(action + 0x48) & flags & 0x10 != 0;
            Axis { on, scale: read::<f32>(action + 0x40) }
        });
        Some((numbers, axes))
    }
}

/// The sticks of the title's pads.
///
/// # Safety
/// `title` is the running title's.
unsafe fn pads(title: &Title) -> Pads {
    std::array::from_fn(|i| {
        let pad = title.pads + i * PAD_SIZE;
        // SAFETY: the title's four pads stand in its image from its start to its end.
        unsafe {
            if read::<u64>(pad) != title.pad_vtable {
                return None;
            }
            // (The player's own dead zone where there is one, `+1fed40`.)
            let zone = |own: usize, usual: usize| {
                let own = read::<f32>(pad + own);
                if own >= 0.0 { own } else { read::<f32>(pad + usual) }
            };
            Some([
                Stick {
                    raw: read(pad + 0x498),
                    out: read(pad + 0x38),
                    inner: zone(0x470, 0x120),
                    outer: zone(0x478, 0x1d0),
                },
                Stick {
                    raw: read(pad + 0x4a0),
                    out: read(pad + 0x40),
                    inner: zone(0x474, 0x1b4),
                    outer: zone(0x47c, 0x1e4),
                },
            ])
        }
    })
}

/// Makes the two look values at `out` again from the stick as it is now.
/// `slot_of` names the host slot of a stick by its position
/// ([`fresh::slot_of`]), `stick_now` reads it ([`fresh::stick_now`]).
///
/// # Safety
/// As [`look_axes`]; `out` is the room that call filled.
unsafe fn turn(
    title: &Title,
    reader: u64,
    out: u64,
    links: &Mutex<Links>,
    slot_of: impl Fn([f32; 2], bool, usize) -> Option<usize>,
    stick_now: impl Fn(usize, bool) -> Option<Fresh>,
) -> Use {
    let out = out as *mut [f32; 2];
    // SAFETY: the caller's promise.
    let (had, axes, pads) = unsafe { (out.read_unaligned(), look_axes(title, reader), pads(title)) };
    let Some((numbers, axes)) = axes else {
        return Use::Off;
    };
    let before = lock(links).get(numbers);
    let link = match values(had, &axes, &pads, before) {
        Values::Off => return Use::Off,
        Values::Stick(link) => link,
        Values::Other => {
            lock(links).set(numbers, None);
            let at_rest = (0..2).all(|i| !axes[i].on || same(had[i], 0.0))
                && pads.iter().flatten().all(|[_, right]| right.out == [0.0; 2]);
            return if at_rest { Use::Rest } else { Use::Other };
        }
    };
    if before != Some(link) {
        lock(links).set(numbers, Some(link));
    }
    let Some(stick) = link.stick(&pads).filter(Stick::has_our_shape) else {
        return Use::Unknown;
    };
    let Some(slot) = slot_of(stick.raw, link.left, link.pad) else {
        return Use::Unknown;
    };
    let Some(now) = stick_now(slot, link.left) else {
        return Use::Held;
    };
    let new = turned(had, &axes, &link, &stick, now.raw);
    if now.raw == stick.raw || (0..2).all(|i| same(new[i], had[i])) {
        return Use::Same;
    }
    // SAFETY: the caller's promise.
    unsafe { out.write_unaligned(new) };
    let moved = (now.raw[0] - stick.raw[0]).hypot(now.raw[1] - stick.raw[1]);
    Use::Fresh { newer_us: now.newer_us, moved }
}

static TITLE: OnceLock<Title> = OnceLock::new();
static AFTER: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Calls that fill the look axes under way on this thread: `(real_ret, reader, out)`.
    static CALLS: RefCell<Vec<(u64, u64, u64)>> = const { RefCell::new(Vec::new()) };
}

/// Before a call that fills the look axes: its return is taken, so that
/// [`axes_returned`] finds them filled.
unsafe extern "C" fn axes_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers and stack return slot.
    let regs = unsafe { &mut *regs };
    if !ptr_ok(regs.rcx) || !ptr_ok(regs.rdx) {
        return;
    }
    CALLS.with(|c| c.borrow_mut().push((regs.ret, regs.rcx, regs.rdx)));
    regs.ret = AFTER.load(Ordering::Relaxed) as u64;
}

unsafe extern "C" fn axes_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, reader, out)) = CALLS.with(|c| c.borrow_mut().pop()) else {
        crate::hook_return_lost("the fresh stick's hook (stickhook)");
    };
    // SAFETY: `after_code`'s return-address slot on the stack.
    unsafe { *slot = ret };
    let _ = std::panic::catch_unwind(|| {
        let Some(title) = TITLE.get() else { return };
        let asked = Instant::now();
        // SAFETY: the title's own call, just returned on this thread.
        let end = unsafe { turn(title, reader, out, &LINKS, fresh::slot_of, fresh::stick_now) };
        counted(|t| t.axes(end, asked.elapsed()));
    });
}

/// How fast the view gets to the speed the stick asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Start {
    /// Times the title's own rise.
    Times(f32),
    Now,
}

impl Start {
    /// `HLE_LOOK_START`'s value; `None`: as the title has it (unset, empty,
    /// `0` or `1`). The error is a value that means nothing here.
    fn parse(value: Option<&str>) -> Result<Option<Start>, &str> {
        let value = value.unwrap_or_default().trim();
        if value.is_empty() {
            return Ok(None);
        }
        if value.eq_ignore_ascii_case("now") {
            return Ok(Some(Start::Now));
        }
        match value.replace(',', ".").parse::<f32>() {
            Ok(times) if times == 0.0 || times == 1.0 => Ok(None),
            Ok(times) if times > 1.0 && times <= 20.0 => Ok(Some(Start::Times(times))),
            _ => Err(value),
        }
    }

    fn rise(self, own: f32) -> f32 {
        match self {
            Start::Times(times) => own * times,
            Start::Now => own.max(AT_ONCE),
        }
    }
}

impl std::fmt::Display for Start {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Start::Times(times) => write!(f, "x{times}"),
            Start::Now => f.write_str("now"),
        }
    }
}

static START: OnceLock<Start> = OnceLock::new();

/// Before `look_pull` moves the view's speed on: the rise it wrote for this
/// frame is made faster.
unsafe extern "C" fn ramp_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers.
    let ramp = unsafe { (*regs).rcx };
    let Some(start) = START.get() else { return };
    // SAFETY: `look_pull`'s own argument, at its own call.
    if let Some(own) = unsafe { raise(ramp, *start) } {
        counted(|t| t.start(own));
    }
}

/// Makes the rise of the ramp at `ramp` faster; what it was. Left alone
/// when it is not where `look_pull` writes it each frame.
///
/// # Safety
/// `ramp` is the ramp of a look block (`+340h` in it) or no pointer.
unsafe fn raise(ramp: u64, start: Start) -> Option<f32> {
    let block = ramp.wrapping_sub(RAMP_IN_BLOCK);
    if !ptr_ok(ramp) || !ptr_ok(block) {
        return None;
    }
    // SAFETY: the caller's look block.
    unsafe {
        if read::<u64>(ramp as usize + 0x68) != block + RISE_IN_BLOCK {
            return None;
        }
        let rise = (block + RISE_IN_BLOCK) as *mut f32;
        let own = rise.read_unaligned();
        if !own.is_finite() || own <= 0.0 {
            return None;
        }
        rise.write_unaligned(start.rise(own));
        Some(own)
    }
}

/// What the trial lines count since the last ones (`HLE_TRIAL_LOG=1`).
#[derive(Default)]
struct Trial {
    /// The frame of the last line.
    frame: u64,
    uses: u64,
    same: u64,
    off: u64,
    rest: u64,
    other: u64,
    unknown: u64,
    held: u64,
    /// Uses that got a newer position: how much newer (microseconds), and
    /// how far the stick had gone (percent of its throw).
    newer: Samples,
    moved: Samples,
    /// What a use took, the read of the host in it.
    took: Samples,
    /// Uses with a faster start, and the title's own rises in them.
    starts: u64,
    rises: Option<(f32, f32)>,
}

static TRIAL: Mutex<Option<Trial>> = Mutex::new(None);

fn counted(count: impl FnOnce(&mut Trial)) {
    if hle_core::logging::trial_log() {
        count(lock(&TRIAL).get_or_insert_default());
    }
}

impl Trial {
    fn axes(&mut self, end: Use, took: std::time::Duration) {
        self.uses += 1;
        self.took.add_duration(took);
        match end {
            Use::Fresh { newer_us, moved } => {
                self.newer.add(newer_us);
                self.moved.add((moved * 100.0).round() as u64);
            }
            Use::Same => self.same += 1,
            Use::Off => self.off += 1,
            Use::Rest => self.rest += 1,
            Use::Other => self.other += 1,
            Use::Unknown => self.unknown += 1,
            Use::Held => self.held += 1,
        }
    }

    fn start(&mut self, own: f32) {
        self.starts += 1;
        let (low, high) = self.rises.unwrap_or((own, own));
        self.rises = Some((low.min(own), high.max(own)));
    }

    fn lines(&mut self, frame: u64) -> Vec<String> {
        let frames = frame.saturating_sub(self.frame);
        let mut lines = Vec::new();
        if self.uses != 0 {
            lines.push(format!(
                "the view's stick read when it is used (HLE_LOOK_FRESH): {} uses over {frames} frames: {} got a newer \
                 position, {} ms newer (median/worst) and {} % of the throw away; {} had nothing to change; left to \
                 the title: {} with the look axes off, {} at rest with the stick not known yet, {} not a pad's stick, \
                 {} a stick our readings do not have, {} with the input held; {} ms each",
                self.uses,
                self.newer.count(),
                self.newer.ms(),
                self.moved.plain(),
                self.same,
                self.off,
                self.rest,
                self.other,
                self.unknown,
                self.held,
                self.took.ms(),
            ));
        }
        if let Some((low, high)) = self.rises {
            lines.push(format!(
                "the view's start (HLE_LOOK_START {}): {} uses over {frames} frames, the title's own rise {low:.1} to \
                 {high:.1} a second",
                START.get().map(Start::to_string).unwrap_or_default(),
                self.starts,
            ));
        }
        *self = Trial { frame, ..Trial::default() };
        lines
    }
}

/// The trial's lines (`hle_gpu::on_every_report`).
fn report() {
    let lines = lock(&TRIAL).get_or_insert_default().lines(hle_gpu::frame::current());
    for line in lines {
        tracing::info!("{line}");
    }
}

/// Places the hooks the environment asks for, if the image is build 1.0.2.1
/// (`blake3_hex`).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let asked = |name: &str| std::env::var(name).ok();
    let fresh = asked("HLE_LOOK_FRESH").is_some_and(|v| v.trim() == "1");
    let start = asked("HLE_LOOK_START");
    let start = Start::parse(start.as_deref()).unwrap_or_else(|value| {
        tracing::warn!(value, "invalid HLE_LOOK_START; the view starts to turn as the title has it");
        None
    });
    if !fresh && start.is_none() {
        return;
    }
    if !blake3_hex.to_ascii_lowercase().starts_with(BUILD_1_0_2_1) {
        tracing::warn!("the view's stick: not for this build, the title turns the view as it does");
        return;
    }
    if fresh {
        // SAFETY: the caller's promise.
        unsafe { install_fresh(base) };
    }
    if let Some(start) = start {
        let _ = START.set(start);
        // SAFETY: the caller's promise; `redirect_call` checks the 5 bytes
        // are that call before it writes anything.
        match unsafe { callhook::redirect_call(base + RAMP_CALL, base + RAMP, ramp_entered) } {
            Ok(()) => tracing::info!(%start, "the view starts to turn faster (HLE_LOOK_START)"),
            Err(e) => tracing::warn!(error = %e, "the view starts to turn as the title has it: hook not placed"),
        }
    }
    if hle_core::logging::trial_log() {
        hle_gpu::on_every_report(report);
    }
}

/// # Safety
/// As [`install`].
unsafe fn install_fresh(base: usize) {
    let stub = match callhook::after_stub(axes_returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!(error = %e, "the view's stick: as the title read it (after_stub failed)");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    let _ = TITLE.set(Title::at(base));
    for (site, target) in READERS {
        // SAFETY: the caller's promise; `redirect_call` checks the 5 bytes
        // are that call before it writes anything.
        match unsafe { callhook::redirect_call(base + site, base + target, axes_entered) } {
            Ok(()) => tracing::info!(
                site = format_args!("+{site:x}"),
                "the view's stick is read when it is used (HLE_LOOK_FRESH=1)"
            ),
            Err(e) => tracing::warn!(
                site = format_args!("+{site:x}"),
                error = %e,
                "the view's stick: as the title read it, hook not placed"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Axis = Axis { on: true, scale: 1.0 };
    const OFF: Axis = Axis { on: false, scale: 1.0 };

    fn stick(raw: [f32; 2]) -> Stick {
        Stick { raw, out: shape(raw, 0.206, 0.0), inner: 0.206, outer: 0.0 }
    }

    /// One pad: its left and right stick at these raw positions.
    fn one_pad(left: [f32; 2], right: [f32; 2]) -> Pads {
        [Some([stick(left), stick(right)]), None, None, None]
    }

    fn minus(v: [f32; 2]) -> [f32; 2] {
        v.map(|v| -v)
    }

    #[test]
    fn the_dead_zone_is_the_titles() {
        // Read from the running title: raw stick, its two dead zones, and
        // what the title made of it.
        assert_eq!(shape([-0.011_658, -0.008_454], 0.206, 0.0), [0.0; 2]);
        let full = shape([1.0, 0.0], 0.206, 0.0);
        assert!(same(full[0], 1.0) && full[1] == 0.0);
        let half = shape([0.0, 0.603], 0.206, 0.0);
        assert!(half[0] == 0.0 && same(half[1], 0.5), "{half:?}");
        // The direction stays, a corner past the edge is cut to it.
        let corner = shape([0.9, -0.9], 0.206, 0.0);
        assert!(same(corner[0], -corner[1]) && same(corner[0].hypot(corner[1]), 1.0));
        // An outer part: all of it before the edge.
        assert!(same(shape([0.9, 0.0], 0.1, 0.1)[0], 1.0));
        assert_eq!(shape([0.0, 0.0], 0.0, 0.0), [0.0; 2]);
        assert_eq!(shape([f32::NAN, 0.0], 0.2, 0.0), [0.0; 2]);
        assert_eq!(shape([0.5, 0.0], 0.5, 0.5), [0.0; 2]);
    }

    #[test]
    fn the_titles_values_name_their_stick_and_signs() {
        let pads = one_pad([0.0, -0.9], [0.7, 0.4]);
        let right = pads[0].unwrap()[1].out;
        let left = pads[0].unwrap()[0].out;
        assert_eq!(
            values(minus(right), &[ON, ON], &pads, None),
            Values::Stick(Link { pad: 0, left: false, sign: [-1.0, -1.0] })
        );
        // The up and down of the view turned over in the title's settings.
        assert_eq!(
            values([-right[0], right[1]], &[ON, ON], &pads, None),
            Values::Stick(Link { pad: 0, left: false, sign: [-1.0, 1.0] })
        );
        // The sticks swapped: the left one, whose sideways axis is at rest.
        assert_eq!(
            values(minus(left), &[ON, ON], &pads, None),
            Values::Stick(Link { pad: 0, left: true, sign: [0.0, -1.0] })
        );
        // A scale the title gives an axis.
        let half = Axis { on: true, scale: 0.5 };
        assert_eq!(
            values([-0.5 * right[0], -right[1]], &[half, ON], &pads, None),
            Values::Stick(Link { pad: 0, left: false, sign: [-1.0, -1.0] })
        );
        // Neither stick's (the mouse), or a pad's that is not there.
        assert_eq!(values([0.3, 0.1], &[ON, ON], &pads, None), Values::Other);
        assert_eq!(values(minus(right), &[ON, ON], &[None; PADS], None), Values::Other);
        assert_eq!(values([f32::NAN, 0.0], &[ON, ON], &pads, None), Values::Other);
    }

    #[test]
    fn at_rest_only_the_stick_known_before_is_meant() {
        let rest = one_pad([0.0, 0.0], [0.01, 0.0]);
        let known = Link { pad: 0, left: false, sign: [-1.0, 1.0] };
        assert_eq!(values([-0.0, 0.0], &[ON, ON], &rest, Some(known)), Values::Stick(known));
        assert_eq!(values([-0.0, 0.0], &[ON, ON], &rest, None), Values::Other);
        // The title has zeros while the stick is not at rest: not its value.
        let pushed = one_pad([0.0, 0.0], [0.9, 0.0]);
        assert_eq!(values([0.0, 0.0], &[ON, ON], &pushed, Some(known)), Values::Other);
        // Switched off: says nothing about the stick, whatever it does.
        assert_eq!(values([0.0, 0.0], &[OFF, OFF], &pushed, Some(known)), Values::Off);
        // One axis off: only the other counts.
        let out = pushed[0].unwrap()[1].out;
        assert_eq!(values([-out[0], 0.0], &[ON, OFF], &pushed, Some(known)), Values::Stick(known));
        // The other stick took over.
        let other = one_pad([0.9, 0.0], [0.0, 0.0]);
        assert_eq!(
            values([-other[0].unwrap()[0].out[0], 0.0], &[ON, ON], &other, Some(known)),
            Values::Stick(Link { pad: 0, left: true, sign: [-1.0, 0.0] })
        );
    }

    #[test]
    fn the_new_values_are_those_the_title_would_have_made() {
        let was = stick([0.4, 0.0]);
        let link = Link { pad: 0, left: false, sign: [-1.0, 1.0] };
        let raw = [0.8, -0.3];
        let out = shape(raw, 0.206, 0.0);
        let had = minus(was.out);
        assert_eq!(turned(had, &[ON, ON], &link, &was, raw), [-out[0], out[1]]);
        // An axis that is off, or whose sign nothing told yet, stays.
        assert_eq!(turned(had, &[ON, OFF], &link, &was, raw), [-out[0], had[1]]);
        let half_told = Link { sign: [-1.0, 0.0], ..link };
        assert_eq!(turned(had, &[ON, ON], &half_told, &was, raw), [-out[0], had[1]]);
        let scaled = Axis { on: true, scale: 0.5 };
        assert_eq!(turned(had, &[scaled, ON], &link, &was, raw), [-out[0] * 0.5, out[1]]);
        // Let go: the title's own zero.
        let at_rest = turned(had, &[ON, ON], &link, &was, [0.01, 0.0]);
        assert!(at_rest[0] == 0.0 && at_rest[1] == 0.0);
    }

    #[test]
    fn links_are_kept_per_axes_and_few() {
        let link = |pad| Link { pad, left: false, sign: [-1.0; 2] };
        let mut links = Links::default();
        links.set([1, 2], Some(link(0)));
        links.set([3, 4], Some(link(1)));
        links.set([1, 2], Some(link(2)));
        assert_eq!((links.get([1, 2]), links.get([3, 4])), (Some(link(2)), Some(link(1))));
        links.set([1, 2], None);
        links.set([9, 9], None);
        assert_eq!((links.get([1, 2]), links.get([3, 4])), (None, Some(link(1))));
        for i in 10..30 {
            links.set([i, i], Some(link(0)));
        }
        assert_eq!(links.0.len(), MOST_LINKS);
        assert_eq!((links.get([3, 4]), links.get([29, 29])), (None, Some(link(0))));
    }

    /// The title's data the hooks read, in memory of the test's own.
    struct Fake {
        statics: Vec<u64>,
        controls: Vec<u64>,
        camera: Vec<u64>,
        reader: Vec<u64>,
        table: Vec<u64>,
        pads: Vec<u64>,
    }

    fn put<T>(to: &mut [u64], at: usize, value: T) {
        assert!(at + size_of::<T>() <= size_of_val(to));
        // SAFETY: inside `to`, checked.
        unsafe { to.as_mut_ptr().cast::<u8>().add(at).cast::<T>().write_unaligned(value) };
    }

    fn address(of: &[u64]) -> usize {
        of.as_ptr() as usize
    }

    impl Fake {
        /// Controls whose look axes are the actions 5 and 6, both on, and
        /// one pad at rest.
        fn new() -> Fake {
            let mut f = Fake {
                statics: vec![0; 0x100],
                controls: vec![0; 0x600],
                camera: vec![0; 0x10],
                reader: vec![0; 0x40],
                table: vec![0; 0x200],
                pads: vec![0; PADS * PAD_SIZE / 8],
            };
            let (controls, camera, table) = (address(&f.controls), address(&f.camera), address(&f.table));
            // The controls' two counts agree; how values are asked for.
            put(&mut f.statics, 0, controls as u64);
            put(&mut f.statics, 8, 7u32);
            put(&mut f.statics, 12, 7u32);
            put(&mut f.statics, 16, 1u32);
            put(&mut f.reader, 0x48, camera as u64);
            put(&mut f.camera, 0x30, 5i32);
            put(&mut f.camera, 0x34, 6i32);
            put(&mut f.controls, 0x308, table as u64);
            put(&mut f.controls, 0x2a45, 3u8);
            for (number, index) in [(5, 1u16), (6, 2)] {
                put(&mut f.controls, 0x2a50 + number * 4, index);
                put(&mut f.controls, 0x2a52 + number * 4, 3u8);
                let entry = usize::from(index) * 0x160;
                put(&mut f.table, entry + 0x158, 2u8);
                put(&mut f.table, entry + 0xd0 + 0x40, 1.0f32);
                put(&mut f.table, entry + 0xd0 + 0x45, 1u8);
            }
            put(&mut f.pads, 0, 0x55u64);
            for zone in [0x470, 0x474] {
                put(&mut f.pads, zone, 0.206f32);
            }
            f
        }

        fn title(&self) -> Title {
            let statics = address(&self.statics);
            Title {
                controls: statics,
                controls_hold: [statics + 8, statics + 12],
                flags: statics + 16,
                pads: address(&self.pads),
                pad_vtable: 0x55,
            }
        }

        fn action(&mut self, index: usize, at: usize, value: u8) {
            put(&mut self.table, index * 0x160 + 0xd0 + at, value);
        }

        /// The right stick at `raw`, as the title's own read of the pad
        /// leaves it.
        fn push(&mut self, raw: [f32; 2]) -> [f32; 2] {
            let out = shape(raw, 0.206, 0.0);
            put(&mut self.pads, 0x4a0, raw);
            put(&mut self.pads, 0x40, out);
            out
        }

        fn axes(&self) -> Option<([i32; 2], [Axis; 2])> {
            // SAFETY: the test's own memory, laid out as the title's.
            unsafe { look_axes(&self.title(), address(&self.reader) as u64) }
        }

        /// A use of the look axes with the title's values `had`, the stick
        /// now at `now`: what it was, and the values after it.
        fn turn(&self, links: &Mutex<Links>, had: [f32; 2], now: Option<[f32; 2]>) -> (Use, [f32; 2]) {
            let mut out = had;
            // SAFETY: as above; `out` is room for the two values.
            let end = unsafe {
                turn(
                    &self.title(),
                    address(&self.reader) as u64,
                    (&raw mut out) as u64,
                    links,
                    |raw, left, first| (raw != [0.5, 0.5]).then_some(first + usize::from(left)),
                    |slot, _| now.map(|raw| Fresh { raw, newer_us: 17_000 + slot as u64 }),
                )
            };
            (end, out)
        }
    }

    #[test]
    fn an_axis_is_on_when_the_title_would_let_its_value_through() {
        let mut f = Fake::new();
        assert_eq!(f.axes(), Some(([5, 6], [ON, ON])));
        // Switched off, or held off, for the moment.
        f.action(1, 0x45, 0);
        f.action(2, 0x46, 1);
        assert_eq!(f.axes(), Some(([5, 6], [OFF, OFF])));
        // Asked for whatever is switched off.
        put(&mut f.statics, 16, 8u32);
        assert_eq!(f.axes(), Some(([5, 6], [ON, ON])));
        put(&mut f.statics, 16, 0x10u32);
        put(&mut f.table, 0x160 + 0xd0 + 0x48, 0x10u32);
        assert_eq!(f.axes(), Some(([5, 6], [ON, OFF])));
        put(&mut f.table, 2 * 0x160 + 0xd0 + 0x40, 0.25f32);
        assert_eq!(f.axes().unwrap().1[1], Axis { on: false, scale: 0.25 });
        // Values without their sign: nothing to learn from.
        put(&mut f.statics, 16, 0x20u32);
        assert_eq!(f.axes(), None);
    }

    #[test]
    fn an_action_that_is_not_there_follows_no_stick() {
        let mut f = Fake::new();
        // An entry of an earlier turn, one never set, one not in use.
        put(&mut f.controls, 0x2a52 + 5 * 4, 2u8);
        put(&mut f.controls, 0x2a50 + 6 * 4, 0u16);
        assert_eq!(f.axes().unwrap().1, [Axis::default(); 2]);
        let mut f = Fake::new();
        put(&mut f.table, 0x160 + 0x158, 1u8);
        assert_eq!(f.axes().unwrap().1, [Axis::default(), ON]);
        // No controls now.
        put(&mut f.statics, 12, 8u32);
        assert_eq!(f.axes(), None);
        put(&mut f.statics, 12, 7u32);
        put(&mut f.statics, 0, 0u64);
        assert_eq!(f.axes(), None);
    }

    #[test]
    fn the_sticks_are_read_with_the_players_dead_zone_or_the_usual_one() {
        let mut f = Fake::new();
        f.push([0.7, -0.2]);
        put(&mut f.pads, 0x498, [0.1f32, 0.9]);
        put(&mut f.pads, 0x470, -1.0f32);
        put(&mut f.pads, 0x120, 0.25f32);
        put(&mut f.pads, 0x47c, 0.05f32);
        // SAFETY: the test's own memory, laid out as the title's.
        let pads = unsafe { pads(&f.title()) };
        assert_eq!(pads[1..], [None, None, None]);
        let [left, right] = pads[0].unwrap();
        assert_eq!((left.raw, left.inner, left.outer), ([0.1, 0.9], 0.25, 0.0));
        assert_eq!((right.raw, right.inner, right.outer), ([0.7, -0.2], 0.206, 0.05));
        assert_eq!(right.out, shape([0.7, -0.2], 0.206, 0.0));
        // The outer part changed after the title made its value: not ours.
        assert!(!right.has_our_shape());
        assert!(Stick { outer: 0.0, ..right }.has_our_shape());
    }

    #[test]
    fn a_push_a_release_and_a_new_push_reach_the_view_as_they_are_now() {
        let mut f = Fake::new();
        let links = Mutex::new(Links::default());
        // Nothing known yet: the title's zeros stay.
        assert_eq!(f.turn(&links, [-0.0; 2], Some([0.9, 0.0])), (Use::Rest, [0.0; 2]));
        // The first push names the stick, and is already the newer one.
        let out = f.push([0.5, 0.1]);
        let now = shape([0.9, 0.2], 0.206, 0.0);
        let (end, view) = f.turn(&links, minus(out), Some([0.9, 0.2]));
        assert_eq!(view, minus(now));
        let Use::Fresh { newer_us, moved } = end else { panic!("{end:?}") };
        assert_eq!(newer_us, 17_000);
        assert!((moved - 0.4f32.hypot(0.1)).abs() < 1e-6);
        // Where it was: nothing written.
        assert_eq!(f.turn(&links, minus(out), Some([0.5, 0.1])), (Use::Same, minus(out)));
        // Let go since the title's read.
        let (end, view) = f.turn(&links, minus(out), Some([0.01, 0.0]));
        assert!(matches!(end, Use::Fresh { .. }));
        assert!(view[0] == 0.0 && view[1] == 0.0);
        // At rest, and no two reads quite the same: nothing to change.
        f.push([0.01, 0.0]);
        assert_eq!(f.turn(&links, [-0.0; 2], Some([0.02, -0.01])), (Use::Same, [0.0; 2]));
        // At rest for the title, pushed since: the view starts now.
        let (_, view) = f.turn(&links, [-0.0; 2], Some([-0.9, 0.0]));
        assert_eq!(view[0], -shape([-0.9, 0.0], 0.206, 0.0)[0]);
        // The same with the axes off (the weapon wheel): the view stays.
        f.action(1, 0x46, 1);
        f.action(2, 0x46, 1);
        assert_eq!(f.turn(&links, [0.0; 2], Some([-0.9, 0.0])), (Use::Off, [0.0; 2]));
        // On again, the stick is still known.
        f.action(1, 0x46, 0);
        f.action(2, 0x46, 0);
        assert!(matches!(f.turn(&links, [0.0; 2], Some([-0.9, 0.0])).0, Use::Fresh { .. }));
    }

    #[test]
    fn what_is_not_a_known_stick_stays_as_the_title_made_it() {
        let mut f = Fake::new();
        let links = Mutex::new(Links::default());
        let out = f.push([0.8, 0.0]);
        assert!(matches!(f.turn(&links, minus(out), Some([0.9, 0.0])).0, Use::Fresh { .. }));
        // The title gets no input: our menu is open.
        assert_eq!(f.turn(&links, minus(out), None), (Use::Held, minus(out)));
        // The mouse's value: left alone, and the stick is no longer known.
        assert_eq!(f.turn(&links, [0.123, 0.0], Some([0.9, 0.0])), (Use::Other, [0.123, 0.0]));
        assert_eq!(lock(&links).get([5, 6]), None);
        // A position we never gave the title.
        let out = f.push([0.5, 0.5]);
        assert_eq!(f.turn(&links, minus(out), Some([0.9, 0.0])), (Use::Unknown, minus(out)));
        // Pushed, and 0 for the title all the same: its own doing.
        assert_eq!(f.turn(&links, [0.0; 2], Some([0.9, 0.0])), (Use::Other, [0.0; 2]));
    }

    #[test]
    fn the_hooked_call_returns_where_it_was_going() {
        AFTER.store(0x7000, Ordering::Relaxed);
        let mut regs = Regs { r11: 0, r10: 0, r9: 0, r8: 0, rdx: 0x20_0000, rcx: 0x10_0000, rax: 0, flags: 0, ret: 0x1234 };
        // SAFETY: registers of the test's own; no title is set, so the
        // pointers are only kept.
        unsafe { axes_entered(&mut regs) };
        assert_eq!(regs.ret, 0x7000);
        let mut slot = 0u64;
        // SAFETY: as above.
        unsafe { axes_returned(0, &mut slot) };
        assert_eq!(slot, 0x1234);
        // No pointer in the arguments: the call is left alone.
        regs = Regs { rdx: 0, ret: 0x1234, ..regs };
        // SAFETY: as above.
        unsafe { axes_entered(&mut regs) };
        assert_eq!(regs.ret, 0x1234);
        assert!(CALLS.with(|c| c.borrow().is_empty()));
    }

    #[test]
    fn the_start_is_the_titles_unless_asked_faster() {
        for as_the_title in [None, Some(""), Some(" "), Some("0"), Some("1"), Some("1.0")] {
            assert_eq!(Start::parse(as_the_title), Ok(None), "{as_the_title:?}");
        }
        for wrong in ["-3", "0.5", "21", "fast", "nan", "inf", "x3"] {
            assert_eq!(Start::parse(Some(wrong)), Err(wrong));
        }
        assert_eq!(Start::parse(Some(" 3 ")), Ok(Some(Start::Times(3.0))));
        assert_eq!(Start::parse(Some("1.5")), Ok(Some(Start::Times(1.5))));
        assert_eq!(Start::parse(Some("3,5")), Ok(Some(Start::Times(3.5))));
        assert_eq!(Start::parse(Some("NOW")), Ok(Some(Start::Now)));
        assert_eq!(Start::Times(3.0).rise(4.6), 4.6 * 3.0);
        assert_eq!(Start::Now.rise(4.6), AT_ONCE);
        assert_eq!([Start::Times(3.0), Start::Times(1.5), Start::Now].map(|s| s.to_string()), ["x3", "x1.5", "now"]);
    }

    #[test]
    fn only_the_rise_of_this_frame_is_changed() {
        let mut block = vec![0u64; 0x100];
        let at = address(&block) as u64;
        let ramp = at + RAMP_IN_BLOCK;
        put(&mut block, 0x340 + 0x68, at + 0x70);
        put(&mut block, 0x70, [4.6f32, 12.0]);
        let rise = |block: &[u64]| {
            // SAFETY: inside the block.
            unsafe { read::<[f32; 2]>(address(block) + 0x70) }
        };
        // SAFETY: the test's own block.
        assert_eq!(unsafe { raise(ramp, Start::Times(3.0)) }, Some(4.6));
        assert_eq!(rise(&block), [4.6 * 3.0, 12.0]);
        // Not a rise, or not where the title writes it each frame.
        for (at_70, points_at) in [(0.0f32, at + 0x70), (f32::NAN, at + 0x70), (4.6, at + 0x74), (4.6, 0)] {
            put(&mut block, 0x70, [at_70, 12.0]);
            put(&mut block, 0x340 + 0x68, points_at);
            // SAFETY: as above.
            assert_eq!(unsafe { raise(ramp, Start::Now) }, None);
            assert_eq!(rise(&block)[0].to_bits(), at_70.to_bits());
        }
        // SAFETY: no pointer.
        assert_eq!(unsafe { raise(0, Start::Now) }, None);
    }

    #[test]
    fn the_trial_lines_say_what_happened_and_start_over() {
        let took = std::time::Duration::from_micros(40);
        let mut t = Trial { frame: 100, ..Trial::default() };
        assert!(t.lines(110).is_empty());
        let ends =
            [Use::Fresh { newer_us: 17_000, moved: 0.25 }, Use::Same, Use::Same, Use::Off, Use::Rest, Use::Rest, Use::Held];
        for end in ends {
            t.axes(end, took);
        }
        t.start(4.6);
        t.start(1.5);
        let lines = t.lines(210);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("7 uses over 100 frames: 1 got a newer position, 17.0/17.0 ms newer"), "{}", lines[0]);
        assert!(lines[0].contains("25/25 % of the throw away; 2 had nothing to change"), "{}", lines[0]);
        assert!(lines[0].contains("1 with the look axes off, 2 at rest with the stick not known yet, 0 not"), "{}", lines[0]);
        assert!(lines[1].contains("2 uses over 100 frames, the title's own rise 1.5 to 4.6 a second"), "{}", lines[1]);
        assert!(t.lines(220).is_empty());
    }
}
