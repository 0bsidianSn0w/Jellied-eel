#!/bin/sh
# Adds the plugin to KOReader, if it's installed, or takes it away: koreader.sh add | remove
p=/mnt/us/koreader/plugins
[ -d $p ] || exit 0
mine=$(cd "$(dirname "$0")" && pwd)/jelliedeel.koplugin
p=$p/jelliedeel.koplugin
if [ "$1" = remove ]; then
    rm -f $p/main.lua $p/_meta.lua
    rmdir $p 2>/dev/null
    exit 0
fi
mkdir -p $p
for f in main.lua _meta.lua; do
    cmp -s "$mine/$f" $p/$f || cp "$mine/$f" $p/$f
done
exit 0
