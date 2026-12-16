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

mod security;

pub struct Asked {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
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
                let mut headers = HashMap::new();
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                        break;
                    }
                    let (k, v) = h.split_once(':').unwrap();
                    headers.insert(k.to_lowercase(), v.trim().to_string());
                }
                let mut body = Vec::new();
                if headers.get("transfer-encoding").is_some() {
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
                let a = Asked { method, path, headers, body: String::from_utf8_lossy(&body).into() };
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
                let from: usize = a.headers.get("range").and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse().ok()).unwrap_or(0);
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
    Join { brand, url: url.into(), user: "me".into(), password: password.into(), pin: String::new(), quick: false, plain: true }
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("jellied-eel-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

const MB: u64 = 1_000_000;

fn item(id: &str) -> Item {
    Item { server: "s1".into(), id: id.into(), kind: Kind::Book, title: id.into(), by: "A".into(), reader: String::new(), secs: 100.0, size: 0, at: 0.0 }
}

fn detail(sizes: &[u64]) -> Detail {
    let tracks = sizes
        .iter()
        .enumerate()
        .map(|(n, &size)| Track { id: format!("t{n}"), title: format!("T{n}"), by: String::new(), secs: 50.0, start: n as f64 * 50.0, size, ext: "mp3".into() })
        .collect();
    Detail { tracks, ..Default::default() }
}

/// A pretend disk: `total` bytes, of which `other` are taken by things that aren't ours.
fn disk(root: &Path, total: u64, other: Arc<AtomicU64>) -> Disk {
    fn used(p: &Path) -> u64 {
        std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { used(&e.path()) } else { e.metadata().map_or(0, |m| m.len()) }).sum()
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

// ---- the storage guard ----

#[test]
fn refuses_what_would_eat_the_reserve() {
    let root = scratch("refuse");
    let st = Store::open(&root, disk(&root, 1000 * MB, Arc::new(AtomicU64::new(500 * MB))), Some(300 * MB)).unwrap();
    assert_eq!(st.space().unwrap().usable(), 200 * MB);
    let e = st.keep(&item("big"), &detail(&[201 * MB])).unwrap_err();
    assert!(e.contains("201 MB") && e.contains("200 MB"), "{e}");
    assert!(st.kept().is_empty());
    st.keep(&item("fits"), &detail(&[199 * MB])).unwrap();
}

#[test]
fn counts_what_is_already_promised() {
    let root = scratch("promised");
    let st = Store::open(&root, disk(&root, 1000 * MB, Arc::new(AtomicU64::new(500 * MB))), Some(300 * MB)).unwrap();
    st.keep(&item("one"), &detail(&[60 * MB, 60 * MB])).unwrap();
    assert!(st.keep(&item("two"), &detail(&[120 * MB])).is_err(), "each fits alone, but not both");
    st.keep(&item("three"), &detail(&[70 * MB])).unwrap();
    // Asking again for the same thing doesn't promise it twice.
    st.keep(&item("three"), &detail(&[70 * MB])).unwrap();
    assert_eq!(st.space().unwrap().queued, 190 * MB);
}

#[test]
fn refuses_unknown_and_impossible_sizes() {
    let root = scratch("sizes");
    let st = Store::open(&root, disk(&root, 64_000 * MB, Arc::new(AtomicU64::new(0))), None).unwrap();
    assert!(st.keep(&item("unknown"), &detail(&[5, 0])).is_err());
    assert!(st.keep(&item("fat32"), &detail(&[4 << 30])).is_err());
    st.keep(&item("ok"), &detail(&[(4 << 30) - 1])).unwrap();
}

#[test]
fn stops_when_something_else_fills_the_kindle() {
    let root = scratch("fills");
    let other = Arc::new(AtomicU64::new(0));
    let body = data(12 << 20);
    let (o, b) = (other.clone(), body.clone());
    // Space vanishes as the file starts to arrive, after both earlier checks have passed.
    let f = fake(move |_| Answer::File(b.clone()));
    let base = disk(&root, 100 * MB, o.clone());
    let asked = AtomicU64::new(0);
    let sly: Disk = Arc::new(move |p| {
        if asked.fetch_add(1, Ordering::SeqCst) == 4 {
            o.store(75 * MB, Ordering::SeqCst);
        }
        base(p)
    });
    let st = Store::open(&root, sly, Some(20 * MB)).unwrap();
    st.keep(&item("b"), &detail(&[body.len() as u64])).unwrap();
    let e = st.fetch_one(&from(&f.url)).unwrap_err();
    assert!(e.contains("too full"), "{e}");
    let sp = st.space().unwrap();
    assert!(sp.free >= sp.reserve, "the reserve was used: {} < {}", sp.free, sp.reserve);
    assert!(!st.kept()[0].0.done);
    // Room is made, and it carries on from where it was.
    other.store(0, Ordering::SeqCst);
    st.keep(&item("b"), &detail(&[body.len() as u64])).unwrap();
    while st.fetch_one(&from(&f.url)).unwrap() {}
    assert_eq!(std::fs::read(st.local(&item("b"), 0).unwrap()).unwrap(), body);
}

#[test]
fn a_server_cannot_send_more_than_it_said() {
    let root = scratch("more");
    let f = fake(|_| Answer::File(data(3 << 20)));
    // It told us 1 MB; the Kindle has room for 2.
    let st = Store::open(&root, disk(&root, 22 * MB, Arc::new(AtomicU64::new(0))), Some(20 * MB)).unwrap();
    st.keep(&item("b"), &detail(&[1 << 20])).unwrap();
    assert!(st.fetch_one(&from(&f.url)).is_err());
    let sp = st.space().unwrap();
    assert!(sp.free >= sp.reserve);
}

#[test]
fn resumes_after_a_dropped_connection_and_a_restart() {
    let root = scratch("resume");
    let body = data(3 << 20);
    let (b, times) = (body.clone(), AtomicU64::new(0));
    let f = fake(move |_| if times.fetch_add(1, Ordering::SeqCst) == 0 { Answer::Cut(b.clone(), 1 << 20) } else { Answer::File(b.clone()) });
    let d = disk(&root, 1000 * MB, Arc::new(AtomicU64::new(0)));
    let want = detail(&[body.len() as u64, body.len() as u64]);
    {
        let st = Store::open(&root, d.clone(), Some(MB)).unwrap();
        st.keep(&item("b"), &want).unwrap();
        assert!(st.fetch_one(&from(&f.url)).is_err());
        assert!(st.local(&item("b"), 0).is_none(), "half a file isn't playable");
    }
    let st = Store::open(&root, d, Some(MB)).unwrap();
    st.keep(&item("b"), &want).unwrap();
    while st.fetch_one(&from(&f.url)).unwrap() {}
    for n in 0..2 {
        assert_eq!(std::fs::read(st.local(&item("b"), n).unwrap()).unwrap(), body);
    }
    assert!(st.kept()[0].0.done);
}

#[test]
fn deleting_removes_only_its_own_folder() {
    let root = scratch("delete");
    let f = fake(|_| Answer::File(data(1000)));
    let st = Store::open(&root, disk(&root, 1000 * MB, Arc::new(AtomicU64::new(0))), Some(MB)).unwrap();
    for id in ["../../etc", "keep"] {
        st.keep(&item(id), &detail(&[1000])).unwrap();
    }
    while st.fetch_one(&from(&f.url)).unwrap() {}
    assert!(st.local(&item("../../etc"), 0).unwrap().starts_with(&root));
    st.delete("s1", "../../etc").unwrap();
    assert!(st.local(&item("../../etc"), 0).is_none());
    assert!(st.local(&item("keep"), 0).is_some());
    assert_eq!(st.kept().len(), 1);
}

#[test]
fn measures_a_real_disk() {
    let (total, free) = real_disk()(&std::env::temp_dir()).unwrap();
    assert!(total > 0 && free <= total);
    assert_eq!(default_reserve(3_100 * MB), 310 * MB);
    assert_eq!(default_reserve(1_000 * MB), 250 * MB);
    assert_eq!(default_reserve(32_000 * MB), 1_000 * MB);
}

// ---- the servers ----

#[test]
fn jellyfin() {
    let f = fake(|a| {
        let auth = &a.headers["authorization"];
        let p = a.path.as_str();
        if p.starts_with("/Users/AuthenticateByName") {
            let b: Value = serde_json::from_str(&a.body).unwrap();
            return if b["Pw"] == "right" { Answer::Json(json!({"AccessToken": "tok", "User": {"Id": "u1", "Name": "Me"}})) } else { Answer::Status(401) };
        }
        if p == "/QuickConnect/Initiate" {
            return Answer::Json(json!({"Code": "123456", "Secret": "shh"}));
        }
        if p == "/QuickConnect/Connect?secret=shh" {
            return Answer::Json(json!({"Authenticated": true}));
        }
        if p == "/Users/AuthenticateWithQuickConnect" {
            return Answer::Json(json!({"AccessToken": "qtok", "User": {"Id": "u1", "Name": "Me"}}));
        }
        if !auth.contains("Token=\"tok\"") {
            return Answer::Status(401);
        }
        let file = |id: &str, album: &str, n: i32| {
            json!({"Id": id, "Name": id, "Album": album, "ParentId": "p", "IndexNumber": n, "Artists": ["Writer"], "RunTimeTicks": 600_000_000i64,
                "UserData": {"PlaybackPositionTicks": 300_000_000i64}, "MediaSources": [{"Size": 5000, "Container": "mp3"}],
                "Chapters": [{"Name": "One", "StartPositionTicks": 0}, {"Name": "Two", "StartPositionTicks": 200_000_000i64}]})
        };
        if p.contains("IncludeItemTypes=AudioBook") {
            return Answer::Json(json!({"Items": [file("a1", "Long Book", 1), file("a2", "Long Book", 2), file("solo", "", 1)]}));
        }
        if p.starts_with("/Items/solo?") {
            return Answer::Json(file("solo", "", 1));
        }
        if p.starts_with("/Sessions/") {
            return Answer::Json(Value::Null);
        }
        Answer::Status(404)
    });
    let sign = |pw: &str| Server::sign_in(&joins(Brand::Jellyfin, &f.url, pw), "k", "", &Trust::default());
    assert_eq!(sign("wrong").unwrap_err(), "That name or password isn't right.");
    let s = Server::new(sign("right").unwrap(), &Trust::default());
    let (url, q) = Server::quick_start(&joins(Brand::Jellyfin, &f.url, ""), "k", &Trust::default()).unwrap();
    assert_eq!(q.code, "123456");
    assert_eq!(Server::quick_poll(&url, "k", &q, &Trust::default()).unwrap().unwrap().token, "qtok");

    let books = s.items(Kind::Book).unwrap();
    assert_eq!(books.len(), 2, "two files of one book are one book");
    assert_eq!((books[0].title.as_str(), books[0].secs, books[0].size), ("Long Book", 120.0, 10000));
    assert_eq!(books[1].at, 30.0);
    let d = s.detail(&books[0]).unwrap();
    assert_eq!(d.tracks.iter().map(|t| t.start).collect::<Vec<_>>(), [0.0, 60.0]);
    assert_eq!(d.find(75.0), (1, 15.0));
    assert_eq!(d.at, Some(90.0), "half way into the second file");
    assert_eq!(s.detail(&books[1]).unwrap().chapters[1].start, 20.0);

    s.report(&books[0], &d, 75.0, Report::Going).unwrap();
    let log = f.log.lock().unwrap();
    let (_, path, body) = log.last().unwrap();
    let body: Value = serde_json::from_str(body).unwrap();
    assert_eq!(path, "/Sessions/Playing/Progress");
    assert_eq!((body["ItemId"].as_str(), body["PositionTicks"].as_i64()), (Some("a2"), Some(150_000_000)));
}

#[test]
fn audiobookshelf() {
    let f = fake(|a| {
        let auth = a.headers.get("authorization").cloned().unwrap_or_default();
        match a.path.as_str() {
            "/login" => return Answer::Json(json!({"user": {"id": "u", "accessToken": "old", "refreshToken": "r1", "token": "legacy"}})),
            "/auth/refresh" if a.headers["x-refresh-token"] == "r1" => return Answer::Json(json!({"user": {"accessToken": "new", "refreshToken": "r2"}})),
            _ if auth != "Bearer new" => return Answer::Status(401),
            "/api/me" => return Answer::Json(json!({"mediaProgress": [{"libraryItemId": "b1", "currentTime": 42.5, "isFinished": false, "episodeId": null}]})),
            "/api/libraries" => return Answer::Json(json!({"libraries": [{"id": "l1", "mediaType": "book"}, {"id": "l2", "mediaType": "podcast"}]})),
            _ => {}
        }
        if a.path.starts_with("/api/libraries/l1/items") {
            return Answer::Json(json!({"results": [
                {"id": "b1", "media": {"duration": 90.0, "size": 777, "metadata": {"title": "T", "authorName": "W", "narratorName": "N"}}},
                {"id": "ebook", "media": {"duration": 0, "metadata": {"title": "E"}}}]}));
        }
        if a.path.starts_with("/api/items/b1?") {
            return Answer::Json(json!({"media": {"metadata": {"description": "<p>Sea &amp; salt</p>"},
                "tracks": [{"contentUrl": "/api/items/b1/file/9", "duration": 90.0, "title": "f.m4b", "mimeType": "audio/mp4", "metadata": {"size": 777}}],
                "chapters": [{"title": "One", "start": 0}, {"title": "Two", "start": 45.5}]}}));
        }
        if a.path == "/api/me/progress/b1" && a.method == "PATCH" {
            return Answer::Json(Value::Null);
        }
        Answer::Status(404)
    });
    let mut s = Server::new(Server::sign_in(&joins(Brand::Audiobookshelf, &f.url, "pw"), "k", "", &Trust::default()).unwrap(), &Trust::default());
    assert_eq!(s.items(Kind::Book).unwrap_err(), SIGNED_OUT, "the token has run out");
    s.refresh().unwrap();
    assert_eq!(s.acc.extra, "r2");
    let b = s.items(Kind::Book).unwrap();
    assert_eq!(b.len(), 1, "ebooks are left out");
    assert_eq!((b[0].at, b[0].size, b[0].reader.as_str()), (42.5, 777, "N"));
    let d = s.detail(&b[0]).unwrap();
    assert_eq!((d.about.as_str(), d.tracks[0].ext.as_str(), d.chapters[1].start), ("Sea & salt", "m4a", 45.5));
    assert_eq!(s.file(&d.tracks[0]).url, format!("{}/api/items/b1/file/9", f.url));
    s.report(&b[0], &d, 45.0, Report::Paused).unwrap();
    let body: Value = serde_json::from_str(&f.log.lock().unwrap().last().unwrap().2).unwrap();
    assert_eq!((body["currentTime"].as_f64(), body["progress"].as_f64(), body["isFinished"].as_bool()), (Some(45.0), Some(0.5), Some(false)));
}

#[test]
fn subsonic() {
    let f = fake(|a| {
        let ok = |v: Value| {
            let mut r = json!({"status": "ok"});
            r.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
            Answer::Json(json!({ "subsonic-response": r }))
        };
        // md5("sesame" + "c19b2d"), the example in the Subsonic documentation.
        if !a.path.contains("t=26719a1196d2a940705a59634eb18eab&s=c19b2d") {
            return Answer::Json(json!({"subsonic-response": {"status": "failed", "error": {"code": 40, "message": "Wrong username or password"}}}));
        }
        let p = a.path.trim_start_matches("/rest/");
        if p.starts_with("getAlbumList2") {
            let from = if p.contains("offset=0&") { 0 } else { 500 };
            let n = if from == 0 { 500 } else { 3 };
            let albums: Vec<Value> = (from..from + n).map(|i| json!({"id": format!("al-{i}"), "name": format!("Album {i}"), "artist": "X", "duration": 100})).collect();
            return ok(json!({"albumList2": {"album": albums}}));
        }
        if p.starts_with("getAlbum.view?id=al-0&") {
            return ok(json!({"album": {"song": [{"id": "1", "title": "One", "artist": "X", "duration": 60, "size": 100, "suffix": "flac"}]}}));
        }
        ok(json!({}))
    });
    let sign = |pw: &str| Server::sign_in(&joins(Brand::Subsonic, &f.url, pw), "k", "c19b2d", &Trust::default());
    assert_eq!(sign("wrong").unwrap_err(), "That name or password isn't right.");
    let acc = sign("sesame").unwrap();
    assert!(!serde_json::to_string(&acc).unwrap().contains("sesame"), "the password is never kept");
    let s = Server::new(acc, &Trust::default());
    let all = s.items(Kind::Album).unwrap();
    assert_eq!(all.len(), 503, "every page is read");
    let d = s.detail(&all[0]).unwrap();
    assert_eq!((d.tracks[0].ext.as_str(), d.tracks[0].size), ("flac", 100));
    assert!(s.file(&d.tracks[0]).url.contains("format=raw"));
}

#[test]
fn says_what_went_wrong() {
    let e = Server::sign_in(&joins(Brand::Jellyfin, "http://127.0.0.1:1", "b"), "k", "", &Trust::default()).unwrap_err();
    assert_eq!(e, "Can't reach the server.");
    let f = fake(|_| Answer::File(b"<html>hello</html>".to_vec()));
    let e = Server::sign_in(&joins(Brand::Subsonic, &f.url, "b"), "k", "s", &Trust::default()).unwrap_err();
    assert_eq!(e, "That address didn't answer like a media server.");
    assert_eq!(tidy_url(" music.home/ "), ["https://music.home", "http://music.home"]);
}

// ---- certificates ----

/// Makes certificates with openssl, the way people really do at home.
fn openssl(dir: &Path, args: &str) {
    let o = std::process::Command::new("openssl").args(args.split_whitespace()).current_dir(dir).output().expect("openssl is needed for this test");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

fn secure(dir: &Path, cert: &str, key: &str) -> (String, Arc<AtomicU64>) {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    let chain: Vec<_> = CertificateDer::pem_file_iter(dir.join(cert)).unwrap().map(|c| c.unwrap()).collect();
    let key = PrivateKeyDer::from_pem_file(dir.join(key)).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let conf = rustls::ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(chain, key).unwrap();
    let conf = Arc::new(conf);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("localhost:{}", l.local_addr().unwrap().port());
    let heard = Arc::new(AtomicU64::new(0));
    let h = heard.clone();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let mut s = rustls::StreamOwned::new(rustls::ServerConnection::new(conf.clone()).unwrap(), c);
            let mut buf = [0; 4096];
            if s.read(&mut buf).unwrap_or(0) > 0 {
                h.fetch_add(1, Ordering::SeqCst);
                let body = r#"{"subsonic-response":{"status":"ok"}}"#;
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                s.conn.send_close_notify();
                let _ = s.flush();
            }
        }
    });
    (url, heard)
}

#[test]
fn certificates() {
    let d = scratch("certs");
    let folder = d.join("trusted");
    std::fs::create_dir_all(&folder).unwrap();
    // One made in a single step, which is an authority and has no proper name.
    openssl(&d, "req -x509 -newkey rsa:2048 -nodes -keyout self.key -out self.pem -days 30 -subj /CN=myserver");
    // And one signed by a home authority.
    openssl(&d, "req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout ca.key -out ca.pem -days 30 -subj /CN=Home");
    openssl(&d, "req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout leaf.key -out leaf.csr -subj /CN=localhost -addext subjectAltName=DNS:localhost");
    openssl(&d, "x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key -days 30 -copy_extensions copy -out leaf.pem");
    let sign = |url: &str, t: &Trust| Server::sign_in(&joins(Brand::Subsonic, url, "pw"), "k", "s", t);

    let (own, own_heard) = secure(&d, "self.pem", "self.key");
    let (signed, _) = secure(&d, "leaf.pem", "leaf.key");
    let none = Trust::load(&folder).0;
    for url in [&own, &signed] {
        assert_eq!(sign(url, &none).unwrap_err(), UNTRUSTED);
    }
    assert_eq!(own_heard.load(Ordering::SeqCst), 0, "nothing was said to a server that isn't trusted");

    // The user looks at the fingerprint and says yes; only that certificate gets in.
    let r = none.refused().unwrap();
    assert_eq!(r.print.len(), 95);
    let yes = none.pinned(&r.print);
    let acc = sign(&signed, &yes).unwrap();
    assert_eq!(acc.pin, r.print);
    assert!(acc.url.starts_with("https://"));
    assert_eq!(sign(&own, &yes).unwrap_err(), UNTRUSTED);

    // Files in the folder: the certificate itself as DER, the authority as PEM, and junk.
    openssl(&d, "x509 -in self.pem -outform der -out trusted/self.cer");
    std::fs::copy(d.join("ca.pem"), folder.join("ca.pem")).unwrap();
    std::fs::write(folder.join("junk.crt"), "hello").unwrap();
    std::fs::write(folder.join("readme.txt"), "hello").unwrap();
    let (t, bad) = Trust::load(&folder);
    assert_eq!((t.count(), bad), (2, vec!["junk.crt".to_string()]));
    sign(&own, &t).unwrap();
    sign(&signed, &t).unwrap();
    // The home authority doesn't vouch for other addresses.
    assert_eq!(sign(&signed.replace("localhost", "127.0.0.1"), &t).unwrap_err(), UNTRUSTED);
    assert!(t.refused().unwrap().why.contains("different address"));
}

// ---- sound ----

use crate::player::*;
use crate::sound::*;
use crate::stream::Stream;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

/// A file with a tone that goes up 100 Hz every ten seconds, so any place can be recognised.
fn tones(dir: &Path, name: &str, opts: &str, secs: u32) -> Vec<u8> {
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join(name);
    let src = format!("aevalsrc='0.4*sin(2*PI*(300+100*floor(t/10))*t)':s=44100:d={secs}");
    let o = std::process::Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", &src]).args(opts.split_whitespace()).arg(&f).output().expect("ffmpeg is needed for this test");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    std::fs::read(f).unwrap()
}

/// The pitch of some sound, from how often it crosses zero.
fn pitch(s: &[Frame]) -> f64 {
    let n = s.windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0).count();
    n as f64 * RATE as f64 / s.len() as f64
}

fn take(d: &mut Decoder, secs: f64) -> Vec<Frame> {
    let mut v = Vec::new();
    while v.len() < (secs * RATE as f64) as usize {
        match d.next().unwrap() {
            Some(s) => v.extend(s),
            None => break,
        }
    }
    v
}

fn stream(url: &str) -> Result<Stream, String> {
    Stream::open(Net::new(&Trust::default()), Req { url: url.into(), headers: vec![] }, Arc::new(AtomicBool::new(false)))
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
        let mut d = Decoder::open(Box::new(stream(&f.url).unwrap()), name.rsplit('.').next().unwrap()).unwrap_or_else(|e| panic!("{name}: {e}"));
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
    let tone: Vec<Frame> = (0..RATE * 10).map(|i| [(i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.5; 2]).collect();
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
        let tone: Vec<Frame> = (0..rate * 5).map(|i| [(i as f32 * 1000.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5; 2]).collect();
        let out: Vec<Frame> = tone.chunks(1000).flat_map(|c| r.run(c.to_vec())).collect();
        assert!((out.len() as i64 - RATE as i64 * 5).abs() < 200, "{rate}: {}", out.len());
        assert!((pitch(&out) - 1000.0).abs() < 2.0, "{rate}: {} Hz", pitch(&out));
        let peak = out[2000..].iter().map(|f| f[0].abs()).fold(0.0, f32::max);
        assert!((peak - 0.5).abs() < 0.01, "{rate}: peak {peak}");
    }
}

fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Two files of 20 seconds with chapters that don't line up with them.
fn two_files(dir: &Path) -> Job {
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
    let p = Player::start(vec!["python3".into(), "-Ic".into(), "import sys,time\nwhile sys.stdin.buffer.read(17640): time.sleep(0.02)".into()], 1.0, 1.0, tx);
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
        tones(&root.join("Album"), &format!("Track {n}.mp3"), "-b:a 64k -metadata album=Songs -metadata artist=Band", 3);
    }
    let books = crate::local::items(&root, Kind::Book);
    assert_eq!(books.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["The Book", "Songs"]);
    assert!((books[0].secs - 9.0).abs() < 0.1);
    let d = crate::local::detail(&books[0]).unwrap();
    assert_eq!(d.chapters, [Chapter { title: "Dawn".into(), start: 0.0 }, Chapter { title: "Noon".into(), start: 4.0 }]);
    let d = crate::local::detail(&books[1]).unwrap();
    let names: Vec<_> = d.tracks.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(names, ["Track 1", "Track 2", "Track 10"], "numbered as people count");
    assert!((d.tracks[2].start - 6.0).abs() < 0.2, "{}", d.tracks[2].start);
}

// ---- the whole app ----

use crate::app::{App, Msg};
use crate::kindle::{Kindle, Out};
use crate::screens::Tap;
use std::sync::mpsc::{channel, Receiver};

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
        let hit = self.app.hits.iter().rev().find(|h| x >= h.0[0] && x < h.0[0] + h.0[2] && y >= h.0[1] && y < h.0[1] + h.0[3])?;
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
                panic!("{t:?} never appeared; see {}/stuck.png; there is {:?}", self.dir.display(), self.app.hits.iter().map(|h| &h.1).collect::<Vec<_>>());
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
            "/api/me" => Answer::Json(json!({"mediaProgress": [{"libraryItemId": "b1", "currentTime": *place.lock().unwrap(), "isFinished": false, "episodeId": null}]})),
            "/api/libraries" => Answer::Json(json!({"libraries": [{"id": "l1", "mediaType": "book"}]})),
            "/f/0" => Answer::File(one.clone()),
            "/f/1" => Answer::File(two.clone()),
            "/api/me/progress/b1" => {
                let b: Value = serde_json::from_str(&a.body).unwrap();
                *place.lock().unwrap() = b["currentTime"].as_f64().unwrap();
                Answer::Json(Value::Null)
            }
            _ if p.starts_with("/api/libraries/l1/items") => Answer::Json(json!({"results": [{"id": "b1", "media": {"duration": 40.0, "size": size, "metadata": {"title": "The Tide", "authorName": "W. Riter"}}}]})),
            _ if p.starts_with("/api/items/b1?") => {
                let t = |n: usize, size: usize| json!({"contentUrl": format!("/f/{n}"), "duration": 20.0, "title": format!("{n}.mp3"), "mimeType": "audio/mpeg", "metadata": {"size": size}});
                Answer::Json(json!({"media": {"metadata": {"description": "A book."}, "tracks": [t(0, one.len()), t(1, two.len())],
                    "chapters": [{"title": "Ebb", "start": 0}, {"title": "Flow", "start": 12}, {"title": "Slack", "start": 30}]}}))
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
    h.until("the server knows", |_| f.log.lock().unwrap().iter().any(|x| x.0 == "PATCH" && x.2.contains("\"currentTime\": 12.")));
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
    assert_eq!(f.log.lock().unwrap().iter().filter(|x| x.1.starts_with("/f/")).count(), asked, "the kept files are used");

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
    let sent: Value = serde_json::from_str(&f.log.lock().unwrap().iter().rev().find(|x| x.0 == "PATCH").unwrap().2).unwrap();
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
    let entries = || -> Vec<PathBuf> { walk(&shelf).into_iter().filter(|p| p.extension().is_some_and(|e| e == "sh")).collect() };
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
    h.tap(Tap::Button(0));
    h.until("signed in", |h| h.find(&Tap::Dismiss).is_some());
    h.tap(Tap::Tab(2));
    h.until("the book is listed", |h| h.find(&Tap::Row(0)).is_some());
    h.tap(Tap::Row(0));
    h.until("the details", |h| h.find(&Tap::Play).is_some());
    h.tap(Tap::Play);
    h.until("it plays", |h| h.app.status().at > 1.0);
    assert!(!shelf.exists(), "nothing is added until it's asked for");

    let choose = |h: &mut Hand, n: usize| {
        h.app.handle(Msg::Show);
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
    h.until("it carries on", |h| h.app.status().at > 1.0 && !h.app.status().paused && h.find(&Tap::PlayPause).is_some());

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
    h.until("it's noticed", |_| std::fs::read_to_string(dir.join("data/settings.json")).unwrap().contains("\"on_home\":[]"));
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
    std::fs::read_dir(d).into_iter().flatten().flatten().flat_map(|e| if e.path().is_dir() { walk(&e.path()) } else { vec![e.path()] }).collect()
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
    std::fs::write(&note, format!("Type = audiobookshelf\r\naddress={}\r\nuser = Me\r\npassword = p@ss\r\n", f.url)).unwrap();
    let mut h = Hand::new(&dir, disk(&dir.join("media"), 2_000 * MB, Arc::default()));
    h.tap(Tap::Button(0));
    h.tap(Tap::Dismiss);
    h.until("the book is there", |h| h.find(&Tap::Item(100)).is_some());
    assert!(!note.exists(), "a password isn't left lying about");
}

#[test]
fn every_screen_size_and_theme() {
    for size in [(600, 800), (758, 1024), (1072, 1448), (1236, 1648), (1264, 1680), (1860, 2480), (1680, 1264), (600, 744), (1072, 1348)] {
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
            assert!(r[0] >= -1.0 && r[1] >= -1.0 && r[0] + r[2] <= h.app.c.w + 1.0 && r[1] + r[3] <= h.app.c.h + 1.0, "{size:?} {t:?} {r:?}");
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
