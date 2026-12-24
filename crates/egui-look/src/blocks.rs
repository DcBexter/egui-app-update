//! The building blocks. Each one brings its own distances and colours, whatever the [`Ui`] around it has set: in a
//! `MenuBar`, for example, egui leaves two pixels beside the text of a button and takes its colour away.
use crate::{CARD_CORNER, DIALOG_CORNER, Pal, pal, sizes, step, theme};
use egui::{
    Atom, Button, Color32, Frame, Label, Layout, Margin, Modal, ModalResponse, Response, RichText, Stroke, Style,
    TextEdit, TextWrapMode, Ui, Widget, vec2,
};

/// Adds a widget with the style of [`crate::set_up`], changed by `change`, instead of that of the `Ui`.
fn own(ui: &mut Ui, change: impl FnOnce(&mut Style), widget: impl Widget) -> Response {
    let before = ui.style().clone();
    ui.set_style(ui.ctx().style_of(theme(ui)));
    change(ui.style_mut());
    let response = ui.add(widget);
    ui.set_style(before);
    // egui does not scroll to what Tab reaches; a click and `request_focus` have no direction
    if response.gained_focus() && response.focused_via() != Some(egui::FocusDirection::None) {
        response.scroll_to_me(None);
    }
    response
}

pub(crate) fn hovered(fill: Color32, pal: &Pal) -> Color32 {
    fill.lerp_to_gamma(pal.on_accent, 0.12)
}

fn filled(style: &mut Style, pal: &Pal, fill: Color32) {
    let widgets = &mut style.visuals.widgets;
    let ring = Stroke::new(2.0, pal.text);
    for (widget, fill, stroke) in [
        (&mut widgets.inactive, fill, Stroke::NONE),
        (&mut widgets.hovered, hovered(fill, pal), Stroke::NONE),
        // pressed, or reached with the keyboard
        (&mut widgets.active, hovered(fill, pal), ring),
    ] {
        (widget.weak_bg_fill, widget.bg_stroke, widget.fg_stroke.color) = (fill, stroke, pal.on_accent);
    }
}

/// The button for what the window is there for. One per window, and the one Enter presses.
pub fn main_button(ui: &mut Ui, text: &str) -> Response {
    filled_button(ui, text, pal(ui).accent)
}

/// Instead of [`main_button`] when something is lost for good. Enter should not press it.
pub fn danger_button(ui: &mut Ui, text: &str) -> Response {
    filled_button(ui, text, pal(ui).danger)
}

/// With its text in the middle, where egui follows the `Ui` around it, and never on two lines.
fn text_button(ui: &Ui, text: &str) -> Button<'static> {
    let atoms = (Atom::grow(), text.to_owned(), Atom::grow());
    Button::new(atoms).gap(0.0).wrap_mode(TextWrapMode::Extend).min_size(vec2(sizes(ui.ctx()).button, 0.0))
}

fn filled_button(ui: &mut Ui, text: &str, fill: Color32) -> Response {
    let (pal, button) = (pal(ui), text_button(ui, text));
    own(ui, |style| filled(style, pal, fill), button)
}

/// Every other button.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    let button = text_button(ui, text);
    own(ui, |_| {}, button)
}

/// A button that is only a sign from [`crate::icon`]. `name` is what it does: for the tooltip and for programs that
/// read the screen aloud.
pub fn icon_button(ui: &mut Ui, sign: &str, name: &str) -> Response {
    let sizes = sizes(ui.ctx());
    let button = Button::new(RichText::new(sign).size(sizes.text + 4.0))
        .frame_when_inactive(false)
        .min_size(egui::Vec2::splat(sizes.height));
    let response = own(ui, |style| style.spacing.button_padding = vec2(step::XS, 0.0), button);
    response.ctx.accesskit_node_builder(response.id, |node| node.set_label(name));
    response.on_hover_text(name).on_disabled_hover_text(name)
}

/// The coloured button in a menu bar, for example for a new version. It is as high as the bar.
pub fn bar_button(ui: &mut Ui, text: &str) -> Response {
    let (pal, height) = (pal(ui), ui.spacing().interact_size.y);
    let change = |style: &mut Style| {
        filled(style, pal, pal.accent);
        style.spacing.button_padding = vec2(step::S, 0.0);
        style.spacing.interact_size.y = height;
    };
    own(ui, change, Button::new(text).wrap_mode(TextWrapMode::Extend))
}

/// A menu bar whose menus and entries have room beside their text, and whose checkboxes can be seen. In egui's own
/// it is two pixels, and without the border that egui takes away in menus an empty checkbox is white on white.
pub fn menu_bar<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    let pal = pal(ui);
    let menu = |style: &mut Style| {
        egui::containers::menu::menu_style(style);
        style.spacing.button_padding = vec2(step::S, 0.0);
        style.visuals.widgets.inactive.bg_fill = menu_box(pal);
    };
    let bar = move |style: &mut Style| {
        menu(style);
        style.spacing.item_spacing.x = 0.0;
    };
    let config = egui::containers::menu::MenuConfig::new().style(menu);
    egui::MenuBar::new().style(bar).config(config).ui(ui, content).inner
}

/// A slider whose rail can be seen. egui paints it like the inside of a checkbox. The width is that of the `Ui`.
pub fn slider(ui: &mut Ui, slider: egui::Slider<'_>) -> Response {
    let (pal, width) = (pal(ui), ui.spacing().slider_width);
    let change = |style: &mut Style| {
        style.spacing.slider_width = width;
        style.visuals.widgets.inactive.bg_fill = rail(pal);
        style.visuals.selection.bg_fill = pal.accent;
    };
    own(ui, change, slider.trailing_fill(true))
}

/// Stands out from the menu, as the check mark does from it, see the test.
pub(crate) fn menu_box(pal: &Pal) -> Color32 {
    pal.card.lerp_to_gamma(pal.weak, 0.7)
}

/// WCAG 2.2: 3 for parts one has to see, see the test.
pub(crate) fn rail(pal: &Pal) -> Color32 {
    pal.card.lerp_to_gamma(pal.weak, 0.8)
}

/// Around empty checkboxes and fields. They stand on every background, so it lets that shine through; 3 here too.
pub(crate) fn border(pal: &Pal) -> Color32 {
    pal.weak.gamma_multiply(0.7)
}

/// A label and what it is for beside it. All rows of a window have the same column for the labels.
pub fn row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> Response) -> Response {
    let sizes = sizes(ui.ctx());
    ui.horizontal(|ui| {
        let size = vec2(sizes.label, sizes.height);
        let label = ui.allocate_ui_with_layout(size, Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(size.x);
            ui.add(Label::new(label).wrap())
        });
        add(ui).labelled_by(label.inner.id)
    })
    .inner
}

/// A line to type into, with its label.
pub fn field(ui: &mut Ui, label: &str, text: &mut String) -> Response {
    row(ui, label, |ui| {
        own(ui, |_| {}, TextEdit::singleline(text).desired_width(f32::INFINITY).align(egui::Align2::LEFT_CENTER))
    })
}

/// What belongs together, with a line around it. Takes the whole width.
pub fn card<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    let frame = Frame::new()
        .fill(pal(ui).card)
        .stroke(Stroke::new(1.0, pal(ui).line))
        .corner_radius(CARD_CORNER)
        .inner_margin(Margin::same(sizes(ui.ctx()).card as i8));
    let show = |ui: &mut Ui| {
        ui.set_width(ui.available_width());
        content(ui)
    };
    frame.show(ui, show).inner
}

/// The frame of [`dialog`], for windows that stand elsewhere.
pub fn dialog_frame(ctx: &egui::Context) -> Frame {
    Frame::popup(&ctx.global_style()).corner_radius(DIALOG_CORNER).inner_margin(Margin::same(sizes(ctx).dialog as i8))
}

/// A question in the middle of the window: title, content and, at the end of `content`, [`buttons`].
///
/// `should_close` of the answer is true after Esc and after a click beside it; whoever may lose what was typed only
/// looks at Esc.
pub fn dialog<R>(ctx: &egui::Context, title: &str, width: f32, content: impl FnOnce(&mut Ui) -> R) -> ModalResponse<R> {
    Modal::new(egui::Id::unique(("egui-look dialog", title)))
        .frame(dialog_frame(ctx))
        .backdrop_color(Color32::from_black_alpha(110))
        .show(ctx, |ui| {
            ui.set_width(width.min(ctx.content_rect().width() - 2.0 * (sizes(ctx).dialog + step::S)));
            ui.heading(title);
            ui.add_space(step::S);
            content(ui)
        })
}

/// The last row of a dialog: first the main button, then the others, Cancel last.
pub fn buttons<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(step::L - ui.spacing().item_spacing.y);
    ui.horizontal(content).inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Density, icon, set_up};
    use egui_kittest::{Harness, kittest::Queryable};

    const ALL: [Density; 3] = [Density::Compact, Density::Normal, Density::Large];

    fn rig<'a>(density: Density, draw: impl FnMut(&mut Ui) + 'a) -> Harness<'a> {
        let mut rig = Harness::builder()
            .with_size([900.0, 600.0])
            .with_context_setup(move |ctx| set_up(ctx, density))
            .build_ui(draw);
        rig.run_steps(3);
        rig
    }

    fn text_width(ui: &Ui, text: &str) -> f32 {
        let font = egui::TextStyle::Button.resolve(ui.style());
        ui.painter().layout_no_wrap(text.into(), font, Color32::WHITE).size().x
    }

    type Block = fn(&mut Ui, &str) -> Response;
    type Distance = fn(Density) -> f32;

    #[test]
    fn buttons_keep_their_distances_everywhere() {
        const TEXT: &str = "A text that is wider than any button has to be";
        let icon: Block = |ui, text| icon_button(ui, icon::GEAR, text);
        let blocks: [(&str, Block, Distance); 5] = [
            ("main", main_button, |density| density.sizes().inside),
            ("danger", danger_button, |density| density.sizes().inside),
            ("button", button, |density| density.sizes().inside),
            ("bar", bar_button, |_| step::S),
            ("icon", icon, |_| 0.0),
        ];
        for density in ALL {
            for (name, block, beside) in blocks {
                rig(density, |ui| {
                    let free = block(ui, TEXT).rect;
                    let bar = egui::MenuBar::new().ui(ui, |ui| block(ui, TEXT).rect).inner;
                    let own_bar = menu_bar(ui, |ui| block(ui, TEXT).rect);
                    for rect in [free, bar, own_bar] {
                        assert_eq!(rect.width().round(), free.width().round(), "{density:?}, {name}");
                        assert!(rect.height() >= density.sizes().height - 0.5, "{density:?}, {name}: {rect:?}");
                    }
                    if name == "icon" {
                        assert!(free.width() >= density.sizes().text + 4.0 + step::S, "{density:?}, {name}: {free:?}");
                    } else {
                        let room = (free.width() - text_width(ui, TEXT)) / 2.0;
                        assert!((room - beside(density)).abs() < 1.0, "{density:?}, {name}: {room}");
                    }
                });
            }
        }
    }

    #[test]
    fn short_texts_are_in_the_middle() {
        let mut middle = 0.0;
        let rig = rig(Density::Normal, |ui| middle = button(ui, "OK").rect.center().x);
        let texts = rig.output().shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.visual_bounding_rect().center().x),
            _ => None,
        });
        let found: Vec<f32> = texts.collect();
        drop(rig);
        assert!(found.len() == 1 && (found[0] - middle).abs() < 1.5, "{found:?}, {middle}");
    }

    #[test]
    fn the_style_around_a_block_stays() {
        rig(Density::Normal, |ui| {
            ui.spacing_mut().button_padding = vec2(1.0, 1.0);
            main_button(ui, "OK");
            assert_eq!(ui.spacing().button_padding, vec2(1.0, 1.0));
        });
    }

    #[test]
    fn menus_have_room_beside_their_text() {
        rig(Density::Normal, |ui| {
            let menu = menu_bar(ui, |ui| ui.menu_button("File", |_| {}).response.rect);
            let room = (menu.width() - text_width(ui, "File")) / 2.0;
            assert!((room - step::S).abs() < 1.0, "{room}");
        });
    }

    #[test]
    fn fields_and_buttons_line_up() {
        for density in ALL {
            let mut text = String::from("Text");
            rig(density, |ui| {
                let field = field(ui, "Name", &mut text).rect.height();
                assert_eq!((field, button(ui, "OK").rect.height()), (density.sizes().height, density.sizes().height));
            });
        }
    }

    #[test]
    fn a_dialog_has_a_margin_and_can_be_operated() {
        let (mut name, mut pressed) = (String::new(), "");
        let mut rig = rig(Density::Normal, |ui| {
            let answer = dialog(ui.ctx(), "Title", 400.0, |ui| {
                field(ui, "Name", &mut name);
                buttons(ui, |ui| {
                    if main_button(ui, "Save").clicked() {
                        pressed = "Save";
                    }
                    button(ui, "Cancel");
                });
                ui.min_rect()
            });
            let outside = answer.response.rect;
            assert!(outside.left() + step::XL <= answer.inner.left() + 0.5, "{outside:?} {:?}", answer.inner);
        });
        rig.get_by_label("Title");
        // found by the label beside it
        rig.get_by_role_and_label(egui::accesskit::Role::TextInput, "Name").focus();
        rig.run_steps(2);
        rig.get_by_label("Save").click();
        rig.run_steps(2);
        drop(rig);
        assert_eq!(pressed, "Save");
    }

    /// WCAG 2.4.7. A click or a program that sets the focus leaves the content where it is.
    #[test]
    fn the_keyboard_brings_a_button_into_sight() {
        let mut offset = 0.0;
        let mut scrolled = |act: fn(&mut Harness)| {
            let mut rig = rig(Density::Normal, |ui| {
                let area = egui::ScrollArea::vertical().max_height(100.0);
                let blocks = [button, main_button, danger_button];
                offset = area
                    .show(ui, |ui| (0..9).for_each(|i| _ = blocks[i % 3](ui, &i.to_string())))
                    .state
                    .clamped_offset()
                    .y;
            });
            act(&mut rig);
            rig.run_steps(5);
            drop(rig);
            offset
        };
        let tab = |rig: &mut Harness| {
            (0..9).for_each(|_| {
                rig.key_press(egui::Key::Tab);
                rig.run_steps(1);
            })
        };
        let last = 9.0 * (Density::Normal.sizes().height + step::S) - step::S - 100.0;
        assert!((scrolled(tab) - last).abs() < 1.0);
        assert!(scrolled(|rig| rig.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Tab)) > last - 1.0);
        // the third one is cut off at the bottom
        assert_eq!(scrolled(|rig| rig.get_by_label("2").click()), 0.0);
        assert_eq!(scrolled(|rig| rig.get_by_label("8").focus()), 0.0);
    }

    #[test]
    fn a_sign_has_a_name() {
        rig(Density::Normal, |ui| {
            icon_button(ui, icon::GEAR, "Settings");
        })
        .get_by_label("Settings");
    }
}
