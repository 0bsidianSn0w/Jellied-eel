//! Audiobookshelf: audiobooks.

use super::*;

impl Server {
    pub(super) fn shelf_sign_in(net: &Net, a: &mut Account, j: &Join) -> Res<()> {
        let r = Req { url: format!("{}/login", a.url), headers: vec![("x-return-tokens".into(), "true".into())] };
        let v = net.send("POST", &r, &json!({"username": j.user, "password": j.password}))?;
        let u = &v["user"];
        a.user_id = s(u, "id");
        a.extra = s(u, "refreshToken");
        // Servers from before 2.26 only have the long-lived token.
        a.token = Some(s(u, "accessToken")).filter(|t| !t.is_empty()).unwrap_or_else(|| s(u, "token"));
        if a.token.is_empty() {
            return Err("That address isn't an Audiobookshelf server.".into());
        }
        Ok(())
    }

    /// Swaps Audiobookshelf's short-lived token for a new one. The caller saves the account.
    pub fn refresh(&mut self) -> Res<()> {
        if self.acc.brand != Brand::Audiobookshelf || self.acc.extra.is_empty() {
            return Err(SIGNED_OUT.into());
        }
        let r = Req {
            url: format!("{}/auth/refresh", self.acc.url),
            headers: vec![("x-refresh-token".into(), self.acc.extra.clone())],
        };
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

    pub(super) fn shelf_books(&self) -> Res<Vec<Item>> {
        let key = &self.acc.key;
        let mut out: Vec<Item> = Vec::new();
        let me = self.get("/api/me")?;
        let at: HashMap<String, f64> = list(&me["mediaProgress"])
            .iter()
            .filter(|p| p["isFinished"] != json!(true) && p["episodeId"].is_null())
            .map(|p| (s(p, "libraryItemId"), n(p, "currentTime")))
            .collect();
        let libs = self.get("/api/libraries")?;
        for l in list(&libs["libraries"]).iter().filter(|l| l["mediaType"] == "book") {
            let v =
                self.get(&format!("/api/libraries/{}/items?limit=0&minified=1&sort=addedAt&desc=1", esc(&s(l, "id"))))?;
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
                    kind: Kind::Book,
                    title: s(&m["metadata"], "title"),
                    by: s(&m["metadata"], "authorName"),
                    reader: s(&m["metadata"], "narratorName"),
                    secs: n(m, "duration"),
                    size: n(m, "size") as u64,
                });
            }
        }
        Ok(out)
    }

    pub(super) fn shelf_detail(&self, item: &Item) -> Res<Detail> {
        let mut d = Detail::default();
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
        Ok(d)
    }

    pub(super) fn shelf_report(&self, item: &Item, at: f64) -> Res<()> {
        let done = item.secs > 0.0 && at >= item.secs - 5.0;
        let part = if item.secs > 0.0 { at / item.secs } else { 0.0 };
        let body = json!({"currentTime": at, "duration": item.secs, "progress": part, "isFinished": done});
        self.net.send("PATCH", &self.req(&format!("/api/me/progress/{}", esc(&item.id))), &body).map(|_| ())
    }
}
