"""Schreibt die Neuerungen einer Version, wie das Update-Fenster sie liest: „## Neu in X“ und „## New in X“.
Vergibt der Ablauf die Nummer, kommen sie aus den Dateien in neuerungen, die seit dem letzten Tag dazukamen, und aus den
Releases der eigenen Bibliotheken.
Nummer von Hand: Stehen sie in packaging/neuerungen.md, gelten sie. Sonst muss sich seit dem letzten Release eine eigene Bibliothek
geändert haben, dann kommt der Text aus deren Releases, ohne Technisches: Ihn lesen Menschen, die das Programm nur
benutzen. Ist beides nicht so, bricht es ab.
Aufruf im Ordner des Programms: python neuerungen.py <Version> <Ziel>, braucht gh und GITHUB_REPOSITORY."""
import json, os, pathlib, re, subprocess, sys

import version as number_of
from version import section

HEADINGS = {"de": "Neu in", "en": "New in"}
FALLBACK = {"de": "- Kleine Verbesserungen im Hintergrund", "en": "- Small improvements behind the scenes"}
# ponytail: Wortliste statt Verstehen. Rutscht etwas durch, das Wort ergänzen oder den Punkt im Release der Bibliothek
# unter eine andere Überschrift stellen, etwa „## Für Entwickler“.
TECHNICAL = re.compile(
    r"`|::|https?://|#\d|\b(crates?|cargo|rust|egui|eframe|clippy|renovate|github|workflows?|ci|api|commits?|pull requests?|"
    r"refactor\w*|dependenc\w+|abhängigkeit\w*|schnittstellen?|interfaces?|bibliothek\w*|librar(?:y|ies)|bausteine?|"
    r"funktionsaufruf\w*|struct|enum|trait|panic\w*|tests?|inno setup|appid)\b", re.I)


def number(version):
    return tuple(int(n) for n in version.removeprefix("v").split("."))


def libraries(lock, owner):
    """Eigene Bibliotheken in Cargo.lock mit ihrem Tag"""
    found = re.findall(r'^source = "git\+https://github\.com/([\w.-]+)/([\w.-]+?)(?:\.git)?\?tag=(v\d+\.\d+\.\d+)#', lock, re.M)
    return {repo: tag for who, repo, tag in found if who.lower() == owner.lower()}


def points_of(text):
    """Die Punkte einer Liste, jeder mit seinen eingerückten Folgezeilen"""
    return re.findall(r"^[-*] .*(?:\n[ \t]+\S.*)*", text, re.M)


def for_people(text):
    """Nur die Punkte ohne Technisches"""
    points = points_of(text)
    for point in points:
        if TECHNICAL.search(point):
            print(f"::notice::Zu technisch, nicht übernommen: {point.splitlines()[0]}")
    return [point for point in points if not TECHNICAL.search(point)]


def compose(version, texts, before, now, releases):
    """Die Texte der PRs, danach das, was die eigenen Bibliotheken bringen. Die Überschriften liest das Update-Fenster."""
    changed = {repo: tag for repo, tag in now.items() if repo in before and number(before[repo]) < number(tag)}
    text = ""
    for language, heading in HEADINGS.items():
        news = [point for body in texts for point in points_of(section(body, heading.split()[0]))]
        for repo, tag in changed.items():
            new = [r for r in releases(repo) if re.fullmatch(r"v\d+\.\d+\.\d+", r["tag_name"])
                   and number(before[repo]) < number(r["tag_name"]) <= number(tag)]
            news += [point for r in new for point in for_people(section(r["body"], heading))]
        news = news or [FALLBACK[language]]
        # derselbe Punkt nur einmal, etwa wenn ihn ein PR schon aus der Bibliothek übernommen hat
        text += f"## {heading} {version}\n\n" + "\n".join(dict.fromkeys(news)) + "\n\n"
    if technical := [found for body in texts if (found := section(body, "Für Entwickler"))]:
        text += "## Für Entwickler\n\n" + "\n".join(technical) + "\n\n"
    return text


def from_libraries(version, before, now, releases):
    """Nur was die eigenen Bibliotheken bringen, None: Es hat sich keine geändert"""
    if not any(repo in before and number(before[repo]) < number(tag) for repo, tag in now.items()):
        return None
    return compose(version, [], before, now, releases)


def gh(*args):
    return subprocess.check_output(["gh", "api", *args], encoding="utf-8")


def releases_of(owner):
    """`compose` fragt damit nach den Releases einer Bibliothek, das neueste zuerst"""
    return lambda name: json.loads(gh(f"repos/{owner}/{name}/releases?per_page=100"))


def collected(version):
    owner, tag = os.environ["GITHUB_REPOSITORY"].split("/")[0], number_of.last_tag()
    before = libraries(number_of.git("show", f"{tag}:Cargo.lock"), owner) if tag else {}
    now = libraries(pathlib.Path("Cargo.lock").read_text("utf-8"), owner)
    return compose(version, list(number_of.new_texts(tag).values()), before, now, releases_of(owner))


def by_hand(version):
    text = pathlib.Path("packaging/neuerungen.md").read_text("utf-8")
    if f"## {HEADINGS['de']} {version}" not in text.splitlines():
        repo = os.environ["GITHUB_REPOSITORY"]
        owner = repo.split("/")[0]
        last = json.loads(gh(f"repos/{repo}/releases/latest"))["tag_name"]
        before = gh("-H", "Accept: application/vnd.github.raw", f"repos/{repo}/contents/Cargo.lock?ref={last}")
        text = from_libraries(version, libraries(before, owner), libraries(pathlib.Path("Cargo.lock").read_text("utf-8"), owner),
                              releases_of(owner))
        if not text:
            sys.exit(f"::error::Neuerungen für {version} fehlen in packaging/neuerungen.md, und seit {last} hat sich keine eigene Bibliothek geändert")
    return text


def main(version, target):
    numbered = number_of.placeholder(pathlib.Path("Cargo.toml").read_text("utf-8"))
    pathlib.Path(target).write_text(collected(version) if numbered else by_hand(version), "utf-8", newline="\n")


if __name__ == "__main__":
    main(*sys.argv[1:])
