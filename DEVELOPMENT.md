# Working on Jellied Eel

[← Back to the README](README.md)

It's written in Rust, with one small C program for the sound.

## Running it on a computer

`cargo run` opens a window.

| Variable | What it does |
|---|---|
| `JELLIED_EEL_DATA` | Moves its data folder |
| `JELLIED_EEL_SOUND` | The command that gets the sound |
| `JELLIED_EEL_SIZE` | The window's size, such as `1072x1448` |

`cargo test` needs `ffmpeg`, `openssl` and `python3`. Before a commit, `cargo fmt` and
`cargo clippy --all-targets` should have nothing to say.

| Command | What it does |
|---|---|
| `cargo test live -- --ignored --nocapture` | Signs in to the public demo servers, and plays a little from each |
| `JELLIED_EEL_LIVE="subsonic https://… name password" cargo test live_listening -- --ignored --nocapture` | The same with a server of yours. It never changes your place |
| `JELLIED_EEL_FUZZ=2000 cargo test damaged` | Feeds it thousands more damaged files |

In fish, put `env` in front of the last two.

## Where things are

| File | What it does |
|---|---|
| `src/app.rs`, `src/app/` | One thread that owns everything, and a file for each job: taps, menus, drawing, adding servers |
| `src/screens.rs`, `look.rs`, `gfx.rs` | The pages, the themes, and the drawing under them |
| `src/servers.rs`, `src/servers/` | What every server has in common, and a file for each kind |
| `src/net.rs`, `tls.rs`, `stream.rs` | Web requests, certificates, and files that play while they arrive |
| `src/sound.rs`, `player.rs`, `output.rs` | Decoding, playing, and the program that hands sound to the Kindle |
| `src/shelf.rs`, `ccat.rs` | Audiobooks in the Kindle's own library, and the percentage on their covers |
| `src/store.rs` | The only way to write to the USB drive, so that it never fills up |
| `src/tests/` | Tests by subject; `security.rs` plays the attacker |

`cargo run -- mockups` redraws the pictures in `docs/mockups`. The ones in `docs/showcase` are put together
from those, and from screenshots of the emulated Kindle.

## Building for the Kindle

This needs `zig` and `rustup target add armv7-unknown-linux-musleabihf`. Then `./package.sh` makes these in
`dist/`:

- `jellied-eel_VERSION.kpkg`, the package for KPM
- `jellied-eel_VERSION_usb.zip`, for installing over USB
- `repository/`, a KPM repository ready to put on a web server. KPM installs from a repository, not from a
  file.

The app carries its own C library, so one build suits every Kindle. The sound program needs the Kindle's
own, so both a hard-float and a soft-float one are included. What a Kindle can do is found by asking it,
not from a list of models.

## Publishing a new version

1. Raise the version in `Cargo.toml`.
2. Run `./package.sh`, then `git push github main`.
3. In [ididathing](https://github.com/0bsidianSn0w/ididathing), run
   `./publish.py ../jellied-eel/dist/jellied-eel_VERSION.kpkg`, then `./publish.py --push`.

## Security

- **Servers.** Nothing personal goes to a server until its certificate is trusted, or the user has agreed to go
  without encryption. A server can't send the app from `https` to `http`, or a sign-in to another host.
- **Passwords** aren't stored. The server's token is, in a file that only the app can read. Subsonic's own
  protocol signs every request with a salted MD5 hash of the password, so use a password you use nowhere else.
- **Files.** Damaged or hostile music, pictures and answers are expected. The worst they can do is not play.
- **On the Kindle**, the control socket is only open to the app's own user, and the program copy that root runs
  can't be changed by other users. The USB drive has no file permissions, though, so anything that can write to
  it can change what is started next time. That is true of everything on a jailbroken Kindle.
- Removing a server forgets its token here, but doesn't cancel it on the server.

## Root

The app runs as the Kindle's ordinary user, `framework`. Only the small program that makes the sound runs as
root, because 0.2.0 had no sound on a real Kindle without it. Opening KOReader again after a visit from it also
needs root.

## What has been tested

On a computer: all three kinds of server (played by stand-ins), downloads and the space limit,
certificates, seven audio formats, 10,800 damaged files, and the app itself at nine screen sizes.

Against the public demos of Navidrome, Subsonic, Jellyfin and Audiobookshelf: reaching them, reading their
answers, and refusing four kinds of bad certificate. Signing in to them is a separate test, above.

In an emulated Kindle Basic (10th generation) with Amazon's 5.18.1.1.1 firmware: starting from the
USB package, signing in over http and over https with a home-made certificate, streaming, keeping a
book and playing it offline, refusing a download when the Kindle is full, playing for eight minutes
with the screen off, coming back to the front, and Exit. With the jailbreak's own KPM (0.2.2) and a
repository on the same computer: installing, opening from the Kindle's library, going to the home
screen and back, upgrading while playing, and removing. Running without root, including keeping
awake with the screen off, and audiobooks in the library.

Version 0.2.3, there too: upgrading from 0.2.2 while it played, the question about an unencrypted server, streaming,
four minutes with the screen off, starting hidden as KOReader does, KPM, and two break-in attempts as the ordinary
user, neither of which got root. Version 0.2.4: the percentage on covers while listening, pausing and closing, and
books appearing in the library by default, for new and upgraded installs. Version 0.2.5: books opened by tapping
their covers, with and without headphones, switching between them, and each way out.

On a real Kindle Basic (10th generation): opening from the library, the three themes, pairing
headphones, playing for about five minutes with the screen off, and sound from 0.2.1 after installing it
with KPM.

The KOReader plugin has been run only against stand-ins for KOReader, not KOReader itself.

Not tested: an hour or more with the screen off, battery use, and any other Kindle model, including
all the older soft-float ones.
