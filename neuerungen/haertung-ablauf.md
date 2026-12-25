## Für Entwickler

- `ablauf/sonar.ps1` liest alle Befunde statt der ersten 500, bricht nach 30 Sekunden ab, wenn Docker nicht antwortet, und schreibt auch Fehler des Scanners nach `target/sonar.log`.
- `rust-aufraeumen.yml` gibt das Token nur noch dem Schritt, der pusht. Für die Programme ändert sich nichts.
