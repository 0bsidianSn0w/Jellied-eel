#!/bin/sh
# Builds everything and leaves the packages in dist/.
set -eu
cd "$(dirname "$0")"
target=armv7-unknown-linux-musleabihf
# Without these, the paths of whoever builds it, user name and all, end up in the program.
cargo build --release --target $target --config "target.$target.rustflags=['--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo', '--remap-path-prefix=$(rustc --print sysroot)=/rust', '--remap-path-prefix=$HOME=/home']"
cargo build
rm -rf build dist
root=build/kpm
mkdir -p $root/bin $root/scriptlets $root/licences dist

# One program for every Kindle, because it carries its own C library. The sound helper has to
# match the firmware, so both kinds are included and the program uses the one that runs.
# Lazy binding is needed: without it the Kindle's old loader crashes before the helper starts.
cp target/$target/release/jellied-eel $root/bin/
zig cc -target arm-linux-gnueabihf.2.20 -mcpu=cortex_a8 -Os -s -Wall -Wl,-z,lazy -o $root/bin/eel-sound-hf helper/eel-sound.c -ldl
zig cc -target arm-linux-gnueabi.2.12 -mcpu=cortex_a8 -Os -s -Wall -Wl,-z,lazy -o $root/bin/eel-sound-sf helper/eel-sound.c -ldl

version=$(target/debug/jellied-eel version)
target/debug/jellied-eel icon build/icon.png
cp package/launch.sh package/install.sh package/uninstall.sh package/koreader.sh package/README.txt $root/
cp -r package/jelliedeel.koplugin $root/
cp LICENSE $root/licences/
cp assets/fonts/*OFL* $root/licences/
cargo metadata --format-version 1 --filter-platform $target | python3 -I tools/licences.py > $root/licences/libraries.txt
cat $root/bin/* $root/jelliedeel.koplugin/* | sha256sum | cut -c1-16 > $root/BUILD
awk -v icon="$(base64 -w0 build/icon.png)" '{ i = index($0, "@ICON@"); if (i) $0 = substr($0, 1, i - 1) icon; print }' package/scriptlet.sh > "$root/scriptlets/Jellied Eel.sh"
# No list of platforms means all of them, as KPM's own helper does it. KPM leaves out a package
# whose list it doesn't match without a word, and then "could not find artifact for given target".
cat > $root/manifest.json <<M
{
  "manifest_version": 2,
  "id": "jellied-eel",
  "name": "Jellied Eel",
  "author": "awkgnu",
  "description": "Music and audiobooks from Jellyfin, Navidrome, Audiobookshelf or your own files.",
  "version": [$(echo "$version" | tr . ,)],
  "dependencies": [],
  "supported_platforms": null
}
M
chmod 755 $root/*.sh $root/bin/* "$root/scriptlets/Jellied Eel.sh"
(cd $root && tar --owner=0 --group=0 -czf "../../dist/jellied-eel_${version}.kpkg" *)

usb=build/usb
mkdir -p $usb/documents $usb/jellied-eel/app $usb/jellied-eel/certificates $usb/music $usb/audiobooks
cp "$root/scriptlets/Jellied Eel.sh" $usb/documents/
cp -r $root/bin $root/BUILD $root/launch.sh $root/koreader.sh $root/jelliedeel.koplugin $root/README.txt $root/licences $usb/jellied-eel/app/
(cd $usb && bsdtar -a -cf "../../dist/jellied-eel_${version}_usb.zip" *)

# A KPM repository, ready to be put on any web server, such as GitHub Pages.
repo=dist/repository
mkdir -p $repo/packages
cp "dist/jellied-eel_${version}.kpkg" $repo/packages/
sed "s/@VERSION@/$version/" package/repository/index.html > $repo/index.html
: > $repo/.nojekyll
cat > $repo/manifest.v2.json <<M
{
  "manifest_version": 2,
  "id": "jellied-eel",
  "name": "Jellied Eel",
  "description": "Music and audiobooks for jailbroken Kindles.",
  "packages": {
    "jellied-eel": {
      "name": "Jellied Eel",
      "author": "awkgnu",
      "description": "Music and audiobooks from Jellyfin, Navidrome, Audiobookshelf or your own files.",
      "artifacts": [
        {
          "url": "packages/jellied-eel_${version}.kpkg",
          "version": [$(echo "$version" | tr . ,)],
          "dependencies": [],
          "supported_platforms": null
        }
      ]
    }
  }
}
M
ls -l dist $repo
