## Neu in 0.2.1

- Kleine Verbesserungen im Hintergrund

## New in 0.2.1

- Small improvements behind the scenes

## Für Entwickler

- Ablauf: `packaging/pakete.sh` legt weitere Dateien für das Release bereit, `packaging/pruefen.sh` prüft Eigenes unter Linux.
- Ablauf und Installer: `datei` und `Datei` für Namen mit Umlauten. Lizenzen eingebetteter Schriften kommen aus `packaging/<Name>-LICENSE.txt`.

## Neu in 0.2.0

- **Hinweis auf neue Versionen:** Der blaue Knopf „Version … ist da“ hat links und rechts mehr Platz und sieht in allen Programmen gleich aus.

## New in 0.2.0

- **Notice about new versions:** The blue button “Version … is here” has more room on both sides and looks the same in every program.

## Für Entwickler

- Das Repo heißt jetzt `rust-bausteine` und enthält alle gemeinsamen Crates. Programme binden `rust-bausteine` mit dem Feature `update` ein, im Code heißt es `rust_bausteine::update`.
- `Updater::button` zeichnet den Knopf für neue Versionen und öffnet das Fenster dazu.
