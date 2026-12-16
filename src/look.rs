//! The three looks. Each supplies its typefaces and ornaments; the screens ask for parts
//! by purpose ("a frame round the cover", "a progress bar") and never check which look is on.

use crate::gfx::*;
use std::f32::consts::{PI, TAU};
use tiny_skia::{Path, PathBuilder};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Marble,
    Quiet,
    Nouveau,
}

pub const INK: u8 = 0;
pub const SOFT: u8 = 0x44;
pub const FAINT: u8 = 0x88;
pub const RULE: u8 = 0xbb;
pub const WASH: u8 = 0xee;
pub const PAPER: u8 = 255;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Play,
    Pause,
    Next,
    Prev,
    Back,
    Forward,
    Exit,
    Fwd30,
    Back30,
    Check,
    Moon,
    Speed,
    Chapters,
    Headphones,
    Search,
    Gear,
    Close,
    Trash,
}

impl Look {
    pub const ALL: [Look; 3] = [Look::Marble, Look::Quiet, Look::Nouveau];

    pub fn name(self) -> &'static str {
        match self {
            Look::Marble => "Classical marble",
            Look::Quiet => "Quiet minimal",
            Look::Nouveau => "Art nouveau",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Look::Marble => "marble",
            Look::Quiet => "quiet",
            Look::Nouveau => "nouveau",
        }
    }

    pub fn from_key(k: &str) -> Look {
        Look::ALL.into_iter().find(|l| l.key() == k).unwrap_or(Look::Marble)
    }

    // ---- type ----

    /// Page and section names. Marble sets these in capitals.
    pub fn heading(self, size: f32) -> Type {
        match self {
            Look::Marble => ty(Font::Cinzel, size * 0.86).track(size * 0.07),
            Look::Quiet => ty(Font::Jost, size * 0.92),
            Look::Nouveau => ty(Font::Federo, size),
        }
    }

    /// Titles of things: songs, books, albums.
    pub fn title(self, size: f32) -> Type {
        match self {
            Look::Marble => ty(Font::Garamond, size * 1.08),
            Look::Quiet => ty(Font::Jost, size * 0.95),
            Look::Nouveau => ty(Font::Garamond, size * 1.08),
        }
    }

    pub fn body(self, size: f32) -> Type {
        match self {
            Look::Quiet => ty(Font::Jost, size * 0.92),
            _ => ty(Font::Garamond, size * 1.05),
        }
    }

    /// People: artists, authors, narrators.
    pub fn credit(self, size: f32) -> Type {
        match self {
            Look::Quiet => ty(Font::Jost, size * 0.92),
            _ => ty(Font::Italic, size * 1.08),
        }
    }

    // ---- page furniture ----

    /// The top of a page. Returns the y below it.
    pub fn header(self, c: &mut Canvas, f: &Fonts, title: &str) -> f32 {
        let mid = c.w / 2.0;
        match self {
            Look::Marble => {
                c.text(f, self.heading(30.0), mid, 53.0, Align::Center, INK, &title.to_uppercase());
                wave_band(c, 34.0, 70.0, c.w - 68.0, 13.0);
                98.0
            }
            Look::Quiet => {
                c.text(f, ty(Font::Jost, 32.0).bold(), 34.0, 60.0, Align::Left, INK, title);
                88.0
            }
            Look::Nouveau => {
                c.text(f, self.heading(37.0), mid, 54.0, Align::Center, INK, title);
                let half = c.width(f, self.heading(37.0), title) / 2.0 + 22.0;
                whiplash(c, mid - half, 42.0, -(mid - half - 112.0), 1.0);
                whiplash(c, mid + half, 42.0, mid - half - 72.0, 1.0);
                92.0
            }
        }
    }

    /// The name of a section within a page, with its baseline at `y`.
    pub fn section(self, c: &mut Canvas, f: &Fonts, x: f32, y: f32, w: f32, s: &str) {
        match self {
            Look::Marble => {
                let t = ty(Font::Cinzel, 14.5).track(2.0).bold();
                c.text(f, t, x, y, Align::Left, INK, &s.to_uppercase());
                let tw = c.width(f, t, &s.to_uppercase());
                c.hline(x + tw + 14.0, y - 5.0, w - tw - 14.0, 1.0, FAINT);
            }
            Look::Quiet => c.text(f, ty(Font::Jost, 16.5).bold(), x, y, Align::Left, SOFT, s),
            Look::Nouveau => {
                let t = ty(Font::Federo, 22.0);
                bud(c, x + 6.0, y - 7.0, 7.0, 0.0);
                c.text(f, t, x + 22.0, y, Align::Left, INK, s);
            }
        }
    }

    /// The line between two rows of a list.
    pub fn divider(self, c: &mut Canvas, x: f32, y: f32, w: f32) {
        match self {
            Look::Marble => c.hline(x, y, w, 1.0, RULE),
            Look::Quiet => {}
            Look::Nouveau => {
                c.hline(x, y, w, 1.0, RULE);
                c.circle(x + w, y, 2.2, FAINT);
            }
        }
    }

    /// A cover with the look's frame. The box is the picture itself; frames sit outside it.
    pub fn cover(self, c: &mut Canvas, img: &Image, x: f32, y: f32, w: f32, h: f32, grand: bool) {
        c.image(img, x, y, w, h);
        match (self, grand) {
            (Look::Marble, true) => {
                outline(c, x, y, w, h, 1.5, INK);
                outline(c, x - 7.0, y - 7.0, w + 14.0, h + 14.0, 1.0, INK);
                outline(c, x - 11.0, y - 11.0, w + 22.0, h + 22.0, 2.5, INK);
            }
            (Look::Marble, false) => {
                outline(c, x, y, w, h, 1.0, INK);
                outline(c, x - 4.0, y - 4.0, w + 8.0, h + 8.0, 1.0, FAINT);
            }
            (Look::Quiet, _) => outline(c, x, y, w, h, 1.0, RULE),
            (Look::Nouveau, false) => c.round_line(x - 2.0, y - 2.0, w + 4.0, h + 4.0, 8.0, 3.0, INK),
            (Look::Nouveau, true) => lily_frame(c, x, y, w, h),
        }
    }

    /// Ornament under a grand cover on the Now Playing page, centred on `y`.
    pub fn flourish(self, c: &mut Canvas, y: f32) {
        let mid = c.w / 2.0;
        match self {
            Look::Marble => {
                laurel(c, mid, y, 1.0);
                laurel(c, mid, y, -1.0);
                shell(c, mid, y + 2.0, 17.0);
            }
            Look::Quiet | Look::Nouveau => {}
        }
    }

    pub fn progress(self, c: &mut Canvas, x: f32, y: f32, w: f32, v: f32) {
        let v = v.clamp(0.0, 1.0);
        match self {
            Look::Marble => {
                c.hline(x, y - 3.0, w, 1.0, INK);
                c.hline(x, y + 3.0, w, 1.0, INK);
                c.rect(x, y - 3.0, w * v, 7.0, INK);
                c.circle(x + w * v, y + 0.5, 9.0, INK);
                c.circle(x + w * v, y + 0.5, 5.5, PAPER);
                c.circle(x + w * v, y + 0.5, 2.0, INK);
            }
            Look::Quiet => {
                c.round(x, y - 1.5, w, 4.0, 2.0, RULE);
                c.round(x, y - 1.5, (w * v).max(4.0), 4.0, 2.0, INK);
                c.circle(x + w * v, y + 0.5, 7.0, INK);
            }
            Look::Nouveau => {
                // A vine: the played part is leafed, the rest is bare stem.
                c.hline(x, y, w, 1.0, FAINT);
                c.hline(x, y - 1.0, w * v, 3.0, INK);
                let mut at = 12.0;
                let mut side = 1.0;
                while at < w * v - 14.0 {
                    leaf(c, x + at, y, 13.0, -0.6 * side, INK);
                    at += 19.0;
                    side = -side;
                }
                bud(c, x + w * v, y + 0.5, 11.0, PI / 2.0);
            }
        }
    }

    /// A bar that shows how full something is. `mark` is the line that must not be crossed.
    pub fn gauge(self, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, parts: &[(f32, u8)], mark: f32) {
        let r = match self {
            Look::Marble => 0.0,
            Look::Quiet => 6.0,
            Look::Nouveau => h / 2.0,
        };
        c.round(x, y, w, h, r, PAPER);
        // Painted from the far end back, each over the last, so only the first has a round start.
        let mut end: f32 = parts.iter().map(|p| p.0).sum();
        for &(v, g) in parts.iter().rev() {
            let wide = w * end.clamp(0.0, 1.0);
            c.round(x, y, wide, h, r, g);
            if wide > r * 2.0 && wide < w - r {
                c.rect(x + wide - r - 1.0, y, r + 1.0, h, g);
            }
            end -= v;
        }
        c.round_line(x, y, w, h, r, 1.6, INK);
        let mx = x + w * mark;
        let mut yy = y - 7.0;
        while yy < y + h + 7.0 {
            c.rect(mx - 1.0, yy, 2.0, 4.0, INK);
            yy += 7.0;
        }
    }

    /// The large play button and its neighbours.
    pub fn transport(self, c: &mut Canvas, x: f32, y: f32, r: f32, icon: Icon) {
        match self {
            Look::Marble => {
                c.ring(x, y, r, 1.4, INK);
                c.circle(x, y, r - 5.0, INK);
            }
            Look::Quiet => c.circle(x, y, r - 2.0, INK),
            Look::Nouveau => {
                for i in 0..10 {
                    let a = i as f32 / 10.0 * TAU;
                    petal(c, x, y, r - 10.0, r + 5.0, a, 0.30, INK);
                }
                c.circle(x, y, r - 6.0, INK);
                c.ring(x, y, r - 10.0, 1.2, PAPER);
            }
        }
        draw_icon(c, icon, x, y, r * 0.42, PAPER);
    }

    /// A button with words. `strong` is the one to press; `off` can't be pressed.
    pub fn button(self, c: &mut Canvas, f: &Fonts, r: [f32; 4], label: &str, strong: bool, off: bool) {
        let [x, y, w, h] = r;
        let radius = match self {
            Look::Marble => 0.0,
            Look::Quiet => 10.0,
            Look::Nouveau => h / 2.0,
        };
        let ink = if off { FAINT } else { INK };
        if strong && !off {
            c.round(x, y, w, h, radius, INK);
        } else {
            c.round(x, y, w, h, radius, PAPER);
            c.round_line(x, y, w, h, radius, 1.5, ink);
        }
        if self == Look::Marble && !off {
            let g = if strong { PAPER } else { FAINT };
            outline(c, x + 4.0, y + 4.0, w - 8.0, h - 8.0, 1.0, g);
        }
        let t = match self {
            Look::Marble => ty(Font::Cinzel, 16.0).track(1.4).bold(),
            Look::Quiet => ty(Font::Jost, 19.0),
            Look::Nouveau => ty(Font::Federo, 22.0),
        };
        let s = if self == Look::Marble { label.to_uppercase() } else { label.to_string() };
        let s = c.fit(f, t, &s, w - 24.0);
        let g = if strong && !off { PAPER } else { ink };
        c.text(f, t, x + w / 2.0, y + h / 2.0 + t.size * 0.35, Align::Center, g, &s);
    }

    /// The tabs along the bottom.
    pub fn tabs(self, c: &mut Canvas, f: &Fonts, names: &[&str], on: usize) -> Vec<[f32; 4]> {
        let h = 64.0;
        let y = c.h - h;
        let w = c.w / names.len() as f32;
        c.rect(0.0, y, c.w, h, PAPER);
        match self {
            Look::Marble => {
                c.hline(0.0, y, c.w, 2.0, INK);
                c.hline(0.0, y + 5.0, c.w, 1.0, INK);
            }
            Look::Quiet => c.hline(0.0, y, c.w, 1.0, RULE),
            Look::Nouveau => {
                let (cw, n) = (c.w, names.len());
                let p = c.path(|p| {
                    p.move_to(0.0, y + 8.0);
                    for i in 0..n {
                        let x = i as f32 * w;
                        p.cubic_to(x + w * 0.3, y + 8.0, x + w * 0.3, y, x + w * 0.5, y);
                        p.cubic_to(x + w * 0.7, y, x + w * 0.7, y + 8.0, x + w, y + 8.0);
                    }
                    p.line_to(cw, y + 8.0);
                });
                if let Some(p) = p {
                    c.stroke(&p, 2.0, INK)
                }
            }
        }
        let t = match self {
            Look::Marble => ty(Font::Cinzel, 14.5).track(1.2),
            Look::Quiet => ty(Font::Jost, 18.0),
            Look::Nouveau => ty(Font::Federo, 21.0),
        };
        names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let mid = w * (i as f32 + 0.5);
                let s = if self == Look::Marble { name.to_uppercase() } else { name.to_string() };
                let (t, g) = if i == on { (t.bold(), INK) } else { (t, SOFT) };
                c.text(f, t, mid, y + 40.0, Align::Center, g, &s);
                if i == on {
                    match self {
                        Look::Marble => shell(c, mid, y + 57.0, 7.0),
                        Look::Quiet => c.round(mid - 14.0, y + 49.0, 28.0, 4.0, 2.0, INK),
                        Look::Nouveau => {
                            leaf(c, mid, y + 53.0, 16.0, 0.0, INK);
                            leaf(c, mid, y + 53.0, 16.0, PI, INK);
                        }
                    }
                }
                [w * i as f32, y, w, h]
            })
            .collect()
    }
}

// ---- ornaments ----

pub fn outline(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, t: f32, g: u8) {
    c.hline(x, y, w, t, g);
    c.hline(x, y + h - t, w, t, g);
    c.rect(x, y, t, h, g);
    c.rect(x + w - t, y, t, h, g);
}

/// Aphrodite's scallop. `y` is the hinge at the bottom.
pub fn shell(c: &mut Canvas, x: f32, y: f32, r: f32) {
    let n = 7;
    let (a0, a1) = (PI * 1.06, PI * 1.94);
    let at = |a: f32, k: f32| (x + a.cos() * r * k, y + a.sin() * r * k);
    let p = c.path(|p| {
        p.move_to(x - r * 0.28, y + r * 0.16);
        let (sx, sy) = at(a0, 0.92);
        p.line_to(sx, sy);
        for i in 0..n {
            let b = a0 + (a1 - a0) * (i + 1) as f32 / n as f32;
            let m = a0 + (a1 - a0) * (i as f32 + 0.5) / n as f32;
            let (cx, cy) = at(m, 1.24);
            let (ex, ey) = at(b, if i + 1 == n { 0.92 } else { 0.99 });
            p.quad_to(cx, cy, ex, ey);
        }
        p.line_to(x + r * 0.28, y + r * 0.16);
        p.close();
    });
    if let Some(p) = p {
        c.fill(&p, INK)
    }
    if r < 10.0 {
        return;
    }
    for i in 1..n {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        let ((x0, y0), (x1, y1)) = (at(a, 0.2), at(a, 0.95));
        if let Some(p) = line(x0, y0, x1, y1) {
            c.stroke(&p, (r * 0.05).max(1.0), PAPER)
        }
    }
}

fn line(x0: f32, y0: f32, x1: f32, y1: f32) -> Option<Path> {
    let mut p = PathBuilder::new();
    p.move_to(x0, y0);
    p.line_to(x1, y1);
    p.finish()
}

/// The running-wave border from Greek pottery.
pub fn wave_band(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32) {
    let n = (w / (h * 1.9)).round().max(1.0);
    let step = w / n;
    c.hline(x, y + h, w, 1.6, INK);
    for i in 0..n as i32 {
        let x0 = x + i as f32 * step;
        // A crest that rises from the left and curls over on itself.
        let p = c.path(|p| {
            p.move_to(x0, y + h);
            p.cubic_to(x0 + step * 0.30, y + h * 0.95, x0 + step * 0.25, y, x0 + step * 0.66, y);
            p.cubic_to(x0 + step * 0.98, y, x0 + step * 1.0, y + h * 0.62, x0 + step * 0.74, y + h * 0.62);
            p.cubic_to(x0 + step * 0.60, y + h * 0.62, x0 + step * 0.58, y + h * 0.36, x0 + step * 0.72, y + h * 0.34);
            p.cubic_to(x0 + step * 0.52, y + h * 0.20, x0 + step * 0.36, y + h * 0.80, x0 + step, y + h);
            p.close();
        });
        if let Some(p) = p {
            c.fill(&p, INK)
        }
    }
}

/// A pointed leaf starting at (x, y), `a` radians from pointing right.
pub fn leaf(c: &mut Canvas, x: f32, y: f32, len: f32, a: f32, g: u8) {
    let (s, k) = a.sin_cos();
    let at = |u: f32, v: f32| (x + (u * k - v * s) * len, y + (u * s + v * k) * len);
    let p = c.path(|p| {
        p.move_to(x, y);
        let ((a1, b1), (a2, b2), (ex, ey)) = (at(0.25, -0.30), at(0.70, -0.24), at(1.0, 0.0));
        p.cubic_to(a1, b1, a2, b2, ex, ey);
        let ((a1, b1), (a2, b2)) = (at(0.70, 0.20), at(0.25, 0.22));
        p.cubic_to(a1, b1, a2, b2, x, y);
        p.close();
    });
    if let Some(p) = p {
        c.fill(&p, g)
    }
}

/// Half a laurel spray, growing outwards from the middle. `d` is 1 for right, -1 for left.
fn laurel(c: &mut Canvas, x: f32, y: f32, d: f32) {
    let (from, len) = (30.0, 118.0);
    let sag = |t: f32| y - 4.0 - (t * PI).sin() * 5.0 + t * 6.0;
    let p = c.path(|p| {
        p.move_to(x + d * from, sag(0.0));
        for i in 1..=20 {
            let t = i as f32 / 20.0;
            p.line_to(x + d * (from + len * t), sag(t));
        }
    });
    if let Some(p) = p {
        c.stroke(&p, 1.3, INK)
    }
    for i in 0..8 {
        let t = (i as f32 + 0.5) / 8.0;
        let l = 17.0 - 6.0 * t;
        for up in [-0.62f32, 0.62] {
            let a = if d > 0.0 { up } else { PI - up };
            leaf(c, x + d * (from + len * t), sag(t), l, a, INK);
        }
    }
    leaf(c, x + d * (from + len), sag(1.0), 12.0, if d > 0.0 { 0.0 } else { PI }, INK);
}

/// The long S-curve of art nouveau, ending in a bud. `w` may be negative.
fn whiplash(c: &mut Canvas, x: f32, y: f32, w: f32, k: f32) {
    for (dy, t) in [(0.0, 2.4), (7.0, 1.2)] {
        let p = c.path(|p| {
            p.move_to(x, y + dy * 0.2);
            p.cubic_to(x + w * 0.25, y - 22.0 * k, x + w * 0.45, y + (24.0 + dy) * k, x + w * 0.72, y + (6.0 + dy) * k);
            p.cubic_to(x + w * 0.88, y - 4.0 * k, x + w * 0.98, y + 2.0 * k, x + w * 0.94, y + (12.0 + dy * 0.3) * k);
        });
        if let Some(p) = p {
            c.stroke(&p, t, INK)
        }
    }
    let d = w.signum();
    leaf(c, x + w * 0.45, y + 5.0 * k, 20.0, if d > 0.0 { -0.7 } else { PI + 0.7 }, INK);
    bud(c, x, y, 8.0, if d > 0.0 { -PI / 2.0 } else { PI / 2.0 });
}

/// A closed flower, pointing up at `a` = 0.
pub fn bud(c: &mut Canvas, x: f32, y: f32, r: f32, a: f32) {
    for t in [-0.55f32, 0.55] {
        leaf(c, x, y, r * 1.15, a - PI / 2.0 + t, INK);
        leaf(c, x, y, r * 0.8, a + PI / 2.0 + t, INK);
    }
    leaf(c, x, y, r * 1.5, a - PI / 2.0, INK);
}

fn petal(c: &mut Canvas, x: f32, y: f32, r0: f32, r1: f32, a: f32, half: f32, g: u8) {
    let at = |r: f32, a: f32| (x + a.cos() * r, y + a.sin() * r);
    let p = c.path(|p| {
        let (sx, sy) = at(r0, a - half);
        p.move_to(sx, sy);
        let ((c1, c2), (ex, ey)) = (at(r1 * 1.05, a - half * 0.7), at(r1, a));
        p.quad_to(c1, c2, ex, ey);
        let ((c1, c2), (ex, ey)) = (at(r1 * 1.05, a + half * 0.7), at(r0, a + half));
        p.quad_to(c1, c2, ex, ey);
        p.close();
    });
    if let Some(p) = p {
        c.fill(&p, g)
    }
}

/// An open lily seen from the side, pointing along `a`.
fn lily(c: &mut Canvas, x: f32, y: f32, r: f32, a: f32) {
    for (t, l) in [(-0.95f32, 0.82), (0.95, 0.82), (-0.48, 1.0), (0.48, 1.0), (0.0, 1.12)] {
        leaf(c, x, y, r * l + 2.0, a + t, INK);
        leaf(c, x + (a + t).cos() * 3.0, y + (a + t).sin() * 3.0, r * l - 5.0, a + t, PAPER);
    }
    for t in [-0.2f32, 0.0, 0.2] {
        if let Some(p) = line(x, y, x + (a + t).cos() * r * 0.62, y + (a + t).sin() * r * 0.62) {
            c.stroke(&p, 1.0, INK)
        }
        c.circle(x + (a + t).cos() * r * 0.64, y + (a + t).sin() * r * 0.64, 1.6, INK);
    }
    c.circle(x, y, 3.5, INK);
}

/// The grand art nouveau frame: rounded, double lined, with lilies climbing two corners.
fn lily_frame(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32) {
    // Round the picture's corners by painting paper over them.
    let r = 34.0;
    for (cx, cy, sx, sy) in [(x, y, 1.0, 1.0), (x + w, y, -1.0, 1.0), (x, y + h, 1.0, -1.0), (x + w, y + h, -1.0, -1.0)]
    {
        let k = 1.0 - 0.5523;
        let p = c.path(|p| {
            p.move_to(cx - sx, cy - sy);
            p.line_to(cx + sx * r, cy - sy);
            p.line_to(cx + sx * r, cy);
            p.cubic_to(cx + sx * r * k, cy, cx, cy + sy * r * k, cx, cy + sy * r);
            p.line_to(cx - sx, cy + sy * r);
            p.close();
        });
        if let Some(p) = p {
            c.fill(&p, PAPER)
        }
    }
    c.round_line(x, y, w, h, r, 3.2, INK);
    c.round_line(x - 8.0, y - 8.0, w + 16.0, h + 16.0, r + 8.0, 1.3, INK);
    for (cx, cy, d, u) in [(x, y + h, 1.0f32, -1.0f32), (x + w, y, -1.0, 1.0)] {
        // Stems that leave the corner and run along both sides.
        for (tx, ty, bend) in [(150.0, 0.0, 26.0), (0.0, 165.0, 26.0)] {
            let (ex, ey) = (
                cx + d * tx - d * if tx == 0.0 { 4.0 } else { 0.0 },
                cy + u * ty - u * if ty == 0.0 { 4.0 } else { 0.0 },
            );
            let (mx, my) = if ty == 0.0 { (cx + d * 70.0, cy - u * bend) } else { (cx - d * bend, cy + u * 75.0) };
            let (hx, hy) = (cx - d * 12.0, cy - u * 12.0);
            for t in [4.6f32, 0.0] {
                let p = c.path(|p| {
                    p.move_to(hx, hy);
                    p.quad_to(mx, my, ex, ey);
                });
                if let Some(p) = p {
                    if t > 0.0 {
                        c.stroke(&p, t + 4.0, PAPER);
                        c.stroke(&p, t - 1.8, INK);
                    }
                }
            }
            let along = if ty == 0.0 {
                if d > 0.0 {
                    0.0
                } else {
                    PI
                }
            } else if u > 0.0 {
                PI / 2.0
            } else {
                -PI / 2.0
            };
            for (q, side) in [(0.42f32, 0.55f32), (0.62, -0.55), (0.82, 0.5)] {
                let a = (1.0 - q) * (1.0 - q);
                let b = 2.0 * q * (1.0 - q);
                let (lx, ly) = (hx * a + mx * b + ex * q * q, hy * a + my * b + ey * q * q);
                leaf(c, lx, ly, 25.0, along + side, PAPER);
                leaf(c, lx, ly, 22.0, along + side, INK);
            }
            leaf(c, ex, ey, 18.0, along, INK);
        }
        let a = (u * 1.0f32).atan2(d * 1.0);
        c.circle(cx + d * 6.0, cy + u * 6.0, 25.0, PAPER);
        lily(c, cx - d * 10.0, cy - u * 10.0, 46.0, a);
    }
}

// ---- icons ----

pub fn draw_icon(c: &mut Canvas, icon: Icon, x: f32, y: f32, r: f32, g: u8) {
    let w = (r * 0.17).max(1.6);
    let mut poly = |pts: &[(f32, f32)], close: bool, fill: bool| {
        let p = c.path(|p| {
            for (i, &(a, b)) in pts.iter().enumerate() {
                if i == 0 {
                    p.move_to(x + a * r, y + b * r)
                } else {
                    p.line_to(x + a * r, y + b * r)
                }
            }
            if close {
                p.close()
            }
        });
        if let Some(p) = p {
            if fill {
                c.fill(&p, g)
            } else {
                c.stroke(&p, w, g)
            }
        }
    };
    match icon {
        Icon::Play => poly(&[(-0.62, -1.0), (1.05, 0.0), (-0.62, 1.0)], true, true),
        Icon::Pause => {
            poly(&[(-0.75, -0.95), (-0.2, -0.95), (-0.2, 0.95), (-0.75, 0.95)], true, true);
            poly(&[(0.2, -0.95), (0.75, -0.95), (0.75, 0.95), (0.2, 0.95)], true, true);
        }
        Icon::Next => {
            poly(&[(-0.9, -0.8), (0.55, 0.0), (-0.9, 0.8)], true, true);
            poly(&[(0.6, -0.8), (0.9, -0.8), (0.9, 0.8), (0.6, 0.8)], true, true);
        }
        Icon::Prev => {
            poly(&[(0.9, -0.8), (-0.55, 0.0), (0.9, 0.8)], true, true);
            poly(&[(-0.6, -0.8), (-0.9, -0.8), (-0.9, 0.8), (-0.6, 0.8)], true, true);
        }
        Icon::Back => poly(&[(0.45, -0.9), (-0.5, 0.0), (0.45, 0.9)], false, false),
        Icon::Forward => poly(&[(-0.45, -0.9), (0.5, 0.0), (-0.45, 0.9)], false, false),
        // A door, and the way out of it.
        Icon::Exit => {
            poly(&[(0.1, -0.95), (-0.85, -0.95), (-0.85, 0.95), (0.1, 0.95)], false, false);
            poly(&[(-0.3, 0.0), (1.0, 0.0)], false, false);
            poly(&[(0.5, -0.5), (1.0, 0.0), (0.5, 0.5)], false, false);
        }
        Icon::Check => poly(&[(-0.8, 0.05), (-0.2, 0.65), (0.85, -0.6)], false, false),
        Icon::Close => {
            poly(&[(-0.7, -0.7), (0.7, 0.7)], false, false);
            poly(&[(0.7, -0.7), (-0.7, 0.7)], false, false);
        }
        Icon::Trash => {
            poly(&[(-0.8, -0.6), (0.8, -0.6)], false, false);
            poly(&[(-0.3, -0.6), (-0.3, -0.95), (0.3, -0.95), (0.3, -0.6)], false, false);
            poly(&[(-0.6, -0.6), (-0.5, 0.95), (0.5, 0.95), (0.6, -0.6)], false, false);
        }
        Icon::Chapters => {
            for v in [-0.65, 0.0, 0.65] {
                poly(&[(-0.35, v), (0.95, v)], false, false);
                poly(&[(-0.85, v), (-0.82, v)], false, false);
            }
        }
        Icon::Moon => {
            let p = c.path(|p| {
                p.move_to(x + 0.25 * r, y - 0.95 * r);
                p.cubic_to(x - 1.3 * r, y - 0.8 * r, x - 1.2 * r, y + 1.0 * r, x + 0.1 * r, y + 0.95 * r);
                p.cubic_to(x + 0.5 * r, y + 0.92 * r, x + 0.8 * r, y + 0.65 * r, x + 0.92 * r, y + 0.38 * r);
                p.cubic_to(x - 0.2 * r, y + 0.65 * r, x - 0.45 * r, y - 0.45 * r, x + 0.25 * r, y - 0.95 * r);
                p.close();
            });
            if let Some(p) = p {
                c.stroke(&p, w, g)
            }
        }
        Icon::Search => {
            c.ring(x - 0.15 * r, y - 0.15 * r, r * 0.62, w, g);
            if let Some(p) = line(x + 0.32 * r, y + 0.32 * r, x + 0.9 * r, y + 0.9 * r) {
                c.stroke(&p, w, g)
            }
        }
        Icon::Speed => {
            if let Some(p) = arc(x, y + 0.2 * r, r * 0.95, PI * 0.92, PI * 2.08) {
                c.stroke(&p, w, g)
            }
            if let Some(p) = line(x, y + 0.3 * r, x + 0.45 * r, y - 0.3 * r) {
                c.stroke(&p, w, g)
            }
            c.circle(x, y + 0.3 * r, w, g);
        }
        Icon::Headphones => {
            if let Some(p) = arc(x, y + 0.1 * r, r * 0.85, PI, TAU) {
                c.stroke(&p, w, g)
            }
            c.round(x - 1.0 * r, y + 0.1 * r, 0.42 * r, 0.8 * r, 0.15 * r, g);
            c.round(x + 0.58 * r, y + 0.1 * r, 0.42 * r, 0.8 * r, 0.15 * r, g);
        }
        Icon::Gear => {
            c.ring(x, y, r * 0.62, w * 1.2, g);
            for i in 0..8 {
                let a = i as f32 / 8.0 * TAU;
                if let Some(p) =
                    line(x + a.cos() * r * 0.68, y + a.sin() * r * 0.68, x + a.cos() * r * 0.95, y + a.sin() * r * 0.95)
                {
                    c.stroke(&p, w * 1.5, g)
                }
            }
        }
        Icon::Fwd30 | Icon::Back30 => {
            let d = if icon == Icon::Fwd30 { 1.0 } else { -1.0 };
            let p = c.path(|p| {
                for i in 0..=28 {
                    let a = -PI / 2.0 + d * (0.35 + i as f32 / 28.0 * (TAU - 0.75));
                    let (px, py) = (x + a.cos() * r, y + a.sin() * r);
                    if i == 0 {
                        p.move_to(px, py)
                    } else {
                        p.line_to(px, py)
                    }
                }
            });
            if let Some(p) = p {
                c.stroke(&p, w, g)
            }
            let p = c.path(|p| {
                p.move_to(x + d * 0.42 * r, y - 0.93 * r);
                p.line_to(x - d * 0.12 * r, y - 1.32 * r);
                p.line_to(x - d * 0.12 * r, y - 0.58 * r);
                p.close();
            });
            if let Some(p) = p {
                c.fill(&p, g)
            }
        }
    }
}

fn arc(x: f32, y: f32, r: f32, a0: f32, a1: f32) -> Option<Path> {
    let mut p = PathBuilder::new();
    for i in 0..=24 {
        let a = a0 + (a1 - a0) * i as f32 / 24.0;
        let (px, py) = (x + a.cos() * r, y + a.sin() * r);
        if i == 0 {
            p.move_to(px, py)
        } else {
            p.line_to(px, py)
        }
    }
    p.finish()
}
