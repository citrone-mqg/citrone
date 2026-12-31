//! The counter's last stage: the full panel. The title's rate with the one shown beside it, the
//! last frames as a graph, the lows, what holds the rate back, the card and the processor, the
//! memory by kind, the picture's sizes, what is on, and the card with its driver.

use hle_core::i18n::{format as say, text};
use hle_core::palette::{self, Rgb};

use super::canvas::{self, Canvas, Ink};
use super::judge::{self, Level};
use super::paint::{Field, LEFT, Memory, PAD, Snapshot, card, gb, mark, rate, scale, shown, time};

/// How much smaller a unit is here than in the other two stages, and the least pixels it has: the
/// letters are read on a screen of 1080 rows too.
const SMALLER: f32 = 0.72;
const LEAST: f32 = 0.95;

/// The panel's width in units, unless a translated label needs more.
const ACROSS: f32 = 292.0;
/// The middle of the memory's two columns, and where the first one's figures end.
const HALF: f32 = 138.0;
const FIRST_ENDS: f32 = 122.0;

const WORDS: f32 = 11.5;
const FIGURES: f32 = 12.0;
const ROW: f32 = 18.0;
const GRAPH: f32 = 60.0;
/// The room at the graph's left for its two rates.
const RATES: f32 = 22.0;

/// Where a cell's text is, in units from the panel's inner left edge: from, up to, or up to the
/// right edge.
enum At {
    From(f32),
    To(f32),
    Edge,
}

struct Cell {
    at: At,
    mid: f32,
    text: String,
    ink: Ink,
}

enum Row {
    /// Cells in a row this high.
    Cells(f32, Vec<Cell>),
    Rule,
    Graph,
    /// The memory's bar.
    Bar(Memory),
    /// Two kinds of memory with their colours and sizes (no colour: what is free).
    Kinds([(&'static str, Option<Rgb>, u64); 2]),
    /// Short words in boxes of their own.
    Labels(Vec<String>),
    /// A warning, in as many lines as it takes.
    Warning(&'static str),
}

fn cell(at: At, mid: f32, text: impl Into<String>, ink: Ink) -> Cell {
    Cell { at, mid, text: text.into(), ink }
}

/// A label at the left and its value at the right edge.
fn pair(label: &str, value: impl Into<String>, colour: Rgb) -> Row {
    Row::Cells(ROW, vec![
        cell(At::From(0.0), ROW / 2.0, label, Ink::word(WORDS, palette::MUTE)),
        cell(At::Edge, ROW / 2.0, value, Ink::figure(FIGURES, colour)),
    ])
}

fn percent(share: Option<f32>) -> String {
    share.map_or_else(|| "--".to_owned(), |v| format!("{v:.0}%"))
}

fn rows(s: &Snapshot) -> Vec<Row> {
    let mut rows = vec![Row::Graph, Row::Cells(4.0, Vec::new())];
    for (i, key) in ["perf.1pct_low", "perf.01pct_low", "perf.longest"].into_iter().enumerate() {
        let (fps, ms) = match s.lows {
            Some(l) => (format!("{:.0} fps", 1000.0 / l[i].max(0.001)), format!("{} ms", time(l[i]))),
            None => ("--".to_owned(), "--".to_owned()),
        };
        rows.push(Row::Cells(ROW, vec![
            cell(At::From(0.0), ROW / 2.0, text(key), Ink::word(WORDS, palette::MUTE)),
            cell(At::To(ACROSS - LEFT - PAD - 72.0), ROW / 2.0, fps, Ink::figure(FIGURES, palette::TEXT)),
            cell(At::Edge, ROW / 2.0, ms, Ink::figure(FIGURES, palette::SOFT)),
        ]));
    }
    rows.push(Row::Rule);
    rows.push(pair(text("perf.card"), percent(s.card), palette::TEXT));
    rows.push(pair(text("perf.processor"), percent(s.processor), palette::TEXT));
    // (Two rows always: the panel does not move as the answer comes and goes.)
    let (limit, about) = s.limit.map_or_else(|| ("--".to_owned(), ""), judge::Limit::said);
    rows.push(Row::Cells(ROW, vec![
        cell(At::From(0.0), ROW / 2.0, text("perf.limit"), Ink::word(WORDS, palette::MUTE)),
        cell(At::Edge, ROW / 2.0, limit, Ink::word(WORDS, palette::TEXT)),
    ]));
    rows.push(Row::Cells(15.0, vec![cell(At::Edge, 6.5, about, Ink::word(10.0, palette::MUTE))]));
    rows.push(Row::Rule);
    if let Some(m) = s.memory {
        let said = format!("{:.1} / {:.1} GB", gb(m.used), gb(m.budget));
        rows.push(pair(text("perf.memory"), said, m.level.colour()));
        rows.push(Row::Bar(m));
        let [textures, rays, rest] = m.kinds;
        rows.push(Row::Kinds([
            (text("perf.kind.textures"), Some(palette::KINDS[0]), textures),
            (text("perf.kind.rays"), Some(palette::KINDS[1]), rays),
        ]));
        rows.push(Row::Kinds([
            (text("perf.kind.other"), Some(palette::KINDS[2]), rest),
            (text("perf.kind.free"), None, m.budget.saturating_sub(m.used)),
        ]));
        rows.push(pair(text("perf.shared_memory"), format!("{:.1} GB", gb(m.shared)), palette::SOFT));
    }
    rows.push(pair(text("perf.commit"), format!("{:.1} GB", gb(s.commit)), palette::SOFT));
    rows.push(Row::Rule);
    if let Some(chain) = &s.chain {
        rows.push(pair(text("perf.picture"), chain.as_str(), palette::TEXT));
    }
    let [ready, making, queued] = s.pipelines;
    rows.push(if making + queued > 0 {
        pair(text("perf.compiling"), say("perf.compiling_detail", &[&making, &queued]), palette::WARN)
    } else {
        pair(text("perf.pipelines"), ready.to_string(), palette::SOFT)
    });
    if !s.labels.is_empty() {
        rows.push(Row::Labels(s.labels.clone()));
    }
    if let Some((name, versions)) = &s.maker {
        rows.push(Row::Rule);
        for line in [name, versions] {
            rows.push(Row::Cells(14.0, vec![cell(At::From(0.0), 7.0, line.as_str(), Ink::word(10.0, palette::MUTE))]));
        }
    }
    if !s.warnings.is_empty() {
        rows.push(Row::Rule);
        rows.extend(s.warnings.iter().map(|w| Row::Warning(w.text())));
    }
    rows
}

/// The room between the inner edges a row needs, in units.
fn needs(row: &Row, k: f32) -> f32 {
    let Row::Cells(_, cells) = row else { return 0.0 };
    let wide = |c: &Cell| canvas::width(k, c.ink, &c.text);
    let from = cells.iter().filter_map(|c| match c.at {
        At::From(x) => Some(x + wide(c)),
        At::To(x) => Some(x),
        At::Edge => None,
    });
    let edge = cells.iter().filter(|c| matches!(c.at, At::Edge)).map(wide).fold(0.0, f32::max);
    from.fold(0.0, f32::max) + if edge > 0.0 { edge + 10.0 } else { 0.0 }
}

/// The panel, at least `least` units wide between its inner edges: it does not narrow while it
/// shows, which would move every figure. Returns it with the width it took.
pub(super) fn paint(s: &Snapshot, least: f32) -> (Canvas, f32) {
    paint_at(s, least, (scale(s.height) * SMALLER).max(LEAST * super::super::panels::scale()))
}

/// [`paint`], `k` pixels a unit, or as many as make it fit the output's height.
fn paint_at(s: &Snapshot, least: f32, k: f32) -> (Canvas, f32) {
    let rows = rows(s);
    let inner = rows.iter().map(|r| needs(r, k)).fold(least.max(ACROSS - LEFT - PAD), f32::max).ceil();
    let warnings = Ink::word(WORDS, palette::WARN);
    let lines = |t: &str| canvas::wrapped(k, warnings, t, inner - 12.0);
    let high = |row: &Row| match row {
        Row::Cells(high, _) => *high,
        Row::Rule => 11.0,
        Row::Graph => GRAPH,
        Row::Bar(_) => 14.0,
        Row::Kinds(_) => 17.0,
        Row::Labels(_) => 24.0,
        Row::Warning(t) => lines(t).len() as f32 * 15.0 + 3.0,
    };
    const HEAD: f32 = 46.0;
    let tall = PAD + HEAD + rows.iter().map(high).sum::<f32>() + PAD - 2.0;
    // (A panel larger than the output is not drawn at all; a hundredth less, for the lines that wrap
    // differently at another size.)
    let fits = s.height as f32 * 0.96 / tall;
    if k > fits {
        return paint_at(s, least, fits * 0.99);
    }
    let mut c = card(LEFT + inner + PAD, tall, k, PAD + 18.0, 30.0);
    let right = LEFT + inner;
    head(&mut c, s, PAD, right);
    let mut y = PAD + HEAD;
    for row in &rows {
        match row {
            Row::Cells(_, cells) => {
                for cell in cells {
                    match cell.at {
                        At::From(x) => {
                            c.text(LEFT + x, y + cell.mid, cell.ink, &cell.text);
                        }
                        At::To(x) => c.text_to(LEFT + x, y + cell.mid, cell.ink, &cell.text),
                        At::Edge => c.text_to(right, y + cell.mid, cell.ink, &cell.text),
                    }
                }
            }
            Row::Rule => c.round(LEFT, y + 5.0, inner, 1.0, 0.0, palette::LINE, 1.0),
            Row::Graph => graph(&mut c, &s.times, y, right),
            Row::Bar(m) => bar(&mut c, m, y + 2.0, right),
            Row::Kinds(two) => {
                for (i, &(name, colour, bytes)) in two.iter().enumerate() {
                    let (x, ends) = if i == 0 { (LEFT, LEFT + FIRST_ENDS) } else { (LEFT + HALF, right) };
                    kind(&mut c, x, ends, y + 8.5, name, colour, bytes);
                }
            }
            Row::Labels(labels) => {
                let ink = Ink::word(9.5, palette::SOFT);
                let mut x = LEFT;
                for label in labels {
                    let room = canvas::width(k, ink, label) + 12.0;
                    if x + room > right {
                        break;
                    }
                    c.round(x, y + 5.0, room, 16.0, 5.0, palette::RAISED, 1.0);
                    c.text(x + 6.0, y + 13.0, ink, label);
                    x += room + 5.0;
                }
            }
            Row::Warning(t) => {
                mark(&mut c, LEFT, y + 7.5, 6.0, palette::WARN);
                for (i, line) in lines(t).iter().enumerate() {
                    c.text(LEFT + 12.0, y + 7.5 + i as f32 * 15.0, warnings, line);
                }
            }
        }
        y += high(row);
    }
    (c, inner)
}

/// The title's rate, large; at the right its frame time, and under it the rate shown while frames
/// are generated.
fn head(c: &mut Canvas, s: &Snapshot, y: f32, right: f32) {
    let large = Field { text: rate(s.fps), room: "000", ink: Ink { size: 36.0, weight: 700, colour: s.speed.colour() } };
    let took = large.draw(c, LEFT, y + 18.0);
    c.text(LEFT + took + 6.0, y + 25.0, Ink::word(13.0, palette::MUTE), "fps");
    let ms = s.fps.map_or_else(|| "--".to_owned(), |fps| time(1000.0 / fps.max(0.001)));
    c.text_to(right, y + 9.0, Ink::figure(14.0, palette::TEXT), &format!("{ms} ms"));
    if let Some(fps) = s.shown {
        let ink = Ink::figure(14.0, palette::SOFT);
        let said = Field { text: shown(fps), room: if fps.1 { "~000" } else { "000" }, ink };
        let from = right - said.width(c.k);
        said.draw(c, from, y + 28.0);
        c.text_to(from - 5.0, y + 28.0, Ink::word(WORDS, palette::MUTE), text("perf.shown"));
    }
}

/// The last frames' times as bars, the newest at the right, on a height that keeps its scale
/// ([`judge::graph_top`]): lines where a frame at 30 and at 60 a second ends, and a dot over every
/// hitch.
fn graph(c: &mut Canvas, times: &[f32], y: f32, right: f32) {
    let k = c.k;
    let (left, high) = (LEFT + RATES, GRAPH - 6.0);
    c.round(left, y, right - left, high, 3.0, palette::DEEP, 0.6);
    // In whole pixels, so that every bar is as wide as the next.
    let slot = (2.6 * k).round().max(2.0);
    let gap = (slot / 3.0).floor().max(1.0);
    let fits = ((right - left) * k / slot).floor().max(0.0) as usize;
    let times = &times[times.len().saturating_sub(fits)..];
    let top = judge::graph_top(times.iter().copied().fold(0.0, f32::max));
    let hitch = judge::hitch_over(times);
    // (The dots have their room above the highest bar.)
    let room = high - 6.0;
    let at = |ms: f32| y + high - (ms / top).clamp(0.0, 1.0) * room;
    let base = ((right * k).round() - times.len() as f32 * slot) / k;
    for (i, &ms) in times.iter().enumerate() {
        let x = base + i as f32 * slot / k;
        let over = ms > hitch;
        let colour = if over { palette::WARN } else { palette::MUTE };
        c.round(x, at(ms), (slot - gap) / k, y + high - at(ms), 0.0, colour, 1.0);
        if over {
            mark(c, x + (slot - gap) / k / 2.0 - 1.8, at(ms) - 3.2, 3.6, palette::WARN);
        }
    }
    // (On a high scale the two lines come close: the names keep a line's height between them.)
    const NAME: f32 = 9.0;
    let (thirty, sixty) = (at(1000.0 / 30.0), at(1000.0 / 60.0));
    let apart = (NAME * 1.15 - (sixty - thirty)).max(0.0);
    for (rate, line, name) in [("30", thirty, thirty - apart), ("60", sixty, sixty)] {
        // (One pixel, see-through: the bars are read behind it.)
        c.round(left, line, right - left, 1.0 / k, 0.0, palette::EDGE, 0.7);
        c.text_to(left - 5.0, name, Ink::word(NAME, palette::MUTE), rate);
    }
}

/// The memory's bar: the kinds side by side on the budget, what is free left dark, and a mark where
/// the layer aims to stay under.
fn bar(c: &mut Canvas, m: &Memory, y: f32, right: f32) {
    const HIGH: f32 = 8.0;
    let whole = right - LEFT;
    let scale = m.budget.max(m.used).max(1) as f64;
    let along = |bytes: u64| (bytes as f64 / scale) as f32 * whole;
    c.round(LEFT, y, whole, HIGH, 0.0, palette::DEEP, 1.0);
    let mut x = LEFT;
    for (bytes, colour) in m.kinds.into_iter().zip(palette::KINDS) {
        let long = along(bytes);
        if long * c.k >= 1.0 {
            c.round(x, y, long, HIGH, 0.0, colour, 1.0);
        }
        x += long;
    }
    if m.target > 0 {
        let colour = if m.level == Level::Plain { palette::TEXT } else { m.level.colour() };
        c.round(LEFT + along(m.target), y - 2.0, 1.0, HIGH + 4.0, 0.0, colour, 1.0);
    }
}

/// A kind of memory from `x`: its colour as in the bar, its name, and its size up to `ends`.
fn kind(c: &mut Canvas, x: f32, ends: f32, mid: f32, name: &str, colour: Option<Rgb>, bytes: u64) {
    const SIDE: f32 = 8.0;
    let y = mid - SIDE / 2.0;
    c.round(x, y, SIDE, SIDE, 2.0, colour.unwrap_or(palette::EDGE), 1.0);
    if colour.is_none() {
        c.round(x + 1.0, y + 1.0, SIDE - 2.0, SIDE - 2.0, 1.0, palette::DEEP, 1.0);
    }
    c.text(x + SIDE + 5.0, mid, Ink::word(10.5, palette::MUTE), name);
    c.text_to(ends, mid, Ink::figure(11.0, palette::SOFT), &format!("{:.1}", gb(bytes)));
}
