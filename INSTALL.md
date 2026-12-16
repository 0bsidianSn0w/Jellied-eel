# Installing Jellied Eel

[← Back to the README](README.md) · [How to use it](USAGE.md)

- [With KPM](#with-kpm)
- [Over USB](#over-usb)
- [Updating](#updating)
- [Removing it](#removing-it)
- [If something goes wrong](#if-something-goes-wrong)
- [Which Kindles](#which-kindles)

You need a **jailbroken Kindle**. [kindlemodding.org](https://kindlemodding.org) explains how to do that.

## With KPM

KPM is the package manager that comes with current jailbreaks. Turn Wi-Fi on, then run these **on the
Kindle**, over SSH or in kterm:

```sh
/var/local/kmc/bin/kpm add-repo https://0bsidiansn0w.github.io/ididathing/manifest.v2.json
/var/local/kmc/bin/kpm update
/var/local/kmc/bin/kpm install jellied-eel
```

Open **Jellied Eel** from your library.

- Use the full path. Plain `kpm` may not be found.
- The address starts with a zero, and everything in it is lower case.
- `add-repo` is reported not to work from the Kindle's search bar, because the bar refuses web addresses.

## Over USB

There's no ready-made download for this yet, so you [build it yourself](DEVELOPMENT.md#building-for-the-kindle).

1. Unpack `jellied-eel_VERSION_usb.zip` onto the top of the Kindle's USB drive.
2. Eject the Kindle.
3. Open **Jellied Eel** from your library.

Installing with KPM later replaces this copy and keeps your settings and downloads.

## Updating

```sh
/var/local/kmc/bin/kpm install jellied-eel
```

This fetches the newest version and keeps your settings, sign-ins and downloads.

If you installed it before it moved to [ididathing](https://github.com/0bsidianSn0w/ididathing), run these
first. The old address no longer works.

```sh
/var/local/kmc/bin/kpm remove-repo jellied-eel
/var/local/kmc/bin/kpm add-repo https://0bsidiansn0w.github.io/ididathing/manifest.v2.json
/var/local/kmc/bin/kpm update
```

## Removing it

```sh
/var/local/kmc/bin/kpm uninstall jellied-eel
```

Your music, books and settings are left alone. To remove those too, delete:

- `jellied-eel` on the USB drive, which holds everything you chose to keep
- `/var/local/jellied-eel` on the Kindle, which holds settings and sign-ins

## If something goes wrong

| What you see | What to do |
|---|---|
| `Could not find artifact for given target` | Check the name is exactly `jellied-eel`. `/var/local/kmc/bin/kpm search jellied` shows whether KPM can see it. |
| `Could not fetch url` | Check Wi-Fi, and the address you added. `/var/local/kmc/bin/kpm list-repo` shows it. |
| `Invalid manifest version` | KPM is too old. Run `/var/local/kmc/bin/kpm install kpm`. |
| It isn't in the library | Wait 15 seconds or so. The Kindle takes a moment to notice it. |
| `The sound output stopped` | Update to 0.2.1 or later. If it still happens, please [open an issue](https://github.com/0bsidianSn0w/Jellied-eel/issues) with what `cat /var/tmp/jellied-eel/log` prints. |

## Which Kindles

| Kindles | Sound | |
|---|---|---|
| **Basic 10th gen** | Bluetooth | Tested |
| Basic 8th gen and later, Oasis, Paperwhite 4 and later, Scribe, Colorsoft | Bluetooth | Should work |
| Touch (2011) | Headphone socket | Should work |
| Paperwhite 1 to 3, Voyage, Basic 7th gen | None, except by USB adapter | Opens, but has nothing to play through |
| Kindle 1, 2, DX, Keyboard, Kindle 4 | | Not supported: no touchscreen, and no window system to draw in |

"Should work" follows from the KindleModding wiki and other people's projects, not from trying it. If you
try another model, please [say how it went](https://github.com/0bsidianSn0w/Jellied-eel/issues).

One package covers both kinds of firmware, hard-float (`hf`) and soft-float (`sf`).
