//! Tests against a small web server of our own that plays the part of each media server.

use crate::net::*;
use crate::servers::*;
use crate::store::*;
use crate::tls::Trust;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

mod app;
mod certificates;
mod live;
mod security;
mod servers;
mod sound;
mod storage;

use crate::app::{App, Msg};
use crate::kindle::{Kindle, Out};
use crate::player::*;
use crate::screens::Tap;
use crate::sound::*;
use crate::stream::Stream;
use certificates::*;
use sound::*;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub struct Asked {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    /// The same, with the capitals as they were sent.
    pub exact: HashMap<String, String>,
    pub body: String,
}

pub enum Answer {
    Json(Value),
    File(Vec<u8>),
    /// Promises all of it but hangs up after this many bytes.
    Cut(Vec<u8>, usize),
    Status(u16),
}

pub struct Fake {
    pub url: String,
    pub log: Arc<Mutex<Vec<(String, String, String)>>>,
}

pub fn fake(f: impl Fn(&Asked) -> Answer + Send + Sync + 'static) -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let (f, seen) = (Arc::new(f), log.clone());
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let (f, seen) = (f.clone(), seen.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(c.try_clone().unwrap());
                let mut line = String::new();
                // The app tries an encrypted connection first, which isn't text.
                if r.read_line(&mut line).is_err() {
                    return;
                }
                let mut w = line.split_whitespace();
                let (method, path) = (w.next().unwrap_or("").to_string(), w.next().unwrap_or("").to_string());
                let (mut headers, mut exact) = (HashMap::new(), HashMap::new());
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                        break;
                    }
                    let (k, v) = h.split_once(':').unwrap();
                    exact.insert(k.to_string(), v.trim().to_string());
                    headers.insert(k.to_lowercase(), v.trim().to_string());
                }
                let mut body = Vec::new();
                if headers.contains_key("transfer-encoding") {
                    loop {
                        let mut size = String::new();
                        r.read_line(&mut size).unwrap();
                        let n = usize::from_str_radix(size.trim(), 16).unwrap();
                        let mut b = vec![0; n + 2];
                        r.read_exact(&mut b).unwrap();
                        if n == 0 {
                            break;
                        }
                        body.extend(&b[..n]);
                    }
                } else if let Some(n) = headers.get("content-length").and_then(|n| n.parse().ok()) {
                    body = vec![0; n];
                    r.read_exact(&mut body).unwrap();
                }
                let a = Asked { method, path, headers, exact, body: String::from_utf8_lossy(&body).into() };
                seen.lock().unwrap().push((a.method.clone(), a.path.clone(), a.body.clone()));
                let mut c = c;
                let (data, keep) = match f(&a) {
                    Answer::Status(n) => {
                        let _ = write!(c, "HTTP/1.1 {n} No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        return;
                    }
                    Answer::Json(v) => (v.to_string().into_bytes(), None),
                    Answer::File(b) => (b, None),
                    Answer::Cut(b, n) => (b, Some(n)),
                };
                let from: usize = a
                    .headers
                    .get("range")
                    .and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse().ok())
                    .unwrap_or(0);
                let rest = &data[from.min(data.len())..];
                let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
                let _ = write!(c, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", rest.len());
                let _ = c.write_all(&rest[..keep.unwrap_or(rest.len()).min(rest.len())]);
            });
        }
    });
    Fake { url, log }
}

/// Someone adding a server who has agreed to an unencrypted connection.
fn joins(brand: Brand, url: &str, password: &str) -> Join {
    Join {
        brand,
        url: url.into(),
        user: "me".into(),
        password: password.into(),
        pin: String::new(),
        quick: false,
        plain: true,
    }
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("jellied-eel-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

const MB: u64 = 1_000_000;

fn item(id: &str) -> Item {
    Item {
        server: "s1".into(),
        id: id.into(),
        kind: Kind::Book,
        title: id.into(),
        by: "A".into(),
        reader: String::new(),
        secs: 100.0,
        size: 0,
        at: 0.0,
    }
}

fn detail(sizes: &[u64]) -> Detail {
    let tracks = sizes
        .iter()
        .enumerate()
        .map(|(n, &size)| Track {
            id: format!("t{n}"),
            title: format!("T{n}"),
            by: String::new(),
            secs: 50.0,
            start: n as f64 * 50.0,
            size,
            ext: "mp3".into(),
        })
        .collect();
    Detail { tracks, ..Default::default() }
}

/// A pretend disk: `total` bytes, of which `other` are taken by things that aren't ours.
fn disk(root: &Path, total: u64, other: Arc<AtomicU64>) -> Disk {
    fn used(p: &Path) -> u64 {
        std::fs::read_dir(p)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| if e.path().is_dir() { used(&e.path()) } else { e.metadata().map_or(0, |m| m.len()) })
            .sum()
    }
    let root = root.to_path_buf();
    Arc::new(move |_| Some((total, total.saturating_sub(other.load(Ordering::SeqCst) + used(&root)))))
}

fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 + i / 251) as u8).collect()
}

fn from(url: &str) -> impl Fn(&Item, usize, &Detail) -> Option<(Net, Req)> + '_ {
    move |i, n, _| Some((Net::new(&Trust::default()), Req { url: format!("{url}/{}/{n}", i.id), headers: vec![] }))
}
