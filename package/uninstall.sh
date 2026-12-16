#!/bin/sh
# Music, books and settings are left alone; README.txt says where they are.
for d in /var/tmp/jellied-eel /tmp/jellied-eel; do
    [ -x "$d/jellied-eel" ] && "$d/jellied-eel" stop
    rm -rf "$d"
done
[ "$1" = "upgrade" ] && exit 0
s="/mnt/us/documents/Jellied Eel.sh"
grep -q "^# Jellied Eel scriptlet" "$s" 2>/dev/null && rm -f "$s"
exit 0
