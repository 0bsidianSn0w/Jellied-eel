//! What each tap does.

use super::*;

impl App {
    pub(super) fn page(&mut self, d: i32) {
        let per = self.per;
        let total = self.length();
        let from = &mut self.pages.last_mut().expect("there is always a page").1;
        let next = if d > 0 { *from + per } else { from.saturating_sub(per) };
        if next < total && next != *from {
            *from = next;
            self.dirty = true;
        }
    }

    pub(super) fn length(&self) -> usize {
        match self.top() {
            Page::Tab => match self.tab {
                1 => self.shelf(Kind::Album).len(),
                2 => self.shelf(Kind::Book).len(),
                3 => self.hub.store.kept().len(),
                _ => 0,
            },
            Page::List(l) => self.menu(&l.clone()).1.len(),
            _ => 0,
        }
    }

    pub(super) fn tapped(&mut self, x: f32, y: f32) {
        self.dirty |= self.notice.take().is_some();
        // The latest added is on top.
        let Some((r, tap)) =
            self.hits.iter().rev().find(|([a, b, w, h], _)| x >= *a && x < a + w && y >= *b && y < b + h).cloned()
        else {
            return;
        };
        self.dirty = true;
        if tap == Tap::Dismiss {
            return;
        }
        match (tap, self.top().clone()) {
            (Tap::Tab(n), _) => {
                self.tab = n;
                self.pages = vec![Open(Page::Tab, 0)];
            }
            (Tap::Back, _) => self.back(),
            (Tap::Page(d), _) => self.page(d),
            (Tap::PlayPause, _) => self.toggle(),
            (Tap::Next, _) => self.player.send(Cmd::Chapter(1)),
            (Tap::Prev, _) => self.player.send(Cmd::Chapter(-1)),
            (Tap::SkipBack, _) => self.player.send(Cmd::By(-30.0)),
            (Tap::SkipOn, _) => self.player.send(Cmd::By(30.0)),
            (Tap::Seek(_), _) => {
                if let Some((_, _, a, b)) = self.player.now().part() {
                    self.player.send(Cmd::To(a + (b - a) * ((x - r[0]) / r[2]) as f64));
                }
            }
            (Tap::NowPlaying, _) => self.go(Page::Playing),
            (Tap::Chapters, _) => self.go(Page::List(List::Parts)),
            (Tap::Speed, _) => self.go(Page::List(List::Speed)),
            (Tap::Sleep, _) => self.go(Page::List(List::Sleep)),
            (Tap::Sound, _) => self.go(Page::List(List::Sound)),
            (Tap::Settings, _) => self.go(Page::List(List::Settings)),
            (Tap::Exit, _) => self.exit(),
            (Tap::Search, _) => {
                let k = if self.tab == 1 { Kind::Album } else { Kind::Book };
                let old = self.search.remove(&k).unwrap_or_default();
                self.pages[0].1 = 0;
                // Tapping the cross clears it; tapping elsewhere changes it.
                if old.is_empty() || x < r[0] + r[2] - 50.0 {
                    self.go(Page::Type(Field::Search(k), old));
                }
            }
            (Tap::Item(n), Page::Tab) => {
                let i = if n < 100 {
                    self.under_way().get(n).map(|x| x.0.clone())
                } else {
                    self.recent().get(n - 100).cloned()
                };
                if let Some(i) = i {
                    self.open(i);
                }
            }
            (Tap::Item(n), Page::Detail(i, Some(d))) => {
                if let Some(p) = parts(&d).get(n) {
                    self.play(&i, &d, p.1);
                }
            }
            (Tap::Play, Page::Detail(i, Some(d))) => {
                let at = self.place(&i, Some(&d));
                self.play(&i, &d, at);
            }
            (Tap::Download, Page::Detail(i, Some(d))) => self.keep(&i, &d),
            (Tap::Row(n), Page::Tab) => {
                let i = match self.tab {
                    1 => self.shelf(Kind::Album).get(n).cloned(),
                    2 => self.shelf(Kind::Book).get(n).cloned(),
                    _ => self.hub.store.kept().get(n).map(|x| x.0.item.clone()),
                };
                if let Some(i) = i {
                    self.open(i);
                }
            }
            (Tap::Delete(n), _) => {
                if let Some((k, size)) = self.hub.store.kept().get(n) {
                    self.go(Page::Ask(Ask::Delete(k.item.clone(), *size)));
                }
            }
            (Tap::Row(n), Page::List(l)) => self.choose(l, n),
            (Tap::Step(by), _) => self.volume(by),
            (Tap::Side(n), Page::List(List::Servers)) => {
                if let Some(a) = self.conf.accounts.get(n).cloned() {
                    self.go(Page::Ask(Ask::Forget(a.key, a.name)));
                }
            }
            (Tap::Button(n), Page::Tab) => self.go(Page::List(if n == 0 { List::Brand } else { List::Look })),
            (Tap::Button(n), Page::Ask(a)) => self.answer(a, n),
            (Tap::Key(c), Page::Type(..)) => {
                if let Page::Type(_, s) = &mut self.pages.last_mut().expect("a page").0 {
                    if s.chars().count() < 200 {
                        s.push(c);
                    }
                }
                // One capital at a time, as on most keyboards.
                if self.keys == Keys::Big {
                    self.keys = Keys::Small;
                }
            }
            (Tap::Rub, Page::Type(..)) => {
                if let Page::Type(_, s) = &mut self.pages.last_mut().expect("a page").0 {
                    s.pop();
                }
            }
            (Tap::Shift, _) => self.keys = if self.keys == Keys::Big { Keys::Small } else { Keys::Big },
            (Tap::Symbols, _) => self.keys = if self.keys == Keys::Signs { Keys::Small } else { Keys::Signs },
            (Tap::Peek, _) => self.peek = !self.peek,
            (Tap::Done, Page::Type(f, s)) => self.typed(f, s),
            _ => {}
        }
    }

    pub(super) fn open(&mut self, i: Item) {
        self.go(Page::Detail(i.clone(), None));
        self.ask_about(i);
    }

    /// Gets a book's or album's details, which arrive as `Msg::Detail`.
    pub(super) fn ask_about(&self, i: Item) {
        let (t, h) = (self.tx.clone(), self.hub.clone());
        std::thread::spawn(move || {
            let r = h.detail(&i);
            t.send(Msg::Detail(i, r))
        });
    }

    pub(super) fn keep(&mut self, i: &Item, d: &Arc<Detail>) {
        if d.tracks.iter().any(|t| t.ext == "opus") {
            return self.say("This is in Opus, which only plays with the server's help. Streaming works.");
        }
        let d = Detail { at: None, ..(**d).clone() };
        match self.hub.store.keep(i, &d) {
            Ok(()) => {
                *self.wake_fetch.0.lock().unwrap() = true;
                self.wake_fetch.1.notify_all();
                self.tick();
            }
            Err(e) => self.say(e),
        }
    }

    pub(super) fn typed(&mut self, f: Field, s: String) {
        let s = if matches!(f, Field::Password(_)) { s } else { s.trim().to_string() };
        if s.is_empty() && matches!(f, Field::Address(_) | Field::User(_)) {
            return;
        }
        match f {
            Field::Search(k) => {
                self.search.insert(k, s);
                self.back();
            }
            Field::Address(j) => {
                let j = Join { url: s, ..j };
                if j.brand == Brand::Jellyfin {
                    self.go(Page::Ask(Ask::Method(j)))
                } else {
                    self.go(Page::Type(Field::User(j), String::new()))
                }
            }
            Field::User(j) => self.go(Page::Type(Field::Password(Join { user: s, ..j }), String::new())),
            Field::Password(j) => self.join(Join { password: s, ..j }),
        }
    }

    pub(super) fn answer(&mut self, a: Ask, n: usize) {
        match (a, n) {
            (Ask::Exit, 0) => {
                self.back();
                self.hidden = true;
                self.idle = 0;
            }
            (Ask::Exit, 1) => self.quit = true,
            (Ask::Delete(i, _), 0) => {
                let r = self.hub.store.delete(&i.server, &i.id);
                self.back();
                self.pages.last_mut().expect("a page").1 = 0;
                self.mind_shelf();
                if let Err(e) = r {
                    self.say(e);
                }
            }
            (Ask::Forget(key, _), 0) => {
                if self.player.now().now.is_some_and(|x| x.0.server == key) {
                    self.player.send(Cmd::Stop);
                }
                self.conf.accounts.retain(|a| a.key != key);
                self.conf.places.retain(|_, p| p.item.server != key);
                for k in [Kind::Album, Kind::Book] {
                    self.lib.remove(&(key.clone(), k));
                    let _ = std::fs::remove_file(self.cache(&key, k));
                }
                self.hub.remove(&key);
                self.save();
                self.back();
                self.mind_shelf();
            }
            (Ask::Method(j), 0) => self.join(Join { quick: true, ..j }),
            (Ask::Method(j), 1) => self.go(Page::Type(Field::User(j), String::new())),
            (Ask::Trust(j, r), 0) => {
                self.agreed(Join { pin: r.print, ..j });
            }
            (Ask::Plain(j), 0) => {
                self.agreed(Join { plain: true, ..j });
            }
            _ => self.back(),
        }
    }

    pub(super) fn exit(&mut self) {
        if self.busy() || self.hub.store.going().is_some() {
            self.go(Page::Ask(Ask::Exit));
        } else {
            self.quit = true;
        }
    }
}
