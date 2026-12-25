//! Zeigt alle Bausteine, links hell und rechts dunkel: `cargo run -p egui-look --example gallery`.
//! `--screenshot bild.png` speichert ein Bild und beendet das Programm, `--dialog` öffnet den Dialog,
//! `--compact` und `--large` ändern die Dichte.
use eframe::egui::{self, RichText, Theme, Ui};
use egui_look::{BandButton, Density, bold, icon, pal, step};
use std::path::PathBuf;

struct Gallery {
    shot: Option<PathBuf>,
    frames: u32,
    dialog: bool,
    dark_dialog: bool,
    density: Density,
    name: String,
    on: bool,
    choice: usize,
    percent: u8,
}

impl Gallery {
    fn marks(&mut self, ui: &mut Ui) {
        egui_look::menu_check(ui, &mut self.on, "Statusleiste", "F8");
        egui_look::menu_check(ui, &mut !self.on, "Werkzeugleiste", "");
        ui.separator();
        for (index, name) in ["Kompakt", "Normal", "Groß"].iter().enumerate() {
            if egui_look::menu_radio(ui, self.choice == index, name, "").clicked() {
                self.choice = index;
            }
        }
    }

    fn blocks(&mut self, ui: &mut Ui) {
        egui_look::menu_bar(ui, |ui| {
            for menu in ["Datei", "Bearbeiten", "Ansicht"] {
                egui_look::menu_button(ui, menu, |ui| {
                    let _ = ui.button("Öffnen …");
                    let _ = ui.button("Speichern");
                    ui.separator();
                    self.marks(ui);
                });
            }
            egui_look::bar_button(ui, "Version 1.2.0 ist da");
        });
        ui.add_space(step::S);
        ui.horizontal(|ui| {
            egui_look::band_group(ui, "Seiten", &mut |ui| {
                ui.add(BandButton::new(icon::NOTE_PENCIL, "Rechnung\nschreiben").selected(true));
                ui.add(BandButton::new(icon::ADDRESS_BOOK, "Empfänger").selected(false));
            });
            ui.separator();
            egui_look::band_group(ui, "Dateien", &mut |ui| {
                ui.add(BandButton::new(icon::TRASH, "Löschen").color(pal(ui).danger));
                ui.add_enabled(false, BandButton::new(icon::COPY, "Kopieren"));
            });
        });
        ui.add_space(step::S);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = step::XS;
            for (sign, name) in [
                (icon::FOLDER_OPEN, "Öffnen"),
                (icon::FLOPPY_DISK, "Speichern"),
                (icon::COPY, "Kopieren"),
                (icon::TRASH, "Löschen"),
                (icon::GEAR, "Einstellungen"),
            ] {
                egui_look::icon_button(ui, sign, name);
            }
        });
        ui.add_space(step::L);
        ui.heading("Überschrift");
        ui.label("Text in normaler Größe, für alles, was man lesen soll.");
        ui.label(RichText::new("Schwacher Text für Hinweise").color(pal(ui).weak));
        ui.hyperlink_to("Ein Link", "https://github.com/DcBexter/rust-bausteine");
        ui.add_space(step::L);
        egui_look::card(ui, |ui| {
            ui.label(RichText::new("Karte").font(bold(egui::TextStyle::Body.resolve(ui.style()).size)));
            egui_look::field(ui, "Name", &mut self.name);
            egui_look::row(ui, "Dichte", |ui| {
                let names = ["Kompakt", "Normal", "Groß"];
                let combo = egui::ComboBox::from_id_salt("choice").selected_text(names[self.choice]);
                let show = |ui: &mut Ui| {
                    for (index, name) in names.iter().enumerate() {
                        ui.selectable_value(&mut self.choice, index, *name);
                    }
                };
                combo.show_ui(ui, show).response
            });
            let quality = egui::Slider::new(&mut self.percent, 1..=100).suffix(" %");
            egui_look::row(ui, "Qualität", |ui| egui_look::slider(ui, quality));
            egui_look::row(ui, "", |ui| ui.checkbox(&mut self.on, "Beim Start nach Updates suchen"));
        });
        ui.add_space(step::L);
        // wie in einem Menü, hier immer offen
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            egui::containers::menu::menu_style(ui.style_mut());
            ui.spacing_mut().button_padding.x = step::S;
            ui.set_width(220.0);
            ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| self.marks(ui));
        });
        ui.add_space(step::L);
        for (color, sign, text) in [
            (pal(ui).good, icon::CHECK_CIRCLE, "Gespeichert"),
            (pal(ui).warn, icon::WARNING, "Die Datei wird überschrieben"),
            (pal(ui).danger, icon::X_CIRCLE, "Der Ordner fehlt"),
        ] {
            ui.label(RichText::new(format!("{sign}  {text}")).color(color));
        }
        egui_look::buttons(ui, |ui| {
            if egui_look::main_button(ui, "Dialog öffnen").clicked() {
                (self.dialog, self.dark_dialog) = (true, ui.visuals().dark_mode);
            }
            egui_look::danger_button(ui, "Löschen");
            egui_look::button(ui, "Abbrechen");
            ui.add_enabled_ui(false, |ui| egui_look::button(ui, "Gesperrt"));
        });
    }

    fn show_dialog(&mut self, ctx: &egui::Context) {
        ctx.set_theme(if self.dark_dialog { Theme::Dark } else { Theme::Light });
        let answer = egui_look::dialog(ctx, "Umbenennen", 420.0, |ui| {
            egui_look::field(ui, "Neuer Name", &mut self.name);
            egui_look::buttons(ui, |ui| {
                let save = egui_look::main_button(ui, "Umbenennen").clicked();
                egui_look::button(ui, "Abbrechen").clicked() || save
            })
        });
        self.dialog = !(answer.inner || answer.should_close());
    }

    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.shot.clone() else { return };
        self.frames += 1;
        // die ersten Bilder sind noch nicht fertig aufgebaut
        if self.frames == 30 {
            ctx.request_screenshot(move |img: std::sync::Arc<egui::ColorImage>| {
                let [w, h] = img.resolution();
                let saved =
                    image::save_buffer(&path, img.as_raw(), w as u32, h as u32, image::ExtendedColorType::Rgba8);
                std::process::exit(saved.is_err() as i32);
            });
        }
        ctx.request_repaint();
    }
}

impl eframe::App for Gallery {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.screenshot(&ctx);
        let half = ui.available_width() / 2.0;
        for (name, theme) in [("light", Theme::Light), ("dark", Theme::Dark)] {
            let style = ctx.style_of(theme);
            let frame = egui::Frame::new().fill(style.visuals.panel_fill).inner_margin(step::XL);
            let panel = egui::Panel::left(name).exact_size(half).resizable(false).show_separator_line(false);
            panel.frame(frame).show(ui, |ui| {
                ui.set_style(style);
                self.blocks(ui);
                ui.take_available_space();
            });
        }
        if self.dialog {
            self.show_dialog(&ctx);
        }
        let density = [Density::Compact, Density::Normal, Density::Large][self.choice];
        if density != self.density {
            self.density = density;
            egui_look::set_up(&ctx, density);
        }
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|arg| arg == name);
    let shot = args.iter().position(|arg| arg == "--screenshot").and_then(|at| args.get(at + 1)).map(PathBuf::from);
    let (choice, density) = match () {
        () if has("--compact") => (0, Density::Compact),
        () if has("--large") => (2, Density::Large),
        () => (1, Density::Normal),
    };
    let app = Gallery {
        shot,
        frames: 0,
        percent: 70,
        dialog: has("--dialog"),
        dark_dialog: has("--dark"),
        density,
        name: "Urlaub 2026".into(),
        on: true,
        choice,
    };
    let viewport = egui::ViewportBuilder::default().with_inner_size([1100.0, 920.0]);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let start = move |context: &eframe::CreationContext| {
        egui_look::set_up(&context.egui_ctx, density);
        Ok(Box::new(app) as Box<dyn eframe::App>)
    };
    eframe::run_native("egui-look", options, Box::new(start))
}
