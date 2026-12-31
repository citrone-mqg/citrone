// Ported from the author's own panel for another tree.
//! The picture a counter is drawn into: a premultiplied RGBA picture, on the processor, with
//! rounded shapes and Windows' own fonts (Verdana for the words, a narrow Bahnschrift for the
//! figures), smoothed. Places and sizes are in units, [`Canvas::k`] pixels each.

use std::cell::RefCell;
use std::rc::Rc;

use hle_core::palette::{self, Rgb};

/// How much larger the figures (Bahnschrift) are drawn than the size asked, up to
/// [`FIGURES_UP_TO`]: condensed, they look smaller than Verdana's words at one size.
const FIGURES: f32 = 1.18;
const FIGURES_UP_TO: f32 = 18.0;

/// How a text is written: its size in units, its weight (400 for the words, 600 or more for the
/// figures) and its colour.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ink {
    pub(super) size: f32,
    pub(super) weight: i32,
    pub(super) colour: Rgb,
}

impl Ink {
    /// A word's.
    pub(super) fn word(size: f32, colour: Rgb) -> Ink {
        Ink { size, weight: 400, colour }
    }

    /// A figure's.
    pub(super) fn figure(size: f32, colour: Rgb) -> Ink {
        Ink { size, weight: 600, colour }
    }

    fn is_figure(&self) -> bool {
        self.weight >= 600
    }

    /// The size it is drawn at, in units.
    fn drawn(&self) -> f32 {
        if self.is_figure() && self.size <= FIGURES_UP_TO { self.size * FIGURES } else { self.size }
    }

    fn face(&self) -> Face {
        if self.is_figure() { Face::Figures } else { Face::Plain }
    }
}

/// A premultiplied RGBA picture (bytes R, G, B, A).
pub(super) struct Canvas {
    pub(super) w: u32,
    pub(super) h: u32,
    pub(super) px: Vec<u8>,
    /// Pixels a unit.
    pub(super) k: f32,
    /// How dark the halo round the letters is, 0 to 1: they read without it over a solid ground,
    /// and need it where the game shows through.
    pub(super) halo: f32,
}

/// A text's face: Verdana, or Windows' own Bahnschrift, semibold and a little narrow (Verdana
/// where Windows has not got it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Face {
    #[default]
    Plain,
    Figures,
}

impl Face {
    /// The name Windows knows it by, and gives back.
    fn name(self) -> &'static str {
        match self {
            Face::Plain => "Verdana",
            Face::Figures => "Bahnschrift SemiBold Condensed",
        }
    }
}

/// The room `text` takes, in units of `k` pixels.
pub(super) fn width(k: f32, ink: Ink, text: &str) -> f32 {
    drawing(k, ink, text).map_or(0.0, |d| d.advance / k)
}

/// `text` in lines no wider than `room` units, cut at its spaces (a word wider than that has a
/// line of its own).
pub(super) fn wrapped(k: f32, ink: Ink, text: &str, room: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if let Some(last) = lines.last_mut() {
            let longer = format!("{last} {word}");
            if width(k, ink, &longer) <= room {
                *last = longer;
                continue;
            }
        }
        lines.push(word.to_owned());
    }
    lines
}

fn drawing(k: f32, ink: Ink, text: &str) -> Option<Rc<Drawing>> {
    GDI.with(|g| {
        let mut g = g.borrow_mut();
        let g = g.get_or_insert_with(Gdi::new);
        g.choose(ink.face());
        g.cached(ink.drawn() * k, ink.weight, text)
    })
}

/// How far a point is outside a box with rounded corners, in pixels (under 0: inside): from the
/// box's middle, half its sides less the corners' radius, and that radius.
fn outside((x, y): (f32, f32), (cx, cy): (f32, f32), (hx, hy): (f32, f32), r: f32) -> f32 {
    let (qx, qy) = ((x - cx).abs() - hx, (y - cy).abs() - hy);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

impl Canvas {
    /// A clear picture `w` x `h` units large.
    pub(super) fn new(w: f32, h: f32, k: f32) -> Canvas {
        let side = |v: f32| (v * k).ceil().max(1.0) as u32;
        let (w, h) = (side(w), side(h));
        Canvas { w, h, px: vec![0; (w * h * 4) as usize], k, halo: 1.0 }
    }

    /// `colour` at `alpha` over what is there, at one pixel.
    fn put(&mut self, x: i32, y: i32, [r, g, b]: Rgb, alpha: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || alpha <= 0.0 {
            return;
        }
        let a = alpha.min(1.0);
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        let keep = 1.0 - a;
        let p = &mut self.px[i..i + 4];
        p[0] = (f32::from(r) * a + f32::from(p[0]) * keep).round() as u8;
        p[1] = (f32::from(g) * a + f32::from(p[1]) * keep).round() as u8;
        p[2] = (f32::from(b) * a + f32::from(p[2]) * keep).round() as u8;
        p[3] = (255.0 * a + f32::from(p[3]) * keep).round() as u8;
    }

    /// The card all the rest lies on: the whole picture in `colour` at `alpha`, its corners
    /// rounded by `r` units, with a thin line along its edge.
    pub(super) fn card(&mut self, r: f32, colour: Rgb, alpha: f32) {
        let (w, h) = (self.w as f32, self.h as f32);
        let r = (r * self.k).min(w / 2.0).min(h / 2.0);
        let line = self.k.round().max(1.0);
        // Premultiplied, on a picture that is clear.
        let solid = |colour: Rgb, a: f32| {
            let [r, g, b] = colour.map(|c| (f32::from(c) * a).round() as u8);
            [r, g, b, (255.0 * a).round() as u8]
        };
        let flat = solid(colour, alpha);
        let from = r.max(line + 1.0);
        for (i, p) in self.px.chunks_exact_mut(4).enumerate() {
            let (x, y) = ((i as u32 % self.w) as f32 + 0.5, (i as u32 / self.w) as f32 + 0.5);
            // (All but the rim is one colour.)
            if x > from && x < w - from && y > from && y < h - from {
                p.copy_from_slice(&flat);
                continue;
            }
            let d = outside((x, y), (w / 2.0, h / 2.0), (w / 2.0 - r, h / 2.0 - r), r);
            let edge = (d + line + 0.5).clamp(0.0, 1.0);
            let ink = palette::laid_on(palette::LINE, f64::from(edge), colour);
            p.copy_from_slice(&solid(ink, alpha * (0.5 - d).clamp(0.0, 1.0)));
        }
    }

    /// A box at (`x`, `y`), `w` x `h` units, its corners rounded by `r`. With square corners its
    /// sides are whole pixels, at least one apart.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, colour: Rgb, alpha: f32) {
        let k = self.k;
        let (mut x0, mut y0, mut x1, mut y1) = (x * k, y * k, (x + w) * k, (y + h) * k);
        if r <= 0.0 {
            (x0, y0) = (x0.round(), y0.round());
            (x1, y1) = (x1.round().max(x0 + 1.0), y1.round().max(y0 + 1.0));
        }
        let r = (r * k).min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        let middle = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let half = ((x1 - x0) / 2.0 - r, (y1 - y0) / 2.0 - r);
        for py in y0.floor() as i32..y1.ceil() as i32 {
            for px in x0.floor() as i32..x1.ceil() as i32 {
                let d = outside((px as f32 + 0.5, py as f32 + 0.5), middle, half, r);
                self.put(px, py, colour, alpha * (0.5 - d).clamp(0.0, 1.0));
            }
        }
    }

    /// `text` from `x`, the middle of its capitals and figures at `mid`; returns the room it took.
    pub(super) fn text(&mut self, x: f32, mid: f32, ink: Ink, text: &str) -> f32 {
        let k = self.k;
        let Some(d) = drawing(k, ink, text) else { return 0.0 };
        let size = ink.drawn() * k;
        let x0 = (x * k).round() as i32;
        // (Both faces have the middle of their figures this far down their cell.)
        let y0 = (mid * k - size * 0.615).round() as i32;
        // A dark halo first (below and to the right, and a lighter one on the other sides), so that
        // small text reads over a bright picture and over a grey one.
        let off = (size / 14.0).round().max(1.0) as i32;
        let halo = self.halo;
        for (dx, dy, colour, alpha) in [
            (off, off, palette::DEEP, 0.80 * halo),
            (off, 0, palette::DEEP, 0.55 * halo),
            (0, off, palette::DEEP, 0.55 * halo),
            (-off, 0, palette::DEEP, 0.30 * halo),
            (0, -off, palette::DEEP, 0.30 * halo),
            (0, 0, ink.colour, 1.0),
        ] {
            if alpha <= 0.0 {
                continue;
            }
            for yy in 0..d.h {
                for xx in 0..d.w {
                    let m = d.mask[(yy * d.w + xx) as usize];
                    if m > 0 {
                        self.put(x0 + xx as i32 + dx, y0 + yy as i32 + dy, colour, alpha * f32::from(m) / 255.0);
                    }
                }
            }
        }
        d.advance / k
    }

    /// As [`Canvas::text`], `text` ending at `x`.
    pub(super) fn text_to(&mut self, x: f32, mid: f32, ink: Ink, text: &str) {
        self.text(x - width(self.k, ink, text), mid, ink, text);
    }
}

fn is_digit(unit: u16) -> bool {
    (u16::from(b'0')..=u16::from(b'9')).contains(&unit)
}

/// Whether a text is laid out character by character, every digit in the same room: a figure
/// that changes then keeps its size and moves nothing. (Not with a surrogate pair, which must not
/// be split.)
fn tabular(wide: &[u16]) -> bool {
    wide.iter().any(|&u| is_digit(u)) && !wide.iter().any(|u| (0xD800..0xE000).contains(u))
}

/// Where each character goes and the whole width, from each one's own width: every digit takes
/// the room `cell` (a narrower one in its middle).
fn places(units: &[(u16, i32)], cell: i32) -> (Vec<i32>, u32) {
    let mut x = 0;
    let places = units
        .iter()
        .map(|&(unit, own)| {
            let room = if is_digit(unit) { cell } else { own };
            let at = x + (room - own) / 2;
            x += room;
            at
        })
        .collect();
    (places, x.max(0) as u32)
}

/// A text drawn: its coverage, one byte a pixel, and the room it takes in pixels (the picture is a
/// little larger, for what reaches past it).
struct Drawing {
    w: u32,
    h: u32,
    mask: Vec<u8>,
    advance: f32,
}

thread_local! {
    static GDI: RefCell<Option<Gdi>> = const { RefCell::new(None) };
}

/// A memory device context with a 32-bit picture to draw text into, and the fonts made so far.
struct Gdi {
    dc: windows_sys::Win32::Graphics::Gdi::HDC,
    bits: *mut u8,
    bitmap: windows_sys::Win32::Graphics::Gdi::HBITMAP,
    bw: u32,
    bh: u32,
    fonts: Vec<((Face, u32, i32), windows_sys::Win32::Graphics::Gdi::HFONT)>,
    /// The face of the texts now, and which of the narrow ones Windows has (each asked once).
    face: Face,
    found: std::collections::HashMap<Face, bool>,
    /// Texts drawn before (labels repeat every picture; numbers often do).
    cache: std::collections::HashMap<(Face, u32, i32, String), Rc<Drawing>>,
}

impl Drop for Gdi {
    /// The painting thread ends with its panel: what it made is given back.
    fn drop(&mut self) {
        use windows_sys::Win32::Graphics::Gdi::{DeleteDC, DeleteObject};
        // SAFETY: our DC, deleted first so that nothing of ours is selected into a live one,
        // then the bitmap and the fonts we made; none is used after.
        unsafe {
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
            for &(_, font) in &self.fonts {
                DeleteObject(font);
            }
        }
    }
}

impl Gdi {
    fn new() -> Gdi {
        use windows_sys::Win32::Graphics::Gdi::*;
        let (bw, bh) = (4096u32, 512u32);
        // SAFETY: a memory DC and a DIB section of our own, selected into it for the run.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = bw as i32;
            bi.bmiHeader.biHeight = -(bh as i32);
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = BI_RGB;
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT as i32);
            // (White on black: the picture is then the letters' coverage.)
            SetTextColor(dc, 0x00FF_FFFF);
            Gdi {
                dc,
                bits: bits.cast(),
                bitmap: bmp,
                bw,
                bh,
                fonts: Vec::new(),
                face: Face::Plain,
                found: std::collections::HashMap::new(),
                cache: std::collections::HashMap::new(),
            }
        }
    }

    /// The face for the texts from here on: `face` if Windows gives it (it gives another for a
    /// name it has not got, which is asked back), else Verdana.
    fn choose(&mut self, face: Face) {
        use windows_sys::Win32::Graphics::Gdi::GetTextFaceW;
        if face != Face::Plain && !self.found.contains_key(&face) {
            self.face = face;
            self.font(20.0, 400);
            let mut name = [0u16; 64];
            // SAFETY: our DC, with the font just selected; the buffer and its length.
            let n = unsafe { GetTextFaceW(self.dc, name.len() as i32, name.as_mut_ptr()) };
            let got = String::from_utf16_lossy(&name[..(n.max(0) as usize).min(name.len())]);
            self.found.insert(face, got.trim_end_matches('\0') == face.name());
        }
        let here = self.found.get(&face) == Some(&true);
        self.face = if here { face } else { Face::Plain };
    }

    fn font(&mut self, size: f32, weight: i32) {
        use windows_sys::Win32::Graphics::Gdi::*;
        let key = (self.face, size.round() as u32, weight);
        let font = match self.fonts.iter().find(|f| f.0 == key) {
            Some(f) => f.1,
            None => {
                let face: Vec<u16> = self.face.name().encode_utf16().chain([0]).collect();
                // SAFETY: a plain font creation; kept for the run.
                let f = unsafe {
                    CreateFontW(
                        -(key.1 as i32),
                        0,
                        0,
                        0,
                        weight,
                        0,
                        0,
                        0,
                        u32::from(DEFAULT_CHARSET),
                        u32::from(OUT_TT_PRECIS),
                        u32::from(CLIP_DEFAULT_PRECIS),
                        u32::from(ANTIALIASED_QUALITY),
                        u32::from(VARIABLE_PITCH | FF_SWISS),
                        face.as_ptr(),
                    )
                };
                self.fonts.push((key, f));
                f
            }
        };
        // SAFETY: our DC and a font of ours.
        unsafe { SelectObject(self.dc, font) };
    }

    /// The width of `wide` in the font selected.
    fn extent(&self, wide: &[u16]) -> windows_sys::Win32::Foundation::SIZE {
        use windows_sys::Win32::Graphics::Gdi::GetTextExtentPoint32W;
        let mut sz = windows_sys::Win32::Foundation::SIZE::default();
        // SAFETY: our DC; the characters and their number.
        unsafe { GetTextExtentPoint32W(self.dc, wide.as_ptr(), wide.len() as i32, &mut sz) };
        sz
    }

    /// How many times as large a text of `size` is drawn before it is brought down: GDI fits
    /// small letters to the pixels, which opened holes in words ("Tem p"); drawn large and
    /// averaged down they keep their shapes. Less for a text too tall for the picture.
    fn times(&self, size: f32) -> u32 {
        (self.bh / (size.round().max(1.0) as u32 * 2)).clamp(1, 4)
    }

    /// [`Gdi::draw`], kept: a text drawn before is not drawn again.
    fn cached(&mut self, size: f32, weight: i32, text: &str) -> Option<Rc<Drawing>> {
        let key = (self.face, (size * 4.0).round() as u32, weight, text.to_owned());
        if let Some(found) = self.cache.get(&key) {
            return Some(found.clone());
        }
        if self.cache.len() > 2000 {
            self.cache.clear();
        }
        let made = Rc::new(self.draw(size, weight, text)?);
        self.cache.insert(key, made.clone());
        Some(made)
    }

    fn draw(&mut self, size: f32, weight: i32, text: &str) -> Option<Drawing> {
        use windows_sys::Win32::Graphics::Gdi::*;
        if self.dc.is_null() || self.bits.is_null() || text.is_empty() {
            return None;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut times = self.times(size);
        // The text's own size in the large font; less large where the picture is too narrow.
        let (wide_px, high_px, places) = loop {
            self.font(size.round() * times as f32, weight);
            let sz = self.extent(&wide);
            let laid = tabular(&wide).then(|| {
                let own = |unit: u16| self.extent(&[unit]).cx.max(0);
                let cell = (u16::from(b'0')..=u16::from(b'9')).map(own).max().unwrap_or(0);
                places(&wide.iter().map(|&u| (u, own(u))).collect::<Vec<_>>(), cell)
            });
            let across = laid.as_ref().map_or(sz.cx.max(1) as u32, |l| l.1.max(1));
            if across + 4 * times <= self.bw || times == 1 {
                break (across, sz.cy.max(1) as u32, laid.map(|l| l.0));
            }
            times -= 1;
        };
        // The picture's size once brought down (a little room right and under for what
        // reaches past the text's own), and the large one that gives it.
        let (w, h) =
            ((wide_px.div_ceil(times) + 4).min(self.bw / times), (high_px.div_ceil(times) + 2).min(self.bh / times));
        let (lw, lh) = (w * times, h * times);
        let mut sum = vec![0u32; (w * h) as usize];
        // SAFETY: our DC, its DIB's memory (bw x bh x 4 bytes, `lw` and `lh` within it), the
        // string and its length.
        unsafe {
            for row in 0..lh {
                std::ptr::write_bytes(self.bits.add((row * self.bw * 4) as usize), 0, (lw * 4) as usize);
            }
            if let Some(places) = &places {
                for (unit, &at) in wide.iter().zip(places) {
                    TextOutW(self.dc, at, 0, unit, 1);
                }
            } else {
                TextOutW(self.dc, 0, 0, wide.as_ptr(), wide.len() as i32);
            }
            GdiFlush();
            for row in 0..lh {
                for col in 0..lw {
                    let p = self.bits.add(((row * self.bw + col) * 4) as usize);
                    let cover = (*p).max(*p.add(1)).max(*p.add(2));
                    sum[((row / times) * w + col / times) as usize] += u32::from(cover);
                }
            }
        }
        // (Thin strokes averaged down look faint: lifted a little.)
        let whole = (times * times * 255) as f32;
        let mask = sum.iter().map(|&v| ((v as f32 / whole).powf(0.8) * 255.0).round() as u8).collect();
        Some(Drawing { w, h, mask, advance: wide_px as f32 / times as f32 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_digit_takes_the_same_room() {
        let wide = |t: &str| t.encode_utf16().collect::<Vec<_>>();
        assert!(tabular(&wide("16.7 ms")));
        assert!(!tabular(&wide("ms")));
        // A one 4 wide and an eight 8 wide, in cells of 8; the point keeps its own 3.
        let units = |t: &str| {
            wide(t).into_iter().map(|u| (u, if u == u16::from(b'1') { 4 } else if u == u16::from(b'.') { 3 } else { 8 }))
                .collect::<Vec<_>>()
        };
        assert_eq!(places(&units("11.1"), 8), (vec![2, 10, 16, 21], 27));
        assert_eq!(places(&units("88.8"), 8).1, 27);
    }

    #[test]
    fn a_figure_is_as_wide_whatever_it_says() {
        for ink in [Ink::figure(14.0, palette::TEXT), Ink::figure(36.0, palette::TEXT), Ink::word(12.0, palette::TEXT)] {
            assert_eq!(width(1.5, ink, "111"), width(1.5, ink, "888"));
            assert!(width(1.5, ink, "111") > 0.0);
        }
    }

    #[test]
    fn a_long_text_is_cut_at_its_spaces() {
        let ink = Ink::word(12.0, palette::TEXT);
        let text = "one two three four five six seven eight";
        let room = width(1.0, ink, "one two three");
        let lines = wrapped(1.0, ink, text, room);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| width(1.0, ink, l) <= room), "{lines:?}");
        assert_eq!(lines.join(" "), text);
    }

    #[test]
    fn a_cards_corners_are_clear_and_its_middle_is_not() {
        let mut c = Canvas::new(60.0, 40.0, 1.0);
        c.card(9.0, palette::CARD, 1.0);
        assert_eq!(c.px[3], 0);
        let middle = ((20 * c.w + 30) * 4) as usize;
        assert_eq!(c.px[middle..middle + 4], [palette::CARD[0], palette::CARD[1], palette::CARD[2], 255]);
    }
}
