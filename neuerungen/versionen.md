## Für Entwickler

- Ablauf: Mit `version = "0.0.0"` in `Cargo.toml` ergibt sich die Nummer aus den PR-Titeln, die Neuerungen kommen aus einzelnen Dateien im Ordner `neuerungen`. Umstellen: [Anleitung](https://github.com/DcBexter/rust-bausteine/blob/main/ablauf/README.md#nummer-und-neuerungen). Ein Release entsteht damit nur noch auf Zuruf. Programme mit einer Nummer von Hand laufen weiter wie bisher.
- Selbst gebaute Programme mit der Version `0.0.0` suchen beim Start nicht nach Updates.
