//! What stands in the rows of the lists, and the menu of an entry.

use crate::parts::{ARROW, icons, number, paint_row, say, share_cell, swatch, text};
use crate::{Chosen, Do, color};
use egui::accesskit::Role;
use egui::{Align2, Color32, Modifiers, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use egui_look::{context_menu, icon, pal, step};
use space::text::{bytes, count, date, files, percent, t};
use space::tree::{CLOUD, DENIED, HIDDEN, JUNCTION, LINK, NONE, Tree};
use space::{Action, Session, Way};

use crate::parts::item;

/// Folders are yellow everywhere.
const FOLDER_COLOR: Color32 = Color32::from_rgb(232, 176, 60); // look: one of the colours in the list, like those of the types

/// What a row needs to know beside its entry.
pub(crate) struct Rows<'a> {
    pub session: &'a Session,
    pub tree: &'a Tree,
    pub sel: &'a Chosen,
    pub colors: &'a [[u8; 3]],
    pub todo: &'a mut Vec<Do>,
}

pub(crate) fn reveal_name() -> &'static str {
    if cfg!(windows) {
        t("Im Explorer zeigen", "Show in Explorer")
    } else {
        t("Im Dateimanager zeigen", "Show in the file manager")
    }
}

impl Rows<'_> {
    fn is_chosen(&self, id: u32) -> bool {
        self.sel.ids.contains(&id)
    }

    /// Weak text would be hard to read on a chosen row.
    fn weak(&self, ui: &Ui, id: u32) -> Color32 {
        if self.is_chosen(id) { ui.visuals().text_color() } else { pal(ui).weak }
    }

    /// What a program that reads the screen aloud says about the row.
    fn say(&self, r: &Response, id: u32, share: Option<f64>, open: bool) {
        say(r, Role::Row, self.is_chosen(id), || {
            let n = self.tree.node(id);
            let mut all = vec![self.tree.name(id).into_owned(), bytes(n.alloc)];
            all.extend(share.map(percent));
            if n.is_dir() {
                all.extend([t("Ordner", "folder").into(), files(n.files as u64)]);
            }
            all.extend(self.sign_of(id).map(|s| s.1.into()));
            all.extend(self.session.mark(id).map(|m| format!("{}, {}", m.text, bytes(m.bytes))));
            all.extend(self.below(id, open).map(|(text, sum)| format!("{text}, {}", bytes(sum))));
            all.join(", ")
        });
    }

    /// What the signs in a folder say together that is closed, so that nobody has to open them all to find one.
    fn below(&self, id: u32, open: bool) -> Option<(String, u64)> {
        let (text, sum) = self.session.marks_below(id).filter(|_| !open)?;
        Some((format!("{} {text}", t("Darin:", "Inside:")), sum))
    }

    /// The sign for what is special about an entry, and what it means.
    fn sign_of(&self, id: u32) -> Option<(&'static str, &'static str)> {
        let n = self.tree.node(id);
        if n.is(DENIED) {
            Some((icon::LOCK_SIMPLE, t("Der Zugriff ist gesperrt", "Access is denied")))
        } else if n.is(CLOUD) {
            Some((
                icon::CLOUD,
                t(
                    "Wird mit der Cloud abgeglichen, Löschen gilt überall",
                    "Synced with a cloud, deleting works everywhere",
                ),
            ))
        } else if n.is(JUNCTION) {
            Some((icon::LINK, t("Führt an einen anderen Ort", "Leads to another place")))
        } else if n.is(LINK) {
            Some((
                icon::LINK,
                t("Weiterer Name einer Datei, belegt nichts", "Another name of a file, takes up nothing"),
            ))
        } else {
            None
        }
    }

    fn name_cell(&mut self, ui: &Ui, r: &Response, cell: Rect, at: Pos2, id: u32, open: bool) {
        let (tree, p) = (self.tree, pal(ui));
        let (n, weak) = (tree.node(id), self.weak(ui, id));
        let clip = ui.painter().with_clip_rect(cell);
        if n.is_dir() {
            let whole = n.parent == NONE && space::scan::is_drive(&tree.path);
            let sign = if whole { icon::HARD_DRIVE } else { icon::FOLDER };
            clip.text(at + vec2(8.0, 0.0), Align2::CENTER_CENTER, sign, icons(14.0), FOLDER_COLOR);
        } else if cell.contains(at) {
            swatch(ui, at + vec2(8.0, 0.0), self.colors.get(n.ext as usize).map_or(p.weak, |&c| color(c)));
        }
        let mut room = cell;
        let (mark, below) = (self.session.mark(id), self.below(id, open));
        if let Some(sum) = mark.map(|m| m.bytes).or(below.as_ref().map(|b| b.1)) {
            // beside the name, but never in its place
            let ink = if mark.is_some() { p.good } else { weak };
            let g = ui.painter().layout_no_wrap(
                format!("{} {}", icon::BROOM, bytes(sum)),
                egui::FontId::proportional(crate::parts::body(ui) - 2.0),
                ink,
            );
            let size = g.size() + vec2(step::M, 2.0);
            if cell.right() - at.x > size.x + 60.0 {
                let name = crate::parts::width(ui, tree.name(id)) + 28.0;
                let x = (at.x + name).min(cell.right() - size.x - step::XS);
                let pill = Rect::from_min_size(pos2(x, cell.center().y - size.y / 2.0), size);
                room.max.x = pill.left() - step::XS;
                match (mark, below) {
                    (Some(mark), _) => {
                        let b = ui.interact(pill, r.id.with("mark"), Sense::CLICK);
                        b.widget_info(|| {
                            WidgetInfo::labeled(Role::Button, true, format!("{}, {}", mark.text, bytes(mark.bytes)))
                        });
                        let fill = if b.hovered() { p.hover } else { p.card };
                        let line = Stroke::new(1.0, if b.hovered() { p.good } else { p.line });
                        clip.rect(pill, size.y / 2.0, fill, line, StrokeKind::Inside);
                        if b.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&mark.text).clicked() {
                            self.todo.push(Do::Ask(Action::Mark(mark.id)));
                        }
                    }
                    // only a hint: a click opens the folder, as everywhere in the row
                    (None, Some((text, _))) if ui.rect_contains_pointer(pill) => {
                        r.clone().on_hover_text_at_pointer(text);
                    }
                    _ => {}
                }
                clip.galley(pill.center() - g.size() / 2.0, g, ink);
            }
        }
        let sign = self.sign_of(id);
        if sign.is_some() {
            room.max.x -= 20.0;
        }
        let ink = if n.is(HIDDEN) { weak } else { p.text };
        let end = text(ui, room, at.x + 20.0, &tree.name(id), ink);
        if let Some((sign, _)) = sign {
            let c = if n.is(DENIED) { p.warn } else { weak };
            clip.text(pos2(end + 12.0, at.y), Align2::CENTER_CENTER, sign, icons(11.0), c);
        }
    }

    /// A row of the tree.
    pub fn folder(&mut self, ui: &mut Ui, cells: &[Rect], r: &Response, id: u32, deep: u16, open: bool) {
        let (tree, chosen) = (self.tree, self.is_chosen(id));
        let n = tree.node(id);
        let whole = if n.parent == NONE { n.alloc } else { tree.node(n.parent).alloc };
        let share = if whole == 0 { 0.0 } else { n.alloc as f64 / whole as f64 };
        let has_kids = !tree.kids(id).is_empty();
        self.say(r, id, Some(share), open);
        r.ctx.accesskit_node_builder(r.id, |node| {
            node.set_level(deep as usize + 1);
            if has_kids {
                node.set_expanded(open);
            }
        });
        paint_row(ui, r, chosen, id == self.sel.cur);
        // however deep it is, something of the name is seen
        let x = cells[0].left() + (step::XS + deep as f32 * 16.0).min(cells[0].width() * 0.6);
        let weak = self.weak(ui, id);
        if has_kids {
            let sign = if open { icon::CARET_DOWN } else { icon::CARET_RIGHT };
            let at = pos2(x + ARROW / 2.0, cells[0].center().y);
            ui.painter().with_clip_rect(cells[0]).text(at, Align2::CENTER_CENTER, sign, icons(9.0), weak);
        }
        self.name_cell(ui, r, cells[0], pos2(x + ARROW + 2.0, cells[0].center().y), id, open);
        if let Some(&c) = cells.get(1) {
            share_cell(ui, c, share);
        }
        let of_dir = |v: u32| if n.is_dir() { count(v as u64) } else { String::new() };
        let numbers = [bytes(n.alloc), of_dir(n.files), date(n.mtime), bytes(n.size), of_dir(n.dirs)];
        for (c, s) in cells.iter().skip(2).zip(numbers) {
            number(ui, *c, s, weak);
        }
        let on_arrow = has_kids && r.interact_pointer_pos().is_some_and(|m| (x..x + ARROW).contains(&m.x));
        if r.clicked() && on_arrow {
            self.todo.push(Do::Toggle(id));
        } else if r.double_clicked() {
            self.todo.push(if n.is_dir() { Do::Toggle(id) } else { Do::Open });
        } else if r.clicked() {
            self.todo.push(Do::Pick(id, ui.input(|i| i.modifiers)));
        }
        self.menu(r, id, false);
    }

    /// A row in the list of files or of duplicates.
    pub fn file(&mut self, ui: &mut Ui, cells: &[Rect], r: &Response, id: u32) {
        let (tree, chosen) = (self.tree, self.is_chosen(id));
        let (n, weak) = (tree.node(id), self.weak(ui, id));
        self.say(r, id, None, true);
        paint_row(ui, r, chosen, id == self.sel.cur);
        self.name_cell(ui, r, cells[0], pos2(cells[0].left() + 6.0, r.rect.center().y), id, true);
        if let Some(&c) = cells.get(1) {
            let path = tree.path_of(n.parent);
            let inside = path.strip_prefix(&tree.path).unwrap_or(&path);
            text(ui, c, c.left() + step::S, &inside.display().to_string(), weak);
        }
        for (c, s) in cells.iter().skip(2).zip([bytes(n.alloc), date(n.mtime), bytes(n.size)]) {
            number(ui, *c, s, weak);
        }
        if r.double_clicked() {
            self.todo.push(Do::Open);
        } else if r.clicked() {
            self.todo.push(Do::Pick(id, ui.input(|i| i.modifiers)));
        }
        self.menu(r, id, true);
    }

    fn menu(&mut self, r: &Response, id: u32, in_list: bool) {
        // a right click on something else chooses it first
        if r.secondary_clicked() && !self.is_chosen(id) {
            self.todo.push(Do::Pick(id, Modifiers::NONE));
        }
        context_menu(r, |ui| self.entry(ui, id, in_list));
    }

    /// What can be done with the chosen entries; `id` is the one that was clicked.
    pub fn entry(&mut self, ui: &mut Ui, id: u32, in_list: bool) {
        let (dir, busy) = (self.tree.node(id).is_dir(), self.session.is_busy());
        let properties = self.session.offers.properties;
        let mut line = |ui: &mut Ui, on: bool, name: &str, key: &str, act: Do| {
            if item(ui, on, name, key) {
                self.todo.push(act);
            }
        };
        if let Some(mark) = self.session.mark(id) {
            let name = format!("{}: {}", mark.text, bytes(mark.bytes));
            line(ui, true, &name, "", Do::Ask(Action::Mark(mark.id)));
            ui.separator();
        }
        let bin = t("In den Papierkorb", "Move to the recycle bin");
        line(ui, !busy, bin, t("Entf", "Del"), Do::Delete(Way::Bin));
        let good = t("Endgültig löschen …", "Delete for good …");
        line(ui, !busy, good, t("Umschalt+Entf", "Shift+Del"), Do::Delete(Way::ForGood));
        ui.separator();
        line(ui, true, t("Öffnen", "Open"), "", Do::Open);
        line(ui, true, reveal_name(), "", Do::Reveal);
        line(ui, true, t("Pfad kopieren", "Copy the path"), t("Strg+C", "Ctrl+C"), Do::CopyPath);
        if properties {
            line(ui, true, t("Eigenschaften", "Properties"), "Alt+Enter", Do::Properties);
        }
        if in_list {
            ui.separator();
            line(ui, true, t("Im Ordnerbaum zeigen", "Show in the folder tree"), "", Do::Show(id));
        } else if dir {
            ui.separator();
            line(ui, true, t("Auf der Karte vergrößern", "Zoom in on the map"), "", Do::Zoom(id));
            let again = t("Diesen Ordner neu einlesen", "Read this folder again");
            line(ui, !busy, again, "", Do::ReadAgain(id));
        }
    }
}
