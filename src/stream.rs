//! Reads a file over the network as if it were on the Kindle, keeping some ahead in memory
//! so that a gap in the Wi-Fi isn't heard. Nothing is written to storage.

use crate::net::{Net, Req};
use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Several minutes of most books; kept small because some Kindles have 256 MB in all.
const AHEAD: usize = 6 << 20;
const BEHIND: usize = 512 << 10;
/// How far ahead it is quicker to wait than to ask again.
const WAIT: u64 = 256 << 10;
const TRIES: u32 = 6;

#[derive(Default)]
struct Buf {
    data: VecDeque<u8>,
    /// Place in the file of the first byte held.
    start: u64,
    /// Goes up when the reader wants to be somewhere else.
    turn: u64,
    total: Option<u64>,
    ended: bool,
    error: Option<String>,
    closed: bool,
}

impl Buf {
    fn end(&self) -> u64 {
        self.start + self.data.len() as u64
    }
}

pub struct Stream {
    shared: Arc<(Mutex<Buf>, Condvar)>,
    pos: u64,
    total: Option<u64>,
    /// Set when the listener wants something else, so that a stalled read gives up.
    poke: Arc<AtomicBool>,
}

impl Stream {
    pub fn open(net: Net, req: Req, poke: Arc<AtomicBool>) -> Result<Stream, String> {
        let shared = Arc::new((Mutex::new(Buf::default()), Condvar::new()));
        let s = shared.clone();
        std::thread::spawn(move || pump(&s, &net, &req));
        // Wait for the first byte, so that a refusal is reported here and in full.
        let mut b = shared.0.lock().unwrap();
        while b.data.is_empty() && !b.ended && b.error.is_none() {
            b = shared.1.wait_timeout(b, Duration::from_millis(200)).unwrap().0;
            if poke.load(Ordering::Relaxed) {
                b.closed = true;
                return Err("Stopped.".into());
            }
        }
        if let Some(e) = b.error.clone() {
            return Err(e);
        }
        let total = b.total;
        drop(b);
        Ok(Stream { shared, pos: 0, total, poke })
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().closed = true;
        self.shared.1.notify_all();
    }
}

fn pump(shared: &(Mutex<Buf>, Condvar), net: &Net, req: &Req) {
    let (lock, bell) = shared;
    let mut tries = 0;
    'open: loop {
        let (from, turn) = {
            let mut b = lock.lock().unwrap();
            // Nothing more to fetch until the reader goes somewhere else.
            while (b.ended || b.error.is_some()) && !b.closed {
                b = bell.wait(b).unwrap();
            }
            if b.closed {
                return;
            }
            (b.end(), b.turn)
        };
        let fail = |tries: &mut u32, e: String| {
            *tries += 1;
            let mut b = lock.lock().unwrap();
            if *tries >= TRIES || e == crate::net::SIGNED_OUT || b.total.is_none() && b.data.is_empty() {
                b.error = Some(e);
                *tries = 0;
                bell.notify_all();
            } else {
                // Waits longer each time, but wakes at once if the stream is closed.
                let _ =
                    bell.wait_timeout_while(b, Duration::from_millis(400 << *tries), |b| !b.closed && b.turn == turn);
            }
        };
        let mut src = match net.open(req, from) {
            Ok(s) => s,
            Err(e) => {
                fail(&mut tries, e);
                continue;
            }
        };
        // A server that can't start partway sends it all; step over what isn't wanted.
        if src.from < from
            && io::copy(&mut (&mut src.body).take(from - src.from), &mut io::sink()).unwrap_or(0) < from - src.from
        {
            fail(&mut tries, "The connection dropped.".into());
            continue;
        }
        if src.total.is_some() {
            lock.lock().unwrap().total = src.total;
        }
        let mut chunk = vec![0u8; 32 << 10];
        loop {
            let got = src.body.read(&mut chunk);
            let mut b = lock.lock().unwrap();
            if b.closed {
                return;
            }
            if b.turn != turn {
                continue 'open;
            }
            match got {
                Ok(0) if b.total.is_none_or(|t| b.end() >= t) => {
                    b.ended = true;
                    bell.notify_all();
                    continue 'open;
                }
                Ok(0) | Err(_) => {
                    drop(b);
                    fail(&mut tries, "The connection dropped.".into());
                    continue 'open;
                }
                Ok(n) => {
                    tries = 0;
                    b.data.extend(&chunk[..n]);
                    bell.notify_all();
                }
            }
            while b.data.len() >= AHEAD + BEHIND && !b.closed && b.turn == turn {
                b = bell.wait(b).unwrap();
            }
        }
    }
}

impl Read for Stream {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.total.is_some_and(|t| self.pos >= t) {
            return Ok(0);
        }
        let (lock, bell) = &*self.shared;
        let mut b = lock.lock().unwrap();
        loop {
            if self.pos < b.start || self.pos > b.end() + WAIT || (self.pos > b.end() && b.ended) {
                b.data.clear();
                b.start = self.pos;
                b.turn += 1;
                b.ended = false;
                b.error = None;
                bell.notify_all();
            }
            if self.pos < b.end() {
                let at = (self.pos - b.start) as usize;
                let (x, y) = b.data.as_slices();
                let from = if at < x.len() { &x[at..] } else { &y[at - x.len()..] };
                let n = from.len().min(out.len());
                out[..n].copy_from_slice(&from[..n]);
                self.pos += n as u64;
                let old = (self.pos - b.start) as usize;
                if old > BEHIND + (64 << 10) {
                    b.data.drain(..old - BEHIND);
                    b.start += (old - BEHIND) as u64;
                    bell.notify_all();
                }
                return Ok(n);
            }
            if let Some(e) = &b.error {
                return Err(io::Error::other(e.clone()));
            }
            if b.ended {
                return Ok(0);
            }
            if self.poke.load(Ordering::Relaxed) {
                return Err(io::Error::other("poked"));
            }
            b = bell.wait_timeout(b, Duration::from_millis(100)).unwrap().0;
        }
    }
}

impl Seek for Stream {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::Current(n) => self.pos as i128 + n as i128,
            SeekFrom::End(n) => {
                self.total.ok_or_else(|| io::Error::other("the length isn't known"))? as i128 + n as i128
            }
        };
        self.pos = u64::try_from(p).map_err(|_| io::Error::other("before the start"))?;
        Ok(self.pos)
    }
}

impl symphonia::core::io::MediaSource for Stream {
    fn is_seekable(&self) -> bool {
        self.total.is_some()
    }

    fn byte_len(&self) -> Option<u64> {
        self.total
    }
}
