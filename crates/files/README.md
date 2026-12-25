# files

Ordner messen, durchsuchen und sicher löschen, unter Windows und Linux. Verknüpfungen werden nie verfolgt, Dateien aus der Cloud nie heruntergeladen und nie gelöscht.

## Einbinden

```toml
rust-bausteine = { git = "https://github.com/DcBexter/rust-bausteine", tag = "vX.Y.Z", features = ["files"] }
```

```rust
use rust_bausteine::files::{self, Go, Place, Way};

let sum = files::measure(folder, &stop); // Dateien, Ordner, Bytes, Platz auf dem Laufwerk, neueste Änderung

files::walk(folder, &|entry| {
    if entry.is_folder && entry.name == "node_modules" { Go::Over } else { Go::Into }
});

let place = Place::open(folder)?; // lehnt Laufwerke, Verknüpfungen und geschützte Ordner ab
let gone = files::remove(&place, &|entry| entry.is_folder || is_log(entry), Way::ForGood, &stop);
for skip in &gone.skipped {
    println!("{} blieb: {:?}", skip.path.display(), skip.why);
}
```

`measure`, `walk` und `remove` arbeiten mit mehreren Threads, sobald es sich lohnt. `stop` beendet sie vorzeitig.

## Messen und durchsuchen

- **Verknüpfungen** meldet `walk` mit `is_link` und geht nicht hinein. Dazu zählen Junctions und Ordner, in die ein anderes Laufwerk eingehängt ist: Gezählt wird immer nur ein Laufwerk.
- **Cloud-Dateien** (OneDrive und Ähnliche) tragen `is_cloud`. Gezählt wird, was sie auf dem Rechner wirklich belegen. Ordner, deren Inhalt nur in der Cloud liegt, werden nicht betreten.
- **Eine Datei mit mehreren Namen** (Hardlink) zählt ihre Bytes einmal, unter Linux und auf eigenen NTFS-Laufwerken. Für eigene Summen über `walk` gibt es dafür `HardLinks`.
- **Was sich nicht lesen lässt**, steht in `denied` und fehlt nicht einfach.
- `tree::build` liefert den ganzen Ordner als Baum mit Summen, `drives` alle Laufwerke mit ihrer Art, ohne auf Netzlaufwerke zu warten.

## Löschen

- **Wo:** `Place::open` lehnt `..`, Laufwerke, Verknüpfungen und die Ordner des Systems und des Benutzers ab. Welche Ordner geschützt sind, kann das Programm mit `Place::open_if` auch selbst entscheiden. Es bekommt dort den wirklichen Ort, den auch `real` nennt, vom System am geöffneten Ordner erfragt.
- **Was:** `which` wird zu jeder Datei und jedem Ordner gefragt, zu Dateien direkt vor dem Löschen noch einmal. Ordner gehen nur, wenn sie dann leer sind. `flat` lässt Unterordner ganz aus, `remove_empty` entfernt am Ende den Ordner selbst.
- **Was bleibt:** schreibgeschützte und benutzte Dateien, Verknüpfungen und alles aus der Cloud. Nichts wird erzwungen, alles steht mit Grund in `skipped`. Nicht erwähnt wird, was ohnehin schon weg ist, und Ordner, die nicht leer sind.
- **Wie viel:** `bytes` zählt, was wirklich frei wird. Hat eine Datei noch einen Namen an anderer Stelle, belegt sie ihren Platz weiter.
- **Endgültig (`Way::ForGood`):** Jede Datei wird über den geöffneten Ordner erreicht, in dem sie liegt. Tauscht jemand unterwegs einen Ordner gegen eine Verknüpfung, führt das nirgendwohin.
- **Papierkorb (`Way::Bin`):** Die Systeme nehmen dafür nur einen Pfad an. Direkt davor wird an der geöffneten Datei geprüft, dass sie noch genau dort liegt. Ein kleiner Moment dazwischen bleibt: Mit Adminrechten nur in Ordnern benutzen, in die sonst niemand schreiben kann. Wo es keinen Papierkorb gibt (Netzlaufwerke), bleibt die Datei liegen.

## Gut zu wissen

- **Dateisysteme:** geprüft auf NTFS, FAT32, exFAT und einer Windows-Freigabe, unter Linux auf ext4, FAT32 und tmpfs.
- **Lange Pfade:** unter Windows bis zu den 32.767 Zeichen des Systems. Was durch Verschieben noch tiefer liegt, kann kein Programm öffnen, es wird gemeldet. Unter Linux gibt es keine Grenze.
- **Linux:** ab Kernel 5.8. `remove` hält je Ebene einen Ordner offen und hebt dafür einmal die Grenze für offene Dateien des Programms auf das erlaubte Höchste an.
- **Tempo:** `cargo run -p files --release --example measure -- <Ordner>` misst einen Ordner, `--example remove_bench` vergleicht das Löschen mit `fs::remove_dir_all`.
- **Tests:** `FILES_TEST_PLACES` nennt Ordner auf weiteren Laufwerken, `FILES_SYSTEM_TESTS=1` prüft auch den echten Papierkorb und einen Cloud-Ordner. Beides setzt die CI.
