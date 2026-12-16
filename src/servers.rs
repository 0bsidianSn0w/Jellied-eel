//! Jellyfin, Audiobookshelf and Subsonic (Navidrome), behind one interface.

mod audiobookshelf;
mod jellyfin;
mod subsonic;

use crate::net::*;
use crate::tls::Trust;
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Brand {
    Jellyfin,
    Audiobookshelf,
    Subsonic,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Kind {
    Album,
    Book,
}

/// What is kept about a server. Never the password: only what signing in gave back.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    /// Names this server's folder on the Kindle.
    pub key: String,
    pub brand: Brand,
    pub name: String,
    pub url: String,
    pub user: String,
    pub user_id: String,
    pub token: String,
    /// Audiobookshelf's refresh token, or Subsonic's salt.
    #[serde(default)]
    pub extra: String,
    /// Fingerprint of the certificate the user accepted for this server, if it needed one.
    #[serde(default)]
    pub pin: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub server: String,
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub by: String,
    #[serde(default)]
    pub reader: String,
    pub secs: f64,
    #[serde(default)]
    pub size: u64,
    /// Where the listener got to, in seconds from the start of the whole thing.
    #[serde(default)]
    pub at: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub by: String,
    pub secs: f64,
    /// Where this starts within the whole item.
    pub start: f64,
    pub size: u64,
    /// File extension, without the dot.
    pub ext: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub title: String,
    pub start: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Detail {
    /// Where the listener got to, if finding the details showed it.
    #[serde(default)]
    pub at: Option<f64>,
    pub about: String,
    pub tracks: Vec<Track>,
    pub chapters: Vec<Chapter>,
}

impl Detail {
    pub fn size(&self) -> u64 {
        self.tracks.iter().fold(0, |n, t| n.saturating_add(t.size))
    }

    /// The track playing at a point in the whole, and how far into it that is.
    pub fn find(&self, at: f64) -> (usize, f64) {
        let i = self.tracks.iter().rposition(|t| t.start <= at + 0.001).unwrap_or(0);
        (i, (at - self.tracks.get(i).map_or(0.0, |t| t.start)).max(0.0))
    }
}

pub struct Server {
    pub acc: Account,
    net: Net,
}

const TICKS: f64 = 10_000_000.0;
/// Of 500 albums each.
const MOST_PAGES: usize = 200;

fn s(v: &Value, k: &str) -> String {
    match &v[k] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn n(v: &Value, k: &str) -> f64 {
    // Never below nothing, nor so much that sums and clocks go wrong.
    v[k].as_f64().map_or(0.0, |x| x.clamp(0.0, 1e15))
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}

/// What has been filled in to add a server. No `Debug`: it holds a password.
#[derive(Clone, PartialEq)]
pub struct Join {
    pub brand: Brand,
    pub url: String,
    pub user: String,
    pub password: String,
    pub pin: String,
    /// Using Jellyfin's short code in place of a password.
    pub quick: bool,
    /// The user was told that the connection isn't encrypted, and went on.
    pub plain: bool,
}

/// Accepts "music.example.com", "http://10.0.0.5:8096/" and so on, and gives the addresses to
/// try, the encrypted one first.
pub fn tidy_url(u: &str) -> Vec<String> {
    let u = u.trim().trim_end_matches('/');
    if u.starts_with("http://") || u.starts_with("https://") {
        vec![u.to_string()]
    } else {
        vec![format!("https://{u}"), format!("http://{u}")]
    }
}

/// Says no to an unencrypted address until the user has agreed to it. Nothing about them is sent
/// to find out that there is something there to ask about.
fn may_use(net: &Net, url: &str, agreed: bool) -> Res<()> {
    if agreed || !url.starts_with("http://") {
        return Ok(());
    }
    net.reach(url)?;
    Err(PLAIN.into())
}

/// Descriptions arrive as HTML from some servers.
pub fn plain(html: &str) -> String {
    let (mut out, mut tag) = (String::new(), false);
    for ch in html.chars() {
        match ch {
            '<' => {
                tag = true;
                out.push(' ');
            }
            '>' if tag => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    for (a, b) in [("&amp;", "&"), ("&quot;", "\""), ("&#39;", "'"), ("&lt;", "<"), ("&gt;", ">"), ("&nbsp;", " ")] {
        out = out.replace(a, b);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn ext_of(path_or_kind: &str) -> String {
    let e = path_or_kind.rsplit(['.', '/', ',']).next().unwrap_or("").to_lowercase();
    match e.as_str() {
        "mpeg" | "mp3" => "mp3",
        "mp4" | "m4b" | "m4a" | "mov" => "m4a",
        "flac" | "x-flac" => "flac",
        "ogg" | "oga" => "ogg",
        "opus" => "opus",
        "wav" => "wav",
        "aac" => "aac",
        _ => "mp3",
    }
    .into()
}

pub struct QuickConnect {
    pub code: String,
    secret: String,
}

impl Server {
    pub fn new(acc: Account, trust: &Trust) -> Self {
        let net = Net::new(&trust.pinned(&acc.pin));
        Server { acc, net }
    }

    fn req(&self, path: &str) -> Req {
        let a = &self.acc;
        // Paths can come from the server or from the USB drive. Without this, one like
        // "@example.com" would become part of the host's name and take the sign-in elsewhere.
        let slash = if a.brand == Brand::Subsonic || path.starts_with('/') { "" } else { "/" };
        match a.brand {
            Brand::Jellyfin => {
                Req { url: format!("{}{slash}{path}", a.url), headers: vec![Self::jelly_auth(&a.key, &a.token)] }
            }
            Brand::Audiobookshelf => Req {
                url: format!("{}{slash}{path}", a.url),
                headers: vec![("Authorization".into(), format!("Bearer {}", a.token))],
            },
            Brand::Subsonic => {
                let sep = if path.contains('?') { '&' } else { '?' };
                let who = format!("u={}&t={}&s={}&v=1.16.1&c=JelliedEel&f=json", esc(&a.user), a.token, a.extra);
                Req { url: format!("{}/rest/{path}{sep}{who}", a.url), headers: vec![] }
            }
        }
    }

    fn get(&self, path: &str) -> Res<Value> {
        let v = self.net.json(&self.req(path))?;
        if self.acc.brand != Brand::Subsonic {
            return Ok(v);
        }
        // Subsonic reports failure inside a successful answer.
        let r = &v["subsonic-response"];
        match r["status"].as_str() {
            Some("ok") => Ok(r.clone()),
            Some(_) if [40, 41, 44].contains(&(n(&r["error"], "code") as i64)) => {
                Err("That name or password isn't right.".into())
            }
            Some(_) => Err(s(&r["error"], "message")),
            None => Err("That address isn't a Subsonic server.".into()),
        }
    }

    // ---- signing in ----

    /// `salt` must be fresh and random.
    pub fn sign_in(j: &Join, key: &str, salt: &str, trust: &Trust) -> Res<Account> {
        let Join { brand, user, password, .. } = j;
        let net = Net::new(trust);
        let mut last = String::new();
        for url in tidy_url(&j.url) {
            let mut a = Account {
                key: key.into(),
                brand: *brand,
                name: String::new(),
                url: url.clone(),
                user: user.clone(),
                user_id: String::new(),
                token: String::new(),
                extra: String::new(),
                pin: trust.pin.clone(),
            };
            let tried: Res<()> = (|| {
                may_use(&net, &url, j.plain)?;
                match brand {
                    Brand::Jellyfin => Self::jelly_sign_in(&net, &mut a, j)?,
                    Brand::Audiobookshelf => Self::shelf_sign_in(&net, &mut a, j)?,
                    Brand::Subsonic => {
                        a.extra = salt.into();
                        a.token = Md5::digest(format!("{password}{salt}")).iter().map(|b| format!("{b:02x}")).collect();
                        Server { acc: a.clone(), net: net.clone() }.get("ping.view")?;
                    }
                }
                Ok(())
            })();
            match tried {
                Ok(()) => {
                    a.name = url.split("://").nth(1).unwrap_or(&url).to_string();
                    return Ok(a);
                }
                Err(e) if e == SIGNED_OUT => return Err("That name or password isn't right.".into()),
                // Trying again without encryption would give the password away.
                Err(e) if e == UNTRUSTED || e == PLAIN => return Err(e),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    // ---- browsing ----

    /// Everything of one kind, newest first.
    pub fn items(&self, kind: Kind) -> Res<Vec<Item>> {
        match (self.acc.brand, kind) {
            (Brand::Subsonic, Kind::Book) | (Brand::Audiobookshelf, Kind::Album) => Ok(vec![]),
            (Brand::Jellyfin, Kind::Album) => self.jelly_albums(),
            (Brand::Jellyfin, Kind::Book) => self.jelly_books(),
            (Brand::Audiobookshelf, Kind::Book) => self.shelf_books(),
            (Brand::Subsonic, Kind::Album) => self.sub_albums(),
        }
    }

    pub fn detail(&self, item: &Item) -> Res<Detail> {
        let (mut d, reached) = match self.acc.brand {
            Brand::Jellyfin => self.jelly_detail(item)?,
            Brand::Audiobookshelf => (self.shelf_detail(item)?, None),
            Brand::Subsonic => (self.sub_detail(item)?, None),
        };
        if d.tracks.is_empty() {
            return Err("There's nothing to play in this.".into());
        }
        let mut at = 0.0;
        for t in &mut d.tracks {
            t.start = at;
            at += t.secs;
        }
        if let Some((i, inside)) = reached {
            d.at = d.tracks.get(i).map(|t| t.start + inside);
        }
        // Without marked chapters, the files are the chapters.
        if d.chapters.is_empty() && item.kind == Kind::Book {
            d.chapters = d.tracks.iter().map(|t| Chapter { title: t.title.clone(), start: t.start }).collect();
        }
        Ok(d)
    }

    // ---- sound and pictures ----

    /// The file as it is on the server.
    pub fn file(&self, t: &Track) -> Req {
        match self.acc.brand {
            Brand::Jellyfin => self.req(&format!("/Audio/{}/stream?static=true", esc(&t.id))),
            Brand::Audiobookshelf => self.req(&t.id),
            Brand::Subsonic => self.req(&format!("stream.view?id={}&format=raw", esc(&t.id))),
        }
    }

    /// The file turned into MP3 by the server, for formats the Kindle can't decode.
    pub fn as_mp3(&self, t: &Track, from: f64) -> Option<Req> {
        match self.acc.brand {
            Brand::Jellyfin => Some(self.req(&format!(
                "/Audio/{}/stream.mp3?audioCodec=mp3&audioBitRate=192000&audioChannels=2&startTimeTicks={}",
                esc(&t.id),
                (from * TICKS) as i64
            ))),
            Brand::Subsonic => Some(self.req(&format!(
                "stream.view?id={}&format=mp3&maxBitRate=192&timeOffset={}",
                esc(&t.id),
                from as u64
            ))),
            Brand::Audiobookshelf => None,
        }
    }

    pub fn cover(&self, item: &Item, track: Option<&Track>, side: u32) -> Res<Vec<u8>> {
        let r = match self.acc.brand {
            Brand::Jellyfin => {
                let id = if item.id.starts_with("folder:") { track.map_or("", |t| &t.id) } else { &item.id };
                self.req(&format!("/Items/{}/Images/Primary?maxWidth={side}&quality=85&format=Jpg", esc(id)))
            }
            Brand::Audiobookshelf => self.req(&format!("/api/items/{}/cover?width={side}&format=jpeg", esc(&item.id))),
            Brand::Subsonic => self.req(&format!("getCoverArt.view?id={}&size={side}", esc(&item.id))),
        };
        self.net.bytes(&r, 8 << 20)
    }

    // ---- telling the server where the listener is ----

    pub fn report(&self, item: &Item, d: &Detail, at: f64, state: Report) -> Res<()> {
        let (i, inside) = d.find(at);
        let Some(t) = d.tracks.get(i) else { return Ok(()) };
        match self.acc.brand {
            Brand::Jellyfin => self.jelly_report(t, inside, state),
            Brand::Audiobookshelf => self.shelf_report(item, at),
            Brand::Subsonic => self.sub_report(t, inside, state),
        }
    }

    /// Does nothing but find out whether the sign-in still works.
    pub fn ping(&self) -> Res<()> {
        let path = match self.acc.brand {
            Brand::Jellyfin => "/Users/Me",
            Brand::Audiobookshelf => "/api/me",
            Brand::Subsonic => "ping.view",
        };
        self.get(path).map(|_| ())
    }

    pub fn net(&self) -> &Net {
        &self.net
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Report {
    Started,
    Going,
    Paused,
    Stopped,
}
