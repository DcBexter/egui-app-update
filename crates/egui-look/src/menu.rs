//! Menus that stay beside their button, whatever the height of the window. In egui a menu that is too high covers the
//! menu bar, and its last entries are below the window where nothing reaches them. These scroll instead.
use crate::{keyboard, pal};
use egui::containers::menu::{MenuButton, SubMenu, SubMenuButton, is_in_menu};
use egui::{
    Atom, Button, Frame, Id, IdSalt, InnerResponse, IntoAtoms, PointerButton, Popup, Rect, Response, ScrollArea,
    Stroke, StrokeKind, Ui, Vec2,
    accesskit::{Role, Toggled},
    style::ScrollStyle,
    vec2,
};

/// Instead of `ui.menu_button`, in menus too.
pub fn menu_button<'a, R>(
    ui: &mut Ui,
    atoms: impl IntoAtoms<'a>,
    content: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<Option<R>> {
    let (response, inner) = if is_in_menu(ui) {
        let button = Button::new(atoms.into_atoms()).right_text(SubMenuButton::arrow_atom(None));
        let open = {
            let id = SubMenu::id_from_widget_id(ui.next_auto_id());
            egui::containers::menu::MenuState::from_ui(ui, |state, _| state.open_item == Some(id))
        };
        let inactive = ui.visuals().widgets.inactive;
        if open {
            ui.visuals_mut().widgets.inactive = ui.visuals().widgets.open;
        }
        let response = ui.add(button);
        ui.visuals_mut().widgets.inactive = inactive;
        let mut seen = response.clone();
        seen.rect = response.rect.intersect(ui.clip_rect());
        if !seen.rect.is_positive() {
            // egui would open it under the pointer, too, where the button is scrolled out of sight
            seen.rect = Rect::NOTHING;
        } else if let Some(menu) = ui.memory(|memory| memory.area_rect(ui.layer_id().id)) {
            // over the scroll bar, for the pointer on its way as well
            let right = menu.right() - Frame::menu(ui.style()).total_margin().right;
            seen.rect.max.x = seen.rect.right().max(right);
            seen.interact_rect.max.x = seen.rect.right();
        }
        let inner = SubMenu::new().show(ui, &seen, |ui| menu_rows(ui, Some(response.rect), content));
        (response, inner)
    } else {
        // the menu opens after a click, so the button has been there before
        let beside = ui.ctx().read_response(ui.next_auto_id()).map(|button| button.rect);
        let focused = ui.memory(|memory| memory.focused());
        let (response, inner) = MenuButton::new(atoms).ui(ui, |ui| menu_rows(ui, beside, content));
        if closed_by_keyboard(ui, &response) && ui.memory(|memory| memory.focused()) == focused {
            keyboard::give_back(ui.ctx(), response.id);
        }
        (response, inner)
    };
    InnerResponse::new(inner.map(|inner| inner.inner), response)
}

/// Whether a menu that was opened with the keyboard has just been closed with it. egui forgets the focus then, and Tab
/// would start again at the top of the window. Only a button that had the focus gets it back: after the mouse or a click
/// of a screen reader nothing may have it, or the keys of the program stay without effect.
fn closed_by_keyboard(ui: &Ui, button: &Response) -> bool {
    let key = button.id.with("opened with the keyboard");
    let before = ui.data_mut(|data| data.remove_temp::<bool>(key)).unwrap_or_default();
    let by_keyboard =
        if button.clicked() { button.has_focus() && !button.clicked_by(PointerButton::Primary) } else { before };
    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(button));
    if open {
        ui.data_mut(|data| data.insert_temp(key, by_keyboard));
    }
    // the pointer opens the next menu of a bar without a click
    let other = Popup::is_any_open(ui.ctx());
    !open && !other && by_keyboard && !ui.input(|input| input.pointer.any_click())
}

/// Instead of `response.context_menu`.
pub fn context_menu<R>(response: &Response, content: impl FnOnce(&mut Ui) -> R) -> Option<InnerResponse<R>> {
    let mut menu = Popup::context_menu(response);
    let by_keyboard = by_keyboard(response);
    if response.secondary_clicked() {
        response.ctx.data_mut(|data| data.remove::<bool>(by_keyboard));
    } else if response.ctx.data(|data| data.get_temp::<bool>(by_keyboard)).is_some() {
        menu = menu.at_position(response.rect.left_bottom() + vec2(response.rect.height(), 0.0));
    }
    menu.show(|ui| menu_rows(ui, None, content))
}

/// Opens the [`context_menu`] of this below it, for the menu key and Shift+F10. Before `context_menu` is called for it.
pub fn open_context_menu(response: &Response) {
    response.ctx.data_mut(|data| data.insert_temp(by_keyboard(response), true));
    Popup::open_id(&response.ctx, Popup::default_response_id(response));
}

fn by_keyboard(response: &Response) -> Id {
    response.id.with("menu by keyboard")
}

/// What is in a menu, for a [`Popup`] of the program's own. `beside` is the button it opens at, which it leaves free.
pub fn menu_rows<R>(ui: &mut Ui, beside: Option<Rect>, content: impl FnOnce(&mut Ui) -> R) -> R {
    let pal = pal(ui);
    // Menus of egui have no borders, and `selected` alone hardly stands out from the menu.
    let visuals = ui.visuals_mut();
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, pal.text);
    (visuals.selection.bg_fill, visuals.selection.stroke.color) = (pal.accent, pal.on_accent);
    let window = ui.ctx().content_rect();
    // a submenu starts at the upper or lower edge of its button, every other menu at the opposite one
    let room =
        beside.map_or(window.height(), |button| (window.bottom() - button.bottom()).max(button.top() - window.top()));
    let frame = Frame::popup(ui.style()).total_margin().sum().y;
    let least = 3.0 * ui.spacing().interact_size.y;
    // egui looks for another place if the menu is a fraction of a pixel too high
    let height = (room - frame - 1.0).max(least).min(window.height() - frame);
    ui.set_max_height(height);

    let scroll = std::mem::replace(&mut ui.spacing_mut().scroll, ScrollStyle::thin());
    let mut area = ScrollArea::vertical().max_height(height).min_scrolled_height(0.0);
    if ui.is_sizing_pass() {
        // it has just opened
        area = area.vertical_scroll_offset(0.0);
    }
    let rows = area.show(ui, |ui| {
        ui.spacing_mut().scroll = scroll;
        let inner = content(ui);
        show_reached(ui);
        inner
    });
    if rows.content_size.y > rows.inner_rect.height() {
        // egui measures the menu without the scroll bar, which would take its room from the longest entry
        ui.set_min_width(rows.content_size.x + ScrollStyle::thin().allocated_width());
    }
    rows.inner
}

/// Instead of `ui.checkbox` in a menu: egui has one colour there for boxes with and without a check mark, and none in
/// which both the box and the mark stand out. `shortcut` may be empty.
pub fn menu_check(ui: &mut Ui, on: &mut bool, text: &str, shortcut: &str) -> Response {
    let mut response = marked(ui, *on, Role::MenuItemCheckBox, text, shortcut);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
}

/// Instead of `ui.radio` in a menu, for one of several. The program takes over the value when it is clicked.
pub fn menu_radio(ui: &mut Ui, on: bool, text: &str, shortcut: &str) -> Response {
    marked(ui, on, Role::MenuItemRadio, text, shortcut)
}

/// An entry with a mark in front: filled when it is on, only a border when not.
fn marked(ui: &mut Ui, on: bool, role: Role, text: &str, shortcut: &str) -> Response {
    let (mark, size) = (IdSalt::new("mark"), ui.spacing().icon_width);
    let entry = Button::new((Atom::custom(mark, Vec2::splat(size)), text)).gap(ui.spacing().icon_spacing);
    let entry = entry.shortcut_text(shortcut).atom_ui(ui);
    if let Some(rect) = entry.rect(mark) {
        let rect = Rect::from_center_size(rect.center(), Vec2::splat(size));
        let (pal, painter, round) = (pal(ui), ui.painter(), role == Role::MenuItemRadio);
        let corner = if round { size / 2.0 } else { 4.0 };
        if on {
            painter.rect_filled(rect, corner, pal.accent);
        } else {
            painter.rect_stroke(rect, corner, Stroke::new(1.5, pal.weak), StrokeKind::Inside);
        }
        if on && round {
            painter.circle_filled(rect.center(), size * 0.2, pal.on_accent);
        } else if on {
            let line = [(0.24, 0.52), (0.43, 0.7), (0.77, 0.32)].map(|(x, y)| rect.min + size * vec2(x, y));
            painter.line(line.to_vec(), Stroke::new(size / 8.0, pal.on_accent));
        }
    }
    let response = entry.response;
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_role(role);
        // egui would read the shortcut as a part of the name
        node.set_label(text);
        if !shortcut.is_empty() {
            node.set_keyboard_shortcut(shortcut);
        }
        node.set_toggled(if on { Toggled::True } else { Toggled::False });
    });
    response
}

/// egui does not scroll to what the arrow keys reach.
fn show_reached(ui: &Ui) {
    let last = ui.unique_id().with("reached");
    let reached = ui.memory(|memory| memory.focused());
    let before = ui.data_mut(|data| std::mem::replace(data.get_temp_mut_or_default::<Option<Id>>(last), reached));
    if reached != before
        && let Some(row) = reached.and_then(|id| ui.ctx().read_response(id))
        && row.layer_id == ui.layer_id()
    {
        row.scroll_to_me(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Density, menu_bar, set_up};
    use egui::{Event, Key, Modifiers, MouseWheelUnit, TouchPhase};
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

    const HEIGHT: f32 = 300.0;

    fn rig<'a>(density: Density, draw: impl FnMut(&mut Ui) + 'a) -> Harness<'a> {
        let mut rig = Harness::builder()
            .with_size([700.0, HEIGHT])
            .with_context_setup(move |ctx| set_up(ctx, density))
            .build_ui(draw);
        rig.run_steps(3);
        rig
    }

    fn click(rig: &mut Harness, name: &str) {
        rig.get_by_label(name).click();
        rig.run_steps(5);
    }

    fn wheel(rig: &mut Harness, at: egui::Pos2, lines: f32) {
        rig.hover_at(at);
        rig.run_steps(2);
        rig.event(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, lines),
            phase: TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        });
        rig.run_steps(40);
    }

    fn rows(ui: &mut Ui, count: usize, pressed: &mut String) {
        for i in 0..count {
            if ui.button(format!("Row {i}")).clicked() {
                *pressed = format!("Row {i}");
                ui.close();
            }
        }
    }

    fn menu_rect(rig: &Harness, row: &str) -> Rect {
        let layer = rig.ctx.layer_id_at(rig.get_by_label(row).rect().center()).unwrap();
        rig.ctx.memory(|memory| memory.area_rect(layer.id)).unwrap()
    }

    #[test]
    fn a_high_menu_leaves_the_bar_free_and_reaches_its_last_entry() {
        for density in [Density::Compact, Density::Normal, Density::Large] {
            for by_keyboard in [false, true] {
                let mut pressed = String::new();
                let mut rig = rig(density, |ui| {
                    menu_bar(ui, |ui| menu_button(ui, "File", |ui| rows(ui, 30, &mut pressed)));
                });
                click(&mut rig, "File");
                let (bar, menu) = (rig.get_by_label("File").rect(), menu_rect(&rig, "Row 1"));
                assert!(menu.top() >= bar.bottom() - 0.5, "{density:?}: {menu:?} covers {bar:?}");
                assert!(menu.bottom() <= HEIGHT, "{density:?}: {menu:?}");
                assert!(rig.get_by_label("Row 29").rect().top() > HEIGHT);
                if by_keyboard {
                    rig.key_press(Key::ArrowUp);
                    rig.run_steps(40);
                } else {
                    wheel(&mut rig, menu.center(), -100.0);
                }
                let last = rig.get_by_label("Row 29").rect();
                assert!(menu.contains_rect(last), "{density:?}, {by_keyboard}: {last:?} in {menu:?}");
                click(&mut rig, "Row 29");
                assert!(rig.query_by_label("Row 29").is_none());

                // opened again it starts at the top
                click(&mut rig, "File");
                assert!(menu.contains_rect(rig.get_by_label("Row 0").rect()));
                drop(rig);
                assert_eq!(pressed, "Row 29");
            }
        }
    }

    #[test]
    fn the_scroll_bar_takes_no_room_from_the_entries() {
        let long = "An entry that is a good deal longer than all the others";
        let mut rig = rig(Density::Normal, |ui| {
            menu_bar(ui, |ui| {
                menu_button(ui, "File", |ui| {
                    _ = ui.button(long);
                    rows(ui, 30, &mut String::new());
                })
            });
        });
        click(&mut rig, "File");
        let height = |name: &str| rig.get_by_label(name).rect().height();
        assert_eq!(height(long), height("Row 1"));
        let before = menu_rect(&rig, long);
        rig.run_steps(20);
        assert_eq!(menu_rect(&rig, long), before);
    }

    #[test]
    fn a_menu_with_room_stays_as_it_was() {
        let size = |own: bool| {
            let mut rig = rig(Density::Normal, |ui| {
                let sub = |ui: &mut Ui| rows(ui, 2, &mut String::new());
                menu_bar(ui, |ui| match own {
                    true => _ = menu_button(ui, "File", |ui| (menu_button(ui, "Sub", sub), ui.button("Last"))),
                    false => _ = ui.menu_button("File", |ui| (ui.menu_button("Sub", sub), ui.button("Last"))),
                });
            });
            click(&mut rig, "File");
            click(&mut rig, "Sub");
            ["Sub", "Last", "Row 1"].map(|row| menu_rect(&rig, row).union(rig.get_by_label(row).rect()))
        };
        for (own, before) in size(true).into_iter().zip(size(false)) {
            // the scroll area rounds its width
            assert!((own.min - before.min).length() < 1.0 && (own.max - before.max).length() < 1.0, "{own} {before}");
        }
    }

    /// WCAG 2.1.1 and 2.4.3.
    #[test]
    fn menus_can_be_used_with_the_keyboard_alone() {
        let search = Id::unique("search");
        let mut pressed = String::new();
        let mut rig = rig(Density::Normal, |ui| {
            menu_bar(ui, |ui| {
                menu_button(ui, "File", |ui| {
                    rows(ui, 2, &mut pressed);
                    menu_button(ui, "Sub", |ui| {
                        if ui.button("Inside").clicked() {
                            pressed = "Inside".into();
                            ui.close();
                        }
                    });
                    if ui.button("Search").clicked() {
                        ui.memory_mut(|memory| memory.request_focus(search));
                        ui.close();
                    }
                });
                menu_button(ui, "Help", |ui| ui.button("About"));
            });
            let found = ui.interact(ui.max_rect(), search, egui::Sense::focusable_noninteractive());
            found.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Found"));
        });
        let focus = |rig: &Harness| rig.ctx.memory(|memory| memory.focused());
        let keys = |rig: &mut Harness, keys: &[Key]| {
            for key in keys {
                rig.key_press(*key);
                rig.run_steps(5);
            }
        };
        let is_open = |rig: &Harness| rig.query_by_label("Row 0").is_some();
        let file = |rig: &Harness| rig.get_by_label("File").is_focused();
        use Key::{ArrowDown, ArrowRight, ArrowUp, Enter, Escape, Tab};

        keys(&mut rig, &[Tab, Enter]);
        assert!(is_open(&rig));
        keys(&mut rig, &[ArrowDown, ArrowDown, Enter]);
        assert!(!is_open(&rig) && file(&rig));
        keys(&mut rig, &[Enter, Escape]);
        assert!(!is_open(&rig) && file(&rig));
        keys(&mut rig, &[Enter, ArrowUp, ArrowUp, ArrowRight]);
        assert!(rig.get_by_label("Inside").is_focused());
        keys(&mut rig, &[Enter]);
        assert!(!is_open(&rig) && file(&rig));
        // an entry that puts the focus somewhere has the last word
        keys(&mut rig, &[Enter, ArrowUp, Enter]);
        assert_eq!((is_open(&rig), focus(&rig)), (false, Some(search)));

        // opened with the mouse: afterwards the keys belong to the program again, as before
        click(&mut rig, "File");
        keys(&mut rig, &[Escape]);
        assert_eq!((is_open(&rig), focus(&rig)), (false, None));
        click(&mut rig, "File");
        keys(&mut rig, &[ArrowDown, Enter]);
        assert_eq!((is_open(&rig), focus(&rig)), (false, None));
        rig.get_by_label("File").click_accesskit();
        rig.run_steps(5);
        assert!(is_open(&rig));
        keys(&mut rig, &[Escape]);
        assert_eq!((is_open(&rig), focus(&rig)), (false, None));
        keys(&mut rig, &[Tab, Enter]);
        click(&mut rig, "Row 1");
        assert_eq!((is_open(&rig), focus(&rig)), (false, None));
        drop(rig);
        assert_eq!(pressed, "Row 1");
    }

    /// WCAG 1.4.11, as for the controls elsewhere.
    #[test]
    fn what_is_selected_or_reached_in_a_menu_can_be_seen() {
        use crate::{pal, tests::contrast};
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let mut seen = [0.0; 3];
            let mut rig = rig(Density::Normal, |ui| {
                ui.ctx().set_theme(theme);
                menu_bar(ui, |ui| {
                    let in_bar = ui.visuals().widgets.active.bg_stroke.color;
                    menu_button(ui, "File", |ui| {
                        let (visuals, pal) = (ui.visuals(), pal(ui));
                        let reached = visuals.widgets.active.bg_stroke.color;
                        seen = [
                            contrast(in_bar, pal.back),
                            contrast(reached, pal.card),
                            contrast(visuals.selection.bg_fill, pal.card),
                        ];
                        _ = ui.selectable_label(true, "Row");
                    })
                });
            });
            click(&mut rig, "File");
            drop(rig);
            assert!(seen.iter().all(|contrast| *contrast >= 3.0), "{theme:?}: {seen:?}");
        }
    }

    #[test]
    fn marks_say_and_show_what_is_on() {
        let (mut on, mut choice) = (false, 0);
        let mut rig = rig(Density::Normal, |ui| {
            menu_bar(ui, |ui| {
                menu_button(ui, "View", |ui| {
                    menu_check(ui, &mut on, "Status bar", "F8");
                    for (index, name) in ["Light", "Dark"].iter().enumerate() {
                        if menu_radio(ui, choice == index, name, "").clicked() {
                            choice = index;
                        }
                    }
                    ui.add_enabled_ui(false, |ui| menu_check(ui, &mut false, "Locked", ""));
                })
            });
        });
        let states = |rig: &mut Harness| {
            if rig.query_by_label("Light").is_none() {
                click(rig, "View");
            }
            ["Status bar", "Light", "Dark", "Locked"].map(|name| {
                let node = rig.get_by_label(name);
                node.accesskit_node().toggled() == Some(Toggled::True)
            })
        };
        assert_eq!(states(&mut rig), [false, true, false, false]);
        let accents = |rig: &Harness| {
            let filled = |shape: &&egui::epaint::ClippedShape| match &shape.shape {
                egui::Shape::Rect(rect) => [crate::DARK.accent, crate::LIGHT.accent].contains(&rect.fill),
                _ => false,
            };
            rig.output().shapes.iter().filter(filled).count()
        };
        assert_eq!(accents(&rig), 1);
        for name in ["Status bar", "Dark", "Locked"] {
            states(&mut rig);
            rig.get_by_label(name).click();
            rig.run_steps(5);
        }
        assert_eq!(states(&mut rig), [true, false, true, false]);
        assert_eq!(accents(&rig), 2);
    }

    #[test]
    fn a_context_menu_follows_the_arrow_keys() {
        let mut pressed = String::new();
        let mut rig = rig(Density::Normal, |ui| {
            let field = ui.allocate_response(vec2(600.0, 250.0), egui::Sense::click());
            field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Picture"));
            context_menu(&field, |ui| rows(ui, 3, &mut pressed));
        });
        for keys in [&[Key::Escape][..], &[Key::ArrowDown, Key::ArrowDown, Key::Enter]] {
            rig.get_by_label("Picture").click_secondary();
            rig.run_steps(5);
            rig.get_by_label("Row 0");
            for key in keys {
                rig.key_press(*key);
                rig.run_steps(5);
            }
            assert!(rig.query_by_label("Row 0").is_none());
        }
        drop(rig);
        assert_eq!(pressed, "Row 1");
    }

    #[test]
    fn a_menu_at_the_bottom_opens_upwards() {
        let mut rig = rig(Density::Normal, |ui| {
            ui.add_space(HEIGHT - 60.0);
            menu_button(ui, "More", |ui| rows(ui, 30, &mut String::new()));
        });
        click(&mut rig, "More");
        let (button, menu) = (rig.get_by_label("More").rect(), menu_rect(&rig, "Row 1"));
        assert!(menu.top() >= 0.0 && menu.bottom() <= button.top() + 0.5, "{menu:?} {button:?}");
    }

    #[test]
    fn submenus_and_context_menus_reach_their_last_entry() {
        let mut pressed = String::new();
        let mut rig = rig(Density::Normal, |ui| {
            let field = ui.allocate_response(vec2(600.0, 250.0), egui::Sense::click());
            field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Picture"));
            context_menu(&field, |ui| {
                rows(ui, 3, &mut String::new());
                menu_button(ui, "Sub", |ui| {
                    (0..30).for_each(|i| {
                        if ui.button(format!("Sub {i}")).clicked() {
                            pressed = i.to_string();
                        }
                    })
                });
                (3..30).for_each(|i| _ = ui.button(format!("Row {i}")));
            });
        });
        rig.get_by_label("Picture").click_secondary();
        rig.run_steps(5);
        let menu = menu_rect(&rig, "Row 1");
        assert!(menu.top() >= 0.0 && menu.bottom() <= HEIGHT, "{menu:?}");
        click(&mut rig, "Sub");
        let sub = menu_rect(&rig, "Sub 1");
        assert!(sub.left() >= menu.right() - 1.0 && sub.top() >= 0.0 && sub.bottom() <= HEIGHT, "{sub:?} {menu:?}");
        wheel(&mut rig, sub.center(), -100.0);
        assert!(sub.contains_rect(rig.get_by_label("Sub 29").rect()));
        click(&mut rig, "Sub 29");
        drop(rig);
        assert_eq!(pressed, "29");
    }

    #[test]
    fn a_submenu_scrolled_out_of_sight_stays_closed() {
        let mut rig = rig(Density::Normal, |ui| {
            menu_bar(ui, |ui| {
                menu_button(ui, "File", |ui| {
                    menu_button(ui, "Sub", |ui| ui.button("Inside"));
                    rows(ui, 30, &mut String::new());
                })
            });
        });
        click(&mut rig, "File");
        let menu = menu_rect(&rig, "Row 1");
        // the button of the submenu is then behind the menu bar
        wheel(&mut rig, menu.center(), -1.2);
        let hidden = rig.get_by_label_contains("Sub").rect();
        assert!(hidden.bottom() < menu.top(), "{hidden:?} {menu:?}");
        rig.hover_at(hidden.center());
        rig.run_steps(5);
        assert!(rig.query_by_label("Inside").is_none());
    }
}
