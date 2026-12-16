//! Everything asked of the Kindle itself, through its `lipc` message bus.
//!
//! What a Kindle can do is found by asking it, not by looking up its model, so ones that
//! come out later have a fair chance. Away from a Kindle, every answer is "don't know".

use crate::ccat::Ccat;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Out {
    /// Amazon's mixer, which leads to Bluetooth headphones and nothing else.
    Bluetooth,
    /// A headphone socket or USB adapter.
    Wired,
    /// Not a Kindle: the computer this is being tried on.
    Computer,
    None,
}

pub struct Kindle {
    pub real: bool,
    pub out: Out,
    pub sound: Vec<String>,
    /// Where settings go, away from the USB drive.
    pub data: PathBuf,
    /// The folder on the USB drive.
    pub media: PathBuf,
    /// Folders of the user's own files.
    pub own: Vec<PathBuf>,
    /// What the Kindle's own library lists.
    pub documents: Option<PathBuf>,
    pub ccat: Option<Ccat>,
}

const DATA: &str = "/var/local/jellied-eel";
const MEDIA: &str = "/mnt/us/jellied-eel";

/// Closes whatever was left open by the program that started this. KOReader has the touch
/// screen to itself for as long as anyone holds its way in, so holding on to that would leave
/// the Kindle deaf to taps. A folder on the USB drive would stop it being unmounted.
pub fn let_go_of_everything() {
    let _ = std::env::set_current_dir("/");
    // KOReader's own libraries would be no good to the sound helper.
    std::env::remove_var("LD_LIBRARY_PATH");
    let open: Vec<i32> = std::fs::read_dir("/proc/self/fd")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .collect();
    for f in open.into_iter().filter(|f| *f > 2) {
        // SAFETY: this comes first in `main`, when nothing in here has opened anything yet.
        unsafe { libc::close(f) };
    }
}

/// Carries on as the user that Amazon's own screens run as. The Kindle lets that user do
/// everything this needs except perhaps play sound, so only the sound helper is left as root.
///
/// Firmware without that user, or where it can't write to the USB drive, carries on as it is.
/// This has to come before any threads are started.
pub fn step_down() {
    use std::os::unix::fs::lchown;
    // SAFETY: plain calls with valid strings; nothing else is running yet, so the record
    // getpwnam returns can't change underneath.
    unsafe {
        if libc::geteuid() != 0 || !Path::new("/mnt/us").is_dir() {
            return;
        }
        let name = c"framework";
        let p = libc::getpwnam(name.as_ptr());
        if p.is_null() || (*p).pw_uid == 0 {
            return;
        }
        let (uid, gid) = ((*p).pw_uid, (*p).pw_gid);
        let _ = std::fs::create_dir_all(MEDIA);
        let test = Path::new(MEDIA).join(".test");
        // Tried first, since there's no way back.
        if libc::setegid(gid) != 0 || libc::seteuid(uid) != 0 {
            libc::seteuid(0);
            libc::setegid(0);
            return;
        }
        let can = std::fs::write(&test, b"").is_ok() && std::fs::remove_file(&test).is_ok();
        if libc::seteuid(0) != 0 || libc::setegid(0) != 0 || !can {
            return;
        }
        // Versions before this one ran as root, and left files only root can read.
        let _ = std::fs::create_dir_all(DATA);
        let inside = std::fs::read_dir(DATA).into_iter().flatten().flatten().map(|e| e.path());
        for f in inside.chain([DATA.into(), LOCK.into()]) {
            // Of a link, only the link: anyone can put one in /tmp, leading anywhere.
            let _ = lchown(&f, Some(uid), Some(gid));
        }
        crate::output::stay_root();
        if libc::initgroups(name.as_ptr(), gid as _) != 0 || libc::setgid(gid) != 0 || libc::setuid(uid) != 0 {
            eprintln!("jellied-eel: couldn't stop being root");
            std::process::exit(1);
        }
        // Nor may anything it runs become root again, as the jailbreak's `su` would let it.
        #[cfg(target_os = "linux")]
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
    }
}

/// Held by the one that is running.
pub const LOCK: &str = "/tmp/jellied-eel.lock";

fn run(name: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(name).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn get(service: &str, prop: &str) -> Option<String> {
    run("lipc-get-prop", &[service, prop])
}

/// Sets text. The Kindle refuses text for a property that holds a number.
fn set(service: &str, prop: &str, v: &str) -> bool {
    run("lipc-set-prop", &["-s", service, prop, v]).is_some()
}

fn set_number(service: &str, prop: &str, v: u32) -> bool {
    run("lipc-set-prop", &["-i", service, prop, &v.to_string()]).is_some()
}

const BT: &str = "com.lab126.btfd";
const POWER: &str = "com.lab126.powerd";

impl Kindle {
    pub fn find() -> Kindle {
        let here = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_default();
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let real = Path::new("/mnt/us").is_dir() && Path::new("/usr/bin/lipc-get-prop").exists();
        if !real {
            let home = env("HOME").unwrap_or_default();
            let data = env("JELLIED_EEL_DATA").unwrap_or_else(|| home.join(".local/share/jellied-eel"));
            let sound = std::env::var("JELLIED_EEL_SOUND")
                .unwrap_or_else(|_| "pacat --format=s16le --rate=44100 --channels=2 --latency-msec=200".into());
            return Kindle {
                real,
                out: Out::Computer,
                sound: sound.split(' ').map(String::from).collect(),
                media: data.join("media"),
                own: vec![data.join("music"), data.join("audiobooks")],
                documents: None,
                ccat: None,
                data,
            };
        }
        // The helper sits next to this program; which of the two runs depends on firmware.
        let (mut out, mut sound) = (Out::None, vec![]);
        for h in crate::output::HELPERS {
            let h = here.join(h).display().to_string();
            match run(&h, &["probe"]) {
                Some(s) if s.ends_with("mixersink") => (out, sound) = (Out::Bluetooth, vec![h]),
                // Firmware can carry the ALSA output on Kindles with no sound hardware.
                Some(s) if s.ends_with("alsasink") && has_card() => (out, sound) = (Out::Wired, vec![h]),
                _ => continue,
            }
            break;
        }
        Kindle {
            real,
            out,
            sound,
            data: DATA.into(),
            media: MEDIA.into(),
            own: vec!["/mnt/us/music".into(), "/mnt/us/audiobooks".into()],
            documents: Some("/mnt/us/documents".into()),
            ccat: Some(Ccat { at: ([127, 0, 0, 1], 9101).into(), token: "/tmp/session_token".into() }),
        }
    }

    /// Keeps the Kindle from sleeping while `busy`, which would stop the sound. The screen may
    /// still turn off, and `dark` says when it has.
    ///
    /// The Kindle says when it's about to sleep and only then can be asked to wait, so each
    /// time it does it gets one answer, as Amazon's own player gives. The wait runs out by
    /// itself, so a crash can't leave the Kindle awake.
    pub fn stay_awake(&self, busy: Arc<AtomicBool>, dark: Arc<AtomicBool>) {
        if !self.real {
            return;
        }
        std::thread::spawn(move || loop {
            let mut c = Command::new("lipc-wait-event");
            c.args(["-m", POWER, "readyToSuspend,goingToScreenSaver,outOfScreenSaver"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            #[cfg(target_os = "linux")]
            {
                use std::os::unix::process::CommandExt;
                // SAFETY: prctl is safe to call between fork and exec. It ends the listener with us.
                unsafe {
                    c.pre_exec(|| {
                        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                        Ok(())
                    })
                };
            }
            if let Ok(mut c) = c.spawn() {
                for l in BufReader::new(c.stdout.take().expect("piped above")).lines().map_while(Result::ok) {
                    if l.starts_with("goingToScreenSaver") || l.starts_with("outOfScreenSaver") {
                        dark.store(l.starts_with('g'), Ordering::Relaxed);
                    }
                    if l.starts_with("readyToSuspend") && busy.load(Ordering::Relaxed) {
                        set_number(POWER, "deferSuspend", 60);
                    }
                }
                let _ = c.kill();
                let _ = c.wait();
            }
            std::thread::sleep(Duration::from_secs(2));
        });
    }

    /// Tells the Kindle's Bluetooth service that sound is playing or has stopped. It can be set
    /// to drop headphones it thinks are idle, and listens only for Amazon's player, whose name
    /// `lipc` won't let anyone else use.
    pub fn announce(&self, playing: bool) {
        if self.real && self.out == Out::Bluetooth {
            let s = if playing { "Started" } else { "Stopped" };
            run(
                "dbus-send",
                &["--system", "--type=signal", "/default", &format!("com.lab126.playermgr.playermgrPlayback{s}")],
            );
        }
    }

    /// The name of the connected headphones.
    pub fn headphones(&self) -> Option<String> {
        if !self.real || get(BT, "BTstate")? != "2" {
            return None;
        }
        Some(get(BT, "BTconnectedDevName").filter(|n| !n.is_empty()).unwrap_or_else(|| "Headphones".into()))
    }

    /// Whether playing now would be heard by anyone. Amazon's mixer plays happily to
    /// nobody, and the place in the book would run on.
    pub fn heard(&self) -> bool {
        self.out != Out::Bluetooth || self.headphones().is_some()
    }

    /// Asks for the last headphones used.
    pub fn connect(&self) {
        if self.real {
            set(BT, "BTenable", "1:1");
            // "Reconnect, without a pop-up", then which kind of sound it's for.
            set(BT, "ensureBTconnection", "1:1");
        }
    }

    /// Opens Amazon's own pairing window. Bluetooth is turned off and on first, unless it's in
    /// use, because the window may find nothing otherwise.
    pub fn pair(&self) {
        if self.real {
            if self.headphones().is_none() {
                set(BT, "BTenable", "0:1");
                std::thread::sleep(Duration::from_secs(2));
            }
            set(BT, "BTenable", "1:1");
            set(
                "com.lab126.pillow",
                "customDialog",
                r#"{"name":"bt_wizard_dialog","clientParams":{"show":true,"winmgrModal":true,"replySrc":""}}"#,
            );
        }
    }
}

fn has_card() -> bool {
    std::fs::read_to_string("/proc/asound/cards").is_ok_and(|s| !s.contains("no soundcards") && !s.trim().is_empty())
}

/// Opens the Kindle's own home screen.
pub fn home() {
    set("com.lab126.appmgrd", "start", "app://com.lab126.booklet.home");
}
