#!/bin/sh
# Name: Jellied Eel
# Author: Music and audiobooks
# DontUseFBInk
# Icon: data:image/png;base64,@ICON@
# Jellied Eel scriptlet
if [ -f /mnt/us/jellied-eel/app/launch.sh ]; then
    sh /mnt/us/jellied-eel/app/launch.sh
else
    /var/local/kmc/bin/kpm launch jellied-eel
fi
