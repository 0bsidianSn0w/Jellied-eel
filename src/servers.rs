//! Jellyfin, Audiobookshelf and Subsonic (Navidrome), behind one interface.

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

    fn jelly_auth(key: &str, token: &str) -> (String, String) {
        let t = if token.is_empty() { String::new() } else { format!(", Token=\"{token}\"") };
        let v = format!("MediaBrowser Client=\"Jellied Eel\", Device=\"Kindle\", DeviceId=\"jellied-eel-{key}\", Version=\"{}\"{t}", env!("CARGO_PKG_VERSION"));
        ("Authorization".into(), v)
    }

    fn req(&self, path: &str) -> Req {
        let a = &self.acc;
        // Paths can come from the server or from the USB drive. Without this, one like
        // "@example.com" would become part of the host's name and take the sign-in elsewhere.
        let slash = if a.brand == Brand::Subsonic || path.starts_with('/') { "" } else { "/" };
        match a.brand {
            Brand::Jellyfin => Req { url: format!("{}{slash}{path}", a.url), headers: vec![Self::jelly_auth(&a.key, &a.token)] },
            Brand::Audiobookshelf => {
                Req { url: format!("{}{slash}{path}", a.url), headers: vec![("Authorization".into(), format!("Bearer {}", a.token))] }
            }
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
            Some(_) if [40, 41, 44].contains(&(n(&r["error"], "code") as i64)) => Err("That name or password isn't right.".into()),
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
                    Brand::Jellyfin => {
                        let r = Req { url: format!("{url}/Users/AuthenticateByName"), headers: vec![Self::jelly_auth(key, "")] };
                        let v = net.send("POST", &r, &json!({"Username": user, "Pw": password}))?;
                        Self::jelly_signed(&mut a, &v)?;
                    }
                    Brand::Audiobookshelf => {
                        let r = Req { url: format!("{url}/login"), headers: vec![("x-return-tokens".into(), "true".into())] };
                        let v = net.send("POST", &r, &json!({"username": user, "password": password}))?;
                        let u = &v["user"];
                        a.user_id = s(u, "id");
                        a.extra = s(u, "refreshToken");
                        // Servers from before 2.26 only have the long-lived token.
                        a.token = Some(s(u, "accessToken")).filter(|t| !t.is_empty()).unwrap_or_else(|| s(u, "token"));
                        if a.token.is_empty() {
                            return Err("That address isn't an Audiobookshelf server.".into());
                        }
                    }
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

    fn jelly_signed(a: &mut Account, v: &Value) -> Res<()> {
        a.token = s(v, "AccessToken");
        a.user_id = s(&v["User"], "Id");
        a.user = s(&v["User"], "Name");
        if a.token.is_empty() { Err("That address isn't a Jellyfin server.".into()) } else { Ok(()) }
    }

    /// Jellyfin's sign-in with a short code, which spares typing on e-ink.
    pub fn quick_start(j: &Join, key: &str, trust: &Trust) -> Res<(String, QuickConnect)> {
        let net = Net::new(trust);
        let mut last = String::new();
        for url in tidy_url(&j.url) {
            let r = Req { url: format!("{url}/QuickConnect/Initiate"), headers: vec![Self::jelly_auth(key, "")] };
            match may_use(&net, &url, j.plain).and_then(|_| net.send("POST", &r, &json!({}))) {
                Ok(v) if v["Code"].is_string() => return Ok((url, QuickConnect { code: s(&v, "Code"), secret: s(&v, "Secret") })),
                Ok(_) => last = "That address isn't a Jellyfin server.".into(),
                Err(e) if e == SIGNED_OUT => return Err("Quick Connect is turned off on that server.".into()),
                Err(e) if e == UNTRUSTED || e == PLAIN => return Err(e),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// `None` until the code has been approved.
    pub fn quick_poll(url: &str, key: &str, q: &QuickConnect, trust: &Trust) -> Res<Option<Account>> {
        let net = Net::new(trust);
        let h = vec![Self::jelly_auth(key, "")];
        let v = net.json(&Req { url: format!("{url}/QuickConnect/Connect?secret={}", esc(&q.secret)), headers: h.clone() })?;
        if v["Authenticated"] != json!(true) {
            return Ok(None);
        }
        let v = net.send("POST", &Req { url: format!("{url}/Users/AuthenticateWithQuickConnect"), headers: h }, &json!({"Secret": q.secret}))?;
        let mut a = Account {
            key: key.into(),
            brand: Brand::Jellyfin,
            name: url.split("://").nth(1).unwrap_or(url).to_string(),
            url: url.into(),
            user: String::new(),
            user_id: String::new(),
            token: String::new(),
            extra: String::new(),
            pin: trust.pin.clone(),
        };
        Self::jelly_signed(&mut a, &v)?;
        Ok(Some(a))
    }

    /// Swaps Audiobookshelf's short-lived token for a new one. The caller saves the account.
    pub fn refresh(&mut self) -> Res<()> {
        if self.acc.brand != Brand::Audiobookshelf || self.acc.extra.is_empty() {
            return Err(SIGNED_OUT.into());
        }
        let r = Req { url: format!("{}/auth/refresh", self.acc.url), headers: vec![("x-refresh-token".into(), self.acc.extra.clone())] };
        let v = self.net.send("POST", &r, &json!({}))?;
        let t = s(&v["user"], "accessToken");
        if t.is_empty() {
            return Err(SIGNED_OUT.into());
        }
        self.acc.token = t;
        let again = s(&v["user"], "refreshToken");
        if !again.is_empty() {
            self.acc.extra = again;
        }
        Ok(())
    }

    // ---- browsing ----

    /// Everything of one kind, newest first.
    pub fn items(&self, kind: Kind) -> Res<Vec<Item>> {
        let key = &self.acc.key;
        let mut out = Vec::new();
        match (self.acc.brand, kind) {
            (Brand::Subsonic, Kind::Book) | (Brand::Audiobookshelf, Kind::Album) => {}
            (Brand::Jellyfin, Kind::Album) => {
                let v = self.get(&format!("/Items?userId={}&IncludeItemTypes=MusicAlbum&Recursive=true&SortBy=DateCreated&SortOrder=Descending&EnableImages=false", esc(&self.acc.user_id)))?;
                for i in list(&v["Items"]) {
                    out.push(Item {
                        server: key.clone(),
                        id: s(i, "Id"),
                        kind,
                        title: s(i, "Name"),
                        by: s(i, "AlbumArtist"),
                        reader: String::new(),
                        secs: n(i, "RunTimeTicks") / TICKS,
                        size: 0,
                        at: 0.0,
                    });
                }
            }
            (Brand::Jellyfin, Kind::Book) => {
                let v = self.get(&format!("/Items?userId={}&IncludeItemTypes=AudioBook&Recursive=true&SortBy=DateCreated&SortOrder=Descending&Fields=ParentId,MediaSources", esc(&self.acc.user_id)))?;
                // A book in many files is many AudioBooks to Jellyfin; those in one folder
                // that share an album name belong together.
                let mut seen: HashMap<String, usize> = HashMap::new();
                let all = list(&v["Items"]);
                let group = |i: &Value| format!("{}/{}", s(i, "ParentId"), s(i, "Album"));
                let mut count: HashMap<String, usize> = HashMap::new();
                for i in all.iter().filter(|i| !s(i, "Album").is_empty()) {
                    *count.entry(group(i)).or_default() += 1;
                }
                for i in all {
                    let g = group(i);
                    let many = count.get(&g).copied().unwrap_or(0) > 1;
                    let secs = n(i, "RunTimeTicks") / TICKS;
                    let size = n(&i["MediaSources"][0], "Size") as u64;
                    if many {
                        if let Some(&at) = seen.get(&g) {
                            let b: &mut Item = &mut out[at];
                            b.secs += secs;
                            b.size = b.size.saturating_add(size);
                            continue;
                        }
                        seen.insert(g.clone(), out.len());
                    }
                    out.push(Item {
                        server: key.clone(),
                        id: if many { format!("folder:{g}") } else { s(i, "Id") },
                        kind,
                        title: if many { s(i, "Album") } else { s(i, "Name") },
                        by: Some(s(i, "AlbumArtist")).filter(|x| !x.is_empty()).unwrap_or_else(|| i["Artists"][0].as_str().unwrap_or("").into()),
                        reader: String::new(),
                        secs,
                        size,
                        at: if many { 0.0 } else { n(&i["UserData"], "PlaybackPositionTicks") / TICKS },
                    });
                }
            }
            (Brand::Audiobookshelf, Kind::Book) => {
                let me = self.get("/api/me")?;
                let at: HashMap<String, f64> = list(&me["mediaProgress"])
                    .iter()
                    .filter(|p| p["isFinished"] != json!(true) && p["episodeId"].is_null())
                    .map(|p| (s(p, "libraryItemId"), n(p, "currentTime")))
                    .collect();
                let libs = self.get("/api/libraries")?;
                for l in list(&libs["libraries"]).iter().filter(|l| l["mediaType"] == "book") {
                    let v = self.get(&format!("/api/libraries/{}/items?limit=0&minified=1&sort=addedAt&desc=1", esc(&s(l, "id"))))?;
                    for i in list(&v["results"]) {
                        let m = &i["media"];
                        // Ebooks live in the same libraries.
                        if n(m, "duration") <= 0.0 {
                            continue;
                        }
                        let id = s(i, "id");
                        out.push(Item {
                            server: key.clone(),
                            at: at.get(&id).copied().unwrap_or(0.0),
                            id,
                            kind,
                            title: s(&m["metadata"], "title"),
                            by: s(&m["metadata"], "authorName"),
                            reader: s(&m["metadata"], "narratorName"),
                            secs: n(m, "duration"),
                            size: n(m, "size") as u64,
                        });
                    }
                }
            }
            (Brand::Subsonic, Kind::Album) => for _ in 0..MOST_PAGES {
                let v = self.get(&format!("getAlbumList2.view?type=newest&size=500&offset={}", out.len()))?;
                let page = list(&v["albumList2"]["album"]);
                // A server that ignores where to start would send the same page for ever.
                if page.first().is_some_and(|a| out.iter().any(|i| i.id == s(a, "id"))) {
                    break;
                }
                for a in page {
                    out.push(Item {
                        server: key.clone(),
                        id: s(a, "id"),
                        kind,
                        title: s(a, "name"),
                        by: s(a, "artist"),
                        reader: String::new(),
                        secs: n(a, "duration"),
                        size: 0,
                        at: 0.0,
                    });
                }
                if page.len() < 500 {
                    break;
                }
            },
        }
        Ok(out)
    }

    pub fn detail(&self, item: &Item) -> Res<Detail> {
        let mut d = Detail::default();
        let mut reached: Option<(usize, f64)> = None;
        match self.acc.brand {
            Brand::Jellyfin => {
                let u = &esc(&self.acc.user_id);
                let fields = "Fields=MediaSources,Overview,Chapters";
                let rows: Vec<Value> = if let Some(g) = item.id.strip_prefix("folder:") {
                    let (parent, album) = g.split_once('/').unwrap_or((g, ""));
                    let v = self.get(&format!("/Items?userId={u}&ParentId={}&IncludeItemTypes=AudioBook&SortBy=ParentIndexNumber,IndexNumber,SortName&{fields}", esc(parent)))?;
                    list(&v["Items"]).iter().filter(|i| s(i, "Album") == album).cloned().collect()
                } else if item.kind == Kind::Album {
                    let v = self.get(&format!("/Items?userId={u}&ParentId={}&IncludeItemTypes=Audio&SortBy=ParentIndexNumber,IndexNumber,SortName&{fields}", esc(&item.id)))?;
                    list(&v["Items"]).to_vec()
                } else {
                    vec![self.get(&format!("/Items/{}?userId={u}&{fields}", esc(&item.id)))?]
                };
                // Of a book in many files, the last one begun says where the listener is.
                for (n_, i) in rows.iter().enumerate().filter(|_| item.kind == Kind::Book) {
                    let u = &i["UserData"];
                    let p = n(u, "PlaybackPositionTicks") / TICKS;
                    if p > 0.0 {
                        reached = Some((n_, p));
                    } else if u["Played"] == json!(true) && n_ + 1 < rows.len() {
                        reached = Some((n_ + 1, 0.0));
                    }
                }
                for i in &rows {
                    let m = &i["MediaSources"][0];
                    d.tracks.push(Track {
                        id: s(i, "Id"),
                        title: s(i, "Name"),
                        by: i["Artists"][0].as_str().unwrap_or(&item.by).into(),
                        secs: n(i, "RunTimeTicks") / TICKS,
                        start: 0.0,
                        size: n(m, "Size") as u64,
                        ext: ext_of(&s(m, "Container")),
                    });
                }
                if rows.len() == 1 {
                    d.about = plain(&s(&rows[0], "Overview"));
                    for c in list(&rows[0]["Chapters"]) {
                        d.chapters.push(Chapter { title: s(c, "Name"), start: n(c, "StartPositionTicks") / TICKS });
                    }
                }
            }
            Brand::Audiobookshelf => {
                let v = self.get(&format!("/api/items/{}?expanded=1", esc(&item.id)))?;
                let m = &v["media"];
                d.about = plain(&s(&m["metadata"], "description"));
                for t in list(&m["tracks"]) {
                    d.tracks.push(Track {
                        // The address of the file; it already includes the item.
                        id: s(t, "contentUrl"),
                        title: s(t, "title"),
                        by: item.by.clone(),
                        secs: n(t, "duration"),
                        start: 0.0,
                        size: n(&t["metadata"], "size") as u64,
                        ext: ext_of(&s(t, "mimeType")),
                    });
                }
                for c in list(&m["chapters"]) {
                    d.chapters.push(Chapter { title: s(c, "title"), start: n(c, "start") });
                }
            }
            Brand::Subsonic => {
                let v = self.get(&format!("getAlbum.view?id={}", esc(&item.id)))?;
                for t in list(&v["album"]["song"]) {
                    d.tracks.push(Track {
                        id: s(t, "id"),
                        title: s(t, "title"),
                        by: s(t, "artist"),
                        secs: n(t, "duration"),
                        start: 0.0,
                        size: n(t, "size") as u64,
                        ext: ext_of(&s(t, "suffix")),
                    });
                }
            }
        }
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
            Brand::Jellyfin => Some(self.req(&format!("/Audio/{}/stream.mp3?audioCodec=mp3&audioBitRate=192000&audioChannels=2&startTimeTicks={}", esc(&t.id), (from * TICKS) as i64))),
            Brand::Subsonic => Some(self.req(&format!("stream.view?id={}&format=mp3&maxBitRate=192&timeOffset={}", esc(&t.id), from as u64))),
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
            Brand::Jellyfin => {
                let path = match state {
                    Report::Started => "/Sessions/Playing",
                    Report::Going | Report::Paused => "/Sessions/Playing/Progress",
                    Report::Stopped => "/Sessions/Playing/Stopped",
                };
                let body = json!({"ItemId": t.id, "PositionTicks": (inside * TICKS) as i64, "IsPaused": state == Report::Paused, "CanSeek": true, "PlayMethod": "DirectPlay"});
                self.net.send("POST", &self.req(path), &body)?;
            }
            Brand::Audiobookshelf => {
                let done = item.secs > 0.0 && at >= item.secs - 5.0;
                let body = json!({"currentTime": at, "duration": item.secs, "progress": if item.secs > 0.0 { at / item.secs } else { 0.0 }, "isFinished": done});
                self.net.send("PATCH", &self.req(&format!("/api/me/progress/{}", esc(&item.id))), &body)?;
            }
            Brand::Subsonic => {
                // Counted as played at the halfway point; "now playing" at the start.
                if state == Report::Started || (state == Report::Stopped && inside > t.secs / 2.0) {
                    self.get(&format!("scrobble.view?id={}&submission={}", esc(&t.id), state == Report::Stopped))?;
                }
            }
        }
        Ok(())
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
