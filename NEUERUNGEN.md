## Neu in 0.4.10

- **Was ist neu:** Die Neuerungen aller Versionen stehen jetzt in einem großen Fenster im Programm. Ein Link darunter führt zu den Versionen auf GitHub.

## New in 0.4.10

- **What is new:** What changed in every version is now shown in a large window inside the program. A link below it leads to the versions on GitHub.

## Für Entwickler

- `Updater::whats_new` öffnet das Fenster „Was ist neu?“. Menüpunkte, die bisher die Seite auf GitHub öffnen, rufen es stattdessen auf. Das Über-Fenster hat dafür einen Knopf.

## Neu in 0.4.9

- Kleine Verbesserungen im Hintergrund

## New in 0.4.9

- Small improvements behind the scenes

## Für Entwickler

- `look::menu_button` und `look::context_menu` ersetzen `ui.menu_button` und `response.context_menu`: Ein Menü, das nicht ins Fenster passt, lässt die Menüleiste frei und rollt bis zum letzten Eintrag. Für ein eigenes `egui::Popup::menu` gibt es `look::menu_rows`. Programme müssen ihre Aufrufe umstellen, sonst ändert sich dort nichts.

## Neu in 0.4.8

- Kleine Verbesserungen im Hintergrund

## New in 0.4.8

- Small improvements behind the scenes

## Für Entwickler

- Ablauf: Auf geschütztem `main` versucht `rust-aufraeumen.yml` nicht mehr, seinen PR selbst zu mergen. Der Lauf endet grün und nennt den PR, den ein Mensch freigibt und mergt. `actions: write` braucht der Job nicht mehr.
- Pakete: `.deb` und `.rpm` verlangen `libvulkan` nicht mehr, unter Linux zeichnen die Programme mit OpenGL.

## Neu in 0.4.7

- Kleine Verbesserungen im Hintergrund

## New in 0.4.7

- Small improvements behind the scenes

## Für Entwickler

- Neues Feature `window`: `rust_bausteine::window::run` öffnet das Fenster in OpenGL und in Windows ohne Grafiktreiber in DirectX 12. Die Titelleiste behält in Windows die Farbe des Programms, auch in weiteren Fenstern und nach einer Änderung in den Windows-Einstellungen. Beim Programm bleibt `eframe` mit `default-features = false`, `wgpu` und `winit` entfallen.

## Neu in 0.4.6

- **Updates:** Reißt die Verbindung ab, meldet das Programm es nach 15 Sekunden, statt bis zu einer halben Stunde zu warten.
- **Neuerungen:** Die Stichworte im Update-Fenster sind fett und so schneller zu finden.
- **Vorlesen:** Wird das Fenster mit allen Versionen vorgelesen, nennt jeder Knopf seine Version.
- **Kleine Fenster:** Die Knöpfe im Über-Fenster werden nicht mehr abgeschnitten, und die Tabulatortaste rollt dort zu allem, was sie erreicht.
- **Ränder:** Leere Kästchen, Felder und Knöpfe heben sich deutlicher vom Hintergrund ab.
- **Fedora, openSUSE und Arch:** Dateinamen in weiteren Schriften, etwa Georgisch, erscheinen auch dort, wenn DejaVu installiert ist.

## New in 0.4.6

- **Updates:** When the connection breaks off, the program says so after 15 seconds instead of waiting for up to half an hour.
- **What is new:** The key words in the update window are bold and quicker to find.
- **Screen readers:** In the window with all versions, every button says which version it installs.
- **Small windows:** The buttons of the About window are no longer cut off, and the Tab key scrolls to everything it reaches there.
- **Borders:** Empty checkboxes, fields and buttons stand out more clearly from the background.
- **Fedora, openSUSE and Arch:** File names in further scripts such as Georgian show there too when DejaVu is installed.

## Für Entwickler

- Ablauf: `rust-aufraeumen.yml` nimmt `pruefungen: ''` für Repos, deren `main` Prüfungen verlangt, die nur ein PR auslöst. Es entsteht dann nur der Branch, den PR legt ein Mensch an.
- Der Ablauf kennt nur noch `version = "0.0.0"` in `Cargo.toml`. Nummern von Hand, das Release über einen Tag und `packaging/neuerungen.md` gibt es nicht mehr. `rust-pakete.yml` braucht deshalb immer `version`.
- Der Name eines Programms darf Umlaute enthalten, bisher fand es dann keine Updates.
- Nach einem Update im Terminal bleibt unter Linux keine Datei `….alt` liegen.
- Wird ein alter Release-Lauf nach einer neueren Version ganz wiederholt, bricht er ab.

## Neu in 0.4.5

- Kleine Verbesserungen im Hintergrund

## New in 0.4.5

- Small improvements behind the scenes

## Für Entwickler

- Nach einem Release auf geschütztem `main` merged sich der PR mit den gesammelten Neuerungen wieder von selbst.

## Neu in 0.4.4

- **Kästchen in Menüs:** Leere Kästchen und Auswahlpunkte sind in Menüs wieder zu sehen.

## New in 0.4.4

- **Checkboxes in menus:** Empty checkboxes and option buttons can be seen in menus again.

## Für Entwickler

- Kästchen in Menüs: Kommt mit `look::menu_bar` von selbst. Programme mit `egui::MenuBar` steigen darauf um.
- Ablauf: Mit `version = "0.0.0"` in `Cargo.toml` ergibt sich die Nummer aus den PR-Titeln, die Neuerungen kommen aus einzelnen Dateien im Ordner `neuerungen`. Umstellen: [Anleitung](https://github.com/DcBexter/rust-bausteine/blob/main/ablauf/README.md#nummer-und-neuerungen). Ein Release entsteht damit nur noch auf Zuruf. Programme mit einer Nummer von Hand laufen weiter wie bisher.
- Selbst gebaute Programme mit der Version `0.0.0` suchen beim Start nicht nach Updates.

## Neu in 0.4.3

- Kleine Verbesserungen im Hintergrund

## New in 0.4.3

- Small improvements behind the scenes

## Für Entwickler

- Neues Feature `settings`, im Code `rust_bausteine::settings`: Einstellungen laden und speichern, ohne eine beschädigte oder gesperrte Datei zu überschreiben. Beschreibung in der [Anleitung](https://github.com/DcBexter/rust-bausteine/blob/main/crates/app-settings/README.md).
- Ablauf: `ablauf/sonar.ps1` prüft ein Programm mit SonarQube auf dem eigenen Rechner. Im Programm bleibt nur der Aufruf.

## Neu in 0.4.2

- **Hinweis auf neue Versionen:** Gibt es eine neue Version, öffnet sich nach dem Start einmal ein Fenster dazu. Mit „Später“ schließt es sich, der blaue Knopf bleibt.

## New in 0.4.2

- **Notice about new versions:** When there is a new version, a window about it opens once after the start. “Later” closes it, and the blue button stays.

## Für Entwickler

- Das Fenster für Updates geht nach `start` von selbst auf, einmal je Version und nie anstelle eines offenen. Anzupassen ist nur etwas, wenn das Programm zeitweise nicht ersetzt werden darf: `Event::Install` dann ablehnen.

## Neu in 0.4.1

- Kleine Verbesserungen im Hintergrund

## New in 0.4.1

- Small improvements behind the scenes

## Für Entwickler

- Installer: `#define OhneLizenz` für Repos ohne `LICENSE`, `#define Modus32` für Programme, deren früheres Setup nicht im 64-Bit-Modus lief, `#define Repo`, wenn das Repo anders heißt als die Programmdatei.

## Neu in 0.4.0

- An den Fenstern der Programme ändert sich nichts.

## New in 0.4.0

- Nothing changes in the windows of the programs.

## Für Entwickler

- `look::fonts()` ist öffentlich: Programme mit eigenen Schriften ergänzen diese Liste und rufen danach `ctx.set_fonts` auf. Anzupassen ist nichts.

## Neu in 0.3.1

- Kleine Verbesserungen im Hintergrund

## New in 0.3.1

- Small improvements behind the scenes

## Für Entwickler

- Ablauf: `packaging/pakete.sh` legt weitere Dateien für das Release bereit, `packaging/pruefen.sh` prüft Eigenes unter Linux.
- Ablauf und Installer: `datei` und `Datei` für Namen mit Umlauten. Lizenzen eingebetteter Schriften kommen aus `packaging/<Name>-LICENSE.txt`.

## Neu in 0.3.0

- **Einheitliches Aussehen:** Die Fenster für Updates und über das Programm haben jetzt dieselben Farben, Knöpfe und Abstände wie der Rest des Programms, auch in der dunklen Ansicht.

## New in 0.3.0

- **Consistent look:** The windows for updates and about the program now have the same colours, buttons and spacing as the rest of the program, in dark mode too.

## Für Entwickler

- Neues Feature `look`, im Code `rust_bausteine::look`: Farben hell und dunkel, Schriften, feste Abstände, Bausteine und eine Prüfung für den eigenen Quelltext. Beschreibung in [DESIGN.md](https://github.com/DcBexter/rust-bausteine/blob/main/crates/egui-look/DESIGN.md).
- `egui-app-update` nimmt Farben, Knöpfe und Abstände von dort. An seiner Schnittstelle ändert sich nichts.

## Neu in 0.2.0

- **Hinweis auf neue Versionen:** Der blaue Knopf „Version … ist da“ hat links und rechts mehr Platz und sieht in allen Programmen gleich aus.

## New in 0.2.0

- **Notice about new versions:** The blue button “Version … is here” has more room on both sides and looks the same in every program.

## Für Entwickler

- Das Repo heißt jetzt `rust-bausteine` und enthält alle gemeinsamen Crates. Programme binden `rust-bausteine` mit dem Feature `update` ein, im Code heißt es `rust_bausteine::update`.
- `Updater::button` zeichnet den Knopf für neue Versionen und öffnet das Fenster dazu.
