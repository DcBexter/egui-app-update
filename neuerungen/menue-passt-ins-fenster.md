## Für Entwickler

- `look::menu_button` und `look::context_menu` ersetzen `ui.menu_button` und `response.context_menu`: Ein Menü, das nicht ins Fenster passt, lässt die Menüleiste frei und rollt bis zum letzten Eintrag. Für ein eigenes `egui::Popup::menu` gibt es `look::menu_rows`. Programme müssen ihre Aufrufe umstellen, sonst ändert sich dort nichts.
