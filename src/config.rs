//! Settings, sign-ins and places. Kept off the USB drive, because sign-ins are in here.

use crate::servers::Account;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub look: String,
    pub accounts: Vec<Account>,
    /// Bytes never to be used. `None` lets the size of the Kindle decide.
    pub reserve: Option<u64>,
    pub speed: f32,
    pub volume: f32,
    /// Show the Kindle's own bar along the top. Called something else until 0.2, when it was
    /// off unless asked for; the new name lets everyone start with it on.
    #[serde(rename = "kindle_bar")]
    pub bar: bool,
    pub places: BTreeMap<String, Place>,
    /// Which books go on the Kindle's own home screen. Called something else until 0.2.4, when
    /// it was none unless asked for; the new name lets everyone start with them there.
    #[serde(rename = "home_books")]
    pub home: Home,
    #[serde(rename = "home", skip_serializing)]
    before: Home,
    /// Those that are there, as key and file name.
    pub on_home: BTreeSet<(String, String)>,
    /// Those its owner has deleted from there.
    pub off_home: BTreeSet<String>,
    #[serde(skip)]
    file: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Home {
    #[default]
    Off,
    Started,
    /// Started, or kept on the Kindle.
    Kept,
}

/// How far the listener has got in a book.
#[derive(Clone, Serialize, Deserialize)]
pub struct Place {
    pub item: crate::servers::Item,
    pub at: f64,
    /// Seconds since 1970, for putting the latest first.
    pub when: u64,
    /// The server hasn't heard about it yet.
    #[serde(default)]
    pub unsent: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            look: "marble".into(),
            accounts: vec![],
            reserve: None,
            speed: 1.0,
            volume: 0.7,
            bar: true,
            places: BTreeMap::new(),
            home: Home::Kept,
            before: Home::Off,
            on_home: BTreeSet::new(),
            off_home: BTreeSet::new(),
            file: PathBuf::new(),
        }
    }
}

impl Config {
    pub fn load(dir: &Path) -> Result<Config, String> {
        let _ = std::fs::create_dir_all(dir);
        let file = dir.join("settings.json");
        let read = match std::fs::read(&file) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            // Carrying on would put empty settings in their place.
            Err(_) => return Err(format!("Can't read the settings in {}.", file.display())),
        };
        let mut c: Config = read.as_ref().and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default();
        if read.is_some() && c.accounts.is_empty() && c.places.is_empty() {
            // Unreadable or empty: keep what was there, in case it matters to someone.
            let _ = std::fs::copy(&file, dir.join("settings.old.json"));
        }
        if c.before == Home::Started {
            // This can only have been chosen.
            c.home = Home::Started;
        }
        c.file = file;
        Ok(c)
    }

    pub fn save(&self) -> Result<(), String> {
        use std::os::unix::fs::OpenOptionsExt;
        let tmp = self.file.with_extension("tmp");
        let body = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        let go = || {
            // One left by a crash might be readable by others.
            let _ = std::fs::remove_file(&tmp);
            let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(&tmp)?;
            f.write_all(&body)?;
            f.sync_data()?;
            std::fs::rename(&tmp, &self.file)
        };
        go().map_err(|_: std::io::Error| "Couldn't save the settings.".into())
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
