# egui-app-update

Updates, Zurückrollen und Über-Fenster für Programme mit egui, für alle Programme von [DcBexter](https://github.com/DcBexter) gleich.

- **Suchen:** beim Start höchstens alle sechs Stunden und von Hand, mit den Neuerungen aller übersprungenen Versionen. Findet die Suche beim Start etwas Neues, geht das Fenster einmal je Version von selbst auf.
- **Installieren:** Datei aus dem GitHub-Release laden, SHA-256 vergleichen, Programmdatei austauschen oder deb/rpm installieren, neu starten
- **Mit dem Setup installiert (Windows):** Dann bringt das Setup aus dem Release die neue Version. Es übernimmt die Antworten vom letzten Mal und hält nur bei einer neuen Option an. Bei „für alle“ fragt Windows nach Administratorrechten.
- **Zurück:** Startet die neue Version nicht, kommt die vorige von selbst wieder, außer nach deb, rpm und einem Setup für alle. Jede frühere lässt sich im Fenster „Andere Version installieren“ wählen.
- **Stromausfall mitten im Austausch:** Trifft er genau den Moment zwischen den beiden Umbenennungen, liegt das bisherige Programm als `….alt` daneben und die neue Version als `….neu`. Ohne die Endung `.alt` startet es wieder.
- **Was ist neu:** die Neuerungen aller Versionen in einem großen Fenster, mit Link zu den Releases auf GitHub
- **Über-Fenster:** Logo, Version, Links, Lizenz und der Schalter für die Suche beim Start

## Einbinden

Mit festem Tag, damit ein Fehler hier nicht alle Programme zugleich trifft:

```toml
rust-bausteine = { git = "https://github.com/DcBexter/rust-bausteine", tag = "vX.Y.Z", features = ["update"] }
```

```rust
use rust_bausteine::update::{Event, Program, Updater};

const PROGRAM: Program = Program { name: "Mein Tool", /* … */ translate: tr };

let mut updater = Updater::new(PROGRAM);
updater.start(&ctx, &conf.update); // einmal nach dem Start

// in jedem Bild, nach allem anderen
match updater.show(&ctx, logo, &mut conf.update) {
    Some(Event::Save) => conf.store(),
    Some(Event::Install(version)) => {
        // erst Änderungen sichern, dann:
        conf.store();
        updater.install(&ctx, version);
    }
    None => {}
}
```

`button` zeichnet den blauen Knopf „Version … ist da“, sobald es eine neue Version gibt. Das Fenster dazu kann nach `start` auch von selbst aufgehen. Darf das Programm gerade nicht ersetzt werden, muss es deshalb `Event::Install` ablehnen, nicht nur den Knopf sperren. `open_about`, `look`, `list_versions` und `whats_new` gehören an Menüpunkte. Solange `is_open` gilt, sind Tasten nicht für das Programm. Schließt sich das Fenster nach einem Update, gilt `replaced`: Dann nicht mehr nachfragen. Alle Felder von `Program` sind in [src/lib.rs](src/lib.rs) beschrieben.

**Texte:** `translate` bekommt die englischen Texte aus `TEXTS`. Dort steht auch die deutsche Fassung:

```rust
TEXTS.iter().find(|text| text.0 == english).map_or(english, |text| text.1)
```

**Zweites Programm:** Liegt eines aus `companions` neben dem Programm, werden beide zusammen getauscht, und beide kommen zurück, wenn es nicht klappt. Hält etwas die Dateien dabei länger fest, kann das zweite schon die neue Version sein oder nur noch als `….alt` daliegen. Fehlt es, nennt die Meldung es. Die nächste Installation bringt beide wieder auf denselben Stand. Ein Programm für das Terminal setzt `terminal` und ruft `find_newer_version`, `install` und `clean_up` selbst auf.

**Mehr als eine Programmdatei:** Ein MSI oder ein ganzer Ordner geht über `special`. Suchen, Laden und Prüfen bleiben gleich, das Einsetzen und Starten übernimmt das Programm.

## Regeln für Releases

- Die Tags heißen `v1.2.3`. Andere, etwa `v1.2.3-beta`, werden nicht als neu angeboten. Wer eine davon benutzt, bekommt danach die fertige `v1.2.3`.
- **Dateinamen nie ändern:** Veröffentlichte Versionen suchen genau danach. `{version}` im Namen steht für die Version.
- Neuerungen stehen unter `## Neu in 1.2.3` und `## New in 1.2.3`. Ohne diese Überschriften erscheint der ganze Text bis „Herunterladen“ oder „What's Changed“.
