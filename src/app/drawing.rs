//! Works out what a page says, then has `screens` draw it.

use super::*;

/// What is on a page, with everything worked out.
enum Show {
    Welcome,
    Home(Vec<Card>, Vec<Card>),
    Storage(Vec<(Card, u64)>, Option<(String, f32)>),
    Playing,
    Nothing,
    List(String, Option<usize>, Vec<Row>, String, Option<String>),
    Detail(Card, String, u64, Vec<(String, String)>, &'static str, Option<String>, bool),
    Ask(String, String, Vec<String>, Vec<&'static str>, bool),
    Type(String, String, String, Option<bool>, &'static str),
}

fn kept_of<'a>(kept: &'a [(Kept, u64)], i: &Item) -> Option<&'a (Kept, u64)> {
    kept.iter().find(|k| k.0.item.server == i.server && k.0.item.id == i.id)
}

impl App {
    pub(super) fn look(&self) -> Look {
        Look::from_key(&self.conf.look)
    }

    /// Whether the Kindle's own bar should be along the top.
    pub fn bar(&self) -> bool {
        self.conf.bar
    }

    pub(super) fn card(&self, i: &Item, d: Option<&Arc<Detail>>) -> Card {
        Card { title: i.title.clone(), by: i.by.clone(), note: String::new(), cover: self.covers.get(i, d), done: None }
    }

    pub(super) fn now_playing(&self) -> Option<Playing> {
        let s = self.player.now();
        let (i, d) = s.now.clone()?;
        let (_, name, a, b) = s.part()?;
        Some(Playing {
            title: if i.kind == Kind::Book { i.title.clone() } else { name.clone() },
            by: i.by.clone(),
            part: if i.kind == Kind::Book { name } else { i.title.clone() },
            cover: self.covers.get(&i, Some(&d)),
            at: (s.at - a) as f32,
            len: (b - a) as f32,
            paused: s.paused,
            book: i.kind == Kind::Book,
            speed: s.speed,
            sleep: match s.sleep {
                Sleep::At(t) => Some(format!("{} min", minutes(t))),
                Sleep::Parts(1) if i.kind == Kind::Book => Some("End of chapter".into()),
                Sleep::Parts(1) => Some("End of song".into()),
                Sleep::Parts(n) => Some(format!("{n} songs")),
                Sleep::Off => None,
            },
            output: match self.kindle.out {
                Out::Bluetooth => self.phones.clone().unwrap_or("Not connected".into()),
                _ => format!("{:.0}%", self.conf.volume * 100.0),
            },
            alone: self.cover.is_some(),
        })
    }

    /// Whether the screen is off, so that drawing would be for nobody.
    pub fn dark(&self) -> bool {
        self.dark.load(Ordering::Relaxed)
    }

    /// Draws just the clock on the player's page.
    pub fn draw_clock(&mut self) {
        self.moved = false;
        let s = self.player.now();
        if let (Page::Playing, false, Some((_, _, a, b))) = (self.top(), self.opening(), s.part()) {
            let look = self.look();
            Ui { c: &mut self.c, f: &self.f, look }.playing_clock((s.at - a) as f32, (b - a) as f32);
        }
    }

    fn show_home(&self) -> Show {
        let resume: Vec<Card> = self
            .under_way()
            .iter()
            .take(1)
            .map(|(i, at)| {
                let left = if i.secs > 0.0 { format!("{} left", span(i.secs - at)) } else { String::new() };
                Card {
                    note: left,
                    done: Some(if i.secs > 0.0 { (at / i.secs) as f32 } else { 0.0 }),
                    ..self.card(i, None)
                }
            })
            .collect();
        let recent: Vec<Card> = self.recent().iter().map(|i| self.card(i, None)).collect();
        if resume.is_empty() && recent.is_empty() && self.conf.accounts.is_empty() {
            Show::Welcome
        } else {
            Show::Home(resume, recent)
        }
    }

    fn show_storage(&self, kept: &[(Kept, u64)]) -> Show {
        let list = kept
            .iter()
            .map(|(k, n)| {
                let mut c = self.card(&k.item, None);
                if let Some(t) = &k.trouble {
                    c.by = t.clone();
                } else if !k.done {
                    c.by = "Waiting to download".into();
                }
                (c, *n)
            })
            .collect();
        Show::Storage(list, self.hub.store.going())
    }

    fn show_shelf(&self, from: usize, kept: &[(Kept, u64)]) -> Show {
        let k = if self.tab == 1 { Kind::Album } else { Kind::Book };
        let shelf = self.shelf(k);
        // Covers are only asked for on the page being shown.
        let near = from..from + 10;
        let rows = shelf
            .iter()
            .enumerate()
            .map(|(n, i)| {
                let at = if near.contains(&n) { self.place(i, None) } else { 0.0 };
                let right = match (i.secs > 0.0, at > 0.0) {
                    (true, true) => format!("{} left", span(i.secs - at)),
                    (true, false) => span(i.secs),
                    _ => String::new(),
                };
                Row {
                    title: i.title.clone(),
                    sub: i.by.clone(),
                    right,
                    cover: Some(if near.contains(&n) { self.covers.get(i, None) } else { None }),
                    side: None,
                    step: None,
                    on: kept_of(kept, i).is_some_and(|k| k.0.done),
                }
            })
            .collect();
        let search = self.search.get(&k).cloned().unwrap_or_default();
        let empty = match (search.is_empty(), self.conf.accounts.is_empty(), k) {
            (false, _, _) => "Nothing matches that.".into(),
            (_, true, Kind::Album) => {
                "No music yet. Add a server in Settings, or copy folders into “music” over USB.".into()
            }
            (_, true, Kind::Book) => {
                "No books yet. Add a server in Settings, or copy them into “audiobooks” over USB.".into()
            }
            (_, _, Kind::Album) => "No music here yet.".into(),
            (_, _, Kind::Book) => "No audiobooks here yet.".to_string(),
        };
        Show::List(TABS[self.tab].into(), Some(self.tab), rows, empty, Some(search))
    }

    fn show_detail(&self, i: &Item, d: Option<&Arc<Detail>>, kept: &[(Kept, u64)]) -> Show {
        let mut c = self.card(i, d);
        let mut note = vec![];
        if !i.reader.is_empty() {
            note.push(format!("Read by {}", i.reader));
        }
        if i.secs > 0.0 {
            note.push(span(i.secs));
        }
        c.note = note.join(" · ");
        let k = kept_of(kept, i);
        let state = if i.server == HERE || k.is_some_and(|k| k.0.done) {
            Some("On this Kindle".to_string())
        } else if let Some((k, n)) = k.filter(|k| k.0.trouble.is_none()) {
            Some(format!("Keeping · {}%", n * 100 / k.detail.size().max(1)))
        } else if d.is_none() {
            Some("Opening…".into())
        } else if d.is_some_and(|d| d.tracks.iter().any(|t| t.size == 0)) {
            Some("Can't be kept".into())
        } else {
            None
        };
        let here = state.as_deref() == Some("On this Kindle");
        let at = self.place(i, d.map(|d| &**d));
        let play = if d.is_none() {
            "Opening…"
        } else if at > 0.0 {
            "Carry on"
        } else if here {
            "Play"
        } else {
            "Stream"
        };
        let (about, size, list) = match d {
            Some(d) => {
                let p = parts(d);
                let end = player::length(i, d);
                let list = p
                    .iter()
                    .enumerate()
                    .map(|(n, x)| (x.0.clone(), clock((p.get(n + 1).map_or(end, |y| y.1) - x.1) as f32)))
                    .collect();
                // A half-fetched download only needs the rest.
                (d.about.clone(), d.size() - k.map_or(0, |k| k.1).min(d.size()), list)
            }
            None => Default::default(),
        };
        Show::Detail(c, about, size, list, play, state, i.kind == Kind::Book)
    }

    fn show_ask(&self, a: &Ask) -> Show {
        let show = |title: &str, big: &str, lines: &[&str], buttons: &[&'static str]| {
            let lines = lines.iter().map(|l| l.to_string()).collect();
            Show::Ask(title.into(), big.into(), lines, buttons.to_vec(), !matches!(a, Ask::Wait(_)))
        };
        match a {
            Ask::Exit if self.busy() => {
                let from = if self.guest { "KOReader" } else { "your library" };
                let how =
                    format!("Jellied Eel can carry on in the background. Open it again from {from} to get back to it.");
                show("Exit", "Keep playing?", &[&how], &["Keep playing", "Stop and exit", "Stay here"])
            }
            Ask::Exit => show(
                "Exit",
                "Finish downloading?",
                &["Downloads can carry on in the background. If you stop now, they pick up where they left off \
                   next time."],
                &["Keep downloading", "Stop and exit", "Stay here"],
            ),
            Ask::Delete(i, n) => {
                let frees = format!("This frees {}. It stays on your server.", bytes(*n));
                show("Delete", &i.title, &[&frees], &["Delete from this Kindle", "Cancel"])
            }
            Ask::Forget(_, name) => show(
                "Remove server",
                name,
                &["Jellied Eel will forget this server and your sign-in. Anything you kept stays on this Kindle."],
                &["Remove", "Cancel"],
            ),
            Ask::Method(_) => show(
                "Sign in",
                "",
                &[
                    "Quick Connect shows a short code here, which you type into Jellyfin on your phone or computer.",
                    "It saves typing a password on this screen.",
                ],
                &["Use Quick Connect", "Use a password"],
            ),
            Ask::Trust(j, r) => {
                let print: Vec<&str> =
                    r.print.as_bytes().chunks(24).filter_map(|c| std::str::from_utf8(c).ok()).collect();
                show(
                    "Certificate",
                    "",
                    &[
                        &format!("{UNTRUSTED} {}", r.why),
                        &format!("{} showed this fingerprint:", j.url),
                        &print.iter().map(|l| l.trim_end_matches(':')).collect::<Vec<_>>().join("\n"),
                        "Only trust it if this is your own server and the fingerprint matches.",
                    ],
                    &["Trust this certificate", "Go back"],
                )
            }
            Ask::Plain(j) => show(
                "Not encrypted",
                "",
                &[
                    &format!("The connection to {} isn't encrypted. Nothing has been sent yet.", j.url),
                    "If you go on, anyone on the same network, or between you and the server, could read your \
                     password and see what you listen to.",
                    "That's usually fine on your own Wi-Fi at home. It isn't over the internet or on public Wi-Fi.",
                ],
                &["Connect anyway", "Go back"],
            ),
            Ask::Code(_, code) => show(
                "Quick Connect",
                code,
                &[
                    "In Jellyfin on your phone or computer, open your profile, choose Quick Connect, and enter \
                     this code.",
                    "This page moves on by itself.",
                ],
                &["Cancel"],
            ),
            Ask::Wait(s) => show("Jellied Eel", s, &[], &["Cancel"]),
        }
    }

    fn show_typing(&self, f: &Field, s: &str) -> Show {
        let (t, hint, hide, done) = match f {
            Field::Search(_) => ("Search", "Titles, artists, authors and readers.".to_string(), None, "Search"),
            Field::Address(_) => {
                ("Server address", "For example 192.168.1.20:8096 or music.example.com".into(), None, "Next")
            }
            Field::User(_) => ("User name", "The name you use to sign in to the server.".into(), None, "Next"),
            Field::Password(_) => {
                ("Password", "It's used once to sign in, and isn't stored.".into(), Some(!self.peek), "Sign in")
            }
        };
        Show::Type(t.into(), hint, s.into(), hide, done)
    }

    pub fn draw(&mut self) {
        self.dirty = false;
        self.moved = false;
        let Open(page, from) = self.pages.last().expect("there is always a page").clone();
        let now = self.now_playing();
        let space = self.hub.store.space().unwrap_or(Space { total: 0, free: 0, ours: 0, reserve: 0, queued: 0 });
        let kept = self.hub.store.kept();
        let look = self.look();
        let mut per = 1;

        // Everything is worked out before any drawing, which borrows the canvas.
        let show = match &page {
            Page::Tab if self.tab == 0 => self.show_home(),
            Page::Tab if self.tab == 3 => self.show_storage(&kept),
            Page::Tab => self.show_shelf(from, &kept),
            Page::Playing => {
                if now.is_some() && !self.opening() && !self.ended() {
                    Show::Playing
                } else {
                    Show::Nothing
                }
            }
            Page::Detail(i, d) => self.show_detail(i, d.as_ref(), &kept),
            Page::List(l) => {
                let (t, r) = self.menu(l);
                Show::List(t, None, r, String::new(), None)
            }
            Page::Ask(a) => self.show_ask(a),
            Page::Type(f, s) => self.show_typing(f, s),
        };

        let (keys, ended) = (self.keys, self.ended());
        let mut ui = Ui { c: &mut self.c, f: &self.f, look };
        let mut hits = match show {
            Show::Welcome => ui.welcome("the music and audiobooks folders"),
            Show::Home(a, b) => ui.home(&a, &b, now.as_ref()),
            Show::Storage(list, going) => {
                let (h, n) =
                    ui.storage(&space, &list, going.as_ref().map(|(s, v)| (s.as_str(), *v)), from, now.as_ref());
                per = n;
                h
            }
            Show::Playing => ui.playing(now.as_ref().expect("checked above")),
            Show::Nothing if self.cover.is_some() => {
                let s = if ended { "You've heard this book to its end." } else { "Opening your book…" };
                let mut h = ui.ask("Now playing", "", &[s.into()], &[], false);
                ui.exit(crate::screens::M + 10.0, 41.0, &mut h);
                h
            }
            Show::Nothing => ui.ask("Now playing", "", &["Getting ready…".into()], &[], true),
            Show::List(t, tab, rows, empty, search) => {
                let (h, n) = ui.list(
                    &t,
                    tab,
                    &rows,
                    from,
                    &empty,
                    search.as_deref(),
                    if tab.is_some() { now.as_ref() } else { None },
                );
                per = n;
                h
            }
            Show::Detail(c, about, size, list, play, state, book) => {
                ui.detail(&c, &about, size, &space, &list, play, state.as_deref(), book)
            }
            Show::Ask(t, big, lines, buttons, back) => ui.ask(&t, &big, &lines, &buttons, back),
            Show::Type(t, hint, s, hide, done) => ui.keyboard(&t, &hint, &s, keys, hide, done),
        };
        if let Some(n) = &self.notice {
            ui.notice(n, &mut hits);
        }
        self.hits = hits;
        self.per = per;
    }
}

pub(super) fn canvas((w, h): (u32, u32)) -> Canvas {
    // Every Kindle so far has one of three densities, and its width gives it away.
    let dpi = match w.min(h) {
        0..=700 => 167.0,
        701..=1000 => 212.0,
        _ => 300.0,
    };
    Canvas::new(w.max(1), h.max(1), dpi)
}

pub(super) fn span(secs: f64) -> String {
    let m = (secs / 60.0).round() as u64;
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} hr"),
        (h, m) => format!("{h} hr {m} min"),
    }
}
