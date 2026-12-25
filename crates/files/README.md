# files

Ordner lesen, messen, durchsuchen und löschen. Verknüpfungen werden nie verfolgt.

- `measure(folder, &stop)`: Dateien, Ordner, Größe, Datum der neuesten Datei, Hardlinks einmal gezählt (Unix).
- `walk(folder, &each)`: jeder Eintrag, `Go::Into`, `Go::Over` oder `Go::Stop`.
- `Place::open(folder)`: lehnt Verknüpfungen, Laufwerke und geschützte Ordner ab.
- `remove(&place, &which, Way::Bin | Way::ForGood, &stop)`: entfernt passende Dateien und leer gewordene Ordner, der Ort bleibt. Gesperrte und schreibgeschützte Dateien werden gemeldet.
- `tree::build(folder, depth, &stop)`: Baum mit Summen.

`measure` und `walk` lesen mehrere Ordner gleichzeitig, `remove` läuft einfädig in Durchlaufreihenfolge. Noch ohne Handle-basiertes Löschen: Ziel ist, den Ablauf unter Linux mit `openat2` und unter Windows mit Handles zu härten. Ebenfalls offen: Hardlinks unter Windows, die NTFS-Dateitabelle.
