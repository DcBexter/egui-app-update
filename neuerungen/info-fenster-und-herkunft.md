## Neu

- **Fenster „Über“:** In kleinen Programmfenstern stehen die Knöpfe zum Schließen und zum Suchen nach Updates immer unten im Blick. Nur der Text darüber wird gescrollt.

## New

- **The window "About":** In small program windows the buttons to close it and to look for updates always stay in sight at the bottom. Only the text above them scrolls.

## Für Entwickler

- `rust-release.yml` weist mit einem signierten Nachweis die Herkunft jeder Datei eines Release nach. Dafür bekommt der Job `release` im Programm `id-token: write` und `attestations: write`. Ohne sie läuft das Release wie bisher.
- `ablauf/sonar.ps1` begrenzt SonarQube auf 3,5 GB Speicher, damit mehrere Prüfungen zugleich Docker nicht lahmlegen.
