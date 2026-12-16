//! What there is to listen to: the servers' lists, the shelf pages and the places reached.

use super::*;

impl App {
    pub(super) fn cache(&self, key: &str, k: Kind) -> std::path::PathBuf {
        self.kindle.data.join(format!("library-{key}-{k:?}.json"))
    }

    pub(super) fn load_library(&mut self) {
        let accounts = self.conf.accounts.clone();
        for a in &accounts {
            for k in [Kind::Album, Kind::Book] {
                if let Some(v) = std::fs::read(self.cache(&a.key, k)).ok().and_then(|b| serde_json::from_slice(&b).ok())
                {
                    self.lib.entry((a.key.clone(), k)).or_insert(v);
                }
            }
            self.refresh(a.key.clone());
        }
        let (t, h) = (self.tx.clone(), self.hub.clone());
        std::thread::spawn(move || {
            for k in [Kind::Album, Kind::Book] {
                let _ = t.send(Msg::Library(HERE.into(), k, Ok(h.own_items(k))));
            }
        });
    }

    /// Asks a server what it has, after telling it anything it missed.
    pub(super) fn refresh(&self, key: String) {
        let (t, h) = (self.tx.clone(), self.hub.clone());
        let unsent: Vec<Place> =
            self.conf.places.values().filter(|p| p.unsent && p.item.server == key).cloned().collect();
        std::thread::spawn(move || {
            for p in unsent {
                let ok = h.detail(&p.item).and_then(|d| h.report(&p.item, &d, p.at, Report::Stopped)).is_ok();
                if ok {
                    let _ = t.send(Msg::Sent(key_of(&p.item), true));
                }
            }
            for k in [Kind::Album, Kind::Book] {
                let _ = t.send(Msg::Library(key.clone(), k, h.ask(&key, |s| s.items(k))));
            }
        });
    }

    pub(super) fn everything(&self, k: Kind) -> Vec<Item> {
        let mut v: Vec<Item> =
            self.lib.iter().filter(|((_, kk), _)| *kk == k).flat_map(|(_, v)| v.iter().cloned()).collect();
        // What is kept shows even if its server has never answered.
        let have: HashSet<String> = v.iter().map(key_of).collect();
        v.extend(
            self.hub
                .store
                .kept()
                .into_iter()
                .map(|(x, _)| x.item)
                .filter(|i| i.kind == k && !have.contains(&key_of(i))),
        );
        v
    }

    /// Everything of a kind that matches the search, by title.
    pub(super) fn shelf(&self, k: Kind) -> Vec<Item> {
        let want = self.search.get(&k).map(|s| s.to_lowercase()).unwrap_or_default();
        let mut v = self.everything(k);
        v.retain(|i| {
            want.split_whitespace().all(|w| [&i.title, &i.by, &i.reader].iter().any(|s| s.to_lowercase().contains(w)))
        });
        let name = |i: &Item| {
            let t = i.title.to_lowercase();
            t.strip_prefix("the ").map(String::from).unwrap_or(t)
        };
        v.sort_by_cached_key(name);
        v
    }

    /// Where to start: the later of what we know and what the server knows.
    pub(super) fn place(&self, i: &Item, d: Option<&Detail>) -> f64 {
        if i.kind != Kind::Book {
            return 0.0;
        }
        let key = key_of(i);
        let listed = self
            .lib
            .get(&(i.server.clone(), i.kind))
            .and_then(|v| v.iter().find(|x| x.id == i.id))
            .map_or(i.at, |x| x.at);
        let theirs = d.and_then(|d| d.at).unwrap_or(listed);
        match self.conf.places.get(&key) {
            Some(p) if p.unsent || theirs <= 0.0 || p.when >= self.seen.get(&i.server).copied().unwrap_or(0) => p.at,
            _ => theirs,
        }
    }

    /// Books under way, the latest first.
    pub(super) fn under_way(&self) -> Vec<(Item, f64)> {
        let mut v: Vec<(u64, Item, f64)> =
            self.conf.places.values().map(|p| (p.when, p.item.clone(), self.place(&p.item, None))).collect();
        for i in self.everything(Kind::Book) {
            if i.at > 0.0 && !self.conf.places.contains_key(&key_of(&i)) {
                v.push((0, i.clone(), i.at));
            }
        }
        v.retain(|x| x.1.secs <= 0.0 || x.2 < x.1.secs - 10.0);
        v.sort_by_key(|x| std::cmp::Reverse(x.0));
        v.into_iter().map(|x| (x.1, x.2)).collect()
    }

    pub(super) fn recent(&self) -> Vec<Item> {
        // Servers list the newest first; take turns between lists.
        let mut keys: Vec<_> = self.lib.keys().cloned().collect();
        keys.sort_by_key(|k| (k.0.clone(), k.1 == Kind::Book));
        (0..6).flat_map(|n| keys.iter().filter_map(move |k| self.lib[k].get(n).cloned())).take(6).collect()
    }
}
