# Entwickeln

Rust kommt über [rustup](https://rustup.rs), die Version steht in `rust-toolchain.toml`.

```
cargo test           # Tests
cargo fmt
cargo clippy --all-targets -- -D warnings
```

Unter Linux und Windows laufen dieselben Prüfungen bei jedem PR und Push auf `main` (`.github/workflows/ci.yml`).

## Neuer Baustein

1. Crate unter `crates/<name>` anlegen, Version und Lizenz aus dem Workspace (`version.workspace = true`).
2. In `crates/rust-bausteine` als Feature aufnehmen und in der Tabelle der [README](README.md) eintragen.

## Neue Version

Ein Tag gilt für alles in diesem Repo.

- **0.2.1:** Nichts an der Schnittstelle ändert sich. Diese Versionen kommen von selbst in alle Programme.
- **0.3.0:** Programme müssen angepasst werden.

1. `version` in der `Cargo.toml` anheben, `cargo update --workspace` ausführen, den Tag in den Anleitungen anpassen.
2. In [NEUERUNGEN.md](NEUERUNGEN.md) oben eintragen, was sich ändert. Unter „Neu in“ und „New in“ steht nur, was jemand beim Benutzen eines Programms merkt, denn der Text landet in dessen Neuerungen. Alles andere kommt unter „Für Entwickler“.
3. Nach dem Merge den Commit mit `v` und der Version markieren. Sind die Tests unter Windows und Ubuntu grün, entsteht das Release von selbst.

## Bilder

Banner und Symbol in `packaging` sind mit einer KI erzeugt, der Schriftzug ist danach eingesetzt.
