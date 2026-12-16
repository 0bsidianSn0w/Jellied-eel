//! Jellyfin: music and audiobooks.

use super::*;

const NEWEST: &str = "Recursive=true&SortBy=DateCreated&SortOrder=Descending";
const IN_ORDER: &str = "SortBy=ParentIndexNumber,IndexNumber,SortName";

impl Server {
    pub(super) fn jelly_auth(key: &str, token: &str) -> (String, String) {
        let t = if token.is_empty() { String::new() } else { format!(", Token=\"{token}\"") };
        let v = format!(
            "MediaBrowser Client=\"Jellied Eel\", Device=\"Kindle\", DeviceId=\"jellied-eel-{key}\", Version=\"{}\"{t}",
            env!("CARGO_PKG_VERSION")
        );
        ("Authorization".into(), v)
    }

    pub(super) fn jelly_sign_in(net: &Net, a: &mut Account, j: &Join) -> Res<()> {
        let r = Req { url: format!("{}/Users/AuthenticateByName", a.url), headers: vec![Self::jelly_auth(&a.key, "")] };
        let v = net.send("POST", &r, &json!({"Username": j.user, "Pw": j.password}))?;
        Self::jelly_signed(a, &v)
    }

    pub(super) fn jelly_signed(a: &mut Account, v: &Value) -> Res<()> {
        a.token = s(v, "AccessToken");
        a.user_id = s(&v["User"], "Id");
        a.user = s(&v["User"], "Name");
        if a.token.is_empty() {
            Err("That address isn't a Jellyfin server.".into())
        } else {
            Ok(())
        }
    }

    /// Jellyfin's sign-in with a short code, which spares typing on e-ink.
    pub fn quick_start(j: &Join, key: &str, trust: &Trust) -> Res<(String, QuickConnect)> {
        let net = Net::new(trust);
        let mut last = String::new();
        for url in tidy_url(&j.url) {
            let r = Req { url: format!("{url}/QuickConnect/Initiate"), headers: vec![Self::jelly_auth(key, "")] };
            match may_use(&net, &url, j.plain).and_then(|_| net.send("POST", &r, &json!({}))) {
                Ok(v) if v["Code"].is_string() => {
                    return Ok((url, QuickConnect { code: s(&v, "Code"), secret: s(&v, "Secret") }))
                }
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
        let v = net
            .json(&Req { url: format!("{url}/QuickConnect/Connect?secret={}", esc(&q.secret)), headers: h.clone() })?;
        if v["Authenticated"] != json!(true) {
            return Ok(None);
        }
        let v = net.send(
            "POST",
            &Req { url: format!("{url}/Users/AuthenticateWithQuickConnect"), headers: h },
            &json!({"Secret": q.secret}),
        )?;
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

    pub(super) fn jelly_albums(&self) -> Res<Vec<Item>> {
        let key = &self.acc.key;
        let mut out: Vec<Item> = Vec::new();
        let v = self.get(&format!(
            "/Items?userId={}&IncludeItemTypes=MusicAlbum&{NEWEST}&EnableImages=false",
            esc(&self.acc.user_id)
        ))?;
        for i in list(&v["Items"]) {
            out.push(Item {
                server: key.clone(),
                id: s(i, "Id"),
                kind: Kind::Album,
                title: s(i, "Name"),
                by: s(i, "AlbumArtist"),
                reader: String::new(),
                secs: n(i, "RunTimeTicks") / TICKS,
                size: 0,
                at: 0.0,
            });
        }
        Ok(out)
    }

    pub(super) fn jelly_books(&self) -> Res<Vec<Item>> {
        let key = &self.acc.key;
        let mut out: Vec<Item> = Vec::new();
        let v = self.get(&format!(
            "/Items?userId={}&IncludeItemTypes=AudioBook&{NEWEST}&Fields=ParentId,MediaSources",
            esc(&self.acc.user_id)
        ))?;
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
                    let b = &mut out[at];
                    b.secs += secs;
                    b.size = b.size.saturating_add(size);
                    continue;
                }
                seen.insert(g.clone(), out.len());
            }
            out.push(Item {
                server: key.clone(),
                id: if many { format!("folder:{g}") } else { s(i, "Id") },
                kind: Kind::Book,
                title: if many { s(i, "Album") } else { s(i, "Name") },
                by: Some(s(i, "AlbumArtist"))
                    .filter(|x| !x.is_empty())
                    .unwrap_or_else(|| i["Artists"][0].as_str().unwrap_or("").into()),
                reader: String::new(),
                secs,
                size,
                at: if many { 0.0 } else { n(&i["UserData"], "PlaybackPositionTicks") / TICKS },
            });
        }
        Ok(out)
    }

    /// With the file and the place in it that the listener has reached.
    pub(super) fn jelly_detail(&self, item: &Item) -> Res<(Detail, Option<(usize, f64)>)> {
        let mut d = Detail::default();
        let mut reached = None;
        let u = &esc(&self.acc.user_id);
        let fields = "Fields=MediaSources,Overview,Chapters";
        let rows: Vec<Value> = if let Some(g) = item.id.strip_prefix("folder:") {
            let (parent, album) = g.split_once('/').unwrap_or((g, ""));
            let v = self.get(&format!(
                "/Items?userId={u}&ParentId={}&IncludeItemTypes=AudioBook&{IN_ORDER}&{fields}",
                esc(parent)
            ))?;
            list(&v["Items"]).iter().filter(|i| s(i, "Album") == album).cloned().collect()
        } else if item.kind == Kind::Album {
            let v = self.get(&format!(
                "/Items?userId={u}&ParentId={}&IncludeItemTypes=Audio&{IN_ORDER}&{fields}",
                esc(&item.id)
            ))?;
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
        Ok((d, reached))
    }

    pub(super) fn jelly_report(&self, t: &Track, inside: f64, state: Report) -> Res<()> {
        let path = match state {
            Report::Started => "/Sessions/Playing",
            Report::Going | Report::Paused => "/Sessions/Playing/Progress",
            Report::Stopped => "/Sessions/Playing/Stopped",
        };
        let body = json!({
            "ItemId": t.id,
            "PositionTicks": (inside * TICKS) as i64,
            "IsPaused": state == Report::Paused,
            "CanSeek": true,
            "PlayMethod": "DirectPlay",
        });
        self.net.send("POST", &self.req(path), &body).map(|_| ())
    }
}
