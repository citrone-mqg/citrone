//! The performance counter, painted on a thread of its own ([`paint_loop`]): twice a second it
//! takes the frames the present noted ([`super::perf`]), asks for the other figures ([`watch`]) and
//! paints the stage that shows (GDI, Windows' own fonts) into a picture the overlay blends over the
//! output. The present hands over a frame's time and nothing else. A picture like the one that
//! shows is not shown again. The drawing is the author's own, ported from his panels for other
//! trees (`painted/*`).

mod canvas;
mod full;
mod judge;
mod paint;
mod small;
mod text;
mod watch;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::Thread;
use std::time::Duration;

use super::perf::{self, Size};
use watch::Watch;

/// How often the counter is painted anew.
const EVERY: Duration = Duration::from_millis(500);
/// The first look after the thread starts: a rate needs a few frames.
const FIRST: Duration = Duration::from_millis(150);
/// And while the output's size is not known: the present tells it as it asks for the first picture.
const SOON: Duration = Duration::from_millis(80);

/// The output's size the counter was last asked for, as `width << 32 | height` (0: not yet).
static OUTPUT: AtomicU64 = AtomicU64::new(0);

/// The painting thread, while there is one. Its lock is held as the counter's size changes and as a
/// picture is shown, so that what was painted for the size left is not shown after.
static PAINTER: Mutex<Option<Thread>> = Mutex::new(None);
/// Whether there is one: all that a frame reads.
static PAINTS: AtomicBool = AtomicBool::new(false);

pub(super) fn lock() -> MutexGuard<'static, Option<Thread>> {
    PAINTER.lock().unwrap_or_else(|e| e.into_inner())
}

/// A frame was noted while the counter shows: starts the painting thread if there is none.
pub(super) fn begin() {
    if PAINTS.load(Ordering::Acquire) {
        return;
    }
    let mut painter = lock();
    // (The size is read again under the lock that hiding the counter takes.)
    if PAINTS.load(Ordering::Acquire) || perf::size() == Size::Off {
        return;
    }
    // (Not tried again if it does not start.)
    PAINTS.store(true, Ordering::Release);
    match std::thread::Builder::new().name("hle-perf-panel".into()).spawn(paint_loop) {
        Ok(thread) => *painter = Some(thread.thread().clone()),
        Err(e) => tracing::warn!(error = %e, "overlay: no thread to paint the performance counter"),
    }
}

/// The counter's size changed, under [`lock`]: the thread paints the new one now, or ends.
pub(super) fn wake(painter: &MutexGuard<'static, Option<Thread>>) {
    if let Some(thread) = painter.as_ref() {
        thread.unpark();
    }
}

fn output() -> Option<(u32, u32)> {
    match OUTPUT.load(Ordering::Relaxed) {
        0 => None,
        v => Some(((v >> 32) as u32, v as u32)),
    }
}

/// Whether the full panel is the one of rows of text, drawn by the present: `HLE_UI=classic`.
fn classic() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("HLE_UI").is_ok_and(|v| v.trim().eq_ignore_ascii_case("classic")))
}

/// A painted picture: its size and straight-alpha pixels.
type Strip = Arc<(u32, u32, Vec<[u8; 4]>)>;

/// What was shown last, and for which output.
enum Shown {
    Painted(Strip, (u32, u32)),
    Text(super::Panel),
}

/// The painting thread: until the counter is off.
fn paint_loop() {
    let mut watch = Watch::new();
    let mut shown: Option<Shown> = None;
    // The game's threads come before it: it may be a moment late.
    #[cfg(windows)]
    // SAFETY: this thread's own priority.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    // The width the full panel took, painted and as text: it does not narrow while it shows.
    let (mut across, mut columns) = (0.0f32, text::COLUMNS);
    std::thread::park_timeout(FIRST);
    loop {
        let size = {
            let mut painter = lock();
            let size = perf::size();
            if size == Size::Off {
                *painter = None;
                PAINTS.store(false, Ordering::Release);
                return;
            }
            size
        };
        // (Off and shown again between two looks: a new session, as if the thread had ended.)
        if watch.session() != perf::session() {
            (watch, shown) = (Watch::new(), None);
        }
        let output = output();
        let s = watch.look(size, output);
        let new = if size == Size::Full && classic() {
            let panel = text::panel(&s, &watch::pools()).fit(columns);
            columns = panel.columns;
            Shown::Text(panel)
        } else {
            let canvas = if size == Size::Full {
                let (canvas, took) = full::paint(&s, across);
                across = took;
                canvas
            } else {
                small::paint(&s, size)
            };
            let strip = Arc::new((canvas.w, canvas.h, straight(&canvas.px)));
            Shown::Painted(strip, output.unwrap_or((1920, 1080)))
        };
        let same = match (&shown, &new) {
            (Some(Shown::Painted(a, o)), Shown::Painted(b, p)) => o == p && a == b,
            (Some(Shown::Text(a)), Shown::Text(b)) => a == b,
            _ => false,
        };
        if !same {
            let _painter = lock();
            if perf::size() == size {
                match &new {
                    Shown::Painted(strip, output) => super::show_painted_in_corner(shows(strip.clone(), *output)),
                    Shown::Text(panel) => super::show_in_corner(panel.clone()),
                }
                shown = Some(new);
            }
        }
        // (Rows of text are the same for every output, which is not told for them.)
        let soon = output.is_none() && matches!(shown, Some(Shown::Painted(..)));
        std::thread::park_timeout(if soon { SOON } else { EVERY });
    }
}

/// Premultiplied RGBA bytes as straight-alpha pixels. A clear one has the ground's colour: where
/// the picture is copied and not blended (a back buffer the pass cannot blend over), its round
/// corners are square ones.
fn straight(px: &[u8]) -> Vec<[u8; 4]> {
    let [r, g, b] = super::panels::background();
    px.chunks_exact(4)
        .map(|p| {
            let a = p[3];
            if a == 0 {
                [r, g, b, 0]
            } else {
                let un = |c: u8| ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8;
                [un(p[0]), un(p[1]), un(p[2]), a]
            }
        })
        .collect()
}

/// A painter for the overlay giving `strip`, if it was painted for that output.
fn shows(strip: Strip, painted_for: (u32, u32)) -> super::Painter {
    Arc::new(move |w: u32, h: u32| {
        OUTPUT.store((u64::from(w) << 32) | u64::from(h), Ordering::Relaxed);
        // (Whether it fits is the overlay's to say, once squeezed as the picture is.)
        ((w, h) == painted_for && strip.1 > 0).then(|| (strip.0, strip.1, strip.2.clone()))
    })
}

#[cfg(test)]
mod tests {
    use hle_core::palette;

    use super::judge::{Level, Limit, Warning};
    use super::paint::{Memory, Snapshot};
    use super::*;

    const GB: u64 = 1 << 30;

    /// Made-up figures of a good moment.
    fn good(height: u32) -> Snapshot {
        Snapshot {
            height,
            fps: Some(62.0),
            lows: Some([24.4, 38.0, 71.5]),
            times: (0..300).map(|i| 15.0 + (i * 37 % 11) as f32 * 0.35 + if i % 71 == 70 { 17.0 } else { 0.0 }).collect(),
            card: Some(97.0),
            processor: Some(41.0),
            copied: Some(12.0),
            memory: Some(Memory {
                used: 11 * GB,
                budget: 15 * GB,
                target: 14 * GB,
                shared: GB / 2,
                kinds: [6 * GB, 2 * GB, 3 * GB],
                level: Level::Plain,
            }),
            commit: 31 * GB,
            chain: Some("1706x960 > FSR > 2560x1440".into()),
            labels: vec!["FSR".into(), "HDR".into(), "RT".into()],
            pipelines: [60_619, 0, 0],
            limit: Some(Limit::Card),
            maker: Some(("AMD Radeon RX 7800 XT".into(), "driver 32.0.21025.1024, Citrone 1.0.0".into())),
            ..Snapshot::default()
        }
    }

    /// And of a bad one: few frames, generated ones, the memory past the target, pipelines made.
    fn bad(height: u32) -> Snapshot {
        let good = good(height);
        Snapshot {
            fps: Some(27.0),
            speed: Level::Warn,
            shown: Some((54.0, false)),
            lows: Some([62.0, 118.0, 196.0]),
            times: good.times.iter().map(|ms| ms * 2.2).collect(),
            memory: good.memory.map(|m| Memory { used: 14 * GB + GB / 2, level: Level::Bad, kinds: [9 * GB, 2 * GB, 7 * GB / 2], ..m }),
            labels: vec!["FSR".into(), "FSR FG x2".into(), "RT".into()],
            pipelines: [58_200, 2, 412],
            limit: Some(Limit::Memory),
            warnings: vec![Warning::Memory, Warning::Shaders, Warning::FewFrames],
            ..good
        }
    }

    fn paint(s: &Snapshot, size: Size) -> canvas::Canvas {
        if size == Size::Full { full::paint(s, 0.0).0 } else { small::paint(s, size) }
    }

    /// No figure moves the panel: the same size with one digit or three, and with no figure yet.
    #[test]
    fn a_stage_keeps_its_size_as_the_figures_change() {
        for size in [Size::Fps, Size::Line, Size::Full] {
            let of = |fps: Option<f32>, busy: f32| {
                let c = paint(&Snapshot { fps, card: Some(busy), ..good(1440) }, size);
                (c.w, c.h)
            };
            let usual = of(Some(62.0), 97.0);
            assert_eq!(of(Some(111.0), 100.0), usual, "{size:?}");
            assert_eq!(of(Some(8.0), 1.0), usual, "{size:?}");
            assert_eq!(of(None, 50.0), usual, "{size:?}");
        }
    }

    #[test]
    fn the_stages_grow_and_fit_a_small_screen() {
        for (w, h) in [(1280u32, 720u32), (1920, 1080), (2560, 1440), (3840, 2160)] {
            let [fps, line, full] = [Size::Fps, Size::Line, Size::Full].map(|size| paint(&bad(h), size));
            assert!(fps.w < line.w && line.h < full.h, "{w}x{h}");
            assert!(line.w <= w && full.h <= h, "{w}x{h}: {}x{}, {}x{}", line.w, line.h, full.w, full.h);
        }
    }

    #[test]
    fn the_text_panel_has_the_same_figures() {
        let pools = [(crate::hostmem::Pool::Streamed, 6 * GB), (crate::hostmem::Pool::RayTracing, 2 * GB)];
        let panel = text::panel(&bad(1080), &pools);
        let said: Vec<&str> = panel.rows.iter().flat_map(|r| &r.spans).map(|s| s.text.as_str()).collect();
        for wanted in ["27", "(54)", "37.0 ms", "14.5 / 14.0 / 15.0 GB", "6.0 GB"] {
            assert!(said.contains(&wanted), "{wanted} in {said:?}");
        }
    }

    #[test]
    fn a_clear_pixel_has_the_grounds_colour() {
        let [r, g, b] = super::super::panels::background();
        assert_eq!(straight(&[0, 0, 0, 0, 50, 25, 0, 128]), [[r, g, b, 0], [100, 50, 0, 128]]);
    }

    /// Every stage with made-up figures over a plain picture, half dark and half bright, at several
    /// screens' sizes, written where `HLE_PANEL_PICTURES` says (nothing is written without it).
    #[test]
    fn pictures() {
        let Some(dir) = std::env::var_os("HLE_PANEL_PICTURES") else {
            return;
        };
        for (w, h) in [(1920u32, 1080u32), (2560, 1440), (3840, 2160), (3440, 1440)] {
            for (name, size) in [("1-fps", Size::Fps), ("2-line", Size::Line), ("3-full", Size::Full)] {
                for (how, s) in [("good", good(h)), ("bad", bad(h))] {
                    let canvas = paint(&s, size);
                    let shown = straight(&canvas.px);
                    let mut px: Vec<palette::Rgb> = (0..w * h)
                        .map(|i| if i / w < h / 3 { palette::SOFT } else { palette::RAISED })
                        .collect();
                    let (x0, y0) =
                        super::super::panels::place((canvas.w, canvas.h), (w, h), (14 * h).div_ceil(941), None);
                    for y in 0..canvas.h.min(h.saturating_sub(y0)) {
                        for x in 0..canvas.w.min(w.saturating_sub(x0)) {
                            let [r, g, b, a] = shown[(y * canvas.w + x) as usize];
                            let under = &mut px[((y0 + y) * w + x0 + x) as usize];
                            *under = palette::laid_on([r, g, b], f64::from(a) / 255.0, *under);
                        }
                    }
                    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
                    out.extend(px.iter().flatten());
                    let file = std::path::Path::new(&dir).join(format!("f9-{name}-{how}-{w}x{h}.ppm"));
                    std::fs::write(file, out).expect("written");
                }
            }
        }
    }
}
