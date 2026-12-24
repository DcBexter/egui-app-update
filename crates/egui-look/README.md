# egui-look

Gemeinsames Aussehen für Programme mit egui: Farben, Schriften, Abstände und Bausteine, hell und dunkel, für Windows und Linux. Teil von [rust-bausteine](https://github.com/DcBexter/rust-bausteine). Welcher Abstand und welcher Baustein wofür gedacht ist, steht in [DESIGN.md](DESIGN.md).

![Alle Bausteine in hell und dunkel](bildschirm.png)

## Verwenden

Programme binden nur `rust-bausteine` ein, dieses Crate heißt dort `look`:

```rust
use rust_bausteine::look;

// einmal beim Start, bevor das erste Bild entsteht
look::set_up(&ctx, look::Density::Normal);
ctx.set_theme(conf.theme); // egui::ThemePreference: System, Light oder Dark

let answer = look::dialog(&ctx, "Umbenennen", 420.0, |ui| {
    look::field(ui, "Neuer Name", &mut name);
    look::buttons(ui, |ui| {
        let save = look::main_button(ui, "Umbenennen").clicked();
        save || look::button(ui, "Abbrechen").clicked()
    })
});
```

Dieser Test im Programm meldet Abstände und Farben, die nicht von hier kommen:

```rust
#[test]
fn look() {
    look::check::sources(concat!(env!("CARGO_MANIFEST_DIR"), "/src"));
}
```

Ausnahmen brauchen einen Grund, in derselben Zeile oder über der Anweisung: `// look: Farben des Bildes selbst`.

## Gut zu wissen

- **Nachschlagen:** `cargo run -p egui-look --example gallery` zeigt alle Bausteine, mit `--compact` oder `--large` in den anderen Dichten.
- **Schriften:** Unter Windows Segoe UI aus dem System, unter Linux die mitgelieferte Liberation Sans. Symbole kommen aus Phosphor (`look::icon`).
- **System hell oder dunkel:** Unter Linux fragt die Bibliothek beim Start das Portal des Desktops über `gdbus`. Antwortet es nicht, ist das Fenster hell.

---

[Lizenz von Liberation Sans](assets/LICENSE-LiberationSans.txt)
