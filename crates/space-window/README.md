# space-window

Die Ansicht „Was belegt den Platz?“ für Programme mit egui: Laufwerke, Ordner mit Dateitypen und Kachelkarte, größte Dateien mit Suche, Duplikate. Hell und dunkel, deutsch und englisch, mit Maus, Tastatur und Bildschirmleser. Teil von [rust-bausteine](https://github.com/DcBexter/rust-bausteine), die Daten kommen von [`space`](../space/README.md), das Aussehen von [`look`](../egui-look/README.md).

![Ordner, Dateitypen und Kachelkarte mit erfundenen Daten](bildschirm.png)

## Einbinden

```toml
rust-bausteine = { git = "https://github.com/DcBexter/rust-bausteine", tag = "vX.Y.Z", features = ["look", "space-window"] }
```

```rust
use rust_bausteine::space::{Action, Left, Outcome};
use rust_bausteine::space_window::View;

// einmal, die Ansicht behält alles, auch wenn sie gerade nicht zu sehen ist
let mut view = View::new(&ctx, Arc::new(stays)); // stays sagt, was nicht gelöscht werden darf

// in jedem Bild, in dem sie zu sehen ist
for action in view.show(ui) {
    match action {
        Action::Delete { paths, way } => delete_on_a_thread(paths, way),
        Action::Open(path) => open(&path),
        Action::Reveal(path) => show_in_file_manager(&path),
        Action::Copy(text) => ui.ctx().copy_text(text),
        Action::Mark(id) => go_to_what_was_found(id),
        Action::PickFolder => if let Some(folder) = ask_for_folder() { view.session.read(&folder) },
        Action::StopDelete => stop(),
        Action::Save => save(&view.settings),
        _ => {}
    }
}

// wenn das Löschen zu Ende ist, für jeden Pfad
view.session.deleted(vec![Outcome { path, left: Left::Nothing, why: None }]);
```

## Gut zu wissen

- **Sie nimmt den ganzen Platz,** den das `Ui` hat, und liest vor dem ersten `show` nichts.
- **Vor dem Löschen fragt die Ansicht selbst.** Sie zeigt, was geht, was bleibt und warum. Erst nach einem Ja kommt `Action::Delete`. Beim Papierkorb lässt sich die Frage abschalten (`settings.ask_bin`), beim endgültigen Löschen nie. Sie kommt trotzdem, wenn etwas auch aus der Cloud verschwindet, wenn von Duplikaten keines übrig bleibt oder wenn etwas stehen bleibt.
- **Ausgewählt ist nur, was in der Liste zu sehen ist.** Beim Wechsel des Reiters, nach einer Suche und beim Zuklappen eines Ordners fällt der Rest aus der Auswahl.
- **Fortschritt:** `view.session.deleted_so_far(n)` zählt mit, während das Programm löscht.
- **Hinspringen:** `view.go_to(pfad)` zeigt einen Ordner oder eine Datei. Was erst nach dem Einlesen entstanden ist, findet die Ansicht, ohne alles neu zu lesen.
- **Zeichen:** `view.session.set_marks(…)` hängt an Ordner, was dort zum Beispiel gefahrlos weg kann. Zugeklappte Ordner darüber zeigen die Summe schwach an.
- **`session.offers`** schaltet dazu, was nicht jedes Programm kann: Eigenschaften und den Neustart mit Adminrechten.
- **Menüs des Programms:** `view.edit(ui)` und `view.options(ui)` zeichnen dort, was sich mit der Auswahl tun lässt, und die Schalter der Ansicht. `settings` lässt sich mit serde speichern.
- **Tempo:** Gezeichnet werden nur die sichtbaren Zeilen. Suche und Karte entstehen in eigenen Threads.

## Tasten

| Taste | Wirkung |
|---|---|
| Pfeile, Bild auf/ab, Pos1, Ende | durch die Liste, mit Umschalt mehrere wählen |
| rechts, links | Ordner auf- und zuklappen |
| Entf, Umschalt+Entf | in den Papierkorb, endgültig löschen |
| Eingabetaste | Ordner aufklappen, Datei im Ordner zeigen |
| Strg+C, Strg+F, F5 | Pfad kopieren, suchen, neu einlesen |
| Rücktaste | auf der Karte eine Ebene höher |
| Menütaste, Umschalt+F10 | Menü zur Zeile: zum Fund, vergrößern, im Ordnerbaum zeigen, Ordner neu einlesen |
| Tab | zur nächsten Liste oder zum nächsten Knopf |

In der Liste der Dateitypen hebt die Leertaste einen Typ auf der Karte hervor, die Eingabetaste listet seine Dateien auf.

## Ansehen

`cargo run -p space-window --example space` zeigt alles mit erfundenen Daten und löscht nie etwas. Bilder macht es mit `--screenshot <datei>`, dazu `--dark`, `--lang en`, `--size 1060x640` und `--view drives|folders|files|dups|question|message`.
