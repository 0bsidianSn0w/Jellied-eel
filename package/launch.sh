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
# Started as root, Jellied Eel carries on as the Kindle's ordinary user, "framework", and leaves
# only its sound helper as root. So the copy stays root's, where "framework" can't change it.
umask 022
from=$(cd "$(dirname "$0")" && pwd)
cd / || exit 1
for to in /var/tmp/jellied-eel /tmp/jellied-eel; do
    # One that is a link, or that somebody else owns, could be anything.
    if { [ "$(id -u)" = 0 ] && [ ! -O "$to" ]; } || [ -L "$to" ] ||
        [ "$(cat "$to/BUILD" 2>/dev/null)" != "$(cat "$from/BUILD")" ]; then
        rm -rf "$to" 2>/dev/null
        mkdir "$to" 2>/dev/null && cp "$from"/bin/* "$to/" && chmod 755 "$to"/* && cp "$from/BUILD" "$to/" || {
            rm -rf "$to" 2>/dev/null
            continue
        }
        "$to/jellied-eel" stop
        sh "$from/koreader.sh" add
    fi
    "$to/jellied-eel" version >/dev/null 2>&1 || { rm -rf "$to"; continue; }
    log=$to/log
    (: >"$log") 2>/dev/null || log=/dev/null
    # Nothing waits for this one, and this script may be holding on to things of KOReader's.
    [ "$1" = background ] && exec "$to/jellied-eel" background </dev/null >"$log" 2>&1
    if command -v setsid >/dev/null 2>&1; then
        setsid "$to/jellied-eel" "$@" </dev/null >"$log" 2>&1 &
    else
        nohup "$to/jellied-eel" "$@" </dev/null >"$log" 2>&1 &
    fi
    wait $!
    exit $?
done
echo "Jellied Eel can't run on this Kindle."
exit 1
