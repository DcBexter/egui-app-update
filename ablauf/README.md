# Ablauf und Installer für alle Programme

Prüfen, Paketieren und Veröffentlichen stehen hier einmal. Jedes Programm übergibt nur, was ihm eigen ist, zum Abschauen: [Pixel Panel](https://github.com/DcBexter/pixel-panel/tree/main/.github/workflows).

| Teil | Aufgabe |
| --- | --- |
| [`ablauf/pruefen`](pruefen/action.yml) | Format, Clippy und Tests. Eine Action, damit die Pflichtprüfungen auf `main` ihre Namen behalten. |
| [`rust-vorbereiten.yml`](../.github/workflows/rust-vorbereiten.yml) | Bestimmt die nächste Version und stellt die Neuerungen bereit |
| [`rust-pakete.yml`](../.github/workflows/rust-pakete.yml) | Baut Setup, `.deb`, `.rpm` und `.tar.gz`. Installiert, startet und entfernt jedes, das Setup auch über die letzte Version. |
| [`rust-release.yml`](../.github/workflows/rust-release.yml) | Veröffentlicht als GitHub-Release, wenn es eine neue Version gibt |
| [`installer/basis.iss`](../installer/basis.iss) | Der gemeinsame Teil des Setups, auch für Updates aus dem Programm heraus. `packaging/windows.iss` im Programm bindet ihn ein. [`test_setup.ps1`](test_setup.ps1) spielt Updates durch. |
| [`rust-aufraeumen.yml`](../.github/workflows/rust-aufraeumen.yml) | Nimmt nach dem Release die Texte aus `neuerungen` in `NEUERUNGEN.md` auf |
| [`ablauf/sonar.ps1`](sonar.ps1) | Prüft den Code mit SonarQube auf dem eigenen Rechner, siehe [unten](#sonarqube) |
| [`rust.json`](../rust.json) | Vorgabe für Renovate: `"extends": ["github>DcBexter/rust-bausteine:rust"]` |

Die Skripte holen die Workflows aus demselben Commit, in dem sie selbst stehen. Programme nennen den vollen Commit und dahinter die Version: `uses: DcBexter/rust-bausteine/ablauf/pruefen@<Commit> # v0.2.0`. So findet Renovate die nächste.

## Linux

**Übersetzt** wird in AlmaLinux 9 ([`bauen/Dockerfile`](bauen/Dockerfile)). Dessen glibc 2.34 ist die Mindestversion, die Pakete laufen also ab RHEL 9, Debian 12 und Ubuntu 22.04. Braucht ein Programm beim Bauen mehr als C, C++, CMake und Make, kommt es in dieses Abbild.

**Probiert** werden die Pakete auf Ubuntu 22.04, Debian 12, AlmaLinux 9 und 10 und den neuesten Fedora und openSUSE, überall mit Fenster.

**Eigenes Paket fürs Terminal:** Mit `terminal: platzwart-cli` entstehen die drei Linux-Dateien ein zweites Mal, mit `-cli-` im Namen. Darin sind nur das Programm fürs Terminal, der kurze Befehl `platzwart` als Link darauf und die Lizenzen. Fenster-Bibliotheken braucht dieses Paket nicht, es passt also auf Server. Der Name ist immer `<programm>-cli`, daran erkennt die Update-Funktion, welches der beiden Pakete sie laden muss. Das Programm muss `--help` kennen und dabei mit 0 enden, denn so prüft die Probe, ob es startet.

Das große Paket enthält das Programm fürs Terminal auch, deshalb geht nur eines von beiden:

| Installiert ist | Dazu kommt | Was geschieht |
| --- | --- | --- |
| das kleine | das große | Es tritt an die Stelle des kleinen. Nur `rpm -i` lehnt ab, dort hilft `rpm -U`. |
| das große | das kleine | `apt` fragt und entfernt dann das große. `dpkg`, `rpm`, `dnf` und `zypper` lehnen ab, bis das große weg ist. |

Beide Richtungen spielt die Probe durch. Die CI von hier baut dafür bei jeder Änderung ein kleines Programm ([`test_linux.sh`](test_linux.sh)), so prüft sie auch neue Fassungen des Abbilds, die Renovate bringt.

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
     secrets:
       app-key: ${{ secrets.ABLAUF_APP_KEY }}
   ```

4. Einstellungen des Repos auf GitHub: Beim Squash gilt der Titel des PRs. Ist `main` geschützt, übernimmt die GitHub-App „Rusty-Release-Ablauf“ den PR mit den Neuerungen: Sie legt ihn an und mergt ihn, sobald die Pflichtprüfungen grün sind. Dafür wird sie im Repo installiert, und ihr Schlüssel liegt dort als Secret `ABLAUF_APP_KEY`.

   Ohne das Secret darf Actions PRs anlegen. Nach dem Release gibt dann ein Mensch die Prüfungen dieses PRs frei und mergt ihn, der Link steht am Lauf. Verlangt `main` auch Prüfungen, die nur ein PR auslöst (etwa „CodeQL“), bekommt `aufraeumen` dazu `pruefungen: ''`. Dann entsteht nur der Branch `neuerungen-<Tag>`, und ein Mensch legt den PR mit dem Befehl an, der am Lauf steht.

## Herkunft der Dateien nachweisen

Mit zwei weiteren Rechten bekommt jede Datei des Release einen signierten Nachweis, aus welchem Lauf und Commit sie stammt. In der `release.yml` des Programms:

```yaml
release:
  permissions:
    contents: write
    id-token: write
    attestations: write
```

Ohne sie läuft das Release wie bisher, nur ohne Nachweis, und der Lauf weist darauf hin. Prüfen kann ihn jeder: `gh attestation verify <Datei> --repo DcBexter/<Programm> --signer-repo DcBexter/rust-bausteine`.

## Was nur ein Programm hat

Dafür ruft `rust-pakete.yml` diese Dateien auf, wenn es sie gibt:

| Datei | Wann | Wofür zum Beispiel |
| --- | --- | --- |
| `packaging/pakete.sh Windows` oder `Linux` | nach dem Bauen | weitere Dateien für das Release nach `dist` legen |
| `packaging/pruefen.ps1 installiert <Ordner>` und `entfernt <Ordner>` | nach dem Installieren und nach dem Entfernen des Setups | Plugins, Dateitypen, PATH |
| `packaging/pruefen.sh installiert` und `entfernt` | dasselbe unter Linux, als root im Container. Mit `terminal` für beide Pakete (`$TEIL` ist `gross`, `klein` oder `wechsel`) und als `gewechselt`, nachdem das große das kleine abgelöst hat | zweites Programm im Paket |
| `packaging/entfernen.sh entfernen` | im Linux-Paket, als root, bevor das Programm verschwindet. Nicht beim Aktualisieren und nicht, wenn das große Paket das kleine ablöst (`dpkg -i`, `rpm -U`, `dnf`, `zypper`). `apt` entfernt beim Wechsel das andere zuerst, dann läuft es | Zeitpläne herausnehmen |
| `packaging/entfernen.sh vollstaendig` | nur Debian und Ubuntu, bei `apt purge`, danach | Daten in `/var/lib`. Unter RPM gibt es das nicht, dort bleiben sie |

Eigene Schriften und Symbole: Ihre Lizenz liegt als `<Name>-LICENSE.txt` in `packaging` oder `assets` des Programms und kommt von selbst in `LIZENZEN.txt`.

## SonarQube

Läuft nur auf dem eigenen Rechner und braucht Docker mit 3,5 GB freiem Speicher und Node. Im Programm steht als `tools/sonar.ps1` nur der Aufruf. Er nimmt das Skript aus der Version von `rust-bausteine`, die in der `Cargo.toml` steht:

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
