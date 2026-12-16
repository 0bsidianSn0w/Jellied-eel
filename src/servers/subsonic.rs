//! Navidrome and everything else that speaks Subsonic: music.

use super::*;

impl Server {
    pub(super) fn sub_albums(&self) -> Res<Vec<Item>> {
        let key = &self.acc.key;
        let mut out: Vec<Item> = Vec::new();
        for _ in 0..MOST_PAGES {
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
                    kind: Kind::Album,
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
        }
        Ok(out)
    }

    pub(super) fn sub_detail(&self, item: &Item) -> Res<Detail> {
        let mut d = Detail::default();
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
        Ok(d)
    }

    pub(super) fn sub_report(&self, t: &Track, inside: f64, state: Report) -> Res<()> {
        // Counted as played at the halfway point; "now playing" at the start.
        if state == Report::Started || (state == Report::Stopped && inside > t.secs / 2.0) {
            self.get(&format!("scrobble.view?id={}&submission={}", esc(&t.id), state == Report::Stopped))?;
        }
        Ok(())
    }
}
