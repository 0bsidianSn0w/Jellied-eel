#!/bin/sh
# Starts Jellied Eel, or brings it back if it's already running.
#
# It runs from a copy in /var/tmp. Run from the USB drive, it would crash when the drive is
# handed to a computer or the package is replaced.
#
# It ends when Jellied Eel does. If it ended sooner, the Kindle would put its home screen in front.
from=$(cd "$(dirname "$0")" && pwd)
for to in /var/tmp/jellied-eel /tmp/jellied-eel; do
    if [ "$(cat "$to/BUILD" 2>/dev/null)" != "$(cat "$from/BUILD")" ]; then
        [ -x "$to/jellied-eel" ] && "$to/jellied-eel" stop
        rm -rf "$to"
        mkdir -p "$to" && cp "$from"/bin/* "$to/" && chmod 755 "$to"/* && cp "$from/BUILD" "$to/" || { rm -rf "$to"; continue; }
    fi
    "$to/jellied-eel" version >/dev/null 2>&1 || { rm -rf "$to"; continue; }
    if command -v setsid >/dev/null 2>&1; then
        setsid "$to/jellied-eel" </dev/null >"$to/log" 2>&1 &
    else
        nohup "$to/jellied-eel" </dev/null >"$to/log" 2>&1 &
    fi
    wait $!
    exit $?
done
echo "Jellied Eel can't run on this Kindle."
exit 1
