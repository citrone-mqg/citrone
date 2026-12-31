//! The menu laid out and drawn. [`layout`] says where every part stands, from the words it is to
//! hold; [`paint`] draws them there, and the pointer finds by it what it is on ([`Layout::at`]).

use hle_core::palette;
use hle_gpu::overlay::left_gap;

use super::super::super::confirm::Ask;
use super::super::super::search::{self, ERASE, SEARCH};
use super::super::{Canvas, Font, Rgb};
use super::menu::{BACK, CONFIRM, LEFT, NEXT_PAGE, PREV_PAGE, RESET, RESET_ALL, RIGHT};
use super::finding::Found;
use super::{Lit, Row, View};

const fn rgb([r, g, b]: palette::Rgb) -> Rgb {
    (r, g, b)
}

const GROUND: Rgb = rgb(palette::GROUND);
const DEEP: Rgb = rgb(palette::DEEP);
const CARD: Rgb = rgb(palette::CARD);
const RAISED: Rgb = rgb(palette::RAISED);
const LINE: Rgb = rgb(palette::LINE);
const EDGE: Rgb = rgb(palette::EDGE);
const TEXT: Rgb = rgb(palette::TEXT);
const SOFT: Rgb = rgb(palette::SOFT);
const MUTE: Rgb = rgb(palette::MUTE);
/// The row in hand, and nothing else.
const ACCENT: Rgb = rgb(palette::ACCENT);
const ZEST: Rgb = rgb(palette::ZEST);
const ON_ACCENT: Rgb = rgb(palette::ON_ACCENT);
const OK: Rgb = rgb(palette::OK);
const WARN: Rgb = rgb(palette::WARN);
const BAD: Rgb = rgb(palette::BAD);
const ICE: Rgb = rgb(palette::ICE);

const TITLE_FACE: &str = "Bahnschrift SemiBold";
const FACE: &str = "Segoe UI";

// Lengths at 1440 rows of output (the panel grows with it). Those of the text's own lines are
// multiplied by its scale too.
const W: f32 = 680.0;
const PAD_X: f32 = 24.0;
const ROW: f32 = 62.0;
/// The column of the values, chevrons and all.
const VALUES: f32 = 270.0;
/// Up to this many values have a tick each; more are a bar.
const TICKS: usize = 12;
/// The rows there is always room for: what a row does gives way to them.
const ROWS_LEAST: f32 = 4.0;

/// Part of the panel, in its own pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Area {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Area {
    fn mid(&self) -> f32 {
        (self.y0 + self.y1) / 2.0
    }

    fn has(&self, x: f32, y: f32) -> bool {
        (self.x0..self.x1).contains(&x) && (self.y0..self.y1).contains(&y)
    }
}

/// What a place of the panel is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Tab(usize),
    /// A row of the section, by its place in it.
    Row(usize),
    /// The arrows of a row that step its value back and forth.
    Less(usize),
    More(usize),
    /// The scale of a row's values.
    Scale(usize),
    /// A value, while one is chosen from the row's list.
    Value(usize),
    /// A letter of the search's grid.
    Letter(usize),
    /// A key at the foot: the menu's action it is for (`menu::BACK` and so on).
    Key(u32),
}

/// A key at the foot (or by the tabs) and its word.
struct Hint {
    key: String,
    /// A pad's round button, of this colour; none for one in a box.
    disc: Option<Rgb>,
    word: String,
    /// All of it, and where its word begins.
    area: Area,
    word_at: f32,
    act: u32,
}

/// A line of the part under the rows.
struct Said {
    text: String,
    font: Font,
    ink: Rgb,
}

/// The scale of a row's values, for the pointer that holds its mark.
pub(super) struct Slide {
    area: Area,
    /// How many values there are.
    n: usize,
    gap: f32,
    /// The panel's own size.
    pub(super) size: (u32, u32),
}

impl Slide {
    /// The value nearest to `x` of the panel.
    pub(super) fn value(&self, x: f32) -> usize {
        value_at(self.area.x1 - self.area.x0, self.n, self.gap, x - self.area.x0)
    }
}

/// Where everything stands.
pub(super) struct Layout {
    pub(super) size: (u32, u32),
    /// The panel's pixels for one at 1440 rows, and its text's.
    k: f32,
    tk: f32,
    head: Area,
    tabs: Area,
    /// Each tab's name as it fits, and the size of its letters.
    names: Vec<(String, Area)>,
    tab_px: f32,
    /// The keys that go from tab to tab, at both ends of them.
    ends: [Hint; 2],
    list: Area,
    /// The rows (or, while one is chosen, the values) there is room for, each by its place, and how
    /// many there are.
    rows: Vec<(usize, Area)>,
    total: usize,
    about: Area,
    said: Vec<Said>,
    /// The letters of the search's grid, in the place of what a row does.
    letters: Vec<Area>,
    note: Vec<String>,
    foot: Area,
    hints: Vec<Hint>,
}

impl Layout {
    fn font(&self, face: &'static str, px: f32, weight: i32) -> Font {
        font(self.tk, face, px, weight)
    }

    /// The column of a row's value.
    fn values(&self, row: Area) -> Area {
        let x1 = row.x1 - PAD_X * self.k;
        Area { x0: x1 - VALUES * self.k, x1, ..row }
    }

    /// The scale of a row's values, under the one it has.
    fn marks(&self, row: Area) -> Area {
        let (values, s) = (self.values(row), |x: f32| x * self.k);
        let y0 = row.y0 + (row.y1 - row.y0) * 0.68;
        Area { x0: values.x0 + s(35.0), x1: values.x1 - s(35.0), y0, y1: y0 + s(5.0) }
    }

    /// The scale of row `i`, if it shows and its value can be stepped.
    pub(super) fn slide(&self, v: &View, i: usize) -> Option<Slide> {
        let &(_, area) = self.rows.iter().find(|r| r.0 == i)?;
        let row = v.rows.get(i).filter(|row| v.choosing.is_none() && steps(row))?;
        Some(Slide { area: self.marks(area), n: row.values.len(), gap: 4.0 * self.k, size: self.size })
    }

    /// What is at `(x, y)` of the panel `v` shows, for the pointer.
    pub(super) fn at(&self, v: &View, x: f32, y: f32) -> Option<Part> {
        if let Some(i) = self.letters.iter().position(|area| area.has(x, y)) {
            return Some(Part::Letter(i));
        }
        if let Some(i) = self.names.iter().position(|(_, area)| area.has(x, y)) {
            return Some(Part::Tab(i));
        }
        // (What is searched for stands in the place of the sections and their keys.)
        let ends = self.ends.iter().filter(|_| v.search.is_none());
        if let Some(hint) = ends.chain(&self.hints).find(|h| h.area.has(x, y)) {
            return Some(Part::Key(hint.act));
        }
        let &(i, area) = self.rows.iter().find(|(_, area)| area.has(x, y))?;
        if v.choosing.is_some() {
            return Some(Part::Value(i));
        }
        let values = self.values(area);
        let arrow = 40.0 * self.k;
        let marks = self.marks(area);
        let near = 6.0 * self.k;
        Some(if !steps(&v.rows[i]) {
            Part::Row(i)
        } else if y >= area.y0 + (area.y1 - area.y0) * 0.52 && (marks.x0 - near..marks.x1 + near).contains(&x) {
            Part::Scale(i)
        } else if (values.x0..values.x0 + arrow).contains(&x) {
            Part::Less(i)
        } else if (values.x1 - arrow..values.x1).contains(&x) {
            Part::More(i)
        } else {
            Part::Row(i)
        })
    }
}

fn font(tk: f32, face: &'static str, px: f32, weight: i32) -> Font {
    (face, (px * tk).round().max(9.0) as u32, weight)
}

/// Whether a row's value can be stepped here.
fn steps(row: &Row) -> bool {
    row.values.len() > 1 && row.off.is_none()
}

/// The first of `total` rows shown where `room` fit, the one `at` in the middle of them.
fn first_shown(at: usize, total: usize, room: usize) -> usize {
    at.saturating_sub(room / 2).min(total.saturating_sub(room))
}

/// How large the panel is drawn, for one at 1440 rows: not so small that it cannot be read, nor so
/// large that it takes the game's place on a narrow output.
fn grown((width, height): (u32, u32)) -> f32 {
    let (w, h) = (width as f32, height as f32);
    (h / 1440.0).max(0.6).min(w / 1200.0).min(h / 1000.0)
}

/// The key for `act` on the device in use, and its colour if it is a pad's round button.
fn key_of(v: &View, act: u32) -> (&'static str, Option<Rgb>) {
    if !v.pad {
        let key = match act {
            CONFIRM => "Enter",
            BACK => "Esc",
            RESET => "Space",
            RESET_ALL => "F",
            PREV_PAGE => "Q",
            NEXT_PAGE => "E",
            SEARCH => "Ctrl+F",
            ERASE => "Backspace",
            SEE => "V",
            BEFORE => "C",
            _ => "← →",
        };
        return (key, None);
    }
    let [a, b, x, y, left, right, view] =
        if v.playstation { ["✕", "○", "□", "△", "L1", "R1", "Create"] } else { ["A", "B", "X", "Y", "LB", "RB", "View"] };
    match act {
        CONFIRM => (a, Some(OK)),
        BACK => (b, Some(BAD)),
        RESET => (x, Some(ICE)),
        RESET_ALL => (y, Some(ZEST)),
        PREV_PAGE => (left, None),
        NEXT_PAGE => (right, None),
        SEARCH => (if v.playstation { "L3" } else { "LS" }, None),
        SEE => (view, None),
        BEFORE => (if v.playstation { "R3" } else { "RS" }, None),
        _ => ("◀ ▶", None),
    }
}

/// The key held to look at the game is no action of the menu's ([`super::menu`] reads it itself).
const SEE: u32 = 0;
/// Nor the one held to see the picture without the changes (`super::before`).
const BEFORE: u32 = 0x8000_0000;

/// The keys at the foot, as things stand.
fn keys(v: &View) -> Vec<(u32, &str)> {
    let w = &v.words;
    if let Some(ask) = &v.asking {
        // (The game can be looked at before the answer.)
        return ask.keys.iter().map(|(act, word)| (*act, word.as_str())).chain([(SEE, w.see.as_str())]).collect();
    }
    if v.choosing.is_some() {
        return vec![(CONFIRM, w.choose.as_str()), (BACK, w.back.as_str())];
    }
    let find = &w.find;
    if v.search.as_ref().is_some_and(|f| f.letter.is_some()) {
        return vec![
            (CONFIRM, find.write.as_str()),
            (RESET, find.erase.as_str()),
            (RESET_ALL, find.rows.as_str()),
            (BACK, w.back.as_str()),
        ];
    }
    let row = v.rows.get(v.picked);
    let lists = row.is_some_and(|r| r.values.len() > 2);
    // (A button has no value to change or to put back.)
    let button = row.is_some_and(|r| r.button);
    let mut keys: Vec<(u32, &str)> = match row {
        // (One that cannot be used takes no value: what it lacks is turned on, where it can be.)
        Some(Row { off: Some(_), fix, .. }) => fix.iter().map(|words| (CONFIRM, words.as_str())).collect(),
        _ if button => vec![(CONFIRM, w.choose.as_str())],
        _ => vec![(LEFT | RIGHT, w.change.as_str()), (CONFIRM, if lists { w.open.as_str() } else { w.choose.as_str() })],
    };
    if v.search.is_some() {
        if row.is_none() {
            keys.clear();
        } else if v.pad && !button {
            keys.push((RESET, w.default.as_str()));
        }
        // (The keyboard writes: its letters and its space have no other use here.)
        keys.push(if v.pad { (RESET_ALL, find.letters.as_str()) } else { (ERASE, find.erase.as_str()) });
        keys.push((BACK, w.back.as_str()));
        return keys;
    }
    if !button {
        keys.push((RESET, w.default.as_str()));
    }
    keys.extend([(RESET_ALL, w.all.as_str()), (SEE, w.see.as_str()), (BACK, w.close.as_str())]);
    if v.compares {
        keys.insert(keys.len() - 1, (BEFORE, w.before.as_str()));
    }
    keys.push((SEARCH, find.search.as_str()));
    keys
}

/// Lays the panel out for an output; none where it is too small for one.
pub(super) fn layout(v: &View, output: (u32, u32)) -> Option<Layout> {
    if output.0 < 320 || output.1 < 240 {
        return None;
    }
    let k = grown(output);
    let tk = k * v.text;
    let s = |x: f32| x * k;
    let t = |x: f32| x * tk;
    let of = |face, px, weight| font(tk, face, px, weight);
    let size = (s(W).round().max(1.0) as u32, output.1 - 2 * left_gap(output.1));
    let (w, h) = (size.0 as f32, size.1 as f32);
    let (left, right) = (s(PAD_X), w - s(PAD_X));
    // (Only to measure with.)
    let mut m = Canvas::new(8, 8, v.chinese)?;

    let head = Area { x0: 0.0, y0: 0.0, x1: w, y1: s(34.0) + t(138.0) };
    let tabs = Area { x0: 0.0, y0: head.y1, x1: w, y1: head.y1 + s(18.0) + t(32.0) };

    // A key and its word, from `x` on, their middle at `mid`.
    let r = t(13.0);
    let hint = |m: &mut Canvas, x: f32, mid: f32, act: u32, word: &str| {
        let (key, disc) = key_of(v, act);
        let key_w = if disc.is_some() { 2.0 * r } else { m.width(key, of(FACE, 14.0, 700)) + s(14.0) };
        let word_at = x + key_w + s(8.0);
        let end = if word.is_empty() { x + key_w } else { word_at + m.width(word, of(FACE, 16.0, 500)) };
        let area = Area { x0: x, y0: mid - r, x1: end, y1: mid + r };
        Hint { key: key.to_owned(), disc, word: word.to_owned(), area, word_at, act }
    };

    // The tabs share the room between the two keys, each by its name's length.
    let mut ends = [
        hint(&mut m, left, tabs.mid(), PREV_PAGE, ""),
        hint(&mut m, 0.0, tabs.mid(), NEXT_PAGE, ""),
    ];
    let over = right - ends[1].area.x1;
    ends[1].area.x0 += over;
    ends[1].area.x1 += over;
    let (from, to) = (ends[0].area.x1 + s(8.0), ends[1].area.x0 - s(8.0));
    // (In smaller letters before any is cut: with large text, or in a language with longer names.)
    let mut tab_px = 17.0;
    let (name, widths, sum) = loop {
        let name = of(FACE, tab_px, 600);
        let widths: Vec<f32> = v.tabs.iter().map(|n| m.width(n, name)).collect();
        let sum = widths.iter().sum::<f32>().max(1.0);
        if tab_px <= 12.0 || sum + s(12.0) * widths.len() as f32 <= to - from {
            break (name, widths, sum);
        }
        tab_px -= 0.5;
    };
    let spare = (to - from - sum) / widths.len().max(1) as f32;
    let mut x = from;
    let names = v
        .tabs
        .iter()
        .zip(&widths)
        .map(|(n, own)| {
            let share = if spare >= s(8.0) { own + spare } else { (to - from) * own / sum };
            let area = Area { x0: x, x1: x + share, ..tabs };
            x += share;
            (m.fitted(n, name, share - s(6.0)), area)
        })
        .collect();

    // The foot: two lines of keys, more if the words need them (it does not grow from row to row).
    let line = t(34.0);
    let (mut x, mut lines) = (left, 0.0);
    let mut hints: Vec<Hint> = Vec::new();
    for (act, word) in keys(v) {
        let mut h = hint(&mut m, x, line * (lines + 0.5), act, word);
        if h.area.x1 > right && x > left {
            (x, lines) = (left, lines + 1.0);
            h = hint(&mut m, x, line * (lines + 0.5), act, word);
        }
        x = h.area.x1 + s(24.0);
        hints.push(h);
    }
    let foot = Area { x0: 0.0, y0: h - s(16.0) - line * (lines + 1.0).max(2.0), x1: w, y1: h };
    for h in &mut hints {
        h.area.y0 += foot.y0 + s(8.0);
        h.area.y1 += foot.y0 + s(8.0);
    }

    // What the row in hand does, over the foot; the note at its end.
    let row_h = s(ROW) * v.text.max(1.0).sqrt();
    let (step, note_step) = (t(24.0), t(22.0));
    let room = foot.y0 - tabs.y1;
    let about_h = (8.0 * step + 2.0 * note_step + s(36.0)).min((room - ROWS_LEAST * row_h).max(3.0 * step + s(16.0)));
    let about = Area { x0: 0.0, y0: foot.y0 - about_h, x1: w, y1: foot.y0 };
    let list = Area { x0: 0.0, y0: tabs.y1, x1: w, y1: about.y0 };
    let mut note = v.note.as_ref().map(|n| m.wrap(n, of(FACE, 16.0, 600), right - left)).unwrap_or_default();
    note.truncate(3);
    let fit = ((about_h - s(28.0) - note.len() as f32 * note_step) / step).floor().max(1.0) as usize;
    let writes = v.asking.is_none() && v.search.as_ref().is_some_and(|f| f.letter.is_some());
    let said = if v.asking.is_some() || writes { Vec::new() } else { said(v, &mut m, tk, right - left, fit) };
    let letters = if writes {
        let y1 = about.y1 - s(10.0) - note.len() as f32 * note_step;
        cells(Area { x0: left, y0: about.y0 + s(10.0), x1: right, y1 })
    } else {
        Vec::new()
    };

    // The rows, or the values of the one in hand under its name.
    let (at, total, each, top) = match v.choosing {
        _ if v.asking.is_some() => (0, 0, row_h, list.y0),
        Some(at) => (at, v.rows.get(v.picked).map_or(0, |r| r.values.len()), row_h * 0.84, list.y0 + s(16.0) + t(32.0)),
        None => (v.picked, v.rows.len(), row_h, list.y0),
    };
    let fits = ((list.y1 - top) / each).floor().max(1.0) as usize;
    let first = first_shown(at, total, fits);
    let rows = (first..total.min(first + fits))
        .enumerate()
        .map(|(n, i)| (i, Area { x0: 0.0, y0: top + n as f32 * each, x1: w, y1: top + (n + 1) as f32 * each }))
        .collect();
    Some(Layout { size, k, tk, head, tabs, names, tab_px, ends, list, rows, total, about, said, letters, note, foot, hints })
}

/// The cells of the search's grid in `room`.
fn cells(room: Area) -> Vec<Area> {
    let w = (room.x1 - room.x0) / search::ACROSS as f32;
    let h = (room.y1 - room.y0) / search::DOWN_THE_GRID as f32;
    let area = |at: usize| {
        let (row, across, wide) = search::cell(at);
        let (x0, y0) = (room.x0 + across as f32 * w, room.y0 + row as f32 * h);
        Area { x0, y0, x1: x0 + wide as f32 * w, y1: y0 + h }
    };
    (0..search::GRID.len()).map(area).collect()
}

/// The lines under the rows, at most `fit`: the name of the row in hand with its value whole (the
/// row may have cut either), what it does, and why it cannot be used or what comes after a change.
fn said(v: &View, m: &mut Canvas, tk: f32, room: f32, fit: usize) -> Vec<Said> {
    let Some(row) = v.rows.get(v.picked) else { return Vec::new() };
    let name = if row.button { row.label.clone() } else { format!("{}: {}", row.label, row.value) };
    let off = row.off.as_ref().map(|why| (why, WARN));
    let effect = v.effect.as_ref().map(|(words, next)| (words, if *next { WARN } else { OK }));
    let mut lines = |text: &str, px: f32, weight: i32, ink: Rgb| -> Vec<Said> {
        let font = font(tk, FACE, px, weight);
        m.wrap(text, font, room).into_iter().map(|text| Said { text, font, ink }).collect()
    };
    let mut said = lines(&name, 18.0, 600, TEXT);
    let last: Vec<Said> = off.into_iter().chain(effect).flat_map(|(words, ink)| lines(words, 17.0, 600, ink)).collect();
    let mut about = lines(&v.about, 17.0, 400, SOFT);
    // (What it does gives way; that it goes on is seen.)
    let left = fit.saturating_sub(said.len() + last.len()).max(1);
    if about.len() > left {
        about.truncate(left);
        if let Some(end) = about.last_mut() {
            end.text.push('…');
        }
    }
    said.append(&mut about);
    said.extend(last);
    said
}

/// `text` with its middle at `x`.
fn centred(c: &mut Canvas, x: f32, mid: f32, text: &str, font: Font, ink: Rgb) {
    let w = c.width(text, font);
    c.text(x - w / 2.0, mid, text, font, ink);
}

/// Paints the panel for an output: its size and its pixels.
pub(super) fn paint(v: &View, out_w: u32, out_h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    let l = layout(v, (out_w, out_h))?;
    let mut c = Canvas::new(l.size.0, l.size.1, v.chinese)?;
    let (r, g, b) = GROUND;
    c.px().chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[b, g, r, 0xFF]));
    let (w, h) = (l.size.0 as f32, l.size.1 as f32);
    let line = l.k.max(1.0);
    head(&mut c, &l, v, (out_w, out_h));
    tabs(&mut c, &l, v);
    if let Some(ask) = &v.asking {
        question(&mut c, &l, ask);
    } else if let Some(at) = v.choosing {
        choices(&mut c, &l, v, at);
    } else {
        // (While the letters are in hand no row is.)
        for &(i, area) in &l.rows {
            row(&mut c, &l, &v.rows[i], area, i == v.picked && l.letters.is_empty());
        }
        if v.rows.is_empty() {
            let left = PAD_X * l.k;
            let font = l.font(FACE, 18.0, 500);
            let none = c.fitted(&v.words.find.none, font, w - 2.0 * left);
            c.text(left, l.list.y0 + left + 12.0 * l.tk, &none, font, SOFT);
        }
    }
    if l.rows.len() < l.total {
        // How far down the list what shows is.
        let (top, room) = (l.list.y0, l.list.y1 - l.list.y0);
        let part = |n: usize| room * n as f32 / l.total as f32;
        let first = l.rows.first().map_or(0, |r| r.0);
        c.rect(w - 5.0 * l.k, top, w, l.list.y1, DEEP, 1.0, true);
        c.rect(w - 5.0 * l.k, top + part(first), w, top + part(first + l.rows.len()), EDGE, 1.0, true);
    }
    about(&mut c, &l);
    if let Some(at) = v.search.as_ref().and_then(|f| f.letter) {
        grid(&mut c, &l, v, at);
    }
    foot(&mut c, &l);
    c.outline(0.0, 0.0, w, h, line, LINE, 1.0);
    Some((l.size.0, l.size.1, c.finish()))
}

fn head(c: &mut Canvas, l: &Layout, v: &View, output: (u32, u32)) {
    let (s, t) = (|x: f32| x * l.k, |x: f32| x * l.tk);
    let (left, right) = (s(PAD_X), l.head.x1 - s(PAD_X));
    c.rect(0.0, 0.0, l.head.x1, l.head.y1, CARD, 1.0, true);
    let mid = |x: f32| s(14.0) + t(x);
    let h = &v.head;
    // The title, and the title's frame rate across from it.
    let fps_font = l.font(FACE, 20.0, 600);
    c.text_right(right, mid(18.0), &h.fps, fps_font, TEXT);
    let room = right - left - c.width(&h.fps, fps_font) - s(16.0);
    let title_font = l.font(TITLE_FACE, 25.0, 600);
    let title = c.fitted(&v.title, title_font, room);
    c.text(left, mid(18.0), &title, title_font, TEXT);
    // The screen, and what the last change did.
    let small = l.font(FACE, 16.0, 400);
    let mut end = right;
    if let Some((words, frames)) = &h.gain {
        let ink = match frames {
            0 => MUTE,
            1.. => OK,
            _ => BAD,
        };
        let bold = l.font(FACE, 16.0, 600);
        c.text_right(right, mid(50.0), words, bold, ink);
        end -= c.width(words, bold) + s(16.0);
    }
    let mut screen = format!("{} × {}", output.0, output.1);
    for part in &h.screen {
        screen.push_str(" · ");
        screen.push_str(part);
    }
    let screen = c.fitted(&screen, small, end - left);
    c.text(left, mid(50.0), &screen, small, MUTE);
    // The card's memory, its bar near full told apart (the figures say how near).
    if let Some((words, percent)) = &h.memory {
        c.text(left, mid(78.0), words, small, SOFT);
        let (y, end) = (mid(94.0), left + (right - left) * *percent as f32 / 100.0);
        c.rect(left, y, right, y + s(6.0), DEEP, 1.0, true);
        c.rect(left, y, end, y + s(6.0), if *percent >= 95 { WARN } else { EDGE }, 1.0, true);
    }
    // What waits for the next start.
    if let Some(words) = &v.waiting {
        let y = s(24.0) + t(120.0);
        c.disc(left + s(5.0), y, s(5.0), WARN);
        let bold = l.font(FACE, 16.0, 600);
        let words = c.fitted(words, bold, right - left - s(20.0));
        c.text(left + s(20.0), y, &words, bold, WARN);
    }
}

fn tabs(c: &mut Canvas, l: &Layout, v: &View) {
    let line = l.k.max(1.0);
    c.rect(0.0, l.tabs.y0, l.tabs.x1, l.tabs.y0 + line, LINE, 1.0, true);
    c.rect(0.0, l.tabs.y1 - line, l.tabs.x1, l.tabs.y1, LINE, 1.0, true);
    if let Some(found) = &v.search {
        written(c, l, v, found);
        return;
    }
    let font = l.font(FACE, l.tab_px, 600);
    for (i, (name, area)) in l.names.iter().enumerate() {
        let (x, on) = ((area.x0 + area.x1) / 2.0, i == v.tab);
        centred(c, x, area.mid(), name, font, if on { TEXT } else { MUTE });
        if on {
            let half = c.width(name, font) / 2.0;
            c.rect(x - half, area.y1 - 4.0 * l.k, x + half, area.y1, TEXT, 1.0, true);
        }
    }
    l.ends.iter().for_each(|h| key(c, l, h));
}

/// What is searched for, in the place of the sections.
fn written(c: &mut Canvas, l: &Layout, v: &View, found: &Found) {
    let (s, mid) = (|x: f32| x * l.k, l.tabs.mid());
    let (x0, x1) = (s(PAD_X), l.tabs.x1 - s(PAD_X));
    let half = (l.tabs.y1 - l.tabs.y0) / 2.0 - s(6.0);
    c.rect(x0, mid - half, x1, mid + half, DEEP, 1.0, true);
    c.outline(x0, mid - half, x1, mid + half, l.k.max(1.0), EDGE, 1.0);
    let (left, room) = (x0 + s(12.0), x1 - x0 - s(36.0));
    let mut caret = left;
    if found.query.is_empty() {
        let font = l.font(FACE, 17.0, 400);
        let name = c.fitted(&v.words.find.name, font, room);
        c.text(left + s(8.0), mid, &name, font, MUTE);
    } else {
        let font = l.font(FACE, 18.0, 600);
        let query = c.fitted(&found.query, font, room);
        c.text(left, mid, &query, font, TEXT);
        caret += c.width(&query, font) + s(3.0);
    }
    c.rect(caret, mid - 10.0 * l.tk, caret + s(2.0).max(1.0), mid + 10.0 * l.tk, TEXT, 1.0, true);
}

/// The letters a pad writes with, the one in hand told apart.
fn grid(c: &mut Canvas, l: &Layout, v: &View, at: usize) {
    let gap = 2.0 * l.k;
    for (i, (area, letter)) in l.letters.iter().zip(search::GRID).enumerate() {
        let (ground, ink) = if i == at { (ACCENT, ON_ACCENT) } else { (RAISED, TEXT) };
        c.rect(area.x0 + gap, area.y0 + gap, area.x1 - gap, area.y1 - gap, ground, 1.0, true);
        let (word, font) = match letter {
            ' ' => (v.words.find.space.clone(), l.font(FACE, 15.0, 600)),
            search::BACK_CELL => (v.words.find.erase.clone(), l.font(FACE, 15.0, 600)),
            letter => (letter.to_uppercase().to_string(), l.font(FACE, 19.0, 600)),
        };
        let word = c.fitted(&word, font, area.x1 - area.x0 - 4.0 * gap);
        centred(c, (area.x0 + area.x1) / 2.0, area.mid(), &word, font, ink);
    }
}

/// A key and its word.
fn key(c: &mut Canvas, l: &Layout, hint: &Hint) {
    let (a, mid) = (hint.area, hint.area.mid());
    let font = l.font(FACE, 14.0, 700);
    match hint.disc {
        Some(colour) => {
            let r = (a.y1 - a.y0) / 2.0;
            c.disc(a.x0 + r, mid, r, colour);
            centred(c, a.x0 + r, mid, &hint.key, font, ON_ACCENT);
        }
        None => {
            let end = if hint.word.is_empty() { a.x1 } else { hint.word_at - 8.0 * l.k };
            c.outline(a.x0, a.y0, end, a.y1, l.k.max(1.0), EDGE, 1.0);
            centred(c, (a.x0 + end) / 2.0, mid, &hint.key, font, SOFT);
        }
    }
    c.text(hint.word_at, mid, &hint.word, l.font(FACE, 16.0, 500), SOFT);
}

/// The ground of the row in hand, or the line over another.
fn ground(c: &mut Canvas, l: &Layout, area: Area, picked: bool) {
    if picked {
        c.rect(area.x0, area.y0, area.x1, area.y1, RAISED, 1.0, true);
        c.rect(area.x0, area.y0, area.x0 + 5.0 * l.k, area.y1, ACCENT, 1.0, true);
    } else if area.y0 > l.list.y0 {
        c.rect(area.x0, area.y0, area.x1, area.y0 + l.k.max(1.0), LINE, 1.0, true);
    }
}

fn row(c: &mut Canvas, l: &Layout, row: &Row, area: Area, picked: bool) {
    let s = |x: f32| x * l.k;
    ground(c, l, area, picked);
    let high = |part: f32| area.y0 + (area.y1 - area.y0) * part;
    let values = l.values(area);
    let ink = if row.off.is_some() { MUTE } else { TEXT };
    // Its name, over why it is dimmed or waits.
    let left = s(PAD_X);
    let room = values.x0 - left - s(12.0);
    let name = l.font(FACE, 20.0, 500);
    let small = l.font(FACE, 14.0, 500);
    let label = c.fitted(&row.label, name, room);
    let under = row.off.as_ref().map(|why| (why, MUTE)).or(row.waits.as_ref().map(|why| (why, WARN)));
    c.text(left, if under.is_some() { high(0.36) } else { area.mid() }, &label, name, ink);
    if let Some((why, ink)) = under {
        let why = c.fitted(why, small, room);
        c.text(left, high(0.74), &why, small, ink);
    }
    if row.waits.is_some() {
        c.disc(left - s(10.0), high(0.36), s(4.0), WARN);
    }
    // Its value, between the arrows while it is in hand, over the scale of those it can have.
    let x = (values.x0 + values.x1) / 2.0;
    let steps = steps(row);
    let room = values.x1 - values.x0 - s(64.0);
    let bold = [20.0, 16.0, 14.0].map(|px| l.font(FACE, px, 600));
    let bold = bold.into_iter().find(|&f| c.width(&row.value, f) <= room).unwrap_or(bold[2]);
    let value = c.fitted(&row.value, bold, room);
    if row.button {
        let half = c.width(&value, bold) / 2.0 + s(16.0);
        c.outline(x - half, high(0.18), x + half, high(0.82), s(1.5).max(1.0), if picked { ACCENT } else { EDGE }, 1.0);
        centred(c, x, area.mid(), &value, bold, ink);
    } else {
        let mid = if row.values.len() > 1 { high(0.38) } else { area.mid() };
        centred(c, x, mid, &value, bold, ink);
        if picked && steps {
            c.chevron(values.x0 + s(12.0), mid, s(16.0), false, ACCENT);
            c.chevron(values.x1 - s(12.0), mid, s(16.0), true, ACCENT);
        }
        if row.values.len() > 1 {
            scale(c, l, row, l.marks(area), picked);
        }
    }
    match row.lit {
        Some(Lit::Asked) => c.outline(area.x0, area.y0, area.x1, area.y1, s(3.0), ACCENT, 1.0),
        Some(Lit::Itself) => c.outline(area.x0, area.y0, area.x1, area.y1, s(3.0), WARN, 1.0),
        None => {}
    }
}

/// How many values a row has and which is on: a tick each or, for many, a bar. Under the default's
/// there is a dot.
fn scale(c: &mut Canvas, l: &Layout, row: &Row, area: Area, picked: bool) {
    let s = |x: f32| x * l.k;
    let n = row.values.len();
    let on = if row.off.is_some() {
        MUTE
    } else if picked {
        ACCENT
    } else {
        SOFT
    };
    let place = scale_place(area.x1 - area.x0, n, s(4.0));
    if n > TICKS {
        c.rect(area.x0, area.y0 + s(1.0), area.x1, area.y1 - s(1.0), EDGE, 0.6, true);
    }
    for i in 0..n {
        let (x0, x1) = place(i);
        let (x0, x1) = (area.x0 + x0, area.x0 + x1);
        if i == row.at {
            let more = if n > TICKS { s(2.0) } else { 0.0 };
            c.rect(x0, area.y0 - more, x1, area.y1 + more, on, 1.0, true);
        } else if n <= TICKS {
            c.rect(x0, area.y0, x1, area.y1, EDGE, 0.6, true);
        }
        if row.default == Some(i) {
            c.disc((x0 + x1) / 2.0, area.y1 + s(6.0), s(2.5), SOFT);
        }
    }
}

/// Where the mark of each of `n` values begins and ends on a scale `width` long: side by side, `gap`
/// apart, up to [`TICKS`]; more, a mark three gaps wide where the value is.
fn scale_place(width: f32, n: usize, gap: f32) -> impl Fn(usize) -> (f32, f32) {
    let n = n.max(1) as f32;
    move |i| {
        let i = i as f32;
        if n > TICKS as f32 {
            let mark = 3.0 * gap;
            let x = (width - mark) * i / (n - 1.0);
            (x, x + mark)
        } else {
            let each = (width - gap * (n - 1.0)) / n;
            let x = i * (each + gap);
            (x, x + each)
        }
    }
}

/// Of the `n` values [`scale_place`] has on a scale `width` long, the one nearest to `x`.
fn value_at(width: f32, n: usize, gap: f32, x: f32) -> usize {
    let last = n.saturating_sub(1) as f32;
    let at = if n > TICKS {
        let mark = 3.0 * gap;
        ((x - mark / 2.0) / (width - mark) * last).round()
    } else {
        (x / width * n as f32).floor()
    };
    // (Beside the scale: the first or the last.)
    at.clamp(0.0, last) as usize
}

/// The values of the row in hand, one of which is chosen.
fn choices(c: &mut Canvas, l: &Layout, v: &View, at: usize) {
    let s = |x: f32| x * l.k;
    let Some(row) = v.rows.get(v.picked) else { return };
    let left = s(PAD_X);
    let top = l.list.y0 + s(8.0) + 16.0 * l.tk;
    c.chevron(left + s(5.0), top, s(16.0), false, MUTE);
    let title = l.font(FACE, 18.0, 600);
    let label = c.fitted(&row.label, title, l.list.x1 - 2.0 * left - s(20.0));
    c.text(left + s(22.0), top, &label, title, MUTE);
    let font = l.font(FACE, 19.0, 500);
    let small = l.font(FACE, 14.0, 500);
    for &(i, area) in &l.rows {
        ground(c, l, area, i == at);
        let mid = area.mid();
        if i == row.at {
            // The one it has.
            c.disc(left + s(5.0), mid, s(5.0), if i == at { ACCENT } else { SOFT });
        }
        let mut end = area.x1 - left;
        if row.default == Some(i) {
            c.text_right(end, mid, &v.words.default, small, MUTE);
            end -= c.width(&v.words.default, small) + s(16.0);
        }
        let value = c.fitted(&row.values[i], font, end - left - s(22.0));
        c.text(left + s(22.0), mid, &value, font, if i == at { TEXT } else { SOFT });
    }
}

/// The question in place of the rows, over the time there is for it.
fn question(c: &mut Canvas, l: &Layout, ask: &Ask) {
    let left = PAD_X * l.k;
    let room = l.list.x1 - 2.0 * left;
    let mut y = l.list.y0 + left + 16.0 * l.tk;
    for (text, font, ink) in [(&ask.title, l.font(FACE, 22.0, 600), TEXT), (&ask.text, l.font(FACE, 18.0, 400), SOFT)] {
        for said in c.wrap(text, font, room) {
            c.text(left, y, &said, font, ink);
            y += 30.0 * l.tk;
        }
        y += 8.0 * l.k;
    }
    if let Some((seconds, part)) = ask.left {
        y += 20.0 * l.tk;
        c.text(left, y, &format!("{seconds} s"), l.font(TITLE_FACE, 38.0, 600), WARN);
        y += 32.0 * l.tk;
        let (x1, high) = (l.list.x1 - left, 8.0 * l.k);
        c.rect(left, y, x1, y + high, DEEP, 1.0, true);
        c.rect(left, y, left + (x1 - left) * part.clamp(0.0, 1.0), y + high, WARN, 1.0, true);
    }
}

fn about(c: &mut Canvas, l: &Layout) {
    let left = PAD_X * l.k;
    let a = l.about;
    c.rect(a.x0, a.y0, a.x1, a.y1, CARD, 1.0, true);
    c.rect(a.x0, a.y0, a.x1, a.y0 + l.k.max(1.0), LINE, 1.0, true);
    let step = 24.0 * l.tk;
    let mut y = a.y0 + 12.0 * l.k + step / 2.0;
    for said in &l.said {
        c.text(left, y, &said.text, said.font, said.ink);
        y += step;
    }
    let step = 22.0 * l.tk;
    let mut y = a.y1 - 8.0 * l.k - step * (l.note.len() as f32 - 0.5);
    for note in &l.note {
        c.text(left, y, note, l.font(FACE, 16.0, 600), WARN);
        y += step;
    }
}

fn foot(c: &mut Canvas, l: &Layout) {
    let f = l.foot;
    c.rect(f.x0, f.y0, f.x1, f.y1, DEEP, 1.0, true);
    c.rect(f.x0, f.y0, f.x1, f.y0 + l.k.max(1.0), LINE, 1.0, true);
    l.hints.iter().for_each(|h| key(c, l, h));
}

#[cfg(test)]
mod tests {
    use super::super::finding::Labels;
    use super::super::{Head, Words};
    use super::*;

    const SIZES: [(u32, u32); 4] = [(1920, 1080), (2560, 1440), (3840, 2160), (3440, 1440)];

    fn sample() -> View {
        let row = |label: &str, values: &[&str], at: usize| Row {
            label: label.into(),
            value: values[at].into(),
            values: values.iter().map(|&v| v.into()).collect(),
            at,
            default: Some(0),
            ..Row::default()
        };
        let brightness: Vec<String> = (-10..=10).map(|n| format!("{:+.1} EV", f64::from(n) / 5.0)).collect();
        let brightness: Vec<&str> = brightness.iter().map(String::as_str).collect();
        View {
            chinese: false,
            title: "CITRONE SETTINGS".into(),
            head: Head {
                fps: "58 fps".into(),
                gain: Some(("+6 after the change".into(), 6)),
                screen: vec!["165 Hz".into(), "HDR".into()],
                memory: Some(("Video memory 11.2 of 15.1 GB".into(), 74)),
            },
            waiting: Some("2 changes wait for the next start".into()),
            tabs: ["Smoothness", "Image", "Shadows", "Controls", "Screen", "Game"].map(String::from).into(),
            tab: 0,
            search: None,
            rows: vec![
                row("Upscaler", &["default (DLSS or FSR)", "off", "DLSS", "FSR"], 3),
                row("Upscaler mode", &["default (performance)", "ultra quality · 1968 × 1104", "quality", "balanced"], 1),
                Row { waits: Some("Next start: read once".into()), ..row("FSR version", &["Auto", "FSR 4", "FSR 3.1"], 1) },
                row("Frame generation", &["default (off)", "off", "2x", "3x", "4x", "5x", "6x"], 0),
                Row {
                    off: Some("Frame generation is off".into()),
                    fix: Some("Turn on frame generation (2x)".into()),
                    ..row("Frame generator", &["default", "DLSS", "FSR"], 0)
                },
                Row { lit: Some(Lit::Asked), ..row("Frame rate", &["title (30)", "30", "40", "60", "120"], 3) },
                Row { lit: Some(Lit::Itself), ..row("AMD Anti-Lag 2", &["default (off)", "off", "on"], 2) },
                Row { off: Some("Only with an NVIDIA card".into()), ..row("NVIDIA Reflex", &["default (on)", "off", "on"], 0) },
                row("Brightness", &brightness, 13),
                Row { button: true, default: None, ..row("Restart game", &["Restart now"], 0) },
            ],
            picked: 1,
            about: "The size the upscaler draws the picture at before it makes it as large as the screen: \
                    smaller is faster, larger is sharper."
                .into(),
            effect: Some(("At once, after a short pause: the picture is made again, a moment still is normal.".into(), false)),
            choosing: None,
            asking: None,
            note: None,
            compares: false,
            pad: true,
            playstation: false,
            text: 1.0,
            words: Words {
                change: "Change".into(),
                open: "Open".into(),
                choose: "Choose".into(),
                default: "Default".into(),
                all: "All default".into(),
                see: "Hold: see the game".into(),
                close: "Close".into(),
                back: "Back".into(),
                before: "Hold: before the changes".into(),
                find: Labels::now(),
            },
        }
    }

    /// A style of the picture just chosen: the options it set are lit as changed by themselves.
    fn styled(base: View) -> View {
        let row = |label: &str, values: &[&str], at: usize, lit: Lit| Row {
            label: label.into(),
            value: values[at].into(),
            values: values.iter().map(|&v| v.into()).collect(),
            at,
            default: Some(0),
            lit: Some(lit),
            ..Row::default()
        };
        let mut rows = vec![
            row("Picture style", &["Yours", "Cinema", "Neon", "Clear night"], 2, Lit::Asked),
            row("Upscaler sharpening", &["default (off)", "off", "0.3", "0.6", "1"], 3, Lit::Itself),
            row("Exposure (EV)", &["default (0.0 EV)", "-0.25", "0.0", "+0.25"], 3, Lit::Itself),
            row("Gamma", &["title (15)", "12", "13", "18"], 1, Lit::Itself),
        ];
        rows.extend(base.rows.iter().skip(4).cloned());
        View {
            tab: 1,
            rows,
            picked: 0,
            about: "Sets gamma, exposure and sharpening together; no colour is changed. Neon: brighter lights over \
                    deeper shadows, sharper."
                .into(),
            effect: Some(("At once.".into(), false)),
            note: Some("Also changed: Upscaler sharpening, Exposure (EV), Gamma".into()),
            ..base
        }
    }

    #[test]
    fn a_row_that_cannot_be_used_has_the_key_of_what_it_lacks_alone() {
        let v = View { picked: 4, ..sample() };
        let of = |v: &View| keys(v).iter().map(|k| k.0).collect::<Vec<_>>();
        assert_eq!(keys(&v)[0], (CONFIRM, "Turn on frame generation (2x)"));
        assert_eq!(of(&v), [CONFIRM, RESET, RESET_ALL, SEE, BACK, SEARCH]);
        // Nothing to turn on: a card's maker stays what it is.
        assert_eq!(of(&View { picked: 7, ..sample() }), [RESET, RESET_ALL, SEE, BACK, SEARCH]);
        assert_eq!(of(&sample())[..2], [LEFT | RIGHT, CONFIRM]);
        // A button is pressed: it has no value to change or to put back.
        assert_eq!(of(&View { picked: 9, ..sample() }), [CONFIRM, RESET_ALL, SEE, BACK, SEARCH]);
    }

    #[test]
    fn a_question_has_its_own_keys_and_a_look_at_the_game() {
        let of = |v: &View| keys(v).iter().map(|k| k.0).collect::<Vec<_>>();
        let asking = ask("?", "", &[(CONFIRM, "Yes"), (BACK, "No")], None);
        assert_eq!(of(&View { asking, compares: true, ..sample() }), [CONFIRM, BACK, SEE]);
        // The picture without the changes only where there are some.
        assert!(!of(&sample()).contains(&BEFORE));
        assert_eq!(of(&View { compares: true, ..sample() })[4..], [SEE, BEFORE, BACK, SEARCH]);
    }

    /// A search for `query`, its letter `letter` in hand, that found the rows `picks` of the sample.
    fn searched(base: View, query: &str, letter: Option<usize>, picks: &[usize]) -> View {
        View {
            tabs: Vec::new(),
            search: Some(Found { query: query.into(), letter }),
            rows: picks.iter().map(|&i| base.rows[i].clone()).collect(),
            picked: 0,
            about: if picks.is_empty() { String::new() } else { base.about.clone() },
            effect: base.effect.clone().filter(|_| !picks.is_empty()),
            ..base
        }
    }

    #[test]
    fn a_search_names_only_the_keys_it_has() {
        let of = |v: &View| keys(v).iter().map(|k| k.0).collect::<Vec<_>>();
        let pad = |letter, picks: &[usize]| searched(sample(), "frame", letter, picks);
        assert_eq!(of(&pad(Some(4), &[3, 4])), [CONFIRM, RESET, RESET_ALL, BACK]);
        assert_eq!(of(&pad(None, &[3, 4])), [LEFT | RIGHT, CONFIRM, RESET, RESET_ALL, BACK]);
        assert_eq!(of(&pad(None, &[])), [RESET_ALL, BACK]);
        // The space writes: it is no key for the default.
        let keyboard = |picks: &[usize]| View { pad: false, ..searched(sample(), "frame", None, picks) };
        assert_eq!(of(&keyboard(&[3, 4])), [LEFT | RIGHT, CONFIRM, ERASE, BACK]);
        assert_eq!(of(&keyboard(&[])), [ERASE, BACK]);
    }

    #[test]
    fn the_pointer_finds_the_letters_and_not_the_sections() {
        let v = searched(sample(), "fr", Some(0), &[3, 4]);
        let l = layout(&v, (2560, 1440)).expect("laid out");
        let at = |a: Area| l.at(&v, (a.x0 + a.x1) / 2.0, a.mid());
        assert_eq!(l.letters.len(), search::GRID.len());
        assert!((0..l.letters.len()).all(|i| at(l.letters[i]) == Some(Part::Letter(i))));
        assert_eq!(at(l.ends[0].area), None);
        assert!(l.letters.iter().all(|a| a.y0 >= l.about.y0 && a.y1 <= l.about.y1 && a.x1 <= l.about.x1));
    }

    #[test]
    fn the_pointer_holds_the_scale_and_finds_its_values() {
        let v = sample();
        let l = layout(&v, (2560, 1440)).expect("laid out");
        // The ticks of a few values, and the bar of many.
        for i in [1, 8] {
            let slide = l.slide(&v, i).expect("a scale");
            let place = scale_place(slide.area.x1 - slide.area.x0, slide.n, slide.gap);
            for n in 0..slide.n {
                let (x0, x1) = place(n);
                let x = slide.area.x0 + (x0 + x1) / 2.0;
                assert_eq!(slide.value(x), n, "row {i}");
                assert_eq!(l.at(&v, x, slide.area.mid()), Some(Part::Scale(i)));
            }
            assert_eq!((slide.value(-900.0), slide.value(9000.0)), (0, slide.n - 1));
        }
        // None on a row that cannot be used, nor on one to press.
        assert!(l.slide(&v, 4).is_none() && l.slide(&v, 9).is_none());
    }

    fn ask(title: &str, text: &str, keys: &[(u32, &str)], left: Option<(u64, f32)>) -> Option<Ask> {
        let keys = keys.iter().map(|&(act, word)| (act, word.to_owned())).collect();
        Some(Ask { title: title.into(), text: text.into(), keys, left })
    }

    /// The rows with the one at `row` on its value `to`.
    fn slid(v: &View, row: usize, to: usize) -> Vec<Row> {
        let mut rows = v.rows.clone();
        rows[row].value = rows[row].values[to].clone();
        rows[row].at = to;
        rows
    }

    /// The states the panel goes through, by name.
    fn states() -> Vec<(&'static str, View)> {
        let base = sample();
        vec![
            ("rows", base.clone()),
            ("keys", View { pad: false, picked: 4, effect: None, note: Some("Frame generation is off".into()), ..base.clone() }),
            ("list", View { choosing: Some(2), ..base.clone() }),
            // What a row lacks, and the key that turns it on.
            ("fix", View { picked: 4, effect: Some(("Turn on frame generation (2x). At once.".into(), false)), ..base.clone() }),
            ("style", styled(base.clone())),
            ("long", View { choosing: Some(17), picked: 8, ..base.clone() }),
            (
                "ask",
                View {
                    asking: ask(
                        "Reset settings to default?",
                        "The settings in this tab.",
                        &[(CONFIRM, "Yes"), (BACK, "No")],
                        None,
                    ),
                    ..base.clone()
                },
            ),
            // A change on trial, with the time there is to keep it.
            (
                "keep",
                View {
                    asking: ask(
                        "Keep Upscaler mode: ultra quality · 1968 × 1104?",
                        "Without an answer it goes back to default (performance).",
                        &[(CONFIRM, "Keep"), (BACK, "Go back"), (LEFT | RIGHT, "Change")],
                        Some((7, 0.68)),
                    ),
                    ..base.clone()
                },
            ),
            (
                "culprit",
                View {
                    asking: ask(
                        "Is the picture right now?",
                        "3 of the 6 changed options are at their default. Question 2, at most 4.",
                        &[(CONFIRM, "Yes, it is right"), (RESET, "No, still wrong"), (BACK, "Stop")],
                        None,
                    ),
                    pad: false,
                    ..base.clone()
                },
            ),
            (
                "culprit-found",
                View {
                    asking: ask(
                        "It is Motion blur",
                        "It is at its default now; it was on. The others have their values again.",
                        &[(CONFIRM, "Leave it at default"), (BACK, "Put its value back")],
                        None,
                    ),
                    ..base.clone()
                },
            ),
            // The values of before while the key is held, on both kinds of keys.
            (
                "before",
                View {
                    note: Some("Before the changes: Exposure (EV): default (0.0 EV), Gamma: title (15)".into()),
                    compares: true,
                    ..base.clone()
                },
            ),
            ("before-keys", View { compares: true, pad: false, ..base.clone() }),
            // A search with a pad (its letters, then its rows), with a keyboard, and one that finds nothing.
            ("search-start", searched(base.clone(), "", Some(0), &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9])),
            ("search-letters", searched(base.clone(), "frame g", Some(6), &[3, 4])),
            ("search-rows", searched(base.clone(), "frame", None, &[3, 4, 5])),
            ("search-keys", View { pad: false, ..searched(base.clone(), "frame", None, &[3, 4, 5]) }),
            ("search-none", View { pad: false, ..searched(base.clone(), "frome", None, &[]) }),
            ("search-large", View { text: 1.4, ..searched(base.clone(), "frame g", Some(37), &[3, 4]) }),
            // The mark of a scale held by the pointer: the value it is over.
            ("slider", View { picked: 8, rows: slid(&base, 8, 18), pad: false, ..base.clone() }),
            ("large", View { text: 1.4, playstation: true, picked: 9, ..base }),
        ]
    }

    #[test]
    fn the_panel_is_as_high_as_the_output_and_leaves_the_game_in_view() {
        for (output, size) in SIZES.into_iter().zip([(510, 1044), (680, 1392), (1020, 2088), (680, 1392)]) {
            for (name, v) in states() {
                let (w, h, px) = paint(&v, output.0, output.1).expect("painted");
                assert_eq!((w, h), size, "{name} on {output:?}");
                assert_eq!(px.len(), (w * h) as usize);
                assert!(px.iter().all(|p| p[3] == 255), "the panel is solid");
            }
        }
        // Small and narrow ones have it whole too, and never over more than some half of them.
        for output in [(1280, 720), (1280, 1024), (1080, 1920), (640, 480)] {
            let (w, h, _) = paint(&sample(), output.0, output.1).expect("painted");
            assert!(w * 100 <= output.0 * 58 && h <= output.1, "{w}x{h} on {output:?}");
        }
        assert!(paint(&sample(), 300, 200).is_none());
    }

    #[test]
    fn nothing_stands_over_anything_else() {
        for output in SIZES.into_iter().chain([(1280, 720), (1280, 1024)]) {
            for (name, v) in states() {
                let l = layout(&v, output).expect("laid out");
                let bands = [l.head, l.tabs, l.list, l.about, l.foot];
                assert!(bands.windows(2).all(|b| b[0].y1 <= b[1].y0 + 0.01 && b[0].y0 < b[0].y1), "{name}: {bands:?}");
                assert!(l.foot.y1 <= l.size.1 as f32 + 0.01);
                assert!(l.rows.iter().all(|r| r.1.y0 >= l.list.y0 && r.1.y1 <= l.list.y1 + 0.01), "{name} on {output:?}");
                assert!(l.hints.iter().all(|h| h.area.x1 <= l.size.0 as f32), "{name} on {output:?}");
                assert!(l.names.windows(2).all(|n| n[0].1.x1 <= n[1].1.x0 + 0.01));
                // The one in hand always shows.
                let at = v.choosing.unwrap_or(v.picked);
                assert!(l.total == 0 || l.rows.iter().any(|r| r.0 == at), "{name} on {output:?}");
            }
        }
    }

    #[test]
    fn the_rows_of_a_section_fit_without_scrolling() {
        for output in SIZES {
            assert_eq!(layout(&sample(), output).expect("laid out").rows.len(), 10, "{output:?}");
        }
    }

    #[test]
    fn the_pointer_finds_what_is_drawn() {
        let v = sample();
        let l = layout(&v, (2560, 1440)).expect("laid out");
        let middle = |a: Area| ((a.x0 + a.x1) / 2.0, a.mid());
        let at = |(x, y): (f32, f32)| l.at(&v, x, y);
        assert_eq!(at(middle(l.names[2].1)), Some(Part::Tab(2)));
        assert_eq!(at(middle(l.ends[1].area)), Some(Part::Key(NEXT_PAGE)));
        assert_eq!(at(middle(l.hints[5].area)), Some(Part::Key(BACK)));
        let row = l.rows[1].1;
        let values = l.values(row);
        assert_eq!(at((60.0, row.mid())), Some(Part::Row(1)));
        assert_eq!(at((values.x0 + 12.0, row.mid())), Some(Part::Less(1)));
        assert_eq!(at((values.x1 - 12.0, row.mid())), Some(Part::More(1)));
        // One that cannot be used has no arrows.
        let off = l.rows[4].1;
        assert_eq!(at((values.x0 + 12.0, off.mid())), Some(Part::Row(4)));
        assert_eq!(at((300.0, 40.0)), None);
        let v = View { choosing: Some(0), ..v };
        let l = layout(&v, (2560, 1440)).expect("laid out");
        let (x, y) = middle(l.rows[2].1);
        assert_eq!(l.at(&v, x, y), Some(Part::Value(2)));
    }

    #[test]
    fn a_long_list_keeps_the_one_in_hand_in_view() {
        assert_eq!(first_shown(0, 21, 9), 0);
        assert_eq!(first_shown(10, 21, 9), 6);
        assert_eq!(first_shown(20, 21, 9), 12);
        assert_eq!(first_shown(3, 5, 9), 0);
    }

    #[test]
    fn every_value_has_its_place_on_the_scale() {
        for n in [2, 3, TICKS, TICKS + 1, 41] {
            let place = scale_place(200.0, n, 4.0);
            assert!(place(0).0.abs() < 0.01 && (place(n - 1).1 - 200.0).abs() < 0.01, "{n}");
            assert!((1..n).all(|i| place(i).0 > place(i - 1).0), "{n}");
        }
    }

    /// The menu over a plain picture, half bright and half dark, in every state and at several
    /// screens' sizes, beside the file `HLE_MENU_SHOT` names (nothing is written without it).
    #[test]
    fn pictures() {
        let Some(path) = std::env::var_os("HLE_MENU_SHOT") else { return };
        let path = std::path::PathBuf::from(path);
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        for (w, h) in SIZES {
            for (name, v) in states() {
                let (pw, ph, panel) = paint(&v, w, h).expect("painted");
                let mut px: Vec<palette::Rgb> =
                    (0..w * h).map(|i| if i / w < h / 3 { palette::SOFT } else { palette::RAISED }).collect();
                let gap = left_gap(h);
                for y in 0..ph {
                    for x in 0..pw {
                        let [r, g, b, _] = panel[(y * pw + x) as usize];
                        px[((gap + y) * w + gap + x) as usize] = [r, g, b];
                    }
                }
                let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
                out.extend(px.iter().flatten());
                std::fs::write(path.with_file_name(format!("{stem}-{name}-{w}x{h}.ppm")), out).expect("written");
            }
        }
    }
}
