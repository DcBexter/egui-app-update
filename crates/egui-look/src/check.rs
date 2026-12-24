//! For the tests of a program: finds distances and colours it sets by hand instead of taking them from here.
//!
//! ```no_run
//! #[test]
//! fn look() {
//!     egui_look::check::sources(concat!(env!("CARGO_MANIFEST_DIR"), "/src"));
//! }
//! ```
//!
//! What has to be different says why, in the same line or above the statement: `// look: colours of the picture itself`.
use std::path::Path;

const DISTANCES: &[&str] = &[
    "button_padding",
    "item_spacing",
    "interact_size",
    "menu_margin",
    "window_margin",
    "inner_margin(",
    "outer_margin(",
    "Margin::",
    "add_space(",
];

/// Fails with a list of all places in the `.rs` files of a folder. `tests.rs` and `mod tests` do not count.
#[track_caller]
pub fn sources(folder: impl AsRef<Path>) {
    let mut found = Vec::new();
    look_into(folder.as_ref(), &mut found);
    assert!(
        found.is_empty(),
        "{} distances or colours do not come from egui-look. Take a step or a building block, or say why not with \
         `// look: reason`:\n{}",
        found.len(),
        found.join("\n")
    );
}

fn look_into(folder: &Path, found: &mut Vec<String>) {
    let entries = std::fs::read_dir(folder).unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
    let mut paths: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            look_into(&path, found);
        } else if path.extension().is_some_and(|ending| ending == "rs") && !path.ends_with("tests.rs") {
            let text = std::fs::read_to_string(&path).unwrap();
            found.extend(places(&text).map(|(line, code)| format!("{}:{line}: {code}", path.display())));
        }
    }
}

// ponytail: line by line, a number in the line after the word is not seen; `syn` if that ever hides something
fn places(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut excused = false;
    let lines = text.lines().take_while(|line| !line.trim_start().starts_with("mod tests {"));
    lines.enumerate().filter_map(move |(index, line)| {
        let (code, comment) = line.split_once("//").unwrap_or((line, ""));
        let reason = comment.trim().strip_prefix("look:").is_some_and(|reason| !reason.trim().is_empty());
        let excuse = excused || reason;
        // from a line of its own it reaches to the end of the statement
        let over = code.trim_end().ends_with([';', '{', '}']);
        excused = if code.trim().is_empty() { excuse } else { excused && !over };
        (!excuse && by_hand(code)).then(|| (index + 1, line.trim()))
    })
}

fn by_hand(code: &str) -> bool {
    let after = |word: &str| code.split_once(word).map(|(_, rest)| rest);
    let own_color = |rest: &str| {
        let name: String = rest.chars().take_while(|sign| sign.is_alphanumeric() || *sign == '_').collect();
        let constant = name.starts_with(|sign: char| sign.is_ascii_uppercase());
        if constant {
            // white leaves a picture as it is
            !(name == "WHITE" && code.contains(".image(")) && !["TRANSPARENT", "PLACEHOLDER"].contains(&name.as_str())
        } else {
            name.starts_with("from_") && has_number(&rest[name.len()..], true)
        }
    };
    DISTANCES.iter().any(|word| after(word).is_some_and(|rest| has_number(rest, false)))
        || code.split("Color32::").skip(1).any(own_color)
}

/// Whether there is a number in it; `vec2` and `color[0]` are none. No distance at all is fine, so 0 only counts when
/// asked for.
fn has_number(code: &str, zero_too: bool) -> bool {
    let (first, others) = code.split_once('[').unwrap_or((code, ""));
    let without_index = others.split('[').map(|part| part.trim_start_matches(|sign: char| sign.is_ascii_digit()));
    let numbers = |part: &str| part_has_number(part, zero_too);
    numbers(first) || without_index.into_iter().any(numbers)
}

fn part_has_number(code: &str, zero_too: bool) -> bool {
    code.split(|sign: char| !(sign.is_alphanumeric() || sign == '_' || sign == '.'))
        .filter(|word| word.starts_with(|sign: char| sign.is_ascii_digit()))
        .any(|word| zero_too || word.contains(|sign: char| ('1'..='9').contains(&sign)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_is_set_by_hand() {
        for code in [
            "ui.add_space(8.0);",
            "s.spacing.button_padding = vec2(12.0, 5.0);",
            "let frame = Frame::new().inner_margin(12).show(ui, |ui| {",
            "Margin::symmetric(16, 8)",
            "const BLUE: Color32 = Color32::from_rgb(0, 103, 192);",
            "RichText::new(text).color(Color32::WHITE)",
            "(Color32::TRANSPARENT, Color32::from_gray(0))",
            "// look:\nui.add_space(8.0);",
        ] {
            assert_eq!(places(code).count(), 1, "{code}");
        }
    }

    #[test]
    fn leaves_the_rest_alone() {
        for code in [
            "ui.add_space(step::S);",
            "ui.spacing_mut().item_spacing.x = 0.0;",
            "ui.spacing_mut().item_spacing = vec2(step::XS, 0.0);",
            "let color = Color32::from_rgba_unmultiplied(r, g, b, a);",
            "Color32::TRANSPARENT",
            "Color32::from_rgb(back[0], back[1], back[2])",
            "ui.painter().image(texture.id(), rect, whole, Color32::WHITE);",
            "// look: channels\nlet colors = [\n    Color32::from_rgb(230, 60, 60),\n    Color32::from_gray(200),\n];",
            "// ui.add_space(8.0);",
            "ui.add_space(3.0); // look: the grid of the thumbnails",
            "// look: the picture itself\nlet red = Color32::from_rgb(230, 60, 60);",
            "mod tests {\n    ui.add_space(8.0);\n}",
        ] {
            assert_eq!(places(code).count(), 0, "{code}");
        }
        // an excuse is for one statement only
        assert_eq!(places("// look: once\nui.add_space(1.0);\nui.add_space(1.0);").count(), 1);
    }

    #[test]
    fn this_library_too() {
        sources(concat!(env!("CARGO_MANIFEST_DIR"), "/examples"));
    }
}
