# app-settings

Einstellungen finden, laden und speichern, ohne dass dabei etwas verloren geht. Für alle Programme von [DcBexter](https://github.com/DcBexter) gleich, auch für solche ohne Fenster.

- **Beschädigte Datei:** Sie bleibt als `settings.damaged.json` liegen, das Programm beginnt mit einer neuen.
- **Gesperrte Datei:** Hält sie etwa ein Virenscanner fest, wird es kurz noch einmal versucht. Klappt es nicht, startet das Programm mit Standardwerten, überschreibt die Datei aber nicht. Beim nächsten Start sind die Einstellungen wieder da.
- **Absturz oder Stromausfall beim Speichern:** Die alte Datei bleibt ganz, solange das Programm im Ordner neue Dateien anlegen darf.

## Einbinden

```toml
rust-bausteine = { git = "https://github.com/DcBexter/rust-bausteine", tag = "vX.Y.Z", features = ["settings"] }
```

```rust
use rust_bausteine::settings::{self, Problem};

// %APPDATA%\Mein Tool, unter Linux ~/.config/mein-tool
let file = settings::folder("Mein Tool", "mein-tool").unwrap_or_default().join("settings.json");

let conf: Conf = match settings::load(&file) {
    Ok(found) => found.unwrap_or_default(), // None beim ersten Start
    Err(problem) => {
        // Problem::Damaged { kept } nennt die aufgehobene Datei, Problem::Unreadable den Fehler
        tell(problem.to_string());
        Conf::default()
    }
};

settings::save(&file, &conf)?;
```

**Eigenes Format statt JSON:** `load_with` und `write` schützen genauso. Die Funktion gibt `None` zurück, wenn der Inhalt beschädigt ist:

```rust
let text = settings::load_with(&file, |bytes| String::from_utf8(bytes.to_vec()).ok());
settings::write(&file, new_text.as_bytes())?;
```

## Gut zu wissen

- **Fehler beim Speichern zeigen:** Nach `Problem::Unreadable` lehnt `save` das Überschreiben ab. Wer den Fehler verschluckt, verschweigt, dass nichts gespeichert wird.
- **Speichern, wenn sich etwas ändert, nicht in jedem Bild:** Lässt sich die Datei auf Dauer nicht ersetzen, wartet `save` bis etwa eine Sekunde, bevor es den Fehler meldet.
- **Immer derselbe Pfad:** Dieser Schutz gilt für den Pfad, mit dem geladen wurde, relativ oder absolut. Über einen Link zur selben Datei greift er nicht.
- **Zweites Programm:** Wer die Datei eines anderen Programms nur mitliest, nimmt nicht `load`, denn das benennt eine beschädigte Datei um.
- **Neue Felder:** Mit `#[serde(default)]` an der Struktur lassen sich ältere Dateien weiter laden. Eine ältere Version überliest ein neues Feld und speichert ohne es. Kennt sie dagegen den Wert eines Feldes nicht, etwa eine neue Auswahl, gilt die Datei dort als beschädigt und wird aufgehoben.
- **Unter Linux** kann nur die Person selbst die Dateien lesen, auch die von `write`.
