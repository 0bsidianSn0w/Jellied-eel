# Jellied Eel

Music and audiobooks on a jailbroken Kindle, from Jellyfin, Navidrome (or any Subsonic server),
Audiobookshelf, or your own files. It streams, and it keeps things for listening without Wi-Fi.

![The three themes](docs/mockups/all-marble.png)

**It runs on a real Kindle Basic (10th generation), with Bluetooth headphones.** See [What has been tested](#what-has-been-tested).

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

- Shows the Kindle's own bar along the top, unless you hide it in Settings.
- Runs as the Kindle's ordinary user, `framework`. Only the small program that makes the sound runs as
  root, because the Kindle's sound service belongs to root.

## Your own audiobooks and music

No server is needed. Connect the Kindle by USB, copy files into `audiobooks` or `music` at the top of
its drive, and eject it. They're under Books and Music; if something new isn't there, use Settings,
"Look for new music and books".

```
audiobooks/
  The Salt Road Home.m4b          one file is one book
  The Winter Orchard/             a folder of files is one book
    cover.jpg
    01 The Letter.mp3
    02 The Frost.mp3
  P. D. Marlowe/                  folders can go inside folders
    Lanterns/
      Lanterns.m4b
music/
  Low Cloud/                      a folder is one album
    01 Harbour.flac
```

- MP3, M4A, M4B, AAC, FLAC, Ogg Vorbis and WAV. Not Opus, and not books with copy protection, such as
  Audible's AAX.
- Give each book its own folder inside an author's folder. Several books loose in one folder would be
  taken for one long book.
- Files play in the order of their names, with 2 before 10. Titles and authors come from the files'
  tags, or else from the file or folder name.
- The chapters inside an M4B are used if it has the usual list of them. In a folder, each file is a
  chapter.
- The cover is `cover.jpg`, `folder.jpg` or `cover.png` in the folder, or else the picture inside the
  first file.

## Books on the Kindle home screen

Settings, "Books on the Kindle home screen", puts audiobooks in the Kindle's library with their own
covers: those you've started, or those you've kept as well, up to 30. Opening one carries on
where you were. Deleting one there only takes away the entry. It's off until you choose.

The Kindle files them as documents, so they don't show under its Audiobooks filter.

## KOReader

If KOReader is installed, opening Jellied Eel after installing it adds a plugin. Restart KOReader
and it's under Tools, Jellied Eel: play, skip, change chapter or volume, and pick an audiobook, all
while reading. What's playing shows in KOReader's status bar, and play, skip and open can be given
gestures. "Open Jellied Eel" closes KOReader first, because the two can't share the screen, and
opens it again afterwards.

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

Needs a jailbroken Kindle. `./package.sh` makes these in `dist/`:

- `repository/`, a KPM repository to put on a web server. KPM installs only from a repository, not
  from a file. Over SSH or in kterm on the Kindle, with the full path, because plain `kpm` isn't found:

  ```sh
  /var/local/kmc/bin/kpm add-repo https://0bsidiansn0w.github.io/Jellied-eel/manifest.v2.json
  /var/local/kmc/bin/kpm update
  /var/local/kmc/bin/kpm install jellied-eel
  ```

  The name has to be exactly `jellied-eel`, in lower case. Anything else gives "Could not find
  artifact for given target"; `/var/local/kmc/bin/kpm search jellied` shows whether KPM has it listed.

  It replaces a copy installed over USB and keeps its settings.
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
screen and back, upgrading while playing, and removing. Running without root, including keeping
awake with the screen off, and audiobooks in the library.

On a real Kindle Basic (10th generation): opening from the library, the three themes, pairing
headphones, and playing for about five minutes with the screen off.

The KOReader plugin has been run only against stand-ins for KOReader, not KOReader itself.

Not tested: an hour or more with the screen off, battery use, and any other Kindle model, including
all the older soft-float ones.

## Working on it

`cargo run` opens a window. `JELLIED_EEL_DATA` moves its data folder, `JELLIED_EEL_SOUND` is the
command that gets the sound, and `JELLIED_EEL_SIZE=1072x1448` picks a size.
`cargo run -- mockups` redraws the pictures in `docs/mockups`.

Building for Kindle needs `zig` and `rustup target add armv7-unknown-linux-musleabihf`.

To publish a new version: raise it in `Cargo.toml`, run `./package.sh` and `tools/pages.sh`, then
`git push github main gh-pages`. GitHub Pages serves the `gh-pages` branch.

## Thanks

[kindlemodding.org](https://kindlemodding.org) for nearly everything known about the Kindle, and
KindleAir and Sleeve for working out its sound. The fonts are under the SIL Open Font License.

## Licence

[MIT](LICENSE). The fonts and libraries it includes keep their own licences, which are in the
package's `licences` folder.
