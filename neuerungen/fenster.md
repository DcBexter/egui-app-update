## Für Entwickler

- Neues Feature `window`: `rust_bausteine::window::run` öffnet das Fenster in OpenGL und in Windows ohne Grafiktreiber in DirectX 12. Die Titelleiste behält in Windows die Farbe des Programms, auch in weiteren Fenstern und nach einer Änderung in den Windows-Einstellungen. Beim Programm bleibt `eframe` mit `default-features = false`, `wgpu` und `winit` entfallen.
