#!/usr/bin/env python3
"""Writes the licence texts of every crate built into VT-LINK: third-party.py OUTPUT"""
import json, pathlib, subprocess, sys

root = pathlib.Path(__file__).resolve().parent.parent
crates = {}
for target in ("x86_64-unknown-linux-gnu", "x86_64-pc-windows-gnu"):
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version=1", "--filter-platform", target], cwd=root))
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo, seen = [i for i, p in packages.items() if p["name"] == "vt-app"], set()
    while todo:
        i = todo.pop()
        if i in seen: continue
        seen.add(i)
        # Only what is linked in: no dev or build dependencies.
        todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    crates |= {(p["name"], p["version"]): p for i, p in packages.items() if i in seen and p["source"]}

texts, missing = {}, []
for key, p in sorted(crates.items()):
    folder = pathlib.Path(p["manifest_path"]).parent
    found = [f for f in sorted(folder.iterdir()) if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"))]
    if not found: missing.append(" ".join(key))
    for f in found: texts.setdefault(f.read_text(errors="replace").strip(), []).append(" ".join(key))

out = ["VT-LINK contains these open-source components.", ""]
out += [f"{n} {v}  ({p['license'] or 'see its text'})  {p['repository'] or ''}".rstrip() for (n, v), p in sorted(crates.items())]
for text, users in texts.items(): out += ["", "=" * 78, "Used by: " + ", ".join(dict.fromkeys(users)), "", text]
out += ["", "=" * 78, "Fonts: Michroma and Open Sans Condensed", "", (root / "crates/gui/assets/OFL.txt").read_text().strip(), ""]
pathlib.Path(sys.argv[1]).write_text("\n".join(out))
print(f"{len(crates)} crates, {len(texts)} licence texts; no text shipped by: {', '.join(missing) or 'none'}", file=sys.stderr)
