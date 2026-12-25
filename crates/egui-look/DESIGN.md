# Gestaltung

Gilt für alle Programme, die [rust-bausteine](https://github.com/DcBexter/rust-bausteine) einbinden.

## Abstände

Es gibt nur diese fünf, in `look::step`:

| Stufe | Pixel | Wofür |
|---|---|---|
| `XS` | 4 | was zusammengehört: Knöpfe einer Werkzeugleiste |
| `S` | 8 | zwischen Feldern und Knöpfen, neben Text in der Menüleiste |
| `M` | 12 | im Knopf links und rechts |
| `L` | 16 | in einer Karte, zwischen Gruppen, über der Knopfzeile |
| `XL` | 24 | in einem Dialog, zwischen Abschnitten |

Die Dichte ändert Schrift, Höhe und Abstände gemeinsam. Ein Programm wählt eine und bleibt dabei:

| Dichte | Schrift | Höhe von Knöpfen und Feldern | Wofür |
|---|---|---|---|
| `Compact` | 13 | 26 | viele Zeilen auf einmal |
| `Normal` | 14 | 28 | alles andere |
| `Large` | 17 | 38 | Formulare für Menschen, die selten am Computer sitzen |

## Bausteine

| Baustein | Wofür |
|---|---|
| `main_button` | das, wofür das Fenster da ist |
| `danger_button` | statt `main_button`, wenn etwas endgültig verloren geht; die Eingabetaste drückt dann „Abbrechen“ |
| `button` | alles andere |
| `icon_button` | bekannte Handlungen in Werkzeugleisten, immer mit Namen |
| `bar_button` | farbiger Knopf in der Menüleiste, etwa für eine neue Version |
| `menu_bar` | statt `egui::MenuBar`: dort bleiben neben dem Text nur 2 Pixel |
| `menu_button`, `context_menu` | statt `ui.menu_button` und `response.context_menu`: dort verdeckt ein hohes Menü in einem kleinen Fenster die Menüleiste, und das Ende ist nicht zu erreichen |
| `open_context_menu` | öffnet das Kontextmenü mit der Tastatur (Menütaste, Umschalt+F10), unter dem, wozu es gehört |
| `menu_rows` | dasselbe für den Inhalt eines eigenen `egui::Popup::menu` |
| `menu_check`, `menu_radio` | statt `ui.checkbox` und `ui.radio` in Menüs: dort hat ein Kästchen mit und ohne Haken dieselbe Farbe |
| `BandButton` | Menüband: großes Symbol mit Text darunter, für das, was man ständig braucht. In einem Menü wird daraus ein Eintrag |
| `band_group` | Knöpfe im Menüband, die zusammengehören, mit Titel. In einer `menu_bar` wird daraus ein Menü, etwa für kleine Fenster |
| `field`, `row` | Beschriftung links, Feld oder Auswahl rechts |
| `slider` | statt `ui.add(Slider)`: dessen Schiene ist kaum zu sehen |
| `card` | was zusammengehört |
| `dialog`, `buttons` | Frage in der Mitte, darunter die Knopfzeile |
| `modal_keyboard` | am Anfang jedes eigenen `egui::Modal`: Tasten wirken nicht dahinter, und der Fokus kommt nach dem Schließen zurück; Anfangsfokus und Eingabetaste regelt das Programm |

Jeder Baustein bringt seine Abstände selbst mit, egal was in der Umgebung eingestellt ist.

## Regeln

- **Ein Hauptknopf pro Fenster.** Die Eingabetaste drückt ihn, Esc bricht ab.
- **Tastatur im Dialog:** `dialog` öffnet mit dem Fokus im ersten `field`, sonst auf dem Hauptknopf, bei `danger_button` auf dem Knopf danach. Die Eingabetaste wirkt auch aus einem Feld heraus, löscht aber nie von selbst. Gehalten beantwortet sie nur eine Frage. Ein Programm fragt sie im Dialog nicht noch einmal ab. Wer den Dialog mit der Tastatur geöffnet und geschlossen hat, ist danach wieder beim auslösenden Knopf.
- **Reihenfolge der Knöpfe:** Hauptknopf, weitere, „Abbrechen“ zuletzt, linksbündig.
- **Knöpfe sagen, was passiert:** „Löschen“ statt „OK“.
- **Farben** kommen aus `pal(ui)`. Rot, Gelb und Grün nur für Fehler, Warnung und Erfolg, Rot auch für endgültiges Löschen, immer mit Symbol oder Text.
- **Menüband oder Werkzeugleiste:** `BandButton` nimmt, wer wenige Handlungen mit Text zeigt, `icon_button`, wer viele bekannte hat. Zwischen Gruppen steht `ui.separator()`. Symbole haben die Akzentfarbe, nur was endgültig verloren geht, ist rot.
- **Fett** nur für Überschriften und für das Stichwort am Anfang eines Punkts: `ui.heading` oder `bold`.
- **Ausnahmen** sind Bildinhalte, Diagrammfarben und Raster wie Miniaturen. Sie bekommen `// look: Grund`.
