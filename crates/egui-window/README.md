# egui-window

Öffnet das Fenster eines Programms mit egui. Teil von [rust-bausteine](https://github.com/DcBexter/rust-bausteine).

- **Titelleiste in Windows:** Sie hat in allen Fenstern die Farbe des Programms, vom ersten Bild an und auch nach einer Änderung in den Windows-Einstellungen. Steht das Programm auf „System“, folgt sie Windows.
- **Ohne Grafiktreiber:** Reicht OpenGL in Windows nicht, zeichnet das Programm mit DirectX 12, zur Not in Software.
- **Features an einer Stelle:** Was eframe, wgpu und winit dafür brauchen, bringt dieses Crate mit, auch die Titelleiste unter GNOME mit Wayland.

## Einbinden

```toml
eframe = { version = "0.38.1", default-features = false }
rust-bausteine = { git = "https://github.com/DcBexter/rust-bausteine", tag = "vX.Y.Z", features = ["window"] }
```

```rust
use rust_bausteine::window;

fn main() -> eframe::Result {
    let viewport = egui::ViewportBuilder::default().with_inner_size([800.0, 600.0]).with_app_id("mein-tool");
    window::run(
        "Mein Tool",
        || eframe::NativeOptions { viewport: viewport.clone(), ..Default::default() },
        Box::new(|cc| {
            cc.egui_ctx.set_theme(conf.theme); // schon hier, dann stimmt die Titelleiste von Anfang an
            Ok(Box::new(App::new(&cc.egui_ctx)))
        }),
    )
}
```

## Gut zu wissen

- **Optionen als Funktion:** Der zweite Versuch mit DirectX fragt sie noch einmal ab. `renderer` darin hat keine Wirkung.
- **Fehler:** `run` gibt ihn nur zurück. Ohne Konsole muss das Programm ihn selbst zeigen.
- **Weitere Features von eframe**, etwa `persistence`, trägt das Programm bei sich ein.
