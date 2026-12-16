//! Real servers on the internet. Not part of the usual run:
//!
//!     cargo test live -- --ignored --nocapture
//!
//! `live_listening` signs in with the login that each public demo publishes for everyone. To try
//! another server: JELLIED_EEL_LIVE="subsonic https://music.example.com name password".
//! It only reads and listens. It never tells a server where the listener is.

use super::*;

const DEMOS: [&str; 4] = [
    "subsonic demo.navidrome.org demo demo",
    // Its encrypted address never answers, so it is also the test of going without.
    "subsonic http://demo.subsonic.org guest guest",
    "jellyfin demo.jellyfin.org/stable demo",
    "audiobookshelf audiobooks.dev demo demo",
];

/// Encryption, addresses and answers, without signing in to anything.
#[test]
#[ignore = "needs the internet"]
fn live_servers_answer() {
    let net = Net::new(&Trust::default());
    let mut bad = vec![];
    for (what, url, looks_right) in [
        ("Navidrome", "https://demo.navidrome.org/rest/ping.view?f=json", "subsonic-response"),
        ("Subsonic", "http://demo.subsonic.org/rest/ping.view?f=json&v=1.16.1&c=JelliedEel", "subsonic-response"),
        ("Jellyfin", "https://demo.jellyfin.org/stable/System/Info/Public", "ProductName"),
        ("Audiobookshelf", "https://audiobooks.dev/status", "serverVersion"),
    ] {
        let start = Instant::now();
        match net.json(&Req { url: url.into(), headers: vec![] }) {
            Ok(v) if !v[looks_right].is_null() => {
                let v = if v["subsonic-response"].is_null() { &v } else { &v["subsonic-response"] };
                let version = ["serverVersion", "Version", "version"].iter().find_map(|k| v[k].as_str());
                println!("{what}: version {} in {:.1} s", version.unwrap_or("?"), start.elapsed().as_secs_f32());
            }
            r => bad.push(format!("{what}: {:?}", r.map(|v| v.to_string().chars().take(200).collect::<String>()))),
        }
    }
    // Without a sign-in, all of them refuse, and the app has to see it as that.
    for (brand, url) in
        [(Brand::Jellyfin, "https://demo.jellyfin.org/stable"), (Brand::Audiobookshelf, "https://audiobooks.dev")]
    {
        let acc = Account { token: String::new(), ..super::security::account(brand, url) };
        let r = Server::new(acc, &Trust::default()).ping();
        println!("{url} without a sign-in: {r:?}");
        if r != Err(SIGNED_OUT.into()) {
            bad.push(format!("{url}: {r:?}"));
        }
    }
    // Certificates that nobody should accept.
    for host in ["expired.badssl.com", "wrong.host.badssl.com", "self-signed.badssl.com", "untrusted-root.badssl.com"] {
        let r = net.reach(&format!("https://{host}/"));
        println!("{host}: {r:?}");
        if r != Err(UNTRUSTED.into()) {
            bad.push(format!("{host}: {r:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

fn listen(line: &str) -> Result<(), String> {
    let mut w = line.split_whitespace();
    let brand = match w.next().unwrap_or("") {
        "jellyfin" => Brand::Jellyfin,
        "audiobookshelf" => Brand::Audiobookshelf,
        _ => Brand::Subsonic,
    };
    let (url, user, password) = (w.next().unwrap_or(""), w.next().unwrap_or(""), w.next().unwrap_or(""));
    let trust = Trust::default();
    let j = Join { user: user.into(), plain: url.starts_with("http://"), ..joins(brand, url, password) };
    let s = Server::new(Server::sign_in(&j, "live-test", "a1b2c3d4", &trust)?, &trust);
    s.ping()?;
    for kind in [Kind::Album, Kind::Book] {
        let all = s.items(kind)?;
        println!("  {kind:?}: {}", all.len());
        let Some(i) = all.first() else { continue };
        let d = s.detail(i)?;
        println!(
            "  {} by {}: {} files, {} chapters, {} MB",
            i.title,
            i.by,
            d.tracks.len(),
            d.chapters.len(),
            d.size() / MB
        );
        let cover = s.cover(i, d.tracks.first(), 300).map(|b| crate::app::picture(&b).is_some());
        println!("  cover: {cover:?}");
        let t = &d.tracks[0];
        let open = |r: Req, ext: &str| {
            let s = Stream::open(Net::new(&trust), r, Arc::new(AtomicBool::new(false)))?;
            Decoder::open(Box::new(s), ext)
        };
        let mut sound = match open(s.file(t), &t.ext) {
            Err(e) if e == UNKNOWN => open(s.as_mp3(t, 0.0).ok_or(e)?, "mp3")?,
            r => r?,
        };
        let got = take(&mut sound, 5.0).len() as f64 / RATE as f64;
        sound.seek(t.secs / 2.0)?;
        let later = take(&mut sound, 5.0).len() as f64 / RATE as f64;
        println!("  {} ({}): {got:.1} s from the start, {later:.1} s from the middle", t.title, t.ext);
        if got < 4.9 || later < 4.9 {
            return Err("the sound stopped early".into());
        }
    }
    Ok(())
}

#[test]
#[ignore = "signs in to public demo servers"]
fn live_listening() {
    let own = std::env::var("JELLIED_EEL_LIVE").ok();
    let mut bad = 0;
    for line in own.as_deref().map_or(DEMOS.to_vec(), |l| vec![l]) {
        println!("{}", line.split_whitespace().nth(1).unwrap_or(line));
        if let Err(e) = listen(line) {
            println!("  FAILED: {e}");
            bad += 1;
        }
    }
    assert_eq!(bad, 0, "servers that didn't work");
}
