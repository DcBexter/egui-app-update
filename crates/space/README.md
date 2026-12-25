# space

Was belegt den Platz? Liest Laufwerke und Ordner ein, sucht darin, findet Duplikate und zeichnet eine Kachelkarte, unter Windows und Linux. Teil von [rust-bausteine](https://github.com/DcBexter/rust-bausteine).

Dieser Baustein liefert nur Daten. Die fertigen Ansichten sind [`space-window`](../space-window/README.md) für egui und [`space-terminal`](../space-terminal/README.md) für ratatui. **Keiner der drei löscht, öffnet oder startet etwas:** Sie sagen dem Programm, was ein Mensch will.

## Einbinden

```toml
rust-bausteine = { git = "https://github.com/DcBexter/rust-bausteine", tag = "vX.Y.Z", features = ["space"] }
```

```rust
use rust_bausteine::space::{scan, search, text};

let found = scan::scan(folder, scan::is_admin(), &Default::default())?;
let query = search::Query::new("*.mp4"); // oder Wörter, die alle im Namen stehen
for id in search::files(&found.tree, &query, None, Default::default(), 20).ids {
    println!("{}  {}", text::bytes(found.tree.node(id).alloc), found.tree.path_of(id).display());
}
```

`scan::start` und `dups::start` tun dasselbe in einem eigenen Thread, mit Fortschritt und Abbruch.

## Eine eigene Ansicht

`Session` hält alles zusammen, was eine Ansicht braucht: Laufwerke, Baum, Duplikate, Zeichen an Ordnern und das Löschen. Sie wartet nie, `news()` bringt, was andere Threads fertig haben.

1. `read` liest ein, `ask` bereitet die Frage vor dem Löschen vor, `answer(true)` macht daraus `Action::Delete`.
2. Das Programm löscht und meldet mit `deleted` je Pfad, was daraus wurde.
3. Danach stimmt der Baum, ohne dass alles neu gelesen wird. Wovon etwas übrig blieb, wird allein neu gelesen.

## Gut zu wissen

- **Was bleiben muss**, entscheidet das Programm: Es gibt `Session::new` eine Funktion mit, die zu jedem Eintrag den Grund nennt oder zustimmt. Fehlt die Antwort, bleibt der Eintrag. Vor dem Löschen muss das Programm trotzdem noch einmal selbst prüfen, dazwischen kann sich etwas geändert haben.
- **Zeichen an Ordnern:** `set_marks` hängt Text, Größe und eine eigene Kennung an Pfade. Ein Klick darauf kommt als `Action::Mark` zurück.
- **Adminrechte:** Der Baustein fragt nie danach. Hat das Programm sie schon, liest er ganze NTFS-Laufwerke auf NVMe und Festplatten direkt aus der Dateitabelle und öffnet auch gesperrte Ordner. Das Recht dafür (Sicherung) gilt nur, solange gelesen wird.
- **Eine Datei mit mehreren Namen** (Hardlink) belegt ihren Platz einmal. Wird der Name gelöscht, bei dem er steht, steht er danach beim nächsten.
- **Verknüpfungen** werden gezeigt, aber nie betreten, ebenso eingehängte Laufwerke. Unter Linux gehören die Teilbereiche von btrfs zum selben Laufwerk, Schnappschüsse nicht.
- **Dateien in einer Cloud** sind gekennzeichnet (`CLOUD`) und werden für den Vergleich nur geöffnet, wenn sie ganz auf dem Rechner liegen.
- **Speicher:** 56 Byte je Eintrag, dazu sein Name und 4 Byte. Namen dürfen alles enthalten, was das System erlaubt, auch wenn es kein Text ist.
- **Einzeln neu gelesene Ordner:** Hat eine Datei darin noch einen Namen außerhalb, zählt sie an beiden Stellen, bis alles neu eingelesen ist.
- **Sprache:** Deutsch und Englisch, umgeschaltet mit `text::set_german`.
- **Tempo messen:** `cargo run -p space --release --example read -- <Ordner>`. Er wird nur gelesen.
- **Erfundene Daten** für Bilder und Tests: `tree::Builder` und `Session::invent`.
