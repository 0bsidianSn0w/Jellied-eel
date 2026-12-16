//! What is asked for from outside: the Kindle's home screen, KOReader and `jellied-eel ctl`.

use super::*;

impl App {
    pub(super) fn want(&mut self, key: String) {
        self.pages.truncate(1);
        self.dirty = true;
        self.notice = None;
        if self.cover.is_none() {
            self.say("Opening your book…");
        }
        self.wanted = Some((key, Instant::now()));
        self.find_wanted();
    }

    /// Goes from a single book to the whole app, if that isn't what's there already.
    pub(super) fn whole(&mut self) {
        if self.cover.take().is_some() {
            self.pages = vec![Open(Page::Tab, 0)];
            self.dirty = true;
        }
    }

    /// Whether the book whose cover was opened isn't what the player has, or not yet.
    pub(super) fn opening(&self) -> bool {
        self.cover.as_ref().is_some_and(|k| self.player.now().now.is_none_or(|x| key_of(&x.0) != *k))
    }

    /// Whether that book has just been heard to its end, and nothing has been done since.
    pub(super) fn ended(&self) -> bool {
        self.cover.is_some() && self.over && !self.busy()
    }

    /// Plays what was asked for, once it's known. Just after starting, the lists are still
    /// being read.
    pub(super) fn find_wanted(&mut self) {
        let Some((key, since)) = self.wanted.clone() else { return };
        let all = [Kind::Book, Kind::Album].into_iter().flat_map(|k| self.everything(k));
        let found =
            all.into_iter().find(|i| key_of(i) == key).or_else(|| self.conf.places.get(&key).map(|p| p.item.clone()));
        let Some(i) = found else {
            if since.elapsed() > Duration::from_secs(20) {
                self.wanted = None;
                self.whole();
                self.say("That isn't on this Kindle or any of your servers now.");
            }
            return;
        };
        self.wanted = None;
        self.notice = None;
        self.pages.truncate(1);
        let s = self.player.now();
        if s.now.is_some_and(|x| key_of(&x.0) == key) {
            if self.cover.is_none() {
                self.go(Page::Playing);
            }
            if s.paused {
                self.sound(Cmd::Toggle);
            }
        } else {
            self.auto = Some(key);
            if self.cover.is_some() {
                self.ask_about(i);
            } else {
                self.open(i);
            }
        }
    }

    /// Books worth offering outside the app: those under way first, then those kept here.
    pub(super) fn handy(&self, kept: bool) -> Vec<Item> {
        let mut v: Vec<Item> = self.under_way().into_iter().map(|x| x.0).collect();
        if kept {
            v.extend(self.hub.store.kept().into_iter().filter(|k| k.0.done).map(|k| k.0.item));
            v.extend(self.lib.get(&(HERE.to_string(), Kind::Book)).into_iter().flatten().cloned());
        }
        let mut seen = HashSet::new();
        v.retain(|i| i.kind == Kind::Book && seen.insert(key_of(i)));
        v
    }

    /// How much of a book has been heard, as the Kindle would put it. 0 if it hasn't been begun.
    fn percent(&self, i: &Item) -> u8 {
        let at = self.place(i, None);
        if self.finished.contains(&key_of(i)) {
            100
        } else if at <= 0.0 || i.secs <= 0.0 {
            0
        } else {
            (at / i.secs * 100.0).clamp(1.0, 99.0) as u8
        }
    }

    /// Keeps the Kindle's home screen in step.
    pub(super) fn mind_shelf(&mut self) {
        let Some(tx) = &self.shelf else { return };
        // Until the user's own files have been listed, they'd be taken off and put back.
        if !self.seen.contains_key(HERE) || (self.conf.home == Home::Off && self.conf.on_home.is_empty()) {
            return;
        }
        let mut v = if self.conf.home == Home::Off { vec![] } else { self.handy(self.conf.home == Home::Kept) };
        v.retain(|i| !self.conf.off_home.contains(&key_of(i)));
        v.truncate(crate::shelf::MOST);
        let v: Vec<(Item, u8)> = v
            .into_iter()
            .map(|i| {
                let p = self.percent(&i);
                (i, p)
            })
            .collect();
        let mut keys: Vec<(String, u8)> = v.iter().map(|(i, p)| (key_of(i), *p)).collect();
        keys.sort();
        if self.shelf_has.as_ref() != Some(&keys) {
            self.shelf_has = Some(keys);
            self.shelving += tx.send(v).is_ok() as usize;
        }
    }

    /// Answers KOReader, or anything else on the Kindle that wants to control playback.
    pub(super) fn control(&mut self, line: &str) -> String {
        let (cmd, arg) = line.split_once(' ').unwrap_or((line, ""));
        let s = self.player.now();
        match cmd {
            "status" => {
                let part = s.part();
                // Nobody sees a notice while this is hidden, so it's passed on.
                let notice = if self.hidden { self.notice.take() } else { None };
                let mut all = serde_json::json!({
                    "playing": self.busy(),
                    "title": s.now.as_ref().map(|x| x.0.title.clone()),
                    "by": s.now.as_ref().map(|x| x.0.by.clone()),
                    "part": part.as_ref().map(|p| p.1.clone()),
                    "at": part.as_ref().map(|p| (s.at - p.2).max(0.0) as u64),
                    "length": part.as_ref().map(|p| (p.3 - p.2) as u64),
                    "volume": (self.conf.volume * 100.0).round() as u32,
                    "headphones": self.phones,
                    "notice": notice,
                });
                // Left out where there's nothing to say, as not every reader knows "null".
                if let Some(m) = all.as_object_mut() {
                    m.retain(|_, v| !v.is_null());
                }
                return all.to_string();
            }
            "books" => {
                let b: Vec<_> = self
                    .handy(true)
                    .into_iter()
                    .take(50)
                    .map(|i| serde_json::json!({ "id": crate::shelf::hex(&key_of(&i)), "title": i.title, "by": i.by }))
                    .collect();
                return serde_json::Value::from(b).to_string();
            }
            "play" => match crate::shelf::unhex(arg) {
                Some(k) => {
                    self.whole();
                    self.want(k);
                }
                None => return "no such book".into(),
            },
            "toggle" if s.now.is_some() => self.toggle(),
            "pause" => self.player.send(Cmd::Pause),
            "back" => self.player.send(Cmd::By(-30.0)),
            "on" => self.player.send(Cmd::By(30.0)),
            "next" => self.player.send(Cmd::Chapter(1)),
            "previous" => self.player.send(Cmd::Chapter(-1)),
            "louder" => self.volume(1),
            "quieter" => self.volume(-1),
            "toggle" => return "nothing is playing".into(),
            _ => return "unknown command".into(),
        }
        self.dirty = true;
        "ok".into()
    }
}
