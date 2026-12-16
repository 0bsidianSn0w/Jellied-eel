//! Sound.

use super::*;

/// A file with a tone that goes up 100 Hz every ten seconds, so any place can be recognised.
pub fn tones(dir: &Path, name: &str, opts: &str, secs: u32) -> Vec<u8> {
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join(name);
    let src = format!("aevalsrc='0.4*sin(2*PI*(300+100*floor(t/10))*t)':s=44100:d={secs}");
    let o = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &src])
        .args(opts.split_whitespace())
        .arg(&f)
        .output()
        .expect("ffmpeg is needed for this test");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    std::fs::read(f).unwrap()
}

/// The pitch of some sound, from how often it crosses zero.
pub fn pitch(s: &[Frame]) -> f64 {
    let n = s.windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0).count();
    n as f64 * RATE as f64 / s.len() as f64
}

pub fn take(d: &mut Decoder, secs: f64) -> Vec<Frame> {
    let mut v = Vec::new();
    while v.len() < (secs * RATE as f64) as usize {
        match d.next().unwrap() {
            Some(s) => v.extend(s),
            None => break,
        }
    }
    v
}

pub fn stream(url: &str) -> Result<Stream, String> {
    Stream::open(
        Net::new(&Trust::default()),
        Req { url: url.into(), headers: vec![] },
        Arc::new(AtomicBool::new(false)),
    )
}

#[test]
fn plays_every_format_over_the_network_and_seeks() {
    let dir = scratch("formats");
    for (name, opts) in [
        ("a.mp3", "-b:a 64k -ac 1 -ar 22050"),
        ("b.mp3", "-q:a 4 -ar 48000"),
        // The index is at the end, as many books have it.
        ("c.m4a", "-c:a aac -b:a 64k"),
        ("d.m4a", "-c:a aac -ar 32000 -movflags +faststart"),
        ("e.flac", "-ar 48000"),
        ("f.ogg", "-c:a libvorbis"),
        ("g.wav", ""),
    ] {
        let data = tones(&dir, name, opts, 60);
        let f = fake(move |_| Answer::File(data.clone()));
        let mut d = Decoder::open(Box::new(stream(&f.url).unwrap()), name.rsplit('.').next().unwrap())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let p = pitch(&take(&mut d, 2.0)[8820..]);
        assert!((p - 300.0).abs() < 6.0, "{name} starts at {p} Hz");
        // Forwards, then back.
        for (to, hz) in [(44.0, 700.0), (13.0, 400.0)] {
            d.seek(to).unwrap_or_else(|e| panic!("{name}: {e}"));
            let p = pitch(&take(&mut d, 3.0)[8820..]);
            assert!((p - hz).abs() < 8.0, "{name} at {to}s is {p} Hz, not {hz}");
        }
        // And all of it is there: nothing lost, nothing added.
        d.seek(0.0).unwrap();
        let all = take(&mut d, 1e6).len() as f64 / RATE as f64;
        assert!((all - 60.0).abs() < 0.15, "{name} lasted {all} s");
    }
}

#[test]
fn a_dropped_connection_is_not_heard() {
    let data = tones(&scratch("drops"), "a.mp3", "-b:a 128k", 60);
    let len = data.len();
    let f = fake(move |_| Answer::Cut(data.clone(), 200_000));
    let mut d = Decoder::open(Box::new(stream(&f.url).unwrap()), "mp3").unwrap();
    let all = take(&mut d, 1e6).len() as f64 / RATE as f64;
    assert!((all - 60.0).abs() < 0.15, "{all}");
    assert!(f.log.lock().unwrap().len() >= len / 200_000);
}

#[test]
fn says_when_a_file_is_no_good() {
    let opus = tones(&scratch("opus"), "a.opus", "-c:a libopus", 5);
    let f = fake(move |a| if a.path == "/gone" { Answer::Status(404) } else { Answer::File(opus.clone()) });
    assert_eq!(Decoder::open(Box::new(stream(&f.url).unwrap()), "opus").err().unwrap(), UNKNOWN);
    assert!(stream(&format!("{}/gone", f.url)).err().unwrap().contains("any more"));
}

#[test]
fn speed_changes_length_but_not_pitch() {
    let tone: Vec<Frame> =
        (0..RATE * 10).map(|i| [(i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.5; 2]).collect();
    for speed in [0.7f32, 1.25, 1.5, 2.0, 3.0] {
        let mut s = Stretch::new(speed);
        let out: Vec<Frame> = tone.chunks(1152).flat_map(|c| s.run(c.to_vec())).collect();
        let want = 10.0 / speed as f64;
        let got = out.len() as f64 / RATE as f64;
        assert!((got - want).abs() < 0.12, "{speed}x: {got} s, not {want}");
        assert!((pitch(&out) - 440.0).abs() < 5.0, "{speed}x: {} Hz", pitch(&out));
        // No clicks: a 440 Hz tone at half volume can't move further than this in one step.
        let jump = out.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.06, "{speed}x jumps by {jump}");
    }
}

#[test]
fn resampling_keeps_time_and_pitch() {
    for rate in [8000, 11025, 16000, 22050, 24000, 32000, 48000, 96000] {
        let mut r = Resample::new(rate);
        let tone: Vec<Frame> =
            (0..rate * 5).map(|i| [(i as f32 * 1000.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5; 2]).collect();
        let out: Vec<Frame> = tone.chunks(1000).flat_map(|c| r.run(c.to_vec())).collect();
        assert!((out.len() as i64 - RATE as i64 * 5).abs() < 200, "{rate}: {}", out.len());
        assert!((pitch(&out) - 1000.0).abs() < 2.0, "{rate}: {} Hz", pitch(&out));
        let peak = out[2000..].iter().map(|f| f[0].abs()).fold(0.0, f32::max);
        assert!((peak - 0.5).abs() < 0.01, "{rate}: peak {peak}");
    }
}

pub fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Two files of 20 seconds with chapters that don't line up with them.
pub fn two_files(dir: &Path) -> Job {
    tones(dir, "0.mp3", "-b:a 64k", 20);
    tones(dir, "1.mp3", "-b:a 64k", 20);
    let mut d = detail(&[1, 1]);
    for (n, t) in d.tracks.iter_mut().enumerate() {
        (t.secs, t.start) = (20.0, n as f64 * 20.0);
    }
    d.chapters = [0.0, 15.0, 30.0].iter().map(|&start| Chapter { title: format!("C{start}"), start }).collect();
    let dir = dir.to_path_buf();
    let open = move |n: usize, at: f64| {
        let mut d = Decoder::open(Box::new(std::fs::File::open(dir.join(format!("{n}.mp3"))).unwrap()), "mp3")?;
        d.seek(at)?;
        Ok(d)
    };
    Job { item: item("b"), detail: d, at: 0.0, open: Box::new(open) }
}

#[test]
fn plays_through_files_and_reports_the_place() {
    let dir = scratch("through");
    let job = two_files(&dir);
    let out = dir.join("out.raw");
    let (tx, rx) = std::sync::mpsc::channel();
    // As fast as it can be written, so the whole "book" takes a moment.
    let p = Player::start(vec!["sh".into(), "-c".into(), format!("cat >> {}", out.display())], 1.0, 1.0, tx);
    p.send(Cmd::Load(Box::new(job)));
    let mut seen = Vec::new();
    loop {
        match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::Ended => break,
            Event::Place(_, _, at, r) => seen.push((r, at)),
            Event::Trouble(e) => panic!("{e}"),
            Event::Changed | Event::Moved(_) => {}
        }
    }
    assert_eq!(seen[0], (Report::Started, 0.0));
    assert_eq!(*seen.last().unwrap(), (Report::Stopped, 40.0));
    let secs = std::fs::metadata(&out).unwrap().len() as f64 / 4.0 / RATE as f64;
    assert!((secs - 40.0).abs() < 0.2, "{secs} s came out");
    assert!(p.now().now.is_none());
}

#[test]
fn player_controls() {
    let dir = scratch("controls");
    let job = two_files(&dir);
    let (tx, rx) = std::sync::mpsc::channel();
    // Reads at about the speed a real output would.
    let slow = "import sys,time\nwhile sys.stdin.buffer.read(17640): time.sleep(.1)";
    let p = Player::start(vec!["python3".into(), "-Ic".into(), slow.into()], 1.0, 0.5, tx);
    p.send(Cmd::Load(Box::new(job)));
    until("it plays", || p.now().at > 0.2);
    p.send(Cmd::Toggle);
    until("it pauses", || p.now().paused);
    let at = p.now().at;
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(p.now().at, at, "paused means paused");
    p.send(Cmd::Chapter(1));
    until("the next chapter", || p.now().at == 15.0);
    p.send(Cmd::By(-30.0));
    until("not before the start", || p.now().at == 0.0);
    p.send(Cmd::To(24.0));
    p.send(Cmd::Toggle);
    until("it goes on in the second file", || !p.now().paused && p.now().at > 22.1);
    assert_eq!(p.now().part().unwrap().1, "C15");
    // Going back well into a chapter goes to its start.
    p.send(Cmd::Chapter(-1));
    until("back to the start of this one", || (15.0..16.5).contains(&p.now().at));
    // Sleeping at the end of the chapter.
    p.send(Cmd::Sleep(Sleep::Parts(1)));
    p.send(Cmd::To(29.5));
    until("it stops at the end of the chapter", || p.now().paused);
    assert!((29.9..30.3).contains(&p.now().at), "{}", p.now().at);
    assert_eq!(p.now().sleep, Sleep::Off);
    assert!(!rx.try_iter().any(|e| matches!(e, Event::Trouble(_))));
}

#[test]
fn sleeps_after_songs() {
    let dir = scratch("songs");
    let mut job = two_files(&dir);
    // Each file is a song, and is said to be longer than it is.
    job.detail.chapters.clear();
    for (n, t) in job.detail.tracks.iter_mut().enumerate() {
        (t.secs, t.start) = (21.0, n as f64 * 21.0);
    }
    let (tx, _rx) = std::sync::mpsc::channel();
    let slow = "import sys,time\nwhile sys.stdin.buffer.read(17640): time.sleep(.02)";
    let p = Player::start(vec!["python3".into(), "-Ic".into(), slow.into()], 1.0, 0.5, tx);
    p.send(Cmd::Load(Box::new(job)));
    until("it plays", || p.now().at > 0.2);
    p.send(Cmd::Sleep(Sleep::Parts(1)));
    p.send(Cmd::To(18.0));
    until("it stops after the song", || p.now().paused);
    assert_eq!((p.now().at, p.now().sleep), (21.0, Sleep::Off));
    // More songs than are left: the end of the album, and then it's forgotten.
    p.send(Cmd::Sleep(Sleep::Parts(3)));
    p.send(Cmd::To(38.0));
    p.send(Cmd::Toggle);
    until("the album ends", || p.now().now.is_none());
    assert_eq!(p.now().sleep, Sleep::Off);
}

#[test]
fn pausing_does_not_wait_for_a_slow_output() {
    let dir = scratch("gulps");
    let job = two_files(&dir);
    let gulps = "import sys,time\nwhile sys.stdin.buffer.read(400000): time.sleep(2)";
    let (tx, rx) = channel();
    let p = Player::start(vec!["python3".into(), "-Ic".into(), gulps.into()], 1.0, 1.0, tx);
    p.send(Cmd::Load(Box::new(job)));
    until("it plays", || p.now().at > 2.0);
    std::thread::sleep(Duration::from_millis(300));
    for _ in 0..3 {
        let t = Instant::now();
        p.send(Cmd::Pause);
        until("it pauses", || p.now().paused);
        assert!(t.elapsed() < Duration::from_millis(400), "{:?}", t.elapsed());
        let at = p.now().at;
        p.send(Cmd::Toggle);
        until("it plays again", || !p.now().paused && p.now().at > at - 1.9);
    }
    p.send(Cmd::Chapter(1));
    until("the next chapter", || p.now().at >= 15.0);
    assert!(!rx.try_iter().any(|e| matches!(e, Event::Trouble(_))), "cutting it off isn't a fault");
}

#[test]
fn a_command_with_nowhere_to_go_does_not_stop_the_sound() {
    let job = two_files(&scratch("nowhere"));
    let (tx, rx) = channel();
    let p = Player::start(
        vec![
            "python3".into(),
            "-Ic".into(),
            "import sys,time\nwhile sys.stdin.buffer.read(17640): time.sleep(0.02)".into(),
        ],
        1.0,
        1.0,
        tx,
    );
    p.send(Cmd::Load(Box::new(job)));
    until("it plays", || p.now().at > 1.0);
    p.send(Cmd::To(31.0));
    until("the last chapter", || p.now().at > 31.5);
    for _ in 0..3 {
        // There's no chapter after the last one.
        p.send(Cmd::Chapter(1));
        p.send(Cmd::Volume(0.5));
        let at = p.now().at;
        until("it goes on", || p.now().at > at + 0.2);
    }
    assert!(!p.now().paused && !rx.try_iter().any(|e| matches!(e, Event::Trouble(_))));
}

#[test]
fn an_output_that_dies_once_is_started_again() {
    let dir = scratch("once");
    let job = two_files(&dir);
    let once = format!("import os,sys,time\nd={:?}\nif not os.path.exists(d):\n    open(d,'w'); sys.stdin.buffer.read(400000); sys.exit(5)\nwhile sys.stdin.buffer.read(17640): time.sleep(0.02)", dir.join("died").display().to_string());
    let (tx, rx) = channel();
    let p = Player::start(vec!["python3".into(), "-Ic".into(), once], 1.0, 1.0, tx);
    p.send(Cmd::Load(Box::new(job)));
    until("it gets past it", || p.now().at > 6.0);
    assert!(!rx.try_iter().any(|e| matches!(e, Event::Trouble(_))));
}

#[test]
fn a_dead_output_is_reported_not_looped() {
    let job = two_files(&scratch("dead"));
    let (tx, rx) = std::sync::mpsc::channel();
    let p = Player::start(vec!["false".into()], 1.0, 1.0, tx);
    p.send(Cmd::Load(Box::new(job)));
    until("trouble", || rx.try_iter().any(|e| matches!(e, Event::Trouble(t) if t.contains("headphones"))));
    assert!(p.now().paused);
}

#[test]
fn the_users_own_files() {
    let root = scratch("own");
    let meta = root.join("chapters.txt");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(&meta, ";FFMETADATA1\ntitle=The Book\nartist=A Writer\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=4000\ntitle=Dawn\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=4000\nEND=9000\ntitle=Noon\n").unwrap();
    let o = format!("-i {} -map_metadata 1 -map 0:a -c:a aac -f mp4", meta.display());
    tones(&root, "book.m4b", &o, 9);
    for n in [10, 2, 1] {
        tones(
            &root.join("Album"),
            &format!("Track {n}.mp3"),
            "-b:a 64k -metadata album=Songs -metadata artist=Band",
            3,
        );
    }
    let books = crate::local::items(&root, Kind::Book);
    assert_eq!(books.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["The Book", "Songs"]);
    assert!((books[0].secs - 9.0).abs() < 0.1);
    let d = crate::local::detail(&books[0]).unwrap();
    assert_eq!(
        d.chapters,
        [Chapter { title: "Dawn".into(), start: 0.0 }, Chapter { title: "Noon".into(), start: 4.0 }]
    );
    let d = crate::local::detail(&books[1]).unwrap();
    let names: Vec<_> = d.tracks.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(names, ["Track 1", "Track 2", "Track 10"], "numbered as people count");
    assert!((d.tracks[2].start - 6.0).abs() < 0.2, "{}", d.tracks[2].start);
}
