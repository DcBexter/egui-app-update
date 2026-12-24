## Neu

- **Updates:** Reißt die Verbindung ab, meldet das Programm es nach 15 Sekunden, statt bis zu einer halben Stunde zu warten.
- **Neuerungen:** Die Stichworte im Update-Fenster sind fett und so schneller zu finden.
- **Vorlesen:** Wird das Fenster mit allen Versionen vorgelesen, nennt jeder Knopf seine Version.
- **Schmale Fenster:** Die Knöpfe im Über-Fenster werden nicht mehr abgeschnitten.
- **Tastatur:** Die Tabulatortaste rollt in kleinen Fenstern zum erreichten Knopf.
- **Fedora, openSUSE und Arch:** Dateinamen in weiteren Schriften, etwa Georgisch, erscheinen auch dort, wenn DejaVu installiert ist.

## New

- **Updates:** When the connection breaks off, the program says so after 15 seconds instead of waiting for up to half an hour.
- **What is new:** The key words in the update window are bold and quicker to find.
- **Screen readers:** In the window with all versions, every button says which version it installs.
- **Narrow windows:** The buttons of the About window are no longer cut off.
- **Keyboard:** In small windows the Tab key scrolls to the button it reaches.
- **Fedora, openSUSE and Arch:** File names in further scripts such as Georgian show there too when DejaVu is installed.

## Für Entwickler

- Der Ablauf kennt nur noch `version = "0.0.0"` in `Cargo.toml`. Nummern von Hand, das Release über einen Tag und `packaging/neuerungen.md` gibt es nicht mehr. `rust-pakete.yml` braucht deshalb immer `version`.
