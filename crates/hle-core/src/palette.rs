//! Citrone's colours: one list for the launcher, the F10 menu, the F9 panel and the wait for the
//! shaders. The launcher is a workspace of its own and takes this very file by its path
//! (`launcher/src/main.rs`); its page writes the same values in `:root`, and a test compares them.
//!
//! What each is for: [`ACCENT`] marks the one thing to press or the choice that is on, never two
//! things at once; [`OK`], [`WARN`] and [`BAD`] always come with words or a mark, never alone.

/// sRGB, 0 to 255.
pub type Rgb = [u8; 3];

/// Behind everything.
pub const GROUND: Rgb = [0x15, 0x10, 0x1C];
/// Below the ground: the side bar, the fields one writes in, the empty part of a bar.
pub const DEEP: Rgb = [0x0F, 0x0B, 0x15];
/// A card or a panel.
pub const CARD: Rgb = [0x1D, 0x17, 0x26];
/// On a card: a button, the row under the pointer.
pub const RAISED: Rgb = [0x27, 0x20, 0x31];
/// Between two rows, round a card.
pub const LINE: Rgb = [0x35, 0x2A, 0x42];
/// Round what can be pressed.
pub const EDGE: Rgb = [0x8C, 0x77, 0x98];

pub const TEXT: Rgb = [0xFF, 0xF6, 0xF2];
/// Longer text.
pub const SOFT: Rgb = [0xEE, 0xE1, 0xEA];
/// Labels and notes.
pub const MUTE: Rgb = [0xC2, 0xB3, 0xC9];

/// Coral: the blood orange's blush.
pub const ACCENT: Rgb = [0xF3, 0x6A, 0x78];
/// The warm end of the accent: under the pointer, and where a filled button's shade goes.
pub const ACCENT_LIT: Rgb = [0xFF, 0x9B, 0x55];
/// The peel, lit.
pub const ZEST: Rgb = [0xFF, 0xB4, 0x58];
/// Text on the accent.
pub const ON_ACCENT: Rgb = [0x23, 0x09, 0x1A];

/// Home's ground, from the left to the slice.
pub const DUSK: Rgb = [0x2A, 0x11, 0x50];
pub const GRAPE: Rgb = [0x3B, 0x14, 0x6B];
pub const PLUM: Rgb = [0x7B, 0x20, 0x8F];
pub const ORCHID: Rgb = [0xC9, 0x34, 0x9B];
/// The blood orange's pulp, from its light side to its dark one.
pub const PULP: Rgb = [0xE8, 0x45, 0x5C];
pub const PULP_DEEP: Rgb = [0xA8, 0x1F, 0x57];

/// Done, in order.
pub const OK: Rgb = [0x4F, 0xDD, 0xA0];
/// To look at.
pub const WARN: Rgb = [0xFF, 0xCB, 0x52];
/// Wrong, or about to be.
pub const BAD: Rgb = [0xFF, 0x52, 0x40];
/// What was kept from before: the cache, what is being written to the disk.
pub const ICE: Rgb = [0x6C, 0xC4, 0xE8];
/// Two more for lists of kinds (the slow groups of a batch, the kinds of video memory).
pub const VIOLET: Rgb = [0xB4, 0x94, 0xFF];
pub const MINT: Rgb = [0x5E, 0xD6, 0xA0];

/// The parts of one bar, side by side in this order (the kinds of video memory): apart from each
/// other for every kind of colour blindness, darker than the rest so that they read as fills.
pub const KINDS: [Rgb; 4] = [[0xB8, 0x9A, 0x00], [0x39, 0x87, 0xE5], [0xD5, 0x51, 0x81], [0x4F, 0x9A, 0x2E]];

/// The contrast of two colours, 1 to 21, as WCAG 2 reckons it.
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let light = |c: Rgb| {
        let [r, g, b] = c.map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `under` with `over` laid on it at `alpha` (0 to 1): what a see-through panel really shows.
pub fn laid_on(over: Rgb, alpha: f64, under: Rgb) -> Rgb {
    std::array::from_fn(|i| (f64::from(over[i]) * alpha + f64::from(under[i]) * (1.0 - alpha)).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_is_the_known_one() {
        assert!((contrast([255; 3], [0; 3]) - 21.0).abs() < 1e-9);
        assert!((contrast([0x77; 3], [255; 3]) - 4.48).abs() < 0.01);
        assert_eq!(laid_on([200; 3], 0.5, [100; 3]), [150; 3]);
    }

    /// Text reads on every surface it is written on, and what can be pressed has an edge one sees.
    #[test]
    fn everything_written_can_be_read() {
        for (name, ground) in [("ground", GROUND), ("deep", DEEP), ("card", CARD), ("raised", RAISED)] {
            for (what, ink) in [
                ("text", TEXT),
                ("soft", SOFT),
                ("mute", MUTE),
                ("accent", ACCENT),
                ("ok", OK),
                ("warn", WARN),
                ("bad", BAD),
                ("ice", ICE),
                ("violet", VIOLET),
                ("mint", MINT),
            ] {
                let c = contrast(ink, ground);
                assert!(c >= 4.5, "{what} on {name}: {c:.2}");
            }
            let c = contrast(EDGE, ground);
            assert!(c >= 3.0, "edge on {name}: {c:.2}");
        }
        for kind in KINDS {
            assert!(contrast(kind, CARD) >= 3.0, "{kind:?} on a card");
        }
        for (what, fill) in [("accent", ACCENT), ("accent lit", ACCENT_LIT), ("zest", ZEST), ("ok", OK), ("warn", WARN)] {
            let c = contrast(ON_ACCENT, fill);
            assert!(c >= 4.5, "text on {what}: {c:.2}");
        }
    }
}
