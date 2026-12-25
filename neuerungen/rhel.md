## Neu

- **Linux:** Das Programm läuft jetzt auch auf Red Hat Enterprise Linux, AlmaLinux und Rocky Linux ab Version 9.

## New

- **Linux:** The program now also runs on Red Hat Enterprise Linux, AlmaLinux and Rocky Linux from version 9 on.

## Für Entwickler

- Die Linux-Pakete entstehen in AlmaLinux 9 und brauchen nur noch glibc 2.34. Probiert werden sie zusätzlich auf AlmaLinux 9 und 10.
- Neue Eingabe `terminal` in `rust-pakete.yml`: Mit `terminal: <programm>-cli` entsteht ein eigenes Paket ohne Fenster-Bibliotheken, etwa für Server. Das Programm muss `--help` kennen und dabei mit 0 enden. Die Update-Funktion lädt die passende Datei, auch wenn jemand nur das Archiv fürs Terminal benutzt.
