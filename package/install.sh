#!/bin/sh
mkdir -p /mnt/us/jellied-eel/certificates /mnt/us/music /mnt/us/audiobooks
# The program of a copy installed over USB, which would be opened instead of this one. Settings,
# downloads and certificates are elsewhere.
rm -rf /mnt/us/jellied-eel/app
# Copying it again makes the Kindle drop it from the library and index it afresh, so only copy
# it if it changed.
s="/mnt/us/documents/Jellied Eel.sh"
cmp -s "scriptlets/Jellied Eel.sh" "$s" || cp "scriptlets/Jellied Eel.sh" "$s" || exit 1
sh ./koreader.sh add
echo "Jellied Eel is in your library."
