//! Finds things wherever they are: on a server, kept on the Kindle, or the user's own files.

use crate::kindle::Kindle;
use crate::local::{self, HERE};
use crate::net::{Net, Req, Res, SIGNED_OUT};
use crate::servers::*;
use crate::sound::{Decoder, UNKNOWN};
use crate::store::Store;
use crate::stream::Stream;
use crate::tls::Trust;
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

pub struct Hub {
    servers: Mutex<Vec<Arc<Server>>>,
    /// Held while a sign-in is being renewed, since each renewal can only be used once.
    renewing: Mutex<()>,
    pub store: Arc<Store>,
    pub trust: Trust,
    own: Vec<PathBuf>,
    /// Told when an account has changed and needs saving.
    changed: Box<dyn Fn(Account) + Send + Sync>,
}

impl Hub {
    pub fn new(
        accounts: &[Account],
        store: Arc<Store>,
        trust: Trust,
        k: &Kindle,
        changed: impl Fn(Account) + Send + Sync + 'static,
    ) -> Arc<Hub> {
        let servers = accounts.iter().map(|a| Arc::new(Server::new(a.clone(), &trust))).collect();
        Arc::new(Hub {
            servers: Mutex::new(servers),
            renewing: Mutex::new(()),
            store,
            trust,
            own: k.own.clone(),
            changed: Box::new(changed),
        })
    }

    fn server(&self, key: &str) -> Res<Arc<Server>> {
        self.servers
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.acc.key == key)
            .cloned()
            .ok_or("Its server has been removed.".into())
    }

    pub fn put(&self, a: Account) {
        let mut s = self.servers.lock().unwrap();
        s.retain(|s| s.acc.key != a.key);
        s.push(Arc::new(Server::new(a, &self.trust)));
    }

    pub fn remove(&self, key: &str) {
        self.servers.lock().unwrap().retain(|s| s.acc.key != key);
    }

    /// Asks a server something, renewing the sign-in and asking again if it has run out.
    pub fn ask<T>(&self, key: &str, f: impl Fn(&Server) -> Res<T>) -> Res<T> {
        let s = self.server(key)?;
        match f(&s) {
            Err(e) if e == SIGNED_OUT => {
                let _one = self.renewing.lock().unwrap();
                let now = self.server(key)?;
                // Someone else may have renewed it while this waited.
                if now.acc.token == s.acc.token {
                    let mut new = Server::new(now.acc.clone(), &self.trust);
                    new.refresh()?;
                    (self.changed)(new.acc.clone());
                    self.put(new.acc);
                }
                drop(_one);
                f(&*self.server(key)?)
            }
            r => r,
        }
    }

    pub fn own_items(&self, kind: Kind) -> Vec<Item> {
        self.own.get(if kind == Kind::Album { 0 } else { 1 }).map(|r| local::items(r, kind)).unwrap_or_default()
    }

    pub fn detail(&self, i: &Item) -> Res<Detail> {
        if i.server == HERE {
            return local::detail(i);
        }
        // What was kept is kept with its details, so it opens without Wi-Fi.
        if let Some(d) =
            self.store.kept().into_iter().find(|(k, _)| k.done && k.item.server == i.server && k.item.id == i.id)
        {
            return Ok(d.0.detail);
        }
        self.ask(&i.server, |s| s.detail(i))
    }

    pub fn cover(&self, i: &Item, d: Option<&Detail>) -> Res<Vec<u8>> {
        if i.server == HERE {
            return local::cover(i).ok_or("There's no cover.".into());
        }
        self.ask(&i.server, |s| s.cover(i, d.and_then(|d| d.tracks.first()), 512))
    }

    pub fn report(&self, i: &Item, d: &Detail, at: f64, r: Report) -> Res<()> {
        if i.server == HERE {
            Ok(())
        } else {
            self.ask(&i.server, |s| s.report(i, d, at, r))
        }
    }

    /// Where to fetch a track from, for keeping it.
    pub fn source(&self, i: &Item, n: usize, d: &Detail) -> Option<(Net, Req)> {
        let s = self.server(&i.server).ok()?;
        Some((s.net().clone(), s.file(d.tracks.get(n)?)))
    }

    /// Opens a track for playing, some seconds in, from the nearest place that has it.
    pub fn open(&self, i: &Item, d: &Detail, n: usize, at: f64, poke: &Arc<AtomicBool>) -> Res<Decoder> {
        let t = d.tracks.get(n).ok_or("There's nothing to play in this.")?;
        let file = if i.server == HERE { Some(PathBuf::from(&t.id)) } else { self.store.local(i, n) };
        let from = |mut d: Decoder| {
            if at > 0.2 {
                d.seek(at)?;
            }
            Ok(d)
        };
        if let Some(p) = file {
            let f = File::open(p).map_err(|_| "That file has gone.".to_string())?;
            return Decoder::open(Box::new(f), &t.ext).and_then(from);
        }
        let first = if t.ext == "opus" {
            Err(UNKNOWN.to_string())
        } else {
            let s = self.ask(&i.server, |s| Stream::open(s.net().clone(), s.file(t), poke.clone()))?;
            Decoder::open(Box::new(s), &t.ext)
        };
        match first {
            // The server can turn it into something we know.
            Err(e) if e == UNKNOWN => {
                let s = self.ask(&i.server, |s| match s.as_mp3(t, at) {
                    Some(r) => Stream::open(s.net().clone(), r, poke.clone()),
                    None => Err(UNKNOWN.into()),
                })?;
                Decoder::open(Box::new(s), "mp3")
            }
            r => r.and_then(from),
        }
    }
}
