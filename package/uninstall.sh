#!/bin/sh
# Music, books and settings are left alone; README.txt says where they are.
for d in /var/tmp/jellied-eel /tmp/jellied-eel; do
    [ -x "$d/jellied-eel" ] && "$d/jellied-eel" stop
    rm -rf "$d"
done
[ "$1" = "upgrade" ] && exit 0
sh ./koreader.sh remove
# The audiobooks it put in the library, which only it can open.
b="/mnt/us/documents/Jellied Eel books"
for f in "$b"/*.sh; do
    grep -q "^# Jellied Eel book" "$f" 2>/dev/null || continue
    rm -f "$f" "$f.sdr/icon.png"
    rmdir "$f.sdr" 2>/dev/null
done
rmdir "$b" 2>/dev/null
s="/mnt/us/documents/Jellied Eel.sh"
grep -q "^# Jellied Eel scriptlet" "$s" 2>/dev/null && rm -f "$s"
exit 0
