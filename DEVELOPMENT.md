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

`cargo test` needs `ffmpeg`, `openssl` and `python3`.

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
2. Run `./package.sh`, then `tools/pages.sh`.
3. Run `git push github main gh-pages`. GitHub Pages serves the `gh-pages` branch.

## Root

The app runs as the Kindle's ordinary user, `framework`. Only the small program that makes the sound runs as
root, because 0.2.0 had no sound on a real Kindle without it. Opening KOReader again after a visit from it also
needs root.

## What has been tested

On a computer: all three kinds of server (played by stand-ins), downloads and the space limit,
certificates, seven audio formats, and the app itself at nine screen sizes.

In an emulated Kindle Basic (10th generation) with Amazon's 5.18.1.1.1 firmware: starting from the
USB package, signing in over http and over https with a home-made certificate, streaming, keeping a
book and playing it offline, refusing a download when the Kindle is full, playing for eight minutes
with the screen off, coming back to the front, and Exit. With the jailbreak's own KPM (0.2.2) and a
repository on the same computer: installing, opening from the Kindle's library, going to the home
screen and back, upgrading while playing, and removing. Running without root, including keeping
awake with the screen off, and audiobooks in the library.

On a real Kindle Basic (10th generation): opening from the library, the three themes, pairing
headphones, playing for about five minutes with the screen off, and sound from 0.2.1 after installing it
with KPM.

The KOReader plugin has been run only against stand-ins for KOReader, not KOReader itself.

Not tested: an hour or more with the screen off, battery use, and any other Kindle model, including
all the older soft-float ones.
