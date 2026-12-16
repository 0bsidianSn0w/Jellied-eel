//! Plays a book or album from beginning to end, on its own thread.

use crate::servers::{Detail, Item, Report};
use crate::sound::*;
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the place is told to the server and written down.
const REPORT: Duration = Duration::from_secs(20);

pub struct Job {
    pub item: Item,
    pub detail: Detail,
    /// Seconds into the whole thing.
    pub at: f64,
    /// Opens a track, some seconds in if it can. Gives how far in it really starts.
    pub open: Box<dyn Fn(usize, f64) -> Result<Decoder, String> + Send>,
}

pub enum Cmd {
    Load(Box<Job>),
    Toggle,
    Pause,
    To(f64),
    By(f64),
    Chapter(i32),
    Speed(f32),
    Volume(f32),
    Sleep(Sleep),
    Stop,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Sleep {
    #[default]
    Off,
    At(Instant),
    Chapter,
}

#[derive(Clone, Debug)]
pub enum Event {
    /// Something the screen shows has changed.
    Changed,
    /// A second or so has gone by. True once in ten, for things that show it less exactly.
    Moved(bool),
    Place(Item, Detail, f64, Report),
    Trouble(String),
    Ended,
}

#[derive(Clone, Default)]
pub struct Status {
    pub now: Option<(Item, Arc<Detail>)>,
    pub at: f64,
    pub paused: bool,
    pub speed: f32,
    pub volume: f32,
    pub sleep: Sleep,
}

impl Status {
    /// The chapter or song being played, and where it starts and ends.
    pub fn part(&self) -> Option<(usize, String, f64, f64)> {
        let (item, d) = self.now.as_ref()?;
        Some(part(item, d, self.at))
    }
}

/// Chapters for a book that has them, songs for an album.
pub fn parts(d: &Detail) -> Vec<(String, f64)> {
    if d.chapters.is_empty() {
        d.tracks.iter().map(|t| (t.title.clone(), t.start)).collect()
    } else {
        d.chapters.iter().map(|c| (c.title.clone(), c.start)).collect()
    }
}

pub fn length(item: &Item, d: &Detail) -> f64 {
    d.tracks.last().map(|t| t.start + t.secs).filter(|s| *s > 0.0).unwrap_or(item.secs)
}

fn part(item: &Item, d: &Detail, at: f64) -> (usize, String, f64, f64) {
    let p = parts(d);
    let i = p.iter().rposition(|x| x.1 <= at + 0.05).unwrap_or(0);
    let end = p.get(i + 1).map_or(length(item, d), |x| x.1);
    let (name, start) = p.get(i).cloned().unwrap_or_default();
    (i, name, start, end)
}

/// Where the sound goes: a program that reads it from its standard input.
pub struct Sink(Child, Arc<Cut>);

/// Ends the sound at once. Amazon's mixer takes sound in gulps of a second or more, and a
/// command would otherwise wait for the next one.
#[derive(Default)]
pub struct Cut {
    /// The process that is playing.
    child: Mutex<Option<i32>>,
    meant: AtomicBool,
}

impl Cut {
    fn now(&self) {
        if let Some(p) = *self.child.lock().unwrap() {
            self.meant.store(true, Ordering::SeqCst);
            // SAFETY: a plain kill. The lock is held, and the process isn't reaped until after
            // it has been taken out of here, so the number can't belong to anyone else.
            unsafe { libc::kill(p, libc::SIGKILL) };
        }
    }
}

impl Sink {
    pub fn start(cmd: &[String], cut: &Arc<Cut>) -> Result<Sink, String> {
        let (name, args) = cmd.split_first().ok_or("This Kindle has no way to play sound.")?;
        let c = Command::new(name).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().map_err(|_| "The sound output won't start.".to_string())?;
        #[cfg(target_os = "linux")]
        if let Some(i) = &c.stdin {
            use std::os::fd::AsRawFd;
            // A short pipe, so that the place shown is the place heard.
            // SAFETY: a plain fcntl on a descriptor we own.
            unsafe { libc::fcntl(i.as_raw_fd(), libc::F_SETPIPE_SZ, 16384) };
        }
        *cut.child.lock().unwrap() = Some(c.id() as i32);
        Ok(Sink(c, cut.clone()))
    }

    fn write(&mut self, s: &[Frame], volume: f32) -> Result<(), String> {
        let mut b = Vec::with_capacity(s.len() * 4);
        for f in s {
            for v in f {
                b.extend(((v * volume * 32767.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes());
            }
        }
        self.0.stdin.as_mut().and_then(|i| i.write_all(&b).ok()).ok_or("The sound output stopped. Are your headphones still connected?".into())
    }

    /// Lets what has been sent play out.
    fn finish(mut self) {
        *self.1.child.lock().unwrap() = None;
        drop(self.0.stdin.take());
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end && matches!(self.0.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        *self.1.child.lock().unwrap() = None;
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(Clone)]
pub struct Player {
    tx: Sender<Cmd>,
    pub status: Arc<Mutex<Status>>,
    /// Shared with streams, so that a stalled one gives way to the next command.
    pub poke: Arc<AtomicBool>,
    cut: Arc<Cut>,
}

impl Player {
    pub fn start(sink: Vec<String>, speed: f32, volume: f32, events: Sender<Event>) -> Player {
        let (tx, rx) = channel();
        let status = Arc::new(Mutex::new(Status { speed, volume, paused: true, ..Default::default() }));
        let poke = Arc::new(AtomicBool::new(false));
        let p = Player { tx, status: status.clone(), poke: poke.clone(), cut: Arc::default() };
        let cut = p.cut.clone();
        std::thread::spawn(move || {
            Run { rx, sink_cmd: sink, status, poke, cut, events, job: None, dec: None, sink: None, stretch: Stretch::new(speed), track: 0, told: Instant::now(), shown: (0, 0), moved: Instant::now(), failed_at: None }.run()
        });
        p
    }

    pub fn send(&self, c: Cmd) {
        self.poke.store(true, Ordering::SeqCst);
        // Before it's sent, so that this can't end the sound that the command starts.
        if matches!(c, Cmd::Load(_) | Cmd::Pause | Cmd::To(_) | Cmd::By(_) | Cmd::Chapter(_) | Cmd::Stop) {
            self.cut.now();
        }
        let _ = self.tx.send(c);
    }

    pub fn now(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
}

struct Run {
    rx: Receiver<Cmd>,
    sink_cmd: Vec<String>,
    status: Arc<Mutex<Status>>,
    poke: Arc<AtomicBool>,
    cut: Arc<Cut>,
    events: Sender<Event>,
    job: Option<(Box<Job>, Arc<Detail>)>,
    dec: Option<Decoder>,
    sink: Option<Sink>,
    stretch: Stretch,
    track: usize,
    told: Instant,
    /// The part and the second last told to the screen, and when.
    shown: (usize, u64),
    moved: Instant,
    /// Where the last failure was, so that the same one isn't retried for ever.
    failed_at: Option<f64>,
}

impl Run {
    fn run(mut self) {
        loop {
            let playing = self.job.is_some() && !self.status.lock().unwrap().paused;
            let next = if playing {
                // Cleared before looking, so that a command sent after this is never missed.
                self.poke.store(false, Ordering::SeqCst);
                self.rx.try_recv().map_err(|e| e == std::sync::mpsc::TryRecvError::Disconnected)
            } else {
                self.rx.recv_timeout(Duration::from_secs(3600)).map_err(|e| e == RecvTimeoutError::Disconnected)
            };
            match next {
                Ok(c) => self.command(c),
                Err(true) => return,
                Err(false) if playing => {
                    if let Err(e) = self.step() {
                        // Interrupted on purpose: the next command says what to do.
                        self.dec = None;
                        if self.poke.load(Ordering::SeqCst) {
                            continue;
                        }
                        // Opening it again gets past an expired sign-in or a long gap in
                        // the Wi-Fi. Failing twice in one place is final.
                        let at = self.at();
                        if self.sink.is_some() && self.failed_at != Some(at) {
                            self.failed_at = Some(at);
                            continue;
                        }
                        self.pause();
                        let _ = self.events.send(Event::Trouble(e));
                    }
                }
                Err(false) => {}
            }
        }
    }

    fn at(&self) -> f64 {
        self.status.lock().unwrap().at
    }

    fn tell(&mut self, r: Report) {
        self.told = Instant::now();
        if let Some((j, d)) = &self.job {
            let _ = self.events.send(Event::Place(j.item.clone(), (**d).clone(), self.at(), r));
        }
    }

    fn pause(&mut self) {
        self.status.lock().unwrap().paused = true;
        // Sound already on its way is thrown away, so the pause is at once.
        self.sink = None;
        self.tell(Report::Paused);
        let _ = self.events.send(Event::Changed);
    }

    fn jump(&mut self, to: f64) {
        let Some((j, d)) = &self.job else { return };
        let to = to.clamp(0.0, (length(&j.item, d) - 1.0).max(0.0));
        self.status.lock().unwrap().at = to;
        self.dec = None;
        self.sink = None;
        let _ = self.events.send(Event::Changed);
    }

    fn command(&mut self, c: Cmd) {
        self.cut.meant.store(false, Ordering::SeqCst);
        match c {
            Cmd::Load(j) => {
                self.halt();
                let d = Arc::new(j.detail.clone());
                {
                    let mut s = self.status.lock().unwrap();
                    s.now = Some((j.item.clone(), d.clone()));
                    s.paused = false;
                }
                let at = j.at;
                self.job = Some((j, d));
                self.jump(at);
                self.tell(Report::Started);
            }
            Cmd::Toggle => {
                let paused = self.status.lock().unwrap().paused;
                if self.job.is_none() {
                } else if paused {
                    // A little is repeated, to pick up the thread.
                    self.jump(self.at() - 2.0);
                    self.status.lock().unwrap().paused = false;
                    self.tell(Report::Going);
                    let _ = self.events.send(Event::Changed);
                } else {
                    self.pause();
                }
            }
            Cmd::Pause if !self.status.lock().unwrap().paused => self.pause(),
            Cmd::Pause => {}
            Cmd::To(t) => self.jump(t),
            Cmd::By(t) => self.jump(self.at() + t),
            Cmd::Chapter(by) => {
                let Some((j, d)) = &self.job else { return };
                let (i, _, start, _) = part(&j.item, d, self.at());
                let p = parts(d);
                // Back goes to the start of this one first, as on any player.
                let to = if by < 0 && self.at() - start > 4.0 { i as i32 } else { i as i32 + by };
                if let Some(x) = p.get(to.max(0) as usize) {
                    self.jump(x.1);
                }
            }
            Cmd::Speed(v) => {
                self.status.lock().unwrap().speed = v;
                self.stretch = Stretch::new(v);
                let _ = self.events.send(Event::Changed);
            }
            Cmd::Volume(v) => {
                self.status.lock().unwrap().volume = v.clamp(0.0, 1.0);
                let _ = self.events.send(Event::Changed);
            }
            Cmd::Sleep(s) => {
                self.status.lock().unwrap().sleep = s;
                let _ = self.events.send(Event::Changed);
            }
            Cmd::Stop => {
                self.halt();
                let _ = self.events.send(Event::Changed);
            }
        }
    }

    fn halt(&mut self) {
        if self.job.is_some() {
            self.tell(Report::Stopped);
        }
        self.job = None;
        self.dec = None;
        self.sink = None;
        let mut s = self.status.lock().unwrap();
        s.now = None;
        s.paused = true;
        s.at = 0.0;
    }

    /// Decodes and plays a fraction of a second.
    fn step(&mut self) -> Result<(), String> {
        let Some((j, d)) = &self.job else { return Ok(()) };
        if self.dec.is_none() {
            let (n, inside) = d.find(self.at());
            let dec = (j.open)(n, inside)?;
            self.track = n;
            let speed = self.status.lock().unwrap().speed;
            self.stretch = Stretch::new(speed);
            self.dec = Some(dec);
        }
        let Some(sound) = self.dec.as_mut().unwrap().next()? else {
            return self.next_track();
        };
        let secs = sound.len() as f64 / RATE as f64;
        let out = self.stretch.run(sound);
        if self.sink.is_none() {
            self.sink = Some(Sink::start(&self.sink_cmd, &self.cut)?);
        }
        let volume = self.status.lock().unwrap().volume;
        for piece in out.chunks(4096) {
            if let Err(e) = self.sink.as_mut().unwrap().write(piece, volume) {
                self.sink = None;
                if self.cut.meant.swap(false, Ordering::SeqCst) {
                    self.poke.store(true, Ordering::SeqCst);
                    return Err(e);
                }
                // Not an interruption, whatever else has been asked for.
                self.poke.store(false, Ordering::SeqCst);
                return Err(e);
            }
        }
        let (sleep, at) = {
            let mut s = self.status.lock().unwrap();
            let before = s.part().map(|p| p.0);
            s.at += secs;
            let ended = s.part().map(|p| p.0) != before;
            let sleep = match s.sleep {
                Sleep::At(t) => Instant::now() >= t,
                Sleep::Chapter => ended,
                Sleep::Off => false,
            };
            if sleep {
                s.sleep = Sleep::Off;
            }
            (sleep, s.at)
        };
        if sleep {
            self.pause();
        }
        let part = self.status.lock().unwrap().part().map_or(0, |p| p.0);
        if part != self.shown.0 {
            let _ = self.events.send(Event::Changed);
        } else if at as u64 != self.shown.1 && self.moved.elapsed() >= Duration::from_millis(950) {
            self.moved = Instant::now();
            let _ = self.events.send(Event::Moved(at as u64 / 10 != self.shown.1 / 10));
        } else {
            return self.report();
        }
        self.shown = (part, at as u64);
        self.report()
    }

    fn report(&mut self) -> Result<(), String> {
        if self.told.elapsed() >= REPORT {
            self.tell(Report::Going);
        }
        Ok(())
    }

    fn next_track(&mut self) -> Result<(), String> {
        let Some((_, d)) = &self.job else { return Ok(()) };
        let next = self.track + 1;
        self.dec = None;
        if let Some(t) = d.tracks.get(next) {
            // The real start of the next file, whatever its length was said to be.
            self.status.lock().unwrap().at = t.start;
            return Ok(());
        }
        if let Some(s) = self.sink.take() {
            s.finish();
        }
        if let Some((j, d)) = &self.job {
            self.status.lock().unwrap().at = length(&j.item, d);
        }
        self.halt();
        let _ = self.events.send(Event::Ended);
        Ok(())
    }
}
