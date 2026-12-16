//! What happens when things are tapped, and everything that goes on behind the pages.
//!
//! One thread owns all of this. Anything slow happens on another thread, which sends a
//! `Msg` back, so a tap is always answered at once.

mod covers;
mod drawing;
mod joining;
mod library;
mod menus;
mod outside;
mod playback;
mod taps;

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
use crate::store::{real_disk, Disk, Kept, Store};
use crate::tls::{Refused, Trust};
pub use covers::picture;
use covers::Covers;
use drawing::canvas;
use playback::minutes;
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
    /// The first is how many lists it dealt with.
    Shelved(usize, BTreeSet<(String, String)>, Vec<String>, Option<String>),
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
    reports: Sender<(Item, Arc<Detail>, f64, Report)>,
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
    /// Opened from a book's own cover, so there's only the player, with no way into the rest.
    /// `pages` then starts with the player. Holds the book's key.
    cover: Option<String>,
    /// That book has been heard to its end.
    over: bool,
    shelf: Option<Sender<Vec<(Item, u8)>>>,
    /// The keys and percentages last sent to `shelf`.
    shelf_has: Option<Vec<(String, u8)>>,
    /// Lists sent to `shelf` that it hasn't dealt with.
    shelving: usize,
    /// Heard to the end since this was started.
    finished: HashSet<String>,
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
        let (reports, rrx) = channel::<(Item, Arc<Detail>, f64, Report)>();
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
            let ccat = kindle.ccat.clone();
            std::thread::spawn(move || crate::shelf::keeper(docs, c, ccat, h, made, srx, t));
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
            cover: None,
            over: false,
            shelf,
            shelf_has: None,
            shelving: 0,
            finished: HashSet::new(),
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
            let was = self.pages.pop();
            // Headphones were wanted before the book could start, and may be there now.
            if matches!(was, Some(Open(Page::List(List::Sound), _))) && self.opening() && !self.over {
                self.wanted = self.cover.clone().map(|k| (k, Instant::now()));
                self.find_wanted();
            }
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

    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.hub.store.kept().iter().filter(|k| k.0.done).count()
    }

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
                self.whole();
                self.dirty = true;
            }
            Msg::Open(key) => {
                self.guest = false;
                self.hidden = false;
                self.cover = Some(key.clone());
                self.over = false;
                self.pages = vec![Open(Page::Playing, 0)];
                self.want(key);
            }
            Msg::Control(line, reply) => {
                let _ = reply.send(self.control(&line));
            }
            Msg::Shelved(lists, made, gone, trouble) => {
                self.shelving = self.shelving.saturating_sub(lists);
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
                    let name =
                        self.conf.accounts.iter().find(|a| a.key == key).map_or(String::new(), |a| a.name.clone());
                    self.say(format!("{name}: {e} Add it again in Settings to sign in."));
                }
                // Away from home is normal; what was listed last time still shows.
                Err(_) => {}
            },
            Msg::Detail(i, r) => {
                let mut failed = None;
                let auto = self.auto.take_if(|k| *k == key_of(&i)).is_some();
                if auto && self.cover.is_some() {
                    match r {
                        Ok(d) => {
                            let secs = if i.secs > 0.0 { i.secs } else { player::length(&i, &d) };
                            let (i, d) = (Item { secs, ..i }, Arc::new(d));
                            let at = self.place(&i, Some(&d));
                            self.play(&i, &d, at);
                        }
                        Err(e) => {
                            self.whole();
                            self.say(e);
                        }
                    }
                    return;
                }
                if let Some(Open(Page::Detail(x, d), _)) =
                    self.pages.iter_mut().rev().find(|p| matches!(&p.0, Page::Detail(x, _) if *x == i))
                {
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
                self.dirty |=
                    matches!(self.top(), Page::Detail(..)) || (matches!(self.top(), Page::Tab) && self.tab == 3);
            }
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

    const SPEEDS: [f32; 10] = [0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
    const SLEEPS: [u64; 6] = [10, 15, 30, 45, 60, 90];
    const RESERVES: [Option<u64>; 5] =
        [None, Some(250_000_000), Some(500_000_000), Some(1_000_000_000), Some(2_000_000_000)];
    const BRANDS: [(Brand, &'static str, &'static str); 3] = [
        (Brand::Jellyfin, "Jellyfin", "Music and audiobooks"),
        (Brand::Subsonic, "Navidrome", "Or any other Subsonic server"),
        (Brand::Audiobookshelf, "Audiobookshelf", "Audiobooks"),
    ];

    const HOMES: [(Home, &'static str, &'static str); 3] = [
        (Home::Off, "None", "Only Jellied Eel itself"),
        (Home::Started, "Started", "Audiobooks you're part way through"),
        (Home::Kept, "Started or kept", "And those kept on this Kindle"),
    ];

    /// Stops, making sure the place is written down and sent, but not waiting long.
    pub fn finish(&mut self, rx: &Receiver<Msg>) {
        self.hub.store.stop.store(true, Ordering::Relaxed);
        if self.player.now().now.is_some() {
            self.player.send(Cmd::Stop);
            // The Kindle may have listed a new book only since the last try.
            self.shelf_has = None;
            let end = Instant::now() + Duration::from_secs(4);
            let mut stopped = false;
            while Instant::now() < end && !(stopped && self.owed == 0 && self.shelving == 0) {
                let Ok(m) = rx.recv_timeout(Duration::from_millis(200)) else { continue };
                stopped |= matches!(m, Msg::Player(Event::Place(_, _, _, Report::Stopped)));
                if matches!(m, Msg::Player(_) | Msg::Sent(..) | Msg::Account(_) | Msg::Shelved(..)) {
                    self.handle(m);
                }
            }
            self.kindle.announce(false);
        }
    }
}

/// How often the headphones and downloads are looked at.
pub const TICK: Duration = Duration::from_secs(10);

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
