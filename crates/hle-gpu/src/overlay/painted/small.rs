//! The counter's first two stages: the frame rate alone, and one line (with the frame time, the 1 %
//! low, the card and its memory); under the line, the warning that lasts, if any.

use hle_core::i18n::text;
use hle_core::palette;

use super::super::panels::{self, Part};
use super::super::perf::Size;
use super::canvas::{self, Canvas, Ink};
use super::paint::{Field, LEFT, PAD, Snapshot, card, gb, mark, rate, scale, shown, time};

/// The letters' size, alone and in the line, and the height of each.
const ALONE: (f32, f32) = (18.0, 34.0);
const IN_LINE: (f32, f32) = (14.0, 30.0);
/// A warning's letters and the height it adds.
const WARNING: (f32, f32) = (11.5, 20.0);

enum Piece {
    Figure(Field),
    Word(String, Ink),
}

/// The pieces of the line, each after a gap: a wide one between two things, a narrow one between a
/// figure and its word.
fn pieces(s: &Snapshot, size: Size) -> Vec<(f32, Piece)> {
    const APART: f32 = 15.0;
    const NEAR: f32 = 5.0;
    let letters = if size == Size::Fps { ALONE.0 } else { IN_LINE.0 };
    let figure = |text: String, room, colour| Piece::Figure(Field { text, room, ink: Ink::figure(letters, colour) });
    let word = |text: &str| Piece::Word(text.to_owned(), Ink::word(letters * 0.86, palette::MUTE));
    let mut p = vec![(0.0, figure(rate(s.fps), "000", s.speed.colour())), (NEAR, word("fps"))];
    if size == Size::Fps {
        return p;
    }
    if let Some(fps) = s.shown {
        p.push((APART, word(text("perf.shown"))));
        p.push((NEAR, figure(shown(fps), if fps.1 { "~000" } else { "000" }, palette::SOFT)));
    }
    if panels::shows(Part::SmallDetail) {
        let ms = s.fps.map_or_else(|| "--".to_owned(), |fps| time(1000.0 / fps.max(0.001)));
        p.push((APART, figure(ms, "00.0", palette::TEXT)));
        p.push((NEAR, word("ms")));
        p.push((APART, word("1%")));
        p.push((NEAR, figure(rate(s.lows.map(|l| 1000.0 / l[0].max(0.001))), "000", palette::TEXT)));
    }
    if let Some(busy) = s.card {
        p.push((APART, word("GPU")));
        p.push((NEAR, figure(format!("{busy:.0}%"), "100%", palette::TEXT)));
    }
    if let Some(m) = s.memory {
        p.push((APART, word("VRAM")));
        p.push((NEAR, figure(format!("{:.1}", gb(m.used)), "00.0", m.level.colour())));
        p.push((NEAR, word(&format!("/ {:.0} GB", gb(m.budget)))));
    }
    p
}

pub(super) fn paint(s: &Snapshot, size: Size) -> Canvas {
    let k = scale(s.height);
    let pieces = pieces(s, size);
    let high = if size == Size::Fps { ALONE.1 } else { IN_LINE.1 };
    let across: f32 = pieces
        .iter()
        .map(|(gap, p)| {
            gap + match p {
                Piece::Figure(f) => f.width(k),
                Piece::Word(t, ink) => canvas::width(k, *ink, t),
            }
        })
        .sum();
    // (One at a time, the first: the full panel has them all.)
    let warning = s.warnings.first().filter(|_| size == Size::Line);
    let words = Ink::word(WARNING.0, palette::WARN);
    let under = warning.map_or(0.0, |w| 11.0 + canvas::width(k, words, w.text()));
    let tall = high + if warning.is_some() { WARNING.1 } else { 0.0 };
    let mid = high / 2.0;
    let mut c = card(LEFT + across.max(under) + PAD, tall, k, mid, high * 0.5);
    let mut x = LEFT;
    for (gap, piece) in &pieces {
        x += gap;
        x += match piece {
            Piece::Figure(f) => f.draw(&mut c, x, mid),
            Piece::Word(t, ink) => c.text(x, mid, *ink, t),
        };
    }
    if let Some(w) = warning {
        let mid = high + WARNING.1 / 2.0 - 4.0;
        mark(&mut c, LEFT, mid, 6.0, palette::WARN);
        c.text(LEFT + 11.0, mid, words, w.text());
    }
    c
}
