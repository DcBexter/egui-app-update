# files

Ordner messen, durchsuchen und sicher löschen, unter Windows und Linux. Verknüpfungen werden nie verfolgt. Platzhalter von Cloud-Programmen unter Windows (OneDrive und Ähnliche) werden nie heruntergeladen und nie gelöscht.

## Einbinden

```toml
rust-bausteine = { git = "https://github.com/DcBexter/rust-bausteine", tag = "vX.Y.Z", features = ["files"] }
```

```rust
use rust_bausteine::files::{self, Entry, Go, Place, Way};

let sum = files::measure(folder, &stop); // Dateien, Ordner, Bytes, Platz auf dem Laufwerk, neueste Änderung

files::walk(folder, &|entry| {
    if entry.is_folder && entry.name == "node_modules" { Go::Over } else { Go::Into }
});

let place = Place::open_if(folder, &|real| may_go(real))?; // welche Orte erlaubt sind, entscheidet das Programm
let old = |entry: &Entry| entry.touched() < a_week_ago;
let gone = files::remove(&place, &|entry| entry.is_folder || is_log(entry) && old(entry), Way::ForGood, &stop);
for skip in &gone.skipped {
    println!("{} blieb: {:?}", skip.path.display(), skip.why);
}
```

`measure`, `walk` und `remove` arbeiten mit mehreren Threads, sobald es sich lohnt. `stop` beendet sie vorzeitig.

Ein Ordner geht auch als Ganzes in den Papierkorb, wenn alles darin gehen darf. Sonst passiert nichts, und das Programm bekommt den Ort zurück:

```rust
match Place::open_if(folder, &may_go)?.into_bin(&which, &stop) {
    Ok(gone) => println!("{} Dateien, ein Eintrag im Papierkorb", gone.files),
    Err(stays) => drop(files::remove(&stays.place, &which, Way::Bin, &stop)), // wie bisher einzeln, Grund in `stays.why`
}
```

## Threads

Alle Aufrufe im Programm teilen sich höchstens 23 Threads. Sie entstehen beim ersten Bedarf, bleiben und schlafen, solange nichts zu tun ist. Der aufrufende Thread arbeitet immer selbst mit und wartet nie auf einen freien. Deshalb kann `each` oder `which` selbst wieder etwas aus diesem Baustein aufrufen, und mehrere Aufrufe stören sich nicht. Eine Panik darin erreicht den Aufrufer, die Threads arbeiten weiter. Der Papierkorb von Windows hat zwei eigene Threads.

`map(&liste, &|eintrag| …)` verteilt eigene Arbeit auf dieselben Threads und liefert die Antworten in der Reihenfolge der Liste. Die Einträge dürfen nicht aufeinander warten.

## Messen und durchsuchen

- **Verknüpfungen** meldet `walk` mit `is_link` und geht nicht hinein. Dazu zählen Junctions und Ordner, in die ein anderes Laufwerk eingehängt ist: Gezählt wird immer nur ein Laufwerk.
- **Cloud-Dateien** tragen `is_cloud`, wenn Windows sie als Platzhalter oder ausgelagert kennzeichnet. Gezählt wird, was sie auf dem Rechner wirklich belegen. Ordner, deren Inhalt nur in der Cloud liegt, werden nicht betreten. **Gespiegelte Ordner sind nicht zu erkennen:** Wer normale Dateien abgleicht (Dropbox, Nextcloud ohne virtuelle Dateien, unter Linux alle), löscht sie danach auf jedem Gerät. Solche Ordner muss das Programm selbst ausnehmen.
- **Alter:** `touched()` ist die jüngste bekannte Zeit, also geschrieben, angelegt oder verschoben. Regeln wie „älter als ein Tag“ brauchen diese: Entpackte und kopierte Dateien bringen in `modified` die Zeit des Originals mit. Ist keine Zeit bekannt, gilt die Datei als neu.
- **Sockets, Pipes, Geräte** und Arten, die nur ein anderes Programm kennt, meldet `special()`. Sie werden nicht gezählt und nie gelöscht.
- **Eine Datei mit mehreren Namen** (Hardlink) zählt ihre Bytes einmal, auf NTFS, ReFS, Freigaben und unter Linux. Für eigene Summen über `walk` gibt es dafür `HardLinks`.
- **Was sich nicht lesen lässt**, steht in `denied` und fehlt nicht einfach. Auch ein Ordner, den es nicht gibt, zählt dort als einer.
- **Eigene Auswertung:** `walk_with` gibt jedem Thread einen eigenen Zustand und liefert am Ende alle. `number` und `within` sagen, welcher Eintrag in welchem Ordner liegt, `file`, welche Namen zu derselben Datei gehören. Hat das Programm unter Windows das Recht für Sicherungen eingeschaltet, liest `walk_with` auch gesperrte Ordner. `remove` tut das nie: Was gesperrt ist, bleibt liegen und steht in `skipped`.
- `tree::build` liefert den ganzen Ordner als Baum mit Summen, `drives` alle Laufwerke mit ihrer Art, ohne auf Netzlaufwerke zu warten.

## Löschen

- **Wo:** `Place::open_if` bekommt vom Programm gesagt, ob ein Ort erlaubt ist. Es nennt ihm den wirklichen Ort, vom System am geöffneten Ordner erfragt, den auch `real` liefert. Der Baustein kennt keine Ordner des Systems oder des Benutzers. Abgelehnt werden immer `..`, Verknüpfungen und ganze Laufwerke, auch in einem Ordner eingehängte. Für Dateien direkt auf einem Laufwerk gibt es `open_flat_if`: Es nimmt auch dessen Wurzel an, `remove` geht dort aber in keinen Unterordner.
- **Was:** `which` wird zu jeder Datei und jedem Ordner gefragt, zu Dateien direkt vor dem Löschen noch einmal. `last()` kennzeichnet die letzte Frage, zum Beispiel für eine Anzeige des Fortschritts. Ordner gehen nur, wenn sie dann leer sind. `flat` lässt Unterordner ganz aus, `remove_empty` entfernt am Ende den Ordner selbst.
- **Verknüpfungen** gehen selbst, wenn `which` sie annimmt, nie ihr Ziel. Eingehängte Laufwerke bleiben immer.
- **Schreibgeschütztes** geht mit, wenn `which` es annimmt. `readonly()` sagt es vorher.
- **Was bleibt:** Cloud-Dateien, `special()` und unter Windows, was ein Programm offen hat, ohne das Löschen zu erlauben, und Programme, die gerade laufen. Es steht mit Grund in `skipped`. Nicht erwähnt wird, was ohnehin schon weg ist, und Ordner, die nicht leer sind.
- **Offene Dateien können gehen:** unter Linux immer, unter Windows, wenn das andere Programm es erlaubt. Viele tun das, zum Beispiel alle in Rust, die nichts anderes festlegen. Ein gelöschtes `-wal` neben einer offenen SQLite-Datenbank kann sie beschädigen. Das Programm muss vorher selbst prüfen, was läuft.
- **Wie viel:** `bytes` ist die Größe der Dateien, `on_disk` der Platz, den sie belegt haben. Hat eine Datei noch einen Namen an anderer Stelle, zählt sie nicht. Im Papierkorb belegt alles seinen Platz weiter, bis er geleert wird.
- **Endgültig (`Way::ForGood`):** Jede Datei wird über den geöffneten Ordner erreicht, in dem sie liegt. Tauscht jemand unterwegs einen Ordner gegen eine Verknüpfung, führt das nirgendwohin.
- **Papierkorb (`Way::Bin`) unter Windows:** Die Shell nimmt nur einen Pfad an. Die geprüfte Datei bleibt dabei geöffnet, so lange lässt Windows keinen Ordner auf dem Weg zu ihr verschieben. Wer im selben Ordner schreiben darf, könnte nur noch genau diese eine Datei austauschen. Deshalb wird danach geprüft, ob die geprüfte Datei im Papierkorb liegt. Wenn nicht, geht die andere an ihren Platz zurück, wie unter Linux, und der Fund steht in `skipped`. Was nicht in den Papierkorb passt oder wo es keinen gibt (Freigaben), bleibt liegen.
- **Papierkorb unter Linux:** nach freedesktop.org, über die geöffneten Ordner: im Profil, wenn er auf demselben Laufwerk liegt, sonst `.Trash/<uid>` oder `.Trash-<uid>` an dessen Wurzel, nur als echter Ordner des Benutzers. Kopiert wird nie. Geht beides nicht, bleibt die Datei liegen.

- **Ganze Ordner in den Papierkorb (`into_bin`):** ein Zug und ein Eintrag, samt leeren Ordnern und Verknüpfungen (nur sie selbst). `remove` legt dagegen jede Datei einzeln hinein, und Verknüpfungen und leere Ordner sind danach weg. `which` wird vorher zu jedem Eintrag einmal gefragt, `last()` ist dabei nie gesetzt. Lehnt es einen ab, oder würde `remove` einen liegen lassen (Cloud, Sockets, eingehängte Laufwerke, Gesperrtes), bleibt alles, wie es ist. Ebenso, wenn der Papierkorb den Ordner nicht nimmt. Endgültig gelöscht wird nie. Was ein Programm nach der Frage noch hineinlegt, geht mit in den Papierkorb. Der Ordner bleibt dabei geöffnet und wird danach verglichen wie eine einzelne Datei: Tauscht ihn jemand gegen eine Verknüpfung, bleiben beide. Lange Pfade in dem Ordner stören auch unter Windows nicht, nur sein eigener darf nicht länger als 259 Zeichen sein.

## Gut zu wissen

- **Dateisysteme:** geprüft auf NTFS, ReFS, FAT32, exFAT und einer Windows-Freigabe, unter Linux auf ext4, FAT32 und tmpfs.
- **Papierkorb und lange Pfade:** Windows nimmt nur Dateien in den Papierkorb, deren Pfad höchstens 259 Zeichen hat. Längere bleiben liegen und stehen in `skipped`. Endgültig löschen lassen sie sich.
- **Sehr lange Pfade:** Windows kennt nur Pfade bis 32.767 Zeichen. Durch Verschieben kann etwas tiefer liegen. Auf NTFS wird es trotzdem gezählt. Der erste Ordner jenseits der Grenze lässt sich aber nicht löschen, ebenso wenig Dateien direkt daneben. Sie bleiben mit allen Ordnern darüber an ihrem Platz und stehen als `Why::Failed` in `skipped`. Was in dem Ordner liegt, geht trotzdem, wenn `which` es annimmt. Wer den Rest loswerden will, verschiebt den Ordner an einen kürzeren Pfad und löscht noch einmal. Auf anderen Laufwerken bleibt alles, was tiefer liegt, und wird gemeldet. Ebenso, was auf den letzten rund 25 Zeichen vor der Grenze endet, wenn ein Treiber dort den Zugriff ablehnt.
- **Linux:** ab Kernel 5.8. Je Ebene bleibt ein Ordner offen. Dafür steigt die Grenze für offene Dateien des Programms, solange gelesen oder gelöscht wird, und geht danach zurück. Programme, die in dieser Zeit gestartet werden, erben sie.
- **Tempo:** `cargo run -p files --release --example measure -- <Ordner>` misst einen Ordner, `--example remove_bench` vergleicht das Löschen mit `fs::remove_dir_all`.
- **Tests:** `FILES_TEST_PLACES` nennt Ordner auf weiteren Laufwerken, `FILES_SYSTEM_TESTS=1` prüft auch den echten Papierkorb und einen Cloud-Ordner. Beides setzt die CI.
