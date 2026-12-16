//! The window, talked to over plain X11 so that nothing on the Kindle has to match.

use crate::app::{App, Msg, TICK};
use crate::kindle::{Kindle, LOCK};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

const SOCKET: &str = "/tmp/jellied-eel.sock";

struct Window {
    x: Arc<RustConnection>,
    win: u32,
    gc: u32,
    depth: u8,
    bits: u8,
    pad: u8,
    /// What is on the screen now, so that only what changed is sent.
    last: Vec<u8>,
    size: (u32, u32),
    shown: bool,
    bar: bool,
    /// What a window manager sends to ask a window to close.
    delete: u32,
}

/// The Kindle's window manager reads a window's title to decide what to do with it.
fn title(bar: bool) -> String {
    format!("L:A_N:application_PC:{}_ID:org.jelliedeel.player", if bar { "T" } else { "N" })
}

impl Window {
    fn open(real: bool, bar: bool) -> Result<Window, String> {
        let e = |_| "Can't open a window.".to_string();
        let (x, n) = RustConnection::connect(if std::env::var_os("DISPLAY").is_none() { Some(":0") } else { None })
            .map_err(|_| "There's no screen to show a window on.")?;
        let s = &x.setup().roots[n];
        let (depth, root) = (s.root_depth, s.root);
        let f = x
            .setup()
            .pixmap_formats
            .iter()
            .find(|f| f.depth == depth)
            .ok_or("This screen isn't one I know how to draw on.")?;
        let (bits, pad) = (f.bits_per_pixel, f.scanline_pad);
        let mut size = (s.width_in_pixels as u32, s.height_in_pixels as u32);
        if !real {
            size = std::env::var("JELLIED_EEL_SIZE")
                .ok()
                .and_then(|v| v.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))))
                .unwrap_or((600, 800));
        }
        let (win, gc) = (
            x.generate_id().map_err(|_| "Can't open a window.")?,
            x.generate_id().map_err(|_| "Can't open a window.")?,
        );
        let aux = CreateWindowAux::new().background_pixel(s.white_pixel).event_mask(
            EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::STRUCTURE_NOTIFY,
        );
        x.create_window(
            depth,
            win,
            root,
            0,
            0,
            size.0 as u16,
            size.1 as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            s.root_visual,
            &aux,
        )
        .map_err(e)?;
        x.create_gc(gc, win, &CreateGCAux::new()).map_err(e)?;
        let atom = |n: &[u8]| x.intern_atom(false, n).ok().and_then(|c| c.reply().ok()).map_or(0, |r| r.atom);
        let (protocols, delete) = (atom(b"WM_PROTOCOLS"), atom(b"WM_DELETE_WINDOW"));
        let w = Window { x: Arc::new(x), win, gc, depth, bits, pad, last: vec![], size, shown: false, bar, delete };
        w.name()?;
        if !real {
            w.x.change_property8(
                PropMode::REPLACE,
                w.win,
                AtomEnum::WM_CLASS,
                AtomEnum::STRING,
                b"jellied-eel\0jellied-eel\0",
            )
            .map_err(|_| "Can't open a window.")?;
        }
        // So that a window manager asks us to close in place of killing us.
        if protocols != 0 && delete != 0 {
            let _ = w.x.change_property32(PropMode::REPLACE, w.win, protocols, AtomEnum::ATOM, &[delete]);
        }
        Ok(w)
    }

    fn name(&self) -> Result<(), String> {
        self.x
            .change_property8(
                PropMode::REPLACE,
                self.win,
                AtomEnum::WM_NAME,
                AtomEnum::STRING,
                title(self.bar).as_bytes(),
            )
            .map_err(|_| "Can't open a window.".to_string())?;
        let _ = self.x.flush();
        Ok(())
    }

    fn set_bar(&mut self, bar: bool) {
        if bar != self.bar {
            self.bar = bar;
            let _ = self.name();
        }
    }

    fn set_shown(&mut self, on: bool) {
        if on != self.shown {
            let _ = if on { self.x.map_window(self.win) } else { self.x.unmap_window(self.win) };
            let _ = self.x.flush();
            self.shown = on;
            self.last.clear();
        }
    }

    /// Puts a frame up, in bands that cover only the lines that changed. On e-ink every
    /// touched line is a visible flicker.
    fn show(&mut self, grey: &[u8], w: usize, h: usize) {
        let full = self.last.len() != grey.len();
        let mut y = 0;
        while y < h {
            let same = |r: usize| !full && grey[r * w..(r + 1) * w] == self.last[r * w..(r + 1) * w];
            if same(y) {
                y += 1;
                continue;
            }
            let (from, mut to) = (y, y + 1);
            let mut r = y + 1;
            // Bands that are close together go as one.
            while r < h && r < to + 16 {
                if !same(r) {
                    to = r + 1;
                }
                r += 1;
            }
            y = to;
            let (mut a, mut b) = (0, w);
            if !full {
                let rows = || (from..to).map(|r| (&grey[r * w..(r + 1) * w], &self.last[r * w..(r + 1) * w]));
                a = rows().filter_map(|(n, o)| n.iter().zip(o).position(|(p, q)| p != q)).min().unwrap_or(0);
                b = rows().filter_map(|(n, o)| n.iter().zip(o).rposition(|(p, q)| p != q)).max().map_or(w, |x| x + 1);
            }
            self.put(grey, w, [a, from, b, to]);
        }
        let _ = self.x.flush();
        self.last = grey.to_vec();
    }

    fn put(&self, grey: &[u8], w: usize, [x0, y0, x1, y1]: [usize; 4]) {
        let line = ((x1 - x0) * self.bits as usize).div_ceil(self.pad as usize) * self.pad as usize / 8;
        let most = (self.x.maximum_request_bytes().min(1 << 20) - 64) / line;
        for top in (y0..y1).step_by(most.max(1)) {
            let end = (top + most.max(1)).min(y1);
            let mut data = Vec::with_capacity(line * (end - top));
            for r in top..end {
                let start = data.len();
                for &g in &grey[r * w + x0..r * w + x1] {
                    match self.bits {
                        8 => data.push(g),
                        16 => {
                            let v = ((g as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (g as u16 >> 3);
                            data.extend(v.to_ne_bytes());
                        }
                        24 => data.extend([g; 3]),
                        _ => data.extend([g, g, g, 255]),
                    }
                }
                data.resize(start + line, 0);
            }
            let _ = self.x.put_image(
                ImageFormat::Z_PIXMAP,
                self.win,
                self.gc,
                (x1 - x0) as u16,
                (end - top) as u16,
                x0 as i16,
                top as i16,
                0,
                self.depth,
                &data,
            );
        }
    }
}

/// How to start, or what to ask of one that is already running.
#[derive(Clone, PartialEq)]
pub enum Start {
    Show,
    /// Play a book, by its key.
    Open(String),
    /// Run without showing anything.
    Hidden,
}

fn connect(line: &str) -> Option<UnixStream> {
    let mut s = UnixStream::connect(SOCKET).ok()?;
    s.write_all(format!("{line}\n").as_bytes()).ok()?;
    Some(s)
}

/// Asks a running one something. `None` if there isn't one.
pub fn ask(line: &str) -> Option<String> {
    let mut s = connect(line)?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let mut r = String::new();
    s.read_to_string(&mut r).ok()?;
    Some(r)
}

/// If it's already running, brings that one back. The music never stopped.
///
/// Then it waits until that one closes or is brought back by somebody else, because the Kindle
/// puts its home screen in front as soon as whatever it launched has ended.
fn already(start: &Start) -> bool {
    let line = match start {
        Start::Show => "show".into(),
        Start::Open(k) => format!("open {}", crate::shelf::hex(k)),
        Start::Hidden => return ask("status").is_some(),
    };
    let Some(mut s) = connect(&line) else { return false };
    let _ = s.read(&mut [0]);
    true
}

/// Holds the right to be the only one running until the program ends. The socket alone isn't
/// enough: two started at the same moment would both find nobody listening.
fn only_one() -> Option<std::fs::File> {
    use std::os::fd::AsRawFd;
    let f = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(LOCK).ok()?;
    // SAFETY: a plain flock on a descriptor we own.
    (unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then_some(f)
}

/// Reads one line. Versions before this one sent no line ending, so a pause ends it too.
fn line(s: &mut UnixStream) -> String {
    let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
    let (mut v, mut b) = (vec![], [0]);
    // Others are waiting, so nobody gets to send it a letter at a time.
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end && v.len() < 4096 && matches!(s.read(&mut b), Ok(1)) && b[0] != b'\n' {
        v.push(b[0]);
    }
    String::from_utf8_lossy(&v).trim().to_string()
}

pub fn run(start: Start) -> Result<(), String> {
    let mut lock = None;
    // One that is still starting, or still closing, gets a few seconds.
    for _ in 0..100 {
        if already(&start) {
            return Ok(());
        }
        lock = only_one();
        if lock.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if lock.is_none() {
        return Err("Jellied Eel is already running, but isn't answering.".into());
    }
    let kindle = Kindle::find();
    let real = kindle.real;
    let (tx, rx) = channel();
    let mut win = Window::open(real, false)?;
    let mut app = App::new(kindle, win.size, tx.clone())?;
    win.set_bar(app.bar());
    match start {
        Start::Hidden => app.hidden = true,
        Start::Open(k) => app.handle(Msg::Open(k)),
        _ => {}
    }

    // Whoever asked last to see this is left waiting until it goes out of sight again.
    let waiting = Arc::new(Mutex::new(None::<UnixStream>));
    let _ = std::fs::remove_file(SOCKET);
    if let Ok(l) = UnixListener::bind(SOCKET) {
        // For this user and root, whatever the settings this was started with.
        let _ = std::fs::set_permissions(SOCKET, std::os::unix::fs::PermissionsExt::from_mode(0o600));
        let (t, waiting) = (tx.clone(), waiting.clone());
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let l = line(&mut s);
                let shown = match l.split_once(' ') {
                    _ if l == "show" => Some(Msg::Show),
                    _ if l == "visit" => Some(Msg::Visit),
                    Some(("open", k)) => Some(crate::shelf::unhex(k).map_or(Msg::Show, Msg::Open)),
                    _ => None,
                };
                let m = match shown {
                    Some(m) => {
                        // Replacing it lets the one before go.
                        *waiting.lock().unwrap() = Some(s);
                        m
                    }
                    None if l == "quit" => Msg::Quit,
                    None => {
                        let (a, b) = channel();
                        if t.send(Msg::Control(l, a)).is_err() {
                            return;
                        }
                        if let Ok(r) = b.recv_timeout(Duration::from_secs(4)) {
                            let _ = s.write_all(r.as_bytes());
                        }
                        continue;
                    }
                };
                if t.send(m).is_err() {
                    return;
                }
            }
        });
    }
    let t = tx.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(TICK);
        if t.send(Msg::Tick).is_err() {
            return;
        }
    });
    let (x, t, far, delete) = (win.x.clone(), tx.clone(), win.size.0 as i32 / 8, win.delete);
    std::thread::spawn(move || {
        let mut down = None;
        while let Ok(e) = x.wait_for_event() {
            let m = match e {
                Event::Expose(e) if e.count == 0 => Msg::Paint,
                Event::ConfigureNotify(c) => Msg::Size(c.width as u32, c.height as u32),
                // The Kindle's touch system sends others, which don't mean "close".
                Event::ClientMessage(c) if c.data.as_data32()[0] == delete => Msg::Quit,
                Event::ButtonPress(b) if b.detail == 1 => {
                    down = Some((b.event_x as i32, b.event_y as i32));
                    continue;
                }
                Event::ButtonPress(b) if b.detail == 4 || b.detail == 5 => {
                    Msg::Swipe(if b.detail == 5 { 1 } else { -1 })
                }
                Event::ButtonRelease(b) if b.detail == 1 => {
                    let Some((x0, y0)) = down.take() else { continue };
                    let (dx, dy) = (b.event_x as i32 - x0, b.event_y as i32 - y0);
                    match (dx.abs() > far, dy.abs() > far) {
                        (false, false) => Msg::Tap(x0 as f32, y0 as f32),
                        // Like turning a page, or like scrolling.
                        _ => Msg::Swipe(if dx.abs() > dy.abs() { -dx.signum() } else { -dy.signum() }),
                    }
                }
                _ => continue,
            };
            if t.send(m).is_err() {
                return;
            }
        }
        let _ = t.send(Msg::Quit);
    });

    win.set_shown(!app.hidden);
    let mut size = win.size;
    while !app.quit {
        let Ok(first) = rx.recv() else { break };
        // Everything that is waiting is dealt with before drawing once.
        for m in std::iter::once(first).chain(std::iter::from_fn(|| rx.try_recv().ok())).take(200) {
            match m {
                Msg::Size(w, h) if (w, h) == size => {}
                Msg::Size(w, h) => {
                    size = (w, h);
                    app.handle(Msg::Size(w, h));
                }
                // The server has lost what was there.
                Msg::Paint => {
                    win.last.clear();
                    app.handle(Msg::Paint);
                }
                // The Kindle's window manager only brings a window to the front as it opens.
                m @ (Msg::Show | Msg::Visit | Msg::Open(_)) => {
                    win.set_shown(false);
                    app.handle(m);
                }
                m => app.handle(m),
            }
        }
        win.set_bar(app.bar());
        if app.hidden && win.shown {
            win.set_shown(false);
            home(real && !app.guest);
            let_go(&waiting);
        } else if !app.hidden {
            win.set_shown(true);
        }
        if app.dirty && !app.hidden && !app.quit {
            app.draw();
            let (w, h) = (app.c.map.width() as usize, app.c.map.height() as usize);
            win.show(&app.c.grey(), w, h);
        } else if app.moved && !app.hidden && !app.quit && !app.dark() {
            app.draw_clock();
            let (w, h) = (app.c.map.width() as usize, app.c.map.height() as usize);
            win.show(&app.c.grey(), w, h);
        }
    }
    // The home screen first: the last report to the server can take a moment. If this wasn't
    // in sight, something else is, and should stay.
    let shown = win.shown;
    win.set_shown(false);
    home(real && shown && !app.guest);
    let_go(&waiting);
    app.finish(&rx);
    let _ = std::fs::remove_file(SOCKET);
    Ok(())
}

/// Tells whoever is waiting that this is out of sight.
fn let_go(w: &Mutex<Option<UnixStream>>) {
    if let Some(mut s) = w.lock().unwrap().take() {
        let _ = s.write_all(b"done");
    }
}

/// Waits for KOReader to close, shows the running one, and starts KOReader again when its
/// user is finished with it. KOReader itself starts this.
pub fn handover() -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let dir = std::env::var("KOREADER_DIR").unwrap_or_else(|_| "/mnt/us/koreader".into());
    // Its start script puts the Kindle's own screen back after it, then deletes its copy.
    let open = || {
        let running = std::fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| std::fs::read(e.path().join("cmdline")).ok());
        std::path::Path::new("/var/tmp/koreader.sh").exists()
            || running.into_iter().any(|c| c.windows(10).any(|w| w == b"reader.lua"))
    };
    let mut left = 60;
    while open() {
        left -= 1;
        if left == 0 {
            return Err("KOReader didn't close.".into());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    // The home screen that script asked for would otherwise land on top.
    std::thread::sleep(Duration::from_secs(2));
    if let Some(mut s) = connect("visit") {
        let mut r = String::new();
        let _ = s.read_to_string(&mut r);
        if r != "done" {
            // Opened from the library meanwhile, so it's no longer a visit.
            return Ok(());
        }
    }
    let e = std::process::Command::new("sh")
        .arg(format!("{dir}/koreader.sh"))
        .args(["--kual", "--asap"])
        .env_remove("LD_LIBRARY_PATH")
        .exec();
    Err(format!("KOReader won't start: {e}"))
}

fn home(real: bool) {
    if real {
        crate::kindle::home();
    }
}

/// Asks a running one to stop, for when the package is removed or replaced.
pub fn stop() {
    if connect("quit").is_some() {
        for _ in 0..50 {
            if !std::path::Path::new(SOCKET).exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
