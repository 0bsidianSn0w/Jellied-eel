//! Runs the program that makes the sound, and ends it at once when told to.
//!
//! On a Kindle that program is the one part that stays root: its sound service and devices belong
//! to root. A small process is split off before the app steps down, and does nothing but run the
//! sound helper that sits next to this program.

use std::fs::File;
use std::io::{PipeWriter, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub const HELPERS: [&str; 3] = ["eel-sound-hf", "eel-sound-sf", "eel-sound"];

/// Leads to the process that stayed root, if there is one.
static ROOT: OnceLock<OwnedFd> = OnceLock::new();

fn here() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default()
}

/// Runs `cmd` with its input from `input` until it ends or `line` is closed at the other end.
/// Closes `line` once it's gone, then tidies up after it.
fn look_after(cmd: &[String], input: OwnedFd, line: UnixStream) {
    let Some(id) = run(cmd, input, line) else { return };
    // The Kindle's mixer keeps each player's sound in shared memory named after the process,
    // and never removes it. It may still be playing the last of it.
    std::thread::sleep(TIDY);
    let mine = format!("mstream{id}_");
    for f in std::fs::read_dir("/dev/shm").into_iter().flatten().flatten() {
        if f.file_name().to_string_lossy().starts_with(&mine) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

const TIDY: Duration = Duration::from_secs(3);

/// Gives the number the process had.
fn run(cmd: &[String], input: OwnedFd, mut line: UnixStream) -> Option<u32> {
    // The command keeps the input open for as long as it lives, so it's let go of here.
    let spawned = Command::new(&cmd[0]).args(&cmd[1..]).stdin(Stdio::from(input)).stdout(Stdio::null()).spawn();
    let mut c = spawned.ok()?;
    let _ = line.set_read_timeout(Some(Duration::from_millis(200)));
    while matches!(c.try_wait(), Ok(None)) {
        match line.read(&mut [0]) {
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted
                ) => {}
            _ => {
                let _ = c.kill();
                let _ = c.wait();
                break;
            }
        }
    }
    Some(c.id())
}

const ROOM: usize = 64;

/// Sends one byte, which helper to run, along with its input and its line.
fn send(to: RawFd, which: u8, fds: [RawFd; 2]) -> bool {
    // SAFETY: every pointer is to a local that outlives the call, and ROOM is more than
    // CMSG_SPACE of two descriptors.
    unsafe {
        let mut b = [which];
        let mut v = libc::iovec { iov_base: b.as_mut_ptr().cast(), iov_len: 1 };
        let mut room = [0u64; ROOM / 8];
        let mut m: libc::msghdr = std::mem::zeroed();
        m.msg_iov = &mut v;
        m.msg_iovlen = 1;
        m.msg_control = room.as_mut_ptr().cast();
        m.msg_controllen = libc::CMSG_SPACE(8) as _;
        let c = libc::CMSG_FIRSTHDR(&m);
        (*c).cmsg_level = libc::SOL_SOCKET;
        (*c).cmsg_type = libc::SCM_RIGHTS;
        (*c).cmsg_len = libc::CMSG_LEN(8) as _;
        std::ptr::copy_nonoverlapping(fds.as_ptr().cast::<u8>(), libc::CMSG_DATA(c), 8);
        libc::sendmsg(to, &m, libc::MSG_NOSIGNAL) == 1
    }
}

fn receive(from: RawFd) -> Option<(u8, OwnedFd, OwnedFd)> {
    // SAFETY: as above. The descriptors are new and ours alone.
    unsafe {
        let mut b = [0u8];
        let mut v = libc::iovec { iov_base: b.as_mut_ptr().cast(), iov_len: 1 };
        let mut room = [0u64; ROOM / 8];
        let mut m: libc::msghdr = std::mem::zeroed();
        m.msg_iov = &mut v;
        m.msg_iovlen = 1;
        m.msg_control = room.as_mut_ptr().cast();
        m.msg_controllen = ROOM as _;
        loop {
            let n = libc::recvmsg(from, &mut m, libc::MSG_CMSG_CLOEXEC);
            if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            if n != 1 {
                return None;
            }
            break;
        }
        let c = libc::CMSG_FIRSTHDR(&m);
        if c.is_null() || (*c).cmsg_type != libc::SCM_RIGHTS || (*c).cmsg_len as usize != libc::CMSG_LEN(8) as usize {
            return None;
        }
        let mut fds = [0; 2];
        std::ptr::copy_nonoverlapping(libc::CMSG_DATA(c), fds.as_mut_ptr().cast::<u8>(), 8);
        Some((b[0], OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])))
    }
}

/// Splits off the process that stays root. It ends when this one does. This has to come before
/// any threads are started.
pub fn stay_root() {
    let mut s = [0; 2];
    // SAFETY: plain calls. Nothing else is running, so the new process is whole.
    unsafe {
        if libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, s.as_mut_ptr()) != 0 {
            return;
        }
        match libc::fork() {
            0 => {
                libc::close(s[0]);
                serve(s[1]);
                libc::_exit(0);
            }
            p => {
                libc::close(s[1]);
                let ours = OwnedFd::from_raw_fd(s[0]);
                if p > 0 {
                    let _ = ROOT.set(ours);
                }
            }
        }
    }
}

/// More than are ever needed, even when skipping about quickly.
const MOST: usize = 64;

fn serve(from: RawFd) {
    // Opened before anything else runs, and run from there ever after. The Kindle lets anyone
    // rename folders in /var/tmp, so going by name could run something else as root.
    let helpers = HELPERS.map(|h| File::open(here().join(h)).ok());
    let running = Arc::new(());
    while let Some((which, input, line)) = receive(from) {
        let Some(Some(h)) = helpers.get(which as usize) else { continue };
        if Arc::strong_count(&running) > MOST {
            continue;
        }
        let cmd = vec![format!("/proc/self/fd/{}", h.as_raw_fd())];
        let one = running.clone();
        std::thread::spawn(move || {
            look_after(&cmd, input, line.into());
            drop(one);
        });
    }
    // The app is gone, and with it the other end of every line. Let the helpers be ended.
    std::thread::sleep(TIDY + Duration::from_millis(500));
}

/// Ends the sound at once. Amazon's mixer takes sound in gulps of a second or more, and a
/// command would otherwise wait for the next one.
#[derive(Default)]
pub struct Cut {
    line: Mutex<Option<UnixStream>>,
    /// The output was ended on purpose. True until the next one starts.
    meant: AtomicBool,
}

impl Cut {
    pub fn now(&self) {
        if let Some(l) = &*self.line.lock().unwrap() {
            self.meant.store(true, Ordering::SeqCst);
            let _ = l.shutdown(Shutdown::Both);
        }
    }

    pub fn meant(&self) -> bool {
        self.meant.load(Ordering::SeqCst)
    }
}

/// Where the sound goes: a program that reads it from its standard input.
pub struct Sink {
    pipe: Option<PipeWriter>,
    line: UnixStream,
    cut: Arc<Cut>,
}

impl Sink {
    pub fn start(cmd: &[String], cut: &Arc<Cut>) -> Result<Sink, String> {
        let name = cmd.first().ok_or("This Kindle has no way to play sound.")?;
        let wont = |_| "The sound output won't start.".to_string();
        let (input, pipe) = std::io::pipe().map_err(wont)?;
        let (line, theirs) = UnixStream::pair().map_err(wont)?;
        #[cfg(target_os = "linux")]
        // A short pipe, so that the place shown is the place heard.
        // SAFETY: a plain fcntl on a descriptor we own.
        unsafe {
            libc::fcntl(pipe.as_raw_fd(), libc::F_SETPIPE_SZ, 16384)
        };
        let helper = HELPERS.iter().position(|h| here().join(h).as_os_str() == name.as_str());
        let sent = match (ROOT.get(), helper) {
            (Some(r), Some(h)) => send(r.as_raw_fd(), h as u8, [input.as_raw_fd(), theirs.as_raw_fd()]),
            _ => false,
        };
        if !sent {
            let cmd = cmd.to_vec();
            std::thread::spawn(move || look_after(&cmd, input.into(), theirs));
        }
        let mut l = cut.line.lock().unwrap();
        *l = Some(line.try_clone().map_err(wont)?);
        cut.meant.store(false, Ordering::SeqCst);
        drop(l);
        Ok(Sink { pipe: Some(pipe), line, cut: cut.clone() })
    }

    pub fn write(&mut self, b: &[u8]) -> Result<(), String> {
        self.pipe
            .as_mut()
            .and_then(|p| p.write_all(b).ok())
            .ok_or("The sound output stopped. Are your headphones still connected?".into())
    }

    /// Lets what has been sent play out.
    pub fn finish(mut self) {
        *self.cut.line.lock().unwrap() = None;
        self.pipe = None;
        self.wait(3000);
    }

    /// Waits for the program to be gone.
    fn wait(&mut self, ms: u64) {
        let _ = self.line.set_read_timeout(Some(Duration::from_millis(ms)));
        let _ = self.line.read(&mut [0]);
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        *self.cut.line.lock().unwrap() = None;
        let _ = self.line.shutdown(Shutdown::Write);
        self.pipe = None;
        self.wait(1000);
    }
}
