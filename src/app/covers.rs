//! The pictures: fetched in the background, the latest wanted first, and the recent ones kept.

use super::*;

type Wanted = (Item, Option<Arc<Detail>>);

/// Fetches covers in the background, the latest wanted first, and keeps the recent ones.
pub(super) struct Covers {
    have: Mutex<(HashMap<String, Art>, VecDeque<String>)>,
    want: Mutex<(Vec<Wanted>, HashSet<String>)>,
    bell: std::sync::Condvar,
}

const IN_MEMORY: usize = 48;

impl Covers {
    pub(super) fn start(hub: Arc<Hub>, dir: std::path::PathBuf, tx: Sender<Msg>) -> Arc<Covers> {
        let c = Arc::new(Covers { have: Default::default(), want: Default::default(), bell: Default::default() });
        for _ in 0..2 {
            let (c, hub, dir, tx) = (c.clone(), hub.clone(), dir.clone(), tx.clone());
            std::thread::spawn(move || loop {
                let (item, d) = {
                    let mut w = c.want.lock().unwrap();
                    loop {
                        match w.0.pop() {
                            Some(x) => break x,
                            None => w = c.bell.wait(w).unwrap(),
                        }
                    }
                };
                let key = key_of(&item);
                let file = dir.join(crate::store::safe(&key));
                let kept = std::fs::read(&file).ok();
                let fresh = kept.is_none();
                let data = kept.or_else(|| hub.cover(&item, d.as_deref()).ok());
                let img = data.as_deref().and_then(picture);
                if let (true, true, Some(b), Ok(sp)) = (fresh, img.is_some(), &data, hub.store.space()) {
                    // Covers are small, but they respect the reserve like anything else.
                    if b.len() < 400_000 && sp.usable() > 20_000_000 && std::fs::create_dir_all(&dir).is_ok() {
                        trim(&dir);
                        let _ = std::fs::write(&file, b);
                    }
                }
                if tx.send(Msg::Cover(key, img)).is_err() {
                    return;
                }
            });
        }
        c
    }

    pub(super) fn get(&self, i: &Item, d: Option<&Arc<Detail>>) -> Art {
        let key = key_of(i);
        if let Some(a) = self.have.lock().unwrap().0.get(&key) {
            return a.clone();
        }
        let mut w = self.want.lock().unwrap();
        if w.1.insert(key) {
            w.0.push((i.clone(), d.cloned()));
            self.bell.notify_one();
        }
        None
    }

    pub(super) fn put(&self, key: String, img: Option<Image>) {
        self.want.lock().unwrap().1.remove(&key);
        let mut h = self.have.lock().unwrap();
        h.0.insert(key.clone(), img.map(Arc::new));
        h.1.push_back(key);
        while h.1.len() > IN_MEMORY {
            if let Some(old) = h.1.pop_front() {
                h.0.remove(&old);
            }
        }
    }
}

/// Keeps the folder of covers from growing without end.
fn trim(dir: &std::path::Path) {
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if all.len() > 400 {
        all.sort();
        for (_, p) in &all[..100] {
            let _ = std::fs::remove_file(p);
        }
    }
}

pub fn picture(b: &[u8]) -> Option<Image> {
    // Pictures come from anywhere, and a bad one is only worth doing without.
    std::panic::catch_unwind(|| decode(b)).ok()?
}

fn decode(b: &[u8]) -> Option<Image> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok()?;
    let mut lim = image::Limits::default();
    // Covers inside files can be any size, and some Kindles have very little memory.
    lim.max_alloc = Some(48 << 20);
    r.limits(lim);
    let i = r.decode().ok()?;
    let i = if i.width().max(i.height()) > 1100 { i.thumbnail(1000, 1000) } else { i };
    let g = i.to_luma8();
    Some(Image { w: g.width() as usize, h: g.height() as usize, px: g.into_raw() })
}
