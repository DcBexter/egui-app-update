//! Pieces the pages have in common: texts that are cut, bars, tabs, and the list with a head to sort by.

use egui::{
    Align2, Color32, CornerRadius, EventFilter, FontId, Id, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind,
    TextStyle, Ui, WidgetInfo, accesskit::Role, pos2, vec2,
};
use egui_look::{bold, icon, pal, sizes, step};
use space::search::{By, Order};

/// Width of the sign that opens a folder.
pub const ARROW: f32 = 18.0;

/// The signs are in every font. They have more air around them than letters.
pub fn icons(size: f32) -> FontId {
    FontId::proportional(size * 1.15)
}

pub fn title(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(bold(size))
}

pub fn weak(ui: &Ui, text: impl Into<String>) -> RichText {
    RichText::new(text).color(pal(ui).weak)
}

/// The size of the text in this program.
pub fn body(ui: &Ui) -> f32 {
    TextStyle::Body.resolve(ui.style()).size
}

/// How high a row of a list is.
pub fn row_height(ui: &Ui) -> f32 {
    sizes(ui.ctx()).height - step::XS
}

/// How wide a text is when nothing of it is cut off.
pub fn width(ui: &Ui, text: impl Into<egui::WidgetText>) -> f32 {
    let whole = Some(egui::TextWrapMode::Extend);
    text.into().into_galley(ui, whole, f32::INFINITY, TextStyle::Body).size().x
}

/// Text that ends with … where it would be wider than this.
pub fn cut(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui) -> Response) -> Response {
    let one = |ui: &mut Ui| {
        ui.set_max_width(width.min(ui.available_width()));
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        add(ui)
    };
    ui.scope(one).inner
}

/// One line that ends with "…" when it does not fit.
pub fn short(text: String, font: FontId, color: Color32, width: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    job
}

/// Paints a text into a cell from `x` on. Returns where it ends.
pub fn text(ui: &Ui, cell: Rect, x: f32, s: &str, color: Color32) -> f32 {
    let job = short(s.into(), FontId::proportional(body(ui)), color, cell.right() - x - step::XS);
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let end = x + g.size().x;
    ui.painter().galley(pos2(x, cell.center().y - g.size().y / 2.0), g, color);
    end
}

/// Numbers stand at the right, so that their digits do.
pub fn number(ui: &Ui, cell: Rect, s: String, weak: Color32) {
    let color = if s == "0 B" || s == "0" { weak } else { ui.visuals().text_color() };
    let (at, font) = (cell.right_center() - vec2(step::S, 0.0), FontId::proportional(body(ui)));
    ui.painter().with_clip_rect(cell).text(at, Align2::RIGHT_CENTER, s, font, color);
}

pub fn swatch(ui: &Ui, at: Pos2, c: Color32) {
    // letters stand a little below the middle
    ui.painter().rect_filled(Rect::from_center_size(at + vec2(0.0, 1.0), vec2(11.0, 11.0)), 3.0, c);
}

/// Behind the number of a share, as far as it reaches.
pub fn share_color(ui: &Ui) -> Color32 {
    // look: a chart, and the number on it must stay readable
    if ui.visuals().dark_mode { Color32::from_rgb(58, 104, 160) } else { Color32::from_rgb(166, 205, 243) }
}

/// A bar with the number on it.
pub fn share_cell(ui: &Ui, cell: Rect, part: f64) {
    let r = cell.shrink2(vec2(5.0, 4.0));
    ui.painter().rect_filled(r, 3.0, pal(ui).line.gamma_multiply(0.7));
    let full = Rect::from_min_size(r.min, vec2(r.width() * part.clamp(0.0, 1.0) as f32, r.height()));
    ui.painter().rect_filled(full, CornerRadius::same(3), share_color(ui));
    let (at, font) = (r.right_center() - vec2(5.0, 0.0), FontId::proportional(body(ui) - 2.0));
    ui.painter().text(at, Align2::RIGHT_CENTER, space::text::percent(part), font, ui.visuals().text_color());
}

/// How full a drive is. `what` says it aloud.
pub fn usage_bar(ui: &mut Ui, size: egui::Vec2, part: f32, what: &str) {
    let p = pal(ui);
    let (r, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, what));
    let round = size.y / 2.0;
    ui.painter().rect_filled(r, round, p.line);
    let full = Rect::from_min_size(r.min, vec2((r.width() * part.clamp(0.0, 1.0)).max(size.y), size.y));
    ui.painter().rect_filled(full, round, if part > 0.9 { p.danger } else { p.accent });
}

pub fn tab_button(ui: &mut Ui, name: &str, on: bool) -> bool {
    let (p, size) = (pal(ui), body(ui));
    let color = if on { p.text } else { p.weak };
    // as wide as in bold, so nothing moves when another one comes to the front
    let wide = ui.painter().layout_no_wrap(name.into(), bold(size), color).size().x;
    let (rect, r) = ui.allocate_exact_size(vec2(wide + step::XL, sizes(ui.ctx()).height), Sense::click());
    say(&r, Role::Tab, on, || name.into());
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, 5.0, p.hover);
    }
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 5.0, Stroke::new(2.0, p.accent), StrokeKind::Inside);
    }
    let font = if on { bold(size) } else { FontId::proportional(size) };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, name, font, color);
    if on {
        let line = rect.with_min_y(rect.bottom() - 3.0).shrink2(vec2(step::M, 0.0));
        ui.painter().rect_filled(line, 1.5, p.accent);
    }
    r.clicked()
}

/// Says a row or tab aloud, and whether it is chosen. egui on its own would call that "pressed", as with a button.
pub fn say(r: &Response, role: Role, on: bool, text: impl Fn() -> String) {
    r.widget_info(|| WidgetInfo::selected(role, true, on, text()));
    r.ctx.accesskit_node_builder(r.id, |node| {
        node.clear_toggled();
        node.set_selected(on);
    });
}

/// A line of a menu. True when it was clicked.
pub fn item(ui: &mut Ui, on: bool, name: &str, key: &str) -> bool {
    let clicked = ui.add_enabled(on, egui::Button::new(name).shortcut_text(key)).clicked();
    if clicked {
        // by itself it only closes for the mouse
        ui.close();
    }
    clicked
}

/// Title, width, whether it stands at the right, what it is ordered by, and what it means where the title does not say
/// it. The first column takes what the others leave.
pub type Col = (&'static str, f32, bool, Option<By>, &'static str);

/// A list with a head to sort by. Only the rows in sight are drawn. The list is one stop for the Tab key; which row
/// the arrow keys are at is told to programs that read the screen aloud.
pub struct Table<'a> {
    pub name: &'a str,
    pub cols: &'a [Col],
    /// Kept by the caller, as the person can drag them.
    pub widths: &'a mut Vec<f32>,
    /// `None` when the order is fixed.
    pub order: Option<Order>,
    pub rows: usize,
    /// The row the keys are at.
    pub at: Option<usize>,
    /// Bring that row into sight.
    pub scroll: bool,
    /// Open the menu of that row: it was asked for with the keyboard.
    pub menu: bool,
    /// A click into it takes the keys here.
    pub main: bool,
}

/// What `Table::show` gives back.
pub struct Shown {
    pub list: Id,
    /// After a click on the head.
    pub order: Option<Order>,
}

impl Table<'_> {
    pub fn show(self, ui: &mut Ui, mut row: impl FnMut(&mut Ui, usize, &[Rect], &Response)) -> Shown {
        let (p, high) = (pal(ui), row_height(ui));
        if self.widths.len() != self.cols.len() {
            *self.widths = self.cols.iter().map(|c| c.1).collect();
        }
        let id = ui.scope_id().with(self.name);
        let whole = ui.available_width() - 10.0;
        let (shown, first) = fitting(self.widths, whole);
        let left = ui.cursor().left();
        let widths = self.widths.clone();
        let cells = |y: egui::Rangef| -> Vec<Rect> {
            let mut x = left;
            (0..shown)
                .map(|i| {
                    let w = if i == 0 { first } else { widths[i] };
                    x += w;
                    Rect::from_x_y_ranges(x - w..=x, y)
                })
                .collect()
        };
        let (head, _) = ui.allocate_exact_size(vec2(whole, high + 2.0), Sense::hover());
        let mut order = None;
        for (i, c) in cells(head.y_range()).into_iter().enumerate() {
            if head_cell(ui, id.with(("head", i)), c, &self.cols[i], self.order)
                && let Some(by) = self.cols[i].3
            {
                // names from A, numbers from the largest
                order = Some(Order { by, up: self.order.filter(|o| o.by == by).map_or(by == By::Name, |o| !o.up) });
            }
            if i > 0
                && let Some(by) = edge(ui, id.with(("edge", i)), c)
            {
                self.widths[i] = (self.widths[i] - by).clamp(44.0, 700.0);
            }
        }
        ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, p.line));
        ui.spacing_mut().item_spacing.y = 0.0;

        let rest = ui.available_rect_before_wrap();
        let list = ui.interact(rest, id, Sense::focusable_noninteractive());
        list.widget_info(|| WidgetInfo::labeled(Role::Grid, true, self.name));
        // while a menu is open the arrows are for that, afterwards for the list again
        let lent = id.with("lent to a menu");
        if !egui::Popup::is_any_open(ui.ctx()) && ui.data_mut(|d| d.remove_temp::<bool>(lent)).is_some() {
            list.request_focus();
        }
        if list.has_focus() {
            // the arrows belong to the list instead of leading to the next widget
            let keep = EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: false, escape: false };
            ui.memory_mut(|m| m.set_focus_lock_filter(id, keep));
            if self.at.is_none() {
                ui.painter().rect_stroke(rest, 4.0, Stroke::new(1.0, p.accent), StrokeKind::Inside);
            }
        }
        let mut area = egui::ScrollArea::vertical().id_salt(self.name).auto_shrink([false, false]);
        let key = id.with("scrolled");
        if let Some(at) = self.at.filter(|_| self.scroll || self.menu) {
            let now = ui.data(|d| d.get_temp(key)).unwrap_or(0.0);
            if let Some(y) = scroll_to(at, high, now, ui.available_height()) {
                area = area.vertical_scroll_offset(y);
            }
        }
        let seen = area.show_rows(ui, high, self.rows, |ui, range| {
            for i in range {
                let (line, _) = ui.allocate_exact_size(vec2(whole, high), Sense::hover());
                let r = ui.interact(line, id.with(i), Sense::CLICK);
                if self.main && r.clicked() {
                    list.request_focus();
                }
                let asked = self.menu && self.at == Some(i);
                if asked || (self.main && r.secondary_clicked()) {
                    ui.data_mut(|d| d.insert_temp(lent, true));
                    ui.memory_mut(|m| m.surrender_focus(id));
                }
                if asked {
                    egui_look::open_context_menu(&r);
                }
                row(ui, i, &cells(line.y_range()), &r);
                if self.at == Some(i) {
                    let row = r.id.accesskit_id();
                    ui.ctx().accesskit_node_builder(id, |node| node.set_active_descendant(row));
                    if list.has_focus() {
                        ui.painter().rect_stroke(line, 4.0, Stroke::new(1.0, p.accent), StrokeKind::Inside);
                    }
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(key, seen.state.clamped_offset().y));
        Shown { list: id, order }
    }
}

/// The title of a column with the sign for the order. True when it was clicked.
fn head_cell(ui: &Ui, id: Id, c: Rect, col: &Col, order: Option<Order>) -> bool {
    let p = pal(ui);
    let by = col.3.filter(|_| order.is_some());
    let r = ui.interact(c, id, if by.is_some() { Sense::click() } else { Sense::hover() });
    if by.is_some() {
        r.widget_info(|| WidgetInfo::labeled(Role::ColumnHeader, true, col.0));
        if r.hovered() || r.has_focus() {
            ui.painter().rect_filled(c, 4.0, p.hover);
        }
    }
    let paint = ui.painter().with_clip_rect(c);
    let (mut color, mut end) = (p.weak, step::S);
    if let Some(o) = order.filter(|o| Some(o.by) == by) {
        (color, end) = (p.text, 22.0);
        let sign = if o.up { icon::CARET_UP } else { icon::CARET_DOWN };
        paint.text(c.right_center() - vec2(9.0, 0.0), Align2::CENTER_CENTER, sign, icons(8.0), p.accent);
        r.ctx.accesskit_node_builder(r.id, |node| {
            use egui::accesskit::SortDirection::{Ascending, Descending};
            node.set_sort_direction(if o.up { Ascending } else { Descending });
        });
    }
    let (at, side) = if col.2 {
        (c.right_center() - vec2(end, 0.0), Align2::RIGHT_CENTER)
    } else {
        (c.left_center() + vec2(step::S, 0.0), Align2::LEFT_CENTER)
    };
    paint.text(at, side, col.0, FontId::proportional(body(ui) - 1.5), color);
    if !col.4.is_empty() {
        r.ctx.accesskit_node_builder(r.id, |node| node.set_description(col.4));
        r.clone().on_hover_text(col.4);
    }
    r.clicked()
}

/// The line at the left of a column; returns how far it is being dragged.
fn edge(ui: &Ui, id: Id, c: Rect) -> Option<f32> {
    let p = pal(ui);
    let grip = Rect::from_center_size(c.left_center(), vec2(7.0, c.height()));
    let e = ui.interact(grip, id, Sense::DRAG).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let color = if e.hovered() || e.dragged() { p.accent } else { p.line };
    ui.painter().vline(c.left(), c.shrink2(vec2(0.0, 6.0)).y_range(), Stroke::new(1.0, color));
    e.dragged().then(|| e.drag_delta().x)
}

/// How many columns there is room for, and what is left for the first one. When that would be too little, columns are left
/// out from the right.
fn fitting(widths: &[f32], whole: f32) -> (usize, f32) {
    let least = (whole * 0.42).min(300.0);
    let left = |n: usize| whole - widths[1..n].iter().sum::<f32>();
    let shown = (1..=widths.len()).rev().find(|&n| n == 1 || left(n) >= least).unwrap_or(1);
    (shown, left(shown))
}

/// Where to scroll for this row, unless it is in sight already.
fn scroll_to(row: usize, row_high: f32, now: f32, high: f32) -> Option<f32> {
    let y = row as f32 * row_high;
    (y < now || y + row_high > now + high).then_some((y - high * 0.4).max(0.0))
}

pub fn paint_row(ui: &Ui, r: &Response, chosen: bool, current: bool) {
    let p = pal(ui);
    if chosen || r.hovered() {
        ui.painter().rect_filled(r.rect, 4.0, if chosen { p.selected } else { p.hover });
    }
    if current && chosen {
        let bar = Rect::from_min_size(r.rect.left_top() + vec2(0.0, 5.0), vec2(3.0, r.rect.height() - 10.0));
        ui.painter().rect_filled(bar, 1.5, p.accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_give_way_to_the_name() {
        let widths = [0.0, 100.0, 100.0];
        assert_eq!(fitting(&widths, 500.0), (3, 300.0));
        assert_eq!(fitting(&widths, 400.0), (3, 200.0));
        assert_eq!(fitting(&widths, 260.0), (2, 160.0));
        assert_eq!(fitting(&widths, 10.0), (1, 10.0));
    }

    #[test]
    fn only_scrolls_when_it_must() {
        assert_eq!(scroll_to(3, 20.0, 0.0, 100.0), None);
        assert_eq!(scroll_to(10, 20.0, 0.0, 100.0), Some(160.0));
        assert_eq!(scroll_to(0, 20.0, 50.0, 100.0), Some(0.0));
    }
}
