//! Music and books the user copied onto the Kindle.

use crate::servers::{Chapter, Detail, Item, Kind, Track};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use symphonia::core::formats::{probe::Hint, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::StandardTag;
use symphonia::core::units::Timestamp;

/// Stands in for a server's key.
pub const HERE: &str = "here";
const SOUNDS: [&str; 9] = ["mp3", "m4a", "m4b", "flac", "ogg", "oga", "wav", "aac", "mp4"];

#[derive(Default, Clone, Debug)]
struct Tags {
    title: String,
    album: String,
    by: String,
    secs: f64,
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

/// A file so damaged that reading it goes wrong is listed by its name alone.
fn look(p: &Path) -> Option<(Tags, Option<Vec<u8>>)> {
    std::panic::catch_unwind(|| tags(p)).ok()?
}

fn tags(p: &Path) -> Option<(Tags, Option<Vec<u8>>)> {
    let mss = MediaSourceStream::new(Box::new(File::open(p).ok()?), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(&ext(p));
    let mut f = symphonia::default::get_probe().probe(&hint, mss, Default::default(), Default::default()).ok()?;
    let mut t = Tags::default();
    let mut picture = None;
    // Later ones are nearer the sound, and have the last word.
    while let Some(m) = f.metadata().current() {
        for tag in m.media.tags.iter().filter_map(|t| t.std.as_ref()) {
            let v = |s: &str| s.trim().to_string();
            match tag {
                StandardTag::TrackTitle(s) => t.title = v(s),
                StandardTag::Album(s) => t.album = v(s),
                StandardTag::AlbumArtist(s) => t.by = v(s),
                StandardTag::Artist(s) if t.by.is_empty() => t.by = v(s),
                _ => {}
            }
        }
        if let Some(p) = m.media.visuals.first() {
            picture = Some(p.data.to_vec());
        }
        if f.metadata().pop().is_none() {
            break;
        }
    }
    let track = f.first_track(TrackType::Audio)?;
    let rate = track.codec_params.as_ref().and_then(|p| p.audio()).and_then(|p| p.sample_rate);
    t.secs = match (track.duration, track.time_base, track.num_frames, rate) {
        (Some(d), Some(tb), ..) => {
            Timestamp::try_from(d.get()).map_or(0.0, |n| tb.calc_time_saturating(n).as_secs_f64())
        }
        (.., Some(n), Some(r)) if r > 0 => n as f64 / r as f64,
        _ => 0.0,
    };
    Some((t, picture))
}

/// Compares names the way people number them: "Part 2" before "Part 10".
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    fn pieces(s: &str) -> Vec<(u64, String)> {
        let mut v: Vec<(u64, String)> = Vec::new();
        let mut it = s.to_lowercase().chars().collect::<Vec<_>>().into_iter().peekable();
        while let Some(c) = it.next() {
            if let Some(d) = c.to_digit(10) {
                let mut n = d as u64;
                while let Some(d) = it.peek().and_then(|c| c.to_digit(10)) {
                    n = n.saturating_mul(10).saturating_add(d as u64);
                    it.next();
                }
                v.push((n, String::new()));
            } else {
                v.push((u64::MAX, c.to_string()));
            }
        }
        v
    }
    pieces(a).cmp(&pieces(b))
}

fn sounds(dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut files, mut dirs) = (vec![], vec![]);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if p.is_dir() {
            dirs.push(p);
        } else if SOUNDS.contains(&ext(&p).as_str()) {
            files.push(p);
        }
    }
    files.sort_by(|a, b| natural(&a.to_string_lossy(), &b.to_string_lossy()));
    dirs.sort();
    (files, dirs)
}

/// A folder of files is one album or book. Loose files at the top are each a book, or
/// together one album called after the folder.
pub fn items(root: &Path, kind: Kind) -> Vec<Item> {
    let mut out = Vec::new();
    walk(root, root, kind, 0, &mut out);
    out
}

fn walk(root: &Path, dir: &Path, kind: Kind, deep: u32, out: &mut Vec<Item>) {
    let (files, dirs) = sounds(dir);
    let mut add = |id: &Path, first: &Path, one: bool| {
        // Only the first file is opened here; the rest wait until they're wanted.
        let t = look(first).map(|x| x.0).unwrap_or_default();
        let name =
            if one { stem(id) } else { id.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default() };
        let title = if !t.album.is_empty() {
            t.album
        } else if one && !t.title.is_empty() {
            t.title
        } else {
            name
        };
        out.push(Item {
            server: HERE.into(),
            id: id.display().to_string(),
            kind,
            title,
            by: t.by,
            reader: String::new(),
            secs: if one { t.secs } else { 0.0 },
            size: 0,
            at: 0.0,
        });
    };
    if dir == root && kind == Kind::Book {
        for f in &files {
            add(f, f, true);
        }
    } else if let Some(f) = files.first() {
        add(dir, f, false);
    }
    if deep < 4 {
        for d in dirs {
            walk(root, &d, kind, deep + 1, out);
        }
    }
}

pub fn detail(item: &Item) -> Result<Detail, String> {
    let p = Path::new(&item.id);
    let files = if p.is_file() { vec![p.to_path_buf()] } else { sounds(p).0 };
    let mut d = Detail::default();
    let mut at = 0.0;
    for f in files {
        let Some((t, _)) = look(&f) else { continue };
        d.tracks.push(Track {
            id: f.display().to_string(),
            title: if t.title.is_empty() { stem(&f) } else { t.title },
            by: t.by,
            secs: t.secs,
            start: at,
            size: std::fs::metadata(&f).map_or(0, |m| m.len()),
            ext: ext(&f),
        });
        at += t.secs;
    }
    if d.tracks.is_empty() {
        return Err("There's nothing to play in this.".into());
    }
    if d.tracks.len() == 1 {
        d.chapters = File::open(&d.tracks[0].id).ok().and_then(chapters).unwrap_or_default();
    }
    if d.chapters.is_empty() && item.kind == Kind::Book {
        d.chapters = d.tracks.iter().map(|t| Chapter { title: t.title.clone(), start: t.start }).collect();
    }
    Ok(d)
}

pub fn cover(item: &Item) -> Option<Vec<u8>> {
    let p = Path::new(&item.id);
    let (dir, first) = if p.is_file() { (None, p.to_path_buf()) } else { (Some(p), sounds(p).0.first()?.clone()) };
    for n in dir
        .into_iter()
        .flat_map(|d| ["cover.jpg", "folder.jpg", "cover.png", "Cover.jpg", "Folder.jpg"].map(|n| d.join(n)))
    {
        if let Ok(b) = std::fs::read(n) {
            return Some(b);
        }
    }
    look(&first)?.1
}

/// The chapter list that M4B files carry in `moov/udta/chpl`.
fn chapters(mut f: File) -> Option<Vec<Chapter>> {
    let mut end = f.metadata().ok()?.len();
    let mut at = 0u64;
    let mut want = ["moov", "udta", "chpl"].into_iter();
    let mut name = want.next()?;
    loop {
        if end.saturating_sub(at) < 8 {
            return None;
        }
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).ok()?;
        let (mut size, mut head) = (u32::from_be_bytes(h[..4].try_into().ok()?) as u64, 8);
        if size == 1 {
            f.read_exact(&mut h[8..]).ok()?;
            (size, head) = (u64::from_be_bytes(h[8..].try_into().ok()?), 16);
        } else if size == 0 {
            size = end - at;
        }
        if size < head || size > end - at {
            return None;
        }
        if &h[4..8] != name.as_bytes() {
            at += size;
            continue;
        }
        end = at + size;
        at += head;
        match want.next() {
            Some(n) => name = n,
            None => break,
        }
    }
    let mut b = vec![0u8; (end - at).min(1 << 20) as usize];
    f.read_exact(&mut b).ok()?;
    let n = *b.get(8)? as usize;
    let mut p = 9;
    let mut out = Vec::new();
    for _ in 0..n {
        let start = u64::from_be_bytes(b.get(p..p + 8)?.try_into().ok()?) as f64 / 1e7;
        let len = *b.get(p + 8)? as usize;
        let title = String::from_utf8_lossy(b.get(p + 9..p + 9 + len)?).to_string();
        out.push(Chapter { title, start });
        p += 9 + len;
    }
    Some(out)
}
