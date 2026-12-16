//! What is kept on the Kindle, and the guard that stops it filling up.
//!
//! The rule: free space never goes below the reserve because of us. It is checked three
//! times: before a download is accepted (counting what earlier ones have still to fetch),
//! again when it starts, and while it is being written, since books can arrive from Amazon
//! or over USB in the meantime.

use crate::net::{Net, Req, Res};
use crate::screens::{bytes, Space};
use crate::servers::{Detail, Item};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The user's storage is FAT32, which can't hold a file of 4 GiB or more.
const BIGGEST_FILE: u64 = (4 << 30) - 1;
/// How often free space is measured while writing.
const STEP: u64 = 2 << 20;

pub type Disk = Arc<dyn Fn(&Path) -> Option<(u64, u64)> + Send + Sync>;

/// Total and free bytes of the filesystem holding `p`.
pub fn real_disk() -> Disk {
    Arc::new(|p| {
        let c = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()).ok()?;
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: `c` is a valid C string and `st` is a statvfs to be filled in.
        if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
            return None;
        }
        let unit = st.f_frsize as u64;
        Some((st.f_blocks as u64 * unit, st.f_bavail as u64 * unit))
    })
}

/// A tenth of the storage, but at least 250 MB (the wiki: installers need 220 MB) and at
/// most 1 GB.
pub fn default_reserve(total: u64) -> u64 {
    (total / 10).clamp(250_000_000, 1_000_000_000)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Kept {
    pub item: Item,
    pub detail: Detail,
    pub done: bool,
    /// Why it stopped, when it did.
    #[serde(default)]
    pub trouble: Option<String>,
}

#[derive(Default)]
struct State {
    kept: Vec<Kept>,
    cancel: Option<(String, String)>,
}

/// Gives the address of one file of an item, and the connection to ask for it on.
pub type Find<'a> = dyn Fn(&Item, usize, &Detail) -> Option<(Net, Req)> + 'a;

pub struct Store {
    root: PathBuf,
    disk: Disk,
    reserve: Mutex<Option<u64>>,
    state: Mutex<State>,
    pub stop: AtomicBool,
}

/// Server ids become folder names, so only harmless characters get through. The hash keeps
/// two different ids from landing in the same folder.
pub fn safe(id: &str) -> String {
    let clean: String =
        id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(40).collect();
    let h = id.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{clean}-{:08x}", h as u32)
}

impl Store {
    pub fn open(root: &Path, disk: Disk, reserve: Option<u64>) -> Res<Arc<Store>> {
        fs::create_dir_all(root).map_err(|_| "Can't write to the Kindle's storage.".to_string())?;
        let mut kept = Vec::new();
        for server in fs::read_dir(root).into_iter().flatten().flatten() {
            for item in fs::read_dir(server.path()).into_iter().flatten().flatten() {
                if let Some(k) =
                    fs::read(item.path().join("item.json")).ok().and_then(|b| serde_json::from_slice::<Kept>(&b).ok())
                {
                    kept.push(k);
                }
            }
        }
        kept.sort_by(|a: &Kept, b| a.item.title.cmp(&b.item.title));
        Ok(Arc::new(Store {
            root: root.into(),
            disk,
            reserve: Mutex::new(reserve),
            state: Mutex::new(State { kept, cancel: None }),
            stop: AtomicBool::new(false),
        }))
    }

    pub fn set_reserve(&self, n: Option<u64>) {
        *self.reserve.lock().unwrap() = n;
    }

    fn dir(&self, i: &Item) -> PathBuf {
        self.root.join(safe(&i.server)).join(safe(&i.id))
    }

    fn file(&self, i: &Item, d: &Detail, n: usize) -> PathBuf {
        self.dir(i).join(format!("{:03}.{}", n + 1, safe_ext(&d.tracks[n].ext)))
    }

    /// Bytes on disk, and bytes still to come.
    fn progress(&self, k: &Kept) -> (u64, u64) {
        let (mut have, mut left) = (0, 0);
        for (n, t) in k.detail.tracks.iter().enumerate() {
            let f = self.file(&k.item, &k.detail, n);
            if let Ok(m) = fs::metadata(&f) {
                have += m.len();
            } else {
                let part = fs::metadata(part_of(&f)).map_or(0, |m| m.len());
                have += part;
                left = t.size.saturating_sub(part).saturating_add(left);
            }
        }
        (have, left)
    }

    fn space_of(&self, s: &State) -> Res<Space> {
        let (total, free) = (self.disk)(&self.root).ok_or("Can't measure the Kindle's free space.")?;
        let reserve = self.reserve.lock().unwrap().unwrap_or_else(|| default_reserve(total));
        let (mut ours, mut queued) = (0, 0);
        for k in &s.kept {
            let (have, left) = self.progress(k);
            ours += have;
            if !k.done && k.trouble.is_none() {
                queued = left.saturating_add(queued);
            }
        }
        Ok(Space { total, free, ours, reserve, queued })
    }

    pub fn space(&self) -> Res<Space> {
        self.space_of(&self.state.lock().unwrap())
    }

    /// Writes a small file, whole or not at all, if that leaves the reserve alone.
    pub fn put(&self, f: &Path, body: &[u8]) -> Res<()> {
        let no = |_| "Can't write to the Kindle's storage.".to_string();
        if body.len() as u64 > self.space()?.usable() {
            return Err("The Kindle is too full to add books to its home screen.".into());
        }
        fs::create_dir_all(f.parent().unwrap_or(&self.root)).map_err(no)?;
        let tmp = part_of(f);
        fs::write(&tmp, body).and_then(|_| fs::rename(&tmp, f)).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            no(e)
        })
    }

    /// Accepts a download, or says why not. Nothing is written until it is accepted.
    pub fn keep(&self, item: &Item, detail: &Detail) -> Res<()> {
        let mut s = self.state.lock().unwrap();
        if detail.tracks.iter().any(|t| t.size == 0) {
            return Err("The server won't say how big this is, so it can't be kept safely. Streaming works.".into());
        }
        if detail.tracks.iter().any(|t| t.size > BIGGEST_FILE) {
            return Err("One of the files is over 4 GB, which the Kindle's storage can't hold. Streaming works.".into());
        }
        let same = |k: &Kept| k.item.server == item.server && k.item.id == item.id;
        if let Some(k) = s.kept.iter().find(|k| same(k)) {
            if k.done || k.trouble.is_none() {
                return Ok(());
            }
        }
        let fresh = Kept { item: item.clone(), detail: detail.clone(), done: false, trouble: None };
        let need = self.progress(&fresh).1;
        let room = self.space_of(&s)?.usable();
        if need > room {
            return Err(format!("Not enough room: this needs {} and {} is left.", bytes(need), bytes(room)));
        }
        fs::create_dir_all(self.dir(item)).map_err(|_| "Can't write to the Kindle's storage.".to_string())?;
        self.save(&fresh)?;
        s.kept.retain(|k| !same(k));
        s.kept.push(fresh);
        Ok(())
    }

    fn save(&self, k: &Kept) -> Res<()> {
        let f = self.dir(&k.item).join("item.json");
        let tmp = part_of(&f);
        let body = serde_json::to_vec(k).map_err(|e| e.to_string())?;
        fs::write(&tmp, body)
            .and_then(|_| fs::rename(&tmp, &f))
            .map_err(|_| "Can't write to the Kindle's storage.".into())
    }

    pub fn delete(&self, server: &str, id: &str) -> Res<()> {
        let mut s = self.state.lock().unwrap();
        let Some(n) = s.kept.iter().position(|k| k.item.server == server && k.item.id == id) else { return Ok(()) };
        s.cancel = Some((server.into(), id.into()));
        let dir = self.dir(&s.kept[n].item);
        // Only our own files, by name, so nothing else can go with them.
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            fs::remove_file(e.path()).map_err(|_| "Couldn't delete all of it.".to_string())?;
        }
        let _ = fs::remove_dir(&dir);
        s.kept.remove(n);
        Ok(())
    }

    pub fn kept(&self) -> Vec<(Kept, u64)> {
        let s = self.state.lock().unwrap();
        s.kept.iter().map(|k| (k.clone(), self.progress(k).0)).collect()
    }

    /// The title being fetched, and how far it has got.
    pub fn going(&self) -> Option<(String, f32)> {
        let s = self.state.lock().unwrap();
        let k = s.kept.iter().find(|k| !k.done && k.trouble.is_none())?;
        let (have, left) = self.progress(k);
        Some((k.item.title.clone(), have as f32 / (have + left).max(1) as f32))
    }

    /// A track that is wholly on the Kindle.
    pub fn local(&self, item: &Item, n: usize) -> Option<PathBuf> {
        let s = self.state.lock().unwrap();
        let k = s.kept.iter().find(|k| k.item.server == item.server && k.item.id == item.id)?;
        (n < k.detail.tracks.len()).then(|| self.file(&k.item, &k.detail, n)).filter(|f| f.is_file())
    }

    /// Fetches the next waiting file. `Ok(false)` when there is nothing to do.
    /// `find` gives the address for a track and the connection to use.
    pub fn fetch_one(&self, find: &Find) -> Res<bool> {
        let (k, n) = {
            let mut s = self.state.lock().unwrap();
            s.cancel = None;
            let Some(k) = s.kept.iter().find(|k| !k.done && k.trouble.is_none()).cloned() else { return Ok(false) };
            match (0..k.detail.tracks.len()).find(|&n| !self.file(&k.item, &k.detail, n).is_file()) {
                Some(n) => (k, n),
                None => {
                    self.finish(&mut s, &k, None);
                    return Ok(true);
                }
            }
        };
        let got = match find(&k.item, n, &k.detail) {
            Some((net, req)) => self.fetch(&k, n, &net, &req),
            None => Err("Its server has been removed.".into()),
        };
        if let Err(e) = got {
            let mut s = self.state.lock().unwrap();
            if !self.cancelled(&s, &k) && !self.stop.load(Ordering::Relaxed) {
                self.finish(&mut s, &k, Some(e.clone()));
                return Err(e);
            }
        }
        Ok(true)
    }

    fn cancelled(&self, s: &State, k: &Kept) -> bool {
        s.cancel.as_ref().is_some_and(|c| c.0 == k.item.server && c.1 == k.item.id)
    }

    fn finish(&self, s: &mut State, k: &Kept, trouble: Option<String>) {
        if let Some(x) = s.kept.iter_mut().find(|x| x.item.server == k.item.server && x.item.id == k.item.id) {
            x.done = trouble.is_none();
            x.trouble = trouble;
            let _ = self.save(x);
        }
    }

    /// Free bytes above the reserve, right now.
    fn headroom(&self) -> Res<u64> {
        let (total, free) = (self.disk)(&self.root).ok_or("Can't measure the Kindle's free space.")?;
        let reserve = self.reserve.lock().unwrap().unwrap_or_else(|| default_reserve(total));
        Ok(free.saturating_sub(reserve))
    }

    fn fetch(&self, k: &Kept, n: usize, net: &Net, req: &Req) -> Res<()> {
        const FULL: &str = "The Kindle is too full to finish this. Make some room, then try again.";
        let want = k.detail.tracks[n].size;
        let path = self.file(&k.item, &k.detail, n);
        let part = part_of(&path);
        let have = fs::metadata(&part).map_or(0, |m| m.len());
        let have = if have >= want { 0 } else { have };
        if want - have > self.headroom()? {
            return Err(FULL.into());
        }
        let mut src = net.open(req, have)?;
        let total = src.total.unwrap_or(want);
        // The file changed on the server: what we have of it is no use.
        if src.from > 0 && total != want {
            let _ = fs::remove_file(&part);
            src = net.open(req, 0)?;
        }
        let total = src.total.unwrap_or(want);
        if total > BIGGEST_FILE || total - src.from > self.headroom()? {
            return Err(FULL.into());
        }
        let mut out = OpenOptions::new()
            .create(true)
            .write(true)
            .append(src.from > 0)
            .truncate(src.from == 0)
            .open(&part)
            .map_err(|_| "Can't write to the Kindle's storage.".to_string())?;
        let mut at = src.from;
        let mut since = 0;
        let mut buf = vec![0u8; 64 << 10];
        loop {
            {
                let s = self.state.lock().unwrap();
                if self.cancelled(&s, k) {
                    drop(out);
                    let _ = fs::remove_file(&part);
                    let _ = fs::remove_dir(self.dir(&k.item));
                    return Err("Cancelled.".into());
                }
            }
            if self.stop.load(Ordering::Relaxed) {
                return Err("Stopped.".into());
            }
            let got = match src.body.read(&mut buf) {
                Ok(0) => break,
                Ok(g) => g,
                Err(_) => return Err("The connection dropped. Try again to carry on from here.".into()),
            };
            since += got as u64;
            if since >= STEP {
                since = 0;
                flush(&out)?;
                if self.headroom()? < STEP {
                    return Err(FULL.into());
                }
            }
            // A server that sends more than it promised doesn't get to use the reserve.
            if at + got as u64 > total {
                return Err("The server sent more than it said it would.".into());
            }
            out.write_all(&buf[..got]).map_err(|_| FULL.to_string())?;
            at += got as u64;
        }
        if at != total {
            return Err("The connection dropped. Try again to carry on from here.".into());
        }
        flush(&out)?;
        drop(out);
        fs::rename(&part, &path).map_err(|_| "Can't write to the Kindle's storage.".into())
    }
}

/// Pushes writes to the disk, so that measuring free space sees them.
fn flush(f: &File) -> Res<()> {
    f.sync_data().map_err(|_| "Can't write to the Kindle's storage.".into())
}

fn part_of(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".part");
    s.into()
}

fn safe_ext(e: &str) -> &str {
    if !e.is_empty() && e.len() <= 5 && e.bytes().all(|b| b.is_ascii_alphanumeric()) {
        e
    } else {
        "bin"
    }
}
