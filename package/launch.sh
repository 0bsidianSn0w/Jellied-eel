#!/bin/sh
# Starts Jellied Eel, or brings it back if it's already running.
#   launch.sh              shows it
#   launch.sh open ID      carries on with an audiobook
#   launch.sh background   runs it without showing it, for KOReader
#
# It runs from a copy in /var/tmp. Run from the USB drive, it would crash when the drive is
# handed to a computer or the package is replaced.
#
# It ends when Jellied Eel does. If it ended sooner, the Kindle would put its home screen in front.
#
# Started as root, Jellied Eel carries on as the Kindle's ordinary user, "framework".
from=$(cd "$(dirname "$0")" && pwd)
cd /
user=framework
[ "$(id -u)" = 0 ] && id $user >/dev/null 2>&1 || user=
for to in /var/tmp/jellied-eel /tmp/jellied-eel; do
    if [ "$(cat "$to/BUILD" 2>/dev/null)" != "$(cat "$from/BUILD")" ]; then
        [ -x "$to/jellied-eel" ] && "$to/jellied-eel" stop
        rm -rf "$to"
        mkdir -p "$to" && cp "$from"/bin/* "$to/" && chmod 755 "$to" "$to"/* && cp "$from/BUILD" "$to/" || { rm -rf "$to"; continue; }
        sh "$from/koreader.sh" add
    fi
    "$to/jellied-eel" version >/dev/null 2>&1 || { rm -rf "$to"; continue; }
    : >"$to/log"
    # So that it can be replaced next time, whoever starts it.
    [ -n "$user" ] && chown -R $user "$to"
    # Nothing waits for this one, and this script may be holding on to things of KOReader's.
    [ "$1" = background ] && exec "$to/jellied-eel" background </dev/null >"$to/log" 2>&1
    if command -v setsid >/dev/null 2>&1; then
        setsid "$to/jellied-eel" "$@" </dev/null >"$to/log" 2>&1 &
    else
        nohup "$to/jellied-eel" "$@" </dev/null >"$to/log" 2>&1 &
    fi
    wait $!
    exit $?
done
echo "Jellied Eel can't run on this Kindle."
exit 1
