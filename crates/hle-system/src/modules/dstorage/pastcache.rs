//! What a request brings into the title's memory, written past the
//! processor's caches (`HLE_READS_PAST_CACHE=1`, off by default).
//!
//! While the player drives, up to 80 MB land in the title's memory in one
//! frame, on threads of ours. Written the usual way, each line is first read
//! into the cache, and pushes out one that a thread the frame waits for was
//! using. Stores that go past the caches leave them as they were, and cost
//! memory one write instead of a read and a write.
//!
//! On the console next to none of these bytes is read by the processor
//! again. Here the geometry among them is, once: a thread of ours copies it
//! into upload memory for the card (`crate::pieces` of `hle-gpu`), some three or
//! four frames later (estimated), when most of it had left the cache anyway.
//! One that comes sooner reads it from memory, and pays for it. In frames recorded in
//! play and run again on a Ryzen 9 5900X beside such a load, part of the time
//! it added to them went; not measured in play.
//!
//! Only for the last stage into the title's own memory: a buffer of ours
//! ([`super::Destination::Buffer`]) is read again at once, to be detiled, and
//! so are the bytes the store keeps. What is inflated goes to `out` a piece
//! at a time from memory of the thread's own, which stays in its cache: zlib
//! reads back what it wrote last.

use std::cell::RefCell;
use std::sync::OnceLock;

use super::{HRESULT, INVALID_DATA};

/// Inflated at a time: well over zlib's 32 KB window (which it copies aside
/// at every piece's end), well under a core's second-level cache.
const PIECE: usize = 128 << 10;

/// Shorter ones are written the usual way: they push little out, and the
/// title may read a small one at once (a header, a table).
const LEAST: usize = 4 << 10;

/// `HLE_READS_PAST_CACHE=1` on a processor with the stores for it (AVX);
/// read once, said only when asked for.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = hle_core::switch::on("HLE_READS_PAST_CACHE");
        if asked {
            tracing::info!(
                can = can(),
                "dstorage: what lands in the title's memory is written past the processor's caches (HLE_READS_PAST_CACHE)"
            );
        }
        asked && can()
    })
}

/// Whether as many bytes at `from` as `out` holds lie apart from it (else a
/// copy goes the usual way).
pub(super) fn apart(from: *const u8, out: &[u8]) -> bool {
    let (from, to) = (from as usize, out.as_ptr() as usize);
    from.abs_diff(to) >= out.len()
}

fn can() -> bool {
    cfg!(target_arch = "x86_64") && std::arch::is_x86_feature_detected!("avx")
}

/// `from` into `out`, as long: whole lines past the caches, the bytes before
/// the first and after the last the usual way. Whoever is told of them is
/// told after [`fence`].
pub(super) fn copy(out: &mut [u8], from: &[u8]) {
    assert_eq!(out.len(), from.len());
    if from.len() < LEAST || !can() {
        out.copy_from_slice(from);
        return;
    }
    // SAFETY: as long as each other, and apart (`out` is borrowed alone);
    // the processor has AVX.
    unsafe { stream(out.as_mut_ptr(), from.as_ptr(), from.len()) }
}

/// # Safety
/// `out` and `from` are `len` bytes each, apart, writable and readable, and
/// the processor has AVX.
#[target_feature(enable = "avx")]
unsafe fn stream(out: *mut u8, from: *const u8, len: usize) {
    use std::arch::x86_64::{_mm256_loadu_si256, _mm256_stream_si256};
    const LINE: usize = 64;
    let head = out.align_offset(LINE).min(len);
    // SAFETY: every access is inside the `len` bytes the caller vouches for,
    // and the stores are at whole lines from `head` on.
    unsafe {
        std::ptr::copy_nonoverlapping(from, out, head);
        let mut at = head;
        while at + LINE <= len {
            let first = _mm256_loadu_si256(from.add(at).cast());
            let second = _mm256_loadu_si256(from.add(at + 32).cast());
            _mm256_stream_si256(out.add(at).cast(), first);
            _mm256_stream_si256(out.add(at + 32).cast(), second);
            at += LINE;
        }
        std::ptr::copy_nonoverlapping(from.add(at), out.add(at), len - at);
    }
}

/// What [`copy`] wrote is in memory before any store after this: before a
/// status entry, or a word to the GPU side.
pub(super) fn fence() {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE is part of x86-64.
    unsafe {
        std::arch::x86_64::_mm_sfence()
    };
}

/// [`super::inflate_into`] past the caches: the same bytes and the same
/// result for any source and size.
pub(super) fn inflate(source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    if out.len() < LEAST {
        return super::inflate_into(source, out);
    }
    thread_local! {
        static STATE: RefCell<(zlib_rs::Inflate, Vec<u8>)> =
            RefCell::new((zlib_rs::Inflate::new(true, 15), vec![0; PIECE]));
    }
    STATE.with_borrow_mut(|(state, piece)| {
        state.reset(true);
        let (mut in_pos, mut out_pos) = (0usize, 0usize);
        let status = loop {
            // (Full with the stream's end not seen yet: a call with no room,
            // as `inflate_into` makes, which reads the end or finds too much.)
            let room = PIECE.min(out.len() - out_pos);
            let told = state.decompress(&source[in_pos..], &mut piece[..room], zlib_rs::InflateFlush::NoFlush);
            let (next_in, next_out) = (state.total_in() as usize, state.total_out() as usize);
            // What came before an error is written too, as in place.
            copy(&mut out[out_pos..next_out], &piece[..next_out - out_pos]);
            let still = next_in == in_pos && next_out == out_pos;
            (in_pos, out_pos) = (next_in, next_out);
            match told {
                Ok(zlib_rs::Status::Ok) if still => break Ok(zlib_rs::Status::BufError),
                Ok(zlib_rs::Status::Ok) => {}
                other => break other,
            }
        };
        match status {
            Ok(zlib_rs::Status::StreamEnd) => Ok(out_pos),
            other => {
                tracing::debug!(?other, "dstorage: zlib stream");
                Err(INVALID_DATA)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// xorshift64.
    fn next(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    /// `len` bytes, runs and repeats among noise, so that a stream of them
    /// refers back across the pieces.
    fn bytes(len: usize, seed: &mut u64) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::with_capacity(len + 512);
        while out.len() < len {
            let n = (next(seed) % 400) as usize + 1;
            match next(seed) % 3 {
                0 => out.extend((0..n).map(|_| next(seed) as u8)),
                1 => out.extend(std::iter::repeat_n(next(seed) as u8, n)),
                _ => {
                    let back = (next(seed) % 32_000) as usize + 1;
                    let from = out.len().saturating_sub(back);
                    let part: Vec<u8> = out[from..].iter().copied().take(n).collect();
                    out.extend(part);
                }
            }
        }
        out.truncate(len);
        out
    }

    fn deflated(bytes: &[u8]) -> Vec<u8> {
        let mut state = zlib_rs::Deflate::new(6, true, 15);
        let mut out = vec![0; bytes.len() + bytes.len() / 100 + 1024];
        let told = state.compress(bytes, &mut out, zlib_rs::DeflateFlush::Finish);
        assert!(matches!(told, Ok(zlib_rs::Status::StreamEnd)), "{told:?}");
        out.truncate(state.total_out() as usize);
        out
    }

    #[test]
    fn a_copy_is_the_same_bytes_at_any_length_and_alignment() {
        let mut seed = 0x1226;
        let from = bytes(300_000, &mut seed);
        for round in 0..400 {
            let (at, to) = ((next(&mut seed) % 97) as usize, (next(&mut seed) % 97) as usize);
            let len = match round % 4 {
                0 => (next(&mut seed) % 200) as usize,
                1 => LEAST - 3 + (next(&mut seed) % 7) as usize,
                _ => (next(&mut seed) % 200_000) as usize,
            };
            let mut out = vec![0xA5u8; to + len + 80];
            copy(&mut out[to..to + len], &from[at..at + len]);
            fence();
            assert!(out[to..to + len] == from[at..at + len], "{len} bytes from {at} to {to}");
            assert!(out[..to].iter().chain(&out[to + len..]).all(|&b| b == 0xA5), "{len} bytes ran over");
        }
    }

    #[test]
    fn bytes_that_overlap_are_told_from_those_apart() {
        let memory = [0u8; 300];
        let out = &memory[100..200];
        for (from, is) in [(0, true), (1, false), (100, false), (199, false), (200, true)] {
            assert_eq!(apart(memory[from..].as_ptr(), out), is, "{from}");
        }
    }

    /// Whole streams, streams longer than their destination, shorter ones,
    /// cut ones and broken ones: the same result as in place, and the same
    /// bytes wherever the result is good.
    #[test]
    fn inflating_past_the_caches_is_inflating() {
        let mut seed = 0x2712;
        for round in 0..220usize {
            let len = match round % 5 {
                0 => LEAST + (next(&mut seed) % 5000) as usize,
                1 => PIECE * (1 + round % 3),
                2 => PIECE * (1 + round % 3) + 1,
                3 => PIECE - 1,
                _ => (next(&mut seed) % 700_000) as usize + 1,
            };
            let whole = bytes(len, &mut seed);
            let mut source = deflated(&whole);
            let size = match round % 4 {
                0 | 1 => len,
                2 => len + (next(&mut seed) % 9000) as usize,
                _ => len - ((next(&mut seed) as usize) % len.min(3000)),
            };
            match round % 11 {
                9 => source.truncate(source.len() - 1 - (next(&mut seed) as usize) % (source.len() / 2)),
                10 => {
                    let at = 2 + (next(&mut seed) as usize) % (source.len() - 2);
                    source[at] ^= 1 << (round % 8);
                }
                _ => {}
            }
            let to = (next(&mut seed) % 70) as usize;
            let mut usual = vec![0x5Au8; to + size + 70];
            let mut past = usual.clone();
            let a = super::super::inflate_into(&source, &mut usual[to..to + size]);
            let b = inflate(&source, &mut past[to..to + size]);
            fence();
            assert_eq!(a, b, "round {round}: {len} bytes into {size}");
            if let Ok(n) = a {
                assert!(usual[to..to + n] == past[to..to + n], "round {round}: {len} bytes into {size} differ");
                // (In place, zlib may write past the last byte it says it made; here nothing does.)
                assert!(past[to + n..to + size].iter().all(|&b| b == 0x5A), "round {round}: written past the end");
            }
            if size >= len && !matches!(round % 11, 9 | 10) {
                assert_eq!(b, Ok(len), "round {round}");
                assert!(past[to..to + len] == whole[..]);
            }
            assert!(past[..to].iter().chain(&past[to + size..]).all(|&b| b == 0x5A), "round {round} ran over");
        }
    }

    /// One thread's streams follow each other: nothing of one is left for the next.
    #[test]
    fn a_broken_stream_leaves_nothing_for_the_next() {
        let mut seed = 7;
        let whole = bytes(300_000, &mut seed);
        let source = deflated(&whole);
        let mut out = vec![0; whole.len()];
        for cut in [1, 100, source.len() / 2] {
            assert_eq!(inflate(&source[..source.len() - cut], &mut out), Err(INVALID_DATA));
            out.fill(0);
            assert_eq!(inflate(&source, &mut out), Ok(whole.len()));
            assert!(out == whole);
        }
    }
}
