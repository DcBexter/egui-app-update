## Für Entwickler

- Die Linux-Pakete entstehen in AlmaLinux 9 und brauchen nur noch glibc 2.34. Damit laufen sie auch auf Red Hat Enterprise Linux, AlmaLinux und Rocky Linux ab Version 9, probiert werden sie zusätzlich auf AlmaLinux 9 und 10. Den Punkt für die Neuerungen schreibt jedes Programm selbst, das seine Pakete mit `rust-pakete.yml` baut.
- Neue Eingabe `terminal` in `rust-pakete.yml`: Mit `terminal: <programm>-cli` entsteht ein eigenes Paket ohne Fenster-Bibliotheken, etwa für Server. Das Programm muss `--help` kennen und dabei mit 0 enden. Die Update-Funktion lädt die passende Datei, auch wenn jemand nur das Archiv fürs Terminal benutzt.
