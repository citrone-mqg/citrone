//! What the game runs on and how it does, for the settings menu: the output's size, whether it is
//! an HDR one, the monitor's refresh rate, the title's frame rate and the card's memory. Asked by
//! the menu while it is open, once a second at most; every figure is one the layer already keeps,
//! so that nothing here costs a frame anything. Only the refresh rate is asked of Windows
//! ([`refresh_rate`]), once as the menu opens.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// The output the menu was last drawn on, as `width << 32 | height` (0: none yet).
static OUTPUT: AtomicU64 = AtomicU64::new(0);

/// The menu is drawn on an output `width` x `height`.
pub(super) fn drawn_on((width, height): (u32, u32)) {
    OUTPUT.store(u64::from(width) << 32 | u64::from(height), Relaxed);
}

/// The size of the output the menu was last drawn on; none before the first time.
pub fn output() -> Option<(u32, u32)> {
    match OUTPUT.load(Relaxed) {
        0 => None,
        v => Some(((v >> 32) as u32, v as u32)),
    }
}

/// Where the menu stands on that output, while it shows: its left and upper edges, its width and
/// its height.
pub fn menu_at() -> Option<(u32, u32, u32, u32)> {
    super::standing(super::Place::Middle)
}

/// Whether the picture goes out in HDR.
pub fn hdr() -> bool {
    crate::hdr::hdr_active()
}

/// Whether frames are generated between the title's own (which [`Rate`] does not count).
pub fn generated() -> bool {
    super::perf::generation().0 > 1
}

/// The card's memory in use and its budget, in bytes, as the layer last went by them. None where
/// the system names none, or in the moment they are being asked for.
pub fn memory() -> Option<[u64; 2]> {
    crate::cardmem::last_figures().map(|f| [f.used, f.budget])
}

/// Draws a frame under which the title does not show its world but a menu or its map
/// ([`crate::playtime`] tells play from them by the same count).
const WORLD: u64 = 1300;
/// A rate over less time than this is not one.
const LEAST: Duration = Duration::from_millis(300);

/// The title's frame rate from one look to the next, of its world only: a menu's or the map's frames
/// come at another rate.
pub struct Rate {
    at: Instant,
    frames: u64,
    draws: u64,
}

impl Rate {
    /// Counts from now on.
    pub fn start() -> Rate {
        Rate { at: Instant::now(), frames: crate::frame::current(), draws: crate::draw::drawn() }
    }

    /// The rate since the last look, which this one becomes. None out of the world; none too, the
    /// last look kept, where it is too near.
    pub fn look(&mut self) -> Option<f32> {
        let over = self.at.elapsed();
        if over < LEAST {
            return None;
        }
        let before = std::mem::replace(self, Rate::start());
        rate(self.frames.saturating_sub(before.frames), self.draws.saturating_sub(before.draws), over)
    }
}

/// The rate of `frames` with `draws` in all of them over a time, if they show the world.
fn rate(frames: u64, draws: u64, over: Duration) -> Option<f32> {
    (frames > 0 && draws / frames >= WORLD).then(|| frames as f32 / over.as_secs_f32())
}

/// The refresh rate, in Hz, of the monitor the game's window is on: the largest visible window of
/// this process. None where Windows does not say it.
pub fn refresh_rate() -> Option<u32> {
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MONITORINFOEXW, MonitorFromWindow,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClientRect, GetWindowThreadProcessId, IsWindowVisible,
    };
    use windows::core::{BOOL, PCWSTR};

    /// The largest window so far, and its pixels.
    type Largest = Option<(HWND, i64)>;

    extern "system" fn visit(hwnd: HWND, found: LPARAM) -> BOOL {
        let (mut process, mut client) = (0, RECT::default());
        // SAFETY: a window handle from the enumeration; `found` is the caller's `Largest`, which
        // outlives the enumeration.
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut process));
            if process == std::process::id() && IsWindowVisible(hwnd).as_bool() && GetClientRect(hwnd, &mut client).is_ok() {
                let pixels = i64::from(client.right) * i64::from(client.bottom);
                let found = &mut *(found.0 as *mut Largest);
                if pixels > 0 && found.as_ref().is_none_or(|f| pixels > f.1) {
                    *found = Some((hwnd, pixels));
                }
            }
        }
        true.into()
    }

    let mut found: Largest = None;
    // SAFETY: the callback only writes `found`, which outlives the call.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut found as isize)) };
    let (hwnd, _) = found?;
    let mut monitor = MONITORINFOEXW::default();
    monitor.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    // SAFETY: plain queries into structures of ours, their sizes in them; the monitor's name ends
    // in a zero and lives through the call.
    let known = unsafe {
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), (&raw mut monitor).cast::<MONITORINFO>())
            .as_bool()
            && EnumDisplaySettingsW(PCWSTR(monitor.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool()
    };
    // (0 and 1 stand for "the hardware's own", which is no figure.)
    (known && mode.dmDisplayFrequency > 1).then_some(mode.dmDisplayFrequency)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_is_of_the_world_only() {
        let second = Duration::from_secs(1);
        assert_eq!(rate(60, 60 * 5000, second), Some(60.0));
        assert_eq!(rate(60, 60 * 5000, second * 2), Some(30.0));
        // The map, a menu, and nothing at all.
        assert_eq!(rate(90, 90 * 900, second), None);
        assert_eq!(rate(120, 120 * 15, second), None);
        assert_eq!(rate(0, 0, second), None);
    }

    #[test]
    fn two_looks_in_a_row_are_one() {
        let mut rate = Rate::start();
        let at = rate.at;
        assert_eq!(rate.look(), None);
        assert_eq!(rate.at, at);
    }
}
