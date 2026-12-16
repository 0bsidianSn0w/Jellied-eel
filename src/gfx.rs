//! Drawing. Everything is laid out in logical units, where the 600x800 basic Kindle is 1:1
//! and denser screens scale up, so one layout fits every model.

use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder, Tag};
use rustybuzz::{Direction, Face, UnicodeBuffer};
use tiny_skia::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Font {
    Cinzel,
    Garamond,
    Italic,
    Jost,
    Federo,
}

pub struct Fonts {
    faces: Vec<(Font, u16, Face<'static>)>,
}

const CINZEL: &[u8] = include_bytes!("../assets/fonts/Cinzel.ttf");
const GARAMOND: &[u8] = include_bytes!("../assets/fonts/EBGaramond.ttf");
const ITALIC: &[u8] = include_bytes!("../assets/fonts/EBGaramond-Italic.ttf");
const JOST: &[u8] = include_bytes!("../assets/fonts/Jost.ttf");
const FEDERO: &[u8] = include_bytes!("../assets/fonts/Federo.ttf");

impl Fonts {
    pub fn load() -> Self {
        let mut faces = Vec::new();
        // E-ink thins strokes, so "regular" text is set a little heavier than on paper.
        for (font, data, weights) in [
            (Font::Cinzel, CINZEL, &[500u16, 700][..]),
            (Font::Garamond, GARAMOND, &[500, 700]),
            (Font::Italic, ITALIC, &[500, 700]),
            (Font::Jost, JOST, &[400, 600]),
            (Font::Federo, FEDERO, &[400]),
        ] {
            for &w in weights {
                let mut face = Face::from_slice(data, 0).expect("bundled font");
                face.set_variation(Tag::from_bytes(b"wght"), w as f32);
                faces.push((font, w, face));
            }
        }
        Fonts { faces }
    }

    fn get(&self, font: Font, bold: bool) -> &Face<'static> {
        let mut found = self.faces.iter().filter(|f| f.0 == font);
        let first = found.next().expect("font loaded");
        if bold {
            &found.next().unwrap_or(first).2
        } else {
            &first.2
        }
    }
}

#[derive(Clone, Copy)]
pub struct Type {
    pub font: Font,
    pub size: f32,
    pub bold: bool,
    pub track: f32,
}

pub const fn ty(font: Font, size: f32) -> Type {
    Type { font, size, bold: false, track: 0.0 }
}

impl Type {
    pub const fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
    /// Letter spacing, in logical units.
    pub const fn track(mut self, t: f32) -> Self {
        self.track = t;
        self
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

struct Outline<'a> {
    pb: &'a mut PathBuilder,
    x: f32,
    y: f32,
    k: f32,
}

impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb.move_to(self.x + x * self.k, self.y - y * self.k)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pb.line_to(self.x + x * self.k, self.y - y * self.k)
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.pb.quad_to(self.x + a * self.k, self.y - b * self.k, self.x + x * self.k, self.y - y * self.k)
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.pb.cubic_to(
            self.x + a * self.k,
            self.y - b * self.k,
            self.x + c * self.k,
            self.y - d * self.k,
            self.x + x * self.k,
            self.y - y * self.k,
        )
    }
    fn close(&mut self) {
        self.pb.close()
    }
}

/// A grey picture, such as a cover.
#[derive(Clone)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

pub struct Canvas {
    pub map: Pixmap,
    /// Physical pixels per logical unit.
    pub s: f32,
    /// Logical size.
    pub w: f32,
    pub h: f32,
}

fn paint(g: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(g, g, g, 255);
    p.anti_alias = true;
    p
}

impl Canvas {
    pub fn new(pw: u32, ph: u32, dpi: f32) -> Self {
        // Never let a page be narrower than 600 units, whatever the density.
        let s = (dpi / 167.0).min(pw.min(ph) as f32 / 600.0).max(0.5);
        Canvas { map: Pixmap::new(pw, ph).expect("screen size"), s, w: pw as f32 / s, h: ph as f32 / s }
    }

    fn t(&self) -> Transform {
        Transform::from_scale(self.s, self.s)
    }

    pub fn clear(&mut self, g: u8) {
        self.map.fill(Color::from_rgba8(g, g, g, 255));
    }

    /// A filled box, snapped to whole pixels so its edges stay sharp on e-ink.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, g: u8) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let (x0, y0) = ((x * self.s).round(), (y * self.s).round());
        let x1 = ((x + w) * self.s).round().max(x0 + 1.0);
        let y1 = ((y + h) * self.s).round().max(y0 + 1.0);
        if let Some(r) = Rect::from_ltrb(x0, y0, x1, y1) {
            let mut p = paint(g);
            p.anti_alias = false;
            self.map.fill_rect(r, &p, Transform::identity(), None);
        }
    }

    /// A crisp horizontal rule, snapped to the pixel grid.
    pub fn hline(&mut self, x: f32, y: f32, w: f32, thick: f32, g: u8) {
        let px = (thick * self.s).round().max(1.0) / self.s;
        let y = (y * self.s).round() / self.s;
        self.rect(x, y, w, px, g);
    }

    pub fn fill(&mut self, p: &Path, g: u8) {
        let t = self.t();
        self.map.fill_path(p, &paint(g), FillRule::Winding, t, None);
    }

    pub fn stroke(&mut self, p: &Path, width: f32, g: u8) {
        let t = self.t();
        let s = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        self.map.stroke_path(p, &paint(g), &s, t, None);
    }

    pub fn round_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
        let r = r.min(w / 2.0).min(h / 2.0);
        let k = r * 0.5523;
        let mut p = PathBuilder::new();
        p.move_to(x + r, y);
        p.line_to(x + w - r, y);
        p.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
        p.line_to(x + w, y + h - r);
        p.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
        p.line_to(x + r, y + h);
        p.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
        p.line_to(x, y + r);
        p.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
        p.close();
        p.finish()
    }

    pub fn round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, g: u8) {
        if let Some(p) = Self::round_path(x, y, w, h, r) {
            self.fill(&p, g)
        }
    }

    pub fn round_line(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, g: u8) {
        if let Some(p) = Self::round_path(x, y, w, h, r) {
            self.stroke(&p, width, g)
        }
    }

    pub fn circle(&mut self, x: f32, y: f32, r: f32, g: u8) {
        if let Some(p) = PathBuilder::from_circle(x, y, r) {
            self.fill(&p, g)
        }
    }

    pub fn ring(&mut self, x: f32, y: f32, r: f32, width: f32, g: u8) {
        if let Some(p) = PathBuilder::from_circle(x, y, r) {
            self.stroke(&p, width, g)
        }
    }

    /// Draws through a closure that builds one path.
    pub fn path(&mut self, f: impl FnOnce(&mut PathBuilder)) -> Option<Path> {
        let mut p = PathBuilder::new();
        f(&mut p);
        p.finish()
    }

    pub fn width(&self, fonts: &Fonts, t: Type, s: &str) -> f32 {
        let face = fonts.get(t.font, t.bold);
        let k = t.size / face.units_per_em() as f32;
        let mut b = UnicodeBuffer::new();
        b.push_str(s);
        b.set_direction(Direction::LeftToRight);
        let g = rustybuzz::shape(face, &[], b);
        let n = g.len() as f32;
        g.glyph_positions().iter().map(|p| p.x_advance as f32 * k).sum::<f32>() + t.track * (n - 1.0).max(0.0)
    }

    /// Draws one line; `y` is the baseline.
    pub fn text(&mut self, fonts: &Fonts, t: Type, x: f32, y: f32, align: Align, g: u8, s: &str) {
        let face = fonts.get(t.font, t.bold);
        let k = t.size / face.units_per_em() as f32;
        let mut x = match align {
            Align::Left => x,
            Align::Center => x - self.width(fonts, t, s) / 2.0,
            Align::Right => x - self.width(fonts, t, s),
        };
        let mut b = UnicodeBuffer::new();
        b.push_str(s);
        b.set_direction(Direction::LeftToRight);
        let shaped = rustybuzz::shape(face, &[], b);
        let mut pb = PathBuilder::new();
        for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            let mut o = Outline { pb: &mut pb, x: x + pos.x_offset as f32 * k, y: y - pos.y_offset as f32 * k, k };
            face.outline_glyph(GlyphId(info.glyph_id as u16), &mut o);
            x += pos.x_advance as f32 * k + t.track;
        }
        if let Some(p) = pb.finish() {
            self.fill(&p, g)
        }
    }

    /// Cuts text to a width, ending in an ellipsis.
    pub fn fit(&self, fonts: &Fonts, t: Type, s: &str, max: f32) -> String {
        if self.width(fonts, t, s) <= max {
            return s.to_string();
        }
        let chars: Vec<char> = s.chars().collect();
        let (mut lo, mut hi) = (0, chars.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let cut: String = chars[..mid].iter().collect::<String>().trim_end().to_string() + "…";
            if self.width(fonts, t, &cut) <= max {
                lo = mid
            } else {
                hi = mid - 1
            }
        }
        chars[..lo].iter().collect::<String>().trim_end().to_string() + "…"
    }

    /// Breaks text into at most `lines` lines, cutting the last one if it must.
    pub fn wrap(&self, fonts: &Fonts, t: Type, s: &str, max: f32, lines: usize) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut cur = String::new();
        let words: Vec<&str> = s.split_whitespace().collect();
        for (i, w) in words.iter().enumerate() {
            let next = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
            if cur.is_empty() || self.width(fonts, t, &next) <= max {
                cur = next;
                continue;
            }
            if out.len() + 1 == lines {
                let rest = format!("{cur} {}", words[i..].join(" "));
                out.push(self.fit(fonts, t, &rest, max));
                return out;
            }
            out.push(std::mem::replace(&mut cur, w.to_string()));
        }
        if !cur.is_empty() {
            out.push(self.fit(fonts, t, &cur, max));
        }
        out
    }

    /// Draws a picture to fill a box, cropping to its shape, dithered to the
    /// sixteen greys the panel can show.
    pub fn image(&mut self, img: &Image, x: f32, y: f32, w: f32, h: f32) {
        if img.w == 0 || img.h == 0 {
            return;
        }
        let (x0, y0) = ((x * self.s).round() as i32, (y * self.s).round() as i32);
        let (pw, ph) = ((w * self.s).round() as usize, (h * self.s).round() as usize);
        let scaled = scale(img, pw, ph);
        let (mw, mh) = (self.map.width() as i32, self.map.height() as i32);
        let data = self.map.data_mut();
        for (i, v) in dither(scaled, pw).into_iter().enumerate() {
            let (px, py) = (x0 + (i % pw) as i32, y0 + (i / pw) as i32);
            if px >= 0 && py >= 0 && px < mw && py < mh {
                let o = ((py * mw + px) * 4) as usize;
                data[o..o + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
    }

    /// The finished frame in eight-bit grey.
    pub fn grey(&self) -> Vec<u8> {
        self.map.data().iter().step_by(4).copied().collect()
    }
}

/// Area-averaged scaling that crops to fill.
fn scale(img: &Image, w: usize, h: usize) -> Vec<f32> {
    let k = (img.w as f32 / w as f32).min(img.h as f32 / h as f32);
    let (ox, oy) = ((img.w as f32 - w as f32 * k) / 2.0, (img.h as f32 - h as f32 * k) / 2.0);
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = (ox + x as f32 * k, oy + y as f32 * k);
            let (x0, y0) = (sx as usize, sy as usize);
            let x1 = ((sx + k).ceil() as usize).clamp(x0 + 1, img.w.max(x0 + 1));
            let y1 = ((sy + k).ceil() as usize).clamp(y0 + 1, img.h.max(y0 + 1));
            let (mut sum, mut n) = (0u32, 0u32);
            for yy in y0..y1.min(img.h) {
                for xx in x0..x1.min(img.w) {
                    sum += img.px[yy * img.w + xx] as u32;
                    n += 1;
                }
            }
            out.push(if n == 0 { 255.0 } else { sum as f32 / n as f32 });
        }
    }
    out
}

/// Floyd-Steinberg down to sixteen greys.
fn dither(mut p: Vec<f32>, w: usize) -> Vec<u8> {
    let n = p.len();
    let mut out = vec![0u8; n];
    for i in 0..n {
        let v = ((p[i] / 17.0).round() * 17.0).clamp(0.0, 255.0);
        let e = p[i] - v;
        out[i] = v as u8;
        let x = i % w;
        if x + 1 < w {
            p[i + 1] += e * 7.0 / 16.0
        }
        if i + w < n {
            if x > 0 {
                p[i + w - 1] += e * 3.0 / 16.0
            }
            p[i + w] += e * 5.0 / 16.0;
            if x + 1 < w {
                p[i + w + 1] += e / 16.0
            }
        }
    }
    out
}
