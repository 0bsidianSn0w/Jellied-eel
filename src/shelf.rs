//! Audiobooks among the books in the Kindle's own library and home screen.
//!
//! The Kindle lists any `.sh` file in `documents` as a book, with the name, author and cover
//! written inside it. Each one made here opens Jellied Eel at one audiobook.

use crate::app::{key_of, picture, Msg};
use crate::ccat::Ccat;
use crate::hub::Hub;
use crate::servers::Item;
use crate::store::safe;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

pub const FOLDER: &str = "Jellied Eel books";
/// Every entry makes the Kindle do some indexing, so there's a limit.
pub const MOST: usize = 30;
const MARK: &str = "# Jellied Eel book";

pub fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<String> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    let b: Option<Vec<u8>> = (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect();
    String::from_utf8(b?).ok()
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = c.iter().fold(0u32, |n, &b| n << 8 | b as u32) << (8 * (3 - c.len()));
        for i in 0..4 {
            s.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

/// The launcher puts the file's name inside a shell command, and a title comes from a server,
/// so only harmless characters get through. The hash keeps two books with one title apart.
fn file_name(i: &Item) -> String {
    let t: String = i.title.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { ' ' }).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let key = safe(&key_of(i));
    let t: String = t.chars().take(50).collect();
    format!("{} {}.sh", if t.trim().is_empty() { "Book" } else { t.trim() }, &key[key.len() - 8..])
}

fn script(i: &Item, cover: Option<Vec<u8>>) -> String {
    // One line each, or a title could add commands of its own.
    let line = |s: &str| {
        s.chars()
            .map(|c| if c.is_control() || c == '\u{2028}' || c == '\u{2029}' { ' ' } else { c })
            .collect::<String>()
    };
    let icon = cover.map_or(String::new(), |c| format!("# Icon: data:image/png;base64,{}\n", base64(&c)));
    let id = hex(&key_of(i));
    format!(
        "#!/bin/sh\n# Name: {}\n# Author: {}\n# DontUseFBInk\n{icon}{MARK}\na=/mnt/us/jellied-eel/app/launch.sh\nif [ -f $a ]; then\n    sh $a open {id}\nelse\n    /var/local/kmc/bin/kpm launch jellied-eel open {id}\nfi\n",
        line(&i.title),
        line(&i.by)
    )
}

/// The cover at the size the Kindle shows it.
fn cover(hub: &Hub, covers: &Path, i: &Item) -> Option<Vec<u8>> {
    let b = std::fs::read(covers.join(safe(&key_of(i))))
        .ok()
        .or_else(|| hub.cover(i, None).ok())
        .or_else(|| hub.cover(i, hub.detail(i).ok().as_ref()).ok())?;
    let p = picture(&b)?;
    let g = image::GrayImage::from_raw(p.w as u32, p.h as u32, p.px)?;
    let k = (330.0 / p.w as f32).min(473.0 / p.h as f32);
    let size = |n: usize| ((n as f32 * k) as u32).max(1);
    let g = image::imageops::resize(&g, size(p.w), size(p.h), image::imageops::FilterType::Triangle);
    let mut out = std::io::Cursor::new(Vec::new());
    g.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

fn remove(dir: &Path, name: &str) {
    let f = dir.join(name);
    if std::fs::read_to_string(&f).is_ok_and(|s| s.contains(MARK)) {
        let _ = std::fs::remove_file(&f);
    }
    // The Kindle keeps the cover it found beside the file.
    let side = dir.join(format!("{name}.sdr"));
    let _ = std::fs::remove_file(side.join("icon.png"));
    let _ = std::fs::remove_dir(side);
}

/// The Kindle takes a while to notice a new file, and only then can it show a percentage.
const AGAIN: Duration = Duration::from_secs(10);
const TRIES: u32 = 30;

/// Shows how far along each book is, and keeps those that can't be shown yet.
fn show(ccat: &Option<Ccat>, left: &mut Vec<(PathBuf, u8)>, shown: &mut HashMap<PathBuf, u8>) {
    let Some(c) = ccat else { return left.clear() };
    let mut answering = true;
    left.retain(|(file, percent)| {
        let r = if answering { c.heard(file, *percent) } else { Ok(false) };
        if let Err(e) = &r {
            eprintln!("jellied-eel: no percentage on the cover: {e}");
            answering = false;
        }
        let done = r == Ok(true);
        if done {
            shown.insert(file.clone(), *percent);
        }
        !done
    });
}

/// Takes lists of what should be there, each with the percentage heard, and makes it so. `made`
/// is what was there last time, each as its key and file name. A book at nothing is left as it
/// is: it may have been finished, and the Kindle then says so.
pub fn keeper(
    docs: PathBuf,
    covers: PathBuf,
    ccat: Option<Ccat>,
    hub: Arc<Hub>,
    mut made: BTreeSet<(String, String)>,
    jobs: Receiver<Vec<(Item, u8)>>,
    tx: Sender<Msg>,
) {
    let (mut left, mut tries, mut shown) = (vec![], 0, HashMap::new());
    loop {
        let next = if left.is_empty() || tries == 0 {
            jobs.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            jobs.recv_timeout(AGAIN)
        };
        let mut want = match next {
            Ok(w) => w,
            Err(RecvTimeoutError::Timeout) => {
                tries -= 1;
                show(&ccat, &mut left, &mut shown);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Only the newest list matters.
        let mut lists = 1;
        while let Ok(w) = jobs.try_recv() {
            want = w;
            lists += 1;
        }
        // Not there while the drive is handed to a computer.
        if !docs.is_dir() {
            if tx.send(Msg::Shelved(lists, made.clone(), vec![], None)).is_err() {
                return;
            }
            continue;
        }
        let dir = docs.join(FOLDER);
        // Uninstalling takes the whole folder. That isn't the owner deleting books one by one.
        if !dir.is_dir() {
            made.clear();
        }
        let keys: BTreeSet<String> = want.iter().map(|w| key_of(&w.0)).collect();
        made.retain(|(k, name)| {
            let stay = keys.contains(k);
            if !stay {
                remove(&dir, name);
            }
            stay
        });
        let (mut gone, mut trouble) = (vec![], None);
        (left, tries) = (vec![], TRIES);
        for (i, percent) in want {
            let (key, name) = (key_of(&i), file_name(&i));
            let file = dir.join(&name);
            if !file.is_file() {
                shown.remove(&file);
            }
            if percent > 0 && shown.get(&file) != Some(&percent) {
                left.push((file.clone(), percent));
            }
            if file.is_file() {
                made.insert((key, name));
            } else if let Some(x) = made.iter().find(|x| x.0 == key).cloned() {
                // Deleted on the Kindle by its owner, who doesn't want it back.
                made.remove(&x);
                remove(&dir, &name);
                gone.push(key);
                left.retain(|x| x.0 != file);
            } else {
                match hub.store.put(&file, script(&i, cover(&hub, &covers, &i)).as_bytes()) {
                    Ok(()) => {
                        made.insert((key, name));
                    }
                    Err(e) => trouble = Some(e),
                }
            }
        }
        show(&ccat, &mut left, &mut shown);
        if made.is_empty() {
            let _ = std::fs::remove_dir(&dir);
        }
        if tx.send(Msg::Shelved(lists, made.clone(), gone, trouble)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_cannot_become_a_command() {
        let i = Item {
            server: "s".into(),
            id: "x'; reboot #".into(),
            kind: crate::servers::Kind::Book,
            title: "A\"$(reboot)`\nreboot\n'".into(),
            by: "B\r\nreboot".into(),
            reader: String::new(),
            secs: 0.0,
            size: 0,
            at: 0.0,
        };
        let s = script(&i, Some(vec![1, 2, 3, 4]));
        assert!(s.contains("base64,AQIDBA==\n"), "{s}");
        for l in s.lines().filter(|l| l.contains("reboot")) {
            assert!(l.starts_with('#'), "{l}");
        }
        assert!(file_name(&i).chars().all(|c| c.is_ascii_alphanumeric() || " -.".contains(c)));
        assert_eq!(unhex(&hex(&key_of(&i))).unwrap(), key_of(&i));
        assert_eq!(unhex("zz"), None);
    }
}
