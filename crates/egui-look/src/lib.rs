//! The look all programs of DcBexter share: colours, fonts, spacing and building blocks. `DESIGN.md` says what is
//! meant for what.
//!
//! ```no_run
//! # let ctx = egui::Context::default();
//! egui_look::set_up(&ctx, egui_look::Density::Normal); // once at the start
//! ctx.set_theme(egui::ThemePreference::System); // or what the settings say
//! ```
mod band;
mod blocks;
pub mod check;
mod keyboard;
mod menu;

pub use band::*;
pub use blocks::*;
pub use egui_phosphor::regular as icon;
pub use keyboard::modal_keyboard;
pub use menu::*;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Theme, vec2};
use std::sync::Arc;

/// The only distances there are.
pub mod step {
    /// Things that belong together: a sign and its text, buttons of a toolbar.
    pub const XS: f32 = 4.0;
    /// Between fields and buttons.
    pub const S: f32 = 8.0;
    /// Inside a button, left and right.
    pub const M: f32 = 12.0;
    /// Inside a card, between groups.
    pub const L: f32 = 16.0;
    /// Inside a dialog, between sections.
    pub const XL: f32 = 24.0;
}

/// How much room a program takes for its text and between its parts.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Density {
    Compact,
    #[default]
    Normal,
    Large,
}

/// What a density means. The distances are all from [`step`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sizes {
    pub text: f32,
    pub small: f32,
    pub title: f32,
    /// Buttons and fields, so that they line up next to each other.
    pub height: f32,
    /// Inside a button or a field, left and right.
    pub inside: f32,
    /// Between two things, across and down.
    pub between: egui::Vec2,
    pub card: f32,
    pub dialog: f32,
    /// Buttons are at least this wide.
    pub button: f32,
    /// The column of the labels in front of fields.
    pub label: f32,
    /// Lines of text below the sign of a [`BandButton`].
    pub band_lines: usize,
}

impl Density {
    pub const fn sizes(self) -> Sizes {
        use step::{L, M, S, XL, XS};
        match self {
            Density::Compact => Sizes {
                text: 13.0,
                small: 11.0,
                title: 17.0,
                height: 26.0,
                inside: S,
                between: vec2(S, XS),
                card: M,
                dialog: L,
                button: 72.0,
                label: 120.0,
                band_lines: 1,
            },
            Density::Normal => Sizes {
                text: 14.0,
                small: 12.0,
                title: 20.0,
                height: 28.0,
                inside: M,
                between: vec2(S, S),
                card: L,
                dialog: XL,
                button: 88.0,
                label: 140.0,
                band_lines: 1,
            },
            Density::Large => Sizes {
                text: 17.0,
                small: 14.0,
                title: 21.0,
                height: 38.0,
                inside: L,
                between: vec2(S, S),
                card: L,
                dialog: XL,
                button: 128.0,
                label: 180.0,
                band_lines: 2,
            },
        }
    }
}

/// The sizes of the density the program has chosen in [`set_up`].
pub fn sizes(ctx: &egui::Context) -> Sizes {
    ctx.data(|data| data.get_temp::<Density>(density_id())).unwrap_or_default().sizes()
}

fn density_id() -> egui::Id {
    egui::Id::unique("egui-look density")
}

/// The colours. Most are in the style of egui as well; the rest has no place there.
#[derive(Debug)]
pub struct Pal {
    pub accent: Color32,
    pub on_accent: Color32,
    pub text: Color32,
    pub weak: Color32,
    /// Behind everything.
    pub back: Color32,
    /// Cards, dialogs, buttons.
    pub card: Color32,
    /// Where one types.
    pub field: Color32,
    pub line: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub danger: Color32,
    pub warn: Color32,
    pub good: Color32,
}

pub const DARK: Pal = Pal {
    accent: Color32::from_rgb(76, 160, 255),
    on_accent: Color32::from_rgb(6, 20, 38),
    text: Color32::from_gray(232),
    weak: Color32::from_rgb(160, 164, 172),
    back: Color32::from_rgb(30, 31, 35),
    card: Color32::from_rgb(41, 43, 48),
    field: Color32::from_rgb(24, 25, 28),
    line: Color32::from_rgb(54, 56, 62),
    hover: Color32::from_rgb(48, 51, 57),
    selected: Color32::from_rgb(34, 68, 110),
    danger: Color32::from_rgb(255, 110, 104),
    warn: Color32::from_rgb(250, 190, 80),
    good: Color32::from_rgb(115, 210, 140),
};

pub const LIGHT: Pal = Pal {
    accent: Color32::from_rgb(0, 95, 184),
    on_accent: Color32::WHITE,
    text: Color32::from_gray(26),
    weak: Color32::from_rgb(92, 96, 104),
    back: Color32::from_rgb(245, 246, 248),
    card: Color32::WHITE,
    field: Color32::WHITE,
    line: Color32::from_rgb(222, 224, 228),
    hover: Color32::from_rgb(234, 238, 243),
    selected: Color32::from_rgb(204, 226, 248),
    danger: Color32::from_rgb(190, 30, 30),
    warn: Color32::from_rgb(150, 90, 0),
    good: Color32::from_rgb(15, 105, 45),
};

pub const fn pal_of(theme: Theme) -> &'static Pal {
    match theme {
        Theme::Dark => &DARK,
        Theme::Light => &LIGHT,
    }
}

pub fn pal(ui: &egui::Ui) -> &'static Pal {
    pal_of(theme(ui))
}

fn theme(ui: &egui::Ui) -> Theme {
    Theme::from_dark_mode(ui.visuals().dark_mode)
}

/// Segoe UI Semibold, for titles.
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Sets fonts, colours and distances. Call it once at the start, before the first picture is drawn: the fonts count
/// from the next one on, and `bold` needs them.
pub fn set_up(ctx: &egui::Context, density: Density) {
    ctx.data_mut(|data| data.insert_temp(density_id(), density));
    ctx.set_fonts(fonts());
    for theme in [Theme::Dark, Theme::Light] {
        ctx.style_mut_of(theme, |style| set_style(style, pal_of(theme), &density.sizes()));
    }
    // what counts when the system does not say; on Linux the window library never knows
    ctx.options_mut(|options| options.fallback_theme = Theme::Light);
    #[cfg(target_os = "linux")]
    {
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if dark_desktop() {
                ctx.options_mut(|options| options.fallback_theme = Theme::Dark);
                ctx.request_repaint();
            }
        });
    }
}

/// The fonts [`set_up`] uses, for programs that add some of their own: extend these and call `ctx.set_fonts` after it.
pub fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, data: FontData, families: &[FontFamily], first: bool| {
        fonts.font_data.insert(name.into(), Arc::new(data));
        for family in families {
            let list = fonts.families.entry(family.clone()).or_default();
            list.insert(if first { 0 } else { list.len() }, name.into());
        }
    };
    let bold = FontFamily::Name("bold".into());
    if let Some(data) = own_font(false) {
        add("text", data, &[FontFamily::Proportional], true);
    }
    // for file names in letters the fonts above do not have
    #[cfg(target_os = "linux")]
    for (name, places) in MORE_LETTERS {
        if let Some(bytes) = places.iter().find_map(|path| std::fs::read(format!("/usr/share/fonts/{path}")).ok()) {
            add(name, FontData::from_owned(bytes), &[FontFamily::Proportional], false);
        }
    }
    let semibold = own_font(true);
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    let mut list = fonts.families[&FontFamily::Proportional].clone();
    if let Some(data) = semibold {
        fonts.font_data.insert("bold".into(), Arc::new(data));
        list.insert(0, "bold".into());
    }
    fonts.families.insert(bold, list);
    fonts
}

/// Where Debian, openSUSE, Fedora and Arch have them.
#[cfg(target_os = "linux")]
const MORE_LETTERS: [(&str, &[&str]); 2] = [
    (
        "DejaVu Sans",
        &[
            "truetype/dejavu/DejaVuSans.ttf",
            "truetype/DejaVuSans.ttf",
            "dejavu-sans-fonts/DejaVuSans.ttf",
            "TTF/DejaVuSans.ttf",
        ],
    ),
    (
        "Noto Sans",
        &[
            "truetype/noto/NotoSans-Regular.ttf",
            "truetype/NotoSans-Regular.ttf",
            "google-noto/NotoSans-Regular.ttf",
            "google-noto-vf/NotoSans[wght].ttf",
            "noto/NotoSans-Regular.ttf",
        ],
    ),
];

/// The font of Windows itself; it has the letters of all languages the programs speak.
#[cfg(windows)]
fn own_font(bold: bool) -> Option<FontData> {
    let folder = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
    let names: &[&str] = if bold { &["seguisb.ttf", "segoeuib.ttf"] } else { &["segoeui.ttf"] };
    names.iter().find_map(|name| std::fs::read(folder.join(name)).ok()).map(FontData::from_owned)
}

#[cfg(not(windows))]
fn own_font(bold: bool) -> Option<FontData> {
    Some(FontData::from_static(if bold {
        include_bytes!("../assets/LiberationSans-Bold.ttf")
    } else {
        include_bytes!("../assets/LiberationSans-Regular.ttf")
    }))
}

fn set_style(style: &mut egui::Style, pal: &Pal, sizes: &Sizes) {
    use egui::TextStyle::{Body, Button, Heading, Monospace, Small};
    for (text_style, size) in [(Body, sizes.text), (Button, sizes.text), (Small, sizes.small), (Heading, sizes.title)] {
        style.text_styles.insert(text_style, FontId::proportional(size));
    }
    style.text_styles.insert(Heading, bold(sizes.title));
    style.text_styles.insert(Monospace, FontId::monospace(sizes.text - 1.0));
    let spacing = &mut style.spacing;
    // up and down the height decides
    spacing.button_padding = vec2(sizes.inside, step::XS);
    spacing.item_spacing = sizes.between;
    spacing.interact_size.y = sizes.height;
    spacing.icon_spacing = step::S;
    // checkboxes grow with the text
    spacing.icon_width = (sizes.height * 0.58).round();
    spacing.icon_width_inner = (sizes.height * 0.34).round();
    spacing.menu_margin = egui::Margin::same(step::XS as i8);
    style.interaction.selectable_labels = false;
    style.interaction.tooltip_delay = 0.35;

    let visuals = &mut style.visuals;
    visuals.panel_fill = pal.back;
    visuals.window_fill = pal.card;
    visuals.extreme_bg_color = pal.field;
    visuals.faint_bg_color = pal.hover;
    visuals.window_stroke = Stroke::new(1.0, pal.line);
    visuals.hyperlink_color = pal.accent;
    visuals.weak_text_color = Some(pal.weak);
    visuals.error_fg_color = pal.danger;
    visuals.warn_fg_color = pal.warn;
    visuals.selection.bg_fill = pal.selected;
    visuals.selection.stroke = Stroke::new(1.0, pal.text);
    visuals.window_corner_radius = CornerRadius::same(DIALOG_CORNER);
    visuals.menu_corner_radius = CornerRadius::same(CARD_CORNER);
    let widgets = &mut visuals.widgets;
    for (widget, fill, line) in [
        (&mut widgets.noninteractive, pal.back, pal.line),
        (&mut widgets.inactive, pal.card, blocks::border(pal)),
        (&mut widgets.hovered, pal.hover, pal.accent),
        (&mut widgets.active, pal.selected, pal.text),
        (&mut widgets.open, pal.hover, blocks::border(pal)),
    ] {
        (widget.bg_fill, widget.weak_bg_fill, widget.expansion) = (fill, fill, 0.0);
        widget.bg_stroke = Stroke::new(1.0, line);
        widget.fg_stroke = Stroke::new(1.0, pal.text);
        widget.corner_radius = CornerRadius::same(5);
    }
    // an empty checkbox must be seen on a card as well
    widgets.inactive.bg_fill = pal.field;
}

pub(crate) const CARD_CORNER: u8 = 8;
pub(crate) const DIALOG_CORNER: u8 = 10;

/// Whether the desktop wants dark windows. GNOME, KDE and others answer through the portal.
// ponytail: asked once at start, `gdbus monitor` if a change should show while running
#[cfg(target_os = "linux")]
fn dark_desktop() -> bool {
    let question = "call --session --timeout 3 --dest org.freedesktop.portal.Desktop \
        --object-path /org/freedesktop/portal/desktop \
        --method org.freedesktop.portal.Settings.Read org.freedesktop.appearance color-scheme";
    let answer = std::process::Command::new("gdbus").args(question.split_whitespace()).output();
    // 0: no wish, 1: dark, 2: light
    answer.is_ok_and(|answer| String::from_utf8_lossy(&answer.stdout).contains("uint32 1"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_are_steps() {
        for density in [Density::Compact, Density::Normal, Density::Large] {
            let sizes = density.sizes();
            for distance in [sizes.inside, sizes.between.x, sizes.between.y, sizes.card, sizes.dialog] {
                assert!([step::XS, step::S, step::M, step::L, step::XL].contains(&distance), "{density:?}: {distance}");
            }
        }
        // JustizBeleg needs these
        assert_eq!((Density::Large.sizes().text, Density::Large.sizes().height), (17.0, 38.0));
    }

    /// Of WCAG: 1 for the same colour, 21 for black on white.
    pub(crate) fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |color: Color32| {
            let [r, g, b, _] = egui::Rgba::from(color).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    /// WCAG 2.2: 4.5 for text.
    #[test]
    fn text_can_be_read() {
        for (name, pal) in [("dark", &DARK), ("light", &LIGHT)] {
            for (what, front, back) in [
                ("text", pal.text, pal.back),
                ("text on a hovered button", pal.text, pal.hover),
                ("text on something selected", pal.text, pal.selected),
                ("weak", pal.weak, pal.back),
                ("weak on a card", pal.weak, pal.card),
                ("link", pal.accent, pal.back),
                ("main button", pal.on_accent, pal.accent),
                ("main button, hovered", pal.on_accent, blocks::hovered(pal.accent, pal)),
                ("danger button", pal.on_accent, pal.danger),
                ("danger button, hovered", pal.on_accent, blocks::hovered(pal.danger, pal)),
                ("danger", pal.danger, pal.card),
                ("warn", pal.warn, pal.card),
                ("good", pal.good, pal.card),
            ] {
                let contrast = contrast(front, back);
                assert!(contrast >= 4.5, "{name}, {what}: {contrast:.2}");
            }
            for back in [pal.back, pal.card] {
                assert!(contrast(blocks::rail(pal), back) >= 3.0, "{name}, slider");
            }
            for beside in [pal.card, pal.text] {
                assert!(contrast(blocks::menu_box(pal), beside) >= 3.0, "{name}, checkbox in a menu");
            }
            assert!(contrast(pal.on_accent, pal.accent) >= 4.5, "{name}, check mark");
            // of a mark in a menu and of a band, also below the pointer and where the arrow keys are
            for back in [pal.card, pal.hover, pal.selected] {
                assert!(contrast(pal.accent, back) >= 3.0, "{name}, mark that is on");
                assert!(contrast(pal.weak, back) >= 3.0, "{name}, mark that is off");
            }
        }
    }

    /// WCAG 1.4.11: 3 for the border around fields, checkboxes and choices, in every state. Without it nobody would see
    /// where they are; cards and windows can do without theirs.
    #[test]
    fn borders_of_controls_can_be_seen() {
        let ctx = egui::Context::default();
        set_up(&ctx, Density::Normal);
        for theme in [Theme::Dark, Theme::Light] {
            let (pal, visuals) = (pal_of(theme), &ctx.style_of(theme).visuals);
            let widgets = &visuals.widgets;
            for (state, border) in [
                ("inactive", widgets.inactive.bg_stroke),
                ("hovered", widgets.hovered.bg_stroke),
                ("active", widgets.active.bg_stroke),
                ("open", widgets.open.bg_stroke),
                ("typing", visuals.selection.stroke),
            ] {
                for back in [pal.back, pal.card, pal.field] {
                    let contrast = contrast(back.blend(border.color), back);
                    assert!(contrast >= 3.0, "{theme:?}, {state}: {contrast:.2}");
                }
            }
            // in the list of a choice only the border tells what the arrow keys have reached from what is selected
            let [reached, selected] =
                [&widgets.active, &widgets.inactive].map(|widget| pal.selected.blend(widget.bg_stroke.color));
            assert!(contrast(reached, selected) >= 2.5, "{theme:?}: {:.2}", contrast(reached, selected));
        }
    }
}
