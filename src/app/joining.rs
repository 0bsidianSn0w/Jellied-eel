//! Adding a server.

use super::*;

impl App {
    /// Typing on e-ink is slow, so a server can also be written into a file over USB.
    pub(super) fn setup_file(&mut self) {
        let f = self.kindle.media.join("add-server.txt");
        let Ok(text) = std::fs::read_to_string(&f) else { return };
        // It may hold a password, so it goes as soon as it has been read.
        let _ = std::fs::remove_file(&f);
        let get = |k: &str| {
            text.lines()
                .filter_map(|l| l.split_once('='))
                .find(|(a, _)| a.trim().eq_ignore_ascii_case(k))
                .map(|(_, b)| b.trim().to_string())
                .unwrap_or_default()
        };
        let brand = match get("type").to_lowercase().as_str() {
            "jellyfin" => Brand::Jellyfin,
            "audiobookshelf" => Brand::Audiobookshelf,
            "subsonic" | "navidrome" => Brand::Subsonic,
            _ => return self.say("add-server.txt needs a line like: type = jellyfin"),
        };
        let j = Join {
            brand,
            url: get("address"),
            user: get("user"),
            password: get("password"),
            pin: String::new(),
            quick: false,
            plain: false,
        };
        if j.url.is_empty() || j.user.is_empty() {
            return self.say("add-server.txt needs lines for address and user.");
        }
        self.join(j);
    }

    pub(super) fn join(&mut self, j: Join) {
        self.go(Page::Ask(Ask::Wait("Signing in…".into())));
        let (t, trust) = (self.tx.clone(), self.hub.trust.pinned(&j.pin));
        let key = random();
        if j.quick {
            self.stop_code = Arc::default();
            let stop = self.stop_code.clone();
            std::thread::spawn(move || {
                let (url, q) = match Server::quick_start(&j, &key, &trust) {
                    Ok(x) => x,
                    Err(e) => return t.send(Msg::Code(j, Err(e), trust.refused())),
                };
                t.send(Msg::Code(j.clone(), Ok((url.clone(), q.code.clone())), None))?;
                let end = Instant::now() + Duration::from_secs(600);
                while !stop.load(Ordering::Relaxed) && Instant::now() < end {
                    std::thread::sleep(Duration::from_secs(3));
                    match Server::quick_poll(&url, &key, &q, &trust) {
                        Ok(Some(a)) if !stop.load(Ordering::Relaxed) => return t.send(Msg::Joined(j, Ok(a), None)),
                        Err(e) if e == crate::net::SIGNED_OUT || e.contains("any more") => {
                            return t.send(Msg::Joined(
                                j,
                                Err("That code has run out. Try again for a new one.".into()),
                                None,
                            ))
                        }
                        _ => {}
                    }
                }
                Ok(())
            });
            return;
        }
        std::thread::spawn(move || {
            let r = Server::sign_in(&j, &key, &random(), &trust);
            let refused = trust.refused();
            t.send(Msg::Joined(j, r, refused))
        });
    }

    pub(super) fn drop_wait(&mut self) {
        while matches!(self.top(), Page::Ask(Ask::Wait(_) | Ask::Code(..))) {
            self.pages.pop();
        }
        self.dirty = true;
    }

    pub(super) fn join_failed(&mut self, j: Join, e: String, refused: Option<Refused>) {
        self.drop_wait();
        match refused {
            Some(r) if e == UNTRUSTED => self.go(Page::Ask(Ask::Trust(j, r))),
            _ if e == PLAIN => self.go(Page::Ask(Ask::Plain(j))),
            _ => self.say(e),
        }
    }

    pub(super) fn joined(&mut self, j: Join, r: Res<Account>, refused: Option<Refused>) {
        match r {
            Err(e) => self.join_failed(j, e, refused),
            Ok(mut a) => {
                // Signing in to the same server again replaces the old sign-in and keeps
                // everything that belongs to it.
                if let Some(old) =
                    self.conf.accounts.iter().find(|x| x.url == a.url && x.user == a.user && x.brand == a.brand)
                {
                    a.key = old.key.clone();
                }
                self.conf.accounts.retain(|x| x.key != a.key);
                self.conf.accounts.push(a.clone());
                self.save();
                self.hub.put(a.clone());
                self.refresh(a.key.clone());
                self.pages.truncate(1);
                self.tab = 0;
                self.say(format!("Signed in to {}.", a.name));
            }
        }
    }

    /// Goes on with a server, and doesn't ask again if the password turns out to be wrong.
    pub(super) fn agreed(&mut self, j: Join) {
        self.pages.pop();
        if let Some(Open(Page::Type(Field::Password(before), _), _)) = self.pages.last_mut() {
            (before.pin, before.plain) = (j.pin.clone(), j.plain);
        }
        self.join(j);
    }
}

pub(super) fn random() -> String {
    let mut b = [0u8; 8];
    rustls::crypto::aws_lc_rs::default_provider().secure_random.fill(&mut b).expect("the system has random numbers");
    b.iter().map(|b| format!("{b:02x}")).collect()
}
