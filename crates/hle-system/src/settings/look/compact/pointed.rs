//! The pointer over the menu. A press counts when the button is let go on the part it went down on,
//! so that nothing of it is left for the title once the menu is gone. A first press on a row takes
//! it in hand, the next one opens it or steps its value; on the scale of its values the mark goes
//! with the pointer, and the value is set when the button is let go. The wheel goes through the
//! rows. Nothing is painted for a pointer that only passes.

use std::sync::PoisonError;

use hle_gpu::overlay::facts;

use super::super::super::pointer::{self, Did};
use super::super::super::search::{ERASE, SEARCH};
use super::super::super::{State, confirm, notes, reasons};
use super::super::{Item, values_of};
use super::menu::{BACK, CONFIRM, LEFT, NEXT_PAGE, PREV_PAGE, RESET, RESET_ALL, RIGHT};
use super::paint::{self, Layout, Part, Slide};
use super::{SHOWN, View, asking, finding, notice, on, section, tabs};

/// The keys at the foot that a press of the button does as well; the others are held.
const PRESSED: u32 = CONFIRM | BACK | RESET | RESET_ALL | PREV_PAGE | NEXT_PAGE | SEARCH | ERASE;

/// What the pointer has begun.
#[derive(Default)]
pub(super) struct Pointed {
    /// What the button went down on.
    pressed: Option<Part>,
    drag: Option<Drag>,
    /// What is turned of the wheel's next notch.
    wheel: i32,
}

/// The mark of a row's scale, held.
struct Drag {
    item: Item,
    slide: Slide,
    /// The value it is on; the row has it once the button is let go.
    to: usize,
}

/// The value a row shows while the pointer holds its mark.
pub(super) fn held(s: &State, item: Item) -> Option<usize> {
    s.menu.look.own.pointed.drag.as_ref().filter(|d| d.item == item).map(|d| d.to)
}

/// Takes what the mouse did since the last poll; `away` while the panel is out of the way. True if
/// it is to be painted again.
pub(in crate::settings) fn poll(s: &mut State, away: bool) -> bool {
    let heard = pointer::take();
    if heard.is_empty() || !on() {
        return false;
    }
    if away {
        s.menu.look.own.pointed = Pointed::default();
        return false;
    }
    let mut paint = false;
    for h in heard {
        // (Closed by one of them, or out of the title's hands: the rest is nobody's.)
        if !super::super::super::menu_open() {
            return false;
        }
        paint |= match h.did {
            Did::Wheel(by) => wheel(s, by),
            Did::Pressed => press(s, h.at),
            Did::Moved { held } => moved(s, h.at, held),
            Did::LetGo => let_go(s, h.at),
        };
        notes::gather(s);
    }
    paint
}

/// A press of a key takes the mark out of the pointer's hands, its value not set.
pub(super) fn forget(s: &mut State) {
    s.menu.look.own.pointed = Pointed::default();
}

/// The panel that shows as it is laid out, and where `at` of the window is on it.
fn shown(at: [f32; 2]) -> Option<(View, Layout, f32, f32)> {
    let output = facts::output()?;
    let stands = facts::menu_at()?;
    let v = SHOWN.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
    let l = paint::layout(&v, output)?;
    let (x, y) = pointer::on_panel(at, output, stands, l.size);
    Some((v, l, x, y))
}

/// How far along the panel `at` of the window is.
fn across(at: [f32; 2], slide: &Slide) -> Option<f32> {
    Some(pointer::on_panel(at, facts::output()?, facts::menu_at()?, slide.size).0)
}

fn press(s: &mut State, at: [f32; 2]) -> bool {
    forget(s);
    let Some((v, l, x, y)) = shown(at) else { return false };
    let part = l.at(&v, x, y);
    s.menu.look.own.pointed.pressed = part;
    let Some(Part::Scale(i)) = part else { return false };
    let (Some(&item), Some(slide)) = (section(s).get(i), l.slide(&v, i)) else { return false };
    if asking(s).is_some() {
        return false;
    }
    take_in_hand(s, i);
    let to = slide.value(x);
    s.menu.look.own.pointed.drag = Some(Drag { item, slide, to });
    true
}

fn moved(s: &mut State, at: [f32; 2], held: bool) -> bool {
    if !held {
        // (Let go where this window did not hear it.)
        s.menu.look.own.pointed.pressed = None;
        return set(s);
    }
    let Some(drag) = &mut s.menu.look.own.pointed.drag else { return false };
    let Some(x) = across(at, &drag.slide) else { return false };
    let to = drag.slide.value(x);
    std::mem::replace(&mut drag.to, to) != to
}

fn let_go(s: &mut State, at: [f32; 2]) -> bool {
    let pressed = s.menu.look.own.pointed.pressed.take();
    if s.menu.look.own.pointed.drag.is_some() {
        moved(s, at, true);
        return set(s);
    }
    let Some(part) = pressed else { return false };
    let Some((v, l, x, y)) = shown(at) else { return false };
    if l.at(&v, x, y) != Some(part) {
        return false;
    }
    if !finding::at_letters(s) {
        s.menu.look.pad = false;
    }
    click(s, part);
    true
}

/// The value the mark was let go on, given to its row. True if a mark was held.
fn set(s: &mut State) -> bool {
    let Some(Drag { item, to, .. }) = s.menu.look.own.pointed.drag.take() else { return false };
    let other = values_of(s, &item).is_some_and(|(n, now)| to < n && to != now);
    if other && reasons::of(s, item).is_none() && asking(s).is_none() {
        s.menu.note = None;
        confirm::listen(s, true);
        super::super::set_to(s, item, to);
        confirm::listen(s, false);
        notice(s, &[item]);
    }
    true
}

/// What a press of the button does on each part.
fn click(s: &mut State, part: Part) {
    let act = |s: &mut State, act: u32| super::super::act_on(s, act);
    if asking(s).is_some() {
        // The answers and nothing else.
        if let Part::Key(key) = part
            && key & PRESSED != 0
        {
            act(s, key);
        }
        return;
    }
    let in_hand = s.menu.look.row.get(s.menu.look.tab).copied().unwrap_or(0);
    match part {
        Part::Key(key) if key & PRESSED != 0 => act(s, key),
        Part::Tab(i) if i < tabs(s).len() => {
            let look = &mut s.menu.look;
            (look.tab, look.choosing) = (i, None);
            s.menu.note = None;
            notice(s, &[]);
        }
        Part::Row(i) if i == in_hand => act(s, CONFIRM),
        Part::Less(i) if i == in_hand => act(s, LEFT),
        Part::More(i) if i == in_hand => act(s, RIGHT),
        Part::Row(i) | Part::Less(i) | Part::More(i) => take_in_hand(s, i),
        Part::Value(k) if s.menu.look.choosing.is_some() => {
            s.menu.look.choosing = Some(k);
            act(s, CONFIRM);
        }
        Part::Letter(i) => finding::letter(s, i),
        // (A press on a scale holds its mark; a key that is held has no press.)
        Part::Key(_) | Part::Tab(_) | Part::Value(_) | Part::Scale(_) => {}
    }
}

/// Row `i` of the section in hand.
fn take_in_hand(s: &mut State, i: usize) {
    let sections = tabs(s).len();
    let look = &mut s.menu.look;
    look.row.resize(sections, 0);
    look.tab = look.tab.min(sections.saturating_sub(1));
    if let Some(row) = look.row.get_mut(look.tab) {
        *row = i;
    }
    look.choosing = None;
    s.menu.note = None;
}

/// The wheel: a row, or a value of the list, for each notch, as far as they go.
fn wheel(s: &mut State, by: i32) -> bool {
    let pointed = &mut s.menu.look.own.pointed;
    if pointed.drag.is_some() {
        return false;
    }
    let steps;
    (steps, pointed.wheel) = notches(pointed.wheel, by);
    if steps == 0 || asking(s).is_some() || finding::at_letters(s) {
        return false;
    }
    let list = section(s);
    let at = s.menu.look.row.get(s.menu.look.tab).copied().unwrap_or(0).min(list.len().saturating_sub(1));
    if let Some(k) = s.menu.look.choosing {
        let n = list.get(at).and_then(|item| values_of(s, item)).map_or(0, |v| v.0);
        let to = stepped(k, steps, n);
        s.menu.look.choosing = Some(to);
        return to != k;
    }
    let to = stepped(at, steps, list.len());
    if to != at {
        take_in_hand(s, to);
    }
    to != at
}

/// The notches in what the wheel turned, with what was `left` from before, and what is left now.
fn notches(left: i32, by: i32) -> (i32, i32) {
    // (Turned back, it begins again.)
    let all = if left.signum() * by.signum() < 0 { by } else { left.saturating_add(by) };
    (all / pointer::NOTCH, all % pointer::NOTCH)
}

/// `at` of `n`, `steps` nearer to the first.
fn stepped(at: usize, steps: i32, n: usize) -> usize {
    let far = steps.unsigned_abs() as usize;
    if steps > 0 { at.saturating_sub(far) } else { (at + far).min(n.saturating_sub(1)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wheel_with_fine_steps_goes_a_row_for_a_whole_notch() {
        assert_eq!(notches(0, 120), (1, 0));
        assert_eq!(notches(0, -240), (-2, 0));
        assert_eq!(notches(0, 50), (0, 50));
        assert_eq!(notches(100, 50), (1, 30));
        assert_eq!(notches(100, -50), (0, -50));
    }

    #[test]
    fn the_wheel_stops_at_both_ends() {
        assert_eq!(stepped(3, 1, 10), 2);
        assert_eq!(stepped(1, 5, 10), 0);
        assert_eq!(stepped(8, -5, 10), 9);
        assert_eq!(stepped(0, -1, 0), 0);
    }
}
