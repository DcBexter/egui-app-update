## Für Entwickler

- `files`: `measure` und `walk` lesen unter Windows über Handles (`NtQueryDirectoryFile`, ein Aufruf je Stapel), im Median nicht langsamer als der Platzwart. Die Arbeit wird über Threads verteilt, die je eigene Ordner abarbeiten.
- `files::remove` löscht mit mehreren Threads. Jede Löschung geht über den gehaltenen Ordner: Windows `NtCreateFile` relativ zum Handle mit Löschen über `FileDispositionInfoEx`, Linux `openat2` mit `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_XDEV` und `unlinkat`. Test: Ordner im Zielbereich werden während des Löschens gegen Verknüpfungen getauscht, außerhalb fehlt nichts.
- Offen: `Way::Bin` geht noch über den vollen Pfad (Papierkorb-Crate). Hardlinks unter Windows, NTFS-Dateitabelle.
