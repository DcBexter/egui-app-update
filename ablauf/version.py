"""Versionsnummer und Neuerungen aus dem, was seit dem letzten Tag nach main kam. Aufruf im Ordner des Programms:
  version.py naechste [--bibliothek]     die nächste Nummer, keine Ausgabe: es gibt nichts zu veröffentlichen
  version.py aktuell                     bricht ab, wenn es schon eine neuere Version gibt, die dieser Stand nicht enthält
  version.py eintragen <Version>         setzt sie für das Bauen in Cargo.toml und Cargo.lock ein
  version.py pruefen <Titel> <Basis>     prüft in einem PR den Titel und den Text zu den Neuerungen
  version.py aufraeumen <Version> <Text> nimmt die veröffentlichten Texte in NEUERUNGEN.md auf und löscht ihre Dateien
Im Repo steht als Version nur 0.0.0. So nehmen sich zwei PRs keine Nummer weg."""
import pathlib, re, subprocess, sys

FOLDER = "neuerungen"
CHANGELOG = pathlib.Path("NEUERUNGEN.md")
KINDS = "feat|fix|perf|refactor|docs|test|build|ci|chore|style|revert"
RELEASED = ("feat", "fix", "perf")


def git(*args):
    return subprocess.run(["git", "-c", "core.quotepath=off", *args], check=True, capture_output=True, encoding="utf-8").stdout


def placeholder(toml):
    """Vergibt der Ablauf die Nummer?"""
    return re.search(r'^version = "0\.0\.0"$', toml, re.M) is not None


def highest_tag(*which):
    tags = git("tag", *which, "--sort=-v:refname", "--list", "v[0-9]*").split()
    return next((tag for tag in tags if re.fullmatch(r"v\d+\.\d+\.\d+", tag)), None)


def last_tag():
    return highest_tag("--merged", "HEAD")


def kind(title):
    """Art der Änderung und ob sie etwas bricht, None ohne Art"""
    found = re.match(rf"({KINDS})(?:\([^)]*\))?(!?): \S", title)
    return found and (found[1], found[2] == "!")


def following(last, titles, library=False):
    """„feat“ erhöht die mittlere Zahl, „fix“ und „perf“ die letzte, „!“ die erste, vor 1.0 die mittlere. Eine Bibliothek
    vor 1.0 erhöht für „feat“ nur die letzte: Die mittlere heißt für Cargo und Renovate, dass Programme sich anpassen."""
    kinds = [k for k in map(kind, titles) if k]
    major, minor, patch = (int(n) for n in last.removeprefix("v").split("."))
    breaks, feature = any(b for _, b in kinds), any(k == "feat" for k, _ in kinds)
    if breaks and major:
        return f"{major + 1}.0.0"
    if breaks or feature and not (library and not major):
        return f"{major}.{minor + 1}.0"
    if any(k in RELEASED for k, _ in kinds):
        return f"{major}.{minor}.{patch + 1}"
    return None


def upcoming(library=False):
    last = last_tag()
    return following(last, git("log", "--format=%s", f"{last}..HEAD").splitlines(), library) if last else "0.1.0"


def with_version(text, version):
    """Nur die eigenen Crates: Fremde haben in Cargo.lock darunter eine `source`"""
    return re.sub(r'^version = "0\.0\.0"$(?!\r?\nsource)', f'version = "{version}"', text, flags=re.M)


def section(body, heading):
    found = re.search(rf"^## {heading}\b.*\n((?:(?!## ).*(?:\n|$))*)", (body or "").replace("\r\n", "\n"), re.M)
    return found[1].strip() if found else ""


def new_texts(since):
    """Die Texte der PRs seit einem Stand, je Datei einer"""
    if since:
        names = git("diff", "--name-only", "--no-renames", "--diff-filter=AM", since, "HEAD", "--", f"{FOLDER}/*.md").splitlines()
    else:
        names = [path.as_posix() for path in sorted(pathlib.Path(FOLDER).glob("*.md"))]
    return {name: pathlib.Path(name).read_text("utf-8") for name in names}


def complaint(title, texts, bot=False):
    """Was an einem PR fehlt, None: nichts"""
    found = kind(title)
    if not found:
        return f"Der Titel braucht vorn die Art der Änderung, zum Beispiel „fix: Kopieren auf volle Datenträger“. Erlaubt: {KINDS.replace('|', ', ')}"
    for name, text in texts.items():
        people = [re.search(r"^[-*] ", section(text, heading), re.M) is not None for heading in ("Neu", "New")]
        if people[0] != people[1] or not (people[0] or section(text, "Für Entwickler")):
            return f"{name} braucht „## Neu“ und „## New“ mit Punkten („- …“) oder, wenn beim Benutzen nichts zu merken ist, „## Für Entwickler“"
    if (found[0] in RELEASED or found[1]) and not texts and not bot:
        return f"Das kommt in die nächste Version. Was ist neu? Bitte als {FOLDER}/<Name des Branches>.md dazulegen"
    return None


def by_hand(base):
    """Was in einem PR der Ablauf macht, None: nichts davon ist angefasst"""
    if not placeholder(git("show", f"{base}:Cargo.toml")):
        return None  # der PR, der umstellt
    if not placeholder(pathlib.Path("Cargo.toml").read_text("utf-8")):
        return "Die Version in Cargo.toml bleibt 0.0.0, die Nummer vergibt der Ablauf beim Release"
    if git("diff", "--name-only", base, "HEAD", "--", CHANGELOG.as_posix()):
        return f"{CHANGELOG} schreibt der Ablauf nach dem Release. Neues bitte als {FOLDER}/<Name des Branches>.md"
    return None


def tidy(version, text):
    """Nur was im Tag unverändert steht: Ein PR kann inzwischen Neues gebracht haben"""
    # ponytail: Scheitert das Aufräumen einmal ganz, stehen diese Texte nur im GitHub-Release. Dann den Job wiederholen.
    old = CHANGELOG.read_text("utf-8") if CHANGELOG.exists() else ""
    if f"## Neu in {version}" not in old.splitlines():
        CHANGELOG.write_text(f"{text.strip()}\n\n{old}".strip() + "\n", "utf-8", newline="\n")
    stand = lambda ref: set(git("ls-tree", "-r", ref, "--", FOLDER).splitlines())
    for line in stand(f"v{version}") & stand("HEAD"):
        pathlib.Path(line.split("\t", 1)[1]).unlink()


def enter(version):
    for path in map(pathlib.Path, ("Cargo.toml", "Cargo.lock")):
        text = path.read_text("utf-8")
        new = with_version(text, version)
        if new == text:
            sys.exit(f"::error::In {path} steht nicht 0.0.0")
        path.write_text(new, "utf-8", newline="\n")


def main(what, *args):
    if what == "naechste":
        print(upcoming("--bibliothek" in args) or "")
    elif what == "aktuell":
        # ein alter Lauf, der nach einer neueren Version wiederholt wird, bekäme sonst eine kleinere Nummer als sie
        if (newest := highest_tag()) != last_tag():
            sys.exit(f"::error::{newest} ist schon veröffentlicht und neuer als dieser Stand. Bitte den Ablauf neu starten, statt den alten Lauf zu wiederholen")
    elif what == "eintragen":
        enter(args[0])
    elif what == "pruefen":
        title, base = args[:2]
        bot = "--bot" in args
        if problem := complaint(title, new_texts(base), bot) or (None if bot else by_hand(base)):
            sys.exit(f"::error::{problem}")
    elif what == "aufraeumen":
        tidy(args[0], pathlib.Path(args[1]).read_text("utf-8"))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    main(*(sys.argv[1:] or ["?"]))
