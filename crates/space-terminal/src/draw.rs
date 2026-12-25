//! How the view looks in the terminal.

use crate::{Show, View, entry_name, folder_of};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Cell, Clear, Padding, Paragraph, Row, Table, Wrap};
use space::scan::Drive;
use space::text::{bytes, count, date, decimal, files, harmless, percent, t};
use space::tree::{DENIED, NONE, Tree};
use space::{Question, Way};
use std::ops::Range;
use std::sync::atomic::Ordering::Relaxed;

fn part(n: u64, of: u64) -> f64 {
    n as f64 / of.max(1) as f64
}

/// The filled and the empty part of a bar.
fn bar(part: f64, width: usize) -> (String, String) {
    let eighths = (part.clamp(0.0, 1.0) * width as f64 * 8.0).round() as usize;
    let mut full = "█".repeat(eighths / 8);
    full += ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"][eighths % 8];
    (full, "░".repeat(width - eighths.div_ceil(8)))
}

fn bar_spans(part: f64, width: usize, color: Color) -> Vec<Span<'static>> {
    let (full, rest) = bar(part, width);
    vec![full.fg(color), rest.dim()]
}

/// A drive that is nearly full is red.
fn full_color(used: f64) -> Color {
    if used > 0.9 { Color::Red } else { Color::Cyan }
}

fn right(s: String) -> Cell<'static> {
    Line::from(s).right_aligned().into()
}

/// Whether the keys are at this row.
fn pointer(on: bool) -> Cell<'static> {
    if on { "▸".cyan().bold().into() } else { "".into() }
}

fn chosen(on: bool) -> Style {
    if on { Style::new().bold() } else { Style::new() }
}

/// Of a long path the end says more than the beginning.
fn end_of(path: String, most: usize) -> String {
    let long = path.chars().count();
    if long <= most { path } else { format!("…{}", path.chars().skip(long + 1 - most).collect::<String>()) }
}

impl View {
    /// Draws the view into `area`: where one is, a line about it, the list, and at the bottom the keys.
    pub fn draw(&mut self, f: &mut Frame, area: Rect) {
        self.collect();
        let rows = [Constraint::Length(1), Constraint::Length(2), Constraint::Min(0), Constraint::Length(1)];
        let [head, info, body, foot] = Layout::vertical(rows).areas(area);
        self.high = body.height as usize;
        // what stands on the right gives way when both do not fit
        let beside = |f: &mut Frame, area: Rect, left: Line<'static>, right: String| {
            let right = Line::from(right).dim().right_aligned();
            if left.width() + right.width() < area.width as usize {
                f.render_widget(right, area);
            }
            f.render_widget(left, area);
        };
        let place = self.place();
        let keys = self.keys_line((foot.width as usize).saturating_sub(place.chars().count() + 1));
        beside(f, foot, keys, place);
        if self.session.reading().is_some_and(|(_, all)| all) {
            return self.progress(f, area.intersection(Rect { height: area.height.saturating_sub(1), ..area }));
        }
        beside(f, head, self.head(head.width as usize), self.sum());
        f.render_widget(Paragraph::new(self.info(info.width as usize)).wrap(Wrap { trim: false }), info);
        // the chosen row must be seen
        self.top = self.top.min(self.at).max((self.at + 1).saturating_sub(self.high.max(1)));
        let shown = self.top..(self.top + self.high).min(self.len());
        match self.session.tree().cloned() {
            Some(tree) if self.show == Show::Dups => self.dup_rows(f, body, &tree, shown),
            Some(tree) => self.entries(f, body, &tree, shown),
            None => self.drive_rows(f, body, shown),
        }
        if let (Some(tree), Some(q)) = (self.session.tree(), self.session.question()) {
            question(f, area, tree, q);
        }
    }

    fn head(&self, width: usize) -> Line<'static> {
        let Some(tree) = self.session.tree() else { return t("Welches Laufwerk?", "Which drive?").bold().into() };
        let path = harmless(&tree.path_of(self.dir).display().to_string());
        end_of(path, width).bold().into()
    }

    /// "620.000 Dateien · 930,0 GB · 2,2 s"
    fn sum(&self) -> String {
        let Some(tree) = self.session.tree() else { return String::new() };
        let n = tree.node(tree.root);
        let took = decimal(self.session.how().0.as_secs_f64(), 1);
        format!("{} · {} · {took} s", files(n.files as u64), bytes(n.alloc))
    }

    /// Which row of how many.
    fn place(&self) -> String {
        if self.len() == 0 {
            String::new()
        } else {
            format!("{}/{}", count(self.at as u64 + 1), count(self.len() as u64))
        }
    }

    /// The keys. What people need least, with the highest number, gives way first when not all fit.
    fn keys_line(&self, room: usize) -> Line<'static> {
        let list = |show, name| if self.show == show { t("Ordner", "folders") } else { name };
        let mut keys: Vec<(&str, &str, u8)> = if self.session.question().is_some() {
            vec![]
        } else if self.session.reading().is_some() {
            vec![("Esc", t("abbrechen", "stop"), 0)]
        } else if self.typing {
            vec![("Enter", t("fertig", "done"), 0), ("*?", t("Platzhalter", "wildcards"), 0)]
        } else if self.session.tree().is_none() {
            vec![
                ("↑↓", t("wählen", "choose"), 0),
                ("Enter", t("einlesen", "read"), 0),
                ("g", t("Ordner angeben", "name a folder"), 0),
            ]
        } else {
            let mut keys = vec![
                ("↑↓←→", t("bewegen", "move"), 9),
                ("/", t("suchen", "search"), 1),
                ("f", list(Show::Files, t("Dateien", "files")), 1),
                ("u", list(Show::Dups, t("Duplikate", "duplicates")), 1),
                (t("Entf", "Del"), t("Papierkorb", "recycle bin"), 0),
                (t("⇧Entf", "⇧Del"), t("löschen", "delete"), 3),
                ("r", t("neu", "again"), 6),
                ("o", t("öffnen", "open"), 7),
                ("e", t("zeigen", "show"), 7),
                ("c", t("Pfad kopieren", "copy path"), 8),
            ];
            let mark = self.rows.get(self.at).and_then(|&id| self.session.mark(id));
            if mark.is_some() {
                keys.insert(1, ("m", t("zum Fund", "to what was found"), 0));
            }
            if self.show == Show::Dups {
                let marks = [
                    (t("Leer", "Space"), t("markieren", "mark"), 0),
                    ("a", t("alle bis auf die neueste", "all but the newest"), 0),
                ];
                keys.splice(1..3, marks);
            }
            keys
        };
        let width = |keys: &[(&str, &str, u8)]| {
            keys.iter().map(|k| k.0.chars().count() + k.1.chars().count() + 3).sum::<usize>()
        };
        while width(&keys) > room
            && let Some(least) = keys.iter().map(|k| k.2).max().filter(|&k| k > 0)
        {
            keys.retain(|k| k.2 != least);
        }
        let mut l = Line::default();
        for (key, what, _) in keys {
            l.push_span(key.to_string().cyan());
            l.push_span(format!(" {what}  "));
        }
        l
    }

    /// Above the list: a message, the search, or how full the drive is.
    fn info(&self, width: usize) -> Text<'static> {
        if let Some((way, at, of)) = self.session.deleting() {
            let what = match way {
                Way::ForGood => t("Wird gelöscht …", "Being deleted …"),
                Way::Bin => t("Kommt in den Papierkorb …", "Goes into the recycle bin …"),
            };
            let how_far = format!("  {at}/{of}  Esc {}", t("bricht ab", "stops"));
            return Line::from(vec![what.yellow(), how_far.dim()]).into();
        }
        if let Some((job, _)) = self.session.reading() {
            let so_far = files(job.p.files.load(Relaxed) as u64);
            return format!("{} {so_far}", t("Wird neu eingelesen:", "Reading again:")).yellow().into();
        }
        if !self.note.is_empty() {
            let (what, path) = self.note.split_once('\n').unwrap_or((&self.note, ""));
            let note = Text::from_iter([harmless(what), end_of(harmless(path), width)]);
            return if self.bad { note.red() } else { note.green() };
        }
        match (self.session.tree(), self.show) {
            (None, _) => Text::default(),
            (_, Show::Dups) => self.info_dups(width).into(),
            (_, Show::Files) => self.info_files().into(),
            (_, Show::Folders) => self.info_drive(width),
        }
    }

    fn info_drive(&self, width: usize) -> Text<'static> {
        let Some(d) = self.session.drive() else { return Text::default() };
        let used = part(d.used(), d.total);
        let text = format!("  {} {} {}", bytes(d.free), t("frei von", "free of"), bytes(d.total));
        let room = width.saturating_sub(text.chars().count()).min(60);
        let mut l = Line::from(bar_spans(used, room, full_color(used)));
        l.push_span(text.dim());
        let lost = self.session.hidden();
        let hint = t("nicht lesbar, nur mit Administratorrechten", "not readable without administrator rights");
        let lost = if lost > 0 { format!("{} {hint}", bytes(lost)).yellow() } else { Span::default() };
        Text::from(vec![l, lost.into()])
    }

    fn info_files(&self) -> Line<'static> {
        let what = if self.query.is_empty() && !self.typing {
            t("Größte Dateien", "Largest files").bold()
        } else {
            format!("/{}", self.query).bold()
        };
        let cursor = if self.typing { "▏" } else { "" };
        let found = format!("   {} · {}", files(self.found.0 as u64), bytes(self.found.1));
        Line::from(vec![what, cursor.cyan(), found.dim()])
    }

    fn info_dups(&self, width: usize) -> Line<'static> {
        if let Some(p) = self.session.comparing() {
            let (read, total) = (p.read.load(Relaxed), p.total.load(Relaxed));
            let text =
                format!("  {} {} {}  Esc {}", bytes(read), t("von", "of"), bytes(total), t("bricht ab", "stops"));
            let room = width.saturating_sub(text.chars().count()).min(40);
            let mut l = Line::from(bar_spans(part(read, total).min(1.0), room, Color::Cyan));
            l.push_span(text.dim());
            return l;
        }
        if let Some(tree) = self.session.tree().filter(|_| !self.marked.is_empty()) {
            let sum = self.marked.iter().map(|&i| tree.node(i).alloc).fold(0, u64::saturating_add);
            let marked = count(self.marked.len() as u64);
            return format!("{marked} {} · {}", t("markiert", "marked"), bytes(sum)).yellow().bold().into();
        }
        let groups = self.session.groups().unwrap_or_default();
        let spare = groups.iter().map(|g| g.spare()).fold(0, u64::saturating_add);
        let text = format!("   {} {}", bytes(spare), t("lassen sich sparen", "can be saved"));
        let least = format!("   {} {}", t("Dateien ab", "files from"), bytes(self.dup_least));
        Line::from(vec![t("Gleicher Inhalt", "Same content").bold(), text.into(), least.dim()])
    }

    fn progress(&self, f: &mut Frame, area: Rect) {
        let Some((job, _)) = self.session.reading() else { return };
        let (p, found) = (&job.p, job.p.bytes.load(Relaxed));
        // only the file table knows how much is still to come; otherwise what is used on the drive says it
        let table = p.done.load(Relaxed) as f64 / 1000.0;
        let used = self.session.drives.iter().find(|d| d.path == job.path).map_or(0, Drive::used);
        let done = if table > 0.0 || used == 0 { table } else { part(found, used).min(0.99) };
        let since = decimal(job.since.elapsed().as_secs_f64(), 1);
        let mut lines = vec![
            Line::from(harmless(&job.path.display().to_string()).bold()),
            Line::default(),
            Line::from(format!("{} · {} · {since} s", files(p.files.load(Relaxed) as u64), bytes(found))),
        ];
        if done > 0.0 {
            let width = (area.width as usize).min(48);
            lines.splice(2..2, [Line::from(bar_spans(done, width, Color::Cyan)), Line::default()]);
        }
        let high = (lines.len() as u16).min(area.height);
        let middle = Rect { y: area.y + (area.height - high) / 2, height: high, ..area };
        f.render_widget(Paragraph::new(lines).alignment(Alignment::Center), middle);
    }

    // ---- lists

    /// The name of an entry: yellow when denied, blue for a folder, with its sign, and in the list of files with the
    /// folder it lies in.
    fn entry_line(&self, tree: &Tree, id: u32) -> Line<'static> {
        let n = tree.node(id);
        let name = entry_name(tree, id);
        let name = if n.is(DENIED) {
            name.yellow()
        } else if n.is_dir() {
            name.blue().bold()
        } else {
            name.into()
        };
        let mut line = Line::from(name);
        if let Some(mark) = self.session.mark(id) {
            line.push_span(format!("  {} · {}", harmless(&mark.text), bytes(mark.bytes)).green());
        }
        if self.show != Show::Folders {
            line.push_span(format!("  {}", folder_of(tree, id)).dim());
        }
        line
    }

    fn entries(&self, f: &mut Frame, area: Rect, tree: &Tree, shown: Range<usize>) {
        let by_file = self.show == Show::Files;
        if self.rows.is_empty() {
            let text = if by_file { t("Nichts gefunden", "Nothing found") } else { t("Leer", "Empty") };
            return f.render_widget(text.dim(), area);
        }
        let whole = tree.node(if by_file { tree.root } else { self.dir }).alloc;
        let wide = area.width >= 76;
        let bar_width = if wide { 20 } else { 10 };
        let rows = shown.map(|i| {
            let id = self.rows[i];
            let n = tree.node(id);
            let share = part(n.alloc, whole);
            Row::new([
                pointer(i == self.at),
                Cell::from(self.entry_line(tree, id)),
                right(if n.is_dir() { files(n.files as u64) } else { String::new() }).dim(),
                right(date(n.mtime)).dim(),
                right(bytes(n.alloc)),
                Line::from(bar_spans(share, bar_width, Color::Cyan)).into(),
                right(percent(share)),
            ])
            .style(chosen(i == self.at))
        });
        let widths = [
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(if wide && !by_file { 18 } else { 0 }),
            Constraint::Length(if area.width >= 100 { 10 } else { 0 }),
            Constraint::Length(9),
            Constraint::Length(bar_width as u16),
            Constraint::Length(7),
        ];
        f.render_widget(Table::new(rows, widths), area);
    }

    /// Files that are the same stand together, held by a bracket.
    fn dup_rows(&self, f: &mut Frame, area: Rect, tree: &Tree, shown: Range<usize>) {
        if self.rows.is_empty() {
            let none = t("Keine Duplikate gefunden", "No duplicates found");
            return f.render_widget(if self.session.comparing().is_some() { "…" } else { none }.dim(), area);
        }
        let group = |i: usize| self.group_of.get(i);
        let rows = shown.map(|i| {
            let id = self.rows[i];
            let n = tree.node(id);
            let (first, last) = (i == 0 || group(i - 1) != group(i), group(i + 1) != group(i));
            let bracket = if first {
                "┌"
            } else if last {
                "└"
            } else {
                "│"
            };
            let same = group(i).filter(|_| first).and_then(|&g| self.session.groups()?.get(g));
            let marked = self.marked.contains(&id);
            let line = self.entry_line(tree, id);
            Row::new([
                pointer(i == self.at),
                bracket.dim().into(),
                Cell::from(if marked { "[x]".yellow() } else { "[ ]".dim() }),
                if marked { line.yellow() } else { line }.into(),
                right(same.map_or(String::new(), |g| format!("{} ×", g.ids.len()))),
                right(bytes(n.size)),
                right(date(n.mtime)).dim(),
            ])
            .style(chosen(i == self.at))
        });
        let widths = [
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Fill(1),
            Constraint::Length(5),
            Constraint::Length(9),
            Constraint::Length(if area.width >= 76 { 10 } else { 0 }),
        ];
        f.render_widget(Table::new(rows, widths), area);
    }

    fn drive_rows(&self, f: &mut Frame, area: Rect, shown: Range<usize>) {
        if self.session.drives.is_empty() {
            return f.render_widget("…".dim(), area);
        }
        let rows = shown.map(|i| {
            let d = &self.session.drives[i];
            let used = part(d.used(), d.total);
            let path = harmless(&d.path.display().to_string());
            Row::new([
                pointer(i == self.at),
                Line::from(vec![path.bold(), format!("  {}", harmless(&d.label)).dim()]).into(),
                Line::from(bar_spans(used, 24, full_color(used))).into(),
                right(percent(used)),
                right(format!("{} {}", bytes(d.free), t("frei", "free"))).dim(),
            ])
            .style(chosen(i == self.at))
        });
        let widths = [
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(24),
            Constraint::Length(7),
            Constraint::Length(14),
        ];
        f.render_widget(Table::new(rows, widths), area);
    }
}

fn question(f: &mut Frame, all: Rect, tree: &Tree, q: &Question) {
    let for_good = q.way == Way::ForGood;
    let mut text = Vec::new();
    for &i in q.ids.iter().take(3) {
        text.push(Line::from(entry_name(tree, i).bold()));
        let parent = tree.node(i).parent;
        if parent != NONE {
            text.push(Line::from(end_of(harmless(&tree.path_of(parent).display().to_string()), 66)).dim());
        }
    }
    if q.ids.len() > 3 {
        text.push(format!("… {} {}", t("und weitere:", "and more:"), count(q.ids.len() as u64 - 3)).into());
    }
    text.push(format!("{} · {}", bytes(q.bytes), files(q.files)).into());
    if let Some((id, why)) = q.stays.first() {
        let more = if q.stays.len() > 1 { format!("  (+{})", q.stays.len() - 1) } else { String::new() };
        let stay = t("Bleibt stehen:", "Stays:");
        text.push(Line::from(format!("{stay} {}. {}{more}", entry_name(tree, *id), harmless(why)).yellow()));
    }
    if q.lost > 0 {
        let none = t("Gruppen, von denen keine Datei übrig bleibt:", "Groups of which no file is left:");
        text.push(Line::from(format!("{none} {}", q.lost).red().bold()));
    }
    if for_good {
        text.push(t("Das lässt sich nicht rückgängig machen.", "This cannot be undone.").red().into());
    } else {
        text.push(t("Umschalt+Entf löscht endgültig.", "Shift+Del deletes for good.").dim().into());
    }
    text.push(Line::default());
    let yes = if for_good { t("j", "y") } else { "Enter" };
    text.push(vec![yes.cyan(), t(" ja   ", " yes   ").into(), "Esc".cyan(), t(" nein", " no").into()].into());
    let title = if for_good {
        t(" Endgültig löschen? ", " Delete for good? ")
    } else {
        t(" In den Papierkorb? ", " Into the recycle bin? ")
    };
    let (width, high) = (all.width.min(70), (text.len() as u16 + 4).min(all.height));
    let x = all.x + (all.width - width) / 2;
    let area = Rect { x, y: all.y + (all.height - high) / 2, width, height: high };
    let frame = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().red())
        .padding(Padding::uniform(1))
        .title(title.bold());
    f.render_widget(Clear, area);
    f.render_widget(Paragraph::new(text).block(frame), area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_and_paths() {
        let whole = |p| {
            let (a, b) = bar(p, 4);
            a + &b
        };
        assert_eq!([whole(0.0), whole(0.5), whole(1.0), whole(7.0)], ["░░░░", "██░░", "████", "████"]);
        assert_eq!((whole(0.03125), whole(f64::NAN).chars().count()), ("▏░░░".into(), 4));
        assert_eq!((end_of("abc".into(), 3), end_of("abcd".into(), 3)), ("abc".into(), "…cd".into()));
    }
}
