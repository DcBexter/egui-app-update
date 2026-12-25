//! The band: large signs with a word below them, for what a program is mostly used for. In a menu the same buttons are
//! entries, so in a small window a program can put its groups into a [`crate::menu_bar`] and leave the rest as it is.
use crate::{icon, menu_button, pal, sizes, step};
use egui::containers::menu::{MenuConfig, is_in_menu};
use egui::text::LayoutJob;
use egui::{
    Align, Align2, Button, Color32, FontId, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo,
    pos2, vec2,
};

/// A sign from [`crate::icon`] with its text below. `\n` is where the text may go to a second line, which it does in
/// [`crate::Density::Large`]. Lock it with `ui.add_enabled`.
#[must_use = "Add it with `ui.add`"]
pub struct BandButton<'a> {
    sign: &'a str,
    text: &'a str,
    color: Option<Color32>,
    selected: Option<bool>,
}

impl<'a> BandButton<'a> {
    pub fn new(sign: &'a str, text: &'a str) -> Self {
        Self { sign, text, color: None, selected: None }
    }

    /// Of the sign, instead of the accent: `danger` for what is lost for good.
    pub fn color(mut self, color: Color32) -> Self {
        self.color = Some(color);
        self
    }

    /// For buttons that stay on, such as the page that is shown.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    fn entry(self, ui: &mut Ui, name: &str) -> Response {
        let on = self.selected == Some(true);
        let mut entry = Button::selectable(on, format!("{}  {name}", self.sign));
        if on {
            entry = entry.right_text(icon::CHECK);
        }
        ui.add(entry)
    }

    fn large(self, ui: &mut Ui, name: &str) -> Response {
        let (pal, sizes) = (pal(ui), sizes(ui.ctx()));
        let text = if sizes.band_lines > 1 { self.text } else { name };
        let (sign, font) = (sizes.height - 6.0, FontId::proportional((sizes.text * 0.9).floor()));
        let mut job = LayoutJob::simple(text.into(), font.clone(), pal.text, f32::INFINITY);
        job.halign = Align::Center;
        let text = ui.painter().layout_job(job);
        let lines = ui.fonts_mut(|fonts| fonts.row_height(&font)) * sizes.band_lines as f32;
        // one line or two, all buttons of a band are of the same height
        let size = vec2(
            (text.size().x + 2.0 * step::S).max(sizes.height * 2.25),
            step::XS + sign + step::XS + lines.max(text.size().y) + step::XS + MARK,
        );
        let (rect, response) = ui.allocate_exact_size(size.ceil(), Sense::click());
        if !ui.is_rect_visible(rect) {
            return response;
        }
        let on = self.selected == Some(true);
        let fill = if on || response.is_pointer_button_down_on() {
            pal.selected
        } else if response.hovered() {
            pal.hover
        } else {
            Color32::TRANSPARENT
        };
        // like the other buttons that are filled
        let ring = if response.has_focus() { Stroke::new(2.0, pal.text) } else { Stroke::NONE };
        let painter = ui.painter();
        painter.rect(rect, 6.0, fill, ring, StrokeKind::Inside);
        if on {
            // `selected` alone hardly stands out
            let mark = Rect::from_center_size(rect.center_bottom() - vec2(0.0, MARK), vec2(rect.width() / 2.0, MARK));
            painter.rect_filled(mark, MARK / 2.0, pal.accent);
        }
        let middle = pos2(rect.center().x, rect.top() + step::XS + sign / 2.0);
        let color = self.color.unwrap_or(pal.accent);
        painter.text(middle, Align2::CENTER_CENTER, self.sign, FontId::proportional(sign), color);
        painter.galley(pos2(middle.x, rect.top() + 2.0 * step::XS + sign), text, pal.text);
        response
    }
}

/// How thick the line below a selected button is.
const MARK: f32 = 3.0;

impl Widget for BandButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let (name, selected) = (self.text.replace('\n', " "), self.selected);
        let response = if is_in_menu(ui) { self.entry(ui, &name) } else { self.large(ui, &name) };
        response.widget_info(|| match selected {
            Some(selected) => WidgetInfo::selected(Role::Button, ui.is_enabled(), selected, &name),
            None => WidgetInfo::labeled(Role::Button, ui.is_enabled(), &name),
        });
        response
    }
}

/// Buttons of a band that belong together, with their title below. In a [`crate::menu_bar`] it is a menu.
/// `dyn`, or every group would bring the menus of egui into the program once more.
pub fn band_group(ui: &mut Ui, title: &str, content: &mut dyn FnMut(&mut Ui)) {
    if ui.stack().iter().any(|part| part.info.tags.contains(MenuConfig::MENU_CONFIG_TAG)) {
        menu_button(ui, title, content);
        return;
    }
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = vec2(step::XS, step::XS);
        let buttons = ui.horizontal(content).response.rect;
        let font = FontId::proportional(sizes(ui.ctx()).small);
        let title = ui.painter().layout_no_wrap(title.into(), font, pal(ui).weak);
        let (rect, response) = ui.allocate_exact_size(vec2(buttons.width(), title.size().y), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, title.text()));
        ui.painter().galley(pos2(rect.center().x - title.size().x / 2.0, rect.top()), title, pal(ui).weak);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Density, menu_bar, set_up};
    use egui_kittest::{Harness, kittest::Queryable};

    const DENSITIES: [Density; 3] = [Density::Compact, Density::Normal, Density::Large];

    fn rig<'a>(density: Density, draw: impl FnMut(&mut Ui) + 'a) -> Harness<'a> {
        let mut rig = Harness::builder()
            .with_size([700.0, 300.0])
            .with_context_setup(move |ctx| set_up(ctx, density))
            .build_ui(draw);
        rig.run_steps(3);
        rig
    }

    fn pages(ui: &mut Ui, pressed: &mut Vec<&'static str>) {
        band_group(ui, "Pages", &mut |ui| {
            for (name, on) in [("Write\ninvoice", true), ("Recipients", false)] {
                if ui.add(BandButton::new(icon::FILES, name).selected(on)).clicked() {
                    pressed.push(name);
                }
            }
            if ui.add_enabled(false, BandButton::new(icon::TRASH, "Locked")).clicked() {
                pressed.push("Locked");
            }
        });
    }

    #[test]
    fn buttons_of_a_band_have_the_same_height() {
        for density in DENSITIES {
            let rig = rig(density, |ui| pages(ui, &mut vec![]));
            let rects = ["Write invoice", "Recipients", "Locked"].map(|name| rig.get_by_label(name).rect());
            assert!(rects.iter().all(|rect| rect.y_range() == rects[0].y_range()), "{density:?}: {rects:?}");
            assert!(rig.get_by_label("Pages").rect().top() >= rects[0].bottom());
        }
    }

    #[test]
    fn the_text_stays_inside() {
        for density in DENSITIES {
            let rig = rig(density, |ui| _ = ui.add(BandButton::new(icon::FILES, "A rather\nlong description")));
            let button = rig.get_by_label("A rather long description").rect();
            let texts = rig.output().shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.visual_bounding_rect()),
                _ => None,
            });
            let texts: Vec<_> = texts.collect();
            assert_eq!(texts.len(), 2);
            for text in texts {
                assert!(button.contains_rect(text), "{density:?}: {text:?} in {button:?}");
                assert!((text.center().x - button.center().x).abs() < 2.0, "{density:?}: {text:?} in {button:?}");
            }
        }
    }

    #[test]
    fn a_band_works_large_and_as_menus() {
        for narrow in [false, true] {
            let mut pressed = vec![];
            let mut rig = rig(Density::Large, |ui| match narrow {
                true => menu_bar(ui, |ui| pages(ui, &mut pressed)),
                false => _ = ui.horizontal_top(|ui| pages(ui, &mut pressed)),
            });
            for name in ["Recipients", "Locked"] {
                if narrow {
                    assert!(rig.query_by_label(name).is_none());
                    rig.get_by_label("Pages").click();
                    rig.run_steps(5);
                }
                rig.get_by_label(name).click();
                rig.run_steps(5);
                if narrow && rig.query_by_label(name).is_some() {
                    rig.key_press(egui::Key::Escape);
                    rig.run_steps(5);
                }
            }
            drop(rig);
            assert_eq!(pressed, ["Recipients"], "narrow: {narrow}");
        }
    }
}
