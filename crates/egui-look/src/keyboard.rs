//! What the keyboard does in a [`dialog`](crate::dialog), and where it goes after dialogs and menus.
use egui::{Context, Event, Id, InputState, Key, Memory, Popup, Response, Ui, ViewportId, text_edit::TextEditState};

/// What a block of a dialog is for.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Field,
    Main,
    Danger,
    Other,
}

#[derive(Clone, Copy)]
struct Dialog {
    viewport: ViewportId,
    /// Its layer, where its blocks find it.
    layer: Id,
    /// Its blocks follow the rules for Enter.
    rules: bool,
    first_pass: u64,
    last_pass: u64,
    /// What gets the keyboard when it is closed.
    opener: Option<Id>,
    /// What in it had the keyboard last. While that is there, the dialog leaves the keyboard to the person.
    held: Option<Id>,
    /// A danger button comes before the block that is drawn now.
    after_danger: bool,
    /// Enter is still held down from something it has done already.
    enter_is_used: bool,
    clicked: bool,
}

struct GiveBack {
    viewport: ViewportId,
    to: Id,
    since: u64,
}

/// A plugin of egui, because a dialog that is closed is not drawn any more and cannot give the keyboard back itself.
#[derive(Default)]
struct Keyboard {
    dialogs: Vec<Dialog>,
    give_back: Option<GiveBack>,
}

/// Never while a widget is drawn: egui locks its plugins for that.
fn keyboard<R>(ctx: &Context, work: impl FnOnce(&mut Keyboard) -> R) -> R {
    work(&mut ctx.plugin_or_default::<Keyboard>().lock())
}

/// Gives `to` the focus after what has closed is gone and Enter is up again, which would press it otherwise. Whatever
/// gets the focus until then keeps it.
pub(crate) fn give_back(ctx: &Context, to: Id) {
    let (viewport, since) = (ctx.viewport_id(), ctx.cumulative_pass_nr());
    keyboard(ctx, |keyboard| keyboard.give_back = Some(GiveBack { viewport, to, since }));
    ctx.request_repaint();
}

/// For an [`egui::Modal`] of the program's own, in every pass and before its content: what is behind it no longer hears
/// the keys, open menus close, and Enter held down counts once. After it is closed with the keyboard, the focus goes
/// back to where it was. Unlike in [`dialog`](crate::dialog) nothing has the focus at first, and Enter presses nothing.
///
/// Draw each row of a list whose buttons open it in [`Ui::push_id`]. egui counts the buttons otherwise, and when the row
/// is deleted, the focus goes to the button that has taken its number.
pub fn modal_keyboard(ui: &Ui) {
    begin(ui, false);
}

/// For each pass of a dialog, before its content.
pub(crate) fn begin(ui: &Ui, rules: bool) {
    let ctx = ui.ctx();
    let (viewport, layer, pass) = (ctx.viewport_id(), ui.layer_id().id, ctx.cumulative_pass_nr());
    let focused = ctx.memory(|memory| memory.focused());
    let there = |id: &Id| ctx.read_response(*id);
    let clicked = ctx.input(|input| input.pointer.any_click());
    let enter_is_down = ctx.input(|input| input.key_down(Key::Enter));
    let known = keyboard(ctx, |keyboard| {
        keyboard.dialogs.iter().copied().find(|dialog| (dialog.viewport, dialog.layer) == (viewport, layer))
    });
    let mut dialog = known.filter(|dialog| dialog.last_pass + 1 == pass).unwrap_or_else(|| {
        // what is behind the dialog would go on hearing the keys; a widget still to come has been chosen by the program
        let behind = focused.filter(|id| there(id).is_some());
        if let Some(id) = behind {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }
        // the menu it comes from stays open after Enter, unless the program closes it
        Popup::close_all(ctx);
        Dialog {
            viewport,
            layer,
            rules,
            first_pass: pass,
            last_pass: pass,
            opener: behind,
            held: None,
            after_danger: false,
            enter_is_used: true,
            clicked,
        }
    });
    (dialog.last_pass, dialog.after_danger, dialog.clicked) = (pass, false, clicked);
    let opens = dialog.first_pass == pass;
    // from the menu that has just closed in favour of this dialog
    let in_front = opens || ctx.memory(|memory| memory.top_modal_layer()) == Some(ui.layer_id());
    let from_behind = |id: Id| there(&id).is_some_and(|widget| widget.layer_id.id != layer);
    let waiting = |back: &mut GiveBack| back.viewport == viewport && in_front && from_behind(back.to);
    if let Some(back) = keyboard(ctx, |keyboard| keyboard.give_back.take_if(waiting)) {
        dialog.opener = Some(back.to);
    }
    dialog.enter_is_used &= enter_is_down;
    dialog.held = focused
        .filter(|id| there(id).is_some_and(|widget| widget.layer_id.id == layer))
        .or(dialog.held.filter(|id| there(id).is_some()));
    // Pressed to open the dialog, or held down: that answers one question, not the next one as well. Only in a text it
    // may go on.
    if opens || dialog.enter_is_used || !focused.is_some_and(|id| is_text(ctx, id)) {
        let used = |event: &Event| matches!(event, Event::Key { key: Key::Enter | Key::Space, pressed: true, repeat, .. } if opens || *repeat);
        ctx.input_mut(|input| input.events.retain(|event| !used(event)));
    }
    store(ctx, dialog);
}

/// Draws a block. In a dialog the rules for Enter hold: the dialog opens on the first field or main button, or on the
/// button after a danger button, and later Enter presses the main button if nothing else has the keyboard.
pub(crate) fn block(ui: &mut Ui, kind: Kind, draw: impl FnOnce(&mut Ui) -> Response) -> Response {
    let ctx = ui.ctx().clone();
    let (place, pass) = ((ctx.viewport_id(), ui.layer_id().id), ctx.cumulative_pass_nr());
    let find = |dialog: &Dialog| dialog.rules && (dialog.viewport, dialog.layer) == place && dialog.last_pass == pass;
    let known = ctx.plugin_opt::<Keyboard>().and_then(|state| state.lock().dialogs.iter().copied().find(find));
    let Some(mut dialog) = known else { return draw(ui) };
    let free = || ctx.memory(|memory| memory.focused().is_none()) && !Popup::is_any_open(&ctx);

    let by_enter = kind == Kind::Main && ctx.input(enter) && !dialog.enter_is_used && free();
    // egui lets Enter press what has the focus, unless it is locked or behind another dialog
    let button = ui.next_auto_id();
    if by_enter {
        ctx.memory_mut(|memory| memory.request_focus(button));
    }
    let response = draw(ui);
    if by_enter {
        ctx.memory_mut(|memory| memory.surrender_focus(button));
        dialog.enter_is_used = response.clicked();
    }

    if kind == Kind::Danger {
        dialog.after_danger = true;
        if response.clicked() {
            // the next question may look the same and has to be answered anew
            response.surrender_focus();
            dialog.held = None;
        }
    } else if (kind != Kind::Other || dialog.after_danger) && dialog.held.is_none() && response.enabled() && free() {
        response.request_focus();
        dialog.held = Some(response.id);
    }
    store(&ctx, dialog);
    response
}

/// For each pass of a dialog, after its content: whoever types goes on in the same place after Enter, for example when
/// the main button is still locked.
pub(crate) fn end(ui: &Ui) {
    let (ctx, layer) = (ui.ctx(), ui.layer_id().id);
    let place = (ctx.viewport_id(), layer);
    keyboard(ctx, |keyboard| {
        let Some(dialog) = keyboard.dialogs.iter_mut().find(|dialog| (dialog.viewport, dialog.layer) == place) else {
            return;
        };
        let typing = dialog.held.filter(|id| is_text(ctx, *id));
        let in_front = |memory: &Memory| memory.top_modal_layer() == Some(ui.layer_id());
        if let Some(id) = typing
            && ctx.input(enter)
            && ctx.memory(|memory| memory.focused().is_none() && in_front(memory))
        {
            ctx.memory_mut(|memory| memory.request_focus(id));
            dialog.enter_is_used = true;
        }
    });
}

fn enter(input: &InputState) -> bool {
    input.key_pressed(Key::Enter)
}

fn is_text(ctx: &Context, id: Id) -> bool {
    TextEditState::load(ctx, id).is_some()
}

fn store(ctx: &Context, dialog: Dialog) {
    keyboard(ctx, |keyboard| {
        keyboard.dialogs.retain(|other| (other.viewport, other.layer) != (dialog.viewport, dialog.layer));
        keyboard.dialogs.push(dialog);
    });
}

impl egui::Plugin for Keyboard {
    fn debug_name(&self) -> &'static str {
        "egui-look keyboard"
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx();
        let (viewport, pass) = (ctx.viewport_id(), ctx.cumulative_pass_nr());
        let closed = |dialog: &mut Dialog| dialog.viewport == viewport && dialog.last_pass != pass;
        // of several at once the first one: what has opened the others is gone with it
        let first = self.dialogs.extract_if(.., closed).min_by_key(|dialog| dialog.first_pass);
        if let Some(dialog) = first.filter(|dialog| dialog.opener.is_some()) {
            let next = |next: &&mut Dialog| next.viewport == viewport && next.first_pass == pass;
            if let Some(next) = self.dialogs.iter_mut().find(next) {
                next.opener = dialog.opener;
            } else if !dialog.clicked {
                self.give_back = dialog.opener.map(|to| GiveBack { viewport, to, since: dialog.last_pass });
            }
        }
        // egui forgets the focus of what is gone two passes later
        let Some(back) = self.give_back.as_ref().filter(|back| back.viewport == viewport) else { return };
        let held = ctx.input(|input| input.key_down(Key::Enter) || input.key_down(Key::Space));
        if held && !ctx.input(|input| input.pointer.any_click()) {
            return;
        }
        if pass < back.since + 2 {
            return ctx.request_repaint();
        }
        if ctx.memory(|memory| memory.focused().is_none()) && ctx.read_response(back.to).is_some() {
            ctx.memory_mut(|memory| memory.request_focus(back.to));
            ctx.request_repaint();
        }
        self.give_back = None;
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    use egui::{Event, Id, Key, Modifiers, Ui};
    use egui_kittest::{Harness, kittest::Queryable};

    #[derive(Default)]
    struct State {
        open: bool,
        step: usize,
        text: String,
        pressed: Vec<&'static str>,
    }

    type Rig<'a> = Harness<'a, State>;

    fn rig<'a>(draw: impl FnMut(&mut Ui, &mut State) + 'a) -> Rig<'a> {
        let mut rig = Harness::builder()
            .with_size([700.0, 400.0])
            .with_context_setup(|ctx| set_up(ctx, Density::Normal))
            .build_ui_state(draw, State::default());
        rig.run_steps(2);
        rig
    }

    fn press(rig: &mut Rig, key: Key) {
        rig.key_press(key);
        rig.run_steps(5);
    }

    /// The key goes down and stays there: first the press, then what the system repeats.
    fn hold(rig: &mut Rig, key: Key) {
        let event = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        for _ in 0..12 {
            rig.event(event.clone());
            rig.run_steps(1);
        }
    }

    fn let_go(rig: &mut Rig, key: Key) {
        let event = Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE };
        rig.event(event);
        rig.run_steps(5);
    }

    fn focus(rig: &Rig) -> Option<Id> {
        rig.ctx.memory(|memory| memory.focused())
    }

    /// One block for each letter: main button, locked main button, danger button, another button, field.
    fn blocks(ui: &mut Ui, state: &mut State, letters: &str) {
        for (index, letter) in letters.chars().enumerate() {
            let (name, response) = match letter {
                'm' => ("Go on", main_button(ui, "Go on")),
                'l' => ("Locked", ui.add_enabled_ui(!state.text.is_empty(), |ui| main_button(ui, "Locked")).inner),
                'd' => ("Delete", danger_button(ui, "Delete")),
                'o' => ("Other", ui.push_id(index, |ui| button(ui, "Other")).inner),
                _ => ("", field(ui, "Name", &mut state.text)),
            };
            if response.clicked() && !name.is_empty() {
                state.pressed.push(name);
            }
        }
    }

    /// The same title for both questions, so that egui takes them for one window.
    fn questions<'a>(first: &'a str, second: &'a str) -> Rig<'a> {
        rig(move |ui, state| {
            if state.step < 2 {
                let before = state.pressed.len();
                dialog(ui.ctx(), "Sure?", 400.0, |ui| blocks(ui, state, [first, second][state.step]));
                if state.pressed.len() > before {
                    state.step += 1;
                }
            }
        })
    }

    #[test]
    fn a_danger_button_never_inherits_the_focus() {
        for first in ["mo", "om", "omo", "do", "fmo"] {
            for second in ["do", "od", "odo", "fdo", "ldo"] {
                for tabs in 0..3 {
                    let mut rig = questions(first, second);
                    (0..tabs).for_each(|_| press(&mut rig, Key::Tab));
                    press(&mut rig, Key::Enter);
                    if rig.state().step == 0 {
                        continue;
                    }
                    rig.state_mut().pressed.clear();
                    press(&mut rig, Key::Enter);
                    press(&mut rig, Key::Space);
                    let pressed = &rig.state().pressed;
                    assert!(!pressed.contains(&"Delete"), "{first} -> {second}, {tabs} times Tab: {pressed:?}");
                }
            }
        }
    }

    #[test]
    fn a_question_in_the_place_of_another_starts_anew() {
        for (first, second, answer) in [("mo", "do", "Other"), ("mo", "fmo", "Go on"), ("do", "do", "Other")] {
            let mut rig = questions(first, second);
            press(&mut rig, Key::Enter);
            assert!(focus(&rig).is_some(), "{first} -> {second}");
            press(&mut rig, Key::Enter);
            assert_eq!((rig.state().step, *rig.state().pressed.last().unwrap()), (2, answer), "{first} -> {second}");
        }
    }

    #[test]
    fn a_key_held_down_answers_one_question() {
        for key in [Key::Enter, Key::Space] {
            for (first, second) in [("mo", "do"), ("mo", "mo"), ("do", "mo")] {
                let mut rig = questions(first, second);
                hold(&mut rig, key);
                assert_eq!(rig.state().step, 1, "{key:?}: {first} -> {second}");
                let_go(&mut rig, key);
                press(&mut rig, key);
                assert_eq!(rig.state().step, 2, "{key:?}: {first} -> {second}");
            }
        }
        // the Enter that opens it answers nothing, also from a field
        for letters in ["mo", "fmo", "do"] {
            let mut rig = rig(|ui, state| {
                state.open |= ui.button("Open").clicked();
                if state.open {
                    dialog(ui.ctx(), "Sure?", 400.0, |ui| blocks(ui, state, letters));
                }
            });
            press(&mut rig, Key::Tab);
            hold(&mut rig, Key::Enter);
            assert!(rig.state().open && rig.state().pressed.is_empty(), "{letters}");
        }
    }

    #[test]
    fn enter_leaves_the_focus_in_the_text() {
        let type_in = |rig: &mut Rig, text: &str| {
            rig.event(Event::Text(text.into()));
            rig.run_steps(3);
        };
        for letters in ["fl", "fdo", "f"] {
            let mut rig = questions(letters, "");
            press(&mut rig, Key::Enter);
            hold(&mut rig, Key::Enter);
            let_go(&mut rig, Key::Enter);
            type_in(&mut rig, "ab");
            type_in(&mut rig, "c");
            assert_eq!((rig.state().text.as_str(), rig.state().step), ("abc", 0), "{letters}");
        }
        let mut rig = questions("fl", "");
        type_in(&mut rig, "a");
        press(&mut rig, Key::Enter);
        assert_eq!(rig.state().pressed, ["Locked"]);
        // several lines take every Enter
        let mut rig = self::rig(|ui, state| {
            dialog(ui.ctx(), "Text", 400.0, |ui| {
                let label = ui.label("Text").id;
                ui.text_edit_multiline(&mut state.text).labelled_by(label);
                blocks(ui, state, "mo");
            });
        });
        rig.get_by_role(egui::accesskit::Role::MultilineTextInput).click();
        rig.run_steps(2);
        hold(&mut rig, Key::Enter);
        assert_eq!((rig.state().text.as_str(), rig.state().pressed.len()), ("\n".repeat(12).as_str(), 0));
    }

    /// A button and a menu that open two questions one after the other, each with a title of its own.
    fn program(ui: &mut Ui, state: &mut State) {
        menu_bar(ui, |ui| {
            menu_button(ui, "File", |ui| {
                if ui.button("Delete …").clicked() {
                    state.open = true;
                    ui.close();
                }
                // this one leaves that to the dialog
                state.open |= ui.button("Stays").clicked();
            })
        });
        state.open |= ui.button("Open").clicked();
        if state.open {
            let title = ["First", "Second"][state.step];
            let answer = dialog(ui.ctx(), title, 400.0, |ui| main_button(ui, "OK").clicked());
            if answer.inner {
                (state.step, state.open) = ((state.step + 1) % 2, state.step == 0);
            } else if answer.should_close() {
                (state.step, state.open) = (0, false);
            }
        }
    }

    #[test]
    fn the_focus_goes_back_to_what_has_opened_the_dialog() {
        for menu in [false, true] {
            let name = if menu { "File" } else { "Open" };
            let mut rig = rig(program);
            (0..2 - menu as usize).for_each(|_| press(&mut rig, Key::Tab));
            let opener = focus(&rig);
            assert!(rig.get_by_label(name).is_focused());
            for (entry, close) in [(Key::ArrowDown, &[Key::Escape][..]), (Key::ArrowUp, &[Key::Enter, Key::Enter])] {
                press(&mut rig, Key::Enter);
                if menu {
                    press(&mut rig, entry);
                    press(&mut rig, Key::Enter);
                }
                assert!(rig.state().open && rig.get_by_label("OK").is_focused(), "{name}");
                close.iter().for_each(|key| press(&mut rig, *key));
                assert_eq!((rig.state().open, focus(&rig)), (false, opener), "{name}");
            }
            // held down it does not open the next dialog or menu
            press(&mut rig, Key::Enter);
            if menu {
                press(&mut rig, Key::Escape);
            } else {
                press(&mut rig, Key::Enter);
                hold(&mut rig, Key::Enter);
                assert_eq!((rig.state().open, focus(&rig)), (false, None));
                let_go(&mut rig, Key::Enter);
            }
            assert_eq!((rig.state().open, focus(&rig)), (false, opener), "{name}");
        }
    }

    #[test]
    fn a_dialog_over_another_gives_the_focus_back_to_it() {
        let mut rig = rig(|ui, state| {
            state.open |= ui.button("Open").clicked();
            if state.open {
                let first = dialog(ui.ctx(), "First", 400.0, |ui| {
                    field(ui, "Name", &mut state.text);
                    main_button(ui, "Save");
                    if button(ui, "Remove").clicked() {
                        state.step = 1;
                    }
                });
                if state.step == 1 {
                    let second = dialog(ui.ctx(), "Second", 400.0, |ui| blocks(ui, state, "do"));
                    state.step = !second.should_close() as usize;
                }
                state.open = !first.should_close();
            }
        });
        [Key::Tab, Key::Enter].iter().for_each(|key| press(&mut rig, *key));
        // twice, as it has the same title each time
        for tabs in [2, 0] {
            (0..tabs).for_each(|_| press(&mut rig, Key::Tab));
            assert!(rig.get_by_label("Remove").is_focused());
            press(&mut rig, Key::Enter);
            assert!(rig.get_by_label("Other").is_focused());
            // on the danger button without pressing it
            rig.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
            rig.run_steps(5);
            assert!(rig.get_by_label("Delete").is_focused());
            press(&mut rig, Key::Escape);
            assert_eq!((rig.state().open, rig.state().step), (true, 0));
        }
        assert!(rig.state().pressed.is_empty() && rig.get_by_label("Remove").is_focused());
        press(&mut rig, Key::Escape);
        assert!(!rig.state().open && rig.get_by_label("Open").is_focused());
    }

    #[test]
    fn two_dialogs_closed_at_once_give_the_focus_back_to_the_program() {
        let mut rig = rig(|ui, state| {
            state.open |= ui.button("Open").clicked();
            if state.open {
                dialog(ui.ctx(), "Name", 400.0, |ui| state.step += button(ui, "Cancel").clicked() as usize);
            }
            if state.step == 1 && dialog(ui.ctx(), "Discard?", 400.0, |ui| main_button(ui, "Yes").clicked()).inner {
                (state.open, state.step) = (false, 0);
            }
        });
        [Key::Tab, Key::Enter, Key::Tab, Key::Enter].iter().for_each(|key| press(&mut rig, *key));
        assert!(rig.get_by_label("Yes").is_focused());
        press(&mut rig, Key::Enter);
        assert!(!rig.state().open && rig.get_by_label("Open").is_focused());
    }

    /// Such as a window of the program that opens by itself.
    #[test]
    fn enter_is_for_the_window_in_front() {
        let mut rig = rig(|ui, state| {
            dialog(ui.ctx(), "Behind", 400.0, |ui| blocks(ui, state, "fm"));
            if state.open {
                egui::Modal::new(Id::unique("in front")).show(ui.ctx(), |ui| {
                    modal_keyboard(ui);
                    let free = ui.memory(|memory| memory.focused().is_none());
                    state.open = !(free && ui.input(|input| input.key_pressed(Key::Enter)));
                });
            }
        });
        let field = focus(&rig);
        rig.state_mut().open = true;
        rig.run_steps(5);
        assert_eq!(focus(&rig), None);
        press(&mut rig, Key::Enter);
        assert!(!rig.state().open && rig.state().pressed.is_empty());
        assert_eq!((focus(&rig), field.is_some()), (field, true));
    }

    #[test]
    fn enter_presses_one_button() {
        let mut rig = questions("fmm", "");
        press(&mut rig, Key::Enter);
        assert_eq!(rig.state().pressed, ["Go on"]);
    }

    /// While something has the focus, the keys of a program without modifiers do nothing.
    #[test]
    fn after_the_mouse_nothing_has_the_focus() {
        let mut rig = rig(program);
        for (open, close) in [("Open", true), ("Open", false), ("File", false)] {
            rig.get_by_label(open).click();
            rig.run_steps(5);
            if open == "File" {
                rig.get_by_label("Delete …").click();
                rig.run_steps(5);
            }
            assert!(rig.state().open);
            if close {
                for _ in 0..2 {
                    rig.get_by_label("OK").click();
                    rig.run_steps(5);
                }
            } else {
                press(&mut rig, Key::Escape);
            }
            assert_eq!((rig.state().open, focus(&rig)), (false, None), "{open}, {close}");
        }
        // opened with the keyboard, closed with the mouse; the menu does not stay in the way
        [Key::Tab, Key::Enter, Key::ArrowUp, Key::Enter, Key::Enter].iter().for_each(|key| press(&mut rig, *key));
        assert_eq!((rig.state().step, rig.query_by_label("Stays").is_some()), (1, false));
        rig.get_by_label("OK").click();
        rig.run_steps(5);
        assert_eq!((rig.state().open, focus(&rig)), (false, None));
    }
}
