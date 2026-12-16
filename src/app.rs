//! What happens when things are tapped, and everything that goes on behind the pages.
//!
//! One thread owns all of this. Anything slow happens on another thread, which sends a
//! `Msg` back, so a tap is always answered at once.

use crate::config::{now, Config, Home, Place};
use crate::gfx::*;
use crate::hub::Hub;
use crate::kindle::{Kindle, Out};
use crate::local::HERE;
use crate::look::*;
use crate::net::{Res, PLAIN, SIGNED_OUT, UNTRUSTED};
use crate::player::{self, parts, Cmd, Event, Job, Player, Sleep};
use crate::screens::*;
use crate::servers::*;
use crate::store::{real_disk, Disk, Store};
use crate::tls::{Refused, Trust};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub enum Msg {
    Tap(f32, f32),
    /// A swipe; positive goes on, negative goes back.
    Swipe(i32),
    Size(u32, u32),
    /// The window was uncovered and has to be painted again.
    Paint,
    /// Started again while it was already running.
    Show,
    /// Asked for from KOReader, which takes over again afterwards.
    Visit,
    /// Play this book or album, by its key.
    Open(String),
    /// A question or command from outside, and where the answer goes.
    Control(String, Sender<String>),
    /// What is on the Kindle's home screen, what its owner took off it, and any trouble.
    Shelved(BTreeSet<(String, String)>, Vec<String>, Option<String>),
    Quit,
    Tick,
    Player(Event),
    Library(String, Kind, Res<Vec<Item>>),
    Detail(Item, Res<Detail>),
    Cover(String, Option<Image>),
    Joined(Join, Res<Account>, Option<Refused>),
    Code(Join, Res<(String, String)>, Option<Refused>),
    Account(Account),
    Phones(Option<String>),
    /// Whether anyone would hear it, and what to do if so.
    Heard(Cmd, bool),
    Sent(String, bool),
    Kept(Option<String>),
}

#[derive(Clone, Debug, PartialEq)]
enum List {
    Parts,
    Speed,
    Sleep,
    Sound,
    Settings,
    Look,
    Servers,
    Brand,
    Reserve,
    Certificates,
    Home,
}

#[derive(Clone, PartialEq)]
enum Ask {
    Exit,
    Delete(Item, u64),
    Forget(String, String),
    Method(Join),
    Trust(Join, Refused),
    /// The connection isn't encrypted.
    Plain(Join),
    Code(Join, String),
    Wait(String),
}

#[derive(Clone, PartialEq)]
enum Field {
    Search(Kind),
    Address(Join),
    User(Join),
    Password(Join),
}

#[derive(Clone)]
enum Page {
    Tab,
    Playing,
    Detail(Item, Option<Arc<Detail>>),
    List(List),
    Ask(Ask),
    Type(Field, String),
}

/// A page, and how far down its list it is.
#[derive(Clone)]
struct Open(Page, usize);

pub struct App {
    pub c: Canvas,
    f: Fonts,
    conf: Config,
    tab: usize,
    pages: Vec<Open>,
    pub hits: Hits,
    per: usize,
    tx: Sender<Msg>,
    player: Player,
    hub: Arc<Hub>,
    kindle: Arc<Kindle>,
    lib: HashMap<(String, Kind), Vec<Item>>,
    /// When each server last told us about itself.
    seen: HashMap<String, u64>,
    search: HashMap<Kind, String>,
    covers: Arc<Covers>,
    notice: Option<String>,
    phones: Option<String>,
    keys: Keys,
    peek: bool,
    bad_certs: Vec<String>,
    reports: Sender<(Item, Detail, f64, Report)>,
    /// Reports not yet dealt with, so that leaving can wait for the last one.
    owed: usize,
    /// Set to give up on an approval code nobody is waiting for.
    stop_code: Arc<AtomicBool>,
    wake_fetch: Arc<(Mutex<bool>, std::sync::Condvar)>,
    /// Playing or downloading, so the Kindle mustn't sleep.
    awake: Arc<AtomicBool>,
    dark: Arc<AtomicBool>,
    /// Passes on whether sound is playing, in order.
    playing: Sender<bool>,
    was_playing: bool,
    idle: u32,
    /// Asked for, but not found yet.
    wanted: Option<(String, Instant)>,
    /// Play this one as soon as its details are here.
    auto: Option<String>,
    shelf: Option<Sender<Vec<Item>>>,
    /// The keys last sent to `shelf`.
    shelf_has: Option<Vec<String>>,
    pub hidden: bool,
    /// Leaving goes back to KOReader, not to the Kindle's home screen.
    pub guest: bool,
    pub quit: bool,
    pub dirty: bool,
    /// Only the clock on the player's page has changed.
    pub moved: bool,
}

pub fn key_of(i: &Item) -> String {
    format!("{}/{}", i.server, i.id)
}

fn span(secs: f64) -> String {
    let m = (secs / 60.0).round() as u64;
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} hr"),
        (h, m) => format!("{h} hr {m} min"),
    }
}

fn random() -> String {
    let mut b = [0u8; 8];
    rustls::crypto::aws_lc_rs::default_provider().secure_random.fill(&mut b).expect("the system has random numbers");
    b.iter().map(|b| format!("{b:02x}")).collect()
}

// ---- covers ----

/// Fetches covers in the background, the latest wanted first, and keeps the recent ones.
struct Covers {
    have: Mutex<(HashMap<String, Art>, VecDeque<String>)>,
    want: Mutex<(Vec<(Item, Option<Arc<Detail>>)>, HashSet<String>)>,
    bell: std::sync::Condvar,
}

const IN_MEMORY: usize = 48;

impl Covers {
    fn start(hub: Arc<Hub>, dir: std::path::PathBuf, tx: Sender<Msg>) -> Arc<Covers> {
        let c = Arc::new(Covers { have: Default::default(), want: Default::default(), bell: Default::default() });
        for _ in 0..2 {
            let (c, hub, dir, tx) = (c.clone(), hub.clone(), dir.clone(), tx.clone());
            std::thread::spawn(move || loop {
                let (item, d) = {
                    let mut w = c.want.lock().unwrap();
                    loop {
                        match w.0.pop() {
                            Some(x) => break x,
                            None => w = c.bell.wait(w).unwrap(),
                        }
                    }
                };
                let key = key_of(&item);
                let file = dir.join(crate::store::safe(&key));
                let kept = std::fs::read(&file).ok();
                let fresh = kept.is_none();
                let data = kept.or_else(|| hub.cover(&item, d.as_deref()).ok());
                let img = data.as_deref().and_then(picture);
                if let (true, true, Some(b), Ok(sp)) = (fresh, img.is_some(), &data, hub.store.space()) {
                    // Covers are small, but they respect the reserve like anything else.
                    if b.len() < 400_000 && sp.usable() > 20_000_000 && std::fs::create_dir_all(&dir).is_ok() {
                        trim(&dir);
                        let _ = std::fs::write(&file, b);
                    }
                }
                if tx.send(Msg::Cover(key, img)).is_err() {
                    return;
                }
            });
        }
        c
    }

    fn get(&self, i: &Item, d: Option<&Arc<Detail>>) -> Art {
        let key = key_of(i);
        if let Some(a) = self.have.lock().unwrap().0.get(&key) {
            return a.clone();
        }
        let mut w = self.want.lock().unwrap();
        if w.1.insert(key) {
            w.0.push((i.clone(), d.cloned()));
            self.bell.notify_one();
        }
        None
    }

    fn put(&self, key: String, img: Option<Image>) {
        self.want.lock().unwrap().1.remove(&key);
        let mut h = self.have.lock().unwrap();
        h.0.insert(key.clone(), img.map(Arc::new));
        h.1.push_back(key);
        while h.1.len() > IN_MEMORY {
            if let Some(old) = h.1.pop_front() {
                h.0.remove(&old);
            }
        }
    }
}

/// Keeps the folder of covers from growing without end.
fn trim(dir: &std::path::Path) {
    let mut all: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    if all.len() > 400 {
        all.sort();
        for (_, p) in &all[..100] {
            let _ = std::fs::remove_file(p);
        }
    }
}

pub fn picture(b: &[u8]) -> Option<Image> {
    // Pictures come from anywhere, and a bad one is only worth doing without.
    std::panic::catch_unwind(|| decode(b)).ok()?
}

fn decode(b: &[u8]) -> Option<Image> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok()?;
    let mut lim = image::Limits::default();
    // Covers inside files can be any size, and some Kindles have very little memory.
    lim.max_alloc = Some(48 << 20);
    r.limits(lim);
    let i = r.decode().ok()?;
    let i = if i.width().max(i.height()) > 1100 { i.thumbnail(1000, 1000) } else { i };
    let g = i.to_luma8();
    Some(Image { w: g.width() as usize, h: g.height() as usize, px: g.into_raw() })
}

// ---- the app ----

impl App {
    pub fn new(kindle: Kindle, size: (u32, u32), tx: Sender<Msg>) -> Res<App> {
        App::with_disk(kindle, size, tx, real_disk())
    }

    pub fn with_disk(kindle: Kindle, size: (u32, u32), tx: Sender<Msg>, disk: Disk) -> Res<App> {
        let kindle = Arc::new(kindle);
        let conf = Config::load(&kindle.data)?;
        let store = Store::open(&kindle.media, disk, conf.reserve)?;
        let certs = kindle.media.join("certificates");
        let _ = std::fs::create_dir_all(&certs);
        for d in &kindle.own {
            let _ = std::fs::create_dir_all(d);
        }
        let (trust, bad_certs) = Trust::load(&certs);
        let t = tx.clone();
        let hub = Hub::new(&conf.accounts, store.clone(), trust, &kindle, move |a| {
            let _ = t.send(Msg::Account(a));
        });

        let (etx, erx) = channel();
        let player = Player::start(kindle.sound.clone(), conf.speed, conf.volume, etx);
        let t = tx.clone();
        std::thread::spawn(move || erx.into_iter().try_for_each(|e| t.send(Msg::Player(e))));

        // Reports go one at a time, in order; when they pile up only the newest matters.
        let (reports, rrx) = channel::<(Item, Detail, f64, Report)>();
        let (t, h) = (tx.clone(), hub.clone());
        std::thread::spawn(move || {
            while let Ok(first) = rrx.recv() {
                let mut all = vec![first];
                all.extend(rrx.try_iter());
                let n = all.len();
                for (i, (item, d, at, r)) in all.iter().enumerate() {
                    let stale = matches!(r, Report::Going | Report::Paused) && i + 1 < n;
                    let ok = stale || h.report(item, d, *at, *r).is_ok();
                    if t.send(Msg::Sent(key_of(item), ok)).is_err() {
                        return;
                    }
                }
            }
        });

        let wake_fetch = Arc::new((Mutex::new(true), std::sync::Condvar::new()));
        let (t, h, w) = (tx.clone(), hub.clone(), wake_fetch.clone());
        std::thread::spawn(move || fetcher(&h, &w, &t));

        let shelf = kindle.documents.clone().map(|docs| {
            let (stx, srx) = channel();
            let (c, h, made, t) = (kindle.media.join(".covers"), hub.clone(), conf.on_home.clone(), tx.clone());
            std::thread::spawn(move || crate::shelf::keeper(docs, c, h, made, srx, t));
            stx
        });
        let covers = Covers::start(hub.clone(), kindle.media.join(".covers"), tx.clone());
        let awake = Arc::new(AtomicBool::new(false));
        let dark = Arc::new(AtomicBool::new(false));
        kindle.stay_awake(awake.clone(), dark.clone());
        let (playing, said) = channel();
        let k = kindle.clone();
        std::thread::spawn(move || said.iter().for_each(|on| k.announce(on)));
        let mut app = App {
            c: canvas(size),
            f: Fonts::load(),
            tab: 0,
            pages: vec![Open(Page::Tab, 0)],
            hits: vec![],
            per: 1,
            player,
            hub,
            lib: HashMap::new(),
            seen: HashMap::new(),
            search: HashMap::new(),
            covers,
            notice: None,
            phones: None,
            keys: Keys::Small,
            peek: false,
            bad_certs,
            reports,
            owed: 0,
            stop_code: Arc::default(),
            wake_fetch,
            awake,
            dark,
            playing,
            was_playing: false,
            idle: 0,
            wanted: None,
            auto: None,
            shelf,
            shelf_has: None,
            hidden: false,
            guest: false,
            quit: false,
            dirty: true,
            moved: false,
            tx,
            conf,
            kindle,
        };
        app.load_library();
        app.setup_file();
        app.look_for_phones();
        Ok(app)
    }

    fn look(&self) -> Look {
        Look::from_key(&self.conf.look)
    }

    /// Whether the Kindle's own bar should be along the top.
    pub fn bar(&self) -> bool {
        self.conf.bar
    }

    fn save(&mut self) {
        if let Err(e) = self.conf.save() {
            self.say(e);
        }
    }

    fn say(&mut self, s: impl Into<String>) {
        self.notice = Some(s.into());
        self.dirty = true;
    }

    fn go(&mut self, p: Page) {
        self.notice = None;
        self.keys = Keys::Small;
        self.peek = false;
        self.pages.push(Open(p, 0));
        self.dirty = true;
    }

    fn back(&mut self) {
        self.stop_code.store(true, Ordering::Relaxed);
        if self.pages.len() > 1 {
            self.pages.pop();
        }
        // A page that was only there to wait is of no interest on the way back.
        while matches!(self.pages.last(), Some(Open(Page::Ask(Ask::Wait(_) | Ask::Code(..)), _))) {
            self.pages.pop();
        }
        self.dirty = true;
    }

    fn top(&self) -> &Page {
        &self.pages.last().expect("there is always a page").0
    }

    // ---- the library ----

    fn cache(&self, key: &str, k: Kind) -> std::path::PathBuf {
        self.kindle.data.join(format!("library-{key}-{k:?}.json"))
    }

    fn load_library(&mut self) {
        let accounts = self.conf.accounts.clone();
        for a in &accounts {
            for k in [Kind::Album, Kind::Book] {
                if let Some(v) = std::fs::read(self.cache(&a.key, k)).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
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
    fn refresh(&self, key: String) {
        let (t, h) = (self.tx.clone(), self.hub.clone());
        let unsent: Vec<Place> = self.conf.places.values().filter(|p| p.unsent && p.item.server == key).cloned().collect();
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

    fn everything(&self, k: Kind) -> Vec<Item> {
        let mut v: Vec<Item> = self.lib.iter().filter(|((_, kk), _)| *kk == k).flat_map(|(_, v)| v.iter().cloned()).collect();
        // What is kept shows even if its server has never answered.
        let have: HashSet<String> = v.iter().map(key_of).collect();
        v.extend(self.hub.store.kept().into_iter().map(|(x, _)| x.item).filter(|i| i.kind == k && !have.contains(&key_of(i))));
        v
    }

    /// Everything of a kind that matches the search, by title.
    fn shelf(&self, k: Kind) -> Vec<Item> {
        let want = self.search.get(&k).map(|s| s.to_lowercase()).unwrap_or_default();
        let mut v = self.everything(k);
        v.retain(|i| want.split_whitespace().all(|w| [&i.title, &i.by, &i.reader].iter().any(|s| s.to_lowercase().contains(w))));
        let name = |i: &Item| {
            let t = i.title.to_lowercase();
            t.strip_prefix("the ").map(String::from).unwrap_or(t)
        };
        v.sort_by_cached_key(name);
        v
    }

    /// Where to start: the later of what we know and what the server knows.
    fn place(&self, i: &Item, d: Option<&Detail>) -> f64 {
        if i.kind != Kind::Book {
            return 0.0;
        }
        let key = key_of(i);
        let listed = self.lib.get(&(i.server.clone(), i.kind)).and_then(|v| v.iter().find(|x| x.id == i.id)).map_or(i.at, |x| x.at);
        let theirs = d.and_then(|d| d.at).unwrap_or(listed);
        match self.conf.places.get(&key) {
            Some(p) if p.unsent || theirs <= 0.0 || p.when >= self.seen.get(&i.server).copied().unwrap_or(0) => p.at,
            _ => theirs,
        }
    }

    /// Books under way, the latest first.
    fn under_way(&self) -> Vec<(Item, f64)> {
        let mut v: Vec<(u64, Item, f64)> = self.conf.places.values().map(|p| (p.when, p.item.clone(), self.place(&p.item, None))).collect();
        for i in self.everything(Kind::Book) {
            if i.at > 0.0 && !self.conf.places.contains_key(&key_of(&i)) {
                v.push((0, i.clone(), i.at));
            }
        }
        v.retain(|x| x.1.secs <= 0.0 || x.2 < x.1.secs - 10.0);
        v.sort_by_key(|x| std::cmp::Reverse(x.0));
        v.into_iter().map(|x| (x.1, x.2)).collect()
    }

    fn recent(&self) -> Vec<Item> {
        // Servers list the newest first; take turns between lists.
        let mut keys: Vec<_> = self.lib.keys().cloned().collect();
        keys.sort_by_key(|k| (k.0.clone(), k.1 == Kind::Book));
        (0..6).flat_map(|n| keys.iter().filter_map(move |k| self.lib[k].get(n).cloned())).take(6).collect()
    }

    // ---- sound ----

    /// Does something that makes sound, once there is somewhere for it to go.
    fn sound(&mut self, c: Cmd) {
        match self.kindle.out {
            Out::None => return self.say("This Kindle has no way to play sound. Keeping books and managing storage still work."),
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

    fn look_for_phones(&self) {
        if self.kindle.out == Out::Bluetooth {
            let (t, k) = (self.tx.clone(), self.kindle.clone());
            std::thread::spawn(move || t.send(Msg::Phones(k.headphones())));
        }
    }

    fn play(&mut self, i: &Item, d: &Arc<Detail>, at: f64) {
        let (hub, poke, item, det) = (self.hub.clone(), self.player.poke.clone(), i.clone(), d.clone());
        let open = move |n: usize, inside: f64| hub.open(&item, &det, n, inside, &poke);
        let job = Job { item: i.clone(), detail: (**d).clone(), at, open: Box::new(open) };
        self.go(Page::Playing);
        self.sound(Cmd::Load(Box::new(job)));
    }

    fn toggle(&mut self) {
        if self.player.now().paused { self.sound(Cmd::Toggle) } else { self.player.send(Cmd::Pause) }
    }

    #[cfg(test)]
    pub fn status(&self) -> player::Status {
        self.player.now()
    }

    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.hub.store.kept().iter().filter(|k| k.0.done).count()
    }

    fn busy(&self) -> bool {
        let s = self.player.now();
        s.now.is_some() && !s.paused
    }

    // ---- messages ----

    pub fn handle(&mut self, m: Msg) {
        match m {
            Msg::Tap(x, y) => self.tapped(x / self.c.s, y / self.c.s),
            Msg::Swipe(d) => {
                self.dirty |= self.notice.take().is_some();
                self.page(d);
            }
            Msg::Size(w, h) => {
                self.c = canvas((w, h));
                self.dirty = true;
            }
            Msg::Paint => self.dirty = true,
            Msg::Show | Msg::Visit => {
                self.guest = matches!(m, Msg::Visit);
                self.hidden = false;
                self.dirty = true;
            }
            Msg::Open(key) => {
                self.guest = false;
                self.hidden = false;
                self.want(key);
            }
            Msg::Control(line, reply) => {
                let _ = reply.send(self.control(&line));
            }
            Msg::Shelved(made, gone, trouble) => {
                if made != self.conf.on_home || !gone.is_empty() {
                    self.conf.on_home = made;
                    self.conf.off_home.extend(gone);
                    self.save();
                }
                if let Some(e) = trouble {
                    self.say(e);
                }
            }
            Msg::Quit => self.quit = true,
            Msg::Tick => self.tick(),
            Msg::Player(e) => {
                self.heard(e);
                self.mind_sleep();
            }
            Msg::Library(key, k, r) => match r {
                Ok(v) => {
                    if key != HERE {
                        if let Ok(b) = serde_json::to_vec(&v) {
                            let _ = std::fs::write(self.cache(&key, k), b);
                        }
                    }
                    self.seen.insert(key.clone(), now());
                    self.lib.insert((key, k), v);
                    self.dirty |= matches!(self.top(), Page::Tab);
                    self.find_wanted();
                    self.mind_shelf();
                }
                Err(e) if e == SIGNED_OUT || e == UNTRUSTED => {
                    let name = self.conf.accounts.iter().find(|a| a.key == key).map_or(String::new(), |a| a.name.clone());
                    self.say(format!("{name}: {e} Add it again in Settings to sign in."));
                }
                // Away from home is normal; what was listed last time still shows.
                Err(_) => {}
            },
            Msg::Detail(i, r) => {
                let mut failed = None;
                let auto = self.auto.take_if(|k| *k == key_of(&i)).is_some();
                if let Some(Open(Page::Detail(x, d), _)) = self.pages.iter_mut().rev().find(|p| matches!(&p.0, Page::Detail(x, _) if *x == i)) {
                    match r {
                        Ok(v) => {
                            if x.secs <= 0.0 {
                                x.secs = player::length(x, &v);
                            }
                            *d = Some(Arc::new(v));
                        }
                        Err(e) => failed = Some(e),
                    }
                }
                if let Some(e) = failed {
                    self.say(e);
                } else if let (true, Page::Detail(i, Some(d))) = (auto, self.top().clone()) {
                    let at = self.place(&i, Some(&d));
                    self.play(&i, &d, at);
                }
                self.dirty = true;
            }
            Msg::Cover(k, img) => {
                let got = img.is_some();
                self.covers.put(k, img);
                self.dirty |= got;
            }
            Msg::Joined(j, r, refused) => self.joined(j, r, refused),
            Msg::Code(j, r, refused) => match r {
                Ok((url, code)) => {
                    self.drop_wait();
                    self.go(Page::Ask(Ask::Code(Join { url, ..j }, code)));
                }
                Err(e) => self.join_failed(j, e, refused),
            },
            Msg::Account(a) => {
                if let Some(x) = self.conf.accounts.iter_mut().find(|x| x.key == a.key) {
                    *x = a;
                    self.save();
                }
            }
            Msg::Phones(p) => {
                // The mixer plays on to nobody, so the place is put back to when someone
                // was last known to be listening.
                if p.is_none() && self.phones.is_some() && self.busy() && self.kindle.out == Out::Bluetooth {
                    self.player.send(Cmd::Pause);
                    self.player.send(Cmd::By(-(TICK.as_secs_f64() + 2.0)));
                    self.say("Your headphones disconnected, so it's paused.");
                }
                self.dirty |= p != self.phones && matches!(self.top(), Page::Playing | Page::List(List::Sound));
                self.phones = p;
            }
            Msg::Heard(c, true) => {
                self.notice = None;
                self.dirty = true;
                self.player.send(c);
            }
            Msg::Heard(_, false) => {
                if matches!(self.top(), Page::Playing) && self.player.now().now.is_none() {
                    self.back();
                }
                self.go(Page::List(List::Sound));
                self.say("No headphones are connected. Turn them on and choose Connect, or pair new ones.");
            }
            Msg::Sent(k, ok) => {
                self.owed = self.owed.saturating_sub(1);
                if let Some(p) = self.conf.places.get_mut(&k) {
                    if ok && p.unsent {
                        p.unsent = false;
                        self.save();
                    }
                }
            }
            Msg::Kept(trouble) => {
                if let Some(e) = trouble {
                    self.say(e);
                }
                self.mind_shelf();
                self.dirty |= matches!(self.top(), Page::Detail(..)) || (matches!(self.top(), Page::Tab) && self.tab == 3);
            }
        }
    }

    fn heard(&mut self, e: Event) {
        match e {
            Event::Changed => self.dirty |= matches!(self.top(), Page::Tab | Page::Playing | Page::List(_)),
            Event::Moved(ten) => match self.top() {
                Page::Playing if self.notice.is_none() => self.moved = true,
                Page::Playing | Page::Tab | Page::List(_) => self.dirty |= ten,
                _ => {}
            },
            Event::Trouble(e) => self.say(e),
            Event::Ended => {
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
                    } else {
                        self.conf.places.insert(key, Place { item: i.clone(), at, when: now(), unsent: i.server != HERE });
                    }
                    if let Some(x) = self.lib.get_mut(&(i.server.clone(), i.kind)).and_then(|v| v.iter_mut().find(|x| x.id == i.id)) {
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
    fn mind_sleep(&mut self) {
        let busy = self.busy();
        self.awake.store(busy || self.hub.store.going().is_some(), Ordering::Relaxed);
        if busy != self.was_playing {
            self.was_playing = busy;
            let _ = self.playing.send(busy);
        }
    }

    fn tick(&mut self) {
        let fetching = self.hub.store.going().is_some();
        self.mind_sleep();
        self.find_wanted();
        if self.busy() || matches!(self.top(), Page::List(List::Sound)) {
            self.look_for_phones();
        }
        if fetching && matches!(self.top(), Page::Tab) && self.tab == 3 {
            self.dirty = true;
        }
        // Left running for the sake of sound or a download that is now over.
        if self.hidden && !self.busy() && !fetching {
            self.idle += 1;
            if self.idle > 60 {
                self.quit = true;
            }
        } else {
            self.idle = 0;
        }
    }

    // ---- from outside ----

    fn want(&mut self, key: String) {
        self.pages.truncate(1);
        self.say("Opening your book…");
        self.wanted = Some((key, Instant::now()));
        self.find_wanted();
    }

    /// Plays what was asked for, once it's known. Just after starting, the lists are still
    /// being read.
    fn find_wanted(&mut self) {
        let Some((key, since)) = self.wanted.clone() else { return };
        let all = [Kind::Book, Kind::Album].into_iter().flat_map(|k| self.everything(k));
        let found = all.into_iter().find(|i| key_of(i) == key).or_else(|| self.conf.places.get(&key).map(|p| p.item.clone()));
        let Some(i) = found else {
            if since.elapsed() > Duration::from_secs(20) {
                self.wanted = None;
                self.say("That isn't on this Kindle or any of your servers now.");
            }
            return;
        };
        self.wanted = None;
        self.notice = None;
        self.pages.truncate(1);
        let s = self.player.now();
        if s.now.is_some_and(|x| key_of(&x.0) == key) {
            self.go(Page::Playing);
            if s.paused {
                self.sound(Cmd::Toggle);
            }
        } else {
            self.auto = Some(key);
            self.open(i);
        }
    }

    /// Books worth offering outside the app: those under way first, then those kept here.
    fn handy(&self, kept: bool) -> Vec<Item> {
        let mut v: Vec<Item> = self.under_way().into_iter().map(|x| x.0).collect();
        if kept {
            v.extend(self.hub.store.kept().into_iter().filter(|k| k.0.done).map(|k| k.0.item));
            v.extend(self.lib.get(&(HERE.to_string(), Kind::Book)).into_iter().flatten().cloned());
        }
        let mut seen = HashSet::new();
        v.retain(|i| i.kind == Kind::Book && seen.insert(key_of(i)));
        v
    }

    /// Keeps the Kindle's home screen in step.
    fn mind_shelf(&mut self) {
        let Some(tx) = &self.shelf else { return };
        // Until the user's own files have been listed, they'd be taken off and put back.
        if !self.seen.contains_key(HERE) || (self.conf.home == Home::Off && self.conf.on_home.is_empty()) {
            return;
        }
        let mut v = if self.conf.home == Home::Off { vec![] } else { self.handy(self.conf.home == Home::Kept) };
        v.retain(|i| !self.conf.off_home.contains(&key_of(i)));
        v.truncate(crate::shelf::MOST);
        let mut keys: Vec<String> = v.iter().map(key_of).collect();
        keys.sort();
        if self.shelf_has.as_ref() != Some(&keys) {
            self.shelf_has = Some(keys);
            let _ = tx.send(v);
        }
    }

    /// Answers KOReader, or anything else on the Kindle that wants to control playback.
    fn control(&mut self, line: &str) -> String {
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
                let b: Vec<_> = self.handy(true).into_iter().take(50).map(|i| serde_json::json!({ "id": crate::shelf::hex(&key_of(&i)), "title": i.title, "by": i.by })).collect();
                return serde_json::Value::from(b).to_string();
            }
            "play" => match crate::shelf::unhex(arg) {
                Some(k) => self.want(k),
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

    // ---- adding a server ----

    /// Typing on e-ink is slow, so a server can also be written into a file over USB.
    fn setup_file(&mut self) {
        let f = self.kindle.media.join("add-server.txt");
        let Ok(text) = std::fs::read_to_string(&f) else { return };
        // It may hold a password, so it goes as soon as it has been read.
        let _ = std::fs::remove_file(&f);
        let get = |k: &str| {
            text.lines().filter_map(|l| l.split_once('=')).find(|(a, _)| a.trim().eq_ignore_ascii_case(k)).map(|(_, b)| b.trim().to_string()).unwrap_or_default()
        };
        let brand = match get("type").to_lowercase().as_str() {
            "jellyfin" => Brand::Jellyfin,
            "audiobookshelf" => Brand::Audiobookshelf,
            "subsonic" | "navidrome" => Brand::Subsonic,
            _ => return self.say("add-server.txt needs a line like: type = jellyfin"),
        };
        let j = Join { brand, url: get("address"), user: get("user"), password: get("password"), pin: String::new(), quick: false, plain: false };
        if j.url.is_empty() || j.user.is_empty() {
            return self.say("add-server.txt needs lines for address and user.");
        }
        self.join(j);
    }

    fn join(&mut self, j: Join) {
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
                            return t.send(Msg::Joined(j, Err("That code has run out. Try again for a new one.".into()), None))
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

    fn drop_wait(&mut self) {
        while matches!(self.top(), Page::Ask(Ask::Wait(_) | Ask::Code(..))) {
            self.pages.pop();
        }
        self.dirty = true;
    }

    fn join_failed(&mut self, j: Join, e: String, refused: Option<Refused>) {
        self.drop_wait();
        match refused {
            Some(r) if e == UNTRUSTED => self.go(Page::Ask(Ask::Trust(j, r))),
            _ if e == PLAIN => self.go(Page::Ask(Ask::Plain(j))),
            _ => self.say(e),
        }
    }

    fn joined(&mut self, j: Join, r: Res<Account>, refused: Option<Refused>) {
        match r {
            Err(e) => self.join_failed(j, e, refused),
            Ok(mut a) => {
                // Signing in to the same server again replaces the old sign-in and keeps
                // everything that belongs to it.
                if let Some(old) = self.conf.accounts.iter().find(|x| x.url == a.url && x.user == a.user && x.brand == a.brand) {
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

    // ---- taps ----

    fn page(&mut self, d: i32) {
        let per = self.per;
        let total = self.length();
        let from = &mut self.pages.last_mut().expect("there is always a page").1;
        let next = if d > 0 { *from + per } else { from.saturating_sub(per) };
        if next < total && next != *from {
            *from = next;
            self.dirty = true;
        }
    }

    fn length(&self) -> usize {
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

    fn tapped(&mut self, x: f32, y: f32) {
        self.dirty |= self.notice.take().is_some();
        // The latest added is on top.
        let Some((r, tap)) = self.hits.iter().rev().find(|([a, b, w, h], _)| x >= *a && x < a + w && y >= *b && y < b + h).cloned() else { return };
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
                let i = if n < 100 { self.under_way().get(n).map(|x| x.0.clone()) } else { self.recent().get(n - 100).cloned() };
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

    fn open(&mut self, i: Item) {
        self.go(Page::Detail(i.clone(), None));
        let (t, h) = (self.tx.clone(), self.hub.clone());
        std::thread::spawn(move || {
            let r = h.detail(&i);
            t.send(Msg::Detail(i, r))
        });
    }

    fn keep(&mut self, i: &Item, d: &Arc<Detail>) {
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

    fn typed(&mut self, f: Field, s: String) {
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
                if j.brand == Brand::Jellyfin { self.go(Page::Ask(Ask::Method(j))) } else { self.go(Page::Type(Field::User(j), String::new())) }
            }
            Field::User(j) => self.go(Page::Type(Field::Password(Join { user: s, ..j }), String::new())),
            Field::Password(j) => self.join(Join { password: s, ..j }),
        }
    }

    fn answer(&mut self, a: Ask, n: usize) {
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

    /// Goes on with a server, and doesn't ask again if the password turns out to be wrong.
    fn agreed(&mut self, j: Join) {
        self.pages.pop();
        if let Some(Open(Page::Type(Field::Password(before), _), _)) = self.pages.last_mut() {
            (before.pin, before.plain) = (j.pin.clone(), j.plain);
        }
        self.join(j);
    }

    fn exit(&mut self) {
        if self.busy() || self.hub.store.going().is_some() {
            self.go(Page::Ask(Ask::Exit));
        } else {
            self.quit = true;
        }
    }

    // ---- menus ----

    const SPEEDS: [f32; 10] = [0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
    const SLEEPS: [u64; 6] = [10, 15, 30, 45, 60, 90];
    const RESERVES: [Option<u64>; 5] = [None, Some(250_000_000), Some(500_000_000), Some(1_000_000_000), Some(2_000_000_000)];
    const BRANDS: [(Brand, &'static str, &'static str); 3] =
        [(Brand::Jellyfin, "Jellyfin", "Music and audiobooks"), (Brand::Subsonic, "Navidrome", "Or any other Subsonic server"), (Brand::Audiobookshelf, "Audiobookshelf", "Audiobooks")];

    const HOMES: [(Home, &'static str, &'static str); 3] = [
        (Home::Off, "None", "Only Jellied Eel itself"),
        (Home::Started, "Started", "Audiobooks you're part way through"),
        (Home::Kept, "Started or kept", "And those kept on this Kindle"),
    ];

    fn menu(&self, l: &List) -> (String, Vec<Row>) {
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
                let rows = p.iter().enumerate().map(|(n, x)| row(&x.0, clock((p.get(n + 1).map_or(end, |y| y.1) - x.1) as f32), at == Some(n))).collect();
                (if i.kind == Kind::Book { "Chapters".into() } else { "Songs".into() }, rows)
            }
            List::Speed => ("Speed".into(), Self::SPEEDS.iter().map(|v| row(&format!("{v}×"), String::new(), *v == s.speed)).collect()),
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
                let mut r = vec![Row { step: Some(self.conf.volume), ..row("Volume", format!("{:.0}%", self.conf.volume * 100.0), false) }];
                if self.kindle.out == Out::Bluetooth {
                    r.push(row("Connect", self.phones.clone().unwrap_or("Not connected".into()), self.phones.is_some()));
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
                    row("Books on the Kindle home screen", Self::HOMES.iter().find(|h| h.0 == self.conf.home).map_or("", |h| h.1).into(), false),
                    row(if self.guest { "Back to KOReader" } else { "Exit to the Kindle home screen" }, String::new(), false),
                ];
                ("Settings".into(), r)
            }
            List::Home => ("On the home screen".into(), Self::HOMES.iter().map(|h| Row { title: h.1.into(), sub: h.2.into(), on: h.0 == self.conf.home, ..Default::default() }).collect()),
            List::Look => ("Choose a look".into(), Look::ALL.iter().map(|l| row(l.name(), String::new(), *l == self.look())).collect()),
            List::Servers => {
                let mut r: Vec<Row> = self
                    .conf
                    .accounts
                    .iter()
                    .map(|a| Row { title: a.name.clone(), sub: format!("{} · {}", a.user, if a.url.starts_with("https") { if a.pin.is_empty() { "encrypted" } else { "encrypted, certificate trusted by you" } } else { "not encrypted" }), side: Some(Icon::Trash), ..Default::default() })
                    .collect();
                r.push(row("Add a server", String::new(), false));
                ("Servers".into(), r)
            }
            List::Brand => ("Add a server".into(), Self::BRANDS.iter().map(|b| Row { title: b.1.into(), sub: b.2.into(), ..Default::default() }).collect()),
            List::Reserve => {
                let r = Self::RESERVES.iter().map(|v| row(&v.map_or("Let Jellied Eel decide".into(), bytes), String::new(), *v == self.conf.reserve)).collect();
                ("Space to keep free".into(), r)
            }
            List::Certificates => {
                let dir = self.kindle.media.join("certificates").display().to_string().replace("/mnt/us/", "");
                let mut r = vec![Row { title: format!("{} in use", self.hub.trust.count()), sub: format!("Copy .pem or .crt files into {dir}, then restart"), ..Default::default() }];
                r.extend(self.bad_certs.iter().map(|b| Row { title: b.clone(), sub: "This file isn't a certificate this app can read".into(), ..Default::default() }));
                ("Certificates".into(), r)
            }
        }
    }

    /// The book or album that a list of its parts is about.
    fn subject(&self) -> Option<(Item, Arc<Detail>)> {
        let n = self.pages.len();
        match self.pages.get(n.checked_sub(2)?)? {
            Open(Page::Detail(i, Some(d)), _) => Some((i.clone(), d.clone())),
            _ => self.player.now().now,
        }
    }

    /// Louder or quieter, a tenth at a time.
    fn volume(&mut self, by: i32) {
        self.conf.volume = ((self.conf.volume * 10.0).round() + by as f32).clamp(0.0, 10.0) / 10.0;
        self.player.send(Cmd::Volume(self.conf.volume));
        self.save();
    }

    /// How many chapters or songs the sleep timer offers to wait for, and whether it's a book.
    /// It goes by the whole album, not by what's left, so that lines don't move under a finger.
    fn sleeps(&self) -> (Vec<u32>, bool) {
        let Some((i, d)) = self.player.now().now else { return (vec![], true) };
        let book = i.kind == Kind::Book;
        let all = parts(&d).len() as u32;
        (if book { vec![1] } else { [1, 3, 5].into_iter().filter(|n| *n == 1 || *n < all).collect() }, book)
    }

    /// How long it will be until this many chapters or songs have ended.
    fn until(&self, n: u32) -> String {
        let s = self.player.now();
        let (Some((i, d)), Some((at, ..))) = (&s.now, s.part()) else { return String::new() };
        let p = parts(d);
        match p.get(at + n as usize) {
            None if n > 1 => "When the album ends".into(),
            x => clock(((x.map_or(player::length(i, d), |x| x.1) - s.at) / s.speed as f64).max(0.0) as f32),
        }
    }

    fn choose(&mut self, l: List, n: usize) {
        match l {
            List::Parts => {
                let Some((i, d)) = self.subject() else { return };
                let Some(p) = parts(&d).get(n).cloned() else { return };
                self.back();
                if matches!(self.top(), Page::Playing) { self.player.send(Cmd::To(p.1)) } else { self.play(&i, &d, p.1) }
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
                    Some(n) => Sleep::At(Instant::now() + Duration::from_secs(Self::SLEEPS.get(n - counts.len()).copied().unwrap_or(30) * 60)),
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
                    self.say(if h.0 == Home::Off { "They'll be gone from the Kindle's library in a minute." } else { "They'll be in the Kindle's library in a minute. Deleting one there doesn't delete the book here." });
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
                    let j = Join { brand: b.0, url: String::new(), user: String::new(), password: String::new(), pin: String::new(), quick: false, plain: false };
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

    // ---- drawing ----

    fn card(&self, i: &Item, d: Option<&Arc<Detail>>) -> Card {
        Card { title: i.title.clone(), by: i.by.clone(), note: String::new(), cover: self.covers.get(i, d), done: None }
    }

    fn now_playing(&self) -> Option<Playing> {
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
        if let (Page::Playing, Some((_, _, a, b))) = (self.top(), s.part()) {
            let look = self.look();
            Ui { c: &mut self.c, f: &self.f, look }.playing_clock((s.at - a) as f32, (b - a) as f32);
        }
    }

    pub fn draw(&mut self) {
        self.dirty = false;
        self.moved = false;
        let Open(page, from) = self.pages.last().expect("there is always a page").clone();
        let now = self.now_playing();
        let space = self.hub.store.space().unwrap_or(Space { total: 0, free: 0, ours: 0, reserve: 0, queued: 0 });
        let kept = self.hub.store.kept();
        let kept_of = |i: &Item| kept.iter().find(|k| k.0.item.server == i.server && k.0.item.id == i.id);
        let look = self.look();
        let mut per = 1;

        // Everything is worked out before any drawing, which borrows the canvas.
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
        let show = match &page {
            Page::Tab if self.tab == 0 => {
                let resume: Vec<Card> = self
                    .under_way()
                    .iter()
                    .take(1)
                    .map(|(i, at)| {
                        let left = if i.secs > 0.0 { format!("{} left", span(i.secs - at)) } else { String::new() };
                        Card { note: left, done: Some(if i.secs > 0.0 { (at / i.secs) as f32 } else { 0.0 }), ..self.card(i, None) }
                    })
                    .collect();
                let recent: Vec<Card> = self.recent().iter().map(|i| self.card(i, None)).collect();
                if resume.is_empty() && recent.is_empty() && self.conf.accounts.is_empty() { Show::Welcome } else { Show::Home(resume, recent) }
            }
            Page::Tab if self.tab == 3 => {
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
            Page::Tab => {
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
                        Row { title: i.title.clone(), sub: i.by.clone(), right, cover: Some(if near.contains(&n) { self.covers.get(i, None) } else { None }), side: None, step: None, on: kept_of(i).is_some_and(|k| k.0.done) }
                    })
                    .collect();
                let search = self.search.get(&k).cloned().unwrap_or_default();
                let empty = match (search.is_empty(), self.conf.accounts.is_empty(), k) {
                    (false, _, _) => "Nothing matches that.".into(),
                    (_, true, Kind::Album) => "No music yet. Add a server in Settings, or copy folders into “music” over USB.".into(),
                    (_, true, Kind::Book) => "No books yet. Add a server in Settings, or copy them into “audiobooks” over USB.".into(),
                    (_, _, Kind::Album) => "No music here yet.".into(),
                    (_, _, Kind::Book) => "No audiobooks here yet.".to_string(),
                };
                Show::List(TABS[self.tab].into(), Some(self.tab), rows, empty, Some(search))
            }
            Page::Playing => if now.is_some() { Show::Playing } else { Show::Nothing },
            Page::Detail(i, d) => {
                let mut c = self.card(i, d.as_ref());
                let mut note = vec![];
                if !i.reader.is_empty() {
                    note.push(format!("Read by {}", i.reader));
                }
                if i.secs > 0.0 {
                    note.push(span(i.secs));
                }
                c.note = note.join(" · ");
                let k = kept_of(i);
                let state = if i.server == HERE || k.is_some_and(|k| k.0.done) {
                    Some("On this Kindle".to_string())
                } else if let Some((k, n)) = k.filter(|k| k.0.trouble.is_none()) {
                    Some(format!("Keeping · {}%", n * 100 / k.detail.size().max(1)))
                } else if d.is_none() {
                    Some("Opening…".into())
                } else if d.as_ref().is_some_and(|d| d.tracks.iter().any(|t| t.size == 0)) {
                    Some("Can't be kept".into())
                } else {
                    None
                };
                let here = state.as_deref() == Some("On this Kindle");
                let at = self.place(i, d.as_deref());
                let play = if d.is_none() { "Opening…" } else if at > 0.0 { "Carry on" } else if here { "Play" } else { "Stream" };
                let (about, size, list) = match d {
                    Some(d) => {
                        let p = parts(d);
                        let end = player::length(i, d);
                        let list = p.iter().enumerate().map(|(n, x)| (x.0.clone(), clock((p.get(n + 1).map_or(end, |y| y.1) - x.1) as f32))).collect();
                        // A half-fetched download only needs the rest.
                        (d.about.clone(), d.size() - k.map_or(0, |k| k.1).min(d.size()), list)
                    }
                    None => Default::default(),
                };
                Show::Detail(c, about, size, list, play, state, i.kind == Kind::Book)
            }
            Page::List(l) => {
                let (t, r) = self.menu(l);
                Show::List(t, None, r, String::new(), None)
            }
            Page::Ask(a) => {
                let (t, big, lines, buttons) = match a {
                    Ask::Exit if self.busy() => ("Exit", "Keep playing?", vec![format!("Jellied Eel can carry on in the background. Open it again from {} to get back to it.", if self.guest { "KOReader" } else { "your library" })], vec!["Keep playing", "Stop and exit", "Stay here"]),
                    Ask::Exit => ("Exit", "Finish downloading?", vec!["Downloads can carry on in the background. If you stop now, they pick up where they left off next time.".into()], vec!["Keep downloading", "Stop and exit", "Stay here"]),
                    Ask::Delete(i, n) => ("Delete", i.title.as_str(), vec![format!("This frees {}. {}", bytes(*n), "It stays on your server.")], vec!["Delete from this Kindle", "Cancel"]),
                    Ask::Forget(_, name) => ("Remove server", name.as_str(), vec!["Jellied Eel will forget this server and your sign-in. Anything you kept stays on this Kindle.".into()], vec!["Remove", "Cancel"]),
                    Ask::Method(_) => ("Sign in", "", vec!["Quick Connect shows a short code here, which you type into Jellyfin on your phone or computer.".into(), "It saves typing a password on this screen.".into()], vec!["Use Quick Connect", "Use a password"]),
                    Ask::Trust(j, r) => (
                        "Certificate",
                        "",
                        std::iter::once(format!("{UNTRUSTED} {}", r.why))
                            .chain([format!("{} showed this fingerprint:", j.url)])
                            .chain([r.print.as_bytes().chunks(24).map(|c| String::from_utf8_lossy(c).trim_end_matches(':').to_string()).collect::<Vec<_>>().join("\n")])
                            .chain(["Only trust it if this is your own server and the fingerprint matches.".to_string()])
                            .collect(),
                        vec!["Trust this certificate", "Go back"],
                    ),
                    Ask::Plain(j) => (
                        "Not encrypted",
                        "",
                        vec![
                            format!("{} can only be reached without encryption. Nothing has been sent to it yet.", j.url),
                            "If you go on, anyone on the same network, or between you and the server, could read your password and see what you listen to.".into(),
                            "That's usually fine on your own Wi-Fi at home. It isn't over the internet or on public Wi-Fi.".into(),
                        ],
                        vec!["Connect anyway", "Go back"],
                    ),
                    Ask::Code(_, code) => ("Quick Connect", code.as_str(), vec!["In Jellyfin on your phone or computer, open your profile, choose Quick Connect, and enter this code.".into(), "This page moves on by itself.".into()], vec!["Cancel"]),
                    Ask::Wait(s) => ("Jellied Eel", s.as_str(), vec![], vec!["Cancel"]),
                };
                Show::Ask(t.into(), big.into(), lines, buttons, !matches!(a, Ask::Wait(_)))
            }
            Page::Type(f, s) => {
                let (t, hint, hide, done) = match f {
                    Field::Search(_) => ("Search", "Titles, artists, authors and readers.".to_string(), None, "Search"),
                    Field::Address(_) => ("Server address", "For example 192.168.1.20:8096 or music.example.com".into(), None, "Next"),
                    Field::User(_) => ("User name", "The name you use to sign in to the server.".into(), None, "Next"),
                    Field::Password(_) => ("Password", "It's used once to sign in, and isn't stored.".into(), Some(!self.peek), "Sign in"),
                };
                Show::Type(t.into(), hint, s.clone(), hide, done)
            }
        };

        let keys = self.keys;
        let mut ui = Ui { c: &mut self.c, f: &self.f, look };
        let mut hits = match show {
            Show::Welcome => ui.welcome("the music and audiobooks folders"),
            Show::Home(a, b) => ui.home(&a, &b, now.as_ref()),
            Show::Storage(list, going) => {
                let (h, n) = ui.storage(&space, &list, going.as_ref().map(|(s, v)| (s.as_str(), *v)), from, now.as_ref());
                per = n;
                h
            }
            Show::Playing => ui.playing(now.as_ref().expect("checked above")),
            Show::Nothing => ui.ask("Now playing", "", &["Getting ready…".into()], &[], true),
            Show::List(t, tab, rows, empty, search) => {
                let (h, n) = ui.list(&t, tab, &rows, from, &empty, search.as_deref(), if tab.is_some() { now.as_ref() } else { None });
                per = n;
                h
            }
            Show::Detail(c, about, size, list, play, state, book) => ui.detail(&c, &about, size, &space, &list, play, state.as_deref(), book),
            Show::Ask(t, big, lines, buttons, back) => ui.ask(&t, &big, &lines, &buttons, back),
            Show::Type(t, hint, s, hide, done) => ui.keyboard(&t, &hint, &s, keys, hide, done),
        };
        if let Some(n) = &self.notice {
            ui.notice(n, &mut hits);
        }
        self.hits = hits;
        self.per = per;
    }

    /// Stops, making sure the place is written down and sent, but not waiting long.
    pub fn finish(&mut self, rx: &Receiver<Msg>) {
        self.hub.store.stop.store(true, Ordering::Relaxed);
        if self.player.now().now.is_some() {
            self.player.send(Cmd::Stop);
            let end = Instant::now() + Duration::from_secs(4);
            let mut stopped = false;
            while Instant::now() < end && !(stopped && self.owed == 0) {
                let Ok(m) = rx.recv_timeout(Duration::from_millis(200)) else { continue };
                stopped |= matches!(m, Msg::Player(Event::Place(_, _, _, Report::Stopped)));
                if matches!(m, Msg::Player(_) | Msg::Sent(..) | Msg::Account(_)) {
                    self.handle(m);
                }
            }
            self.kindle.announce(false);
        }
    }
}

/// How many minutes are left until then, the one that has begun included.
fn minutes(t: Instant) -> u64 {
    t.saturating_duration_since(Instant::now()).as_secs().div_ceil(60)
}

/// How often the headphones and downloads are looked at.
pub const TICK: Duration = Duration::from_secs(10);

fn canvas((w, h): (u32, u32)) -> Canvas {
    // Every Kindle so far has one of three densities, and its width gives it away.
    let dpi = match w.min(h) {
        0..=700 => 167.0,
        701..=1000 => 212.0,
        _ => 300.0,
    };
    Canvas::new(w.max(1), h.max(1), dpi)
}

/// Works through the downloads.
fn fetcher(hub: &Hub, wake: &(Mutex<bool>, std::sync::Condvar), tx: &Sender<Msg>) {
    let mut renewed = false;
    loop {
        let r = hub.store.fetch_one(&|i, n, d| hub.source(i, n, d));
        if hub.store.stop.load(Ordering::Relaxed) {
            return;
        }
        let msg = match r {
            Ok(true) => {
                renewed = false;
                Msg::Kept(None)
            }
            // A sign-in that ran out part way: renew it, then put the item back in line.
            Err(e) if e == SIGNED_OUT && !renewed => {
                renewed = true;
                let stuck = hub.store.kept().into_iter().find(|k| k.0.trouble.as_deref() == Some(SIGNED_OUT));
                if let Some((k, _)) = stuck {
                    let _ = hub.ask(&k.item.server, |s| s.ping());
                    let _ = hub.store.keep(&k.item, &k.detail);
                }
                continue;
            }
            Err(e) => Msg::Kept(Some(e)),
            Ok(false) => {
                let mut w = wake.0.lock().unwrap();
                while !*w {
                    w = wake.1.wait(w).unwrap();
                }
                *w = false;
                continue;
            }
        };
        if tx.send(msg).is_err() {
            return;
        }
    }
}
