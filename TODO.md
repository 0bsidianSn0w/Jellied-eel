# To do

## First: confirm on a real Kindle

Nothing below starts until this is done. The test device is the J9G29R (Kindle Basic, 10th generation).

- [ ] Starts from the library, and Exit returns to the Kindle home screen
- [ ] All three themes look right on the real e-ink screen
- [ ] Sound over Bluetooth, for at least an hour, with the screen off
- [ ] Pairing new headphones, and reconnecting known ones
- [ ] Installing, upgrading and removing with KPM
- [ ] Downloads stop before the reserved space is used
- [ ] Signing in to a server that uses its own certificate

## Then look into

- [ ] **Books on the normal Kindle home screen.** Have audiobooks sit in the Kindle library as if
      they were Audible books, with their own covers, but open in Jellied Eel.
      - A lead from the wiki: any `.sh` file in `documents` is indexed as a book, with `# Name:`,
        `# Author:` and `# Icon:` (a PNG). One per audiobook, running `jellied-eel` with the
        book's id, would do it. Its `on_remove` hook could delete the download too.
      - Needs finding out: whether they can show under the Audiobooks filter, and show progress.
- [ ] **KOReader integration.**
      - Open Jellied Eel from KOReader and go back to it, and control playback while reading.
      - Perhaps pair an ebook with its audiobook and keep the two places together.
