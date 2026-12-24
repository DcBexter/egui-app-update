"""Schreibt die Neuerungen einer Version, wie das Update-Fenster sie liest: „## Neu in X“ und „## New in X“.
Stehen sie in packaging/neuerungen.md, gelten sie. Sonst muss sich seit dem letzten Release eine eigene Bibliothek
geändert haben, dann kommt der Text aus deren Releases. Ist beides nicht so, bricht es ab.
Aufruf im Ordner des Programms: python neuerungen.py <Version> <Ziel>, braucht gh und GITHUB_REPOSITORY."""
import json, os, pathlib, re, subprocess, sys

HEADINGS = {"de": "Neu in", "en": "New in"}
FALLBACK = {"de": "- **Gemeinsame Teile:** {0} aktualisiert auf {1}", "en": "- **Shared parts:** {0} updated to {1}"}


def number(version):
    return tuple(int(n) for n in version.removeprefix("v").split("."))


def libraries(lock, owner):
    """Eigene Bibliotheken in Cargo.lock mit ihrem Tag"""
    found = re.findall(r'^source = "git\+https://github\.com/([\w.-]+)/([\w.-]+?)(?:\.git)?\?tag=(v\d+\.\d+\.\d+)#', lock, re.M)
    return {repo: tag for who, repo, tag in found if who.lower() == owner.lower()}


def section(body, heading):
    found = re.search(rf"^## {heading} .*\n((?:(?!## ).*(?:\n|$))*)", (body or "").replace("\r\n", "\n"), re.M)
    return found[1].strip() if found else ""


def from_libraries(version, before, now, releases):
    """`releases` liefert zu einer Bibliothek ihre Releases, das neueste zuerst"""
    changed = {repo: tag for repo, tag in now.items() if repo in before and number(before[repo]) < number(tag)}
    if not changed:
        return None
    text = ""
    for language, heading in HEADINGS.items():
        news = []
        for repo, tag in changed.items():
            new = [r for r in releases(repo) if re.fullmatch(r"v\d+\.\d+\.\d+", r["tag_name"])
                   and number(before[repo]) < number(r["tag_name"]) <= number(tag)]
            texts = [t for r in new if (t := section(r["body"], heading))]
            news += texts or [FALLBACK[language].format(repo, tag.removeprefix("v"))]
        text += f"## {heading} {version}\n\n" + "\n".join(news) + "\n\n"
    return text


def gh(*args):
    return subprocess.check_output(["gh", "api", *args], encoding="utf-8")


def main(version, target):
    text = pathlib.Path("packaging/neuerungen.md").read_text("utf-8")
    if f"## {HEADINGS['de']} {version}" not in text.splitlines():
        repo = os.environ["GITHUB_REPOSITORY"]
        owner = repo.split("/")[0]
        last = json.loads(gh(f"repos/{repo}/releases/latest"))["tag_name"]
        before = gh("-H", "Accept: application/vnd.github.raw", f"repos/{repo}/contents/Cargo.lock?ref={last}")
        text = from_libraries(version, libraries(before, owner), libraries(pathlib.Path("Cargo.lock").read_text("utf-8"), owner),
                              lambda name: json.loads(gh(f"repos/{owner}/{name}/releases?per_page=100")))
        if not text:
            sys.exit(f"::error::Neuerungen für {version} fehlen in packaging/neuerungen.md, und seit {last} hat sich keine eigene Bibliothek geändert")
    pathlib.Path(target).write_text(text, "utf-8", newline="\n")


if __name__ == "__main__":
    main(*sys.argv[1:])
