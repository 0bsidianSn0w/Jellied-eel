//! The whole app.

use super::*;
use crate::ccat::Ccat;

struct Hand {
    app: App,
    rx: Receiver<Msg>,
    dir: PathBuf,
}

impl Hand {
    fn new(dir: &Path, disk: Disk) -> Hand {
        Hand::sized(dir, disk, (600, 800))
    }

    fn sized(dir: &Path, disk: Disk, size: (u32, u32)) -> Hand {
        let slow = "import sys,time\nwhile sys.stdin.buffer.read(17640): time.sleep(.1)";
        let k = Kindle {
            real: false,
            out: Out::Computer,
            sound: vec!["python3".into(), "-Ic".into(), slow.into()],
            data: dir.join("data"),
            media: dir.join("media"),
            own: vec![dir.join("music"), dir.join("audiobooks")],
            documents: Some(dir.join("documents")),
            ccat: std::fs::read_to_string(dir.join("ccat"))
                .ok()
                .map(|at| Ccat { at: at.parse().unwrap(), token: dir.join("token") }),
        };
        let (tx, rx) = channel();
        let mut app = App::with_disk(k, size, tx, disk).unwrap();
        app.draw();
        Hand { app, rx, dir: dir.into() }
    }

    fn settle(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            self.app.handle(m);
        }
        if self.app.dirty {
            self.app.draw();
        }
    }

    fn find(&self, t: &Tap) -> Option<(f32, f32)> {
        // Exactly where a finger would go, and only if nothing is on top of it.
        let (r, _) = self.app.hits.iter().rev().find(|h| h.1 == *t)?;
        let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        let hit = self
            .app
            .hits
            .iter()
            .rev()
            .find(|h| x >= h.0[0] && x < h.0[0] + h.0[2] && y >= h.0[1] && y < h.0[1] + h.0[3])?;
        (hit.1 == *t).then_some((x * self.app.c.s, y * self.app.c.s))
    }

    fn tap(&mut self, t: Tap) {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            self.settle();
            if let Some((x, y)) = self.find(&t) {
                self.app.handle(Msg::Tap(x, y));
                return self.settle();
            }
            if Instant::now() > end {
                self.shot("stuck");
                panic!(
                    "{t:?} never appeared; see {}/stuck.png; there is {:?}",
                    self.dir.display(),
                    self.app.hits.iter().map(|h| &h.1).collect::<Vec<_>>()
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn write(&mut self, s: &str) {
        for c in s.chars() {
            if c.is_ascii_uppercase() {
                self.tap(Tap::Shift);
            }
            let sign = !c.is_ascii_alphanumeric() && !"/:. ".contains(c);
            if sign {
                self.tap(Tap::Symbols);
            }
            self.tap(Tap::Key(c));
            if sign {
                self.tap(Tap::Symbols);
            }
        }
    }

    fn until(&mut self, what: &str, f: impl Fn(&mut Hand) -> bool) {
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            self.settle();
            if f(self) {
                return;
            }
            if Instant::now() > end {
                self.shot("stuck");
                panic!("never happened: {what}; see {}/stuck.png", self.dir.display());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn shot(&self, name: &str) {
        self.app.c.map.save_png(self.dir.join(format!("{name}.png"))).unwrap();
    }
}

/// Plays the part of Audiobookshelf, with one book in two files of 20 seconds.
fn shelf_server(dir: &Path) -> (Fake, usize) {
    let one = tones(dir, "0.mp3", "-b:a 64k", 20);
    let two = tones(dir, "1.mp3", "-b:a 64k", 20);
    let size = one.len() + two.len();
    let place = Mutex::new(0.0);
    let f = fake(move |a| {
        let p = a.path.as_str();
        if p == "/login" {
            let b: Value = serde_json::from_str(&a.body).unwrap();
            let ok = b["username"] == "Me" && b["password"] == "p@ss";
            return if ok { Answer::Json(json!({"user": {"id": "u", "token": "tok"}})) } else { Answer::Status(401) };
        }
        if a.headers.get("authorization").map(String::as_str) != Some("Bearer tok") {
            return Answer::Status(401);
        }
        match p {
            "/api/me" => Answer::Json(
                json!({"mediaProgress": [{"libraryItemId": "b1", "currentTime": *place.lock().unwrap(), "isFinished": false, "episodeId": null}]}),
            ),
            "/api/libraries" => Answer::Json(json!({"libraries": [{"id": "l1", "mediaType": "book"}]})),
            "/f/0" => Answer::File(one.clone()),
            "/f/1" => Answer::File(two.clone()),
            "/api/me/progress/b1" => {
                let b: Value = serde_json::from_str(&a.body).unwrap();
                *place.lock().unwrap() = b["currentTime"].as_f64().unwrap();
                Answer::Json(Value::Null)
            }
            _ if p.starts_with("/api/libraries/l1/items") => Answer::Json(
                json!({"results": [{"id": "b1", "media": {"duration": 40.0, "size": size, "metadata": {"title": "The Tide", "authorName": "W. Riter"}}}]}),
            ),
            _ if p.starts_with("/api/items/b1?") => {
                let t = |n: usize, size: usize| json!({"contentUrl": format!("/f/{n}"), "duration": 20.0, "title": format!("{n}.mp3"), "mimeType": "audio/mpeg", "metadata": {"size": size}});
                Answer::Json(
                    json!({"media": {"metadata": {"description": "A book."}, "tracks": [t(0, one.len()), t(1, two.len())],
                    "chapters": [{"title": "Ebb", "start": 0}, {"title": "Flow", "start": 12}, {"title": "Slack", "start": 30}]}}),
                )
            }
            _ => Answer::Status(404),
        }
    });
    (f, size)
}

#[test]
fn a_book_from_sign_in_to_exit() {
    let dir = scratch("app");
    let (f, size) = shelf_server(&dir.join("server"));
    let other = Arc::new(AtomicU64::new(0));
    let total = 2_000 * MB;
    let media = dir.join("media");
    let mut h = Hand::new(&dir, disk(&media, total, other.clone()));
    h.shot("1-welcome");

    // Add a server, with a mistake in the password the first time.
    h.tap(Tap::Button(0));
    h.tap(Tap::Row(2));
    h.write(f.url.trim_start_matches("http://"));
    h.shot("2-address");
    h.tap(Tap::Done);
    h.write("Me");
    h.tap(Tap::Done);
    h.write("pass");
    h.tap(Tap::Done);
    // It asks before anything is sent, and only once.
    h.until("it asks about encryption", |h| h.find(&Tap::Button(1)).is_some());
    h.shot("2b-plain");
    assert!(f.log.lock().unwrap().iter().all(|(_, p, b)| p == "/" && b.is_empty()), "nothing was sent yet");
    h.tap(Tap::Button(0));
    h.until("it says the password is wrong", |h| h.find(&Tap::Dismiss).is_some());
    h.tap(Tap::Dismiss);
    for _ in 0..3 {
        h.tap(Tap::Rub);
    }
    h.write("@ss");
    h.tap(Tap::Peek);
    h.shot("3-password");
    h.tap(Tap::Done);
    h.tap(Tap::Dismiss);
    let saved = std::fs::read_to_string(dir.join("data/settings.json")).unwrap();
    assert!(saved.contains("tok") && !saved.contains("p@ss"), "the password isn't kept");

    // Open the book from the Books page.
    h.tap(Tap::Tab(2));
    h.tap(Tap::Row(0));
    // A Kindle that is nearly full streams but won't keep.
    other.store(total - 250 * MB - size as u64 / 2, Ordering::SeqCst);
    h.until("the details", |h| h.find(&Tap::Play).is_some());
    h.app.draw();
    h.shot("4-too-full");
    assert!(h.find(&Tap::Download).is_none(), "can't be kept when there's no room");
    other.store(0, Ordering::SeqCst);
    h.app.draw();
    h.shot("5-detail");

    // Stream it, and move around.
    h.tap(Tap::Play);
    h.until("it plays", |h| h.find(&Tap::PlayPause).is_some());
    h.until("the place moves", |h| h.app.status().at > 0.5);
    h.app.draw();
    h.shot("6-playing");
    // The clock moves by itself, and drawing only that looks the same as drawing it all.
    h.app.handle(Msg::Player(Event::Moved(false)));
    assert!(h.app.moved && !h.app.dirty);
    h.tap(Tap::PlayPause);
    h.until("it stops", |h| h.app.status().paused);
    h.app.draw();
    let whole = h.app.c.grey();
    h.app.draw_clock();
    assert!(whole == h.app.c.grey());
    h.tap(Tap::PlayPause);
    h.until("and starts", |h| !h.app.status().paused);
    h.tap(Tap::Chapters);
    h.tap(Tap::Row(1));
    h.until("the second chapter", |h| h.app.status().at >= 12.0);
    h.tap(Tap::PlayPause);
    h.until("it pauses", |h| h.app.status().paused);
    h.until("the server knows", |_| {
        f.log.lock().unwrap().iter().any(|x| x.0 == "PATCH" && x.2.contains("\"currentTime\": 12."))
    });
    assert!(!media.join("k").exists());
    assert_eq!(h.app.kept(), 0, "streaming stores nothing");

    // Keep it, then play it with the server gone.
    h.tap(Tap::Back);
    h.tap(Tap::Download);
    h.tap(Tap::Back);
    h.tap(Tap::Tab(3));
    h.until("it's kept", |h| h.app.kept() == 1);
    h.app.draw();
    h.shot("7-storage");
    let asked = f.log.lock().unwrap().iter().filter(|x| x.1.starts_with("/f/")).count();
    h.tap(Tap::Row(0));
    h.tap(Tap::Play);
    h.until("it carries on from where it was", |h| !h.app.status().paused && h.app.status().at > 12.5);
    assert_eq!(
        f.log.lock().unwrap().iter().filter(|x| x.1.starts_with("/f/")).count(),
        asked,
        "the kept files are used"
    );

    // Leave it playing, come back, and then stop for good.
    h.tap(Tap::Back);
    h.tap(Tap::Back);
    h.tap(Tap::Exit);
    h.shot("8-exit");
    h.tap(Tap::Button(0));
    assert!(h.app.hidden && !h.app.quit);
    let at = h.app.status().at;
    h.until("it plays on", |h| h.app.status().at > at + 0.5);
    h.app.handle(Msg::Show);
    assert!(!h.app.hidden);
    h.tap(Tap::Exit);
    h.tap(Tap::Button(1));
    assert!(h.app.quit);
    let at = h.app.status().at;
    h.app.finish(&h.rx);
    let sent: Value =
        serde_json::from_str(&f.log.lock().unwrap().iter().rev().find(|x| x.0 == "PATCH").unwrap().2).unwrap();
    assert!(sent["currentTime"].as_f64().unwrap() >= at - 0.1, "the last place was sent before leaving");

    // Next time, it's all still there.
    drop(h);
    let mut h = Hand::new(&dir, disk(&media, total, other));
    h.tap(Tap::Item(0));
    h.until("the details", |h| h.find(&Tap::Play).is_some());
    h.shot("9-again");
    h.tap(Tap::Play);
    h.until("from the same place", |h| h.app.status().at >= at - 0.1);
    h.tap(Tap::PlayPause);
    h.tap(Tap::Back);
    h.tap(Tap::Back);
    h.tap(Tap::Tab(3));
    h.tap(Tap::Delete(0));
    h.tap(Tap::Button(0));
    assert_eq!(h.app.kept(), 0);
    let left: Vec<_> = walk(&media).into_iter().filter(|p| p.extension().is_some_and(|e| e == "mp3")).collect();
    assert!(left.is_empty(), "{left:?}");

    // The bin beside a server removes it.
    h.tap(Tap::Settings);
    h.tap(Tap::Row(1));
    h.tap(Tap::Side(0));
    h.shot("10-forget");
    h.tap(Tap::Button(0));
    assert!(!std::fs::read_to_string(dir.join("data/settings.json")).unwrap().contains("tok"));
}

#[test]
fn books_on_the_home_screen_and_control_from_outside() {
    let dir = scratch("outside");
    let (f, _) = shelf_server(&dir.join("server"));
    let media = dir.join("media");
    let docs = dir.join("documents");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(docs.join("theirs.sh"), "# Jellied Eel book? No.").unwrap();
    let mut h = Hand::new(&dir, disk(&media, 2_000 * MB, Arc::default()));
    let ask = |h: &mut Hand, s: &str| {
        let (a, b) = channel();
        h.app.handle(Msg::Control(s.into(), a));
        b.recv().unwrap()
    };
    let shelf = docs.join(crate::shelf::FOLDER);
    let entries =
        || -> Vec<PathBuf> { walk(&shelf).into_iter().filter(|p| p.extension().is_some_and(|e| e == "sh")).collect() };
    assert_eq!(ask(&mut h, "toggle"), "nothing is playing");
    assert_eq!(ask(&mut h, "rm -rf"), "unknown command");

    h.tap(Tap::Button(0));
    h.tap(Tap::Row(2));
    h.write(f.url.trim_start_matches("http://"));
    h.tap(Tap::Done);
    h.write("Me");
    h.tap(Tap::Done);
    h.write("p@ss");
    h.tap(Tap::Done);
    h.until("it asks about encryption", |h| h.find(&Tap::Button(1)).is_some());
    h.tap(Tap::Button(0));
    h.until("signed in", |h| h.find(&Tap::Dismiss).is_some());
    h.tap(Tap::Tab(2));
    h.until("the book is listed", |h| h.find(&Tap::Row(0)).is_some());
    h.tap(Tap::Row(0));
    h.until("the details", |h| h.find(&Tap::Play).is_some());
    h.tap(Tap::Play);
    h.until("it plays", |h| h.app.status().at > 1.0);
    h.until("it's in the Kindle's library without asking", |_| entries().len() == 1);

    let choose = |h: &mut Hand, n: usize| {
        h.app.handle(Msg::Show);
        h.settle();
        while h.find(&Tap::Settings).is_none() {
            h.tap(Tap::Back);
        }
        h.tap(Tap::Settings);
        while h.find(&Tap::Row(7)).is_none() {
            h.app.handle(Msg::Swipe(1));
            h.settle();
        }
        h.tap(Tap::Row(7));
        h.shot("home");
        h.tap(Tap::Row(n));
    };
    choose(&mut h, 0);
    h.until("none", |_| !shelf.exists());
    choose(&mut h, 1);
    h.until("an entry", |_| entries().len() == 1);
    let made = std::fs::read_to_string(&entries()[0]).unwrap();
    let id = made.split("open ").nth(1).unwrap().split_whitespace().next().unwrap().to_string();

    // Uninstalling takes them all, and they're back once it's installed again.
    std::fs::remove_dir_all(&shelf).unwrap();
    choose(&mut h, 1);
    h.until("the entry again", |_| entries().len() == 1);

    // KOReader sees it, and can control it with nothing on the screen.
    h.app.hidden = true;
    let books: Value = serde_json::from_str(&ask(&mut h, "books")).unwrap();
    assert_eq!(books[0]["id"], id.as_str());
    ask(&mut h, "toggle");
    h.until("it pauses", |h| h.app.status().paused);
    let s: Value = serde_json::from_str(&ask(&mut h, "status")).unwrap();
    assert!(s["playing"] == false && s["title"] == books[0]["title"] && s["length"].as_u64().unwrap() > 0, "{s}");
    ask(&mut h, &format!("play {id}"));
    h.until("it plays again", |h| !h.app.status().paused);
    assert!(h.app.hidden, "and stays out of sight");

    // Started from the home screen after being closed.
    h.app.handle(Msg::Quit);
    h.app.finish(&h.rx);
    drop(h);
    let mut h = Hand::new(&dir, disk(&media, 2_000 * MB, Arc::default()));
    h.app.handle(Msg::Open(crate::shelf::unhex(&id).unwrap()));
    h.until("it carries on", |h| {
        h.app.status().at > 1.0 && !h.app.status().paused && h.find(&Tap::PlayPause).is_some()
    });

    // One that its owner deletes stays deleted, until it's chosen again.
    let file = entries()[0].clone();
    std::fs::remove_file(&file).unwrap();
    choose(&mut h, 0);
    h.until("none", |_| !shelf.exists());
    choose(&mut h, 2);
    h.until("back", |_| file.exists());
    drop(h);
    std::fs::remove_file(&file).unwrap();
    let mut h = Hand::new(&dir, disk(&media, 2_000 * MB, Arc::default()));
    h.until("it's noticed", |_| {
        std::fs::read_to_string(dir.join("data/settings.json")).unwrap().contains("\"on_home\":[]")
    });
    assert!(!file.exists());
    h.app.handle(Msg::Quit);
    assert!(docs.join("theirs.sh").exists());
}

#[test]
fn settings_that_cannot_be_read_are_left_alone() {
    let dir = scratch("unreadable");
    std::fs::create_dir_all(dir.join("settings.json")).unwrap();
    assert!(crate::config::Config::load(&dir).is_err());
}

fn walk(d: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(d)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|e| if e.path().is_dir() { walk(&e.path()) } else { vec![e.path()] })
        .collect()
}

#[test]
fn a_server_with_its_own_certificate() {
    let dir = scratch("appcert");
    std::fs::create_dir_all(&dir).unwrap();
    openssl(&dir, "req -x509 -newkey rsa:2048 -nodes -keyout self.key -out self.pem -days 30 -subj /CN=myserver");
    let (url, heard) = secure(&dir, "self.pem", "self.key");
    let mut h = Hand::new(&dir, disk(&dir.join("media"), 2_000 * MB, Arc::default()));
    h.tap(Tap::Button(0));
    h.tap(Tap::Row(1));
    h.write(&url);
    h.tap(Tap::Done);
    h.write("me");
    h.tap(Tap::Done);
    h.write("pw");
    h.tap(Tap::Done);
    h.until("it asks about the certificate", |h| h.find(&Tap::Button(1)).is_some());
    h.shot("ask");
    assert_eq!(heard.load(Ordering::SeqCst), 0);
    h.until("it asks about encryption", |h| h.find(&Tap::Button(1)).is_some());
    h.tap(Tap::Button(0));
    h.tap(Tap::Dismiss);
    assert!(heard.load(Ordering::SeqCst) > 0);
    let saved = std::fs::read_to_string(dir.join("data/settings.json")).unwrap();
    assert!(saved.contains("https://") && saved.contains("\"pin\":\""));
}

#[test]
fn a_server_written_into_a_file() {
    let dir = scratch("appfile");
    let (f, _) = shelf_server(&dir.join("server"));
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let note = dir.join("media/add-server.txt");
    std::fs::write(&note, format!("Type = audiobookshelf\r\naddress={}\r\nuser = Me\r\npassword = p@ss\r\n", f.url))
        .unwrap();
    let mut h = Hand::new(&dir, disk(&dir.join("media"), 2_000 * MB, Arc::default()));
    h.until("it asks about encryption", |h| h.find(&Tap::Button(1)).is_some());
    h.tap(Tap::Button(0));
    h.tap(Tap::Dismiss);
    h.until("the book is there", |h| h.find(&Tap::Item(100)).is_some());
    assert!(!note.exists(), "a password isn't left lying about");
}

#[test]
fn every_screen_size_and_theme() {
    for size in [
        (600, 800),
        (758, 1024),
        (1072, 1448),
        (1236, 1648),
        (1264, 1680),
        (1860, 2480),
        (1680, 1264),
        (600, 744),
        (1072, 1348),
    ] {
        let dir = scratch(&format!("size{}x{}", size.0, size.1));
        for n in 0..30 {
            std::fs::create_dir_all(dir.join(format!("music/Album {n}"))).unwrap();
            std::fs::write(dir.join(format!("music/Album {n}/a.mp3")), "").unwrap();
        }
        let mut h = Hand::sized(&dir, disk(&dir.join("media"), 2_000 * MB, Arc::default()), size);
        h.tap(Tap::Settings);
        h.tap(Tap::Row(0));
        for n in 0..3 {
            h.tap(Tap::Row(n));
        }
        h.tap(Tap::Back);
        h.tap(Tap::Back);
        h.tap(Tap::Tab(1));
        // Swiping goes through every album, and stops at the ends.
        let mut pages = 1;
        while h.find(&Tap::Page(1)).is_some() {
            h.app.handle(Msg::Swipe(1));
            h.settle();
            pages += 1;
            assert!(pages < 40);
        }
        assert!(h.find(&Tap::Row(29)).is_some(), "{size:?} reaches the last one");
        h.app.handle(Msg::Swipe(1));
        h.settle();
        assert!(h.find(&Tap::Row(29)).is_some());
        // Nothing that can be tapped is off the screen.
        for (r, t) in &h.app.hits {
            assert!(
                r[0] >= -1.0 && r[1] >= -1.0 && r[0] + r[2] <= h.app.c.w + 1.0 && r[1] + r[3] <= h.app.c.h + 1.0,
                "{size:?} {t:?} {r:?}"
            );
        }
        h.tap(Tap::Exit);
        assert!(h.app.quit, "with nothing going on, Exit just leaves");
    }
}

#[test]
fn volume_and_the_sleep_timer_for_music() {
    let dir = scratch("menus");
    let album = dir.join("music/Album");
    std::fs::create_dir_all(&album).unwrap();
    for n in 1..5 {
        tones(&album, &format!("{n}.mp3"), "-b:a 64k", 20);
    }
    let mut h = Hand::new(&dir, disk(&dir.join("media"), 2_000 * MB, Arc::default()));
    h.tap(Tap::Tab(1));
    h.tap(Tap::Row(0));
    h.tap(Tap::Play);
    h.until("it plays", |h| h.app.status().at > 0.5 && h.find(&Tap::Sleep).is_some());
    h.tap(Tap::Sleep);
    // Off, this song, three songs (five are more than there are), and six times.
    assert!(h.find(&Tap::Row(8)).is_some() && h.find(&Tap::Row(9)).is_none());
    h.shot("sleep");
    h.tap(Tap::Row(2));
    h.until("three songs", |h| h.app.status().sleep == Sleep::Parts(3));
    h.shot("playing");
    h.tap(Tap::Sleep);
    h.tap(Tap::Row(3));
    h.until("a time", |h| matches!(h.app.status().sleep, Sleep::At(_)));

    h.tap(Tap::Sound);
    h.shot("sound");
    let before = h.app.status().volume;
    h.tap(Tap::Step(1));
    h.until("louder", |h| (h.app.status().volume - before - 0.1).abs() < 0.01);
    for _ in 0..12 {
        h.tap(Tap::Step(-1));
    }
    h.until("silent, and no less", |h| h.app.status().volume == 0.0);
    h.shot("silent");
    h.tap(Tap::Step(1));
    h.until("one step", |h| (h.app.status().volume - 0.1).abs() < 0.001);
}

#[test]
fn the_percentage_on_a_cover_follows_the_listener() {
    let dir = scratch("percent");
    std::fs::create_dir_all(&dir).unwrap();
    let (f, _) = shelf_server(&dir.join("server"));
    // The Kindle's own list, which takes a moment to notice a new book, and lets nobody in without the token.
    let percent = Arc::new(Mutex::new(None::<i64>));
    let (p, asked) = (percent.clone(), AtomicU64::new(0));
    let ccat = fake(move |a| {
        if a.exact.get("AuthToken").map(|t| t.as_str()) != Some("let me in") {
            return Answer::Status(401);
        }
        if !a.headers.contains_key("content-length") {
            return Answer::Status(411);
        }
        let b: Value = serde_json::from_str(&a.body).unwrap();
        if a.path == "/query" {
            assert!(b["filter"]["Equals"]["value"].as_str().unwrap().contains("/documents/Jellied Eel books/The Tide"));
            let book = json!({"uuid": "u1", "percentFinished": *p.lock().unwrap()});
            let found = if asked.fetch_add(1, Ordering::SeqCst) == 0 { vec![] } else { vec![book] };
            return Answer::Json(json!({"values": found}));
        }
        let u = &b["commands"][0]["update"];
        assert!(u["uuid"] == "u1" && u["displayTags"] == json!([]));
        *p.lock().unwrap() = u["percentFinished"].as_i64();
        Answer::Json(json!({"ok": true}))
    });
    std::fs::create_dir_all(dir.join("documents")).unwrap();
    std::fs::create_dir_all(dir.join("media")).unwrap();
    std::fs::write(dir.join("ccat"), ccat.url.trim_start_matches("http://")).unwrap();
    std::fs::write(dir.join("token"), "let me in\n").unwrap();
    let note = format!("type=audiobookshelf\naddress={}\nuser=Me\npassword=p@ss\n", f.url);
    std::fs::write(dir.join("media/add-server.txt"), note).unwrap();

    let mut h = Hand::new(&dir, disk(&dir.join("media"), 2_000 * MB, Arc::default()));
    h.until("it asks about encryption", |h| h.find(&Tap::Button(1)).is_some());
    h.tap(Tap::Button(0));
    h.tap(Tap::Dismiss);
    h.until("the book is there", |h| h.find(&Tap::Item(100)).is_some());
    h.tap(Tap::Item(100));
    h.tap(Tap::Download);
    h.until("it's kept", |h| h.app.kept() == 1);
    h.tap(Tap::Play);
    h.until("it plays", |h| h.app.status().at > 1.0);
    h.app.handle(Msg::Control("toggle".into(), channel().0));
    h.until("it pauses", |h| h.app.status().paused);
    h.until("it looks for the book", |_| !ccat.log.lock().unwrap().is_empty());
    // Closing it leaves the right number, though the Kindle hadn't listed the book the first time.
    h.app.handle(Msg::Quit);
    h.app.finish(&h.rx);
    let at = h.app.status().at;
    let shown = percent.lock().unwrap().expect("a percentage");
    assert!((1..20).contains(&shown) && (shown as f64 - at / 40.0 * 100.0).abs() < 8.0, "{shown}% at {at} s");
    drop(h);

    // To the end, and it says so.
    let mut h = Hand::new(&dir, disk(&dir.join("media"), 2_000 * MB, Arc::default()));
    let key = crate::shelf::unhex(&{
        let (a, b) = channel();
        h.until("it's loaded", |h| h.app.status().now.is_none());
        h.app.handle(Msg::Control("books".into(), a));
        let v: Value = serde_json::from_str(&b.recv().unwrap()).unwrap();
        v[0]["id"].as_str().unwrap().to_string()
    });
    let again = key.clone().unwrap();
    h.app.handle(Msg::Open(key.unwrap()));
    h.settle();
    assert!(h.find(&Tap::Exit).is_some() && h.find(&Tap::Back).is_none(), "not the rest, even while it opens");
    h.until("it carries on", |h| h.app.status().at > 1.0);
    // Only the player, and its own pages lead back to it.
    h.until("the player", |h| h.find(&Tap::PlayPause).is_some());
    h.shot("alone");
    let alone =
        |h: &Hand| h.find(&Tap::Exit).is_some() && h.find(&Tap::Back).is_none() && h.find(&Tap::Tab(0)).is_none();
    assert!(alone(&h));
    h.tap(Tap::Chapters);
    h.tap(Tap::Back);
    h.until("the player again", |h| alone(h));
    // Left playing, and then the app itself is opened: all of it.
    h.tap(Tap::Exit);
    h.tap(Tap::Button(0));
    assert!(h.app.hidden && !h.app.status().paused);
    h.app.handle(Msg::Show);
    h.until("the whole app", |h| h.find(&Tap::Tab(0)).is_some() && h.find(&Tap::NowPlaying).is_some());
    // The cover again, while it plays.
    h.app.handle(Msg::Open(again));
    h.until("only the player", |h| alone(h));
    h.app.seek_for_test(37.0);
    h.until("it ends", |_| *percent.lock().unwrap() == Some(100));
    h.until("it says so", |h| h.app.status().now.is_none());
    h.settle();
    h.shot("over");
    assert!(alone(&h) && h.find(&Tap::PlayPause).is_none());
    h.tap(Tap::Exit);
    assert!(h.app.quit);
}

#[test]
fn an_earlier_choice_of_home_screen_books_is_kept() {
    use crate::config::{Config, Home};
    let dir = scratch("oldhome");
    std::fs::create_dir_all(&dir).unwrap();
    for (was, now) in [("Off", Home::Kept), ("Started", Home::Started), ("Kept", Home::Kept)] {
        std::fs::write(dir.join("settings.json"), format!("{{\"home\":\"{was}\"}}")).unwrap();
        let mut c = Config::load(&dir).ok().unwrap();
        assert_eq!(c.home, now);
        // And "None" stays none from here on.
        c.home = Home::Off;
        c.save().unwrap();
        assert_eq!(Config::load(&dir).ok().unwrap().home, Home::Off);
    }
}

#[test]
fn a_cover_whose_book_is_gone_leads_to_the_whole_app() {
    let dir = scratch("gone");
    let (f, _) = shelf_server(&dir.join("server"));
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let note = format!("type=audiobookshelf\naddress={}\nuser=Me\npassword=p@ss\n", f.url);
    std::fs::write(dir.join("media/add-server.txt"), note).unwrap();
    let mut h = Hand::new(&dir, disk(&dir.join("media"), 2_000 * MB, Arc::default()));
    h.until("it asks about encryption", |h| h.find(&Tap::Button(1)).is_some());
    h.tap(Tap::Button(0));
    h.tap(Tap::Dismiss);
    h.until("the book is there", |h| h.find(&Tap::Item(100)).is_some());
    let (a, b) = channel();
    h.tap(Tap::Item(100));
    h.tap(Tap::Play);
    h.until("it plays", |h| h.app.status().at > 1.0);
    h.app.handle(Msg::Control("books".into(), a));
    let v: Value = serde_json::from_str(&b.recv().unwrap()).unwrap();
    let key = crate::shelf::unhex(v[0]["id"].as_str().unwrap()).unwrap();
    h.app.handle(Msg::Quit);
    h.app.finish(&h.rx);
    drop(h);
    // Nobody answers at that address any more.
    let file = dir.join("data/settings.json");
    let was = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, was.replace(&f.url, "http://127.0.0.1:1")).unwrap();
    let mut h = Hand::new(&dir, disk(&dir.join("media"), 2_000 * MB, Arc::default()));
    h.app.handle(Msg::Open(key));
    h.until("the whole app, and why", |h| h.find(&Tap::Tab(0)).is_some() && h.find(&Tap::Dismiss).is_some());
}
