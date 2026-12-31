//! Card memory for the bytes of the video planes on their way into their
//! textures (`HLE_VIDEO_DIRECT=1`, off by default).
//!
//! A decoded picture of the city's screens is some 3 MB, and one comes
//! nearly every frame. From the PC's memory the card fetches it over the
//! bus while it copies it into the texture: 0.077 ms for each MB on the
//! graphics queue (an RX 7900 XTX, by what frames took in play), and nothing
//! else runs meanwhile. The console's card reads the picture where the
//! decoder put it. Here the thread that decoded it writes the bytes straight
//! into card memory the CPU maps (`crate::host::Host::card_mapped_buffer`),
//! as it writes them into the PC's memory without this, and what is left for
//! the card is a copy within its own memory.
//!
//! The copy stays, and with it the order: it runs on the graphics queue
//! ahead of the submission's lists as before (`Host::object_send`), so no
//! list reads half a picture, and the texture, its layouts and its views are
//! what they were. The tiling of a texture is the driver's: the card writes
//! it, not the CPU.
//!
//! The bytes lie in one buffer made at the first picture. A piece of it is
//! given back once the submission that copied from it has finished
//! ([`Piece`], `crate::host::retire`). With no piece free, or with no such
//! memory on this PC, the bytes go by the PC's memory as before.

use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

/// The bytes set aside: nine pictures of 3.3 MB (with their rows' padding).
/// A frame has one, seldom two, and the card is a few frames behind at most.
const ROOM: u64 = 32 << 20;
/// `D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT`.
const STEP: u64 = 512;

/// The pieces in use, (offset, length), by offset.
struct Taken(Vec<(u64, u64)>);

impl Taken {
    /// The first free `len` bytes below `room`, in use from here on.
    fn take(&mut self, len: u64, room: u64) -> Option<u64> {
        let len = len.max(1).next_multiple_of(STEP);
        let (mut at, mut place) = (0, self.0.len());
        for (i, &(from, held)) in self.0.iter().enumerate() {
            if from - at >= len {
                place = i;
                break;
            }
            at = from + held;
        }
        if at + len > room {
            return None;
        }
        self.0.insert(place, (at, len));
        Some(at)
    }

    fn give(&mut self, at: u64) {
        self.0.retain(|piece| piece.0 != at);
    }
}

struct Room {
    buffer: ID3D12Resource,
    data: *mut u8,
    taken: Mutex<Taken>,
}
// SAFETY: a D3D12 buffer (free-threaded), mapped for the run; a piece of the
// mapping is written only by the thread that took it.
unsafe impl Send for Room {}
unsafe impl Sync for Room {}

/// A piece of the room, given back when dropped: not before the card has
/// copied from it (`crate::host::retire`).
pub(crate) struct Piece {
    room: &'static Room,
    at: u64,
}

impl Drop for Piece {
    fn drop(&mut self) {
        self.room.taken.lock().unwrap_or_else(|e| e.into_inner()).give(self.at);
    }
}

/// The room, made at the first ask; none with the switch off or on a PC
/// whose card memory the CPU does not map.
fn room() -> Option<&'static Room> {
    static MADE: OnceLock<Option<Room>> = OnceLock::new();
    MADE.get_or_init(|| {
        if !hle_core::switch::on("HLE_VIDEO_DIRECT") {
            return None;
        }
        let made = crate::host::host().filter(|_| crate::cardmem::may_place(ROOM)).and_then(|host| {
            let (buffer, data) = host.card_mapped_buffer(crate::hostmem::Pool::Upload, ROOM)?;
            crate::host::name(&buffer, || "video planes' bytes, in the card's memory".into());
            Some(Room { buffer, data, taken: Mutex::new(Taken(Vec::new())) })
        });
        if made.is_some() {
            tracing::info!("perf: video planes are written straight into the card's memory (HLE_VIDEO_DIRECT)");
        } else {
            tracing::warn!(
                "HLE_VIDEO_DIRECT is on, but 32 MB of card memory the CPU maps could not be had (no resizable BAR, or \
                 the card's memory is nearly full): video planes go by the PC's memory as before, for this run"
            );
        }
        made
    })
    .as_ref()
}

/// `len` bytes for a plane: the buffer, the offset in it, where the CPU
/// writes them (write-combined: written in order, never read), and what
/// gives them back. `None`: they go by the PC's memory.
pub(crate) fn cut(len: u64) -> Option<((ID3D12Resource, u64, *mut u8), Piece)> {
    let room = room()?;
    let at = room.taken.lock().unwrap_or_else(|e| e.into_inner()).take(len, ROOM);
    let Some(at) = at else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(len, "video planes: no room left in the card's memory; by the PC's memory (said once)");
        });
        return None;
    };
    // SAFETY: inside the buffer's mapping ([`Taken::take`]).
    let data = unsafe { room.data.add(at as usize) };
    Some(((room.buffer.clone(), at, data), Piece { room, at }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_given_back_is_taken_again() {
        let mut taken = Taken(Vec::new());
        assert_eq!(taken.take(1000, 4096), Some(0));
        assert_eq!(taken.take(512, 4096), Some(1024));
        assert_eq!(taken.take(2560, 4096), Some(1536));
        assert_eq!(taken.take(1, 4096), None);
        taken.give(1024);
        assert_eq!(taken.take(513, 4096), None);
        assert_eq!(taken.take(512, 4096), Some(1024));
        taken.give(0);
        taken.give(1024);
        // Free pieces that touch are one.
        assert_eq!(taken.take(1536, 4096), Some(0));
        assert_eq!(taken.0, [(0, 1536), (1536, 2560)]);
    }
}
