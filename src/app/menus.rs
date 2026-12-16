//! The lists of choices, and what each choice does.

use super::*;

impl App {
    pub(super) fn menu(&self, l: &List) -> (String, Vec<Row>) {
        let row = |title: &str, right: String, on: bool| Row { title: title.into(), right, on, ..Default::default() };
        let s = self.player.now();
        match l {
            List::Parts => {
                // From the player, or from the page of a book that isn't playing.
                let Some((i, d)) = self.subject() else { return (String::new(), vec![]) };
                let p = parts(&d);
                let end = player::length(&i, &d);
                let playing = s.now.as_ref().is_some_and(|x| x.0.id == i.id);
                let at = if playing { s.part().map(|x| x.0) } else { None };
                let rows = p
                    .iter()
                    .enumerate()
                    .map(|(n, x)| row(&x.0, clock((p.get(n + 1).map_or(end, |y| y.1) - x.1) as f32), at == Some(n)))
                    .collect();
                (if i.kind == Kind::Book { "Chapters".into() } else { "Songs".into() }, rows)
            }
            List::Speed => (
                "Speed".into(),
                Self::SPEEDS.iter().map(|v| row(&format!("{v}×"), String::new(), *v == s.speed)).collect(),
            ),
            List::Sleep => {
                let (counts, book) = self.sleeps();
                let left = match s.sleep {
                    Sleep::At(t) => format!("{} min left", minutes(t)),
                    _ => String::new(),
                };
                let mut r = vec![row("Off", left, s.sleep == Sleep::Off)];
                r.extend(counts.iter().map(|&n| {
                    let title = match (n, book) {
                        (1, true) => "At the end of this chapter".into(),
                        (1, false) => "At the end of this song".into(),
                        (n, _) => format!("After {n} songs"),
                    };
                    row(&title, self.until(n), s.sleep == Sleep::Parts(n))
                }));
                r.extend(Self::SLEEPS.iter().map(|m| row(&format!("In {m} minutes"), String::new(), false)));
                ("Sleep timer".into(), r)
            }
            List::Sound => {
                let mut r = vec![Row {
                    step: Some(self.conf.volume),
                    ..row("Volume", format!("{:.0}%", self.conf.volume * 100.0), false)
                }];
                if self.kindle.out == Out::Bluetooth {
                    r.push(row(
                        "Connect",
                        self.phones.clone().unwrap_or("Not connected".into()),
                        self.phones.is_some(),
                    ));
                    r.push(row("Pair new headphones", String::new(), false));
                }
                ("Sound".into(), r)
            }
            List::Settings => {
                let n = self.conf.accounts.len();
                let bar = if self.conf.bar { "Shown" } else { "Hidden" };
                let reserve = self.hub.store.space().map(|s| bytes(s.reserve)).unwrap_or_default();
                let certs = self.hub.trust.count();
                let r = vec![
                    row("Look", self.look().name().into(), false),
                    row("Servers", if n == 0 { "None yet".into() } else { n.to_string() }, false),
                    row("Space to keep free", reserve, false),
                    row("Sound and headphones", self.phones.clone().unwrap_or_default(), false),
                    row("Certificates", if certs == 0 { String::new() } else { format!("{certs} of your own") }, false),
                    row("Kindle's own top bar", bar.into(), false),
                    row("Look for new music and books", String::new(), false),
                    row(
                        "Books on the Kindle home screen",
                        Self::HOMES.iter().find(|h| h.0 == self.conf.home).map_or("", |h| h.1).into(),
                        false,
                    ),
                    row(
                        if self.guest { "Back to KOReader" } else { "Exit to the Kindle home screen" },
                        String::new(),
                        false,
                    ),
                ];
                ("Settings".into(), r)
            }
            List::Home => (
                "On the home screen".into(),
                Self::HOMES
                    .iter()
                    .map(|h| Row {
                        title: h.1.into(),
                        sub: h.2.into(),
                        on: h.0 == self.conf.home,
                        ..Default::default()
                    })
                    .collect(),
            ),
            List::Look => (
                "Choose a look".into(),
                Look::ALL.iter().map(|l| row(l.name(), String::new(), *l == self.look())).collect(),
            ),
            List::Servers => {
                let mut r: Vec<Row> = self
                    .conf
                    .accounts
                    .iter()
                    .map(|a| Row {
                        title: a.name.clone(),
                        sub: format!(
                            "{} · {}",
                            a.user,
                            if a.url.starts_with("https") {
                                if a.pin.is_empty() {
                                    "encrypted"
                                } else {
                                    "encrypted, certificate trusted by you"
                                }
                            } else {
                                "not encrypted"
                            }
                        ),
                        side: Some(Icon::Trash),
                        ..Default::default()
                    })
                    .collect();
                r.push(row("Add a server", String::new(), false));
                ("Servers".into(), r)
            }
            List::Brand => (
                "Add a server".into(),
                Self::BRANDS.iter().map(|b| Row { title: b.1.into(), sub: b.2.into(), ..Default::default() }).collect(),
            ),
            List::Reserve => {
                let r = Self::RESERVES
                    .iter()
                    .map(|v| {
                        row(&v.map_or("Let Jellied Eel decide".into(), bytes), String::new(), *v == self.conf.reserve)
                    })
                    .collect();
                ("Space to keep free".into(), r)
            }
            List::Certificates => {
                let dir = self.kindle.media.join("certificates").display().to_string().replace("/mnt/us/", "");
                let mut r = vec![Row {
                    title: format!("{} in use", self.hub.trust.count()),
                    sub: format!("Copy .pem or .crt files into {dir}, then restart"),
                    ..Default::default()
                }];
                r.extend(self.bad_certs.iter().map(|b| Row {
                    title: b.clone(),
                    sub: "This file isn't a certificate this app can read".into(),
                    ..Default::default()
                }));
                ("Certificates".into(), r)
            }
        }
    }

    pub(super) fn choose(&mut self, l: List, n: usize) {
        match l {
            List::Parts => {
                let Some((i, d)) = self.subject() else { return };
                let Some(p) = parts(&d).get(n).cloned() else { return };
                self.back();
                if matches!(self.top(), Page::Playing) {
                    self.player.send(Cmd::To(p.1))
                } else {
                    self.play(&i, &d, p.1)
                }
            }
            List::Speed => {
                if let Some(v) = Self::SPEEDS.get(n) {
                    self.conf.speed = *v;
                    self.player.send(Cmd::Speed(*v));
                    self.save();
                    self.back();
                }
            }
            List::Sleep => {
                let (counts, _) = self.sleeps();
                let s = match n.checked_sub(1) {
                    None => Sleep::Off,
                    Some(n) if n < counts.len() => Sleep::Parts(counts[n]),
                    Some(n) => Sleep::At(
                        Instant::now()
                            + Duration::from_secs(Self::SLEEPS.get(n - counts.len()).copied().unwrap_or(30) * 60),
                    ),
                };
                self.player.send(Cmd::Sleep(s));
                self.back();
            }
            List::Sound => match n {
                0 => {}
                1 => {
                    let k = self.kindle.clone();
                    std::thread::spawn(move || k.connect());
                    self.say("Asking for your headphones. This can take a few seconds.");
                }
                _ => {
                    let k = self.kindle.clone();
                    std::thread::spawn(move || k.pair());
                }
            },
            List::Settings => match n {
                0 => self.go(Page::List(List::Look)),
                1 => self.go(Page::List(List::Servers)),
                2 => self.go(Page::List(List::Reserve)),
                3 => self.go(Page::List(List::Sound)),
                4 => self.go(Page::List(List::Certificates)),
                5 => {
                    self.conf.bar = !self.conf.bar;
                    self.save();
                }
                6 => {
                    self.load_library();
                    self.say("Looking…");
                }
                7 => self.go(Page::List(List::Home)),
                _ => self.exit(),
            },
            List::Home => {
                if let Some(h) = Self::HOMES.get(n) {
                    self.conf.home = h.0;
                    // Choosing again brings back any that were deleted from there.
                    self.conf.off_home.clear();
                    self.shelf_has = None;
                    self.save();
                    self.back();
                    self.mind_shelf();
                    self.say(if h.0 == Home::Off {
                        "They'll be gone from the Kindle's library in a minute."
                    } else {
                        "They'll be in the Kindle's library in a minute. Deleting one there doesn't delete the book here."
                    });
                }
            }
            List::Look => {
                // Stays here, so that each can be seen.
                if let Some(l) = Look::ALL.get(n) {
                    self.conf.look = l.key().into();
                    self.save();
                }
            }
            List::Servers if n >= self.conf.accounts.len() => self.go(Page::List(List::Brand)),
            List::Servers | List::Certificates => {}
            List::Brand => {
                if let Some(b) = Self::BRANDS.get(n) {
                    let j = Join {
                        brand: b.0,
                        url: String::new(),
                        user: String::new(),
                        password: String::new(),
                        pin: String::new(),
                        quick: false,
                        plain: false,
                    };
                    self.go(Page::Type(Field::Address(j), String::new()));
                }
            }
            List::Reserve => {
                if let Some(v) = Self::RESERVES.get(n) {
                    self.conf.reserve = *v;
                    self.hub.store.set_reserve(*v);
                    self.save();
                    self.back();
                }
            }
        }
    }
}
