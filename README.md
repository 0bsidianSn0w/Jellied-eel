# Jellied Eel

Music and audiobooks on a jailbroken Kindle, from Jellyfin, Navidrome (or any Subsonic server),
Audiobookshelf, or your own files. It streams, and it keeps things for listening without Wi-Fi.

![The three themes](docs/mockups/all-marble.png)

**It runs on the real firmware of a Kindle Basic (10th generation) in an emulator, but not yet on a real Kindle.** See [What has been tested](#what-has-been-tested).

## What it does

- Three themes in one app: Classical marble, Quiet minimal and Art nouveau (Settings, Look).
- Plays MP3, AAC (M4A and M4B), ALAC, FLAC, Ogg Vorbis and WAV. Jellyfin and Navidrome convert
  anything else while streaming; Audiobookshelf doesn't.
- Chapters, speed from 0.75× to 3× without changing pitch, a sleep timer, and 30 second skips.
- Remembers your place and shares it with Jellyfin and Audiobookshelf. Places reached without
  Wi-Fi are sent later.
- Pauses and steps back when your headphones disconnect.
- **Exit** is in the corner of every main page and goes to the Kindle home screen. If something is
  playing, you can leave it playing; opening Jellied Eel again brings it back.

## Space

Some space is always kept free so that the Kindle goes on working: a tenth of the storage, never
less than 250 MB or more than 1 GB unless you choose otherwise. It's checked when you ask to keep
something (counting downloads still to come), again as each file starts, and while it is written.
A download that would go past the limit is refused or paused, and can be carried on later.
Streaming stores no music; only small covers are saved, and not when space is short.

## Your own certificates

- Copy `.pem`, `.crt`, `.cer` or `.der` files into `jellied-eel/certificates` on the USB drive. A
  home certificate authority works, and so does a server's own self-signed certificate.
- Or sign in without one: the app shows the fingerprint and asks. Accepting it trusts that one
  certificate for that one server.

There's no setting to accept any certificate, and nothing is sent until one has been accepted.

## Installing

Needs a jailbroken Kindle. `./package.sh` makes both of these in `dist/`:

- `jellied-eel_VERSION.kpkg` for KPM. KPM 0.2.2 installs only from a repository, not from a file.
- `jellied-eel_VERSION_usb.zip`: unpack onto the USB drive, eject, and open Jellied Eel from the
  library.

To add a server without typing on the Kindle, see [package/README.txt](package/README.txt).

## Which Kindles

The same package covers hard-float (`hf`) and soft-float (`sf`) firmware. The app carries its own C
library, and includes both versions of the small program that needs the Kindle's.

| Kindles | Sound | |
|---|---|---|
| Basic 8th gen and later, Oasis, Paperwhite 4 and later, Scribe, Colorsoft | Bluetooth | Should work |
| Touch (2011) | Headphone socket | Should work |
| Paperwhite 1 to 3, Voyage, Basic 7th gen | None, except by USB adapter | Opens, but has nothing to play through |
| Kindle 1, 2, DX, Keyboard, Kindle 4 | | Not supported: no touch screen, and no window system to draw in |

"Should work" follows from the KindleModding wiki and other people's projects. What a Kindle can do
is found by asking it, not from a list of models. Titles in Chinese, Japanese or Korean don't
display, because the bundled fonts don't cover them.

## What has been tested

On a computer: all three kinds of server (played by stand-ins), downloads and the space limit,
certificates, seven audio formats, and the app itself at eight screen sizes. Run `cargo test`; it
needs `ffmpeg`, `openssl` and `python3`.

In an emulated Kindle Basic (10th generation) with Amazon's 5.18.1.1.1 firmware: starting from the
USB package, signing in over http and over https with a home-made certificate, streaming, keeping a
book and playing it offline, refusing a download when the Kindle is full, playing for eight minutes
with the screen off, coming back to the front, and Exit. With the jailbreak's own KPM (0.2.2) and a
repository on the same computer: installing, opening from the Kindle's library, going to the home
screen and back, upgrading while playing, and removing.

Not tested: Bluetooth headphones (the emulator has none, so they were faked), the pairing window,
real e-ink, battery use, and any other Kindle model, including all the
older soft-float ones.

## Working on it

`cargo run` opens a window. `JELLIED_EEL_DATA` moves its data folder, `JELLIED_EEL_SOUND` is the
command that gets the sound, and `JELLIED_EEL_SIZE=1072x1448` picks a size.
`cargo run -- mockups` redraws the pictures in `docs/mockups`.

Building for Kindle needs `zig` and `rustup target add armv7-unknown-linux-musleabihf`.

## Thanks

[kindlemodding.org](https://kindlemodding.org) for nearly everything known about the Kindle, and
KindleAir and Sleeve for working out its sound. The fonts are under the SIL Open Font License.
