# Entwickeln

Rust kommt über [rustup](https://rustup.rs), die Version steht in `rust-toolchain.toml`.

```
cargo test           # Tests
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo clippy -p rust-bausteine --all-features -- -D warnings
```

Wer in `ablauf` etwas ändert, startet dazu `python ablauf/test_version.py`, `python ablauf/test_neuerungen.py` und `pwsh ablauf/test_sonar.ps1`. Die Linux-Pakete prüft `sh ablauf/test_linux.sh` (unter Linux, mit Docker und rpm), sonst macht es die CI.

Unter Linux und Windows laufen dieselben Prüfungen bei jedem PR und Push auf `main`, bei reinen Textänderungen nur im PR (`.github/workflows/ci.yml`).

## Neuer Baustein

1. Crate unter `crates/<name>` anlegen, Version und Lizenz aus dem Workspace (`version.workspace = true`).
2. In `crates/rust-bausteine` als Feature aufnehmen und in der Tabelle der [README](README.md) eintragen.

## Neue Version

Änderungen sammeln sich auf `main`. Ein Release entsteht nur auf Zuruf, dabei vergibt der Ablauf die Nummer und den Tag:

```
gh workflow run release.yml -f veroeffentlichen=true
```

Was für die Nummer und die Neuerungen in den PR gehört, steht in [AGENTS.md](AGENTS.md) und gilt für alle.

Ein Tag gilt für alles in diesem Repo:

- **`feat:`, `fix:` und `perf:`** erhöhen die letzte Zahl. Diese Versionen kommen von selbst in alle Programme.
- **`feat!:` und `fix!:`** erhöhen die mittlere. Programme müssen angepasst werden.

Die Texte unter „Neu“ und „New“ landen in den Neuerungen der Programme. Nach dem Release nimmt der Ablauf sie in [NEUERUNGEN.md](NEUERUNGEN.md) auf und löscht die einzelnen Dateien.

## Bilder

Banner und Symbol in `packaging` sind mit einer KI erzeugt, der Schriftzug ist danach eingesetzt.
