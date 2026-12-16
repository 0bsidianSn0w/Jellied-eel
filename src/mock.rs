//! `jellied-eel mockups DIR`: draws the pages with made-up books and albums.

use crate::gfx::*;
use crate::look::*;
use crate::screens::*;
use std::f32::consts::TAU;
use std::path::Path;

fn hash(x: i32, y: i32) -> f32 {
    let mut n = (x.wrapping_mul(374761393)).wrapping_add(y.wrapping_mul(668265263)) as u32;
    n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    ((n ^ (n >> 16)) & 0xffff) as f32 / 65535.0
}

fn noise(x: f32, y: f32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = (x - xi, y - yi);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let h = |a: i32, b: i32| hash(xi as i32 + a, yi as i32 + b);
    let (t, b) = (h(0, 0) + (h(1, 0) - h(0, 0)) * sx, h(0, 1) + (h(1, 1) - h(0, 1)) * sx);
    t + (b - t) * sy
}

fn clouds(x: f32, y: f32) -> f32 {
    noise(x, y) * 0.55 + noise(x * 2.1, y * 2.1) * 0.28 + noise(x * 4.3, y * 4.3) * 0.17
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Cover art, worked out from scratch so nothing is borrowed.
fn cover(kind: usize) -> Image {
    let n = 512usize;
    let mut px = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let (x, y) = (i as f32 / n as f32, j as f32 / n as f32);
            let v = match kind {
                // Moonrise over the sea.
                0 => {
                    let d = ((x - 0.5).powi(2) + (y - 0.36).powi(2)).sqrt();
                    let sky = 0.16 + 0.34 * y + 0.22 * clouds(x * 3.0, y * 8.0) * smooth(0.1, 0.6, y);
                    let glow = 0.5 * (-d * 4.2).exp();
                    let moon = smooth(0.168, 0.160, d) * (0.96 - 0.22 * clouds(x * 7.0 + 3.0, y * 7.0));
                    if y < 0.62 {
                        (sky + glow).max(moon)
                    } else {
                        let z = (y - 0.62) / 0.38;
                        let wave = noise(x * 14.0 / (0.25 + z), 60.0 * z.powf(0.6));
                        let path = (-((x - 0.5) / (0.07 + 0.20 * z)).powi(2)).exp();
                        0.08 + 0.16 * wave + path * smooth(0.42, 0.62, wave) * 0.95
                    }
                }
                // Hills in mist.
                1 => {
                    let mut v = 0.93 - 0.12 * y;
                    for k in 0..6 {
                        let k = k as f32;
                        let ridge = 0.30 + k * 0.115 + 0.17 * (clouds(x * (2.0 + k * 0.7) + k * 9.0, k * 3.0) - 0.5);
                        if y > ridge {
                            v = 0.80 - k * 0.135 + (y - ridge) * 0.9;
                        }
                    }
                    v
                }
                // Columns in raking light.
                2 => {
                    let u = (x * 4.0).fract();
                    let shaft = u > 0.18 && u < 0.82 && y > 0.17 && y < 0.88;
                    if y <= 0.17 {
                        0.86 - 0.25 * smooth(0.10, 0.17, y) - if (y * 60.0).fract() < 0.2 { 0.18 } else { 0.0 }
                    } else if y >= 0.88 {
                        0.72 - 0.3 * (y - 0.88) / 0.12
                    } else if shaft {
                        let t = (u - 0.18) / 0.64;
                        let flute = (t * 7.0 * std::f32::consts::PI).sin().abs();
                        (0.95 - 0.72 * t) * (0.72 + 0.28 * flute) + 0.04
                    } else {
                        0.10 + 0.10 * y
                    }
                }
                // Ripples from three stones.
                3 => {
                    let mut v = 0.0;
                    for (a, b) in [(0.3, 0.35), (0.74, 0.5), (0.42, 0.82)] {
                        let d = ((x - a).powi(2) + (y - b).powi(2)).sqrt();
                        v += (d * 82.0).cos() * (-d * 2.6).exp();
                    }
                    0.5 + 0.36 * v
                }
                // A bare tree against a pale sun.
                4 => {
                    let d = ((x - 0.56).powi(2) + (y - 0.42).powi(2)).sqrt();
                    let base = 0.60 + 0.16 * clouds(x * 4.0, y * 10.0) + 0.22 * smooth(0.30, 0.29, d);
                    if y > 0.80 + 0.03 * noise(x * 6.0, 1.0) {
                        0.12 + 0.1 * noise(x * 60.0, y * 60.0)
                    } else {
                        base
                    }
                }
                // Night, with stars turning about the pole.
                _ => {
                    let (dx, dy) = (x - 0.5, y - 0.72);
                    let (r, a) = ((dx * dx + dy * dy).sqrt(), dy.atan2(dx));
                    let ring = (r * 72.0).floor();
                    let from = hash(ring as i32, 5) * TAU;
                    let on = ((a - from).rem_euclid(TAU)) < 0.5 + hash(ring as i32, 9) * 1.3;
                    let line = smooth(0.5, 0.2, ((r * 72.0).fract() - 0.5).abs());
                    let hill = 0.80 - 0.10 * clouds(x * 3.0, 2.0);
                    if y > hill {
                        0.03
                    } else {
                        0.12 + 0.14 * y + if on { line * (0.35 + 0.5 * hash(ring as i32, 2)) } else { 0.0 }
                    }
                }
            };
            px.push((v.clamp(0.0, 1.0) * 255.0) as u8);
        }
    }
    let mut img = Image { w: n, h: n, px };
    if kind == 4 {
        branch(&mut img, 0.44, 0.84, -std::f32::consts::FRAC_PI_2 + 0.05, 0.17, 0.026, 8, 1);
    }
    img
}

fn branch(img: &mut Image, x: f32, y: f32, a: f32, len: f32, thick: f32, depth: i32, seed: i32) {
    if depth == 0 {
        return;
    }
    let n = img.w as f32;
    let steps = (len * n) as i32;
    let (mut x, mut y, mut a) = (x, y, a);
    for i in 0..steps {
        let t = thick * (1.0 - 0.3 * i as f32 / steps as f32) * n / 2.0;
        a += (hash(seed * 31 + i / 9, depth) - 0.5) * 0.035;
        x += a.cos() / n;
        y += a.sin() / n;
        let r = t.max(0.5).ceil() as i32;
        for dy in -r..=r {
            for dx in -r..=r {
                let (px, py) = ((x * n) as i32 + dx, (y * n) as i32 + dy);
                if (dx * dx + dy * dy) as f32 <= t * t + 0.4
                    && px >= 0
                    && py >= 0
                    && px < img.w as i32
                    && py < img.h as i32
                {
                    img.px[py as usize * img.w + px as usize] = 20;
                }
            }
        }
    }
    for (k, side) in [(1, -1.0f32), (2, 1.0)] {
        let turn = side * (0.28 + 0.38 * hash(seed * 7 + k, depth));
        let l = len * (0.68 + 0.2 * hash(seed * 13 + k, depth * 3));
        branch(img, x, y, a + turn, l, thick * 0.68, depth - 1, seed * 2 + k);
    }
}

fn card(title: &str, by: &str, note: &str, kind: usize, done: Option<f32>) -> Card {
    Card { title: title.into(), by: by.into(), note: note.into(), cover: Some(std::sync::Arc::new(cover(kind))), done }
}

pub fn run(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let fonts = Fonts::load();
    let sea = card("The Salt Road Home", "Imogen Farrow", "Chapter 12 · 4 hr 10 min left", 0, Some(0.62));
    let recent = [
        card("Low Cloud", "Harbour Lights", "", 1, None),
        card("Ruins in Daylight", "Tomas Vael", "", 2, None),
        card("Still Water", "Anna Koval", "", 3, None),
    ];
    let kept = [
        (card("The Salt Road Home", "Imogen Farrow", "", 0, None), 412_000_000u64),
        (card("Low Cloud", "Harbour Lights", "", 1, None), 96_000_000),
        (card("The Winter Orchard", "P. D. Marlowe", "", 4, None), 268_000_000),
        (card("Polaris", "The Night Ferry", "", 5, None), 118_000_000),
    ];
    let now = Playing {
        alone: false,
        title: "The Salt Road Home".into(),
        by: "Imogen Farrow".into(),
        part: "Chapter 12: The Lighthouse Keeper".into(),
        cover: Some(std::sync::Arc::new(cover(0))),
        at: 1124.0,
        len: 2310.0,
        paused: false,
        book: true,
        speed: 1.25,
        sleep: None,
        output: "Headphones".into(),
    };
    // Roughly a 4 GB basic Kindle.
    let space = Space { total: 3_100_000_000, free: 1_240_000_000, ours: 894_000_000, reserve: 300_000_000, queued: 0 };
    let parts: Vec<(String, String)> = [
        ("1. A Letter from the Coast", "38:12"),
        ("2. The Salt Road", "41:50"),
        ("3. What the Tide Left", "35:27"),
        ("4. Lanterns", "44:03"),
        ("5. The Ferryman’s Daughter", "39:41"),
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();

    // 744 is what the Kindle's own bar leaves.
    let high = std::env::var("JELLIED_EEL_HEIGHT").ok().and_then(|h| h.parse().ok()).unwrap_or(800);
    for look in Look::ALL {
        for page in ["home", "playing", "alone", "detail", "storage", "books", "typing", "asking", "welcome"] {
            let mut c = Canvas::new(600, high, 167.0);
            let mut ui = Ui { c: &mut c, f: &fonts, look };
            match page {
                "home" => ui.home(std::slice::from_ref(&sea), &recent, Some(&now)),
                "playing" => ui.playing(&now),
                "alone" => ui.playing(&Playing { alone: true, ..now.clone() }),
                "detail" => ui.detail(
                    &card("The Winter Orchard", "P. D. Marlowe", "Read by Ewan Hale · 11 hr 20 min", 4, None),
                    "A family returns to the farm they sold, for one last harvest.",
                    268_000_000,
                    &space,
                    &parts,
                    "Stream",
                    None,
                    true,
                ),
                "books" => {
                    let rows: Vec<Row> = kept
                        .iter()
                        .cycle()
                        .take(17)
                        .enumerate()
                        .map(|(i, (c, _))| Row { title: c.title.clone(), sub: c.by.clone(), right: if i == 0 { "4 hr left".into() } else { "11 hr 20 min".into() }, cover: Some(c.cover.clone()), side: None, step: None, on: i == 2 })
                        .collect();
                    ui.list("Books", Some(2), &rows, 0, "", Some(""), Some(&now)).0
                }
                "typing" => ui.keyboard("Server address", "For example 192.168.1.20:8096 or music.example.com", "https://music.home:8096", Keys::Small, None, "Next"),
                "asking" => ui.ask("Certificate", "", &["This Kindle doesn’t know that server’s certificate. No authority this Kindle knows vouches for it.".into(), "Its fingerprint is 3A:9F:12:C4:55:E0:71:BB:08:2D:96:4E:F3:1C:A7:60".into()], &["Trust this certificate", "Go back"], true),
                "welcome" => ui.welcome("music and audiobooks"),
                _ => ui.storage(&Space { queued: 118_000_000, ..space }, &kept, Some(("Polaris", 0.44)), 0, None).0,
            };
            let file = dir.join(format!("{}-{page}.png", look.key()));
            c.map.save_png(&file).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// The picture in the Kindle's library, shaped like the cover of a book.
pub fn icon(file: &Path) -> Result<(), String> {
    let fonts = Fonts::load();
    let (w, h) = (600.0, 860.0);
    let mut c = Canvas::new(600, 860, 167.0);
    c.clear(PAPER);
    for (d, t) in [(16.0, 5.0), (27.0, 1.5)] {
        outline(&mut c, d, d, w - d * 2.0, h - d * 2.0, t, INK);
    }
    c.text(&fonts, ty(Font::Cinzel, 74.0).track(4.0), w / 2.0, 170.0, Align::Center, INK, "JELLIED");
    c.text(&fonts, ty(Font::Cinzel, 74.0).track(4.0), w / 2.0, 255.0, Align::Center, INK, "EEL");
    wave_band(&mut c, 60.0, 300.0, w - 120.0, 24.0);
    shell(&mut c, w / 2.0, 575.0, 130.0);
    wave_band(&mut c, 60.0, 710.0, w - 120.0, 24.0);
    c.text(&fonts, ty(Font::Italic, 40.0), w / 2.0, 795.0, Align::Center, SOFT, "music and books");
    let g = image::GrayImage::from_raw(600, 860, c.grey()).ok_or("icon")?;
    image::imageops::resize(&g, 330, 473, image::imageops::FilterType::Triangle).save(file).map_err(|e| e.to_string())
}
