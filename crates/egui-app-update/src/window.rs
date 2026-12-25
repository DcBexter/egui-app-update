//! The windows: a newer version with what is new in it, all versions, and the one about the program.
use crate::core::{self, Found, Progress, Release};
use crate::{Program, Settings};
use egui::{RichText, vec2};
use egui_look::step;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// What the program has to do.
#[derive(Debug, PartialEq)]
pub enum Event {
    /// The settings have changed.
    Save,
    /// This version is wanted. The program saves what is open and its settings, then calls [`Updater::install`].
    Install(String),
}

enum Window {
    About,
    Newer,
    Versions(Vec<Release>),
    /// what is new in all versions, or why that is not there
    News(Result<String, String>),
    Message(String, String),
    /// what is going on; it stays until the answer is there
    Busy(String),
}

enum Answer {
    Looked(Result<Found, String>),
    Versions(Result<Vec<Release>, String>),
    News(Result<String, String>),
    Installed(Result<(), String>),
}

pub struct Updater {
    program: Program,
    window: Option<Window>,
    /// the look at start, which nobody sees until it finds something new
    unseen: Option<Receiver<Answer>>,
    job: Option<Receiver<Answer>>,
    progress: Arc<Progress>,
    replaced: bool,
    /// what the keyboard reached last, see [`Updater::scroll_to_reached`]
    reached: Option<egui::Id>,
    /// of the row below the text about the program; in a narrow window it is more than one
    buttons_height: f32,
    /// Until then a window that has come up by itself takes no keys: they are still meant for the program.
    deaf_until: f64,
}

/// Works beside the window.
fn background(ctx: &egui::Context, work: impl FnOnce() -> Answer + Send + 'static) -> Option<Receiver<Answer>> {
    let ((tx, rx), ctx) = (channel(), ctx.clone());
    std::thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    Some(rx)
}

impl Updater {
    pub fn new(program: Program) -> Self {
        Self {
            program,
            window: None,
            unseen: None,
            job: None,
            progress: Arc::default(),
            replaced: false,
            reached: None,
            buttons_height: 0.0,
            deaf_until: 0.0,
        }
    }

    /// Once after the start: removes what an update left and looks for a newer version when it is time.
    pub fn start(&mut self, ctx: &egui::Context, settings: &Settings) {
        let program = self.program;
        core::clean_up(&program);
        if !settings.off && !self.is_build_of_ones_own() && core::is_due(settings.last, core::now()) {
            self.unseen = background(ctx, move || Answer::Looked(core::find_newer_version(&program)));
        }
    }

    /// The button for a newer version, best in the menu bar. It is there only when one was found, and opens the window
    /// with what is new in it.
    pub fn button(&mut self, ui: &mut egui::Ui, settings: &Settings) {
        let Some(version) = self.newer(settings) else { return };
        let text = self.program.text("Version {} is here", &[version]);
        if egui_look::bar_button(ui, &text).clicked() {
            self.open_newer();
        }
    }

    /// The newer version found last. [`Updater::button`] shows it.
    pub fn newer<'a>(&self, settings: &'a Settings) -> Option<&'a str> {
        Some(settings.found.as_str())
            .filter(|version| !self.is_build_of_ones_own() && core::is_newer(version, self.program.version))
    }

    /// The number comes in when a release is built. Without one every version would be newer.
    fn is_build_of_ones_own(&self) -> bool {
        self.program.version.starts_with("0.0.")
    }

    pub fn open_newer(&mut self) {
        self.open(Window::Newer);
    }

    pub fn open_about(&mut self) {
        self.open(Window::About);
    }

    fn open(&mut self, window: Window) {
        if self.job.is_none() {
            (self.window, self.deaf_until) = (Some(window), 0.0);
        }
    }

    /// While a window is open, keys are not for the program.
    pub fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// The new version runs and this one is closing: nothing is left to ask or to save.
    pub fn replaced(&self) -> bool {
        self.replaced
    }

    fn run(
        &mut self,
        ctx: &egui::Context,
        title: String,
        work: impl FnOnce(&Program, &Progress) -> Answer + Send + 'static,
    ) {
        if self.job.is_none() {
            let (program, progress) = (self.program, Arc::<Progress>::default());
            self.progress = progress.clone();
            self.job = background(ctx, move || work(&program, &progress));
            self.window = Some(Window::Busy(title));
        }
    }

    /// Looks for a newer version now and tells what it found.
    pub fn look(&mut self, ctx: &egui::Context) {
        let title = self.program.text("Looking for updates", &[]);
        self.run(ctx, title, |program, _| Answer::Looked(core::find_newer_version(program)));
    }

    /// Loads all versions and offers them.
    pub fn list_versions(&mut self, ctx: &egui::Context) {
        let title = self.program.text("Loading the versions", &[]);
        self.run(ctx, title, |program, _| Answer::Versions(core::all_versions(program)));
    }

    /// Shows what is new in all versions, with a link to them on GitHub.
    pub fn whats_new(&mut self, ctx: &egui::Context) {
        let title = self.program.text("Loading what is new", &[]);
        self.run(ctx, title, |program, _| Answer::News(core::all_news(program)));
    }

    /// Installs this version, starts it and closes the window of this one.
    pub fn install(&mut self, ctx: &egui::Context, version: String) {
        let title = self.program.text("Installing version {}", &[&version]);
        let work = move |program: &Program, progress: &Progress| {
            Answer::Installed(core::install_with(program, &version, progress))
        };
        self.run(ctx, title, work);
    }

    fn take_answer(&mut self, ctx: &egui::Context, settings: &mut Settings) -> Option<Event> {
        let mut event = None;
        let known = settings.found.clone();
        let mut note = |found: Found| {
            settings.last = core::now();
            (settings.found, settings.notes) = found.unwrap_or_default();
            event = Some(Event::Save);
        };
        // an open window stays; what was found waits until it is closed
        if self.window.is_none()
            && let Some(answer) = self.unseen.as_ref().and_then(|rx| rx.try_recv().ok())
        {
            self.unseen = None;
            // without the internet the start must not begin with an error
            if let Answer::Looked(Ok(found)) = answer {
                // once for each version; after that the button in the menu bar is enough
                if found.as_ref().is_some_and(|(version, _)| *version != known) {
                    (self.window, self.deaf_until) = (Some(Window::Newer), ctx.time() + 1.0);
                }
                note(found);
            }
        }
        let answer = match self.job.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return event,
            Some(Ok(answer)) => answer,
            // the work panicked, whichever it was
            Some(Err(TryRecvError::Disconnected)) => {
                Answer::Installed(Err(self.program.text("The work broke off unexpectedly. Please try again.", &[])))
            }
        };
        self.job = None;
        match answer {
            Answer::Looked(Ok(found)) => {
                if found.is_some() {
                    self.window = Some(Window::Newer);
                } else {
                    let text = self.program.text("Version {} is the newest one.", &[self.program.version]);
                    self.window = Some(Window::Message(self.program.text("Up to date", &[]), text));
                }
                note(found);
            }
            Answer::Versions(Ok(versions)) => self.window = Some(Window::Versions(versions)),
            Answer::News(news) => self.window = Some(Window::News(news)),
            // the window stays as it is until it is gone
            Answer::Installed(Ok(())) => {
                self.replaced = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            // cancelled
            Answer::Installed(Err(error)) if error.is_empty() => self.window = None,
            Answer::Looked(Err(error)) | Answer::Versions(Err(error)) | Answer::Installed(Err(error)) => {
                self.window = Some(Window::Message(self.program.text("That did not work", &[]), error));
            }
        }
        event
    }

    /// Every frame, after the rest of the program: takes in what was found and draws the open window. `logo` stands in
    /// the window about the program.
    pub fn show(&mut self, ctx: &egui::Context, logo: egui::TextureId, settings: &mut Settings) -> Option<Event> {
        let mut event = self.take_answer(ctx, settings);
        // between the download and the start of the new version there may be no program for a moment
        if self.job.is_some() && self.progress.is_loaded() && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let Some(window) = self.window.take() else { return event };
        let (now, esc) = (ctx.time(), egui::Key::Escape);
        let deaf = now < self.deaf_until;
        let typed =
            |event: &mut egui::Event| matches!(event, egui::Event::Key { key, pressed: true, .. } if *key != esc);
        // until nobody has typed for a second
        if deaf && ctx.input_mut(|input| input.events.extract_if(.., typed).count()) > 0 {
            self.deaf_until = now + 1.0;
        }
        let mut stay = true;
        let modal = egui::Modal::new(egui::Id::unique("egui-app-update")).frame(egui_look::dialog_frame(ctx));
        let response = modal.show(ctx, |ui| {
            // not `dialog`: this window can open by itself, and an Enter on its way elsewhere would install the version
            egui_look::modal_keyboard(ui);
            let space = ctx.content_rect().size() - vec2(80.0, 80.0);
            // room for the same text where the program writes larger than egui does by itself
            let larger = (egui::TextStyle::Body.resolve(ui.style()).size / 13.0).max(1.0);
            let width = if matches!(window, Window::News(_)) { 760.0 } else { 480.0 };
            ui.set_width(space.x.min(width * larger));
            // in a small window everything can still be reached; by itself egui takes 400 at most
            let height = space.y.max(100.0);
            ui.set_max_height(height);
            // a floating bar is only there while the mouse moves, and then nobody knows that there is more
            let handle = &mut ui.spacing_mut().scroll.dormant_handle_opacity;
            *handle = handle.max(0.6);
            // sideways only for what cannot wrap, such as a long link; it would push the window over its edges
            egui::ScrollArea::both().max_height(height).show(ui, |ui| {
                // with ids of its own, or a button gets the focus of the one that was in its place in the window before,
                // and the next Enter installs a version
                let own = egui::IdSalt::new((std::mem::discriminant(&window), &settings.found));
                // the heading, the row with the button and the distances need the rest
                let news_height = height - 130.0 * larger;
                let heights = (news_height, height - self.buttons_height);
                stay = ui.push_id(own, |ui| self.content(ui, &window, logo, heights, settings, &mut event)).inner;
                self.scroll_to_reached(ui);
                if let Some(id) = self.reached.filter(|_| deaf) {
                    ui.memory_mut(|memory| memory.surrender_focus(id));
                }
            });
        });
        if let Some(Event::Install(_)) = event {
            // the version started next looks at once: what was found counts from this one
            settings.last = 0;
        }
        let busy = matches!(window, Window::Busy(_));
        // a button may have opened the next one
        if self.window.is_none() && (busy || (stay && !response.should_close())) {
            self.window = Some(window);
        }
        event
    }

    /// What stands in the window. `false` closes it.
    fn content(
        &mut self,
        ui: &mut egui::Ui,
        window: &Window,
        logo: egui::TextureId,
        (news_height, about_height): (f32, f32),
        settings: &mut Settings,
        event: &mut Option<Event>,
    ) -> bool {
        let program = self.program;
        match window {
            Window::About => self.about(ui, logo, about_height, settings, event),
            Window::Newer => self.newer_window(ui, settings, event),
            Window::News(news) => news_window(&program, ui, news, news_height),
            Window::Versions(versions) => list(&program, ui, versions, event),
            Window::Message(title, text) => {
                ui.heading(title);
                ui.label(text);
                ui.add_space(step::S);
                !main_button(ui, &program.text("OK", &[])) && !enter(ui)
            }
            Window::Busy(title) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(title);
                });
                downloading(&program, ui, &self.progress);
                true
            }
        }
    }

    /// egui does not scroll to what the keyboard reaches, and the links and the checkbox are its own. A click has no
    /// direction and leaves the content where it is.
    fn scroll_to_reached(&mut self, ui: &egui::Ui) {
        let reached =
            ui.memory(|memory| memory.focused().filter(|_| memory.focused_via() != Some(egui::FocusDirection::None)));
        if reached != self.reached
            && let Some(widget) = reached.and_then(|id| ui.ctx().read_response(id))
        {
            // in sight, but not in this area: the buttons below the text, which need no scrolling
            let seen = widget.interact_rect;
            if seen.is_positive() && !ui.clip_rect().intersects(seen) {
                return;
            }
            widget.scroll_to_me(None);
        }
        self.reached = reached;
    }

    fn about(
        &mut self,
        ui: &mut egui::Ui,
        logo: egui::TextureId,
        height: f32,
        settings: &mut Settings,
        event: &mut Option<Event>,
    ) -> bool {
        let program = self.program;
        if height < 150.0 {
            // too small for the text and the buttons: they scroll together
            self.about_text(ui, logo, settings, event);
        } else {
            let area = egui::ScrollArea::vertical().id_salt("about").max_height(height).auto_shrink([false, true]);
            area.show(ui, |ui| {
                self.about_text(ui, logo, settings, event);
                self.scroll_to_reached(ui);
            });
        }
        let above = ui.cursor().top();
        ui.add_space(step::S);
        let mut stay = !enter(ui);
        ui.horizontal_wrapped(|ui| {
            stay &= !main_button(ui, &program.text("Close", &[]));
            if button(ui, &program.text("Look for updates", &[])) {
                self.look(ui.ctx());
            }
            if button(ui, &program.text("Another version …", &[])) {
                self.list_versions(ui.ctx());
            }
            if button(ui, &program.text("What is new?", &[])) {
                self.whats_new(ui.ctx());
            }
        });
        let height = ui.cursor().top() - above;
        if (height - self.buttons_height).abs() > 0.5 {
            self.buttons_height = height;
            ui.ctx().request_discard("the text gets what the buttons leave");
        }
        stay
    }

    fn about_text(&self, ui: &mut egui::Ui, logo: egui::TextureId, settings: &mut Settings, event: &mut Option<Event>) {
        let program = self.program;
        let Program { name, version, repo, .. } = program;
        ui.horizontal(|ui| {
            ui.add(egui::Image::new((logo, vec2(64.0, 64.0))).alt_text(name));
            ui.add_space(step::S);
            ui.vertical(|ui| {
                ui.add_space(step::S);
                ui.label(RichText::new(name).font(heading_font(ui, 25.0)).strong());
                ui.label(program.text("Version {}", &[version]));
            });
        });
        ui.add_space(step::S);
        ui.label((program.translate)(program.about));
        ui.add_space(step::XS);
        egui::Grid::new("about").num_columns(2).spacing([step::L, step::S]).show(ui, |ui| {
            for (what, text, url) in [
                (program.text("Made by", &[]), "DcBexter".into(), "https://github.com/DcBexter".into()),
                (program.text("Source code", &[]), repo.into(), repo.into()),
                (program.text("Report a bug", &[]), program.text("On GitHub", &[]), format!("{repo}/issues")),
                (
                    program.text("Libraries", &[]),
                    program.text("Download the licence texts", &[]),
                    format!("{repo}/releases/download/v{version}/{}", program.licences),
                ),
            ] {
                ui.label(what);
                ui.hyperlink_to(text, url);
                ui.end_row();
            }
            ui.label(program.text("Licence", &[]));
            ui.label("MIT, Open Source");
            ui.end_row();
        });
        ui.add_space(step::XS);
        ui.label(
            program.text("Everyone may use, change and pass on the program free of charge. There is no warranty.", &[]),
        );
        // without a background nobody sees that the keyboard has reached it
        let licence = egui::CollapsingHeader::new(program.text("Show the licence text", &[])).show_background(true);
        licence.show(ui, |ui| {
            let area = egui::ScrollArea::vertical().id_salt("licence").max_height(180.0);
            area.show(ui, |ui| ui.label(program.licence));
        });
        let mut looks = !settings.off;
        if ui.checkbox(&mut looks, program.text("Look for updates at start (every 6 hours at most)", &[])).changed() {
            settings.off = !looks;
            *event = Some(Event::Save);
        }
    }

    fn newer_window(&mut self, ui: &mut egui::Ui, settings: &Settings, event: &mut Option<Event>) -> bool {
        let program = self.program;
        ui.heading(program.text("Version {} is here", &[&settings.found]));
        ui.label(program.text("Installed is version {}.", &[program.version]));
        ui.label(
            program
                .text("The program loads the new version and then starts again by itself. All settings are kept.", &[]),
        );
        if !settings.notes.is_empty() {
            ui.add_space(step::S);
            // in a small window the buttons below have to stay in sight
            let height = (ui.ctx().content_rect().height() - 340.0).clamp(80.0, 300.0);
            notes_box(ui, &settings.notes, height);
        }
        ui.add_space(step::S);
        let mut stay = true;
        ui.horizontal(|ui| {
            if main_button(ui, &program.text("Install now", &[])) {
                *event = Some(Event::Install(settings.found.clone()));
                stay = false;
            }
            stay &= !button(ui, &program.text("Later", &[]));
            // the release had no text, or an older version of the program found it without loading that
            if settings.notes.is_empty() && button(ui, &program.text("What is new?", &[])) {
                self.whats_new(ui.ctx());
            }
        });
        stay
    }
}

fn news_window(program: &Program, ui: &mut egui::Ui, news: &Result<String, String>, height: f32) -> bool {
    ui.heading(program.text("What is new?", &[]));
    ui.add_space(step::S);
    match news {
        Ok(notes) => notes_box(ui, notes, height.max(80.0)),
        Err(error) => _ = ui.label(error),
    }
    ui.add_space(step::S);
    let mut stay = !enter(ui);
    ui.horizontal_wrapped(|ui| {
        stay &= !main_button(ui, &program.text("Close", &[]));
        ui.hyperlink_to(program.text("All versions on GitHub", &[]), format!("{}/releases", program.repo));
    });
    stay
}

/// The text of releases, with the mouse or the page keys to its end.
fn notes_box(ui: &mut egui::Ui, notes: &str, height: f32) {
    egui::Frame::new().fill(egui_look::pal(ui).back).corner_radius(6).inner_margin(step::M).show(ui, |ui| {
        let area = egui::ScrollArea::vertical().id_salt("news").max_height(height).auto_shrink([false, true]);
        area.show(ui, |ui| {
            let pages = ui.input(|input| {
                input.num_presses(egui::Key::PageUp) as f32 - input.num_presses(egui::Key::PageDown) as f32
            });
            if pages != 0.0 {
                ui.scroll_with_delta(vec2(0.0, pages * height * 0.9));
            }
            show_notes(ui, notes);
        });
    });
}

/// How far the download is. After it there is no way back until the new version runs.
fn downloading(program: &Program, ui: &mut egui::Ui, progress: &Progress) {
    let (loaded, size) = (progress.loaded.load(Relaxed), progress.size.load(Relaxed));
    if size > 0 && !progress.is_loaded() {
        let text = format!("{} / {} MB", loaded >> 20, size >> 20);
        let bar = ui.add(egui::ProgressBar::new(loaded as f32 / size as f32).text(text)).rect;
        // what is still missing has the colour of the window
        let border = ui.visuals().widgets.inactive.bg_stroke;
        ui.painter().rect_stroke(bar, bar.height() / 2.0, border, egui::StrokeKind::Inside);
        if button(ui, &program.text("Cancel", &[])) {
            progress.stop.store(true, Relaxed);
        }
    }
}

/// All versions, to go back to an older one.
fn list(program: &Program, ui: &mut egui::Ui, versions: &[Release], event: &mut Option<Event>) -> bool {
    let mut stay = true;
    ui.heading(program.text("Install another version", &[]));
    ui.label(
        program
            .text("If a new version causes trouble, an earlier one can be installed here. All settings are kept.", &[]),
    );
    ui.add_space(step::S);
    // as wide as the window, or the bar lies on the buttons
    let area = egui::ScrollArea::vertical().id_salt("versions").max_height(320.0).auto_shrink([false, true]);
    area.show(ui, |ui| {
        egui::Grid::new("versions").num_columns(3).striped(true).spacing([step::XL, step::S]).show(ui, |ui| {
            for release in versions {
                ui.strong(&release.version);
                ui.label(&release.date);
                if release.version == program.version {
                    ui.label(program.text("is installed", &[]));
                } else {
                    let text = program.text("Install", &[]);
                    let install = egui_look::button(ui, &text);
                    // read aloud, all these buttons would sound the same
                    let name = format!("{text}: {}", release.version);
                    install.ctx.accesskit_node_builder(install.id, |node| node.set_label(name));
                    if install.clicked() {
                        *event = Some(Event::Install(release.version.clone()));
                        stay = false;
                    }
                }
                ui.end_row();
            }
        });
    });
    ui.add_space(step::S);
    stay && !main_button(ui, &program.text("Cancel", &[]))
}

/// Shows the text of a release.
// ponytail: headings, lists and bold only; nothing else is in the news
fn show_notes(ui: &mut egui::Ui, text: &str) {
    // or every line of a list is as high as a button
    ui.spacing_mut().interact_size.y = 0.0;
    let body = egui::TextStyle::Body.resolve(ui.style()).size;
    let paragraph = |ui: &mut egui::Ui, line: &str| {
        let mut job = egui::text::LayoutJob::default();
        // every other part stands between two **
        for (index, part) in line.replace('`', "").split("**").enumerate() {
            let text = RichText::new(part);
            let part = if index % 2 == 1 { text.font(heading_font(ui, body)).strong() } else { text };
            part.append_to(&mut job, ui.style(), egui::FontSelection::Default, egui::Align::BOTTOM);
        }
        ui.add(egui::Label::new(job).wrap());
    };
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if line.starts_with('#') {
            ui.add_space(step::XS);
            // 16 at the normal text size of 14, so the headings grow with the text
            ui.label(
                RichText::new(line.trim_start_matches('#').trim()).font(heading_font(ui, body * 16.0 / 14.0)).strong(),
            );
        } else if let Some(point) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            ui.horizontal_top(|ui| {
                ui.label("•");
                paragraph(ui, point);
            });
        } else {
            paragraph(ui, line);
        }
    }
}

/// The font of the headings, which is only bold after [`egui_look::set_up`]. `strong` alone changes no more than the colour.
fn heading_font(ui: &egui::Ui, size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::TextStyle::Heading.resolve(ui.style()).family)
}

/// Enter, unless it presses the button that has the focus.
fn enter(ui: &egui::Ui) -> bool {
    ui.input(|input| input.key_pressed(egui::Key::Enter)) && ui.memory(|memory| memory.focused().is_none())
}

fn main_button(ui: &mut egui::Ui, text: &str) -> bool {
    egui_look::main_button(ui, text).clicked()
}

fn button(ui: &mut egui::Ui, text: &str) -> bool {
    egui_look::button(ui, text).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_and_colours_are_shared() {
        egui_look::check::sources(concat!(env!("CARGO_MANIFEST_DIR"), "/src"));
    }
    use crate::tests::PROGRAM;
    use egui_kittest::{Harness, kittest::Queryable};
    use egui_look::Density;

    #[derive(Default)]
    struct State {
        updater: Option<Updater>,
        settings: Settings,
        events: Vec<Event>,
    }

    /// The window without a screen; nothing here goes to the internet.
    fn rig(open: impl FnOnce(&mut Updater), settings: Settings) -> Harness<'static, State> {
        let mut updater = Updater::new(PROGRAM);
        open(&mut updater);
        let draw = |ui: &mut egui::Ui, state: &mut State| {
            let updater = state.updater.as_mut().unwrap();
            state.events.extend(updater.show(ui.ctx(), Default::default(), &mut state.settings));
        };
        let state = State { updater: Some(updater), settings, events: Vec::new() };
        Harness::builder().with_size([700.0, 600.0]).build_ui_state(draw, state)
    }

    const WINDOWS: [fn() -> Window; 7] = [
        || Window::About,
        || Window::Newer,
        || {
            let release = |version: &str| Release { version: version.into(), date: "02.01.2027".into() };
            Window::Versions(["1.1.0", "1.0.0", "0.9.0"].map(release).into())
        },
        || Window::News(Ok("- x".into())),
        || Window::News(Err("x".into())),
        || Window::Message("x".into(), "x".into()),
        || Window::Busy("x".into()),
    ];

    fn is_open(rig: &Harness<State>) -> bool {
        rig.state().updater.as_ref().unwrap().is_open()
    }

    fn click(rig: &mut Harness<State>, label: &str) {
        rig.get_by_label(label).click();
        rig.run_steps(2);
    }

    #[test]
    fn a_build_of_ones_own_has_nothing_newer() {
        let settings = Settings { found: "9.9.9".into(), ..Default::default() };
        assert_eq!(Updater::new(PROGRAM).newer(&settings), Some("9.9.9"));
        assert_eq!(Updater::new(Program { version: "0.0.0", ..PROGRAM }).newer(&settings), None);
    }

    #[test]
    fn a_newer_version_shows_its_news() {
        let found =
            |notes: &str| Settings { last: 5, found: "1.2.0".into(), notes: notes.into(), ..Default::default() };
        let mut with_news = rig(Updater::open_newer, found("## Neu in 1.2.0\n- **Schneller:** viel"));
        assert_eq!(with_news.state().updater.as_ref().unwrap().newer(&found("")), Some("1.2.0"));
        for text in ["Version 1.2.0 ist da", "Neu in 1.2.0", "Schneller: viel"] {
            with_news.get_by_label(text);
        }
        assert!(with_news.query_by_label("Was ist neu?").is_none());
        click(&mut with_news, "Jetzt installieren");
        assert_eq!(with_news.state().events, [Event::Install("1.2.0".into())]);
        assert_eq!(with_news.state().settings.last, 0);
        assert!(!is_open(&with_news));
        let mut without = rig(Updater::open_newer, found(""));
        without.get_by_label("Was ist neu?");
        click(&mut without, "Später");
        assert!(!is_open(&without) && without.state().events.is_empty());
    }

    #[test]
    fn what_is_new_in_all_versions() {
        let notes: String = (0..60).rev().map(|minor| format!("## Neu in 1.{minor}.0\n- **A:** b\n")).collect();
        for (density, size) in [(Density::Compact, [700.0, 600.0]), (Density::Large, [1400.0, 900.0])] {
            let news = Window::News(Ok(notes.clone()));
            let mut rig = rig(|updater| updater.window = Some(news), Settings::default());
            egui_look::set_up(&rig.ctx, density);
            rig.set_size(size.into());
            rig.run_steps(3);
            // large, and the row below it is in sight without scrolling
            assert!(rig.get_by_label("Neu in 1.59.0").rect().top() < 200.0);
            let below = rig.get_by_label("Alle Versionen auf GitHub").rect().bottom();
            assert!(below > size[1] * 0.8 && below < size[1] - 40.0, "{density:?}: {below}");
            for _ in 0..40 {
                rig.key_press(egui::Key::PageDown);
                rig.run_steps(20);
            }
            let last = rig.get_by_label("Neu in 1.0.0").rect().bottom();
            assert!(last < below, "{density:?}: {last}");
            click(&mut rig, "Schließen");
            assert!(!is_open(&rig));
        }
    }

    /// Without the internet the way to GitHub stays.
    #[test]
    fn news_that_did_not_load() {
        let news = Window::News(Err("kaputt".into()));
        let mut rig = rig(|updater| updater.window = Some(news), Settings::default());
        rig.get_by_label("kaputt");
        rig.get_by_label("Alle Versionen auf GitHub").click();
        rig.run_steps(1);
        let opened = rig.output().platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::OpenUrl(open) if open.url == "https://github.com/DcBexter/my-tool/releases")
        });
        assert!(opened);
    }

    #[test]
    fn what_is_new_stands_out_in_bold() {
        let mut rig = Harness::builder()
            .with_context_setup(|ctx| egui_look::set_up(ctx, Default::default()))
            .build_ui(|ui| show_notes(ui, "## Neu in 1.2.0\n- **Schneller:** viel"));
        rig.run_steps(2);
        let mut bold = Vec::new();
        for shape in &rig.output().shapes {
            let egui::Shape::Text(text) = &shape.shape else { continue };
            for section in &text.galley.job.sections {
                if section.format.font_id.family == egui_look::bold(1.0).family {
                    let range = &section.byte_range;
                    let part = text.galley.job.text[range.start.0..range.end.0].to_string();
                    bold.push((part, section.format.font_id.size));
                }
            }
        }
        assert_eq!(bold, [("Neu in 1.2.0".into(), 16.0), ("Schneller:".into(), 14.0)]);
    }

    #[test]
    fn going_back_to_an_older_version() {
        let release = |version: &str| Release { version: version.into(), date: "02.01.2027".into() };
        let versions = vec![release("1.1.0"), release("1.0.0")];
        let mut rig = rig(|updater| updater.window = Some(Window::Versions(versions)), Settings::default());
        rig.get_by_label("ist installiert");
        click(&mut rig, "Installieren: 1.0.0");
        assert_eq!(rig.state().events, [Event::Install("1.0.0".into())]);
    }

    #[test]
    fn about_the_program() {
        let mut rig = rig(Updater::open_about, Settings::default());
        for text in ["Version 1.1.0", "Does something.", "https://github.com/DcBexter/my-tool"] {
            rig.get_by_label(text);
        }
        click(&mut rig, "Beim Start nach Updates suchen (höchstens alle 6 Stunden)");
        assert!(rig.state().settings.off && rig.state().events == [Event::Save]);
        rig.key_press(egui::Key::Escape);
        rig.run_steps(2);
        assert!(!is_open(&rig));
    }

    #[test]
    fn a_narrow_window_shows_all_buttons() {
        let found = Settings { found: "1.2.0".into(), ..Default::default() };
        for (density, size) in [(Density::Compact, [360.0, 240.0]), (Density::Large, [480.0, 360.0])] {
            for (open, settings, labels) in [
                (Updater::open_about as fn(&mut _), Settings::default(), ["Schließen", "Andere Version …"]),
                (Updater::open_newer, found.clone(), ["Jetzt installieren", "Was ist neu?"]),
            ] {
                let mut rig = rig(open, settings);
                egui_look::set_up(&rig.ctx, density);
                rig.set_size(size.into());
                rig.run_steps(3);
                for label in labels {
                    let place = rig.get_by_label(label).rect().x_range();
                    assert!(place.min >= 0.0 && place.max <= size[0], "{density:?}, {label}: {place:?}");
                }
                // the 40 of `space` stay: a long link does not push the window over the edges
                let left = rig.get_by_label(labels[0]).rect().left();
                assert!(left > 39.0, "{density:?}, {}: {left}", labels[0]);
            }
        }
    }

    /// The text above them scrolls, and with the licence open as well.
    #[test]
    fn the_buttons_about_the_program_stay_in_sight() {
        for (density, size) in [
            (Density::Compact, [640.0, 480.0]),
            (Density::Compact, [640.0, 360.0]),
            (Density::Compact, [400.0, 420.0]),
            (Density::Normal, [640.0, 360.0]),
            (Density::Large, [800.0, 480.0]),
        ] {
            let mut rig = rig(Updater::open_about, Settings::default());
            egui_look::set_up(&rig.ctx, density);
            rig.set_size(size.into());
            rig.run_steps(3);
            let in_sight = |rig: &Harness<State>| {
                for label in ["Schließen", "Nach Updates suchen", "Andere Version …", "Was ist neu?"] {
                    let below = rig.get_by_label(label).rect().bottom();
                    assert!(below < size[1] - 39.0, "{density:?} {size:?}, {label}: {below}");
                }
            };
            in_sight(&rig);
            for _ in 0..5 {
                rig.key_press(egui::Key::Tab);
                rig.run_steps(40);
            }
            rig.key_press(egui::Key::Space);
            rig.run_steps(40);
            rig.get_by_label("MIT License");
            in_sight(&rig);
            click(&mut rig, "Schließen");
            assert!(!is_open(&rig));
        }
    }

    #[test]
    fn the_buttons_about_the_program_are_in_one_row() {
        for density in [Density::Compact, Density::Normal] {
            let mut rig = rig(Updater::open_about, Settings::default());
            egui_look::set_up(&rig.ctx, density);
            rig.set_size([900.0, 900.0].into());
            rig.run_steps(3);
            let [first, last] = ["Schließen", "Was ist neu?"].map(|label| rig.get_by_label(label).rect().top());
            assert_eq!(first, last, "{density:?}");
        }
    }

    #[test]
    fn the_enter_that_opens_a_window_in_the_menu_does_not_close_it() {
        for window in [|| Window::About, || Window::News(Ok("- x".into()))] {
            let draw = move |ui: &mut egui::Ui, state: &mut State| {
                let updater = state.updater.as_mut().unwrap();
                egui_look::menu_bar(ui, |ui| {
                    egui_look::menu_button(ui, "Hilfe", |ui| {
                        if ui.button("Öffnen").clicked() {
                            updater.open(window());
                        }
                    })
                });
                updater.show(ui.ctx(), Default::default(), &mut state.settings);
            };
            let state = State { updater: Some(Updater::new(PROGRAM)), ..Default::default() };
            let mut rig = Harness::builder().with_size([700.0, 600.0]).build_ui_state(draw, state);
            for key in [egui::Key::Tab, egui::Key::Enter, egui::Key::ArrowDown] {
                rig.key_press(key);
                rig.run_steps(5);
            }
            // down and never up again: egui takes all but the first for what the system repeats
            let enter = |pressed| egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            for _ in 0..12 {
                rig.event(enter(true));
                rig.run_steps(1);
            }
            assert!(is_open(&rig) && rig.query_by_label("Öffnen").is_none());
            rig.event(enter(false));
            rig.key_press(egui::Key::Enter);
            rig.run_steps(5);
            assert!(!is_open(&rig) && rig.get_by_label("Hilfe").is_focused());
        }
    }

    /// WCAG 2.4.7: four links, the licence text, the checkbox and four buttons.
    #[test]
    fn the_keyboard_brings_everything_into_sight() {
        let mut rig = rig(Updater::open_about, Settings::default());
        egui_look::set_up(&rig.ctx, Density::Normal);
        for size in [[720.0, 460.0], [640.0, 360.0], [400.0, 420.0], [360.0, 240.0]] {
            rig.set_size(size.into());
            rig.run_steps(3);
            // twice, so once from the buttons back to the top
            for step in 1..=20 {
                rig.key_press(egui::Key::Tab);
                rig.run_steps(40);
                let focused = rig.ctx.memory(|memory| memory.focused());
                let Some(reached) = focused.and_then(|id| rig.ctx.read_response(id)) else { continue };
                let (seen, whole) = (reached.interact_rect.height(), reached.rect.height());
                assert!(seen > whole - 1.0, "{size:?}, Tab {step}: {seen} of {whole}");
            }
        }
    }

    /// WCAG 2.4.7 as well.
    #[test]
    fn everything_the_keyboard_reaches_looks_different() {
        let shapes = |rig: &Harness<State>| -> Vec<(egui::Rect, String)> {
            let shapes = rig.output().shapes.iter();
            shapes.map(|shape| (shape.shape.visual_bounding_rect(), format!("{:?}", shape.shape))).collect()
        };
        for theme in [egui::ThemePreference::Light, egui::ThemePreference::Dark] {
            let mut count = 0;
            for window in WINDOWS {
                let mut rig = rig(|updater| updater.window = Some(window()), Settings::default());
                rig.state().updater.as_ref().unwrap().progress.size.store(9 << 20, Relaxed);
                egui_look::set_up(&rig.ctx, Density::Normal);
                rig.ctx.set_theme(theme);
                rig.set_size([900.0, 900.0].into());
                rig.run_steps(10);
                let (before, mut seen) = (shapes(&rig), Vec::new());
                loop {
                    rig.key_press(egui::Key::Tab);
                    rig.run_steps(10);
                    let Some(id) = rig.ctx.memory(|memory| memory.focused()).filter(|id| !seen.contains(id)) else {
                        break;
                    };
                    seen.push(id);
                    let place = rig.ctx.read_response(id).unwrap().rect.expand(3.0);
                    let there = |shapes: Vec<(egui::Rect, String)>| {
                        shapes.into_iter().filter(|(rect, _)| place.contains_rect(*rect)).collect::<Vec<_>>()
                    };
                    let (before, now) = (there(before.clone()), there(shapes(&rig)));
                    assert!(!before.is_empty() && before != now, "{theme:?}: {before:?}");
                }
                count += seen.len();
            }
            // 10 about the program, 3 for a newer version, 3 versions, 2 times 2 for the news, 1 message, 1 to cancel
            assert_eq!(count, 22);
        }
    }

    #[test]
    fn the_focus_behind_the_window_does_not_scroll_it() {
        let top = |tab: bool| {
            let draw = |ui: &mut egui::Ui, state: &mut State| {
                ui.add_space(300.0);
                egui_look::button(ui, "Unten");
                state.updater.as_mut().unwrap().show(ui.ctx(), Default::default(), &mut state.settings);
            };
            let state = State { updater: Some(Updater::new(PROGRAM)), ..Default::default() };
            let mut rig = Harness::builder().with_size([600.0, 360.0]).build_ui_state(draw, state);
            egui_look::set_up(&rig.ctx, Density::Normal);
            rig.run_steps(3);
            if tab {
                rig.key_press(egui::Key::Tab);
                rig.run_steps(2);
            }
            assert_eq!(rig.ctx.memory(|memory| memory.focused()).is_some(), tab);
            rig.state_mut().updater.as_mut().unwrap().open_about();
            rig.run_steps(40);
            rig.get_by_label("Version 1.1.0").rect().top()
        };
        assert_eq!(top(true), top(false));
    }

    #[test]
    fn answers_from_the_background() {
        let answer = |answer: Answer| {
            let (tx, rx) = channel();
            tx.send(answer).unwrap();
            let open = |updater: &mut Updater| {
                updater.window = Some(Window::Busy("…".into()));
                updater.job = Some(rx);
            };
            rig(open, Settings::default())
        };
        let found = answer(Answer::Looked(Ok(Some(("1.2.0".into(), "- x".into())))));
        found.get_by_label("Version 1.2.0 ist da");
        let Settings { last, found: version, notes, .. } = &found.state().settings;
        assert!(*last > 0 && version == "1.2.0" && notes == "- x" && found.state().events == [Event::Save]);
        answer(Answer::Looked(Ok(None))).get_by_label("Version 1.1.0 ist die neueste.");
        let failed = answer(Answer::Installed(Err("kaputt".into())));
        failed.get_by_label("kaputt");
        assert!(failed.state().events.is_empty());
    }

    #[test]
    fn work_that_panics_says_so_in_the_language_of_the_person() {
        let open = |updater: &mut Updater| {
            updater.window = Some(Window::Busy("…".into()));
            updater.job = Some(channel().1);
        };
        let mut rig = rig(open, Settings::default());
        rig.get_by_label("Die Arbeit ist unerwartet abgebrochen. Bitte noch einmal versuchen.");
        click(&mut rig, "OK");
        assert!(!is_open(&rig));
    }

    /// Closed with the keyboard, so that typing goes on where it was. After the mouse the keys belong to the program.
    #[test]
    fn the_focus_goes_back_to_what_is_behind_the_window() {
        for (window, by_mouse) in [(Updater::open_about as fn(&mut Updater), false), (Updater::open_newer, false)]
            .into_iter()
            .chain([(Updater::open_about as fn(&mut Updater), true)])
        {
            let mut text = String::new();
            let draw = move |ui: &mut egui::Ui, state: &mut State| {
                egui_look::field(ui, "Name", &mut text);
                state.events.extend(state.updater.as_mut().unwrap().show(
                    ui.ctx(),
                    Default::default(),
                    &mut state.settings,
                ));
            };
            let settings = Settings { found: "1.2.0".into(), notes: "- x".into(), ..Default::default() };
            let state = State { updater: Some(Updater::new(PROGRAM)), settings, events: Vec::new() };
            let mut rig = Harness::builder().with_size([700.0, 600.0]).build_ui_state(draw, state);
            rig.key_press(egui::Key::Tab);
            rig.run_steps(2);
            let name = rig.ctx.memory(|memory| memory.focused());
            assert!(name.is_some());
            // it opens by itself, and what was still on its way there does nothing
            window(rig.state_mut().updater.as_mut().unwrap());
            rig.run_steps(3);
            assert_eq!(rig.ctx.memory(|memory| memory.focused()), None);
            if by_mouse {
                click(&mut rig, "Schließen");
            } else {
                rig.key_press(egui::Key::Escape);
            }
            rig.run_steps(5);
            assert!(!is_open(&rig) && rig.state().events.is_empty());
            assert_eq!(rig.ctx.memory(|memory| memory.focused()), name.filter(|_| !by_mouse));
        }
    }

    /// Otherwise Enter in "Close" and once more would install a version that has just come into its place.
    #[test]
    fn no_window_inherits_the_focus_from_the_one_before() {
        use egui::Key;
        let windows = WINDOWS;
        let focus = |rig: &Harness<State>| rig.ctx.memory(|memory| memory.focused());
        let press = |rig: &mut Harness<State>, key: Key| {
            rig.key_press(key);
            rig.run_steps(3);
        };
        for (from, to) in (0..windows.len()).flat_map(|from| (0..windows.len()).map(move |to| (from, to))) {
            // the only one that may follow itself, with a version that is newer still
            if from == to && !matches!(windows[to](), Window::Newer) {
                continue;
            }
            let mut text = String::new();
            let draw = |ui: &mut egui::Ui, state: &mut State| {
                egui_look::field(ui, "Name", &mut text);
                let State { updater, settings, events } = state;
                events.extend(updater.as_mut().unwrap().show(ui.ctx(), Default::default(), settings));
            };
            let settings = Settings { found: "1.2.0".into(), ..Default::default() };
            let state = State { updater: Some(Updater::new(PROGRAM)), settings, events: Vec::new() };
            let mut rig = Harness::builder().with_size([900.0, 900.0]).build_ui_state(draw, state);
            press(&mut rig, Key::Tab);
            let name = focus(&rig);
            for tabs in 1..=4 {
                let updater = rig.state_mut().updater.as_mut().unwrap();
                updater.progress.size.store(9 << 20, Relaxed);
                updater.window = Some(windows[from]());
                rig.run_steps(3);
                (0..tabs).for_each(|_| press(&mut rig, Key::Tab));
                let state = rig.state_mut();
                state.updater.as_mut().unwrap().window = Some(windows[to]());
                if matches!(windows[to](), Window::Newer) {
                    state.settings.found = "1.3.0".into();
                }
                rig.run_steps(3);
                assert_eq!(focus(&rig), None, "{from} -> {to}, {tabs} times Tab");
                press(&mut rig, Key::Enter);
                assert_eq!(rig.state().events, [], "{from} -> {to}, {tabs} times Tab");
                // back to where the person was before all of them
                rig.state_mut().settings.found = "1.2.0".into();
                if matches!(windows[to](), Window::Busy(_)) {
                    rig.state_mut().updater.as_mut().unwrap().window = None;
                } else if is_open(&rig) {
                    rig.key_press(Key::Escape);
                }
                rig.run_steps(5);
                assert!(!is_open(&rig) && name.is_some());
                assert_eq!(focus(&rig), name, "{from} -> {to}, {tabs} times Tab");
            }
        }
    }

    #[test]
    fn the_look_at_start_tells_of_each_version_once() {
        let start = |found: Found, known: &str, about: bool| {
            let (tx, rx) = channel();
            tx.send(Answer::Looked(Ok(found))).unwrap();
            let open = |updater: &mut Updater| {
                updater.unseen = Some(rx);
                if about {
                    updater.open_about();
                }
            };
            rig(open, Settings { found: known.into(), ..Default::default() })
        };
        let new = || Some(("1.2.0".into(), "- x".into()));
        // in front of a window of the program Enter may still be on its way there: it installs nothing
        let mut first = start(new(), "", false);
        first.get_by_label("Version 1.2.0 ist da");
        first.key_press(egui::Key::Enter);
        first.run_steps(2);
        assert_eq!(first.state().events, [Event::Save]);
        click(&mut first, "Später");
        assert!(!is_open(&first) && first.state().settings.found == "1.2.0");
        for (found, known) in [(new(), "1.2.0"), (None, "")] {
            let quiet = start(found, known, false);
            assert!(!is_open(&quiet) && quiet.state().events == [Event::Save]);
        }
        // not in place of what someone reads
        let mut reads = start(new(), "1.1.5", true);
        assert!(reads.query_by_label("Version 1.2.0 ist da").is_none());
        click(&mut reads, "Schließen");
        reads.get_by_label("Version 1.2.0 ist da");
    }

    /// What someone types while the window comes up by itself is not for the window, however long the text is.
    #[test]
    fn typing_on_installs_nothing() {
        use egui::Key;
        let start = |by_itself: bool| {
            let (mut first, mut second) = (String::new(), String::new());
            let draw = move |ui: &mut egui::Ui, state: &mut State| {
                egui_look::field(ui, "Vorname", &mut first);
                egui_look::field(ui, "Name", &mut second);
                let State { updater, settings, events } = state;
                events.extend(updater.as_mut().unwrap().show(ui.ctx(), Default::default(), settings));
            };
            let state = State { updater: Some(Updater::new(PROGRAM)), ..Default::default() };
            let mut rig =
                Harness::builder().with_size([700.0, 600.0]).with_step_dt(1.0 / 60.0).build_ui_state(draw, state);
            rig.key_press(Key::Tab);
            rig.run_steps(5);
            let state = rig.state_mut();
            let updater = state.updater.as_mut().unwrap();
            if by_itself {
                let (tx, rx) = channel();
                tx.send(Answer::Looked(Ok(Some(("1.2.0".into(), "- x".into()))))).unwrap();
                updater.unseen = Some(rx);
            } else {
                state.settings.found = "1.2.0".into();
                updater.open_newer();
            }
            rig
        };
        let install = || Event::Install("1.2.0".into());
        let type_in = |rig: &mut Harness<State>, keys: &[Key], steps: usize| {
            for key in keys {
                rig.key_press(*key);
                rig.run_steps(steps);
            }
        };
        let (a, tab) = (Key::A, Key::Tab);
        // the last ones when the window has not been drawn yet, out of the first field and out of the last one
        for (before, keys) in [
            (3, &[a, a, tab, a, a, Key::Space, a, a][..]),
            (3, &[a, tab, Key::Enter, tab, tab, Key::Enter]),
            (0, &[tab, Key::Space, Key::Enter]),
            (0, &[tab, tab, Key::Space, Key::Enter]),
        ] {
            for steps in [1, 2, 20, 50] {
                let mut rig = start(true);
                rig.run_steps(before);
                type_in(&mut rig, keys, steps);
                assert!(is_open(&rig) && rig.state().events == [Event::Save], "{keys:?}, {steps}");
                // whoever stops and looks has the keyboard again
                rig.run_steps(61);
                assert_eq!(rig.ctx.memory(|memory| memory.focused()), None);
                type_in(&mut rig, &[tab, Key::Enter], 2);
                assert_eq!(rig.state().events, [Event::Save, install()], "{keys:?}, {steps}");
            }
        }
        // several keys in one picture, as when the computer is busy
        let mut rig = start(true);
        rig.run_steps(3);
        [tab, Key::Space].iter().for_each(|key| rig.key_press(*key));
        rig.run_steps(3);
        assert_eq!(rig.state().events, [Event::Save]);
        // Esc, the mouse and screen readers need not wait, nor does anything in a window that a person has opened
        rig.get_by_label("Jetzt installieren").click_accesskit();
        rig.run_steps(2);
        assert_eq!(rig.state().events, [Event::Save, install()]);
        let mut rig = start(true);
        rig.run_steps(3);
        type_in(&mut rig, &[Key::Escape], 2);
        assert!(!is_open(&rig));
        rig.state_mut().updater.as_mut().unwrap().open_newer();
        rig.run_steps(2);
        type_in(&mut rig, &[tab, Key::Enter], 2);
        assert_eq!(rig.state().events, [Event::Save, install()]);
        let mut rig = start(true);
        rig.run_steps(3);
        click(&mut rig, "Jetzt installieren");
        assert_eq!(rig.state().events, [Event::Save, install()]);
        let mut rig = start(false);
        rig.run_steps(3);
        type_in(&mut rig, &[tab, Key::Enter], 2);
        assert_eq!(rig.state().events, [install()]);
    }

    #[test]
    fn nothing_closes_the_window_while_it_works() {
        let (tx, rx) = channel();
        let open = |updater: &mut Updater| {
            updater.window = Some(Window::Busy("…".into()));
            updater.job = Some(rx);
            updater.open_about();
        };
        let mut rig = rig(open, Settings::default());
        rig.key_press(egui::Key::Escape);
        rig.run_steps(2);
        assert!(matches!(rig.state().updater.as_ref().unwrap().window, Some(Window::Busy(_))));
        // only a download can be cancelled
        assert!(rig.query_by_label("Abbrechen").is_none());
        let progress = rig.state().updater.as_ref().unwrap().progress.clone();
        progress.size.store(9 << 20, Relaxed);
        rig.run_steps(3);
        click(&mut rig, "Abbrechen");
        assert!(progress.stop.load(Relaxed) && is_open(&rig));
        tx.send(Answer::Installed(Err(String::new()))).unwrap();
        rig.run_steps(1);
        assert!(!is_open(&rig) && !rig.state().updater.as_ref().unwrap().replaced());
    }

    #[test]
    fn the_button_has_room_beside_its_text_in_a_menu_bar_too() {
        let settings = Settings { found: "99.0.0".into(), ..Default::default() };
        let mut updater = Updater::new(PROGRAM);
        let mut bars = Vec::new();
        let font = egui::FontId::proportional(16.0);
        let mut rig = Harness::new_ui(|ui| {
            for shown in [&Settings::default(), &settings] {
                let bar = egui::MenuBar::new().ui(ui, |ui| {
                    ui.menu_button("Help", |_| ());
                    updater.button(ui, shown);
                });
                bars.push(bar.response.rect.height());
            }
        });
        // larger than egui's own, as in the programs; the bar must not grow with it
        rig.ctx.all_styles_mut(|style| _ = style.text_styles.insert(egui::TextStyle::Body, font.clone()));
        rig.run();
        let button = rig.get_by_label_contains("99.0.0");
        let text = PROGRAM.text("Version {} is here", &["99.0.0"]);
        let width = rig.ctx.fonts_mut(|fonts| fonts.layout_no_wrap(text, font.clone(), egui::Color32::WHITE).size().x);
        assert!(button.rect().width() >= width + 16.0, "{} for a text of {width}", button.rect().width());
        button.click();
        rig.run();
        drop(rig);
        assert!(updater.is_open());
        let [without, with] = bars[bars.len() - 2..] else { unreachable!() };
        assert!(with <= without, "the bar grows from {without} to {with}");
    }
}
