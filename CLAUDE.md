# Jellied Eel

Music and audiobook client for jailbroken Kindles. Rust, plus one small C helper. See README.md, USAGE.md and DEVELOPMENT.md.

- **Test device:** J9G29R. That is the Kindle Basic 10th gen (KT4, 600x800, 167 ppi), not the PW4.
- `cargo test` covers servers, storage guard, certificates, sound and the app (driven by taps).
  `./package.sh` cross-builds and packs into `dist/`.
- `jellied-eel ctl COMMAND` controls a running copy (`status`, `books`, `toggle`, `play ID`, …). The
  KOReader plugin uses it.
- One thread owns `App`. Anything slow runs elsewhere and sends a `Msg`.
- Every write to the USB drive goes through `store.rs`, which must never eat into the reserve.
- `mixersink` is silent for anything but S16LE 44.1 kHz stereo, and plays happily with no
  headphones connected, so `Kindle::heard()` is checked before and during playback.
- Never retry over http after a certificate was refused: it would send the password in the clear.
- Unencrypted servers are allowed, anywhere, but only after asking (`PLAIN`, `Ask::Plain`). The user wants it
  that way: warn, don't forbid.
- `cargo fmt` and `cargo clippy --all-targets` must be clean. `Join` has no `Debug`, as it holds a password.
- Never play from the user's real library with their own account: it moves their real place.
  Use the stand-in servers in `src/tests.rs`, or a test user.
- aloud, KAP and KinAMP are GPL/AGPL: facts only, no code.

## Learned from the real firmware (KT4, 5.18.1.1.1)

- Link the helpers with `-Wl,-z,lazy`. zig's default crashes in the Kindle's old loader.
- `lipc-get-prop` without a flag reads either type; with `-s` it fails on numbers (`BTstate`).
  `lipc-set-prop` needs `-i` for numbers (`deferSuspend`) and `-s` for text (`BTenable`).
- `deferSuspend` is refused except in the state `readyToSuspend`. Answer each `readyToSuspend`
  event with 60, as Amazon's `playermgr` does. The event comes again when that runs out, and then
  there are only 5 seconds to answer.
- `btfd` starts `audiomgrd` itself when headphones connect.
- `ensureBTconnection` takes `level:source`; `1:1` is "reconnect, no pop-up". A bare `1` is refused.
- `btfd` can drop idle headphones (off by default). It listens for `playermgrPlaybackStarted` and
  `playermgrPlaybackStopped`, which have to go over D-Bus because `playermgr` owns the lipc name.
- The window manager only raises a window as it is mapped, so "show" unmaps it first.

- A library entry runs `sh_integration_launcher`, and the home screen comes to the front as soon as
  the script ends. So `launch.sh` waits for the app, and a second start waits on the first through
  the socket. Going Home kills the script with `-9`, but not the app.
- Writing to a `.sh` in `documents` takes it out of the library for about 15 seconds.
- The library's service, `ccat`, is at `127.0.0.1:9101` (`/query`, `/change`; its Lua is in `/usr/lib/ccat`). It
  wants the header `AuthToken` in exactly those capitals, from `/tmp/session_token`, and a Content-Length, so
  `ureq` can't talk to it. `displayTags: ["NEW"]` hides `percentFinished`. Never write to `cc.db` directly.
- A book opened from its cover (`Msg::Open`) has `App::cover` set and `pages` starts with `Page::Playing`, not
  `Page::Tab`. `whole()` goes to the full app, for `Msg::Show` or when the book can't be opened.
- KPM: `-y` goes before the command, and it is `uninstall` and `remove-repo ID`.
- KPM 0.2.2 refuses a path to a `.kpkg`; it needs a repository with a `manifest.v2.json`.
- KPM's "Could not find artifact for given target" means the package isn't in its index: a name spelled
  differently (it's case-sensitive), or `supported_platforms` without this KPM's platform. Ours is null.
- The app steps down from root to `framework` (`step_down`), but first splits off a process that stays
  root and only runs the sound helper (`output.rs`). 0.2.0 ran the helper as `framework` too: fine in the
  emulator, but a real KT4 said "The sound output stopped". KOReader needs root, so `handover` keeps it.
- `/var/tmp` is open to everyone with no sticky bit, so `framework` can rename even root's folders there. The
  root process therefore runs the sound helper through a file it opened at the start, never by name.
- The mixer leaves `/dev/shm/mstreamPID_*` (144 KB each) behind every player; `output.rs` removes ours.
- The mixer takes sound in gulps of a second or more, so a command kills the sound helper (`Cut`)
  rather than waiting for a write to finish.
- The Kindle's bar takes 56 of the 800 lines. Check pages at that height too:
  `JELLIED_EEL_HEIGHT=744 jellied-eel mockups DIR`.
- The emulator boots with `preventScreenSaver` 1, which makes it ignore the power button; set it to 0.
  It plays sound at about a third of the real speed.

## Virtual Kindle

The emulator, firmware and QEMU are in `~/.cache/jellied-eel` (not in this repo). `./eink run kt4
--headless --qmp-socket --serial-socket` in `eink-emulator/` starts it; `k` there runs a command on
it, `shot NAME` takes a picture, `tap X Y` taps and `put` installs the latest build. It has no
Bluetooth, so `put` uses a stand-in `lipc-get-prop` that claims headphones while `/tmp/phones`
exists. It reboots where a real Kindle would sleep. Another chat may be using it: check `pgrep -af qemu-system`
first. To run beside it, copy
`machines/kt4` under a new name (`cp --reflink`, and the name in `machine.json`) and start that with
`--ssh-port 2232 --wifi-ssh-port 2233`.
