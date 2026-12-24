# rust-bausteine

Gemeinsame Bausteine für die Rust-Programme von [DcBexter](https://github.com/DcBexter). Ein Programm bindet dieses eine Repo ein und wählt über `features`, was es braucht:

```toml
rust-bausteine = { git = "https://github.com/DcBexter/rust-bausteine", tag = "v0.3.1", features = ["look", "update"] }
```

| Feature | Im Code | Was es macht |
| --- | --- | --- |
| `look` | `rust_bausteine::look` | [Aussehen: Farben, Schriften, Abstände und Bausteine](crates/egui-look/README.md) |
| `update` | `rust_bausteine::update` | [Updates, Zurückrollen und Über-Fenster](crates/egui-app-update/README.md) |

## Neuer Baustein

1. Crate unter `crates/<name>` anlegen, Version und Lizenz aus dem Workspace (`version.workspace = true`).
2. In `crates/rust-bausteine` als Feature aufnehmen und in der Tabelle oben eintragen.

## Neue Version

Ein Tag gilt für alles in diesem Repo.

- **0.2.1:** Nichts an der Schnittstelle ändert sich. Diese Versionen kommen von selbst in alle Programme.
- **0.3.0:** Programme müssen angepasst werden.

1. `version` in der `Cargo.toml` anheben, `cargo update --workspace` ausführen.
2. In [NEUERUNGEN.md](NEUERUNGEN.md) oben eintragen, was sich ändert. Unter „Neu in“ und „New in“ steht nur, was jemand beim Benutzen eines Programms merkt, denn der Text landet in dessen Neuerungen. Alles andere kommt unter „Für Entwickler“.
3. Nach dem Merge den Commit mit `v` und der Version markieren. Sind die Tests unter Windows und Ubuntu grün, entsteht das Release von selbst.
