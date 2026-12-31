//! The mouse as the settings menu hears it. The window's messages are only looked at on their way
//! ([`heard`], from `crate::modules::gameinput::mouse`, on the window's thread): what becomes of
//! them, the title's hold of the pointer included, is decided there as if nobody had looked. What
//! was heard waits here, under a lock of its own, for the menu's next poll ([`take`]), which finds
//! what it is about (`super::look::compact`). The window's thread never waits for the menu's state.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

/// What the mouse did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Did {
    /// It moved, its left button `held` or not.
    Moved { held: bool },
    Pressed,
    LetGo,
    /// The wheel turned by this much ([`NOTCH`] each, away from the player positive).
    Wheel(i32),
}

/// A notch of the wheel.
pub(super) const NOTCH: i32 = wm::WHEEL_DELTA as i32;

/// What the mouse did and where: the part of the window's width and of its height left of it and
/// above it, 0 to 1 (nothing for the wheel).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Heard {
    pub(super) did: Did,
    pub(super) at: [f32; 2],
}

/// More than this between two polls is a menu nobody polls: the rest is not kept.
const MOST: usize = 64;

static HEARD: Mutex<Vec<Heard>> = Mutex::new(Vec::new());
/// Whether [`HEARD`] has anything: all a poll reads while it has not.
static ANY: AtomicBool = AtomicBool::new(false);

fn list() -> MutexGuard<'static, Vec<Heard>> {
    HEARD.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a window's message says of the mouse.
fn did(message: u32, wparam: usize) -> Option<Did> {
    /// `MK_LBUTTON`.
    const LEFT_HELD: usize = 1;
    Some(match message {
        wm::WM_MOUSEMOVE => Did::Moved { held: wparam & LEFT_HELD != 0 },
        wm::WM_LBUTTONDOWN => Did::Pressed,
        wm::WM_LBUTTONUP => Did::LetGo,
        wm::WM_MOUSEWHEEL => Did::Wheel(i32::from((wparam >> 16) as u16 as i16)),
        _ => return None,
    })
}

/// Adds `new` to what waits: one move, and one turn of the wheel, for several in a row.
fn add(list: &mut Vec<Heard>, new: Heard) {
    if let Some(last) = list.last_mut() {
        match (last.did, new.did) {
            (Did::Moved { held }, Did::Moved { held: now }) if held == now => {
                last.at = new.at;
                return;
            }
            (Did::Wheel(turned), Did::Wheel(more)) => {
                last.did = Did::Wheel(turned.saturating_add(more));
                return;
            }
            _ => {}
        }
    }
    if list.len() < MOST {
        list.push(new);
    }
}

/// A message of the window the picture is in, on its way. Only while the menu is open is anything
/// of it kept.
pub(crate) fn heard(hwnd: HWND, message: u32, wparam: usize, lparam: isize) {
    if !super::menu_open() {
        return;
    }
    let Some(did) = did(message, wparam) else { return };
    let at = if matches!(did, Did::Wheel(_)) {
        [0.0; 2]
    } else {
        let mut client = RECT::default();
        // SAFETY: a plain query of the window whose message this is, into a rectangle of ours.
        if unsafe { wm::GetClientRect(hwnd, &mut client) } == 0 || client.right <= 0 || client.bottom <= 0 {
            return;
        }
        // (Signed: past the left or upper edge while a button is held.)
        let (x, y) = (lparam as u16 as i16, (lparam >> 16) as u16 as i16);
        [f32::from(x) / client.right as f32, f32::from(y) / client.bottom as f32]
    };
    add(&mut list(), Heard { did, at });
    ANY.store(true, Ordering::Release);
}

/// What was heard since the last time.
pub(super) fn take() -> Vec<Heard> {
    if ANY.swap(false, Ordering::Acquire) { std::mem::take(&mut *list()) } else { Vec::new() }
}

/// Where something heard is on a panel `size` large as it was painted: `stands` is the panel's place
/// on an output `output` large, which fills the window. Beside the panel it is past its edges.
pub(super) fn on_panel(
    at: [f32; 2],
    output: (u32, u32),
    stands: (u32, u32, u32, u32),
    size: (u32, u32),
) -> (f32, f32) {
    let along = |at: f32, output: u32, from: u32, drawn: u32, size: u32| {
        (at * output as f32 - from as f32) * size as f32 / drawn.max(1) as f32
    };
    let (left, top, width, height) = stands;
    (along(at[0], output.0, left, width, size.0), along(at[1], output.1, top, height, size.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn moved(held: bool, x: f32) -> Heard {
        Heard { did: Did::Moved { held }, at: [x, 0.5] }
    }

    #[test]
    fn the_messages_of_the_mouse_and_no_others() {
        assert_eq!(did(wm::WM_MOUSEMOVE, 1), Some(Did::Moved { held: true }));
        assert_eq!(did(wm::WM_MOUSEMOVE, 2), Some(Did::Moved { held: false }));
        assert_eq!(did(wm::WM_LBUTTONDOWN, 1), Some(Did::Pressed));
        assert_eq!(did(wm::WM_LBUTTONUP, 0), Some(Did::LetGo));
        assert_eq!(did(wm::WM_MOUSEWHEEL, 120 << 16), Some(Did::Wheel(NOTCH)));
        assert_eq!(did(wm::WM_MOUSEWHEEL, usize::from(-240i16 as u16) << 16), Some(Did::Wheel(-2 * NOTCH)));
        for message in [wm::WM_INPUT, wm::WM_KEYDOWN, wm::WM_RBUTTONDOWN, wm::WM_SETCURSOR] {
            assert_eq!(did(message, 0), None);
        }
    }

    #[test]
    fn moves_in_a_row_are_one_and_a_press_between_them_stays() {
        let mut list = Vec::new();
        let pressed = Heard { did: Did::Pressed, at: [0.2, 0.5] };
        for new in [moved(false, 0.1), moved(false, 0.2), pressed, moved(true, 0.3), moved(true, 0.4), moved(false, 0.5)] {
            add(&mut list, new);
        }
        assert_eq!(list, [moved(false, 0.2), pressed, moved(true, 0.4), moved(false, 0.5)]);
        let wheel = |by| Heard { did: Did::Wheel(by), at: [0.0; 2] };
        let mut list = vec![wheel(40)];
        add(&mut list, wheel(80));
        assert_eq!(list, [wheel(120)]);
    }

    #[test]
    fn a_menu_nobody_polls_does_not_fill_the_memory() {
        let mut list = Vec::new();
        for n in 0..1000 {
            add(&mut list, moved(n % 2 == 0, 0.0));
        }
        assert_eq!(list.len(), MOST);
    }

    #[test]
    fn a_place_in_the_window_is_found_on_the_panel() {
        // A panel of 680 by 1392 at (24, 24) of 2560 by 1440.
        let on = |x: f32, y: f32| {
            on_panel([x / 2560.0, y / 1440.0], (2560, 1440), (24, 24, 680, 1392), (680, 1392))
        };
        let near = |(x, y): (f32, f32), (a, b): (f32, f32)| (x - a).abs() < 0.01 && (y - b).abs() < 0.01;
        assert!(near(on(24.0, 24.0), (0.0, 0.0)));
        assert!(near(on(364.0, 720.0), (340.0, 696.0)));
        assert!(near(on(0.0, 0.0), (-24.0, -24.0)));
        // Drawn half as wide, for a window that stretches it back: the same place of the picture.
        let (x, _) = on_panel([194.0 / 2560.0, 0.5], (2560, 1440), (24, 24, 340, 1392), (680, 1392));
        assert!((x - 340.0).abs() < 0.01);
    }
}
