//! What takes up the space, as a page for programs with egui: drives to choose from, folders with file types and a map of
//! tiles, the largest files with a search, and duplicates.
//!
//! The view reads and shows. What a person wants done to the files comes back as [`Action`]:
//!
//! ```no_run
//! # fn stays(_: &space::tree::Tree, ids: &[u32]) -> Vec<Option<String>> { vec![None; ids.len()] }
//! # fn page(ui: &mut egui::Ui, view: &mut space_window::View) {
//! // once: let mut view = View::new(ctx, std::sync::Arc::new(stays));
//! for action in view.show(ui) {
//!     match action {
//!         space::Action::Copy(text) => ui.ctx().copy_text(text),
//!         space::Action::Delete { paths, way } => { /* on a thread, then view.session.deleted(outcomes) */ }
//!         _ => {}
//!     }
//! }
//! # }
//! ```

mod pages;
mod parts;
mod rows;

use egui::{Color32, Context, Key, Modifiers, Ui};
use egui_look::sizes;
use serde::{Deserialize, Serialize};
use space::map::{self, FREE, Map, Tile};
use space::search::{self, Hits, Order, Query};
use space::text::t;
use space::tree::{DIR, GONE, NONE, Tree};
use space::{Action, News, Session, Stays, Way};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

/// More rows than anyone scrolls through; the search finds the others.
pub(crate) const MOST_ROWS: usize = 100_000;

/// What the person has chosen for the view. The program keeps it when [`Action::Save`] comes.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub types: bool,
    pub map: bool,
    /// The names of the folders on the map.
    pub names: bool,
    /// Free space on the map.
    pub free: bool,
    /// Ask before something goes to the recycle bin. Deleting for good always asks.
    pub ask_bin: bool,
    /// Smaller files are left out of the search for duplicates.
    pub dup_least: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { types: true, map: true, names: true, free: false, ask_bin: true, dup_least: 1 << 20 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Folders,
    Files,
    Dups,
}

/// What a click asks for. Collected while drawing, done afterwards.
pub(crate) enum Do {
    Read(PathBuf),
    ReadAgain(u32),
    Stop,
    Home,
    Pick(u32, Modifiers),
    /// Choose it and show it in the tree.
    Show(u32),
    Toggle(u32),
    Delete(Way),
    Answer(bool),
    Zoom(u32),
    ZoomOut,
    Only(Option<u32>),
    FilesOf(u32),
    FindDups,
    StopDups,
    MarkSpare,
    Open,
    Reveal,
    CopyPath,
    Properties,
    /// Something the program does.
    Ask(Action),
}

/// Which entries are chosen, and where the keys are.
struct Chosen {
    ids: HashSet<u32>,
    cur: u32,
    /// Where choosing with Shift starts.
    anchor: u32,
    /// Counts the changes, for whoever keeps something made from it.
    version: u64,
    /// How many there are without those in another chosen one, and what they take up.
    sum: (usize, u64),
    /// The row where `cur` was before it went. The keys go on from there.
    was_at: usize,
}

/// The list of all files, or of those that match.
#[derive(Default)]
struct Files {
    query: String,
    only: Option<u32>,
    hits: Hits,
    order: Order,
    focus: bool,
    rx: Option<mpsc::Receiver<Hits>>,
    stale: bool,
}

/// What the map shows.
#[derive(Clone, Default, PartialEq)]
struct Shown {
    root: u32,
    size: [usize; 2],
    head: f32,
    dark: bool,
    only: Option<u32>,
    free: u64,
    /// Of the tree.
    version: u64,
}

#[derive(Default)]
struct Tiles {
    root: u32,
    map: Map,
    shown: Shown,
    tex: Option<egui::TextureHandle>,
    /// The next picture is drawn on another thread: a large drive takes longer than a frame.
    rx: Option<(mpsc::Receiver<Map>, Shown)>,
    /// The tiles of what is chosen, for this picture and this choice.
    chosen: (u64, Vec<Tile>),
}

/// Something to be read, with a button to close it.
struct Message {
    title: String,
    lines: Vec<String>,
    bad: bool,
}

/// The page. One lives as long as the program, so that what was read is still there when the person comes back to it.
pub struct View {
    pub settings: Settings,
    /// Reading, duplicates, signs and the results of deleting.
    pub session: Session,
    pub tab: Tab,
    /// The one the choice was made in.
    tab_before: Tab,
    begun: bool,
    sel: Chosen,
    open: HashSet<u32>,
    rows: Vec<(u32, u16)>,
    rows_stale: bool,
    order: Order,
    scroll: bool,
    files: Files,
    /// A line for each group, then its files.
    lines: Vec<Result<u32, usize>>,
    tiles: Tiles,
    only: Option<u32>,
    /// For each type its colour, and the types in the order of what they take up.
    colors: Vec<[u8; 3]>,
    types: Vec<u32>,
    /// The list of types, when its keys are asked for, and the type they are at.
    type_list: Option<egui::Id>,
    type_cur: u32,
    /// Bring that one into sight, and open its menu.
    type_moved: (bool, bool),
    /// Whether there was room for the types and for the map.
    room: (bool, bool),
    /// Open the menu of the current row.
    menu: bool,
    /// Counts the changes of the tree.
    version: u64,
    note: String,
    message: Option<Message>,
    list: Option<egui::Id>,
    widths: HashMap<&'static str, Vec<f32>>,
    todo: Vec<Do>,
    actions: Vec<Action>,
}

/// The colours of the file types, in the order of how much they take up. The last one is for all the others.
const TYPES: [[u8; 3]; 13] = [
    [59, 130, 246],
    [249, 146, 44],
    [38, 186, 98],
    [168, 96, 247],
    [236, 72, 100],
    [20, 184, 176],
    [232, 190, 32],
    [230, 90, 190],
    [132, 190, 40],
    [96, 110, 240],
    [190, 120, 70],
    [80, 190, 230],
    [130, 136, 148],
];

pub(crate) fn color([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Runs `work` on a thread of its own and wakes the window when it is done.
fn background<T: Send + 'static>(ctx: &Context, work: impl FnOnce() -> T + Send + 'static) -> mpsc::Receiver<T> {
    let ((tx, rx), ctx) = (mpsc::channel(), ctx.clone());
    std::thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

/// So many rows the keys go down, or up when it is negative.
fn step_by_keys(ctx: &Context) -> i64 {
    let all = 1 << 40;
    let keys = [
        (Key::ArrowDown, 1),
        (Key::ArrowUp, -1),
        (Key::PageDown, 20),
        (Key::PageUp, -20),
        (Key::Home, -all),
        (Key::End, all),
    ];
    let count = |i: &mut egui::InputState, k| {
        i.count_and_consume_key(Modifiers::NONE, k) + i.count_and_consume_key(Modifiers::SHIFT, k)
    };
    keys.into_iter().map(|(k, by)| by * ctx.input_mut(|i| count(i, k)) as i64).sum()
}

/// The keys for the menu of what the keys are at.
fn wants_menu(ctx: &Context) -> bool {
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Menu) || i.consume_key(Modifiers::SHIFT, Key::F10))
}

impl View {
    /// Nothing is read before the page is shown for the first time, and then only which drives there are. `stays` says
    /// what may not be deleted.
    pub fn new(ctx: &Context, stays: Stays) -> View {
        let ctx = ctx.clone();
        View {
            settings: Settings::default(),
            session: Session::new(stays, move || ctx.request_repaint()),
            tab: Tab::Folders,
            tab_before: Tab::Folders,
            begun: false,
            sel: Chosen { ids: HashSet::new(), cur: NONE, anchor: NONE, version: 0, sum: (0, 0), was_at: 0 },
            open: HashSet::new(),
            rows: Vec::new(),
            rows_stale: true,
            order: Order::default(),
            scroll: false,
            files: Files::default(),
            lines: Vec::new(),
            tiles: Tiles::default(),
            only: None,
            colors: Vec::new(),
            types: Vec::new(),
            type_list: None,
            type_cur: NONE,
            type_moved: (false, false),
            room: (true, true),
            menu: false,
            version: 0,
            note: String::new(),
            message: None,
            list: None,
            widths: HashMap::new(),
            todo: Vec::new(),
            actions: Vec::new(),
        }
    }

    /// Draws the page into all the room there is. Returns what the person wants the program to do.
    pub fn show(&mut self, ui: &mut Ui) -> Vec<Action> {
        if !std::mem::replace(&mut self.begun, true) {
            self.session.load_drives();
        }
        self.collect();
        if std::mem::replace(&mut self.tab_before, self.tab) != self.tab {
            self.only_seen();
        }
        self.keys(ui.ctx());
        self.act();
        self.make_rows();
        self.make_files(ui.ctx());
        self.page(ui);
        self.dialogs(ui.ctx());
        self.act();
        if self.session.is_waiting() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        std::mem::take(&mut self.actions)
    }

    /// Shows this folder or file. When it is not in the tree, the folder it must be in is read again, or, when it lies
    /// somewhere else, read instead of the tree.
    pub fn go_to(&mut self, path: &Path) {
        self.collect();
        self.session.go_to(path);
        self.collect();
    }

    /// The switches of the view, for the menu of a program that has one. True when something was changed: then the
    /// program keeps `settings`.
    pub fn options(&mut self, ui: &mut Ui) -> bool {
        let before = self.settings.clone();
        let (set, (types, map)) = (&mut self.settings, self.room);
        let small = t("braucht ein größeres Fenster", "needs a larger window");
        for (on, name, room) in [
            (&mut set.types, t("Dateitypen", "File types"), types),
            (&mut set.map, t("Kachelkarte", "Tile map"), map),
            (&mut set.names, t("Ordnernamen auf der Karte", "Folder names on the map"), true),
            (&mut set.free, t("Freier Speicher auf der Karte", "Free space on the map"), true),
            (&mut set.ask_bin, t("Vor dem Papierkorb nachfragen", "Ask before using the recycle bin"), true),
        ] {
            let name = if room { name.to_string() } else { format!("{name}, {small}") };
            ui.add_enabled_ui(room, |ui| egui_look::menu_check(ui, on, &name, ""));
        }
        *set != before
    }

    /// What can be done with what is chosen, for the menu of a program that has one.
    pub fn edit(&mut self, ui: &mut Ui) {
        let Some(tree) = self.session.tree().cloned() else { return };
        if self.sel.cur != NONE && !self.sel.ids.is_empty() {
            let (cur, in_list) = (self.sel.cur, self.tab != Tab::Folders);
            let mut rows = rows::Rows {
                session: &self.session,
                tree: &tree,
                sel: &self.sel,
                colors: &self.colors,
                todo: &mut self.todo,
            };
            rows.entry(ui, cur, in_list);
            ui.separator();
        }
        if parts::item(ui, true, t("Dateien suchen", "Search files"), t("Strg+F", "Ctrl+F")) {
            self.files.focus = true;
        }
    }

    /// The entries that are chosen, for a program that offers more to do with them.
    pub fn chosen(&self) -> Vec<PathBuf> {
        let Some(tree) = self.session.tree() else { return Vec::new() };
        self.outermost(tree).into_iter().map(|i| tree.path_of(i)).collect()
    }

    fn outermost(&self, tree: &Tree) -> Vec<u32> {
        Session::outermost(tree, self.sel.ids.iter().copied())
    }

    fn tell(&mut self, title: impl Into<String>, lines: Vec<String>, bad: bool) {
        self.message = Some(Message { title: title.into(), lines, bad });
    }

    // ---- what other threads bring

    fn collect(&mut self) {
        for news in self.session.news() {
            match news {
                News::Drives => {}
                News::Read => self.begin(),
                News::Changed => self.changed(),
                News::Failed(title, why) => self.tell(title, vec![why], true),
                // the root is in sight anyway, and nobody means to choose everything
                News::Found(id) if self.session.tree().is_some_and(|t| t.root == id) => self.tab = Tab::Folders,
                News::Found(id) => self.reveal(id),
                News::Dups => self.make_lines(),
                News::Asked => self.asked(),
                News::Deleted(report) => self.deleted(report),
            }
        }
        if let Some(hits) = self.files.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.files.rx = None;
            // after something was deleted the list may still name what is gone
            if !self.files.stale {
                self.files.hits = hits;
                self.only_seen();
            }
        }
    }

    /// There is a new tree.
    fn begin(&mut self) {
        let Some(tree) = self.session.tree().cloned() else { return };
        self.open = HashSet::from([tree.root]);
        self.files = Files { order: self.files.order, ..Default::default() };
        self.tiles = Tiles { root: tree.root, tex: self.tiles.tex.take(), ..Default::default() };
        (self.only, self.scroll, self.sel.was_at, self.type_cur) = (None, false, 0, NONE);
        self.choose([]);
        (self.sel.cur, self.sel.anchor) = (tree.root, tree.root);
        self.note.clear();
        self.colors.clear();
        self.changed();
    }

    /// The tree is a different one now: everything made from it is made again.
    fn changed(&mut self) {
        let Some(tree) = self.session.tree().cloned() else { return };
        self.version += 1;
        self.sel.ids.retain(|&i| !tree.node(i).is(GONE));
        if self.sel.cur != NONE && tree.node(self.sel.cur).is(GONE) {
            // the lists still are as they were before
            let before = self.in_front().into_iter().take_while(|&i| i != self.sel.cur);
            self.sel.was_at = before.filter(|&i| !tree.node(i).is(GONE)).count();
            self.sel.cur = NONE;
        }
        self.sum_up();
        if tree.node(self.tiles.root).is(GONE) {
            self.tiles.root = tree.root;
        }
        let ext = |e: u32| &tree.exts[e as usize];
        self.types = (0..tree.exts.len() as u32).filter(|&e| ext(e).files > 0).collect();
        self.types.sort_by_key(|&e| std::cmp::Reverse((ext(e).alloc, ext(e).files)));
        let (last, first) = (TYPES[TYPES.len() - 1], &TYPES[..TYPES.len() - 1]);
        // a type keeps its colour as long as the tree is there, whatever is deleted; one that is new gets one that is left
        let known = self.colors.len();
        self.colors.resize(tree.exts.len(), last);
        let used: Vec<[u8; 3]> = self.types.iter().map(|&e| self.colors[e as usize]).collect();
        let free = first.iter().filter(|c| !used.contains(c));
        // files without an ending say nothing: they stay grey
        for (&e, &c) in self.types.iter().filter(|&&e| e as usize >= known && !ext(e).name.is_empty()).zip(free) {
            self.colors[e as usize] = c;
        }
        (self.rows_stale, self.files.stale) = (true, true);
        self.make_lines();
    }

    fn make_lines(&mut self) {
        let groups = self.session.groups().unwrap_or_default().iter().enumerate();
        let lines = groups.flat_map(|(g, x)| std::iter::once(Err(g)).chain(x.ids.iter().map(|&i| Ok(i))));
        self.lines = lines.take(MOST_ROWS).collect();
        if self.tab == Tab::Dups {
            self.only_seen();
        }
    }

    fn asked(&mut self) {
        let Some(q) = self.session.question() else { return };
        if q.ids.is_empty() {
            let tree = self.session.tree().cloned();
            let lines = q
                .stays
                .iter()
                .filter_map(|(id, why)| Some([tree.as_ref()?.path_of(*id).display().to_string(), why.clone()]));
            let lines = lines.take(20).flatten().collect();
            self.session.answer(false);
            return self.tell(t("Bleibt besser stehen", "Better left alone"), lines, false);
        }
        if q.way == Way::Bin && !self.settings.ask_bin && !q.is_serious() {
            self.todo.push(Do::Answer(true));
        }
    }

    fn deleted(&mut self, report: space::Report) {
        self.note = report.done;
        if self.session.tree().is_none() && !self.note.is_empty() {
            self.tell(t("Fertig", "Done"), vec![self.note.clone()], false);
        }
        if !report.problems.is_empty() {
            let lines = report.problems.iter().flat_map(|(why, path)| [path.display().to_string(), why.clone()]);
            let title = t("Nicht alles ließ sich löschen", "Not everything could be deleted");
            self.tell(title, lines.filter(|l| !l.is_empty()).collect(), true);
        }
    }

    // ---- lists

    fn make_rows(&mut self) {
        let Some(tree) = self.session.tree() else { return };
        if std::mem::take(&mut self.rows_stale) {
            self.rows = self.rows_of(tree, tree.root, 0);
        }
    }

    /// The row of an entry and, of an open folder, those of what is in it.
    fn rows_of(&self, tree: &Tree, id: u32, deep: u16) -> Vec<(u32, u16)> {
        let mut rows = Vec::new();
        let mut stack = vec![(id, deep)];
        while let Some((id, deep)) = stack.pop() {
            rows.push((id, deep));
            if self.open.contains(&id) {
                let mut kids = tree.kids(id).to_vec();
                // they come sorted by what they take up
                if self.order != Order::default() {
                    self.order.sort(tree, &mut kids);
                }
                stack.extend(kids.iter().rev().map(|&k| (k, deep.saturating_add(1))));
            }
        }
        rows
    }

    /// Opens or closes a folder of the tree. Only its own rows are made: there can be a million others.
    fn toggle(&mut self, id: u32) {
        let Some(tree) = self.session.tree() else { return };
        if !self.open.remove(&id) {
            self.open.insert(id);
        }
        let Some(at) = self.rows.iter().position(|r| r.0 == id).filter(|_| !self.rows_stale) else { return };
        let deep = self.rows[at].1;
        let end = self.rows[at + 1..].iter().position(|r| r.1 <= deep).map_or(self.rows.len(), |n| at + 1 + n);
        let new = self.rows_of(tree, id, deep);
        self.rows.splice(at..end, new);
        if !self.open.contains(&id) {
            self.only_seen();
        }
    }

    fn make_files(&mut self, ctx: &Context) {
        let Some(tree) = self.session.tree().cloned() else { return };
        if self.tab != Tab::Files || self.files.rx.is_some() || !std::mem::take(&mut self.files.stale) {
            return;
        }
        let (query, only, order) = (Query::new(&self.files.query), self.files.only, self.files.order);
        self.files.rx = Some(background(ctx, move || search::files(&tree, &query, only, order, MOST_ROWS)));
    }

    /// The picture of the tiles for so many pixels. It is made on another thread; until then the last one is shown.
    fn make_map(&mut self, ctx: &Context, size: [usize; 2], scale: f32, dark: bool) {
        let Some(tree) = self.session.tree().cloned() else { return };
        if let Some(mut map) = self.tiles.rx.as_ref().and_then(|(rx, _)| rx.try_recv().ok())
            && let Some((_, shown)) = self.tiles.rx.take()
            // the tree may have changed meanwhile, and what is gone must not be clicked
            && shown.version == self.version
        {
            let pixels = std::mem::take(&mut map.pixels);
            let image = egui::ColorImage::from_rgba_premultiplied(map.size, pixels.as_flattened());
            match &mut self.tiles.tex {
                Some(tex) => tex.set(image, egui::TextureOptions::NEAREST),
                none => *none = Some(ctx.load_texture("tiles", image, egui::TextureOptions::NEAREST)),
            }
            (self.tiles.map, self.tiles.shown, self.tiles.chosen.0) = (map, shown, u64::MAX);
        }
        let whole = self.tiles.root == tree.root;
        let want = Shown {
            root: self.tiles.root,
            size,
            head: if self.settings.names { (16.0 * scale).round() } else { 0.0 },
            dark,
            only: self.only,
            free: self.session.drive().filter(|_| self.settings.free && whole).map_or(0, |d| d.free),
            version: self.version,
        };
        // while a border is being dragged, the old picture is stretched
        let moving = Shown { size, ..self.tiles.shown.clone() } == want
            && self.tiles.tex.is_some()
            && ctx.input(|i| i.pointer.primary_down());
        if want == self.tiles.shown || moving || self.tiles.rx.is_some() {
            return;
        }
        let look = map::Look {
            colors: self.colors.clone(),
            only: want.only,
            head: want.head,
            back: if dark { [20; 3] } else { [236; 3] },
            frame: if dark { [52, 55, 62] } else { [206, 211, 219] },
            free: want.free,
        };
        let root = want.root;
        self.tiles.rx = Some((background(ctx, move || map::draw(&tree, root, size, &look)), want));
    }

    // ---- choosing

    /// The rows of the list in front, for choosing from one to another with Shift.
    fn in_front(&self) -> Vec<u32> {
        match self.tab {
            Tab::Folders => self.rows.iter().map(|r| r.0).collect(),
            Tab::Files => self.files.hits.ids.clone(),
            Tab::Dups => self.lines.iter().filter_map(|l| l.ok()).collect(),
        }
    }

    /// Of what is chosen, only what is in the list in front stays so. Otherwise a key could delete what nobody sees.
    fn only_seen(&mut self) {
        if self.sel.ids.is_empty() && self.sel.cur == NONE {
            return;
        }
        self.make_rows();
        let (front, before) = (self.in_front(), self.sel.ids.len());
        if !front.contains(&self.sel.cur) {
            (self.sel.cur, self.sel.anchor) = (NONE, NONE);
        }
        let seen: HashSet<u32> = front.into_iter().filter(|i| self.sel.ids.contains(i)).collect();
        if seen.len() != before {
            self.choose(seen);
        }
    }

    fn choose(&mut self, ids: impl IntoIterator<Item = u32>) {
        self.sel.ids = ids.into_iter().collect();
        self.sum_up();
    }

    /// Every frame asks for the sum, and there can be a hundred thousand.
    fn sum_up(&mut self) {
        self.sel.version += 1;
        self.sel.sum = self.session.tree().map_or((0, 0), |tree| {
            let ids = self.outermost(tree);
            (ids.len(), ids.iter().map(|&i| tree.node(i).alloc).fold(0, u64::saturating_add))
        });
    }

    fn pick(&mut self, id: u32, m: Modifiers) {
        self.note.clear();
        if m.shift && self.sel.anchor != NONE {
            let rows = self.in_front();
            let at = |i| rows.iter().position(|&r| r == i);
            if let (Some(a), Some(b)) = (at(self.sel.anchor), at(id)) {
                let more = rows[a.min(b)..=a.max(b)].iter().copied();
                if m.command {
                    self.sel.ids.extend(more);
                    self.sum_up();
                } else {
                    self.choose(more);
                }
                self.sel.cur = id;
                return;
            }
        }
        if m.command {
            if !self.sel.ids.remove(&id) {
                self.sel.ids.insert(id);
            }
            self.sum_up();
        } else {
            self.choose([id]);
        }
        (self.sel.cur, self.sel.anchor) = (id, id);
    }

    fn reveal(&mut self, id: u32) {
        let Some(tree) = self.session.tree().cloned() else { return };
        for a in tree.above(id) {
            if !self.open.contains(&a) {
                self.toggle(a);
            }
        }
        (self.tab, self.tab_before) = (Tab::Folders, Tab::Folders);
        self.pick(id, Modifiers::NONE);
        self.scroll = true;
    }

    fn cur_path(&self) -> Option<PathBuf> {
        self.session.tree().filter(|_| self.sel.cur != NONE).map(|t| t.path_of(self.sel.cur))
    }

    // ---- keys

    fn keys(&mut self, ctx: &Context) {
        let dialog = ctx.memory(|m| m.top_modal_layer().is_some());
        if dialog || self.message.is_some() || self.session.question().is_some() || self.session.tree().is_none() {
            return;
        }
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if hit(Modifiers::COMMAND, Key::F) {
            self.files.focus = true;
        }
        if hit(Modifiers::NONE, Key::F5) {
            self.todo.push(Do::ReadAgain(self.session.tree().map_or(0, |t| t.root)));
        }
        let focused = ctx.memory(|m| m.focused());
        if egui::Popup::is_any_open(ctx) {
            return;
        }
        if focused.is_some() && focused == self.type_list {
            return self.type_keys(ctx);
        }
        // what is typed into a field or meant for a button is not for the list
        if focused.is_some_and(|id| Some(id) != self.list) {
            return;
        }
        if hit(Modifiers::SHIFT, Key::Delete) {
            self.todo.push(Do::Delete(Way::ForGood));
        } else if hit(Modifiers::NONE, Key::Delete) {
            self.todo.push(Do::Delete(Way::Bin));
        }
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
            self.todo.push(Do::CopyPath);
        }
        if self.session.offers.properties && hit(Modifiers::ALT, Key::Enter) {
            self.todo.push(Do::Properties);
        } else if hit(Modifiers::NONE, Key::Enter) {
            self.enter();
        }
        if hit(Modifiers::NONE, Key::Backspace) {
            self.todo.push(Do::ZoomOut);
        }
        if wants_menu(ctx) && self.sel.cur != NONE {
            if !self.sel.ids.contains(&self.sel.cur) {
                self.pick(self.sel.cur, Modifiers::NONE);
            }
            self.menu = true;
        }
        self.move_by_keys(ctx);
    }

    /// The keys in the list of types.
    fn type_keys(&mut self, ctx: &Context) {
        let at = self.types.iter().position(|&e| e == self.type_cur).unwrap_or(0) as i64;
        let step = step_by_keys(ctx);
        let Some(&cur) = self.types.get((at + step).clamp(0, (self.types.len() as i64 - 1).max(0)) as usize) else {
            return;
        };
        self.type_cur = cur;
        self.type_moved = (step != 0, wants_menu(ctx));
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
            self.todo.push(Do::Only((self.only != Some(cur)).then_some(cur)));
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            self.todo.push(Do::FilesOf(cur));
        }
    }

    /// Opens a folder in the tree. A file is only shown: Enter comes too easily for starting programs.
    fn enter(&mut self) {
        let Some(tree) = self.session.tree().filter(|_| self.sel.cur != NONE) else { return };
        let dir = tree.node(self.sel.cur).is_dir() && self.tab == Tab::Folders;
        self.todo.push(if dir { Do::Toggle(self.sel.cur) } else { Do::Reveal });
    }

    fn move_by_keys(&mut self, ctx: &Context) {
        let step = step_by_keys(ctx);
        if step != 0 {
            let rows = self.in_front();
            if !rows.is_empty() {
                // below what went is what now stands in its place
                let gone = self.sel.was_at as i64 - i64::from(step > 0);
                let at = rows.iter().position(|&r| r == self.sel.cur).map_or(gone, |at| at as i64);
                let at = (at + step).clamp(0, rows.len() as i64 - 1);
                let shift = ctx.input(|i| i.modifiers.shift);
                self.pick(rows[at as usize], if shift { Modifiers::SHIFT } else { Modifiers::NONE });
                self.scroll = true;
                if let Some(list) = self.list {
                    ctx.memory_mut(|m| {
                        m.request_focus(list);
                        // otherwise the same key would lead on to the widget below
                        m.move_focus(egui::FocusDirection::None);
                    });
                }
            }
        }
        if self.tab == Tab::Folders {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight)) {
                self.go_in();
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowLeft)) {
                self.go_out();
            }
        }
    }

    /// Opens the folder; when it is open already, goes to the first entry in it.
    fn go_in(&mut self) {
        let cur = self.sel.cur;
        let Some(tree) = self.session.tree().filter(|t| cur != NONE && t.node(cur).is_dir()) else { return };
        let first = self.rows_after(cur).or(tree.kids(cur).first().copied());
        if !self.open.contains(&cur) {
            self.toggle(cur);
        } else if let Some(k) = first {
            self.pick(k, Modifiers::NONE);
            self.scroll = true;
        }
    }

    /// The first entry of an open folder in the order that is shown.
    fn rows_after(&self, id: u32) -> Option<u32> {
        let at = self.rows.iter().position(|r| r.0 == id)?;
        let next = self.rows.get(at + 1).filter(|next| next.1 > self.rows[at].1)?;
        Some(next.0)
    }

    /// Closes the folder; when it is closed already, goes to the one it lies in.
    fn go_out(&mut self) {
        let Some(tree) = self.session.tree().filter(|_| self.sel.cur != NONE) else { return };
        let parent = tree.node(self.sel.cur).parent;
        if self.open.contains(&self.sel.cur) {
            self.toggle(self.sel.cur);
        } else if parent != NONE {
            self.pick(parent, Modifiers::NONE);
            self.scroll = true;
        }
    }

    // ---- what was asked for

    fn act(&mut self) {
        for a in std::mem::take(&mut self.todo) {
            self.one(a);
        }
    }

    fn one(&mut self, a: Do) {
        match a {
            Do::Read(path) => self.read(path),
            Do::ReadAgain(id) => {
                self.note.clear();
                self.session.read_again(id);
            }
            Do::Stop => self.session.stop(),
            Do::Home => self.session.close(),
            Do::Pick(id, m) => self.pick(id, m),
            Do::Show(id) => self.reveal(id),
            Do::Toggle(id) => self.toggle(id),
            Do::Delete(way) => {
                let ids = self.session.tree().map_or(Vec::new(), |t| self.outermost(t));
                self.session.ask(ids, way);
            }
            Do::Answer(yes) => self.actions.extend(self.session.answer(yes)),
            Do::Zoom(id) => self.zoom(|t| if t.node(id).is_dir() { id } else { t.node(id).parent }),
            Do::ZoomOut => {
                let now = self.tiles.root;
                self.zoom(|t| t.node(now).parent);
            }
            Do::Only(e) => self.only = e,
            Do::FilesOf(e) => (self.files.only, self.files.stale, self.tab) = (Some(e), true, Tab::Files),
            Do::FindDups => {
                self.session.find_dups(self.settings.dup_least);
                self.make_lines();
            }
            Do::StopDups => self.session.stop_dups(),
            Do::MarkSpare => self.mark_spare(),
            Do::Open => self.actions.extend(self.cur_path().map(Action::Open)),
            Do::Reveal => self.actions.extend(self.cur_path().map(Action::Reveal)),
            Do::Properties => self.actions.extend(self.cur_path().map(Action::Properties)),
            Do::CopyPath => self.copy_path(),
            Do::Ask(action) => self.actions.push(action),
        }
    }

    /// A drive that wants administrator rights is for the program first, if it can ask for them.
    fn read(&mut self, path: PathBuf) {
        let wants = self.session.offers.elevate_first && !space::scan::is_admin();
        if wants && self.session.drives.iter().any(|d| d.path == path && d.wants_admin()) {
            return self.actions.push(Action::Elevate(path));
        }
        self.session.read(&path);
    }

    fn copy_path(&mut self) {
        let Some(tree) = self.session.tree().filter(|_| !self.sel.ids.is_empty()) else { return };
        let mut all: Vec<_> = self.sel.ids.iter().map(|&i| tree.path_of(i).display().to_string()).collect();
        all.sort();
        self.actions.push(Action::Copy(all.join(if cfg!(windows) { "\r\n" } else { "\n" })));
        self.note = t("Pfad kopiert.", "Path copied.").into();
    }

    fn zoom(&mut self, to: impl Fn(&Tree) -> u32) {
        if let Some(id) = self.session.tree().map(|t| to(t)).filter(|&id| id != NONE) {
            self.tiles.root = id;
        }
    }

    /// Of each group all but the newest file.
    fn mark_spare(&mut self) {
        let (Some(tree), Some(groups)) = (self.session.tree(), self.session.groups()) else { return };
        let ids: Vec<u32> = groups.iter().flat_map(|g| g.all_but_newest(tree)).collect();
        self.sel.cur = ids.first().copied().unwrap_or(NONE);
        self.sel.anchor = self.sel.cur;
        self.choose(ids);
    }

    fn label_of(&self, tree: &Tree, id: u32) -> String {
        use space::text::{bytes, files};
        if id == FREE {
            let free = self.session.drive().map_or(0, |d| d.free);
            return format!("{}\n{}", t("Freier Speicher", "Free space"), bytes(free));
        }
        let n = tree.node(id);
        let mut s = format!("{}\n{}", tree.path_of(id).display(), bytes(n.alloc));
        if n.is(DIR) {
            s += &format!(" · {}", files(n.files as u64));
        }
        s
    }

    fn text_size(ui: &Ui) -> f32 {
        sizes(ui.ctx()).text
    }
}

#[cfg(test)]
mod tests;
