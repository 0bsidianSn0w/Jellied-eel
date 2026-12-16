//! What a hostile server, network, file or neighbour might try.

use super::*;
use std::time::Instant;

#[test]
fn unencrypted_only_once_agreed_to() {
    assert_eq!(tidy_url(" music.example.com/ "), ["https://music.example.com", "http://music.example.com"]);
    assert_eq!(tidy_url("http://music.home/"), ["http://music.home"]);
    assert_eq!(tidy_url("https://music.home"), ["https://music.home"]);
    let f = fake(|_| Answer::Status(401));
    for brand in [Brand::Audiobookshelf, Brand::Jellyfin, Brand::Subsonic] {
        for url in [f.url.as_str(), f.url.trim_start_matches("http://")] {
            let j = Join { plain: false, ..joins(brand, url, "hunter2") };
            assert_eq!(Server::sign_in(&j, "k", "s", &Trust::default()).unwrap_err(), PLAIN);
            assert_eq!(Server::quick_start(&j, "k", &Trust::default()).err().unwrap(), PLAIN);
        }
        // With nobody there, there is nothing to ask about.
        let j = Join { plain: false, ..joins(brand, "127.0.0.1:1", "hunter2") };
        assert_eq!(Server::sign_in(&j, "k", "s", &Trust::default()).unwrap_err(), UNREACHABLE);
    }
    let log = f.log.lock().unwrap();
    assert!(
        log.iter().filter(|(m, ..)| m == "GET" || m == "POST").all(|(m, p, b)| m == "GET" && p == "/" && b.is_empty()),
        "only a bare question was sent"
    );
}

pub fn account(brand: Brand, url: &str) -> Account {
    let none = String::new;
    Account {
        key: "k".into(),
        brand,
        name: none(),
        url: url.into(),
        user: "me".into(),
        user_id: "u".into(),
        token: "secret".into(),
        extra: none(),
        pin: none(),
    }
}

#[test]
fn a_path_from_a_server_cannot_change_the_host() {
    let track = |id: &str| Track {
        id: id.into(),
        title: String::new(),
        by: String::new(),
        secs: 1.0,
        start: 0.0,
        size: 1,
        ext: "mp3".into(),
    };
    for brand in [Brand::Audiobookshelf, Brand::Jellyfin, Brand::Subsonic] {
        let s = Server::new(account(brand, "https://books.home"), &Trust::default());
        for id in ["@example.com/x", ".example.com/x", ":80@example.com/", "//example.com/x", "x?a=b#c", "../../x"] {
            let url = s.file(&track(id)).url;
            assert!(url.starts_with("https://books.home/"), "{url}");
        }
    }
}

/// A server that sends everyone somewhere else, over TLS if it has a certificate.
fn sends_on(dir: &Path, to: String) -> String {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    openssl(dir, "req -x509 -newkey rsa:2048 -nodes -keyout r.key -out r.pem -days 30 -subj /CN=r");
    let chain = vec![CertificateDer::from_pem_file(dir.join("r.pem")).unwrap()];
    let key = PrivateKeyDer::from_pem_file(dir.join("r.key")).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let conf = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    let conf = Arc::new(conf);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://localhost:{}", l.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let mut s = rustls::StreamOwned::new(rustls::ServerConnection::new(conf.clone()).unwrap(), c);
            if s.read(&mut [0; 4096]).unwrap_or(0) > 0 {
                let _ =
                    write!(s, "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                s.conn.send_close_notify();
                let _ = s.flush();
            }
        }
    });
    url
}

#[test]
fn encrypted_never_becomes_unencrypted() {
    let dir = scratch("redirect");
    let trusted = dir.join("trusted");
    std::fs::create_dir_all(&trusted).unwrap();
    let plain = fake(|_| Answer::Json(json!({"hello": 1})));
    let url = sends_on(&dir, plain.url.clone());
    std::fs::copy(dir.join("r.pem"), trusted.join("r.pem")).unwrap();
    let net = Net::new(&Trust::load(&trusted).0);
    let r = Req { url, headers: vec![] };
    assert!(net.json(&r).unwrap_err().contains("isn't encrypted"));
    assert!(net.open(&r, 0).err().unwrap().contains("isn't encrypted"));
    assert!(plain.log.lock().unwrap().is_empty(), "nothing was asked in the clear");
}

#[test]
fn a_sign_in_stays_with_its_server() {
    let other = fake(|a| {
        assert!(!a.headers.contains_key("authorization"), "another server was given the token");
        Answer::Json(json!({}))
    });
    let to = other.url.clone();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            let _ = c.read(&mut [0; 4096]);
            let _ =
                write!(c, "HTTP/1.1 302 Found\r\nLocation: {to}/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    });
    let _ = Server::new(account(Brand::Audiobookshelf, &url), &Trust::default()).ping();
    assert_eq!(other.log.lock().unwrap().len(), 1, "it was sent on, without the token");
}

#[test]
fn absurd_answers_do_no_harm() {
    // A server that never gets past its first page.
    let f = fake(|_| {
        Answer::Json(
            json!({"subsonic-response": {"status": "ok", "albumList2": {"album": (0..500).map(|i| json!({"id": i, "duration": -5})).collect::<Vec<_>>()}}}),
        )
    });
    let all = Server::new(account(Brand::Subsonic, &f.url), &Trust::default()).items(Kind::Album).unwrap();
    assert!(all.len() == 500 && all.iter().all(|i| i.secs == 0.0));
    // Sizes that would wrap round to something small, and so seem to fit.
    let dir = scratch("absurd");
    let s = Store::open(&dir, disk(&dir, 4_000 * MB, Arc::default()), None).unwrap();
    let d = detail(&[4 << 30; 3]);
    assert!(s.keep(&item("big"), &d).is_err());
    let d = Detail { tracks: vec![Track { size: u64::MAX, ..d.tracks[0].clone() }; 3], ..d };
    assert_eq!(d.size(), u64::MAX);
    assert!(s.keep(&item("bigger"), &d).is_err());
}

/// Damages files in thousands of ways, the same ones each time. JELLIED_EEL_FUZZ=2000 does more.
#[test]
fn damaged_files_are_survived() {
    let rounds: u64 = std::env::var("JELLIED_EEL_FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(40);
    let dir = scratch("fuzz");
    let mut seed = 0x9e3779b97f4a7c15u64;
    let mut rand = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    };
    let mut crashes = HashMap::<String, usize>::new();
    let mut slowest = (0.0, String::new());
    for (name, opts) in [
        ("a.mp3", "-b:a 64k"),
        ("b.m4b", "-c:a aac -f mp4"),
        ("c.flac", ""),
        ("d.ogg", "-c:a libvorbis"),
        ("e.wav", ""),
        ("f.m4a", "-c:a alac"),
        ("g.aac", "-c:a aac"),
        ("h.png", ""),
        ("i.jpg", ""),
    ] {
        let picture = name.ends_with("png") || name.ends_with("jpg");
        let good = if picture {
            let mut out = std::io::Cursor::new(vec![]);
            let f = if name.ends_with("png") { image::ImageFormat::Png } else { image::ImageFormat::Jpeg };
            image::DynamicImage::new_luma8(200, 200).write_to(&mut out, f).unwrap();
            out.into_inner()
        } else {
            tones(&dir, name, opts, 3)
        };
        for round in 0..rounds {
            let mut b = good.clone();
            // Mostly the headers, at either end, where the damage does most.
            for _ in 0..1 + rand(12) {
                let end = [b.len(), 512.min(b.len()), 4096.min(b.len())][rand(3)];
                let at = if rand(4) == 0 { b.len() - 1 - rand(end) } else { rand(end) };
                match rand(4) {
                    0 => b[at] = 0xff,
                    1 => b[at] = 0,
                    2 => b[at] ^= 1 << rand(8),
                    _ => b[at] = rand(256) as u8,
                }
            }
            if rand(5) == 0 {
                b.truncate(1 + rand(b.len()));
            }
            let start = Instant::now();
            let (bytes, f) = (b.clone(), dir.join(format!("x-{name}")));
            let ext = name.rsplit('.').next().unwrap().to_string();
            let r = std::panic::catch_unwind(move || {
                if picture {
                    crate::app::picture(&bytes);
                    return;
                }
                if let Ok(mut d) = Decoder::open(Box::new(std::io::Cursor::new(bytes)), &ext) {
                    for _ in 0..200 {
                        if !matches!(d.next(), Ok(Some(_))) {
                            break;
                        }
                    }
                    let _ = d.seek(1.5).and_then(|_| d.next());
                }
            });
            if r.is_err() {
                *crashes.entry(name.into()).or_default() += 1;
            }
            if !picture {
                // As one of the user's own files. Nothing may get out of here.
                std::fs::write(&f, &b).unwrap();
                let i = Item { server: "here".into(), id: f.display().to_string(), ..item("x") };
                let _ = crate::local::detail(&i);
                let _ = crate::local::cover(&i);
                std::fs::remove_file(&f).unwrap();
            }
            let took = start.elapsed().as_secs_f64();
            if took > slowest.0 {
                slowest = (took, format!("{name} round {round}"));
            }
        }
    }
    println!("caught: {crashes:?}; slowest: {slowest:?}");
    assert!(slowest.0 < 10.0, "{slowest:?}");
}
