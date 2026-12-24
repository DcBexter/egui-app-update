"""python ablauf/test_neuerungen.py"""
from neuerungen import compose, for_people, from_libraries, libraries, number, section


def lock(**tags):
    return "".join(f'[[package]]\nname = "{n}"\nsource = "git+https://github.com/DcBexter/{n.replace("_", "-")}?tag={t}#abc"\n\n'
                   for n, t in tags.items()) + 'source = "git+https://github.com/fremd/x?tag=v1.0.0#abc"\n'


def news(version):
    return {"tag_name": f"v{version}", "body": f"## Neu in {version}\r\n\r\n- **A:** de{version}\r\n\r\n## New in {version}\r\n\r\n- en{version}\r\n\r\n## What's Changed\r\n* x"}


old, new = libraries(lock(andere="v0.1.0", rust_bausteine="v0.1.9"), "dcbexter"), libraries(lock(andere="v0.1.0", rust_bausteine="v0.1.11"), "DcBexter")
assert old == {"andere": "v0.1.0", "rust-bausteine": "v0.1.9"}
assert number("v0.1.9") < number("0.1.11")
assert section(None, "Neu in") == section("Text", "Neu in") == ""
# alle übersprungenen Versionen, weder die alte noch eine jüngere
releases = [news("0.1.12"), news("0.1.11"), {"tag_name": "v0.1.11-beta", "body": ""}, news("0.1.10"), news("0.1.9")]
assert from_libraries("2.0.1", old, new, lambda name: releases) == (
    "## Neu in 2.0.1\n\n- **A:** de0.1.11\n- **A:** de0.1.10\n\n## New in 2.0.1\n\n- en0.1.11\n- en0.1.10\n\n")
# nichts für Menschen dabei: ein schlichter Satz statt Namen von Bibliotheken
plain = "## Neu in 2.0.1\n\n- Kleine Verbesserungen im Hintergrund\n\n## New in 2.0.1\n\n- Small improvements behind the scenes\n\n"
assert from_libraries("2.0.1", old, new, lambda name: []) == plain
technical = {"tag_name": "v0.1.11", "body": "## Neu in 0.1.11\n- Neues Feld `special` in `Program`\n- CI schneller\n## New in 0.1.11\n- Crate split\n"}
assert from_libraries("2.0.1", old, new, lambda name: [technical]) == plain
assert for_people("Text\n- **Updates:** laden\n  in Ruhe\n- egui 0.39\n- Spezielle Ordner") == ["- **Updates:** laden\n  in Ruhe", "- Spezielle Ordner"]
assert from_libraries("2.0.1", old, old, lambda name: releases) is None
assert from_libraries("2.0.1", new, old, lambda name: releases) is None
# Texte der PRs zuerst, dann die Bibliothek, Doppeltes einmal, Technisches für sich
own = ["## Neu\n\n- **B:** eigen\n- **A:** de0.1.11\n\n## New\n\n- own\n", "## Für Entwickler\n\n- `x` ist weg\n"]
assert compose("2.1.0", own[:1], {}, {}, None) == "## Neu in 2.1.0\n\n- **B:** eigen\n- **A:** de0.1.11\n\n## New in 2.1.0\n\n- own\n\n"
assert compose("2.1.0", own, old, new, lambda name: releases[1:2]).split("\n\n") == [
    "## Neu in 2.1.0", "- **B:** eigen\n- **A:** de0.1.11", "## New in 2.1.0", "- own\n- en0.1.11", "## Für Entwickler", "- `x` ist weg", ""]
assert compose("2.0.1", own[1:], {}, {}, None).startswith(plain)
print("ok")
