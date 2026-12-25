# space-terminal

Die Ansicht „Was belegt den Platz?“ für Programme mit ratatui: Laufwerke, Ordner, größte Dateien mit Suche, Duplikate. Wie [`space-window`](../space-window/README.md), nur ohne Kachelkarte. Sie nutzt die 16 Farben des Terminals und passt damit zu hellen und dunklen. Teil von [rust-bausteine](https://github.com/DcBexter/rust-bausteine).

## Einbinden

```toml
rust-bausteine = { git = "https://github.com/DcBexter/rust-bausteine", tag = "vX.Y.Z", features = ["space-terminal"] }
```

```rust
use rust_bausteine::space_terminal::View;

let mut view = View::new(Arc::new(stays), || {}); // stays sagt, was nicht gelöscht werden darf

term.draw(|f| view.draw(f, area))?; // auch ohne Taste, solange view.is_waiting(), etwa 30-mal in der Sekunde
if !view.key(key) {
    // die Taste ist für das Programm: q, Tab, Ziffern, und Esc, wenn es nicht mehr weiter zurückgeht
}
for action in view.actions() {
    // wie bei space-window, danach view.session.deleted(…)
}
```

## Tasten

| Taste | Wirkung |
|---|---|
| Pfeile, Eingabetaste, Esc | durch die Ordner und zurück bis zu den Laufwerken |
| `/` | Dateien suchen, auch mit `*` und `?` |
| `f`, `u` | größte Dateien, Duplikate |
| Leertaste, `a` | Duplikate markieren, alle bis auf die neueste |
| Entf oder `d`, Umschalt+Entf oder `D` | in den Papierkorb, endgültig löschen |
| `o`, `e`, `c` | öffnen, im Ordner zeigen, Pfad kopieren |
| `m` | zum Zeichen des Programms |
| `r`, `g` | neu einlesen, Ordner angeben |
| `?` | alle Tasten |

Endgültig gelöscht wird erst nach `j` (englisch `y`), die Eingabetaste genügt dafür nicht. Bleibt etwas stehen, zeigt ein Kasten zum Blättern jeden Pfad mit dem Grund. In `[ ]` vor dem Namen steht, was davon nach den Zeichen des Programms weg kann. Passt ein Name nicht, fehlt seine Mitte, den ganzen Pfad der Zeile zeigt die Zeile über der Liste.
