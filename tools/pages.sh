#!/bin/sh
# Puts dist/repository on the local branch gh-pages, which GitHub Pages serves. It doesn't push:
#   git push github gh-pages
# Run ./package.sh first. The files you have open and the branch you are on are left alone.
set -eu
cd "$(dirname "$0")/.."
[ -f dist/repository/manifest.v2.json ] || { echo "Run ./package.sh first."; exit 1; }
index=$(mktemp -u)
trap 'rm -f "$index"' EXIT
export GIT_INDEX_FILE="$index"
git --work-tree=dist/repository add -A -f .
tree=$(git write-tree)
old=$(git rev-parse -q --verify refs/heads/gh-pages || true)
if [ -n "$old" ] && [ "$(git rev-parse "$old^{tree}")" = "$tree" ]; then
    echo "gh-pages is already up to date."
    exit 0
fi
new=$(git commit-tree -S ${old:+-p "$old"} -m "Jellied Eel $(target/debug/jellied-eel version)" "$tree")
git update-ref refs/heads/gh-pages "$new"
git ls-tree -r --name-only gh-pages
