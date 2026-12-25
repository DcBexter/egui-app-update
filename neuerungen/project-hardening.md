## Neu

- **Dialoge mit der Tastatur:** Ein Dialog öffnet im ersten Eingabefeld oder auf seinem Hauptknopf, und die Eingabetaste drückt ihn. Fragt er, ob etwas endgültig gelöscht werden soll, liegt sie auf „Abbrechen“. Danach ist man wieder bei dem Knopf, von dem man kam.
- **Menüs mit der Tastatur:** Nach Eingabetaste oder Esc geht es mit Tab beim Menü weiter statt oben im Fenster.
- **Besser zu sehen und zu hören:** Eine geöffnete Auswahl behält ihren Rand, in Menüs ist Ausgewähltes deutlich hervorgehoben, der Balken beim Herunterladen zeigt auch, wie weit es noch ist, und Bildschirmleser nennen auch Kästchen in Zeilen ohne Beschriftung.
- **Klarere Hinweise beim Update:** Ist die Seite gestört, von der die Updates kommen, steht das jetzt da, statt nach der Internetverbindung zu fragen. Bricht eine Suche oder ein Update unerwartet ab, sagt das Fenster es verständlich.
- **Fenster „Über“, „Was ist neu?“ und „Andere Version installieren“:** Sie zeigen immer einen Scrollbalken, wenn es noch mehr zu sehen gibt, und ragen in sehr kleinen Programmfenstern nicht mehr über den Rand.
- **Einstellungen:** Sie werden auch dann gespeichert, wenn mehrere Fenster zugleich speichern und der Rechner stark ausgelastet ist.
- **Update bei mehreren Fenstern:** Lässt es sich nicht einspielen, weil noch ein anderes Fenster des Programms offen ist, steht das jetzt da, mit dem nächsten Schritt. Installieren zwei Fenster gleichzeitig, kommen sie sich nicht mehr in die Quere.
- **Update und Virenscanner:** Hält ein Virenscanner die neue Version kurz fest, wartet das Update, statt abzubrechen. Klappt es am Ende nicht, kommt die bisherige Version zurück, und wenn selbst das nicht geht, sagt das Fenster, dass man das Programm neu herunterladen muss.
- **„Über“ und „Was ist neu?“:** Sie bleiben offen, wenn man sie mit gehaltener Eingabetaste aus dem Menü öffnet. Schließt man sie mit der Tastatur, geht es dort weiter, wo man vorher war.
- **Update-Fenster mit der Tastatur:** Wer „Was ist neu?“ mit der Eingabetaste schließt und sie noch einmal drückt, installiert nicht mehr versehentlich die neue Version, deren Fenster gerade erschienen ist. Geht dieses Fenster nach dem Start auf, während man noch tippt, löst das ebenfalls nichts mehr aus: Außer Esc wirkt darin erst dann eine Taste, wenn man eine Sekunde lang nichts gedrückt hat.
- **Tastatur besser zu sehen:** Knöpfe und Kästchen, die man mit Tab oder den Pfeiltasten erreicht hat, haben jetzt einen deutlichen Rand, ebenso Einträge in aufgeklappten Auswahllisten und „Lizenztext anzeigen“ im Fenster „Über“. Links werden wie bisher unterstrichen.

## New

- **Dialogs with the keyboard:** A dialog opens in its first field or on its main button, and Enter presses that button. When it asks whether to delete something for good, Enter means "Cancel". Afterwards you are back at the button you came from.
- **Menus with the keyboard:** After Enter or Esc, Tab goes on from the menu instead of from the top of the window.
- **Easier to see and hear:** An open choice keeps its border, what is selected in a menu stands out clearly, the bar of a download also shows how far it still has to go, and screen readers also name checkboxes in rows without a label.
- **Clearer messages when updating:** When the site the updates come from has a problem, the notice now says so instead of asking about the internet connection. If a search or an update breaks off unexpectedly, the window says so in plain words.
- **The windows "About", "What is new?" and "Install another version":** They always show a scroll bar when there is more to see, and in very small program windows they no longer reach beyond the edge.
- **Settings:** They are saved even when several windows save at once on a very busy computer.
- **Updating with several windows:** If an update cannot be installed because another window of the program is still open, the message now says so and names the next step. Two windows installing at the same time no longer get in each other's way.
- **Updates and virus scanners:** If a virus scanner holds the new version for a moment, the update waits instead of giving up. If it does not work out in the end, the version before comes back, and if even that fails, the window says that the program has to be downloaded again.
- **"About" and "What is new?":** They stay open when opened from the menu with Enter held down. Closed with the keyboard, they take you back to where you were.
- **Update windows with the keyboard:** Closing "What is new?" with Enter and pressing it once more no longer installs by accident the new version whose window has just appeared. If that window comes up after the start while you are still typing, this no longer sets anything off either: apart from Esc, no key works in it until you have pressed nothing for a second.
- **Keyboard easier to follow:** Buttons and checkboxes you reach with Tab or the arrow keys now have a clear border, and so do entries in open choice lists and "Show the licence text" in the window "About". Links are underlined as before.

## Für Entwickler

- `look::dialog` setzt den Anfangsfokus selbst und wertet die Eingabetaste aus, auch aus einem Feld heraus. Eigener Code dafür kann weg. Wer Enter im Dialog weiter selbst abfragt, achtet darauf, dass nicht beides etwas auslöst.
- `look::modal_keyboard` ist neu, für eigene `egui::Modal`: Am Anfang des Inhalts aufgerufen, gibt es den Fokus nach dem Schließen zurück, schließt offene Menüs und lässt gehaltenes Enter nur einmal zählen.
- Öffnen Knöpfe in Listenzeilen einen Dialog, gehört jede Zeile in `push_id`. Sonst landet der Fokus nach dem Löschen einer Zeile auf dem Nachbarknopf.
- `look`: Knöpfe und Kästchen mit Fokus oder beim Drücken haben jetzt den Rand in der Textfarbe statt in der Akzentfarbe, wie in den Menüs. Ein `egui::CollapsingHeader` zeigt den Fokus nur mit `.show_background(true)`.
- `settings`: Der Schutz unlesbarer Dateien vor dem Überschreiben gilt jetzt für relative und absolute Pfade zu derselben Datei und endet nach gelungenem Speichern. Über Links greift er nicht.
- `settings`: Muss die Datei direkt beschrieben werden, weil im Ordner keine neue entstehen darf, wird sie vorher nicht mehr geleert. Ein Stromausfall in diesem Moment hinterlässt keine leere Datei.
- `update`: Eine schon vorhandene `….neu` neben dem Programm wird entfernt und neu angelegt, statt in sie oder durch einen Link in eine fremde Datei zu schreiben. `TEXTS` hat zwei neue Einträge („Another window of the program is in the way. …“ und „The work broke off unexpectedly. …“). Programme mit eigenen Übersetzungen ergänzen sie, sonst steht dort Englisch.
- `ablauf/sonar.ps1` liest alle Befunde statt der ersten 500, bricht nach 30 Sekunden ab, wenn Docker nicht antwortet, und schreibt auch Fehler des Scanners nach `target/sonar.log`.
- `ablauf/sonar.ps1` prüft jede Sprache mit dem vollen Profil von SonarQube, bisher nur Rust. In Programmen mit Python, JavaScript oder HTML können dadurch neue Befunde erscheinen.
- `rust-aufraeumen.yml` gibt das Token nur noch dem Schritt, der pusht. Für die Programme ändert sich nichts.
- `rust.json`: Schließt Renovate eine Sicherheitslücke in einer fremden Bibliothek, beginnt der PR mit `fix:` und zählt für die nächste Version. Andere Updates zählen weiter nicht.
