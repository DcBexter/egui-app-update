## Neu

- **Dialoge mit der Tastatur:** Ein Dialog öffnet im ersten Eingabefeld oder auf seinem Hauptknopf, und die Eingabetaste drückt ihn. Fragt er, ob etwas endgültig gelöscht werden soll, liegt sie auf „Abbrechen“. Danach ist man wieder bei dem Knopf, von dem man kam.
- **Menüs mit der Tastatur:** Nach Eingabetaste oder Esc geht es mit Tab beim Menü weiter statt oben im Fenster.
- **Besser zu sehen und zu hören:** Eine geöffnete Auswahl behält ihren Rand, in Menüs ist Ausgewähltes deutlich hervorgehoben, der Balken beim Herunterladen zeigt auch, wie weit es noch ist, und Bildschirmleser nennen auch Kästchen in Zeilen ohne Beschriftung.
- **Klarere Hinweise beim Update:** Hat GitHub selbst eine Störung, steht das jetzt da, statt nach der Internetverbindung zu fragen. Bricht eine Suche oder ein Update unerwartet ab, sagt das Fenster es verständlich statt nur „panic“.
- **Fenster „Über“, „Was ist neu?“ und „Andere Version installieren“:** Sie zeigen immer einen Scrollbalken, wenn es noch mehr zu sehen gibt, und ragen in sehr kleinen Programmfenstern nicht mehr über den Rand.
- **Einstellungen:** Sie werden auch dann gespeichert, wenn mehrere Fenster zugleich speichern und der Rechner stark ausgelastet ist.

## New

- **Dialogs with the keyboard:** A dialog opens in its first field or on its main button, and Enter presses that button. When it asks whether to delete something for good, Enter means "Cancel". Afterwards you are back at the button you came from.
- **Menus with the keyboard:** After Enter or Esc, Tab goes on from the menu instead of from the top of the window.
- **Easier to see and hear:** An open choice keeps its border, what is selected in a menu stands out clearly, the bar of a download also shows how far it still has to go, and screen readers also name checkboxes in rows without a label.
- **Clearer messages when updating:** When GitHub itself has a problem, the notice now says so instead of asking about the internet connection. If a search or an update breaks off unexpectedly, the window says so in plain words instead of just "panic".
- **The windows "About", "What is new?" and "Install another version":** They always show a scroll bar when there is more to see, and in very small program windows they no longer reach beyond the edge.
- **Settings:** They are saved even when several windows save at once on a very busy computer.

## Für Entwickler

- `look::dialog` setzt den Anfangsfokus selbst und wertet die Eingabetaste aus, auch aus einem Feld heraus. Eigener Code dafür kann weg. Wer Enter im Dialog weiter selbst abfragt, achtet darauf, dass nicht beides etwas auslöst.
- `settings`: Der Schutz unlesbarer Dateien vor dem Überschreiben gilt jetzt über jeden Pfad zu derselben Datei, auch relativ, über `..` und über Links.
- `settings`: Muss die Datei direkt beschrieben werden, weil im Ordner keine neue entstehen darf, wird sie vorher nicht mehr geleert. Ein Stromausfall in diesem Moment hinterlässt keine leere Datei.
- `update`: Eine schon vorhandene `….neu` neben dem Programm wird entfernt und neu angelegt, statt in sie oder durch einen Link in eine fremde Datei zu schreiben.
- `ablauf/sonar.ps1` liest alle Befunde statt der ersten 500, bricht nach 30 Sekunden ab, wenn Docker nicht antwortet, und schreibt auch Fehler des Scanners nach `target/sonar.log`.
- `ablauf/sonar.ps1` prüft jede Sprache mit dem vollen Profil von SonarQube, bisher nur Rust. In Programmen mit Python, JavaScript oder HTML können dadurch neue Befunde erscheinen.
- `rust-aufraeumen.yml` gibt das Token nur noch dem Schritt, der pusht. Für die Programme ändert sich nichts.
