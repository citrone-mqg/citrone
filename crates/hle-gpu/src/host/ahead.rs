//! The short lists the layer sends ahead of a title submission, kept for
//! that submission's own `ExecuteCommandLists` (`HLE_AHEAD_TOGETHER=1`, off
//! by default).
//!
//! The card begins no submission until 55 to 60 us after it began the one
//! before (measured on an RX 7900 XTX): a list of a few texture copies sent
//! alone leaves it idle for what is left of that, 50 to 85 us each, three or
//! four times a frame. As the first lists of the title's own call the same
//! copies cost the time they take.
//!
//! What keeps it right:
//! - Between two calls the card makes every write visible, and textures and
//!   buffers go back to the common state; between two lists of one call
//!   nothing does. So each list kept here ends with barriers for all it wrote.
//! - The graphics queue runs what it is given in order. Every other send of
//!   the layer's to it lets go what waits here first ([`Host::ahead_go`]).
//! - Lists wait only while their submission is prepared, under the
//!   submission lock, and leave no later than with its first lists
//!   ([`Host::run_lists`]). The submission numbers by which lists, buffers and
//!   textures are let go hold as they did.
//! - Nothing waits once the title's compute queues have a host queue of their
//!   own at work: their lists stand behind a signal that follows these sends
//!   (`Host::sends_signal`), which would come only behind the title's lists.
//! - A list longer than the card's step goes alone, as before ([`short`]).
//!
//! What waiting must not cost: a card with nothing to run could do the copies while the
//! submission is prepared. So a list waits only while the graphics queue has work
//! ([`Host::ahead_unless_busy`]), and goes before the submission itself waits for the card.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{D3D12_PLACED_SUBRESOURCE_FOOTPRINT, ID3D12CommandList};

use super::{Host, turns};
use crate::queues::{COMPUTE, GRAPHICS};

/// Copies of this many bytes from the PC's memory outlast the card's step (66
/// us at the full rate of PCI Express 4.0 x16): sent alone they leave no
/// idle time behind them, and run while the submission is prepared.
const LONG: u64 = 2 << 20;

/// `HLE_AHEAD_TOGETHER=1` (opt-in, read once). Said only when on.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = hle_core::switch::on("HLE_AHEAD_TOGETHER");
        if on {
            tracing::info!("perf: short texture uploads go in the title's own submission (HLE_AHEAD_TOGETHER)");
        }
        on
    })
}

/// [`on`], and on now (`crate::trialcycle` may turn it on and off within a run;
/// a submission asks once).
pub(super) fn active() -> bool {
    on() && crate::trialcycle::holds(crate::trialcycle::TOGETHER)
}

/// Why lists that waited went by themselves after all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(super) enum Alone {
    /// The graphics queue had nothing left to run.
    Idle = 1,
    /// The submission was about to wait for the card.
    Wait = 2,
    /// Something else of the layer's went to the queue.
    Other = 3,
}

/// Whether a queue whose fence was last told to reach `signalled` and has reached
/// `completed` has nothing left to run. (Lists sent and not signalled
/// behind yet are not seen: then the lists go early, as without the wait.)
fn idle(completed: u64, signalled: u64) -> bool {
    completed >= signalled
}

/// Closed lists in the order they are to run, and the calls that each would
/// have been without the wait.
struct Waiting<T> {
    lists: Vec<T>,
    calls: u64,
}

impl<T: Clone> Waiting<T> {
    fn add(&mut self, lists: &[T]) {
        self.lists.extend_from_slice(lists);
        self.calls += 1;
    }

    /// Gives `send` the lists of one call: those that waited, then `own`.
    /// Nothing waits after it. The calls saved up.
    fn send(&mut self, own: &[T], send: impl FnOnce(&[T])) -> u64 {
        self.lists.extend_from_slice(own);
        send(&self.lists);
        self.lists.clear();
        std::mem::take(&mut self.calls)
    }
}

/// [`Waiting`], of the graphics queue's lists.
struct Kept(Waiting<Option<ID3D12CommandList>>);
// SAFETY: closed D3D12 lists (free-threaded objects), used under the lock.
unsafe impl Send for Kept {}

/// Held over the call that sends them, so that whoever finds none waiting
/// sends behind them. Under it are taken only the queue's turn (`turns`) and
/// the card clock's own state (`cardzones::layers_alone`, `layers_gone`), neither of which waits
/// for this.
static KEPT: Mutex<Kept> = Mutex::new(Kept(Waiting { lists: Vec::new(), calls: 0 }));
/// Whether [`KEPT`] holds any: set as they are added and cleared once they
/// are sent, both under its lock.
static ANY: AtomicBool = AtomicBool::new(false);

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether lists wait. Never where the switch is off.
pub(super) fn waiting() -> bool {
    ANY.load(Ordering::Acquire)
}

/// Whether copies of these footprints from upload memory are over within the
/// card's step from one submission to the next ([`LONG`]).
pub(super) fn short(footprints: impl IntoIterator<Item = D3D12_PLACED_SUBRESOURCE_FOOTPRINT>) -> bool {
    footprints.into_iter().map(|f| bytes(&f)).sum::<u64>() < LONG
}

/// The bytes a footprint's rows take.
pub(super) fn bytes(footprint: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT) -> u64 {
    let f = &footprint.Footprint;
    // Block compressed (BC1 to BC5, BC6H and BC7): a row holds four texels' height.
    let rows = if matches!(f.Format.0, 70..=84 | 94..=99) { f.Height.div_ceil(4) } else { f.Height };
    u64::from(f.RowPitch) * u64::from(rows) * u64::from(f.Depth)
}

impl Host {
    /// Whether the short lists ahead of a graphics submission may wait for
    /// its call: asked for, and nothing went to the compute host queue yet.
    /// Under the submission lock, as every signal of the queues' fences is.
    pub(super) fn joins_ahead(&self) -> bool {
        active() && self.signalled[COMPUTE].load(Ordering::Acquire) == 0
    }

    /// Sends `lists`, closed lists of the layer's own, to the graphics queue
    /// ahead of the submission being prepared; with `together` they wait for
    /// its call, and the card's clock hears of them with it ([`Host::card_sent`]
    /// is the caller's otherwise). A list that waits must end with barriers
    /// for all it wrote.
    pub(super) fn send_ahead(&self, lists: &[Option<ID3D12CommandList>], together: bool) {
        if together {
            let mut kept = kept();
            kept.0.add(lists);
            ANY.store(true, Ordering::Release);
            drop(kept);
            self.ahead_unless_busy();
        } else {
            if waiting() {
                crate::cardzones::layers_joined(self);
            }
            self.run_lists(GRAPHICS, lists);
        }
    }

    /// The lists that wait go now if the graphics queue has nothing left to
    /// run: it would stand still until their submission is prepared. Under
    /// the submission lock, on the thread that prepares their submission.
    pub(super) fn ahead_unless_busy(&self) {
        if !waiting() {
            return;
        }
        // SAFETY: our fence.
        let completed = unsafe { self.fences[GRAPHICS].GetCompletedValue() };
        if idle(completed, self.signalled[GRAPHICS].load(Ordering::Acquire)) {
            self.ahead_go_for(true, Alone::Idle);
        }
    }

    /// The lists that wait go now: their submission is about to wait for the
    /// card. On the thread that prepares it.
    pub(super) fn ahead_before_wait(&self) {
        self.ahead_go_for(true, Alone::Wait);
    }

    /// One `ExecuteCommandLists` of `lists` on host queue `queue`, with the
    /// lists that wait for the graphics queue as its first.
    pub(super) fn run_lists(&self, queue: usize, lists: &[Option<ID3D12CommandList>]) {
        if queue == GRAPHICS && waiting() {
            let mut kept = kept();
            if !kept.0.lists.is_empty() {
                let calls = kept.0.send(lists, |all| self.one_call(queue, all));
                ANY.store(false, Ordering::Release);
                drop(kept);
                counted(calls, 0);
                return;
            }
            // (Sent by another thread meanwhile.)
            if lists.is_empty() {
                return;
            }
        }
        self.one_call(queue, lists);
    }

    /// Before anything else of the layer's goes to the graphics queue: the
    /// lists that wait go now, in a call of their own, and the card's clock is told that
    /// they are one of their own. `preparing`: on the thread that prepares their submission.
    pub(super) fn ahead_go(&self, preparing: bool) {
        self.ahead_go_for(preparing, Alone::Other);
    }

    fn ahead_go_for(&self, preparing: bool, why: Alone) {
        if !waiting() {
            return;
        }
        let mut kept = kept();
        if kept.0.lists.is_empty() {
            return;
        }
        if preparing {
            crate::cardzones::layers_alone(self);
        } else {
            crate::cardzones::layers_gone(self);
        }
        let calls = kept.0.send(&[], |all| self.one_call(GRAPHICS, all));
        ANY.store(false, Ordering::Release);
        drop(kept);
        self.card_sent(GRAPHICS);
        counted(calls, why as usize);
    }

    fn one_call(&self, queue: usize, lists: &[Option<ID3D12CommandList>]) {
        if queue == GRAPHICS {
            crate::framebook::add(crate::framebook::Sum::Calls, 1);
        }
        let _turn = turns::turn(queue);
        // SAFETY: closed lists and our queue.
        unsafe { self.queues[queue].ExecuteCommandLists(lists) };
    }
}

/// Sends since the last line that went in the call behind them (0), and
/// that went by themselves after all, by [`Alone`].
static CALLS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Texture copies left out (`crate::texevents::only_last`).
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

/// `n` copies were left out of an upload list.
pub(super) fn left_out(n: u64) {
    LEFT_OUT.fetch_add(n, Ordering::Relaxed);
}

/// `calls` sends left, in the call behind them (`how` 0) or by themselves ([`Alone`]): with the
/// submission's stages timed (`HLE_SUBMIT_STAGES`), a line every few seconds.
fn counted(calls: u64, how: usize) {
    const EVERY: Duration = Duration::from_secs(5);
    static SINCE: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
    crate::framebook::add(
        if how == 0 { crate::framebook::Sum::AheadIn } else { crate::framebook::Sum::AheadAlone },
        calls,
    );
    if !crate::submitzones::stages_on() {
        return;
    }
    CALLS[how].fetch_add(calls, Ordering::Relaxed);
    let (now, frame) = (Instant::now(), crate::frame::current());
    let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((then, first)) = *since else {
        *since = Some((now, frame));
        return;
    };
    let frames = frame.saturating_sub(first);
    if frames == 0 || now.duration_since(then) < EVERY {
        return;
    }
    *since = Some((now, frame));
    let per = |n: &AtomicU64| n.swap(0, Ordering::Relaxed) as f64 / frames as f64;
    tracing::info!(
        "sends ahead (HLE_AHEAD_TOGETHER), per frame over {frames} frames: {:.2} in the call behind them, {:.2} \
         by themselves with nothing on the card, {:.2} before a wait for the card, {:.2} for another send; {:.1} \
         texture copies left out, written over whole by a later one",
        per(&CALLS[0]),
        per(&CALLS[Alone::Idle as usize]),
        per(&CALLS[Alone::Wait as usize]),
        per(&CALLS[Alone::Other as usize]),
        per(&LEFT_OUT)
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::D3D12_SUBRESOURCE_FOOTPRINT;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_BC7_UNORM, DXGI_FORMAT_R8_UNORM};

    #[test]
    fn those_that_waited_run_first_and_in_order() {
        let mut waiting = Waiting { lists: Vec::new(), calls: 0 };
        waiting.add(&[1]);
        waiting.add(&[2, 3]);
        let mut sent = Vec::new();
        assert_eq!(waiting.send(&[7, 8], |all| sent.extend_from_slice(all)), 2);
        assert_eq!(sent, [1, 2, 3, 7, 8]);
        // Nothing of either stays for the next call.
        assert!(waiting.lists.is_empty());
        sent.clear();
        waiting.add(&[4]);
        assert_eq!(waiting.send(&[], |all| sent.extend_from_slice(all)), 1);
        assert_eq!(sent, [4]);
    }

    #[test]
    fn a_queue_that_reached_its_last_signal_has_nothing_to_run() {
        assert!(idle(0, 0));
        assert!(idle(7, 7));
        assert!(!idle(6, 7));
        // (A removed device's fence reads all ones: nothing waits there.)
        assert!(idle(u64::MAX, 7));
    }

    fn placed(format: DXGI_FORMAT, height: u32, pitch: u32) -> D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
        D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: 4, Height: height, Depth: 1, RowPitch: pitch },
        }
    }

    #[test]
    fn a_long_upload_does_not_wait() {
        let plane = placed(DXGI_FORMAT_R8_UNORM, 1024, 1024);
        assert_eq!(bytes(&plane), 1 << 20);
        assert!(short([plane]));
        assert!(!short([plane, plane]));
        assert!(short(std::iter::empty()));
        // A row of a block compressed level is four texels high.
        assert_eq!(bytes(&placed(DXGI_FORMAT_BC7_UNORM, 1024, 4096)), 1 << 20);
        assert_eq!(bytes(&placed(DXGI_FORMAT_BC7_UNORM, 1, 256)), 256);
    }
}
