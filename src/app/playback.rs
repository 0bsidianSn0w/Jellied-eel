//! Starting, stopping and following the sound.

use super::*;

impl App {
    #[cfg(test)]
    pub fn seek_for_test(&self, to: f64) {
        self.player.send(Cmd::To(to));
    }

    /// Does something that makes sound, once there is somewhere for it to go.
    pub(super) fn sound(&mut self, c: Cmd) {
        match self.kindle.out {
            Out::None => {
                return self.say("This Kindle has no way to play sound. Keeping books and managing storage still work.")
            }
            Out::Wired | Out::Computer => return self.player.send(c),
            Out::Bluetooth if self.phones.is_none() => self.say("Looking for your headphones…"),
            Out::Bluetooth => {}
        }
        let (t, k) = (self.tx.clone(), self.kindle.clone());
        std::thread::spawn(move || {
            if !k.heard() {
                k.connect();
                let end = Instant::now() + Duration::from_secs(12);
                while !k.heard() && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(700));
                }
            }
            let _ = t.send(Msg::Heard(c, k.heard()));
            let _ = t.send(Msg::Phones(k.headphones()));
        });
    }

    pub(super) fn look_for_phones(&self) {
        if self.kindle.out == Out::Bluetooth {
            let (t, k) = (self.tx.clone(), self.kindle.clone());
            std::thread::spawn(move || t.send(Msg::Phones(k.headphones())));
        }
    }

    pub(super) fn play(&mut self, i: &Item, d: &Arc<Detail>, at: f64) {
        let (hub, poke, item, det) = (self.hub.clone(), self.player.poke.clone(), i.clone(), d.clone());
        let open = move |n: usize, inside: f64| hub.open(&item, &det, n, inside, &poke);
        let job = Job { item: i.clone(), detail: (**d).clone(), at, open: Box::new(open) };
        if self.cover.is_none() {
            self.go(Page::Playing);
        }
        self.sound(Cmd::Load(Box::new(job)));
    }

    pub(super) fn toggle(&mut self) {
        if self.player.now().paused {
            self.sound(Cmd::Toggle)
        } else {
            self.player.send(Cmd::Pause)
        }
    }

    #[cfg(test)]
    pub fn status(&self) -> player::Status {
        self.player.now()
    }

    pub(super) fn busy(&self) -> bool {
        let s = self.player.now();
        s.now.is_some() && !s.paused
    }

    pub(super) fn heard(&mut self, e: Event) {
        match e {
            Event::Changed => self.dirty |= matches!(self.top(), Page::Tab | Page::Playing | Page::List(_)),
            Event::Moved(ten) => match self.top() {
                Page::Playing if self.notice.is_none() => self.moved = true,
                Page::Playing | Page::Tab | Page::List(_) => self.dirty |= ten,
                _ => {}
            },
            Event::Trouble(e) => {
                if self.opening() {
                    self.whole();
                }
                self.say(e);
            }
            Event::Ended => {
                self.over = true;
                if matches!(self.top(), Page::Playing) {
                    self.back();
                }
                self.dirty = true;
            }
            Event::Place(i, d, at, r) => {
                if i.kind == Kind::Book {
                    let key = key_of(&i);
                    if at >= player::length(&i, &d) - 5.0 {
                        self.conf.places.remove(&key);
                        self.finished.insert(key);
                    } else {
                        self.finished.remove(&key);
                        self.conf
                            .places
                            .insert(key, Place { item: i.clone(), at, when: now(), unsent: i.server != HERE });
                    }
                    if let Some(x) =
                        self.lib.get_mut(&(i.server.clone(), i.kind)).and_then(|v| v.iter_mut().find(|x| x.id == i.id))
                    {
                        x.at = at;
                    }
                    self.save();
                    self.mind_shelf();
                }
                self.owed += 1;
                let _ = self.reports.send((i, d, at, r));
            }
        }
    }

    /// Keeps the Kindle awake, and its Bluetooth on, for as long as there's a reason to.
    pub(super) fn mind_sleep(&mut self) {
        let busy = self.busy();
        self.awake.store(busy || self.hub.store.going().is_some(), Ordering::Relaxed);
        if busy != self.was_playing {
            self.was_playing = busy;
            let _ = self.playing.send(busy);
        }
    }

    /// The book or album that a list of its parts is about.
    pub(super) fn subject(&self) -> Option<(Item, Arc<Detail>)> {
        let n = self.pages.len();
        match self.pages.get(n.checked_sub(2)?)? {
            Open(Page::Detail(i, Some(d)), _) => Some((i.clone(), d.clone())),
            _ => self.player.now().now,
        }
    }

    /// Louder or quieter, a tenth at a time.
    pub(super) fn volume(&mut self, by: i32) {
        self.conf.volume = ((self.conf.volume * 10.0).round() + by as f32).clamp(0.0, 10.0) / 10.0;
        self.player.send(Cmd::Volume(self.conf.volume));
        self.save();
    }

    /// How many chapters or songs the sleep timer offers to wait for, and whether it's a book.
    /// It goes by the whole album, not by what's left, so that lines don't move under a finger.
    pub(super) fn sleeps(&self) -> (Vec<u32>, bool) {
        let Some((i, d)) = self.player.now().now else { return (vec![], true) };
        let book = i.kind == Kind::Book;
        let all = parts(&d).len() as u32;
        (if book { vec![1] } else { [1, 3, 5].into_iter().filter(|n| *n == 1 || *n < all).collect() }, book)
    }

    /// How long it will be until this many chapters or songs have ended.
    pub(super) fn until(&self, n: u32) -> String {
        let s = self.player.now();
        let (Some((i, d)), Some((at, ..))) = (&s.now, s.part()) else { return String::new() };
        let p = parts(d);
        match p.get(at + n as usize) {
            None if n > 1 => "When the album ends".into(),
            x => clock(((x.map_or(player::length(i, d), |x| x.1) - s.at) / s.speed as f64).max(0.0) as f32),
        }
    }
}

/// How many minutes are left until then, the one that has begun included.
pub(super) fn minutes(t: Instant) -> u64 {
    t.saturating_duration_since(Instant::now()).as_secs().div_ceil(60)
}
