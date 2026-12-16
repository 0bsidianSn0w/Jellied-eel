//! The pages. Each takes plain data and draws it, returning what can be tapped.

use crate::gfx::*;
use crate::look::*;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tap {
    Tab(usize),
    Back,
    PlayPause,
    Next,
    Prev,
    SkipBack,
    SkipOn,
    Seek(f32),
    Chapters,
    Speed,
    Sleep,
    Item(usize),
    Play,
    Download,
    Delete(usize),
    NowPlaying,
    Row(usize),
    Side(usize),
    /// The − or + of a line that has them.
    Step(i32),
    Page(i32),
    Search,
    Settings,
    Exit,
    Sound,
    Button(usize),
    Key(char),
    Shift,
    Symbols,
    Rub,
    Peek,
    Done,
    /// The notice itself, to put it away. Anything else that's tapped does that as well.
    Dismiss,
}

pub type Hits = Vec<([f32; 4], Tap)>;

pub const TABS: [&str; 4] = ["Home", "Music", "Books", "Storage"];
pub const M: f32 = 34.0;

/// A picture, if there is one yet.
pub type Art = Option<Arc<Image>>;

#[derive(Clone)]
pub struct Card {
    pub title: String,
    pub by: String,
    pub note: String,
    pub cover: Art,
    pub done: Option<f32>,
}

/// A line of a list.
#[derive(Clone, Default)]
pub struct Row {
    pub title: String,
    pub sub: String,
    pub right: String,
    /// Lists of music and books have pictures; menus don't.
    pub cover: Option<Art>,
    /// Something at the far right that can be tapped by itself.
    pub side: Option<Icon>,
    /// How far along a setting is, 0 to 1. `right` goes between a − and a +.
    pub step: Option<f32>,
    pub on: bool,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Keys {
    #[default]
    Small,
    Big,
    Signs,
}

#[derive(Clone)]
pub struct Playing {
    /// There is no page to go back to, so it offers to exit instead.
    pub alone: bool,
    pub title: String,
    pub by: String,
    pub part: String,
    pub cover: Art,
    pub at: f32,
    pub len: f32,
    pub paused: bool,
    pub book: bool,
    pub speed: f32,
    /// When it will stop, in a few words.
    pub sleep: Option<String>,
    pub output: String,
}

pub struct Space {
    pub total: u64,
    pub free: u64,
    pub ours: u64,
    /// Never to be used, so the Kindle keeps working.
    pub reserve: u64,
    /// Promised to downloads that are still going.
    pub queued: u64,
}

impl Space {
    pub fn usable(&self) -> u64 {
        self.free.saturating_sub(self.reserve).saturating_sub(self.queued)
    }
}

pub fn bytes(n: u64) -> String {
    let mb = n as f64 / 1e6;
    if n > 0 && mb < 1.0 {
        return "under 1 MB".into();
    }
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0)
    } else {
        format!("{:.0} MB", mb)
    }
}

pub fn clock(s: f32) -> String {
    let s = s.max(0.0) as u32;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub struct Ui<'a> {
    pub c: &'a mut Canvas,
    pub f: &'a Fonts,
    pub look: Look,
}

impl Ui<'_> {
    /// A cover, or the first letter of the title until there is one.
    fn art(&mut self, a: &Art, title: &str, r: [f32; 3], grand: bool) {
        let [x, y, side] = r;
        if let Some(i) = a {
            return self.look.cover(self.c, i, x, y, side, side, grand);
        }
        let blank = Image { w: 2, h: 2, px: vec![WASH; 4] };
        self.look.cover(self.c, &blank, x, y, side, side, grand);
        let first = title
            .trim_start_matches("The ")
            .chars()
            .find(|c| c.is_alphanumeric())
            .unwrap_or('♪')
            .to_uppercase()
            .to_string();
        let t = self.look.heading(side * 0.5);
        self.text(Type { track: 0.0, ..t }, x + side / 2.0, y + side * 0.66, Align::Center, SOFT, &first);
    }

    /// The top of one of the four main pages, with the ways out of it.
    fn top(&mut self, title: &str, hits: &mut Hits) -> f32 {
        let l = self.look;
        let w = self.c.w;
        let y = l.header(self.c, self.f, title);
        let (ex, gear) = if l == Look::Quiet { (w - 96.0, w - 148.0) } else { (M + 10.0, w - M - 12.0) };
        self.exit(ex, 41.0, hits);
        draw_icon(self.c, Icon::Gear, gear, 41.0, 13.0, INK);
        hits.push(([gear - 36.0, 0.0, if l == Look::Quiet { 60.0 } else { w - gear + 36.0 }, 72.0], Tap::Settings));
        y
    }

    pub fn exit(&mut self, x: f32, y: f32, hits: &mut Hits) {
        draw_icon(self.c, Icon::Exit, x, y, 11.0, INK);
        self.text(self.look.body(17.0), x + 18.0, y + 6.0, Align::Left, INK, "Exit");
        hits.push(([x - 30.0, 0.0, 100.0, 72.0], Tap::Exit));
    }

    /// The top of a page reached from another.
    fn sub(&mut self, title: &str, hits: &mut Hits) -> f32 {
        let l = self.look;
        let w = self.c.w;
        draw_icon(self.c, Icon::Back, M + 6.0, 40.0, 13.0, INK);
        hits.push(([0.0, 0.0, 100.0, 78.0], Tap::Back));
        let s = if l == Look::Marble { title.to_uppercase() } else { title.to_string() };
        self.fitted(l.heading(26.0), w / 2.0, 49.0, Align::Center, INK, &s, w - 190.0);
        if l != Look::Quiet {
            self.c.hline(M, 74.0, w - M * 2.0, 1.0, FAINT);
        }
        84.0
    }

    /// A round − or +, faint when it can go no further.
    fn step(&mut self, x: f32, y: f32, plus: bool, can: bool) {
        let g = if can { INK } else { FAINT };
        if self.look == Look::Marble {
            self.c.ring(x, y, 29.0, 1.4, g);
            self.c.ring(x, y, 25.0, 1.0, FAINT);
        } else {
            self.c.ring(x, y, 28.0, 1.6, g);
        }
        self.c.rect(x - 10.0, y - 1.5, 21.0, 3.0, g);
        if plus {
            self.c.rect(x - 1.0, y - 10.0, 3.0, 21.0, g);
        }
    }

    /// A list, for everything from albums to settings. Gives back how many lines fit.
    pub fn list(
        &mut self,
        title: &str,
        tab: Option<usize>,
        rows: &[Row],
        from: usize,
        empty: &str,
        search: Option<&str>,
        now: Option<&Playing>,
    ) -> (Hits, usize) {
        let l = self.look;
        let (w, h) = (self.c.w, self.c.h);
        let mut hits = Hits::new();
        self.c.clear(PAPER);
        let mut y = if tab.is_some() { self.top(title, &mut hits) } else { self.sub(title, &mut hits) };
        if let Some(s) = search {
            let r = [M, y + 2.0, w - M * 2.0, 40.0];
            let radius = match l {
                Look::Marble => 0.0,
                Look::Quiet => 10.0,
                Look::Nouveau => 20.0,
            };
            self.c.round_line(r[0], r[1], r[2], r[3], radius, 1.2, SOFT);
            draw_icon(self.c, Icon::Search, M + 22.0, r[1] + 20.0, 10.0, INK);
            let (t, g) = if s.is_empty() { ("Search", FAINT) } else { (s, INK) };
            self.fitted(l.body(19.0), M + 42.0, r[1] + 26.5, Align::Left, g, t, r[2] - 100.0);
            if !s.is_empty() {
                draw_icon(self.c, Icon::Close, w - M - 22.0, r[1] + 20.0, 9.0, INK);
            }
            hits.push(([r[0], r[1] - 4.0, r[2], r[3] + 8.0], Tap::Search));
            y += 48.0;
        }
        let mut end = h - 12.0;
        if tab.is_some() {
            end = h - 70.0;
        }
        if now.is_some() {
            end -= 70.0;
        }
        let tall = if rows.iter().any(|r| r.cover.is_some() || !r.sub.is_empty()) { 78.0 } else { 62.0 };
        let mut per = ((end - y) / tall) as usize;
        if rows.len() > per {
            per = ((end - 44.0 - y) / tall) as usize;
        }
        let per = per.max(1);
        if rows.is_empty() {
            for (i, line) in self.c.wrap(self.f, l.credit(21.0), empty, w - 160.0, 5).iter().enumerate() {
                self.text(l.credit(21.0), w / 2.0, y + 130.0 + i as f32 * 28.0, Align::Center, SOFT, line);
            }
        }
        for (i, r) in rows.iter().enumerate().skip(from).take(per) {
            // The line itself goes under whatever is on it.
            let tall = if r.step.is_some() { 92.0 } else { tall };
            hits.push(([0.0, y, w, tall], Tap::Row(i)));
            let mut x = M + 4.0;
            if let Some(a) = &r.cover {
                self.art(a, &r.title, [x, y + 10.0, 58.0], false);
                x += 78.0;
            }
            let mut right = w - M - 4.0;
            if let Some(icon) = r.side {
                draw_icon(self.c, icon, right - 12.0, y + tall / 2.0, 12.0, INK);
                right -= 42.0;
                hits.push(([right, y, w - right, tall], Tap::Side(i)));
            } else if r.on {
                draw_icon(self.c, Icon::Check, right - 12.0, y + tall / 2.0, 12.0, INK);
                right -= 38.0;
            }
            if let Some(v) = r.step {
                let (cy, plus) = (y + tall / 2.0, w - M - 32.0);
                let minus = plus - 150.0;
                self.step(minus, cy, false, v > 0.0);
                self.step(plus, cy, true, v < 1.0);
                self.text(l.title(26.0), plus - 75.0, cy + 9.0, Align::Center, INK, &r.right);
                hits.push(([minus - 45.0, y, 120.0, tall], Tap::Step(-1)));
                hits.push(([plus - 75.0, y, w - plus + 75.0, tall], Tap::Step(1)));
                right = minus - 45.0;
            } else if !r.right.is_empty() {
                let t = l.body(18.0);
                let s = self.c.fit(self.f, t, &r.right, 210.0);
                self.text(t, right, y + tall / 2.0 + 6.0, Align::Right, SOFT, &s);
                right -= self.c.width(self.f, t, &s) + 14.0;
            }
            let t = if r.on { l.title(22.0).bold() } else { l.title(22.0) };
            if r.sub.is_empty() {
                self.fitted(t, x, y + tall / 2.0 + 7.0, Align::Left, INK, &r.title, right - x);
            } else {
                self.fitted(t, x, y + 35.0, Align::Left, INK, &r.title, right - x);
                self.fitted(l.credit(17.5), x, y + 59.0, Align::Left, SOFT, &r.sub, right - x);
            }
            y += tall;
            l.divider(self.c, M, y, w - M * 2.0);
        }
        if rows.len() > per {
            let y = end - 22.0;
            let say = format!("{} of {}", from / per + 1, rows.len().div_ceil(per));
            self.text(l.body(18.0), w / 2.0, y + 6.0, Align::Center, SOFT, &say);
            if from > 0 {
                draw_icon(self.c, Icon::Back, w / 2.0 - 96.0, y, 10.0, INK);
                hits.push(([M, y - 26.0, w / 2.0 - M - 40.0, 50.0], Tap::Page(-1)));
            }
            if from + per < rows.len() {
                draw_icon(self.c, Icon::Forward, w / 2.0 + 96.0, y, 10.0, INK);
                hits.push(([w / 2.0 + 40.0, y - 26.0, w / 2.0 - M - 40.0, 50.0], Tap::Page(1)));
            }
        }
        if let Some(p) = now {
            self.mini(p, &mut hits);
        }
        if let Some(t) = tab {
            self.tabs(t, &mut hits);
        }
        (hits, per)
    }

    /// Something to read, and what can be done about it.
    pub fn ask(&mut self, title: &str, big: &str, lines: &[String], buttons: &[&str], back: bool) -> Hits {
        let l = self.look;
        let (w, h) = (self.c.w, self.c.h);
        let mut hits = Hits::new();
        self.c.clear(PAPER);
        let mut y = if back { self.sub(title, &mut hits) + 40.0 } else { l.header(self.c, self.f, title) + 40.0 };
        if !big.is_empty() {
            let size = if big.chars().count() > 12 { 34.0 } else { 64.0 };
            for line in self.c.wrap(self.f, l.title(size), big, w - M * 2.0 - 20.0, 3) {
                y += size * 1.1;
                self.text(l.title(size), w / 2.0, y, Align::Center, INK, &line);
            }
            y += 40.0;
        }
        for p in lines {
            for line in
                p.lines().flat_map(|p| self.c.wrap(self.f, l.body(21.0), p, w - M * 2.0 - 40.0, 8)).collect::<Vec<_>>()
            {
                self.text(l.body(21.0), w / 2.0, y, Align::Center, SOFT, &line);
                y += 29.0;
            }
            y += 12.0;
        }
        let mut y = (h - 34.0 - buttons.len() as f32 * 72.0).max(y);
        for (i, b) in buttons.iter().enumerate() {
            let r = [M + 40.0, y, w - M * 2.0 - 80.0, 56.0];
            l.button(self.c, self.f, r, b, i == 0, false);
            hits.push((r, Tap::Button(i)));
            y += 72.0;
        }
        hits
    }

    /// Typing. `hide` shows dots, for passwords.
    pub fn keyboard(
        &mut self,
        title: &str,
        hint: &str,
        text: &str,
        keys: Keys,
        hide: Option<bool>,
        done: &str,
    ) -> Hits {
        let l = self.look;
        let (w, h) = (self.c.w, self.c.h);
        let mut hits = Hits::new();
        self.c.clear(PAPER);
        let y = self.sub(title, &mut hits) + 34.0;
        for (i, line) in self.c.wrap(self.f, l.credit(20.0), hint, w - M * 2.0, 4).iter().enumerate() {
            self.text(l.credit(20.0), M, y + i as f32 * 26.0, Align::Left, SOFT, line);
        }
        let key = 62.0;
        let top = h - key * 5.0 - 12.0;
        let y = top - 66.0;
        let mut room = w - M * 2.0;
        if let Some(hidden) = hide {
            let s = if hidden { "Show" } else { "Hide" };
            self.text(l.body(19.0), w - M, y + 20.0, Align::Right, INK, s);
            hits.push(([w - 110.0, y - 24.0, 110.0, 70.0], Tap::Peek));
            room -= 70.0;
        }
        let shown: String = if hide == Some(true) { "•".repeat(text.chars().count()) } else { text.into() };
        // The end is what is being typed, so that is the part kept in view.
        let t = l.title(27.0);
        let mut s = shown.as_str();
        while self.c.width(self.f, t, s) > room - 12.0 {
            let mut it = s.chars();
            it.next();
            s = it.as_str();
        }
        self.text(t, M, y + 20.0, Align::Left, INK, s);
        let end = M + self.c.width(self.f, t, s) + 3.0;
        self.c.rect(end, y - 6.0, 2.0, 32.0, INK);
        self.c.hline(M, y + 34.0, w - M * 2.0, 1.5, INK);

        let rows: [&str; 4] = match keys {
            Keys::Small => ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"],
            Keys::Big => ["1234567890", "QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM"],
            Keys::Signs => ["!@#$%^&*()", "-_=+[]{}\\|", ";:'\",<>?~", "`£€§°¿¡"],
        };
        let unit = (w - 16.0) / 10.0;
        let mut cap = |ui: &mut Self, x: f32, y: f32, wide: f32, s: &str, tap: Tap, strong: bool| {
            let r = [x + 3.0, y + 3.0, wide - 6.0, key - 6.0];
            let radius = match l {
                Look::Marble => 2.0,
                Look::Quiet => 8.0,
                Look::Nouveau => 16.0,
            };
            if strong {
                ui.c.round(r[0], r[1], r[2], r[3], radius, INK);
            } else {
                ui.c.round_line(r[0], r[1], r[2], r[3], radius, 1.0, FAINT);
            }
            let size = if s.chars().count() > 1 { 18.0 } else { 25.0 };
            ui.text(
                Type { track: 0.0, ..ty(Font::Jost, size) },
                x + wide / 2.0,
                y + key / 2.0 + size * 0.34,
                Align::Center,
                if strong { PAPER } else { INK },
                s,
            );
            hits.push(([x, y, wide, key], tap));
        };
        for (i, row) in rows.iter().enumerate() {
            let y = top + i as f32 * key;
            let n = row.chars().count() as f32;
            let mut x = (w - n * unit) / 2.0;
            if i == 3 {
                cap(
                    self,
                    8.0,
                    y,
                    x - 8.0,
                    if keys == Keys::Signs { "abc" } else { "Shift" },
                    if keys == Keys::Signs { Tap::Symbols } else { Tap::Shift },
                    keys == Keys::Big,
                );
            }
            for ch in row.chars() {
                cap(self, x, y, unit, &ch.to_string(), Tap::Key(ch), false);
                x += unit;
            }
            if i == 3 {
                cap(self, x, y, w - 8.0 - x, "Delete", Tap::Rub, false);
            }
        }
        let y = top + 4.0 * key;
        let mut x = 8.0;
        for (wide, s, tap) in [
            (1.5, if keys == Keys::Signs { "abc" } else { "#+=" }, Tap::Symbols),
            (1.0, "/", Tap::Key('/')),
            (1.0, ":", Tap::Key(':')),
            (3.0, "Space", Tap::Key(' ')),
            (1.0, ".", Tap::Key('.')),
            (2.5, done, Tap::Done),
        ] {
            cap(self, x, y, wide * unit, s, tap, tap == Tap::Done);
            x += wide * unit;
        }
        hits
    }

    /// A line or two over the page, until the next tap.
    pub fn notice(&mut self, s: &str, hits: &mut Hits) {
        let l = self.look;
        let (w, h) = (self.c.w, self.c.h);
        let lines = self.c.wrap(self.f, l.body(20.0), s, w - 130.0, 4);
        let tall = lines.len() as f32 * 27.0 + 30.0;
        let y = h - 84.0 - tall;
        let r = if l == Look::Marble { 0.0 } else { 12.0 };
        self.c.round(M - 6.0, y - 6.0, w - M * 2.0 + 12.0, tall + 12.0, r, PAPER);
        self.c.round(M, y, w - M * 2.0, tall, r, INK);
        for (i, line) in lines.iter().enumerate() {
            self.text(l.body(20.0), w / 2.0, y + 35.0 + i as f32 * 27.0, Align::Center, PAPER, line);
        }
        hits.push(([0.0, y - 6.0, w, tall + 12.0], Tap::Dismiss));
    }

    /// The first thing anyone sees.
    pub fn welcome(&mut self, media: &str) -> Hits {
        let l = self.look;
        let w = self.c.w;
        let mut hits = Hits::new();
        self.c.clear(PAPER);
        let y = self.top("Jellied Eel", &mut hits);
        // Moved up as far as it takes to keep both buttons clear of the tabs.
        let y = y - (y + 616.0 + 14.0 - (self.c.h - 64.0)).clamp(0.0, 70.0);
        let side = 190.0;
        if l == Look::Quiet {
            self.c.circle(w / 2.0, y + 60.0 + side / 2.0, side / 2.0, INK);
            draw_icon(self.c, Icon::Headphones, w / 2.0, y + 60.0 + side / 2.0, 52.0, PAPER);
        } else {
            draw_icon(self.c, Icon::Headphones, w / 2.0, y + 60.0 + side / 2.0, 62.0, INK);
            l.flourish(self.c, y + 70.0 + side);
        }
        self.text(l.title(34.0), w / 2.0, y + 350.0, Align::Center, INK, "Music and books, beautifully");
        let say =
            format!("Add your Jellyfin, Navidrome or Audiobookshelf server, or copy files into {media} over USB.");
        for (i, line) in self.c.wrap(self.f, l.credit(20.0), &say, w - 120.0, 4).iter().enumerate() {
            self.text(l.credit(20.0), w / 2.0, y + 388.0 + i as f32 * 27.0, Align::Center, SOFT, line);
        }
        for (i, b) in ["Add a server", "Choose a look"].iter().enumerate() {
            let r = [M + 60.0, y + 490.0 + i as f32 * 70.0, w - M * 2.0 - 120.0, 56.0];
            l.button(self.c, self.f, r, b, i == 0, false);
            hits.push((r, Tap::Button(i)));
        }
        self.tabs(0, &mut hits);
        hits
    }

    fn text(&mut self, t: Type, x: f32, y: f32, a: Align, g: u8, s: &str) {
        self.c.text(self.f, t, x, y, a, g, s)
    }

    fn fitted(&mut self, t: Type, x: f32, y: f32, a: Align, g: u8, s: &str, max: f32) {
        let s = self.c.fit(self.f, t, s, max);
        self.c.text(self.f, t, x, y, a, g, &s)
    }

    fn tabs(&mut self, on: usize, hits: &mut Hits) {
        for (i, r) in self.look.tabs(self.c, self.f, &TABS, on).into_iter().enumerate() {
            hits.push((r, Tap::Tab(i)));
        }
    }

    /// The strip above the tabs that says what is playing.
    fn mini(&mut self, p: &Playing, hits: &mut Hits) {
        let (w, y) = (self.c.w, self.c.h - 64.0 - 70.0);
        self.c.hline(M, y, w - M * 2.0, 1.0, FAINT);
        self.art(&p.cover, &p.title, [M + 4.0, y + 12.0, 48.0], false);
        let l = self.look;
        self.fitted(l.title(20.0), M + 70.0, y + 32.0, Align::Left, INK, &p.title, w - 220.0);
        self.fitted(l.credit(16.5), M + 70.0, y + 54.0, Align::Left, SOFT, &p.part, w - 220.0);
        draw_icon(self.c, if p.paused { Icon::Play } else { Icon::Pause }, w - M - 22.0, y + 35.0, 14.0, INK);
        hits.push(([0.0, y, w - 90.0, 70.0], Tap::NowPlaying));
        hits.push(([w - 90.0, y, 90.0, 70.0], Tap::PlayPause));
    }

    pub fn home(&mut self, resume: &[Card], recent: &[Card], now: Option<&Playing>) -> Hits {
        let l = self.look;
        let w = self.c.w;
        let mut hits = Hits::new();
        self.c.clear(PAPER);
        let y = self.top("Jellied Eel", &mut hits);

        // One large card for the thing most likely wanted.
        if let Some(b) = resume.first() {
            l.section(self.c, self.f, M, y + 16.0, w - M * 2.0, "Carry on listening");
            let top = y + 38.0;
            let side = 176.0;
            self.art(&b.cover, &b.title, [M + 4.0, top, side], false);
            let x = M + side + 30.0;
            let room = w - x - M;
            let mut ty = top + 24.0;
            for line in self.c.wrap(self.f, l.title(29.0), &b.title, room, 2) {
                self.text(l.title(29.0), x, ty, Align::Left, INK, &line);
                ty += 33.0;
            }
            self.fitted(l.credit(20.0), x, ty - 3.0, Align::Left, SOFT, &b.by, room);
            l.progress(self.c, x + 2.0, top + side - 47.0, room - 14.0, b.done.unwrap_or(0.0));
            self.fitted(l.body(17.0), x, top + side - 12.0, Align::Left, SOFT, &b.note, room);
            hits.push(([M, top, w - M * 2.0, side], Tap::Item(0)));
        }

        let y = if resume.is_empty() { y + 6.0 } else { y + 250.0 };
        l.section(self.c, self.f, M, y + 10.0, w - M * 2.0, "Recently added");
        let gap = 22.0;
        let side = (w - M * 2.0 - 8.0 - gap * 2.0) / 3.0;
        for (i, b) in recent.iter().take(if resume.is_empty() { 6 } else { 3 }).enumerate() {
            let x = M + 4.0 + (i % 3) as f32 * (side + gap);
            let top = y + 32.0 + (i / 3) as f32 * (side + 78.0);
            self.art(&b.cover, &b.title, [x, top, side], false);
            self.fitted(l.title(19.0), x, top + side + 28.0, Align::Left, INK, &b.title, side - 2.0);
            self.fitted(l.credit(16.5), x, top + side + 49.0, Align::Left, SOFT, &b.by, side - 2.0);
            hits.push(([x, top, side, side + 54.0], Tap::Item(100 + i)));
        }
        if let Some(p) = now {
            self.mini(p, &mut hits);
        }
        self.tabs(0, &mut hits);
        hits
    }

    /// Only the part of the player's page that moves, drawn over what was there. Doing this
    /// each second costs little; the whole page would cost a fifth of the processor.
    pub fn playing_clock(&mut self, at: f32, len: f32) -> (f32, f32) {
        let (l, w) = (self.look, self.c.w);
        let bar = self.c.h - 190.0;
        let bw = w - M * 2.0 - 16.0;
        self.c.rect(0.0, bar - 16.0, w, 52.0, PAPER);
        l.progress(self.c, M + 8.0, bar, bw, if len > 0.0 { at / len } else { 0.0 });
        self.text(l.body(16.5), M + 8.0, bar + 30.0, Align::Left, SOFT, &clock(at));
        self.text(l.body(16.5), w - M - 8.0, bar + 30.0, Align::Right, SOFT, &format!("−{}", clock(len - at)));
        (bar, bw)
    }

    pub fn playing(&mut self, p: &Playing) -> Hits {
        let l = self.look;
        let (w, h) = (self.c.w, self.c.h);
        let mid = w / 2.0;
        let mut hits = Hits::new();
        self.c.clear(PAPER);

        if p.alone {
            self.exit(M + 10.0, 38.0, &mut hits);
        } else {
            draw_icon(self.c, Icon::Back, M + 6.0, 38.0, 13.0, INK);
            hits.push(([0.0, 0.0, 100.0, 76.0], Tap::Back));
        }
        draw_icon(self.c, Icon::Headphones, w - M - 10.0, 38.0, 12.0, INK);
        self.fitted(l.body(16.5), w - M - 32.0, 44.0, Align::Right, SOFT, &p.output, 260.0);
        hits.push(([w - 260.0, 0.0, 260.0, 76.0], Tap::Sound));

        let top = 84.0;
        let gap = match l {
            Look::Marble => 88.0,
            Look::Quiet => 66.0,
            Look::Nouveau => 76.0,
        };
        // The words come first: with the Kindle's own bar showing there's less height, and the
        // cover gives way.
        let words = gap + 54.0 + 28.0;
        let side = (h * if l == Look::Marble { 0.43 } else { 0.45 }).min(w - 190.0).min(h - 190.0 - words - top);
        self.art(&p.cover, &p.title, [mid - side / 2.0, top, side], true);
        let mut y = top + side;
        if l == Look::Marble {
            l.flourish(self.c, y + 42.0);
        }
        y += gap;
        let size = if self.c.width(self.f, l.title(34.0), &p.title) > w - M * 2.0 { 27.0 } else { 34.0 };
        self.fitted(l.title(size), mid, y, Align::Center, INK, &p.title, w - M * 2.0);
        self.fitted(l.credit(21.0), mid, y + 29.0, Align::Center, SOFT, &p.by, w - M * 2.0);
        self.fitted(l.body(17.0), mid, y + 54.0, Align::Center, SOFT, &p.part, w - M * 2.0);

        let (bar, bw) = self.playing_clock(p.at, p.len);
        hits.push(([M + 8.0, bar - 24.0, bw, 48.0], Tap::Seek(0.0)));

        let y = h - 106.0;
        l.transport(self.c, mid, y, 42.0, if p.paused { Icon::Play } else { Icon::Pause });
        hits.push(([mid - 50.0, y - 50.0, 100.0, 100.0], Tap::PlayPause));
        for (d, icon, tap) in [(-1.0, Icon::Back30, Tap::SkipBack), (1.0, Icon::Fwd30, Tap::SkipOn)] {
            let x = mid + d * 102.0;
            draw_icon(self.c, icon, x, y, 20.0, INK);
            self.text(ty(Font::Jost, 15.0).bold(), x, y + 5.5, Align::Center, INK, "30");
            hits.push(([x - 45.0, y - 45.0, 90.0, 90.0], tap));
        }
        for (d, icon, tap) in [(-1.0, Icon::Prev, Tap::Prev), (1.0, Icon::Next, Tap::Next)] {
            let x = mid + d * 196.0;
            draw_icon(self.c, icon, x, y, 16.0, INK);
            hits.push(([x - 45.0, y - 45.0, 90.0, 90.0], tap));
        }

        let y = h - 28.0;
        let speed = format!("{}×", (p.speed * 100.0).round() / 100.0);
        let sleep = p.sleep.clone().unwrap_or("Sleep timer".into());
        let list = if p.book { "Chapters" } else { "Up next" };
        for (x, icon, s, tap) in [
            (w * 0.18, Icon::Chapters, list.to_string(), Tap::Chapters),
            (w * 0.5, Icon::Speed, speed, Tap::Speed),
            (w * 0.82, Icon::Moon, sleep, Tap::Sleep),
        ] {
            let tw = self.c.width(self.f, l.body(17.0), &s);
            draw_icon(self.c, icon, x - tw / 2.0 - 6.0, y - 6.0, 9.0, INK);
            self.text(l.body(17.0), x - tw / 2.0 + 12.0, y, Align::Left, INK, &s);
            hits.push(([x - w / 6.0, y - 34.0, w / 3.0, 62.0], tap));
        }
        hits
    }

    /// A book or album, with what downloading it would do to the Kindle's space.
    ///
    /// `play` names the first button. `state` replaces the second one's offer to download,
    /// when there's nothing to offer.
    pub fn detail(
        &mut self,
        b: &Card,
        about: &str,
        size: u64,
        space: &Space,
        parts: &[(String, String)],
        play: &str,
        state: Option<&str>,
        book: bool,
    ) -> Hits {
        let l = self.look;
        let w = self.c.w;
        let mut hits = Hits::new();
        self.c.clear(PAPER);
        draw_icon(self.c, Icon::Back, M + 6.0, 38.0, 13.0, INK);
        hits.push(([0.0, 0.0, 100.0, 76.0], Tap::Back));

        let (top, side) = (74.0, 196.0);
        self.art(&b.cover, &b.title, [M + 4.0, top, side], false);
        let x = M + side + 32.0;
        let room = w - x - M;
        let mut y = top + 24.0;
        for line in self.c.wrap(self.f, l.title(31.0), &b.title, room, 3) {
            self.text(l.title(31.0), x, y, Align::Left, INK, &line);
            y += 34.0;
        }
        self.fitted(l.credit(20.0), x, y - 2.0, Align::Left, SOFT, &b.by, room);
        self.fitted(l.body(17.0), x, y + 22.0, Align::Left, SOFT, &b.note, room);
        for (i, line) in self.c.wrap(self.f, l.body(17.0), about, room, 2).iter().enumerate() {
            self.text(l.body(17.0), x, top + side - 24.0 + i as f32 * 21.0, Align::Left, SOFT, line);
        }

        let y = top + side + 26.0;
        let fits = size <= space.usable();
        let half = (w - M * 2.0 - 16.0) / 2.0;
        let (r1, r2) = ([M, y, half, 54.0], [M + half + 16.0, y, half, 54.0]);
        l.button(self.c, self.f, r1, play, true, parts.is_empty());
        if !parts.is_empty() {
            hits.push((r1, Tap::Play));
        }
        let label = state.map_or_else(|| format!("Keep · {}", bytes(size)), String::from);
        l.button(self.c, self.f, r2, &label, false, !fits || state.is_some());
        if fits && state.is_none() {
            hits.push((r2, Tap::Download));
        }
        let t = space.total.max(1) as f32;
        let used = (space.total - space.free.min(space.total)) as f32 / t;
        let mut y = y + 82.0;
        if state.is_none() {
            l.gauge(
                self.c,
                M,
                y,
                w - M * 2.0,
                14.0,
                &[(used, SOFT), (size as f32 / t, if fits { RULE } else { INK })],
                1.0 - space.reserve as f32 / t,
            );
            let say = if fits {
                format!("{} would still be free for other downloads", bytes(space.usable() - size))
            } else {
                format!("Needs {} more space. Streaming still works.", bytes(size - space.usable()))
            };
            self.fitted(l.body(17.0), M, y + 38.0, Align::Left, if fits { SOFT } else { INK }, &say, w - M * 2.0);

            y += 76.0;
        } else {
            y += 16.0;
        }
        l.section(self.c, self.f, M, y, w - M * 2.0, if book { "Chapters" } else { "Songs" });
        let fit = ((self.c.h - 20.0 - y) / 51.0) as usize;
        let show = if parts.len() > fit { fit.saturating_sub(1) } else { parts.len() };
        if show < parts.len() {
            let at = self.c.h - 26.0;
            self.text(l.credit(19.0), w / 2.0, at, Align::Center, INK, &format!("See all {}", parts.len()));
            hits.push(([M, at - 34.0, w - M * 2.0, 60.0], Tap::Chapters));
        }
        for (i, (name, len)) in parts.iter().take(show).enumerate() {
            y += 51.0;
            self.fitted(l.title(20.0), M + 4.0, y - 5.0, Align::Left, INK, name, w - M * 2.0 - 110.0);
            self.text(l.body(17.0), w - M - 4.0, y - 5.0, Align::Right, SOFT, len);
            l.divider(self.c, M, y + 11.0, w - M * 2.0);
            hits.push(([M, y - 35.0, w - M * 2.0, 51.0], Tap::Item(i)));
        }
        hits
    }

    pub fn storage(
        &mut self,
        s: &Space,
        kept: &[(Card, u64)],
        going: Option<(&str, f32)>,
        from: usize,
        now: Option<&Playing>,
    ) -> (Hits, usize) {
        let l = self.look;
        let w = self.c.w;
        let mut hits = Hits::new();
        self.c.clear(PAPER);
        let y = self.top("Storage", &mut hits);

        let big = match l {
            Look::Marble => ty(Font::Garamond, 60.0),
            Look::Quiet => ty(Font::Jost, 54.0),
            Look::Nouveau => ty(Font::Federo, 56.0),
        };
        self.text(big, M, y + 48.0, Align::Left, INK, &bytes(s.usable()));
        self.text(l.body(19.0), M, y + 78.0, Align::Left, SOFT, "left for music and books");

        let t = s.total.max(1) as f32;
        let used = s.total - s.free.min(s.total);
        let y = y + 106.0;
        let parts =
            [(used.saturating_sub(s.ours) as f32 / t, FAINT), (s.ours as f32 / t, INK), (s.queued as f32 / t, RULE)];
        l.gauge(self.c, M, y, w - M * 2.0, 24.0, &parts, 1.0 - s.reserve as f32 / t);
        let mut x = M;
        for (g, name, n) in [
            (INK, "Jellied Eel", s.ours),
            (FAINT, "Everything else", used.saturating_sub(s.ours)),
            (PAPER, "Kept free", s.reserve),
        ] {
            self.c.circle(x + 6.0, y + 49.0, 6.0, g);
            self.c.ring(x + 6.0, y + 49.0, 6.0, 1.2, INK);
            let text = format!("{name} {}", bytes(n));
            self.text(l.body(16.0), x + 19.0, y + 54.5, Align::Left, INK, &text);
            x += self.c.width(self.f, l.body(16.0), &text) + 36.0;
        }

        let mut y = y + 92.0;
        if let Some((name, v)) = going {
            l.section(self.c, self.f, M, y, w - M * 2.0, "Downloading");
            self.fitted(l.title(20.0), M, y + 36.0, Align::Left, INK, name, w - M * 2.0 - 80.0);
            self.text(l.body(18.0), w - M, y + 36.0, Align::Right, SOFT, &format!("{:.0}%", v * 100.0));
            l.progress(self.c, M + 8.0, y + 60.0, w - M * 2.0 - 16.0, v);
            y += 106.0;
        }
        l.section(self.c, self.f, M, y, w - M * 2.0, "On this Kindle");
        y += 18.0;
        let end = self.c.h - 68.0 - if now.is_some() { 70.0 } else { 0.0 };
        let mut per = ((end - y) / 76.0) as usize;
        if kept.len() > per {
            per = ((end - 40.0 - y) / 76.0) as usize;
            let y = end - 20.0;
            self.text(
                l.body(18.0),
                w / 2.0,
                y + 6.0,
                Align::Center,
                SOFT,
                &format!("{} of {}", from / per.max(1) + 1, kept.len().div_ceil(per.max(1))),
            );
            for (go, icon, d) in [(from > 0, Icon::Back, -1.0), (from + per < kept.len(), Icon::Forward, 1.0)] {
                if go {
                    let x = w / 2.0 + d * 96.0;
                    draw_icon(self.c, icon, x, y, 10.0, INK);
                    hits.push(([x - 60.0, y - 24.0, 120.0, 46.0], Tap::Page(d as i32)));
                }
            }
        }
        let per = per.max(1);
        if kept.is_empty() {
            self.text(
                l.credit(20.0),
                M,
                y + 34.0,
                Align::Left,
                SOFT,
                "Nothing yet. Open a book or album and choose Keep.",
            );
        }
        for (i, (b, n)) in kept.iter().enumerate().skip(from).take(per) {
            self.art(&b.cover, &b.title, [M + 4.0, y + 11.0, 54.0], false);
            self.fitted(l.title(21.0), M + 78.0, y + 35.0, Align::Left, INK, &b.title, w - M * 2.0 - 220.0);
            self.fitted(l.credit(17.0), M + 78.0, y + 58.0, Align::Left, SOFT, &b.by, w - M * 2.0 - 220.0);
            self.text(l.body(18.0), w - M - 52.0, y + 44.0, Align::Right, SOFT, &bytes(*n));
            draw_icon(self.c, Icon::Trash, w - M - 16.0, y + 38.0, 12.0, INK);
            hits.push(([0.0, y, w - M - 50.0, 76.0], Tap::Row(i)));
            hits.push(([w - M - 50.0, y, 50.0 + M, 76.0], Tap::Delete(i)));
            y += 76.0;
            l.divider(self.c, M, y, w - M * 2.0);
        }
        if let Some(p) = now {
            self.mini(p, &mut hits);
        }
        self.tabs(3, &mut hits);
        (hits, per)
    }
}
