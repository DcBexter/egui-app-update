//! Zeigt die Ansicht mit erfundenen Daten: `cargo run -p space-window --example space`. Gelöscht wird dabei nichts, und
//! vom Computer wird nichts gelesen. Mit `--real` zeigt sie die echten Laufwerke, löscht aber auch dann nichts.
//!
//! Für Bilder: `--screenshot <datei>` speichert eines und beendet das Programm, dazu `--dark`, `--lang en`,
//! `--size 1060x640` und `--view drives|folders|files|dups|question|message`. `--click 1036x23` klickt vorher an diese
//! Stelle, `--menu 300x200` mit der rechten Taste. `--read <ordner>` liest wirklich ein.
use eframe::egui::{self, ThemePreference, vec2};
use egui_look::{Density, step};
use space::dups::Group;
use space::scan::{Drive, Found};
use space::tree::{Builder, CLOUD, DENIED, HIDDEN, JUNCTION, Kind, Tree, native};
use space::{Action, Left, Mark, Outcome, Way, text};
use space_window::{Tab, View};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const MB: u64 = 1 << 20;
/// 2026-12-20
const NOW: u32 = 1_797_768_000;
const DAY: u32 = 86_400;

fn top() -> &'static str {
    if cfg!(windows) { "C:\\" } else { "/" }
}

fn home() -> PathBuf {
    if cfg!(windows) { "C:\\Users\\Alex".into() } else { "/home/alex".into() }
}

/// Puts so many files into a folder, the larger the earlier.
fn fill(b: &mut Builder, folder: u32, name: &str, ending: &str, many: u32, largest: u64) -> Vec<u32> {
    let one = |i: u32| {
        let size = largest * 10 / (10 + i as u64 * 3) + (i as u64 * 7919) % 4096;
        b.add(folder, &format!("{name}{}.{ending}", 1000 + i * 7), Kind::File(size), NOW - (i * 37 % 900) * DAY)
    };
    (0..many).map(one).collect()
}

/// The folders made so far, by their paths.
#[derive(Default)]
struct Folders(HashMap<String, u32>);

impl Folders {
    fn get(&mut self, b: &mut Builder, path: &str) -> u32 {
        let mut at = 0;
        for (end, _) in path.match_indices('/').chain([(path.len(), "")]) {
            let name = path[..end].rsplit('/').next().unwrap_or_default();
            at = *self
                .0
                .entry(path[..end].to_string())
                .or_insert_with(|| b.add(at, name, Kind::Folder, NOW - 400 * DAY));
        }
        at
    }
}

fn invented() -> Tree {
    let mut b = Builder::new(top());
    let mut all = Folders::default();
    let win = cfg!(windows);
    let system = if win { "Windows" } else { "usr" };
    for (name, ending, many, size) in [
        (if win { "System32" } else { "lib" }, if win { "dll" } else { "so" }, 900, 38 * MB),
        (if win { "WinSxS" } else { "share" }, if win { "manifest" } else { "mo" }, 700, 22 * MB),
        ("Fonts", "ttf", 260, 9 * MB),
    ] {
        let f = all.get(&mut b, &format!("{system}/{name}"));
        fill(&mut b, f, "teil", ending, many, size);
    }
    let programs = if win { "Program Files" } else { "opt" };
    for (name, many, size) in [("Musikbox", 60, 410 * MB), ("Bildwerk", 140, 230 * MB), ("Schachuhr", 12, 90 * MB)] {
        let f = all.get(&mut b, &format!("{programs}/{name}"));
        fill(&mut b, f, "paket", "bin", many, size);
    }
    let alex = home().strip_prefix(top()).unwrap().to_string_lossy().replace('\\', "/");
    let mut mine = |b: &mut Builder, path: &str| all.get(b, &format!("{alex}/{path}"));
    let videos = mine(&mut b, "Videos");
    let sommer = mine(&mut b, "Videos/Sommer 2026");
    fill(&mut b, sommer, "GX01", "mp4", 34, 3900 * MB);
    fill(&mut b, videos, "Mitschnitt ", "mkv", 9, 2300 * MB);
    let pictures = if win { "Pictures" } else { "Bilder" };
    let bilder = mine(&mut b, pictures);
    b.flag(bilder, CLOUD);
    for (name, many) in [("2024 Norwegen", 420), ("2025 Garten", 260), ("2026 Hochzeit", 610)] {
        let f = mine(&mut b, &format!("{pictures}/{name}"));
        let mut ids = fill(&mut b, f, "IMG_", "jpg", many, 14 * MB);
        ids.extend(fill(&mut b, f, "IMG_", "cr3", many / 4, 41 * MB));
        ids.into_iter().chain([f]).for_each(|id| b.flag(id, CLOUD));
    }
    let downloads = mine(&mut b, "Downloads");
    for (name, size) in [
        ("ubuntu-26.04-desktop-amd64.iso", 5900),
        ("Bildwerk-Setup-14.2.exe", 640),
        ("Handbuch Kamera.pdf", 88),
        ("Fotos von Oma.zip", 2100),
        ("Fotos von Oma (1).zip", 2100),
        ("Steuer 2025.zip", 31),
    ] {
        b.add(downloads, name, Kind::File(size * MB), NOW - (size as u32 % 200) * DAY);
    }
    let copy = mine(&mut b, "Videos/Kopie");
    b.add(copy, "Fotos von Oma.zip", Kind::File(2100 * MB), NOW - 300 * DAY);
    let target = mine(&mut b, "Projekte/wetterstation/target/debug");
    fill(&mut b, target, "libwetter-", "rlib", 320, 96 * MB);
    fill(&mut b, target, "wetter-", "pdb", 60, 180 * MB);
    let src = mine(&mut b, "Projekte/wetterstation/src");
    fill(&mut b, src, "modul", "rs", 24, MB / 20);
    let cache = mine(&mut b, if win { "AppData/Local/npm-cache" } else { ".cache/npm" });
    fill(&mut b, cache, "content-", "tgz", 800, 12 * MB);
    let temp = mine(&mut b, if win { "AppData/Local/Temp" } else { ".cache/temp" });
    fill(&mut b, temp, "tmp", "tmp", 340, 60 * MB);
    let locked = all.get(&mut b, if win { "System Volume Information" } else { "lost+found" });
    b.flag(locked, DENIED | HIDDEN);
    let link = all.get(&mut b, if win { "Dokumente und Einstellungen" } else { "medien" });
    b.flag(link, JUNCTION | HIDDEN);
    if win {
        let page = b.add(0, "pagefile.sys", Kind::File(8192 * MB), NOW);
        b.flag(page, HIDDEN);
    }
    b.build()
}

fn drives() -> Vec<Drive> {
    let one = |path: &str, label: &str, system: &str, total: u64, free: u64, local| Drive {
        path: path.into(),
        label: label.into(),
        system: system.into(),
        total: total << 30,
        free: free << 30,
        local,
    };
    if cfg!(windows) {
        vec![
            one("C:\\", "System", "NTFS", 476, 41, true),
            one("D:\\", "Archiv", "NTFS", 1863, 902, true),
            one("E:\\", "Kamera", "exFAT", 119, 97, true),
            one("Z:\\", "NAS", "NTFS", 7452, 2210, false),
        ]
    } else {
        vec![
            one("/", "System", "ext4", 476, 41, true),
            one("/mnt/archiv", "Archiv", "btrfs", 1863, 902, true),
            one("/mnt/nas", "", "nfs4", 7452, 2210, false),
        ]
    }
}

fn marks() -> Vec<Mark> {
    let safe = text::t("Kann gefahrlos weg", "Can go safely");
    let inside =
        if cfg!(windows) { ["AppData/Local/npm-cache", "AppData/Local/Temp"] } else { [".cache/npm", ".cache/temp"] };
    let places = [("Projekte/wetterstation/target", 3400 * MB), (inside[0], 227 * MB), (inside[1], 610 * MB)];
    let mark = |(id, (path, bytes)): (usize, (&str, u64))| Mark {
        path: home().join(native(path)),
        text: safe.into(),
        bytes,
        id: id as u64,
    };
    places.into_iter().enumerate().map(mark).collect()
}

/// What Windows or Linux needs stays, as in a real program.
fn stays(tree: &Tree, ids: &[u32]) -> Vec<Option<String>> {
    let needed =
        |i: u32| tree.up(i).any(|a| matches!(&*tree.name(a), "Windows" | "usr" | "pagefile.sys")) || i == tree.root;
    let why = || text::t("Das braucht das System.", "The system needs this.").to_string();
    ids.iter().map(|&i| needed(i).then(why)).collect()
}

struct Example {
    view: View,
    shot: Option<PathBuf>,
    frames: u32,
    look: String,
    said: String,
    click: Option<(egui::Pos2, egui::PointerButton)>,
}

impl Example {
    /// Brings the view to what the picture is to show, one step per frame.
    fn pose(&mut self) {
        let find = |view: &View, path: PathBuf| view.session.tree().and_then(|t| t.find(&[path])[0]);
        match (&*self.look, self.frames) {
            ("drives", _) => {}
            (_, 1) if self.view.session.tree().is_none() => self.view.session.read(top().as_ref()),
            ("folders", 5) => self.view.go_to(&home().join("Videos").join("Sommer 2026")),
            ("folders", 8) => self.view.go_to(&home().join(marks()[0].path.strip_prefix(home()).unwrap())),
            ("files", 5) => self.view.tab = Tab::Files,
            ("dups", 5) => {
                let name = |p: &str| home().join(native(p));
                let paths = [
                    "Downloads/Fotos von Oma.zip",
                    "Downloads/Fotos von Oma (1).zip",
                    "Videos/Kopie/Fotos von Oma.zip",
                ];
                let ids: Vec<u32> = paths.iter().filter_map(|p| find(&self.view, name(p))).collect();
                self.view.session.invent_dups(vec![Group { size: 2100 * MB, ids }]);
                self.view.tab = Tab::Dups;
            }
            ("question", 5) => {
                let paths = [
                    home().join("Videos").join("Sommer 2026"),
                    home().join("Downloads"),
                    home().join(if cfg!(windows) { "Pictures" } else { "Bilder" }),
                    PathBuf::from(top()).join(if cfg!(windows) { "Windows" } else { "usr" }),
                ];
                let ids = paths.into_iter().filter_map(|p| find(&self.view, p)).collect();
                self.view.session.ask(ids, Way::ForGood);
            }
            ("message", 5) => {
                let id = find(&self.view, home().join("Downloads")).unwrap();
                self.view.session.ask(vec![id], Way::ForGood);
            }
            ("message", 20) => {
                self.view.session.answer(true);
                let why = text::t("Ein anderes Programm benutzt es gerade.", "Another program is using it.");
                let path = home().join("Downloads");
                self.view.session.deleted(vec![Outcome { path, left: Left::All, why: Some(why.into()) }]);
            }
            _ => {}
        }
    }

    fn done(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Copy(text) => ctx.copy_text(text),
            // nothing is deleted here, but the view shows it as if
            Action::Delete { paths, .. } => {
                let gone = |path| Outcome { path, left: Left::Nothing, why: None };
                self.view.session.deleted(paths.into_iter().map(gone).collect());
            }
            other => self.said = format!("{other:?}"),
        }
    }

    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.shot.clone() else { return };
        // the first pictures are not finished yet
        if self.frames == 60 {
            ctx.request_screenshot(move |img: Arc<egui::ColorImage>| {
                let [w, h] = img.resolution();
                let kind = image::ExtendedColorType::Rgba8;
                std::process::exit(image::save_buffer(&path, img.as_raw(), w as u32, h as u32, kind).is_err() as i32);
            });
        }
        ctx.request_repaint();
    }
}

impl eframe::App for Example {
    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        let Some((pos, button)) = self.click else { return };
        let event = match self.frames {
            30 => egui::Event::PointerMoved(pos),
            31 | 32 => {
                let pressed = self.frames == 31;
                egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE }
            }
            _ => return,
        };
        raw.events.push(event);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames += 1;
        self.pose();
        if self.shot.is_some() {
            self.screenshot(&ctx);
        }
        if !self.said.is_empty() {
            egui::Panel::bottom("said").show(ui, |ui| {
                ui.add_space(step::XS);
                ui.label(&self.said);
            });
        }
        for action in self.view.show(ui) {
            self.done(action, &ctx);
        }
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|arg| arg == name);
    let value = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    text::set_german(value("--lang").as_deref() != Some("en"));
    let pair = |name: &str| {
        let text = value(name)?;
        let (a, b) = text.split_once('x')?;
        Some(vec2(a.parse().ok()?, b.parse().ok()?))
    };
    let size = pair("--size").unwrap_or(vec2(1060.0, 640.0));
    let click = pair("--click").map(|at| (at.to_pos2(), egui::PointerButton::Primary));
    let click = click.or(pair("--menu").map(|at| (at.to_pos2(), egui::PointerButton::Secondary)));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(size),
        ..Default::default()
    };
    let start = move |context: &eframe::CreationContext| {
        let ctx = &context.egui_ctx;
        egui_look::set_up(ctx, Density::Normal);
        ctx.set_theme(if has("--dark") { ThemePreference::Dark } else { ThemePreference::Light });
        let mut view = View::new(ctx, Arc::new(stays));
        let read = value("--read");
        if let Some(path) = &read {
            view.go_to(path.as_ref());
        } else if !has("--real") {
            let found = Found { tree: invented(), by_table: false, note: None };
            view.session.invent(drives(), found.tree, Duration::from_millis(2240));
            view.session.set_marks(marks());
        }
        let real = read.is_some() || has("--real");
        let look = value("--view").unwrap_or(if real { "drives".into() } else { "folders".into() });
        let shot = value("--screenshot").map(PathBuf::from);
        Ok(Box::new(Example { view, shot, frames: 0, look, said: String::new(), click }) as Box<dyn eframe::App>)
    };
    eframe::run_native("space", options, Box::new(start))
}
