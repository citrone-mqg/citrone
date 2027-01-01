//! Frame generation's pictures shown on a queue of their own.
//!
//! On the title's graphics queue a picture's copy into the window stands behind everything the title has sent: with
//! the card the slower part that is most of a frame, so the title's own picture, sent at its even step, comes out
//! behind the next frame's work and right before its generated one. The pictures reach the screen in pairs, whatever
//! the times they were sent at.
//!
//! Here the swap chain is given to a second direct queue of a higher priority ([`put_on`]) and [`super::pacer`] shows
//! every picture there ([`step`]): the first generated one the moment the card has made it (its fence, waited for, not
//! asked every so often), the others at even steps of the time between two generations as the card makes them. The
//! card runs those short copies between the pieces of the title's work. The pictures of a frame stay in use while the
//! next is generated, so there are up to [`SETS`] sets of them.
//!
//! Whether the card lets the second queue ahead is measured, not trusted: each list that shows a picture leaves the
//! card's time at its end ([`Stamp`]), and where the pictures come out late ([`Lateness`]) the swap chain goes back to
//! the graphics queue for the rest of the run, and the log says so.
//!
//! With Apex's generator unless told otherwise ([`asked`]); any other generator's pictures go the way they always did.

use super::*;
use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_QUEUE_DESC, D3D12_COMMAND_QUEUE_PRIORITY_HIGH, D3D12_HEAP_TYPE_READBACK, D3D12_QUERY_HEAP_DESC,
    D3D12_QUERY_HEAP_TYPE_TIMESTAMP, D3D12_QUERY_TYPE_TIMESTAMP, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_TEXTURE_LAYOUT_ROW_MAJOR, ID3D12CommandQueue, ID3D12QueryHeap,
};
use windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// The sets of pictures at most: one the card generates into, one whose pictures are shown, one between.
const SETS: usize = 3;

/// What `HLE_FG_OWN_QUEUE` says (the launcher's Lab): `1` with every generator; `0`, or unset, never.
fn told() -> Option<bool> {
    static TOLD: OnceLock<Option<bool>> = OnceLock::new();
    *TOLD.get_or_init(|| match std::env::var("HLE_FG_OWN_QUEUE").ok()?.trim() {
        "0" | "off" => Some(false),
        "1" | "on" => Some(true),
        _ => None,
    })
}

/// (Asked for alone: measured on one AMD card with a stand-in of the title, not yet in play nor on NVIDIA's.)
fn asked(told: Option<bool>) -> bool {
    told == Some(true)
}

/// Whether the card's own times of the pictures shown are taken, for the log ([`Screen`]): once the variable says
/// something, so that the two ways can be put side by side.
pub(super) fn measured() -> bool {
    told().is_some()
}

/// Said once: the run goes on the graphics queue after all.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// Whether the swap chain is to be on our queue for what is asked for now ([`super::wanted`]).
pub(crate) fn wanted() -> bool {
    let (_, count) = super::wanted();
    count != 0 && !REFUSED.load(Relaxed) && asked(told())
}

/// Our queue, made at the first asking; `None` where the device makes none.
fn queue(host: &Host) -> Option<&'static ID3D12CommandQueue> {
    static QUEUE: OnceLock<Option<ID3D12CommandQueue>> = OnceLock::new();
    QUEUE
        .get_or_init(|| {
            let desc = D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                Priority: D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0,
                ..Default::default()
            };
            // SAFETY: plain object creation.
            match unsafe { host.device.CreateCommandQueue(&desc) } {
                Ok(queue) => Some(queue),
                Err(e) => {
                    refuse(format_args!("the card's driver made no second queue ({e})"));
                    None
                }
            }
        })
        .as_ref()
}

fn refuse(why: std::fmt::Arguments) {
    if !REFUSED.swap(true, Relaxed) {
        tracing::warn!("frame generation: {why}; its pictures are shown on the graphics queue for the rest of the run");
    }
}

/// Gives `swap_chain`'s buffers, made again at `size`, to our queue (`own`) or back to the graphics queue. Nothing may
/// name a buffer any more ([`before_resize`]). False: they are where they were.
pub(crate) fn put_on(
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    own: bool,
    size: [u32; 2],
    format: DXGI_FORMAT,
    (count, flags): (u32, DXGI_SWAP_CHAIN_FLAG),
) -> bool {
    let to = if own { queue(host) } else { Some(host.graphics_queue()) };
    let Some(to) = to.and_then(|q| q.cast::<windows::core::IUnknown>().ok()) else { return false };
    let queues = vec![Some(to); count as usize];
    let nodes = vec![1u32; count as usize];
    // SAFETY: as many nodes and queues as buffers; no buffer is named by a list still to run.
    match unsafe { swap_chain.ResizeBuffers1(count, size[0], size[1], format, flags, nodes.as_ptr(), queues.as_ptr()) } {
        Ok(()) => {
            tracing::info!(
                "frame generation: the window's pictures go through {}",
                if own { "a queue of their own, ahead of the title's work (HLE_FG_OWN_QUEUE=0 turns it off)" } else { "the graphics queue" }
            );
            true
        }
        Err(e) => {
            refuse(format_args!("the swap chain could not change queue ({e})"));
            false
        }
    }
}

/// Everything sent to our queue, presents too, has run (bounded).
fn idle(host: &Host) {
    let Some(queue) = queue(host) else { return };
    // SAFETY: plain object creation and a signal of our queue.
    unsafe {
        let Ok(fence) = host.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) else { return };
        if queue.Signal(&fence, 1).is_ok() {
            wait_for(&fence, 1, Duration::from_secs(2));
        }
    }
}

/// Waits until `fence` has `value`, by its event, `most` long at most. Whether it has.
pub(super) fn wait_for(fence: &ID3D12Fence, value: u64, most: Duration) -> bool {
    thread_local! {
        // (Kept for the thread's life; there are two such threads.)
        // SAFETY: an event of our own, closed by nobody.
        static EVENT: Option<windows::Win32::Foundation::HANDLE> = unsafe { CreateEventW(None, false, false, None) }.ok();
    }
    let until = Instant::now() + most;
    loop {
        // SAFETY: the caller's fence.
        if unsafe { fence.GetCompletedValue() } >= value {
            return true;
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        EVENT.with(|event| match event {
            // SAFETY: our event. One set by an earlier wait that ended first only makes the loop look once more.
            Some(event) if unsafe { fence.SetEventOnCompletion(value, *event) }.is_ok() => unsafe {
                WaitForSingleObject(*event, left.as_millis().clamp(1, 1000) as u32);
            },
            _ => std::thread::sleep(Duration::from_micros(500)),
        });
    }
}

/// One of the title's frames to show: its pictures, and where the showing stands.
struct Batch {
    pictures: Arc<Pictures>,
    /// The value of the presenting side's fence behind its generation.
    value: u64,
    /// The generated pictures before the title's own (0: its generation failed).
    generated: u32,
    /// The next to show: a generated one, or the title's own at `generated`.
    next: u32,
    /// When the card had made them.
    made: Option<Instant>,
    /// The title's present.
    since: Instant,
    /// The Reflex frame whose present ends with the first shown (0: none).
    reflex: u64,
}

/// What the presenting side has of our queue while the swap chain is on it.
pub(super) struct Own {
    queue: &'static ID3D12CommandQueue,
    fence: ID3D12Fence,
    sent: u64,
    lists: Vec<OwnList>,
    retiring: Vec<(u64, Box<dyn std::any::Any + Send>)>,
    batches: VecDeque<Batch>,
    /// The sets of pictures, each with our fence's value behind the last list that shows one of them.
    sets: Vec<(Arc<Pictures>, u64)>,
    /// When the card had made the last generation, and the time between two.
    made: Option<Instant>,
    interval: Duration,
    /// The title's thread waits for nothing to be left to show ([`drained`]).
    hurry: bool,
    late: Lateness,
}

impl Own {
    pub(super) fn new(host: &Host, interval: Duration) -> Option<Own> {
        Some(Own {
            queue: queue(host)?,
            // SAFETY: plain object creation.
            fence: unsafe { host.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }.ok()?,
            sent: 0,
            lists: Vec::new(),
            retiring: Vec::new(),
            batches: VecDeque::new(),
            sets: Vec::new(),
            made: None,
            interval,
            hurry: false,
            late: Lateness::default(),
        })
    }

    fn finished(&self) -> u64 {
        // SAFETY: our fence.
        unsafe { self.fence.GetCompletedValue() }
    }

    /// Where a set is that nothing shows nor waits to show.
    fn free(&self) -> Option<usize> {
        let finished = self.finished();
        self.sets.iter().position(|(set, shown)| *shown <= finished && !self.batches.iter().any(|b| Arc::ptr_eq(&b.pictures, set)))
    }

    /// Nothing waits to be shown any more, and every list of ours has run.
    pub(super) fn stop(&mut self, host: &Host) {
        for batch in self.batches.drain(..) {
            DROPPED.fetch_add(u64::from(batch.generated.saturating_sub(batch.next)), Relaxed);
            crate::reflex::handed_presented(batch.reflex);
        }
        self.hurry = false;
        idle(host);
    }
}

/// The pictures for a frame: a set nothing uses, made for it again if it was for others; `None` if they cannot be
/// made, or none is free ([`room`] waits for that).
pub(super) fn set_for(p: &mut Presenting, size: [u32; 2], format: DXGI_FORMAT, count: usize, over: &[Over]) -> Option<Arc<Pictures>> {
    let own = p.own.as_mut()?;
    let free = own.free();
    let wanted = PicturesFor::of(size, format, count, over);
    if let Some(at) = free
        && wanted.fits(&own.sets[at].0)
    {
        return Some(own.sets[at].0.clone());
    }
    if free.is_none() && own.sets.len() >= SETS {
        return None;
    }
    let made = wanted.make()?;
    match free {
        // (Lists of the graphics queue that named the old set hold it until they have run: `retire`.)
        Some(at) => own.sets[at] = (made.clone(), 0),
        None => own.sets.push((made.clone(), 0)),
    }
    Some(made)
}

/// Whether every set there may be is waiting to be shown, or being shown.
pub(super) fn full(p: &Presenting) -> bool {
    p.own.as_ref().is_some_and(|own| own.sets.len() >= SETS && own.free().is_none())
}

/// The lock once a set of pictures is free or may be made, or after a quarter of a second without.
pub(super) fn room(mut presenting: Held) -> Held {
    let until = Instant::now() + Duration::from_millis(250);
    while presenting.as_ref().is_some_and(full) && Instant::now() < until {
        presenting = OWED.wait_timeout(presenting, Duration::from_millis(1)).unwrap_or_else(|e| e.into_inner()).0;
    }
    presenting
}

/// The lock once every picture that waited has been shown (of the generated ones, those already due to be passed over
/// are), for a frame of the title's that goes another way; or after two seconds.
pub(super) fn drained(mut presenting: Held) -> Held {
    let until = Instant::now() + Duration::from_secs(2);
    loop {
        let Some(own) = presenting.as_mut().and_then(|p| p.own.as_mut()) else { return presenting };
        own.hurry = !own.batches.is_empty() && Instant::now() < until;
        if !own.hurry {
            return presenting;
        }
        WAITING.notify_one();
        presenting = OWED.wait_timeout(presenting, Duration::from_millis(20)).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// The title's frame, generated to (or not: `generated` 0), goes to [`super::pacer`]. The fence's value to wait for
/// before the title goes on: the generation of the frame before, so that at most this one is still to be made. (A
/// Present on the title's thread held it back before; the card's queue, and what the player does with it, would
/// otherwise grow by whatever the title allows itself.)
pub(super) fn hand(p: &mut Presenting, pictures: Arc<Pictures>, generated: u32, since: Instant) -> Option<(ID3D12Fence, u64)> {
    let (fence, value) = (p.fence.clone(), p.sent);
    let own = p.own.as_mut()?;
    let before = own.batches.back().map(|b| b.value);
    own.batches.push_back(Batch {
        pictures,
        value,
        generated,
        next: 0,
        made: None,
        since,
        reflex: crate::reflex::hand_present(),
    });
    WAITING.notify_one();
    before.map(|value| (fence, value))
}

/// A frame of the title's that nothing is generated to (a menu, a loading screen, a frame without inputs) goes the
/// same way, alone: its picture is copied into a set of ours and shown from there. (A swap chain's buffers are written
/// on the queue it is on and no other: a copy made on the graphics queue, as without us, loses the device.)
/// What [`present`] gives back.
pub(super) fn alone(
    p: &mut Presenting,
    host: &Host,
    (shown, over): (&crate::resource::HostTexture, &[Over]),
    (size, format, count): ([u32; 2], DXGI_FORMAT, usize),
    since: Instant,
) -> (bool, Option<(ID3D12Fence, u64)>) {
    let Some(pictures) = set_for(p, size, format, count, over) else { return (false, None) };
    if !p.run(host, CARD_KEPT, |list, _| record_kept(list, shown, over, &pictures, PICTURE_REST)) {
        return (false, None);
    }
    p.retire(Box::new(pictures.clone()));
    (true, hand(p, pictures, 0, since))
}

/// What [`super::pacer`] does next with the lock let go.
pub(super) enum Next {
    /// Nothing to show.
    Idle,
    /// The card has still to make the frame's pictures.
    Made(ID3D12Fence, u64),
    /// The next picture's time.
    At(Instant),
    /// One was shown: look again.
    Shown,
}

/// When the picture `next` of a frame of `generated` generated ones is shown, made at `made`, the frames `interval`
/// apart.
fn due(made: Instant, interval: Duration, next: u32, generated: u32) -> Instant {
    made + interval * next / (generated + 1)
}

/// The time between two generations, smoothed: half the last, half the one before. A stop (a loading screen, a menu)
/// is no frame's time and leaves it as it was.
fn smoothed(interval: Duration, last: Duration) -> Duration {
    if last > Duration::from_millis(250) { interval } else { (interval + clamp_step(last)) / 2 }
}

/// Shows the next picture if it is time, else says what to wait for.
pub(super) fn step(p: &mut Presenting, host: &Host) -> Next {
    p.read_stamps(host);
    // SAFETY: our fence.
    let finished = unsafe { p.fence.GetCompletedValue() };
    let fence = p.fence.clone();
    let Some(own) = p.own.as_mut() else { return Next::Idle };
    let later = own.batches.get(1).is_some_and(|b| b.value <= finished);
    let hurry = own.hurry || later;
    let Some(batch) = own.batches.front_mut() else { return Next::Idle };
    let now = Instant::now();
    let made = match batch.made {
        Some(made) => made,
        None if batch.value > finished => return Next::Made(fence, batch.value),
        None => {
            batch.made = Some(now);
            if let Some(before) = own.made.replace(now) {
                own.interval = smoothed(own.interval, now.duration_since(before));
            }
            p.meter.made_after.push(now.duration_since(batch.since).as_micros().min(u128::from(u32::MAX)) as u32);
            now
        }
    };
    if hurry && batch.next < batch.generated {
        // The next frame's are made already: of this one's, the title's own only.
        let over = u64::from(batch.generated - batch.next);
        DROPPED.fetch_add(over, Relaxed);
        p.meter.skipped += over;
        batch.next = batch.generated;
    }
    let at = due(made, own.interval, batch.next, batch.generated);
    if !hurry && now < at {
        return Next::At(at);
    }
    let shown = if batch.next == batch.generated { Shown::Kept } else { Shown::Generated(batch.next as usize) };
    let (pictures, since) = (batch.pictures.clone(), batch.since);
    let reflex = std::mem::take(&mut batch.reflex);
    batch.next += 1;
    if shown == Shown::Kept {
        own.batches.pop_front();
    }
    show(p, host, &pictures, shown, since);
    crate::reflex::handed_presented(reflex);
    Next::Shown
}

fn show(p: &mut Presenting, host: &Host, pictures: &Arc<Pictures>, shown: Shown, since: Instant) {
    // SAFETY: our swap chain.
    let back = unsafe { p.swap_chain.GetBuffer::<ID3D12Resource>(p.swap_chain.GetCurrentBackBufferIndex()) };
    let Ok(back) = back else { return };
    let window = p.window;
    let Some(own) = p.own.as_mut() else { return };
    let finished = own.finished();
    own.retiring.retain(|(value, _)| *value > finished);
    let (queue, fence, value) = (own.queue, own.fence.clone(), own.sent + 1);
    let mut panel = None;
    let ran = run_list(
        host,
        &mut own.lists,
        (finished, value),
        None,
        Some(Sent { shown, since, at: Instant::now() }),
        |list, _| {
            panel = record_shown(host, list, &back, window, pictures, shown);
            #[cfg(test)]
            tests::seen(list, pictures, shown);
        },
        |list| {
            // (One thread at a time in the driver where that is asked for, as on the graphics queue.)
            let _turn = crate::host::turns::graphics();
            // SAFETY: a closed list, our queue and fence.
            unsafe {
                queue.ExecuteCommandLists(&[Some(list.cast()?)]);
                queue.Signal(&fence, value)
            }
        },
    );
    if !ran {
        return;
    }
    own.sent = value;
    if let Some((_, shown)) = own.sets.iter_mut().find(|(set, _)| Arc::ptr_eq(set, pictures)) {
        *shown = value;
    }
    own.retiring.push((value, Box::new((pictures.clone(), panel))));
    present_to(&p.swap_chain);
    p.meter.shown(shown, 0, Instant::now());
}

/// A picture sent to be shown: which, the title's present it is of, and when it was sent.
#[derive(Clone, Copy)]
pub(super) struct Sent {
    shown: Shown,
    since: Instant,
    at: Instant,
}

impl Sent {
    pub(super) fn now(shown: Shown, since: Option<Instant>) -> Sent {
        let at = Instant::now();
        Sent { shown, since: since.unwrap_or(at), at }
    }
}

/// The card's time at the end of a list that shows a picture.
pub(super) struct Stamp {
    heap: ID3D12QueryHeap,
    read: ID3D12Resource,
    ticks: *const u64,
    of: Option<Sent>,
}

impl Stamp {
    fn new(host: &Host) -> Option<Stamp> {
        let heap = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 1, NodeMask: 0 };
        let place = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: 8,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let (mut made, mut read, mut ticks) = (None, None, std::ptr::null_mut());
        // SAFETY: filled descriptions; the buffer stays mapped as long as it lives.
        unsafe {
            host.device.CreateQueryHeap(&heap, &mut made).ok()?;
            host.device
                .CreateCommittedResource(&place, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut read)
                .ok()?;
            let read: ID3D12Resource = read?;
            read.Map(0, None, Some(&mut ticks)).ok()?;
            Some(Stamp { heap: made?, read, ticks: ticks.cast(), of: None })
        }
    }

    /// At the end of `list`, open, which shows `of`; into `stamp`, made the first time.
    pub(super) fn take(stamp: &mut Option<Stamp>, host: &Host, list: &ID3D12GraphicsCommandList, of: Sent) {
        if stamp.is_none() {
            *stamp = Stamp::new(host);
        }
        let Some(stamp) = stamp else { return };
        stamp.of = Some(of);
        // SAFETY: an open list; a query of ours and a buffer of its eight bytes.
        unsafe {
            list.EndQuery(&stamp.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            list.ResolveQueryData(&stamp.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 1, &stamp.read, 0);
        }
    }

    /// Whether the card's time in it is still to be read.
    pub(super) fn unread(&self) -> bool {
        self.of.is_some()
    }

    /// Its list did not run.
    pub(super) fn drop_it(&mut self) {
        self.of = None;
    }

    /// What it was taken of and its ticks, once: its list has run.
    fn read(&mut self) -> Option<(Sent, u64)> {
        // SAFETY: the mapped buffer's eight bytes, which the card wrote before its fence.
        self.of.take().map(|of| (of, unsafe { self.ticks.read_volatile() }))
    }
}

/// A queue's clock against ours, read again every second.
pub(super) struct Clock {
    read: Instant,
    ticks: u64,
    at: Instant,
    frequency: f64,
}

impl Clock {
    fn read(queue: &ID3D12CommandQueue) -> Option<Clock> {
        #[cfg(test)]
        if std::env::var_os("HLE_TEST_NO_CLOCK").is_some() {
            return None;
        }
        let (mut ticks, mut cpu, mut now, mut frequency) = (0u64, 0u64, 0i64, 0i64);
        // SAFETY: plain queries.
        unsafe {
            queue.GetClockCalibration(&mut ticks, &mut cpu).ok()?;
            QueryPerformanceCounter(&mut now);
            QueryPerformanceFrequency(&mut frequency);
            let read = Instant::now();
            let ago = (now as u64).saturating_sub(cpu) as f64 / frequency.max(1) as f64;
            Some(Clock {
                read,
                ticks,
                at: read.checked_sub(Duration::from_secs_f64(ago))?,
                frequency: queue.GetTimestampFrequency().ok()? as f64,
            })
        }
    }

    fn instant(&self, ticks: u64) -> Option<Instant> {
        let from = (ticks as f64 - self.ticks as f64) / self.frequency;
        let far = Duration::try_from_secs_f64(from.abs()).ok()?;
        if from < 0.0 { self.at.checked_sub(far) } else { self.at.checked_add(far) }
    }
}

impl Presenting {
    /// Takes the card's times of the lists that have run, in the order they ran, into [`Screen`] and, on our queue,
    /// [`Lateness`].
    pub(super) fn read_stamps(&mut self, host: &Host) {
        let (lists, queue, finished) = match &mut self.own {
            Some(own) => (&mut own.lists, own.queue, unsafe { own.fence.GetCompletedValue() }),
            None => (&mut self.lists, host.graphics_queue(), unsafe { self.fence.GetCompletedValue() }),
        };
        if !lists.iter().any(|l| l.sent <= finished && l.stamp.as_ref().is_some_and(|s| s.of.is_some())) {
            return;
        }
        if self.clock.as_ref().is_none_or(|c| c.read.elapsed() > Duration::from_secs(1)) {
            let _turn = crate::host::turns::graphics();
            self.clock = Clock::read(queue);
        }
        let Some(clock) = &self.clock else {
            // (No clock from this card's driver: the times are let go, or no list would ever be taken again.)
            for stamp in lists.iter_mut().filter(|l| l.sent <= finished).filter_map(|l| l.stamp.as_mut()) {
                stamp.drop_it();
            }
            return;
        };
        let mut done: Vec<(Sent, Instant)> = Vec::new();
        for place in ran_in_order(lists.iter().map(|l| l.sent), finished) {
            if let Some((of, ticks)) = lists[place].stamp.as_mut().and_then(Stamp::read)
                && let Some(at) = clock.instant(ticks)
            {
                done.push((of, at));
            }
        }
        for (of, at) in done {
            self.screen.shown(&of, at);
            if let Some(own) = self.own.as_mut() {
                let step = own.interval / (generated_each() + 1);
                if let Some(late) = own.late.add(at.saturating_duration_since(of.at), step)
                    && !stays_late()
                {
                    refuse(format_args!(
                        "the card did not let its queue ahead (a picture was through {:.1} ms after it was sent, half the time, \
                         with {:.1} ms from one to the next)",
                        late.as_secs_f64() * 1e3,
                        step.as_secs_f64() * 1e3
                    ));
                }
            }
        }
    }
}

/// A test on an adapter slower than any card looks at the order of things, not at their time.
fn stays_late() -> bool {
    cfg!(test) && std::env::var_os("HLE_TEST_WARP").is_some()
}

/// How long after they are sent our queue's pictures are through the card, against the step between two.
#[derive(Default)]
struct Lateness {
    taken: Vec<Duration>,
    strikes: u32,
}

impl Lateness {
    const OF: usize = 32;
    const STRIKES: u32 = 3;

    /// One more; the median of the last [`Self::OF`] once it has been too long [`Self::STRIKES`] times in a row: over a
    /// third of the step, and over 3 ms (a copy's own time on a slow card, and the piece of work it waited for).
    fn add(&mut self, took: Duration, step: Duration) -> Option<Duration> {
        self.taken.push(took);
        if self.taken.len() < Self::OF {
            return None;
        }
        let median = *self.taken.select_nth_unstable(Self::OF / 2).1;
        self.taken.clear();
        self.strikes = if median > (step / 3).max(Duration::from_millis(3)) { self.strikes + 1 } else { 0 };
        (self.strikes >= Self::STRIKES).then_some(median)
    }
}

/// The pictures by the card's own clock: when each was through its copy into the window, which is when the screen can
/// have it. ([`ShownMeter`] goes by our calls.) A line every five seconds.
pub(super) struct Screen {
    since: Option<Instant>,
    last: Option<Instant>,
    into_generated: Vec<u32>,
    into_kept: Vec<u32>,
    /// From being sent to through the card, and from the title's present to its own picture through the card.
    sent: Vec<u32>,
    whole: Vec<u32>,
}

impl Screen {
    pub(super) const fn new() -> Screen {
        Screen { since: None, last: None, into_generated: Vec::new(), into_kept: Vec::new(), sent: Vec::new(), whole: Vec::new() }
    }

    fn shown(&mut self, of: &Sent, at: Instant) {
        let us = |d: Duration| d.as_micros().min(u128::from(u32::MAX)) as u32;
        let since = *self.since.get_or_insert(at);
        if let Some(before) = self.last.replace(at) {
            let into = if of.shown == Shown::Kept { &mut self.into_kept } else { &mut self.into_generated };
            into.push(us(at.saturating_duration_since(before)));
        }
        self.sent.push(us(at.saturating_duration_since(of.at)));
        if of.shown == Shown::Kept {
            self.whole.push(us(at.saturating_duration_since(of.since)));
        }
        let over = at.saturating_duration_since(since);
        if over >= ShownMeter::EVERY {
            if let Some(line) = self.summary(over) {
                tracing::info!("{line}");
            }
            *self = Screen { since: Some(at), last: Some(at), ..Screen::new() };
        }
    }

    fn summary(&mut self, over: Duration) -> Option<String> {
        if self.into_generated.is_empty() {
            return None;
        }
        let mut all: Vec<u32> = self.into_generated.iter().chain(&self.into_kept).copied().collect();
        Some(format!(
            "frame generation by the card's clock: {:.1} pictures/s; between two 5th percentile {:.1} ms, median {:.1}, 95th {:.1}, \
             99th {:.1}; median into a generated one {:.1} ms, into the title's {:.1} ms; through the card {:.1} ms after being \
             sent (median; 95th {:.1}); the title's own {:.1} ms after its present",
            all.len() as f64 / over.as_secs_f64().max(1e-3),
            percentile(&mut all, 0.05),
            percentile(&mut all, 0.5),
            percentile(&mut all, 0.95),
            percentile(&mut all, 0.99),
            percentile(&mut self.into_generated, 0.5),
            percentile(&mut self.into_kept, 0.5),
            percentile(&mut self.sent, 0.5),
            percentile(&mut self.sent, 0.95),
            percentile(&mut self.whole, 0.5),
        ))
    }
}

#[cfg(test)]
#[path = "own_tests.rs"]
mod tests;
