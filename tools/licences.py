"""Reads `cargo metadata` and prints the licences of every library the program is built from."""
import collections, json, os, sys

texts, mpl = collections.defaultdict(list), []
for p in sorted(json.load(sys.stdin)["packages"], key=lambda p: p["name"]):
    if not p["source"]:
        continue
    name = f'{p["name"]} {p["version"]} ({p["license"]})'
    d = os.path.dirname(p["manifest_path"])
    files = sorted(f for f in os.listdir(d) if f.upper().startswith(("LICEN", "COPY", "NOTICE", "UNLICENSE")) and os.path.isfile(os.path.join(d, f)))
    if p["license"] == "MPL-2.0":
        mpl.append(f'{name}\n    https://crates.io/crates/{p["name"]}/{p["version"]}')
    elif not files:
        sys.exit(f"{name} has no licence file: add its licence by hand")
    for f in files:
        texts[open(os.path.join(d, f), encoding="utf-8", errors="replace").read().strip()].append(name)

print("Jellied Eel is built from these libraries.\n")
print("Used unchanged, under the Mozilla Public License 2.0 (https://mozilla.org/MPL/2.0/).\nTheir source code is at the addresses given.\n")
print("\n".join(mpl))
for text, names in texts.items():
    print("\n" + "=" * 80 + "\n" + "\n".join(dict.fromkeys(names)) + "\n" + "-" * 80 + "\n" + text)
