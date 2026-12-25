# files

Ordner lesen, messen, durchsuchen und löschen. Verknüpfungen werden nie verfolgt.

- `measure(folder, &stop)`: Dateien, Ordner, Größe, Datum der neuesten Datei, Hardlinks einmal gezählt (Unix).
- `walk(folder, &each)`: jeder Eintrag, `Go::Into`, `Go::Over` oder `Go::Stop`.
- `Place::open(folder)`: lehnt Verknüpfungen, Laufwerke und geschützte Ordner ab.
- `remove(&place, &which, Way::Bin | Way::ForGood, &stop)`: entfernt passende Dateien und leer gewordene Ordner, der Ort bleibt. Gesperrte und schreibgeschützte Dateien werden gemeldet.
- `tree::build(folder, depth, &stop)`: Baum mit Summen.

`measure` und `walk` lesen mehrere Ordner gleichzeitig; unter Windows liest jeder Ordner über sein Handle, ein Aufruf je Stapel liefert Größe, Zeit und Attribute. `remove` löscht mit mehreren Threads, jede Änderung geht über den gehaltenen Ordner: Windows mit `NtCreateFile` relativ zum Handle, Löschen über `FileDispositionInfoEx`; Linux mit `openat2` (`RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_XDEV`) und `unlinkat`.

Offen: `Way::Bin` geht weiter über den vollen Pfad (Papierkorb-Crate), Hardlinks unter Windows, die NTFS-Dateitabelle.
