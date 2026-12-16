# Using Jellied Eel

[← Back to the README](README.md) · [Installing](INSTALL.md) · [Showcase](SHOWCASE.md)

- [Connecting headphones](#connecting-headphones)
- [Adding a server](#adding-a-server)
- [Your own audiobooks and music](#your-own-audiobooks-and-music)
- [Playing](#playing)
- [Keeping things for offline](#keeping-things-for-offline)
- [Leaving, and playing in the background](#leaving-and-playing-in-the-background)
- [Books on the Kindle home screen](#books-on-the-kindle-home-screen)
- [KOReader](#koreader)
- [Your own certificates](#your-own-certificates)
- [Servers without encryption](#servers-without-encryption)
- [Settings](#settings)

## Connecting headphones

Go to **Settings → Sound and headphones**. Headphones or speakers the Kindle already knows are under
**Connect**. For new ones, choose **Pair new headphones**. The volume is here too.

If they disconnect while something is playing, it pauses and steps back a little.

## Adding a server

Go to **Settings → Servers → Add a server** and choose which kind it is.

| Server | Gives you | Signing in |
|---|---|---|
| Jellyfin | Music and audiobooks | Quick Connect or a password |
| Navidrome, or any other Subsonic server | Music | A password |
| Audiobookshelf | Audiobooks | A password |

- **Quick Connect** saves typing a password on the Kindle. It shows a short code, which you enter in
  Jellyfin on your phone or computer.
- You can add several servers. Their books and music appear together.

### Without typing on the Kindle

Make a file called `add-server.txt` in the `jellied-eel` folder on the USB drive, then open Jellied Eel:

```
type = jellyfin
address = music.example.com
user = me
password = secret
```

`type` can be `jellyfin`, `navidrome` or `audiobookshelf`. The file is deleted as soon as it has been read.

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

## Playing

- **Skip** back or forward 30 seconds, or to the chapter or song before or after. Tap the progress bar to
  jump anywhere.
- **Chapters** lists them all. For an album, this is **Up next**.
- **Speed** goes from 0.75× to 3×, without changing the pitch.
- **Sleep timer** stops after 10 to 90 minutes, or at the end of the chapter. For music, it can stop at
  the end of the song, or after 3 or 5 songs.

Pausing and carrying on repeats about two seconds, so that you can pick up the thread.

Your place is remembered, and shared with Jellyfin and Audiobookshelf. Places you reach without Wi-Fi are
sent later. Navidrome is told what you've played.

MP3, AAC (M4A and M4B), ALAC, FLAC, Ogg Vorbis and WAV play as they are. Jellyfin and Navidrome convert
anything else while streaming; Audiobookshelf doesn't.

Titles in Chinese, Japanese or Korean don't display yet, because the fonts don't cover them.

## Keeping things for offline

Open a book or album and choose **Keep**. The button shows its size, and the bar below shows what that
would do to your space. **Storage** lists everything you've kept, and the bin beside each one deletes it
from the Kindle but not from your server.

Some space is always kept free so that the Kindle goes on working: a tenth of the storage, never
less than 250 MB or more than 1 GB unless you choose otherwise. It's checked when you ask to keep
something (counting downloads still to come), again as each file starts, and while it is written.
A download that would go past the limit is refused or paused, and can be carried on later.
Streaming stores no music; only small covers are saved, and not when space is short.

You can change how much is kept free in **Settings → Space to keep free**.

## Leaving, and playing in the background

**Exit** is in the corner of every main page. If something is playing, you can leave it playing while you
do something else. Open Jellied Eel again to get back to it. It also plays on with the screen off.

## Books on the Kindle home screen

The audiobooks you've started or kept are in the Kindle's library with their own covers, up to 30. Opening one
carries on where you were, and the corner of its cover shows how much you've heard, as it does for ebooks.
Deleting one there only takes away the entry.

A book opened from its cover shows only the player, with **Exit** in the corner. If it's playing, Exit asks
whether to keep playing. For everything else, open Jellied Eel itself.

Settings, "Books on the Kindle home screen", changes this to only those you've started, or none.

The Kindle files them as documents, so they don't show under its Audiobooks filter.

## KOReader

If KOReader is installed, opening Jellied Eel after installing it adds a plugin. Restart KOReader
and it's under Tools, Jellied Eel: play, skip, change chapter or volume, and pick an audiobook, all
while reading. What's playing shows in KOReader's status bar, and play, skip and open can be given
gestures. "Open Jellied Eel" closes KOReader first, because the two can't share the screen, and
opens it again afterwards.

The plugin is new, and hasn't been tested in the real KOReader yet.

## Your own certificates

- Copy `.pem`, `.crt`, `.cer` or `.der` files into `jellied-eel/certificates` on the USB drive. A
  home certificate authority works, and so does a server's own self-signed certificate.
- Or sign in without one: the app shows the fingerprint and asks. Accepting it trusts that one
  certificate for that one server.

There's no setting to accept any certificate, and nothing is sent until one has been accepted.

## Servers without encryption

Jellied Eel always tries `https` first. If a server can only be reached over plain `http`, it says so and asks
before it sends anything. Choose **Connect anyway** to use it.

Without encryption, anyone on the same network, or between you and the server, could read your password and see
what you listen to. That's usually fine on your own Wi-Fi at home, but not over the internet or public Wi-Fi.
A server that begins with `https` can't quietly move the app to `http`.

## Settings

| | |
|---|---|
| Look | Classical marble, Quiet minimal or Art nouveau |
| Servers | Add or remove them |
| Space to keep free | How much storage downloads must leave alone |
| Sound and headphones | Volume, connecting and pairing |
| Certificates | Which of your own are in use |
| Kindle's own top bar | Shown or hidden |
| Look for new music and books | Checks your servers and the files on the Kindle |
| Books on the Kindle home screen | Those you've started or kept (unless you change it), only those you've started, or none |
