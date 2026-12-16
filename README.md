# Jellied Eel

**Music and audiobooks on a jailbroken Kindle**, from your own server or your own files, over Bluetooth.

![The player in all three themes](docs/showcase/themes.png)

### [📥 Install](INSTALL.md) · [📖 How to use it](USAGE.md) · [🖼️ Showcase](SHOWCASE.md) · [🔧 Development](DEVELOPMENT.md)

## Plays from

| | Music | Audiobooks | Keeps your server up to date |
|---|:---:|:---:|---|
| **[Jellyfin](https://jellyfin.org)** | ✅ | ✅ | Your place |
| **[Audiobookshelf](https://www.audiobookshelf.org)** | | ✅ | Your place |
| **[Navidrome](https://www.navidrome.org)**, or any Subsonic server | ✅ | | What you've played |
| **Files on the Kindle** | ✅ | ✅ | No server needed |

Add as many servers as you like. [How to add one](USAGE.md#adding-a-server)

## Highlights

- 🎧 **Stream it or keep it.** Play over Wi-Fi, or keep books and albums for when there isn't any.
- 📚 **Made for audiobooks.** Chapters, 0.75× to 3× speed, a sleep timer, and your place remembered.
- 🎨 **Three themes** drawn for e-ink: Classical marble, Art nouveau and Quiet minimal.
- 🌙 **Plays with the screen off**, or in the background while you read.
- 📖 **Works with KOReader.** Control playback without leaving your book.
- 🏠 **Audiobooks in the Kindle's own library**, with their covers.
- 💾 **Never fills your Kindle.** It always leaves some space free, and checks before every download.
- 🔒 **Careful with your servers.** It works with your own certificates, and never accepts an unknown one
  without asking.

[See it all in pictures →](SHOWCASE.md)

## Quick start

You need a jailbroken Kindle with KPM. Over SSH or in kterm on the Kindle:

```sh
/var/local/kmc/bin/kpm add-repo https://0bsidiansn0w.github.io/Jellied-eel/manifest.v2.json
/var/local/kmc/bin/kpm update
/var/local/kmc/bin/kpm install jellied-eel
```

Then open **Jellied Eel** from your library. For other ways to install, and help if it goes wrong, see
[INSTALL.md](INSTALL.md).

## Will it work on my Kindle?

It's made for touchscreen Kindles from the 2011 Touch onwards. Most recent ones play over Bluetooth, but
some older models have no sound at all. So far it has only been tried on a real **Kindle Basic (10th
generation)**. [Check your model](INSTALL.md#which-kindles)

## Thanks

[kindlemodding.org](https://kindlemodding.org) for nearly everything known about the Kindle, and
KindleAir and Sleeve for working out its sound. The fonts are under the SIL Open Font License.

## Licence

[MIT](LICENSE). The fonts and libraries it includes keep their own licences, which are in the
package's `licences` folder.
