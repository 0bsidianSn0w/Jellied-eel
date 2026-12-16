#!/bin/sh
# Saves what the Kindle says about Bluetooth and sound to /mnt/us/jellied-eel/bt-log.txt.
# Changes nothing else. Nothing is sent anywhere.
su=/var/local/mkk/su
if [ "$(id -u)" != 0 ] && [ -z "$1" ] && [ -x $su ]; then
    exec $su -c "sh '$0' again"
fi
out=/mnt/us/jellied-eel/bt-log.txt
{
    date; id; cat /etc/prettyversion.txt; cat /mnt/us/jellied-eel/app/BUILD
    echo "== app log"; cat /var/tmp/jellied-eel/log /tmp/jellied-eel/log 2>&1
    echo "== running"; ps -eo pid,etime,args 2>/dev/null | grep -E "eel|btfd|btmanager|bluetooth|bsa|audiomgrd|playermgr" | grep -v grep
    echo "== state"
    for p in BTstate BTenable BTconnectedDevName; do echo "$p: $(lipc-get-prop com.lab126.btfd $p 2>&1)"; done
    echo "power: $(lipc-get-prop com.lab126.powerd state 2>&1)"
    echo "== properties"; lipc-probe com.lab126.btfd 2>&1; lipc-probe com.lab126.audiomgrd 2>&1
    echo "== system log"
    grep -iE "btfd|bluetooth|btmanager|bt_wizard|a2dp|avrcp|audiomgrd|mixer|playermgr|jelliedeel|eel-sound|shell_integration" /var/log/messages | tail -n 2500
} > "$out" 2>&1
sync
echo "Saved $(wc -l < $out) lines to $out"
