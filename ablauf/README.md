# Ablauf und Installer für alle Programme

Prüfen, Paketieren und Veröffentlichen stehen hier einmal. Jedes Programm übergibt nur, was ihm eigen ist, zum Abschauen: [Pixel Panel](https://github.com/DcBexter/pixel-panel/tree/main/.github/workflows).

| Teil | Aufgabe |
| --- | --- |
| [`ablauf/pruefen`](pruefen/action.yml) | Format, Clippy und Tests. Eine Action, damit die Pflichtprüfungen auf `main` ihre Namen behalten. |
| [`rust-vorbereiten.yml`](../.github/workflows/rust-vorbereiten.yml) | Bestimmt die nächste Version und stellt die Neuerungen bereit |
| [`rust-pakete.yml`](../.github/workflows/rust-pakete.yml) | Baut Setup, `.deb`, `.rpm` und `.tar.gz`. Installiert, startet und entfernt jedes, das Setup auch über die letzte Version. |
| [`rust-release.yml`](../.github/workflows/rust-release.yml) | Veröffentlicht als GitHub-Release, wenn es eine neue Version gibt |
| [`installer/basis.iss`](../installer/basis.iss) | Der gemeinsame Teil des Setups. `packaging/windows.iss` im Programm bindet ihn ein. |
| [`rust-aufraeumen.yml`](../.github/workflows/rust-aufraeumen.yml) | Nimmt nach dem Release die Texte aus `neuerungen` in `NEUERUNGEN.md` auf |
| [`ablauf/sonar.ps1`](sonar.ps1) | Prüft den Code mit SonarQube auf dem eigenen Rechner, siehe [unten](#sonarqube) |
| [`rust.json`](../rust.json) | Vorgabe für Renovate: `"extends": ["github>DcBexter/rust-bausteine:rust"]` |

Die Skripte holen die Workflows aus demselben Commit, in dem sie selbst stehen. Programme nennen den vollen Commit und dahinter die Version: `uses: DcBexter/rust-bausteine/ablauf/pruefen@<Commit> # v0.2.0`. So findet Renovate die nächste.

## Terminal-Paket

Gibt ein Programm `terminal: platzwart-cli` an, entstehen zusätzlich Pakete `platzwart-cli`: `.deb`, `.rpm` und `.tar.gz` mit `-cli-` im Namen. Sie enthalten nur das Terminalprogramm, den kurzen Befehl als Link und die Lizenzen, ohne Fenster-Bibliotheken. Das große Paket enthält das Terminalprogramm auch. Beide schließen einander aus: Das große ersetzt das kleine. Die Probe installiert das kleine in einem eigenen, frischen Container (nicht nach dem großen Paket), prüft mit `ldd` auf Fenster-Bibliotheken, startet es mit `--version` und entfernt es. Der Updater lädt das kleine, wenn das laufende Programm dazu gehört.

Linux-Pakete werden in einem AlmaLinux-9-Abbild gebaut (glibc 2.34), so laufen sie ab RHEL 9. Probiert werden Ubuntu, Debian, Fedora, openSUSE, AlmaLinux 9 und 10. Das Abbild ist auf einen Digest gepinnt (`ablauf/bauen/Dockerfile`), Renovate hebt ihn an. AlmaLinux 10 hat kein Xvfb. Dort installiert und entfernt die Probe das große Paket nur, ein Programm startet nur mit `terminal`, und dann nur im Terminal, ohne Fenster. Ohne `terminal` startet auf AlmaLinux 10 also nichts.

## Nummer und Neuerungen

Kein PR trägt eine Nummer ein, so nehmen sich zwei keine weg. Änderungen sammeln sich auf `main`, bis jemand das Release startet: `gh workflow run release.yml -f veroeffentlichen=true`. Dann zählt der Ablauf vom letzten Tag weiter: `feat:` erhöht die mittlere Zahl, `fix:` und `perf:` die letzte, `!` vor dem Doppelpunkt die erste (vor 1.0 die mittlere). Es gilt die größte Änderung, andere Titel zählen nicht.

Zu jedem PR, der für die nächste Version zählt, gehört eine Datei `neuerungen/<Name des Branches>.md`:

```markdown
## Neu

- **Suche:** findet auch Ordner.

## New

- **Search:** finds folders too.
```

Statt dessen oder zusätzlich geht `## Für Entwickler`. Neuerungen der eigenen Bibliotheken kommen von selbst dazu.

Die Pflichtprüfung (`ablauf/pruefen`) lehnt einen PR ab, wenn die Art im Titel oder die Datei fehlt und wenn jemand die Nummer oder `NEUERUNGEN.md` von Hand ändert.

**Ein Programm umstellen:**

1. In `Cargo.toml` steht `version = "0.0.0"`, danach `cargo metadata`, das passt `Cargo.lock` an. Tests, die auf den Knopf fürs Update klicken, brauchen `version: if cfg!(test) { "1.0.0" } else { env!("CARGO_PKG_VERSION") }`, denn zu `0.0.0` ist nichts neuer.
2. `packaging/neuerungen.md` wird zu `NEUERUNGEN.md` im Hauptordner. Gab es sie nicht, legt das erste Release `NEUERUNGEN.md` selbst an. `AGENTS.md` und `CLAUDE.md` aus der [Vorlage](https://github.com/DcBexter/vorlage) übernehmen.
3. `release.yml` läuft nur noch von Hand und bekommt diese Ergänzungen:

   ```yaml
   on:
     workflow_dispatch:
       inputs:
         veroeffentlichen:
           description: Neue Version veröffentlichen
           type: boolean
           default: false

   version:
     with:
       veroeffentlichen: ${{ inputs.veroeffentlichen }}

   pakete:
     with:
       version: ${{ needs.version.outputs.version }}

   aufraeumen:
     needs: [version, release]
     permissions:
       contents: write
       pull-requests: write
     uses: DcBexter/rust-bausteine/.github/workflows/rust-aufraeumen.yml@<Commit> # vX.Y.Z
     with:
       tag: ${{ needs.version.outputs.tag }}
   ```

4. Einstellungen des Repos auf GitHub: Beim Squash gilt der Titel des PRs. Ist `main` geschützt, darf Actions PRs anlegen. Nach dem Release gibt ein Mensch die Prüfungen dieses PRs frei und mergt ihn, der Link steht am Lauf. Verlangt `main` auch Prüfungen, die nur ein PR auslöst (etwa „CodeQL“), bekommt `aufraeumen` dazu `pruefungen: ''`. Dann entsteht nur der Branch `neuerungen-<Tag>`, und ein Mensch legt den PR mit dem Befehl an, der am Lauf steht.

## Was nur ein Programm hat

Dafür ruft `rust-pakete.yml` diese Dateien auf, wenn es sie gibt:

| Datei | Wann | Wofür zum Beispiel |
| --- | --- | --- |
| `packaging/pakete.sh Windows` oder `Linux` | nach dem Bauen | weitere Dateien für das Release nach `dist` legen |
| `packaging/pruefen.ps1 installiert <Ordner>` und `entfernt <Ordner>` | nach dem Installieren und nach dem Entfernen des Setups | Plugins, Dateitypen, PATH |
| `packaging/pruefen.sh installiert` und `entfernt` | dasselbe unter Linux, als root im Container | zweites Programm im Paket |

Eigene Schriften und Symbole: Ihre Lizenz liegt als `packaging/<Name>-LICENSE.txt` im Programm und kommt von selbst in `LIZENZEN.txt`.

## SonarQube

Läuft nur auf dem eigenen Rechner und braucht Docker und Node. Im Programm steht als `tools/sonar.ps1` nur der Aufruf. Er nimmt das Skript aus der Version von `rust-bausteine`, die in der `Cargo.toml` steht:

```powershell
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
$crate = (cargo metadata --format-version 1 --locked | ConvertFrom-Json -AsHashtable).packages | Where-Object name -eq 'rust-bausteine'
& "$(Split-Path $crate.manifest_path)/../../ablauf/sonar.ps1"
```

Befunde erscheinen im Terminal und in `target/sonar.json`. Ausnahmen für ein Programm kommen in dessen `sonar-project.properties`, dann auch mit `sonar.sources`.

## Neuerungen schreiben

Sie erscheinen im Update-Fenster und werden von Menschen gelesen, die das Programm nur benutzen. Also sagen, was sie davon haben, ohne Namen von Bibliotheken, Dateien oder Funktionen:

- Gut: **Updates:** Bricht das Laden ab, geht es beim nächsten Versuch weiter.
- Nicht: `Updater::install` gibt jetzt `Result` zurück.

Technisches gehört im Release von `rust-bausteine` unter eine andere Überschrift, etwa `## Für Entwickler`. Von selbst kommen nur Punkte unter „Neu“ und „New“ in die Programme, und `neuerungen.py` lässt weg, was trotzdem technisch klingt. Bleibt nichts übrig, steht dort „Kleine Verbesserungen im Hintergrund“.

## Eine neue Version kommt in die Programme

1. Hier das Release starten.
2. Renovate öffnet einen Tag später in jedem Programm einen PR. Sein Titel beginnt mit `fix:`, er zählt also für die nächste Version des Programms.
3. Sind die Pflichtprüfungen grün, merged Renovate. Die Neuerungen von hier stehen dann im nächsten Release des Programms.

Fällt ein Fehler auf: innerhalb des Tages eine berichtigte Version veröffentlichen. `0.3.0` nach `0.2.x` heißt, dass sich etwas ändert, worauf Programme sich einstellen müssen. Dieser PR bleibt für einen Menschen offen.
