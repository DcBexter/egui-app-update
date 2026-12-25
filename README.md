<!-- en: Shared building blocks for my Rust programs: updates, look, installer and release workflow -->
<h1 align="center"><img src="packaging/logo.png" alt="Rust-Bausteine" width="800"></h1>

<p align="center">
<a href="../../releases/latest"><img src="https://img.shields.io/github/v/release/DcBexter/rust-bausteine?label=Version" alt="Version"></a>
<a href="../../actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/DcBexter/rust-bausteine/ci.yml?branch=main&amp;label=Build" alt="Build"></a>
<a href="../../actions/workflows/github-code-scanning/codeql"><img src="https://img.shields.io/github/actions/workflow/status/DcBexter/rust-bausteine/github-code-scanning%2Fcodeql?label=Sicherheit" alt="Sicherheit"></a>
<a href="https://ko-fi.com/DcBexter"><img src="https://img.shields.io/badge/Ko--fi-unterst%C3%BCtzen-FF5E5B?logo=kofi&amp;logoColor=white" alt="Ko-fi"></a>
</p>

<p align="center"><b>Gemeinsame Bausteine für Rust-Programme mit egui</b><br>
Für Windows und Linux, ein Repo und eine Version für alles</p>

<p align="center"><img src="crates/egui-look/bildschirm.png" alt="Alle Bausteine für das Aussehen in hell und dunkel" width="800"></p>

Hier steht einmal, was sonst in jedem Programm von [DcBexter](https://dcbexter.github.io) einzeln gepflegt werden müsste. Ein Programm bindet nur dieses Repo ein und wählt, was es braucht.

## Bausteine

| Feature | Im Code | Was es macht |
| --- | --- | --- |
| `look` | `rust_bausteine::look` | [Aussehen: Farben, Schriften, Abstände und Bausteine](crates/egui-look/README.md) |
| `settings` | `rust_bausteine::settings` | [Einstellungen sicher laden und speichern](crates/app-settings/README.md) |
| `update` | `rust_bausteine::update` | [Updates, Zurückrollen und Über-Fenster](crates/egui-app-update/README.md) |
| `window` | `rust_bausteine::window` | [Fenster öffnen, auch ohne Grafiktreiber, mit passender Titelleiste](crates/egui-window/README.md) |
| `files` | `rust_bausteine::files` | [Ordner lesen, messen und sicher löschen](crates/files/README.md) |
| `space` | `rust_bausteine::space` | [Speicherplatz: Laufwerke einlesen, durchsuchen, Duplikate finden](crates/space/README.md) |
| `space-window` | `rust_bausteine::space_window` | [Ansicht dazu für egui, mit Kachelkarte](crates/space-window/README.md) |
| `space-terminal` | `rust_bausteine::space_terminal` | [Ansicht dazu für das Terminal](crates/space-terminal/README.md) |

Auch das Windows-Setup, die Linux-Pakete und der [Ablauf vom Prüfen bis zum Release](ablauf/README.md) kommen von hier.

## So geht’s

1. In der `Cargo.toml` des Programms eintragen, mit dem Tag der [neuesten Version](../../releases/latest) und den gewünschten Features:

   ```toml
   rust-bausteine = { git = "https://github.com/DcBexter/rust-bausteine", tag = "vX.Y.Z", features = ["look", "update"] }
   ```

2. Den Baustein verwenden, zum Beispiel `use rust_bausteine::update::Updater;`. Wie das geht, steht in der verlinkten Anleitung.

Ein neues Programm startet am einfachsten aus der [Vorlage](https://github.com/DcBexter/vorlage).

## Gut zu wissen

- **Neue Versionen:** Was sich geändert hat, steht in den [Neuerungen](NEUERUNGEN.md). Bei `0.3.1` nach `0.3.0` muss ein Programm nichts anpassen, bei `0.4.0` schon.
- **Fester Tag:** Eine neue Version hier ändert ein Programm erst, wenn es den Tag anhebt. So trifft ein Fehler nicht alle zugleich.
- **Für andere Projekte:** Die Lizenz erlaubt es. Aufbau und Texte richten sich aber nach den Programmen von DcBexter.

---

[MIT-Lizenz](LICENSE) · [Fehler melden](../../issues) · [Sicherheitslücke melden](SECURITY.md) · [Mitentwickeln](CONTRIBUTING.md) · [Programme](https://dcbexter.github.io)
