## Für Entwickler

- `files`: Alle Aufrufe teilen sich höchstens 15 Threads, die bleiben. Bisher entstanden für jeden größeren Ordner neue, und was andere Bibliotheken je Thread anlegen (etwa Grafiktreiber), blieb danach als Speicher belegt. Viele kleine Ordner nacheinander gehen deutlich schneller. `walk_with` nimmt mit dem aufrufenden Thread höchstens 16.
- `files`: `map` verteilt eigene Arbeit auf dieselben Threads.
- `files`: `Place::into_bin` legt einen Ordner als Ganzes in den Papierkorb, samt Verknüpfungen und leeren Ordnern, wenn das Programm jeden Eintrag darin freigibt. Sonst bleibt alles, wie es ist, und `Stays` nennt den Grund.
- `files`: `Place::open_flat_if` nimmt für Dateien direkt darin auch die Wurzel eines Laufwerks an.
