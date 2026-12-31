//! How the performance counter looks and where it stands, from the settings
//! menu (live) or the start (`HLE_PANEL_*`, set by `hle run` from the menu's
//! file): the corner it sits in or the middle of the top, how solid its
//! ground is and of which colour, how large it is, and which parts show.

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use hle_core::palette::{self, Rgb};

use super::Rect;

/// A part of the counter that can be hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The frame time and the 1 % low after the rate (the one line).
    SmallDetail = 0,
}

/// Each part's start variable and key in the menu's file.
pub const PARTS: [(Part, &str); 1] = [(Part::SmallDetail, "panel_small_detail")];

const UNREAD: u32 = u32::MAX;
/// The hidden parts, a bit each ([`UNREAD`] until the start was read).
static HIDDEN: AtomicU32 = AtomicU32::new(UNREAD);
/// The [`Spot`] chosen (`u8::MAX` unread).
static CORNER: AtomicU8 = AtomicU8::new(u8::MAX);
/// The ground's strength in percent (`u8::MAX` unread).
static OPACITY: AtomicU8 = AtomicU8::new(u8::MAX);
/// The background's colour, an index into [`COLOURS`] (`u8::MAX` unread).
static COLOUR: AtomicU8 = AtomicU8::new(u8::MAX);

/// The ground's colours by their keys in the menu's file, the default first (which stands for any
/// key of before the counter had the palette's colours).
pub const COLOURS: [(&str, Rgb); 2] = [("graphite", palette::CARD), ("black", palette::DEEP)];

/// The ground's colour.
pub fn background() -> Rgb {
    let mut i = COLOUR.load(Ordering::Relaxed);
    if i == u8::MAX {
        i = colour_of(&var("panel_color").unwrap_or_default());
        COLOUR.store(i, Ordering::Relaxed);
    }
    COLOURS[usize::from(i).min(COLOURS.len() - 1)].1
}

fn colour_of(value: &str) -> u8 {
    COLOURS.iter().position(|c| c.0 == value.trim()).unwrap_or(0) as u8
}

/// Where the counter can stand: the output's corners, and the middle of its top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    TopLeft = 0,
    TopRight,
    BottomLeft,
    BottomRight,
    TopCentre,
}

/// Every spot, in [`Spot`]'s order.
const SPOTS: [Spot; 5] = [Spot::TopLeft, Spot::TopRight, Spot::BottomLeft, Spot::BottomRight, Spot::TopCentre];

fn var(key: &str) -> Option<String> {
    std::env::var(format!("HLE_{}", key.to_ascii_uppercase())).ok().filter(|v| !v.trim().is_empty())
}

fn spot_of(value: &str) -> Spot {
    match value.trim() {
        "top-right" | "right" => Spot::TopRight,
        "bottom-left" => Spot::BottomLeft,
        "bottom-right" => Spot::BottomRight,
        "top-center" | "top-centre" | "top" => Spot::TopCentre,
        _ => Spot::TopLeft,
    }
}

/// How solid the ground is unless chosen, percent: the palette's text reads on it over a bright
/// picture too.
const OPACITY_DEFAULT: u8 = 75;

fn opacity_of(value: &str) -> u8 {
    value.trim().parse::<u32>().map_or(OPACITY_DEFAULT, |p| p.min(100) as u8)
}

fn off(value: &str) -> bool {
    matches!(value.trim(), "0" | "off" | "false")
}

fn hidden() -> u32 {
    let h = HIDDEN.load(Ordering::Acquire);
    if h != UNREAD {
        return h;
    }
    let read = PARTS.iter().fold(0, |acc, (part, key)| match var(key) {
        Some(v) if off(&v) => acc | 1 << *part as u32,
        _ => acc,
    });
    let _ = HIDDEN.compare_exchange(UNREAD, read, Ordering::AcqRel, Ordering::Acquire);
    HIDDEN.load(Ordering::Acquire)
}

/// Whether `part` shows.
pub fn shows(part: Part) -> bool {
    hidden() & 1 << part as u32 == 0
}

/// The spot chosen.
fn spot() -> Spot {
    let mut i = CORNER.load(Ordering::Relaxed);
    if i == u8::MAX {
        i = spot_of(&var("panel_corner").unwrap_or_default()) as u8;
        CORNER.store(i, Ordering::Relaxed);
    }
    SPOTS[usize::from(i).min(SPOTS.len() - 1)]
}

/// How solid the ground is, 0 to 1.
pub fn opacity() -> f32 {
    let mut p = OPACITY.load(Ordering::Relaxed);
    if p == u8::MAX {
        p = var("panel_opacity").map_or(OPACITY_DEFAULT, |v| opacity_of(&v));
        OPACITY.store(p, Ordering::Relaxed);
    }
    f32::from(p) / 100.0
}

/// The counter's size and its letters', in percent (`u8::MAX` unread).
static SCALE: AtomicU8 = AtomicU8::new(u8::MAX);

fn percent(at: &AtomicU8, key: &str) -> f32 {
    let mut p = at.load(Ordering::Relaxed);
    if p == u8::MAX {
        p = var(key).and_then(|v| v.trim().parse::<u32>().ok()).map_or(100, |v| v.clamp(50, 200) as u8);
        at.store(p, Ordering::Relaxed);
    }
    f32::from(p) / 100.0
}

/// How much larger (or smaller) the counter is drawn than its own size.
pub fn scale() -> f32 {
    percent(&SCALE, "panel_scale")
}

/// Sets an option of the counter by its key in the menu's file, at once.
/// False if the key is not one of theirs.
pub fn set(key: &str, value: &str) -> bool {
    match key {
        "panel_corner" => CORNER.store(spot_of(value) as u8, Ordering::Relaxed),
        "panel_opacity" => OPACITY.store(opacity_of(value), Ordering::Relaxed),
        "panel_scale" => SCALE.store(value.trim().parse::<u32>().map_or(100, |v| v.clamp(50, 200)) as u8, Ordering::Relaxed),
        "panel_color" => COLOUR.store(colour_of(value), Ordering::Relaxed),
        _ => {
            let Some(&(part, _)) = PARTS.iter().find(|(_, k)| *k == key) else { return false };
            let bit = 1 << part as u32;
            let now = hidden();
            let _ = HIDDEN.compare_exchange(now, if off(value) { now | bit } else { now & !bit }, Ordering::AcqRel, Ordering::Acquire);
        }
    }
    true
}

/// Where a box `(w, h)` goes in an output `(width, height)`: at the spot chosen, `margin` from the
/// output's edges (at the edge where it does not fit) or, on an output wider than 16:9, from those
/// of the title's interface; at another spot while the one chosen is under `menu`.
pub(crate) fn place(size: (u32, u32), output: (u32, u32), margin: u32, menu: Option<Rect>) -> (u32, u32) {
    let aside = beside_the_interface(output, crate::hud_layout::selected_edges());
    free_spot(spot(), size, output, (margin, aside), menu)
}

/// How far from the output's sides the title's interface begins: the title keeps it in the 16:9
/// middle of a wider picture, unless the settings take it to the edges (`edges`).
fn beside_the_interface((width, height): (u32, u32), edges: bool) -> u32 {
    if edges { 0 } else { width.saturating_sub((u64::from(height) * 16 / 9) as u32) / 2 }
}

fn at_spot(
    spot: Spot,
    (w, h): (u32, u32),
    (width, height): (u32, u32),
    (margin, aside): (u32, u32),
) -> (u32, u32) {
    let (room_x, room_y) = (width.saturating_sub(w), height.saturating_sub(h));
    let near = (margin + aside).min(room_x);
    let x = match spot {
        Spot::TopLeft | Spot::BottomLeft => near,
        Spot::TopRight | Spot::BottomRight => room_x - near,
        Spot::TopCentre => room_x / 2,
    };
    let y = match spot {
        Spot::BottomLeft | Spot::BottomRight => room_y.saturating_sub(margin),
        _ => margin.min(room_y),
    };
    (x, y)
}

/// [`at_spot`] for `chosen`, or for the first other spot clear of `menu` when that one is not
/// (`chosen` still, where none is).
fn free_spot(
    chosen: Spot,
    size: (u32, u32),
    output: (u32, u32),
    margins: (u32, u32),
    menu: Option<Rect>,
) -> (u32, u32) {
    let own = at_spot(chosen, size, output, margins);
    let Some(menu) = menu else { return own };
    let clear = |&at: &(u32, u32)| !super::touch((at.0, at.1, size.0, size.1), menu);
    // (Along the top first: the corners below are the title's map and prompts.)
    let others = [Spot::TopRight, Spot::TopLeft, Spot::TopCentre, Spot::BottomRight, Spot::BottomLeft];
    std::iter::once(own).chain(others.map(|s| at_spot(s, size, output, margins))).find(clear).unwrap_or(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (u32, u32) = (2560, 1440);

    #[test]
    fn every_spot_has_its_word_and_its_place() {
        for (i, spot) in SPOTS.into_iter().enumerate() {
            assert_eq!(spot as usize, i);
        }
        let at = |word: &str| at_spot(spot_of(word), (300, 100), SCREEN, (20, 0));
        assert_eq!(at("top-left"), (20, 20));
        assert_eq!(at("top-right"), (2240, 20));
        assert_eq!(at("bottom-left"), (20, 1320));
        assert_eq!(at("bottom-right"), (2240, 1320));
        assert_eq!(at("top-center"), (1130, 20));
        // A box larger than the output starts at its edge.
        assert_eq!(at_spot(Spot::BottomRight, (3000, 2000), SCREEN, (20, 0)), (0, 0));
    }

    #[test]
    fn on_a_wide_screen_the_counter_stands_with_the_titles_interface() {
        assert_eq!(beside_the_interface(SCREEN, false), 0);
        assert_eq!(beside_the_interface((1920, 1200), false), 0);
        assert_eq!(beside_the_interface((3440, 1440), false), 440);
        assert_eq!(beside_the_interface((3440, 1440), true), 0);
        let at = |spot| at_spot(spot, (300, 100), (3440, 1440), (20, 440));
        assert_eq!(at(Spot::TopLeft), (460, 20));
        assert_eq!(at(Spot::TopRight), (2680, 20));
        assert_eq!(at(Spot::TopCentre), (1570, 20));
    }

    #[test]
    fn the_counter_leaves_its_spot_to_the_menu_and_takes_it_back() {
        let at = |chosen, menu| free_spot(chosen, (300, 100), SCREEN, (20, 0), menu);
        // The menu along the left edge, from top to bottom.
        let menu = Some((0, 0, 600, 1440));
        assert_eq!(at(Spot::TopLeft, menu), (2240, 20));
        assert_eq!(at(Spot::BottomLeft, menu), (2240, 20));
        assert_eq!(at(Spot::TopRight, menu), (2240, 20));
        assert_eq!(at(Spot::TopCentre, menu), (1130, 20));
        assert_eq!(at(Spot::TopLeft, None), (20, 20));
        // Halfway down, it is clear of the corners.
        assert_eq!(at(Spot::TopLeft, Some((24, 300, 600, 800))), (20, 20));
        // All over the screen: nowhere to go.
        assert_eq!(at(Spot::BottomLeft, Some((0, 0, 2560, 1440))), (20, 1320));
    }

    #[test]
    fn a_colour_of_before_is_the_default_one() {
        assert_eq!(COLOURS[usize::from(colour_of("plum"))].1, palette::CARD);
        assert_eq!(COLOURS[usize::from(colour_of(" black "))].1, palette::DEEP);
    }

    /// The words of the panel read on its ground as it comes, over a white picture too.
    #[test]
    fn the_ground_is_solid_enough_to_read_on() {
        let over = palette::laid_on(palette::CARD, f64::from(OPACITY_DEFAULT) / 100.0, [u8::MAX; 3]);
        assert!(palette::contrast(palette::TEXT, over) >= 4.5, "{:.2}", palette::contrast(palette::TEXT, over));
    }
}
