//! Gathers what the counter shows, on the painting thread, at each look ([`Watch::look`]): the
//! frames the present noted ([`perf::since`]), the figures kept elsewhere as atomics, and the
//! system's own counts of the memory and the processor. What is said about them is
//! [`super::judge`]'s, from play only ([`crate::playtime`]).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::super::perf::{self, Size};
use super::judge::{self, Alarm, Level, Limit, Steady, Warning};
use super::paint::{Memory, Snapshot};
use crate::hostmem::{Place, Pool};

/// The frames the rate is of: the last second's, and at least this long.
const RATE_OVER_MS: f32 = 1000.0;
const RATE_LEAST_MS: f32 = 100.0;
/// The frames the lows and the longest frame are of: the last minute of play.
const LOWS_OVER_MS: f32 = 60_000.0;
/// After the counter opens, frames are not in the lows for this long (the first after a load or a
/// switch are not the game's usual ones).
const WARM: Duration = Duration::from_secs(2);
/// The most frames kept for the graph and the rate.
const FRAMES: usize = 1100;
/// Over which time the presents are counted, and the shared memory is watched growing.
const PRESENTS_OVER: Duration = Duration::from_secs(1);
const SHARED_OVER: Duration = Duration::from_secs(10);
/// How long after its last run the upscaler, or the last ray structure, is still on.
const ON_FOR: Duration = Duration::from_secs(2);

/// Something that is on while its count grows.
struct Runs {
    count: u64,
    grew: Option<Instant>,
}

impl Runs {
    fn on(&mut self, now: Instant, count: u64) -> bool {
        // (At the first look what was counted before says nothing of now.)
        if count != std::mem::replace(&mut self.count, count) {
            self.grew = Some(now);
        }
        self.grew.is_some_and(|at| now.duration_since(at) < ON_FOR)
    }
}

/// `samples` with `value` of `now` added, those older than `over` gone (the one before them stays).
fn sample(samples: &mut VecDeque<(Instant, u64)>, now: Instant, value: u64, over: Duration) {
    samples.push_back((now, value));
    while samples.len() > 2 && now.duration_since(samples[1].0) >= over {
        samples.pop_front();
    }
}

/// What the counter remembers from one look to the next, while it shows.
pub(super) struct Watch {
    session: u32,
    opened: Instant,
    /// The frames read so far ([`perf::since`]).
    from: u64,
    times: VecDeque<f32>,
    /// The last minute of play, and its length.
    minute: VecDeque<f32>,
    minute_ms: f32,
    presents: VecDeque<(Instant, u64)>,
    shared: VecDeque<(Instant, u64)>,
    speed: Level,
    memory: Level,
    limit: Steady<Limit>,
    full: Alarm,
    shaders: Alarm,
    few: Alarm,
    upscaler: Runs,
    rays: Runs,
    /// The system's idle time and all its time at the last look.
    processor: Option<[u64; 2]>,
    maker: Option<(String, String)>,
}

impl Watch {
    pub(super) fn new() -> Watch {
        let now = Instant::now();
        Watch {
            session: perf::session(),
            opened: now,
            from: perf::noted(),
            times: VecDeque::new(),
            minute: VecDeque::new(),
            minute_ms: 0.0,
            presents: VecDeque::from([(now, perf::presents())]),
            shared: VecDeque::new(),
            speed: Level::Plain,
            memory: Level::Plain,
            limit: Steady::new(),
            full: Alarm::after(3.0),
            shaders: Alarm::after(3.0),
            few: Alarm::after(5.0),
            upscaler: Runs { count: perf::last_upscaled().1, grew: None },
            rays: Runs { count: perf::ray_tops(), grew: None },
            processor: None,
            maker: None,
        }
    }

    pub(super) fn session(&self) -> u32 {
        self.session
    }

    /// Takes the frames noted since the last look.
    fn read(&mut self, now: Instant) {
        let warm = now.duration_since(self.opened) >= WARM;
        let (times, minute, minute_ms) = (&mut self.times, &mut self.minute, &mut self.minute_ms);
        perf::since(&mut self.from, |ms, play| {
            times.push_back(ms);
            // (The lows are of the play: a menu's frames would raise them.)
            if play && warm {
                minute.push_back(ms);
                *minute_ms += ms;
            }
        });
        while times.len() > FRAMES {
            times.pop_front();
        }
        while minute.len() > 1 && *minute_ms - minute[0] >= LOWS_OVER_MS {
            *minute_ms -= minute.pop_front().unwrap_or(0.0);
        }
    }

    /// The figures now, for the counter at `size` on an output `output`. What a stage does not
    /// show is not asked for.
    pub(super) fn look(&mut self, size: Size, output: Option<(u32, u32)>) -> Snapshot {
        let now = Instant::now();
        let at = now.duration_since(self.opened).as_secs_f64();
        let play = crate::playtime::in_play();
        let cap = crate::frame::target_fps();
        self.read(now);
        // (Followed at every size: a count that grew while another one showed says nothing of now.)
        let (sizes, runs) = perf::last_upscaled();
        let (upscales, traces) = (self.upscaler.on(now, runs), self.rays.on(now, perf::ray_tops()));
        sample(&mut self.presents, now, perf::presents(), PRESENTS_OVER);
        let fps = rate(&self.times);
        self.speed = match fps {
            Some(fps) if play => judge::speed(self.speed, fps, cap),
            _ => Level::Plain,
        };
        let mut s = Snapshot {
            height: output.map_or(1080, |o| o.1),
            fps,
            speed: self.speed,
            ..Snapshot::default()
        };
        if size == Size::Fps {
            return s;
        }
        let (times, generator, streamline) = perf::generation();
        s.shown = if times > 1 { shown(fps, times, streamline, &self.presents) } else { None };
        s.lows = perf::frame_lows(self.minute.iter().copied());
        [s.card, s.copied] = perf::last_second();
        s.memory = self.look_at_memory(now, size);
        let [made, loaded, making, waiting] = crate::pipeline::host_counts();
        s.pipelines = [made + loaded, making, waiting.saturating_sub(making)];
        // The warnings, of play only.
        let past = s.memory.is_some_and(|m| m.level == Level::Bad);
        let near = s.memory.is_some_and(|m| m.level != Level::Plain);
        let generated = times > 1 && play;
        let under = |least: f32| generated && fps.is_some_and(|fps| fps < least);
        for (warning, shows) in [
            (Warning::Memory, self.full.tell(at, play && past, play && near)),
            (Warning::Shaders, self.shaders.tell(at, play && waiting > 0, play && waiting > 0)),
            (Warning::FewFrames, self.few.tell(at, under(judge::FEW_FRAMES[0]), under(judge::FEW_FRAMES[1]))),
        ] {
            if shows {
                s.warnings.push(warning);
            }
        }
        if size != Size::Full {
            return s;
        }
        s.times = self.times.iter().copied().collect();
        s.processor = self.look_at_processor();
        s.commit = crate::host::private_bytes();
        let seen = fps.filter(|_| play).and_then(|fps| judge::limit(fps, cap, past, s.card));
        s.limit = self.limit.tell(at, seen);
        if let Some(by) = upscaler().filter(|_| upscales) {
            s.chain = judge::chain(sizes, by, output);
            s.labels.push(by.to_owned());
        }
        if times > 1 {
            s.labels.push(format!("{generator} FG x{times}"));
        }
        if crate::hdr::hdr_active() {
            s.labels.push("HDR".to_owned());
        }
        if traces {
            s.labels.push(hle_core::i18n::text("perf.label.rays").to_owned());
        }
        if self.maker.is_none() {
            self.maker = maker();
        }
        s.maker = self.maker.clone();
        s
    }

    /// The card's memory: the system's count of it, and the layer's of what is in it.
    fn look_at_memory(&mut self, now: Instant, size: Size) -> Option<Memory> {
        let [own, shared] = crate::host::host_if_initialized()?.video_memory_groups()?;
        // (The figures the layer last went by: asking for new ones is its own to do. Without them,
        // the system's own.)
        let last = crate::cardmem::last_figures()
            .unwrap_or(crate::cardmem::Figures { budget: own[0], system: own[0], used: own[1] });
        let (budget, target) = (last.budget, last.target());
        sample(&mut self.shared, now, shared[1], SHARED_OVER);
        let grows = judge::grows(self.shared.iter().map(|s| s.1));
        self.memory = judge::memory(self.memory, own[1], budget, target, grows);
        let kinds = if size == Size::Full { judge::kinds(&pools(), own[1]) } else { [0; 3] };
        Some(Memory { used: own[1], budget, target, shared: shared[1], kinds, level: self.memory })
    }

    /// How busy the PC's processor was since the last look, all its threads together, percent.
    fn look_at_processor(&mut self) -> Option<f32> {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::GetSystemTimes;
        let mut t = [FILETIME::default(); 3];
        let [idle, kernel, user] = &mut t;
        // SAFETY: three structures of ours, filled by the call.
        if unsafe { GetSystemTimes(idle, kernel, user) } == 0 {
            return None;
        }
        let [idle, kernel, user] = t.map(|t| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime));
        // (The kernel's time holds the idle one.)
        let before = self.processor.replace([idle, kernel + user])?;
        busy([idle.saturating_sub(before[0]), (kernel + user).saturating_sub(before[1])])
    }
}

/// The share of `all` that is not `idle`, percent.
fn busy([idle, all]: [u64; 2]) -> Option<f32> {
    (all > 0).then(|| (100.0 * (1.0 - idle as f64 / all as f64)).clamp(0.0, 100.0) as f32)
}

/// The card's pools, largest first.
pub(super) fn pools() -> Vec<(Pool, u64)> {
    crate::hostmem::now().largest(Place::Card)
}

/// The rate of the last second's frames.
fn rate(times: &VecDeque<f32>) -> Option<f32> {
    let (mut n, mut sum) = (0u32, 0.0f32);
    for &ms in times.iter().rev() {
        if sum >= RATE_OVER_MS {
            break;
        }
        (n, sum) = (n + 1, sum + ms);
    }
    (sum >= RATE_LEAST_MS).then(|| n as f32 * 1000.0 / sum)
}

/// The rate shown while each of the title's frames is `times` shown: our presents counted, or,
/// where Streamline makes its own, the title's rate `times` over, which is reckoned.
fn shown(
    fps: Option<f32>,
    times: u32,
    streamline: bool,
    presents: &VecDeque<(Instant, u64)>,
) -> Option<(f32, bool)> {
    if streamline {
        return fps.map(|fps| (fps * times as f32, true));
    }
    let (&(t0, c0), &(t1, c1)) = (presents.front()?, presents.back()?);
    let over = t1.duration_since(t0).as_secs_f64();
    (over >= f64::from(RATE_LEAST_MS) / 1000.0).then(|| (((c1 - c0) as f64 / over) as f32, false))
}

/// The upscaler the layer answers with; none where the title's own runs.
fn upscaler() -> Option<&'static str> {
    match crate::dlss::upscaler() {
        crate::dlss::DLSS => Some("DLSS"),
        crate::dlss::FSR => Some("FSR"),
        crate::dlss::DITTO => Some("DittoSR"),
        _ => None,
    }
}

/// The card's name, and its driver's version with ours.
fn maker() -> Option<(String, String)> {
    let (name, driver) = judge::card_and_driver(&hle_core::runinfo::get("gpu")?)?;
    let ours = format!("Citrone {}", judge::version(crate::host::build_name()));
    Some((name, match driver {
        Some(d) => format!("driver {d}, {ours}"),
        None => ours,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rate_is_the_last_seconds() {
        assert_eq!(rate(&VecDeque::new()), None);
        // A rate over a few milliseconds is not one.
        assert_eq!(rate(&VecDeque::from([20.0; 4])), None);
        assert_eq!(rate(&VecDeque::from([20.0; 5])), Some(50.0));
        let mut times = VecDeque::from([10.0; 500]);
        times.extend([20.0; 50]);
        assert_eq!(rate(&times), Some(50.0));
    }

    #[test]
    fn the_shown_rate_is_counted_and_only_streamlines_is_reckoned() {
        let now = Instant::now();
        let presents = VecDeque::from([(now, 100), (now + Duration::from_secs(1), 217)]);
        assert_eq!(shown(Some(60.0), 2, false, &presents), Some((117.0, false)));
        assert_eq!(shown(Some(60.0), 2, true, &presents), Some((120.0, true)));
        assert_eq!(shown(Some(60.0), 2, false, &VecDeque::from([(now, 100)])), None);
    }

    #[test]
    fn samples_cover_the_time_asked() {
        let now = Instant::now();
        let mut v = VecDeque::new();
        (0..10).for_each(|i| sample(&mut v, now + Duration::from_millis(500 * i), i, Duration::from_secs(1)));
        assert_eq!(v.iter().map(|s| s.1).collect::<Vec<_>>(), [7, 8, 9]);
    }

    #[test]
    fn what_runs_is_on_until_it_stops() {
        let now = Instant::now();
        let mut r = Runs { count: 5, grew: None };
        assert!(!r.on(now, 5));
        assert!(r.on(now, 6));
        assert!(r.on(now + Duration::from_secs(1), 6));
        assert!(!r.on(now + Duration::from_secs(2), 6));
    }

    #[test]
    fn the_processors_share_is_what_is_not_idle() {
        assert_eq!(busy([75, 100]), Some(25.0));
        assert_eq!(busy([0, 0]), None);
    }
}
