## Für Entwickler

- Neuer Baustein [`space`](https://github.com/DcBexter/rust-bausteine/blob/main/crates/space/README.md), herausgelöst aus Platzwart: Laufwerke und Ordner einlesen, durchsuchen, Duplikate finden, Kachelkarte zeichnen. Dazu die fertigen Ansichten `space-window` für egui und `space-terminal` für ratatui. Sie löschen, öffnen und starten nichts selbst, sondern sagen dem Programm, was jemand will.
- `files`: `walk_with` liefert je Thread einen eigenen Zustand zurück. `Entry` nennt dazu Nummern der Ordner (`number`, `within`), gemeinsame Kennung mehrerer Namen einer Datei (`file`), Verstecktes (`hidden`) und nicht lesbare Ordner (`unread`). Mit vielen Threads verteilt sich die Arbeit am Ende eines Ordners besser.
- `look`: `open_context_menu` öffnet ein Kontextmenü mit der Tastatur.
