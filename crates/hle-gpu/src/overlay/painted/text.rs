//! The full panel as rows of text on the overlay's grid, as it was before it was painted:
//! `HLE_UI=classic`. It lists every pool of the card's memory, in the colour of its kind.

use hle_core::i18n::{display_width, format as say, text};
use hle_core::palette;

use super::super::{Band, Panel, Row, Span, Tone};
use super::judge::{self, Level};
use super::paint::{Snapshot, gb, rate, shown, time};
use crate::hostmem::Pool;

/// The panel's width in characters with English labels: its values are
/// laid against it, and [`Panel::fit`] widens the panel when a
/// translated label needs more.
pub(super) const COLUMNS: u16 = 30;

/// A pool with less than this on the card has no row of its own.
const ROW_LEAST: u64 = 64 << 20;

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span { column, text: text.into(), tone }
}

/// A span that ends at the panel's right edge.
fn right(text: impl Into<String>, tone: Tone) -> Span {
    let text = text.into();
    span(COLUMNS.saturating_sub(display_width(&text) as u16), text, tone)
}

/// A row of a label at the left and its value at the right.
fn line(label: &str, value: impl Into<String>, tone: Tone) -> Row {
    Row { band: Band::Plain, spans: vec![span(0, label, Tone::Dim), right(value, tone)] }
}

/// A size: GB with a decimal from 1 GB on, else MB.
fn size(bytes: u64) -> String {
    if bytes >= 1 << 30 { format!("{:.1} GB", gb(bytes)) } else { format!("{} MB", bytes >> 20) }
}

fn tone(level: Level) -> Tone {
    if level == Level::Plain { Tone::Value } else { Tone::Rgb(level.colour()) }
}

/// The card's memory by the layer's pools, largest first: a bar of them all with a mark at the
/// budget, then a row for each of [`ROW_LEAST`] or more; the smaller ones in one row, and what no
/// pool names.
fn memory(rows: &mut Vec<Row>, pools: &[(Pool, u64)], budget: u64, used: u64) {
    let named: u64 = pools.iter().map(|p| p.1).sum();
    let unnamed = used.saturating_sub(named);
    let whole = budget.max(used).max(named).max(1);
    let share = |bytes: u64| (u128::from(bytes) * u128::from(u16::MAX) / u128::from(whole)) as u16;
    let colour = |p: Pool| palette::KINDS[judge::kind(p)];
    let parts = pools.iter().map(|&(p, bytes)| (share(bytes), colour(p))).chain([(share(unnamed), palette::EDGE)]);
    let bar = Band::Meter { parts: parts.collect(), mark: Some(share(budget)), thick: 4 };
    rows.push(Row { band: bar, spans: Vec::new() });
    let mut small = 0;
    for &(p, bytes) in pools {
        if bytes < ROW_LEAST {
            small += bytes;
            continue;
        }
        let spans = vec![span(0, p.name(), Tone::Rgb(colour(p))), right(size(bytes), Tone::Text)];
        rows.push(Row { band: Band::Plain, spans });
    }
    for (key, bytes) in [("perf.unnamed_vram", unnamed), ("perf.smaller_pools", small)] {
        if bytes > 0 {
            rows.push(line(text(key), size(bytes), Tone::Text));
        }
    }
}

/// The panel of `s`, `pools` being the card's.
pub(super) fn panel(s: &Snapshot, pools: &[(Pool, u64)]) -> Panel {
    // The title's rate, large, and its frame time; after the rate, in brackets, the one shown
    // while frames are generated.
    let rate = rate(s.fps);
    let mut after = rate.chars().count() as u16 * 2 + 1;
    let mut head = vec![span(0, rate, Tone::Heading)];
    if let Some(fps) = s.shown {
        let said = format!("({})", shown(fps));
        let wide = said.chars().count() as u16;
        head.push(span(after, said, Tone::Now));
        after += wide + 1;
    }
    head.push(span(after, "fps", Tone::Dim));
    if let Some(fps) = s.fps {
        head.push(right(format!("{} ms", time(1000.0 / fps.max(0.001))), Tone::Value));
    }
    let mut rows = vec![Row { band: Band::Head, spans: head }];
    let times = &s.times[s.times.len().saturating_sub(usize::from(COLUMNS) * 4)..];
    let top = judge::graph_top(times.iter().copied().fold(0.0, f32::max));
    let hitch = judge::hitch_over(times);
    let bars = times
        .iter()
        .map(|&ms| {
            let tone = if ms > hitch { Tone::Fixed } else { Tone::Value };
            ((ms / top * 255.0).clamp(0.0, 255.0) as u8, tone)
        })
        .collect();
    rows.push(Row { band: Band::Bars(bars), spans: Vec::new() });
    for (i, key) in ["perf.1pct_low", "perf.01pct_low", "perf.longest"].into_iter().enumerate() {
        rows.push(match s.lows {
            Some(l) => {
                let said = format!("{:>3.0} fps {:>6} ms", 1000.0 / l[i].max(0.001), time(l[i]));
                line(text(key), said, Tone::Value)
            }
            None => line(text(key), "-", Tone::Dim),
        });
    }
    if let Some(copied) = s.copied {
        let busy = s.card.map_or_else(|| "-".to_owned(), |b| format!("{b:.0}%"));
        rows.push(line("GPU", format!("{busy}  {copied:.0} MB/frame"), Tone::Value));
    }
    rows.push(line("Commit", format!("{:.1} GB", gb(s.commit)), Tone::Value));
    if let Some(m) = s.memory {
        let said = format!("{:.1} / {:.1} / {:.1} GB", gb(m.used), gb(m.target), gb(m.budget));
        rows.push(line("VRAM", said, tone(m.level)));
        memory(&mut rows, pools, m.budget, m.used);
        if m.shared >= 1 << 29 {
            rows.push(line(text("perf.shared"), format!("{:.1} GB", gb(m.shared)), Tone::Value));
        }
    }
    let [ready, making, queued] = s.pipelines;
    rows.push(line(text("perf.pipelines"), ready.to_string(), Tone::Value));
    if making + queued > 0 {
        let said = say("perf.compiling_detail", &[&making, &queued]);
        rows.push(line(text("perf.compiling"), said, Tone::Fixed));
    }
    Panel { columns: COLUMNS, rows }
}
