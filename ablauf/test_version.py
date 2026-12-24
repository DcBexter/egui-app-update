"""python ablauf/test_version.py, prüft auch in einem Wegwerf-Repo"""
import os, pathlib, subprocess, tempfile

from version import by_hand, complaint, following, last_tag, main, new_texts, placeholder, tidy, upcoming, with_version

for last, titles, want in [
    ("v0.4.4", ["docs: feat: nur erwähnt", "chore(deps): kleine Updates", "Version 0.5.0: ohne Art"], None),
    ("v0.4.5", ["ci: x", "fix(deps): y"], "0.4.6"),
    ("v0.4.9", ["perf: x"], "0.4.10"),
    ("v0.9.0", ["fix: x", "feat(ftp): y", "docs: z"], "0.10.0"),
    ("v0.10.0", ["refactor!: x"], "0.11.0"),
    ("v1.2.3", ["feat: x", "fix(conf)!: y"], "2.0.0"),
]:
    assert following(last, titles) == want, (last, titles)
# vor 1.0 passen sich Programme an die mittlere Zahl einer Bibliothek erst an
assert following("v0.4.3", ["feat: x"], library=True) == "0.4.4"
assert following("v0.4.3", ["feat!: x"], library=True) == "0.5.0"
assert following("v1.4.3", ["feat: x"], library=True) == "1.5.0"

toml = '[package]\nname = "a"\nversion = "0.0.0"\n\n[dependencies]\nb = { version = "0.0.0" }\n'
lock = '[[package]]\nname = "a"\nversion = "0.0.0"\ndependencies = []\n\n[[package]]\nname = "b"\nversion = "0.0.0"\nsource = "registry+x"\n'
assert placeholder(toml) and not placeholder('version = "0.0.1"')
assert with_version(toml, "1.2.3") == toml.replace('"0.0.0"', '"1.2.3"', 1)
assert with_version(lock, "1.2.3") == lock.replace('"0.0.0"', '"1.2.3"', 1)

good = "## Neu\n\n- a\n\n## New\n\n- b\n"
assert complaint("fix: x", {"n.md": good}) is None and complaint("chore: x", {}) is None
assert complaint("feat: x", {"n.md": "## Für Entwickler\n\n- c\n"}) is None
assert "Titel" in complaint("Neues Feld", {"n.md": good}) and "Titel" in complaint("feat:x", {})
assert "nächste Version" in complaint("fix: x", {}) and "nächste Version" in complaint("refactor!: x", {})
assert complaint("fix: x", {}, bot=True) is None
for bad in ["", "## Neu\n\n- a\n", "## Neu\n\nohne Punkt\n\n## New\n\n- b\n"]:
    assert "n.md" in complaint("fix: x", {"n.md": bad})


def git(*args):
    subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false", *args],
                   check=True, capture_output=True)


def commit(title, **files):
    for name, text in files.items():
        path = pathlib.Path("neuerungen", f"{name}.md")
        path.parent.mkdir(exist_ok=True)
        path.write_text(text, "utf-8", newline="\n")
    git("add", "-A")
    git("commit", "-q", "--allow-empty", "-m", title)


back = os.getcwd()
with tempfile.TemporaryDirectory() as folder:
    os.chdir(folder)
    git("init", "-q")
    commit("feat: Anfang", erste=good)
    assert (last_tag(), upcoming(), list(new_texts(None))) == (None, "0.1.0", ["neuerungen/erste.md"])
    main("aktuell")
    git("tag", "v0.9.0")
    commit("docs: x")
    assert (upcoming(), new_texts("v0.9.0")) == (None, {})
    commit("fix: Umlaute", größe="## Neu\n\n- c\n\n## New\n\n- d\n")
    git("tag", "v0.10.0")
    git("tag", "v0.11.0-beta")
    # nach dem Release kam schon Neues, und jemand hat an einem alten Text weitergeschrieben
    commit("feat: später", neu=good, größe=good)
    assert (last_tag(), upcoming(), sorted(new_texts("v0.10.0"))) == ("v0.10.0", "0.11.0", ["neuerungen/größe.md", "neuerungen/neu.md"])
    main("aktuell")
    # ein alter Lauf, wiederholt nach der neueren Version
    git("checkout", "-q", "v0.9.0")
    try:
        main("aktuell")
        raise AssertionError("v0.9.0 gilt als aktuell")
    except SystemExit as problem:
        assert "v0.10.0" in problem.code
    git("checkout", "-q", "-")
    pathlib.Path("NEUERUNGEN.md").write_text("## Neu in 0.9.0\n\n- alt\n", "utf-8", newline="\n")
    for _ in range(2):  # ein wiederholter Job schreibt nichts doppelt
        tidy("0.10.0", "## Neu in 0.10.0\n\n- c\n\n")
        assert pathlib.Path("NEUERUNGEN.md").read_text("utf-8") == "## Neu in 0.10.0\n\n- c\n\n## Neu in 0.9.0\n\n- alt\n"
        assert sorted(p.name for p in pathlib.Path("neuerungen").iterdir()) == ["größe.md", "neu.md"]
        commit("chore: aufgeräumt")
    pathlib.Path("Cargo.toml").write_text(toml, "utf-8")
    pathlib.Path("Cargo.lock").write_text(lock, "utf-8")
    commit("chore: umgestellt")
    git("tag", "umgestellt")
    assert (by_hand("HEAD"), by_hand("umgestellt")) == (None, None)
    main("pruefen", "chore: x", "umgestellt")
    log = pathlib.Path("NEUERUNGEN.md")
    log.write_text("von Hand", "utf-8")
    commit("chore: x")
    assert "NEUERUNGEN.md" in by_hand("umgestellt")
    git("reset", "-q", "--hard", "umgestellt")
    main("eintragen", "0.11.0")
    assert "Cargo.toml" in by_hand("umgestellt")
    assert 'version = "0.11.0"' in pathlib.Path("Cargo.lock").read_text("utf-8")
    # ein Programm stellt um und macht dabei seine vorhandene Datei zu NEUERUNGEN.md
    git("rm", "-q", "NEUERUNGEN.md")
    pathlib.Path("Cargo.toml").write_text(with_version(toml, "0.2.4"), "utf-8")
    commit("chore: noch von Hand")
    git("tag", "v0.2.4")
    pathlib.Path("Cargo.toml").write_text(toml, "utf-8")
    log.write_text("## Neu in 0.2.4\n\n- alt\n", "utf-8")
    commit("chore: stellt um")
    assert by_hand("v0.2.4") is None
    os.chdir(back)
print("ok")
