//! What takes up the space, as a view for programs with ratatui: choose a drive, walk through its folders, search the
//! largest files, find duplicates. It uses the sixteen colours of the terminal, so that it fits light and dark ones.
//!
//! The view reads and shows. What a person wants done to the files comes back as [`Action`]:
//!
//! ```no_run
//! # fn stays(_: &space::tree::Tree, ids: &[u32]) -> Vec<Option<String>> { vec![None; ids.len()] }
//! # fn go(term: &mut ratatui::DefaultTerminal, key: ratatui::crossterm::event::KeyEvent) -> std::io::Result<()> {
//! let mut view = space_terminal::View::new(std::sync::Arc::new(stays), || {});
//! term.draw(|f| view.draw(f, f.area()))?; // and again while `view.is_waiting()`, about 30 times a second
//! if !view.key(key) { /* the key is for the program */ }
//! for action in view.actions() { /* do it, then view.session.deleted(outcomes) */ }
//! # Ok(())
//! # }
//! ```

mod draw;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use space::search::{self, Order, Query};
use space::text::t;
use space::tree::{GONE, NONE, Tree};
use space::{Action, News, Session, Stays, Way};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// More rows than anyone scrolls through; the search finds the others.
const MOST_ROWS: usize = 10_000;

/// Which list is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    Folders,
    /// The largest files of all folders.
    Files,
    /// Files with the same content.
    Dups,
}

/// The view. One lives as long as the program, so that what was read is still there when the person comes back to it.
pub struct View {
    /// Reading, duplicates, signs and the results of deleting.
    pub session: Session,
    /// Smaller files are left out of the search for duplicates.
    pub dup_least: u64,
    begun: bool,
    /// The folder that is shown.
    dir: u32,
    show: Show,
    query: String,
    typing: bool,
    rows: Vec<u32>,
    /// How many files fit the search and what they take up.
    found: (usize, u64),
    at: usize,
    /// The first row on the screen, and how many fit.
    top: usize,
    high: usize,
    /// What was done.
    note: String,
    /// Stands in front of everything until it was read.
    message: Option<Message>,
    /// For each row its group.
    group_of: Vec<usize>,
    /// The duplicates to be deleted together.
    marked: HashSet<u32>,
    actions: Vec<Action>,
}

/// Something to be read: why something stayed, or the keys.
struct Message {
    title: String,
    lines: Vec<(Kind, String)>,
    /// The first line that is shown.
    top: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plain,
    /// Why it stayed.
    Why,
    /// What stayed.
    Path,
}

impl View {
    /// Nothing is read before the view is drawn for the first time, and then only which drives there are. `stays` says
    /// what may not be deleted. `wake` is called from other threads when something is there to be drawn.
    pub fn new(stays: Stays, wake: impl Fn() + Send + Sync + 'static) -> View {
        View {
            session: Session::new(stays, wake),
            dup_least: 1 << 20,
            begun: false,
            dir: 0,
            show: Show::default(),
            query: String::new(),
            typing: false,
            rows: Vec::new(),
            found: (0, 0),
            at: 0,
            top: 0,
            high: 0,
            note: String::new(),
            message: None,
            group_of: Vec::new(),
            marked: HashSet::new(),
            actions: Vec::new(),
        }
    }

    /// What the person wants the program to do since the last time.
    pub fn actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    /// Something is going on: the view should be drawn again soon although no key was pressed.
    pub fn is_waiting(&self) -> bool {
        self.session.is_waiting() || self.session.is_listing()
    }

    /// Shows this folder or file. When it is not in the tree, the folder it must be in is read again, or, when it lies
    /// somewhere else, read instead of the tree.
    pub fn go_to(&mut self, path: &Path) {
        self.collect();
        self.session.go_to(path);
        self.collect();
    }

    /// Shows one of the lists.
    pub fn show(&mut self, show: Show) {
        match show {
            Show::Folders => self.enter(self.dir, None),
            Show::Files => self.search(false),
            Show::Dups => self.show_dups(),
        }
    }

    // ---- what other threads bring

    fn collect(&mut self) {
        if !std::mem::replace(&mut self.begun, true) {
            self.session.load_drives();
        }
        // the same drive stays chosen, wherever it stands now
        let chosen = self.session.drives.get(self.at).map(|d| d.path.clone());
        for news in self.session.news() {
            match news {
                News::Drives if self.session.tree().is_none() => {
                    let drives = &self.session.drives;
                    let same = chosen.as_ref().and_then(|c| drives.iter().position(|d| d.path == *c));
                    self.at = same.unwrap_or(self.at).min(drives.len().saturating_sub(1));
                }
                News::Drives => {}
                News::Read => self.begin(),
                News::Changed => {
                    // what could not be deleted stays marked
                    if let Some(tree) = self.session.tree() {
                        self.marked.retain(|&i| !tree.node(i).is(GONE));
                    }
                    self.changed();
                }
                News::Dups => self.changed(),
                News::Failed(title, why) => self.tell(title, vec![(Kind::Why, why)]),
                News::Found(id) => self.reveal(id),
                News::Asked => self.asked(),
                News::Deleted(report) => self.deleted(report),
            }
        }
    }

    fn begin(&mut self) {
        let Some(tree) = self.session.tree().cloned() else { return };
        (self.dir, self.at, self.top) = (tree.root, 0, 0);
        self.marked.clear();
        if self.show == Show::Dups {
            self.show_dups();
        }
        self.changed();
    }

    fn asked(&mut self) {
        let Some(q) = self.session.question().filter(|q| q.ids.is_empty()) else { return };
        let Some(tree) = self.session.tree() else { return };
        let lines = reasons(q.stays.iter().map(|(id, why)| (&**why, tree.path_of(*id))));
        self.session.answer(false);
        self.tell(t("Bleibt besser stehen", "Better left alone"), lines);
    }

    fn deleted(&mut self, report: space::Report) {
        self.note = report.done;
        if !report.problems.is_empty() {
            let lines = reasons(report.problems.iter().map(|(why, path)| (&**why, path.clone())));
            self.tell(t("Nicht alles ließ sich löschen", "Not everything could be deleted"), lines);
        }
    }

    // ---- lists

    /// Makes the rows again from the tree.
    fn changed(&mut self) {
        let Some(tree) = self.session.tree().cloned() else { return };
        while tree.node(self.dir).is(GONE) && tree.node(self.dir).parent != NONE {
            self.dir = tree.node(self.dir).parent;
        }
        match self.show {
            Show::Folders => self.rows = tree.kids(self.dir).to_vec(),
            Show::Files => {
                let hits = search::files(&tree, &Query::new(&self.query), None, Order::default(), MOST_ROWS);
                (self.rows, self.found) = (hits.ids, (hits.found, hits.alloc));
            }
            Show::Dups => {
                let groups = self.session.groups().unwrap_or_default().iter().enumerate();
                let all = groups.flat_map(|(at, g)| g.ids.iter().map(move |&i| (i, at)));
                (self.rows, self.group_of) = all.take(MOST_ROWS).unzip();
            }
        }
        self.at = self.at.min(self.rows.len().saturating_sub(1));
    }

    /// Shows a folder with one of its entries chosen.
    fn enter(&mut self, dir: u32, chosen: Option<u32>) {
        (self.dir, self.show, self.typing, self.top) = (dir, Show::Folders, false, 0);
        self.query.clear();
        self.changed();
        self.at = chosen.and_then(|c| self.rows.iter().position(|&r| r == c)).unwrap_or(0);
    }

    fn reveal(&mut self, id: u32) {
        let Some(tree) = self.session.tree() else { return };
        let parent = tree.node(id).parent;
        if parent == NONE { self.enter(id, None) } else { self.enter(parent, Some(id)) }
    }

    fn search(&mut self, typing: bool) {
        (self.show, self.typing, self.at, self.top) = (Show::Files, typing, 0, 0);
        self.changed();
    }

    /// Shows the duplicates, and looks for them if that has not happened yet.
    fn show_dups(&mut self) {
        (self.show, self.typing, self.at, self.top) = (Show::Dups, false, 0, 0);
        if self.session.groups().is_none() && self.session.comparing().is_none() {
            self.session.find_dups(self.dup_least);
        }
        self.changed();
    }

    fn mark(&mut self) {
        let Some(&id) = self.rows.get(self.at) else { return };
        if !self.marked.remove(&id) {
            self.marked.insert(id);
        }
        self.at = (self.at + 1).min(self.rows.len() - 1);
    }

    /// Marks all but the newest file of each group, or nothing if something is marked.
    fn mark_spare(&mut self) {
        let (Some(tree), Some(groups)) = (self.session.tree(), self.session.groups()) else { return };
        if self.marked.is_empty() {
            self.marked = groups.iter().flat_map(|g| g.all_but_newest(tree)).collect();
        } else {
            self.marked.clear();
        }
    }

    fn len(&self) -> usize {
        if self.session.tree().is_some() { self.rows.len() } else { self.session.drives.len() }
    }

    fn tell(&mut self, title: impl Into<String>, lines: Vec<(Kind, String)>) {
        self.message = Some(Message { title: title.into(), lines, top: 0 });
    }

    /// The path of the row the keys are at.
    fn path(&self) -> Option<PathBuf> {
        let tree = self.session.tree()?;
        Some(tree.path_of(*self.rows.get(self.at)?))
    }

    // ---- keys

    /// False when the view has no use for this key, so that the program may take it: `q`, Tab, digits, and also Esc and
    /// Left where they lead nowhere any more. `?` shows the keys of the view.
    pub fn key(&mut self, k: KeyEvent) -> bool {
        self.collect();
        if k.modifiers.contains(KeyModifiers::CONTROL) {
            return false;
        }
        if let Some(m) = &mut self.message {
            let page = self.high.max(3) - 2;
            match k.code {
                KeyCode::Up => m.top = m.top.saturating_sub(1),
                KeyCode::Down => m.top += 1,
                KeyCode::PageUp => m.top = m.top.saturating_sub(page),
                KeyCode::PageDown => m.top += page,
                _ => self.message = None,
            }
            return true;
        }
        self.note.clear();
        if let Some(q) = self.session.question() {
            // what cannot be undone wants more than the key that opens folders
            let yes = matches!(k.code, KeyCode::Char('j' | 'y')) || k.code == KeyCode::Enter && q.way == Way::Bin;
            self.actions.extend(self.session.answer(yes));
            return true;
        }
        if self.session.reading().is_some() {
            if k.code == KeyCode::Esc {
                self.session.stop();
                return true;
            }
            return false;
        }
        if self.typing && self.type_in(k) {
            return true;
        }
        if self.session.deleting().is_some() && k.code == KeyCode::Esc {
            self.actions.push(Action::StopDelete);
            return true;
        }
        self.key_list(k)
    }

    fn key_list(&mut self, k: KeyEvent) -> bool {
        let tree = self.session.tree().is_some();
        let dups = self.show == Show::Dups && tree;
        let page = self.high.max(1);
        let last = self.len().saturating_sub(1);
        match k.code {
            KeyCode::Up => self.at = self.at.saturating_sub(1),
            KeyCode::Down => self.at = (self.at + 1).min(last),
            KeyCode::PageUp => self.at = self.at.saturating_sub(page),
            KeyCode::PageDown => self.at = (self.at + page).min(last),
            KeyCode::Home => self.at = 0,
            KeyCode::End => self.at = last,
            KeyCode::Enter | KeyCode::Right => self.open(),
            KeyCode::Left | KeyCode::Backspace | KeyCode::Esc => return self.back(),
            KeyCode::Char('g') if !tree => self.actions.push(Action::PickFolder),
            KeyCode::Char('/') if tree => self.search(true),
            KeyCode::Char('f') if tree && self.show == Show::Files => self.enter(self.dir, None),
            KeyCode::Char('f') if tree => self.search(false),
            KeyCode::Char('u') if dups => self.enter(self.dir, None),
            KeyCode::Char('u') if tree => self.show_dups(),
            KeyCode::Char(' ') if dups => self.mark(),
            KeyCode::Char('a') if dups => self.mark_spare(),
            KeyCode::Char('D') if tree => self.ask_delete(Way::ForGood),
            KeyCode::Char('d') if tree => self.ask_delete(Way::Bin),
            KeyCode::Delete if tree => {
                self.ask_delete(if k.modifiers.contains(KeyModifiers::SHIFT) { Way::ForGood } else { Way::Bin });
            }
            KeyCode::Char('o') if tree => self.actions.extend(self.path().map(Action::Open)),
            KeyCode::Char('e') if tree => self.actions.extend(self.path().map(Action::Reveal)),
            KeyCode::Char('c') if tree => {
                self.actions.extend(self.path().map(|p| Action::Copy(p.display().to_string())));
            }
            KeyCode::Char('m') if tree => {
                let mark = self.rows.get(self.at).and_then(|&id| self.session.mark(id));
                self.actions.extend(mark.map(|m| Action::Mark(m.id)));
            }
            KeyCode::Char('r') | KeyCode::F(5) => self.read_again(),
            KeyCode::Char('?') => self.tell(t("Tasten", "Keys"), help()),
            _ => return false,
        }
        true
    }

    /// Whether the key belonged to the search words.
    fn type_in(&mut self, k: KeyEvent) -> bool {
        match k.code {
            KeyCode::Char(c) => self.query.push(c),
            KeyCode::Backspace => _ = self.query.pop(),
            KeyCode::Enter => {
                self.typing = false;
                return true;
            }
            _ => {
                self.typing = false;
                return false;
            }
        }
        self.search(true);
        true
    }

    fn open(&mut self) {
        let Some(tree) = self.session.tree() else {
            if let Some(path) = self.session.drives.get(self.at).map(|d| d.path.clone()) {
                self.session.read(&path);
            }
            return;
        };
        let Some(&id) = self.rows.get(self.at) else { return };
        if tree.node(id).is_dir() {
            self.enter(id, None);
        } else if self.show != Show::Folders {
            // where it lies
            self.reveal(id);
        }
    }

    fn back(&mut self) -> bool {
        let Some(tree) = self.session.tree() else { return false };
        if self.show != Show::Folders {
            if self.show == Show::Dups {
                self.session.stop_dups();
            }
            self.enter(self.dir, None);
        } else if self.dir != tree.root {
            self.enter(tree.node(self.dir).parent, Some(self.dir));
        } else if self.session.deleting().is_none() {
            let from = tree.path.clone();
            self.session.close();
            self.marked.clear();
            self.at = self.session.drives.iter().position(|d| d.path == from).unwrap_or(0);
            self.top = 0;
        }
        true
    }

    fn read_again(&mut self) {
        match self.session.tree() {
            // duplicates lie in all folders
            Some(tree) => self.session.read_again(if self.show == Show::Folders { self.dir } else { tree.root }),
            None => self.session.load_drives(),
        }
    }

    fn ask_delete(&mut self, way: Way) {
        let ids: Vec<u32> = if self.show == Show::Dups && !self.marked.is_empty() {
            self.marked.iter().copied().collect()
        } else {
            self.rows.get(self.at).copied().into_iter().collect()
        };
        self.session.ask(ids, way);
    }
}

/// The name as it stands in a list, where folders end with the sign for it, and what is special about the entry.
fn entry_name(tree: &Tree, id: u32) -> (String, String) {
    use space::tree::{CLOUD, DENIED, JUNCTION};
    let n = tree.node(id);
    let mut s = space::text::harmless(&tree.name(id));
    if n.is_dir() && !s.ends_with(std::path::MAIN_SEPARATOR) {
        s.push(std::path::MAIN_SEPARATOR);
    }
    let signs = [(JUNCTION, " →"), (DENIED, t(" (kein Zugriff)", " (no access)")), (CLOUD, " (Cloud)")];
    (s, signs.into_iter().filter(|sign| n.is(sign.0)).map(|sign| sign.1).collect())
}

/// Each reason once, with the paths it is about.
fn reasons<'a>(all: impl Iterator<Item = (&'a str, PathBuf)>) -> Vec<(Kind, String)> {
    let mut by: Vec<(&str, Vec<PathBuf>)> = Vec::new();
    for (why, path) in all {
        match by.iter_mut().find(|b| b.0 == why) {
            Some(b) => b.1.push(path),
            None => by.push((why, vec![path])),
        }
    }
    let lines = by.into_iter().flat_map(|(why, paths)| {
        let why = Some((Kind::Why, why.to_string())).filter(|w| !w.1.is_empty());
        why.into_iter().chain(paths.into_iter().map(|p| (Kind::Path, p.display().to_string())))
    });
    lines.collect()
}

fn help() -> Vec<(Kind, String)> {
    let keys = [
        ("↑ ↓ ← →", t("bewegen, Ordner öffnen und zurück", "move, open folders and go back")),
        ("Enter Esc", t("dasselbe, Esc auch zu den Laufwerken", "the same, Esc also to the drives")),
        ("/", t("Dateien suchen, auch mit * und ?", "search files, also with * and ?")),
        ("f", t("größte Dateien", "largest files")),
        ("u", t("Duplikate", "duplicates")),
        (t("Leertaste", "Space"), t("Duplikat markieren", "mark a duplicate")),
        ("a", t("alle bis auf die neueste markieren", "mark all but the newest")),
        (t("Entf, d", "Del, d"), t("in den Papierkorb", "to the recycle bin")),
        (t("⇧Entf, D", "⇧Del, D"), t("endgültig löschen", "delete for good")),
        ("o", t("öffnen", "open")),
        ("e", t("im Ordner zeigen", "show in its folder")),
        ("c", t("Pfad kopieren", "copy the path")),
        ("m", t("zum Fund des Programms", "to what the program found")),
        ("r, F5", t("neu einlesen", "read again")),
        ("g", t("Ordner angeben, bei den Laufwerken", "name a folder, at the drives")),
    ];
    keys.map(|(key, what)| (Kind::Plain, format!("{key:<11}{what}"))).into()
}

/// Where an entry lies, seen from the root.
fn folder_of(tree: &Tree, id: u32) -> String {
    let path = tree.path_of(id);
    let inside = path.strip_prefix(&tree.path).unwrap_or(&path).parent().unwrap_or(Path::new(""));
    space::text::harmless(&inside.display().to_string())
}

#[cfg(test)]
mod tests;
