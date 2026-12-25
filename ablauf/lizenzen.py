"""Schreibt die Lizenztexte aller Bibliotheken und Schriften, die im Programm und seinen Plugins stecken.
Gilt für Windows und Linux zusammen. Aufruf im Ordner des Programms: python lizenzen.py <Ziel> <Name>"""
import json, pathlib, subprocess, sys

if len(sys.argv) != 3:
    sys.exit(__doc__)

crates, seen = {}, set()
for system in ("x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"):
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version=1", "--locked", "--filter-platform", system], encoding="utf-8"))
    crates |= {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    # nur was ins Programm gelangt: keine Bibliotheken, die bloß beim Bauen oder Testen gebraucht werden
    own = set(meta["workspace_members"])
    todo, found = list(own), set()
    while todo:
        i = todo.pop()
        if i not in found:
            found.add(i)
            todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    seen |= found - own

texts, bare = {}, []
# eingebettete Schriften und Symbole, deren Lizenz im Repo des Programms liegt
for f in sorted([*pathlib.Path("packaging").glob("*-LICENSE.txt"), *pathlib.Path("assets").glob("*-LICENSE.txt")]):
    texts.setdefault(f.read_text("utf-8").replace("\r\n", "\n").strip(), []).append(f.name.removesuffix("-LICENSE.txt"))
for p in sorted((crates[i] for i in seen), key=lambda p: (p["name"], p["version"])):
    base = pathlib.Path(p["manifest_path"]).parent
    name = f'{p["name"]} {p["version"]} ({p["license"] or "siehe Text"})'
    files = [f for f in sorted(base.rglob("*")) if f.is_file() and f.suffix.lower() in ("", ".txt", ".md", ".mit", ".apache")
             and (f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT", "UNLICENSE"))
                  or f.parent.name == "fonts")]
    for f in files:
        text = f.read_text("utf-8", "replace").replace("\r\n", "\n").strip()
        texts.setdefault(text, []).append(name if f.parent == base else f"{name}: {f.relative_to(base).as_posix()}")
    if not files:
        bare.append(f'{name}\n    {", ".join(p["authors"]) or "ohne Angabe"}\n    {p["repository"] or ""}')

line = "=" * 80
name = sys.argv[2]
out = [f"{name} enthält die folgenden Bibliotheken und Schriften.\n{name} contains the following libraries and fonts."]
if bare:
    out.append("Ohne eigene Lizenzdatei im Paket / packages without a licence file of their own:\n\n" + "\n".join(bare))
out += ["\n".join(names) + "\n\n" + text for text, names in texts.items()]
pathlib.Path(sys.argv[1]).write_text(f"\n\n{line}\n\n".join(out) + "\n", "utf-8", newline="\n")
print(f"{len(seen)} Bibliotheken, {len(texts)} Texte, {len(bare)} ohne Lizenzdatei")
