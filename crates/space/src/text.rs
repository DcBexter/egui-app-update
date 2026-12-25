//! Language and numbers: what a window and a terminal have in common.

use std::io::{Error, ErrorKind};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static GERMAN: AtomicBool = AtomicBool::new(true);

/// German or English, for everything in this program. German until someone says otherwise.
pub fn set_german(on: bool) {
    // the tests run side by side and all expect German
    GERMAN.store(on || cfg!(test), Relaxed);
}

pub fn german() -> bool {
    GERMAN.load(Relaxed)
}

pub fn t<'a>(de: &'a str, en: &'a str) -> &'a str {
    if german() { de } else { en }
}

/// What went wrong with a file or folder. What is not among the usual reasons, the system says itself.
pub fn reason(e: &Error) -> String {
    #[cfg(windows)]
    match e.raw_os_error() {
        // in use, as a whole or in part
        Some(32 | 33) => return t("Ein anderes Programm benutzt es gerade.", "Another program is using it.").into(),
        // the kind of these is `NotFound`, or none at all
        Some(53 | 64 | 67) => {
            return t("Das Netzlaufwerk ist nicht erreichbar.", "The network drive cannot be reached.").into();
        }
        _ => {}
    }
    match e.kind() {
        ErrorKind::NotFound => t("Das gibt es nicht (mehr).", "It does not exist (any more)."),
        ErrorKind::PermissionDenied => t("Der Zugriff ist gesperrt.", "Access is denied."),
        ErrorKind::NotADirectory => t("Das ist kein Ordner.", "This is not a folder."),
        _ => return e.to_string(),
    }
    .into()
}

/// 1234567 → 1.234.567
pub fn count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push_str(t(".", ","));
        }
        out.push(c);
    }
    out
}

pub fn decimal(v: f64, places: usize) -> String {
    let s = format!("{v:.places$}");
    if german() { s.replace('.', ",") } else { s }
}

/// 0.123 → 12,3 %
pub fn percent(part: f64) -> String {
    format!("{} %", decimal(part * 100.0, 1))
}

pub fn bytes(n: u64) -> String {
    let mut v = n as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        // 1023,96 would be shown as 1024,0
        if v < 1023.95 {
            return if unit == "B" { format!("{n} B") } else { format!("{} {unit}", decimal(v, 1)) };
        }
        v /= 1024.0;
    }
    format!("{} TB", decimal(v, 1))
}

/// "1 Datei", "3.000 Dateien"
pub fn files(n: u64) -> String {
    format!("{} {}", count(n), if n == 1 { t("Datei", "file") } else { t("Dateien", "files") })
}

/// The day where this computer stands, from seconds since 1970; empty for 0, which stands for unknown.
pub fn date(seconds: u32) -> String {
    if seconds == 0 {
        return String::new();
    }
    let (y, m, d) = crate::sys::local_date(seconds);
    if german() { format!("{d:02}.{m:02}.{y}") } else { format!("{y}-{m:02}-{d:02}") }
}

/// Names may hold anything, also what a terminal takes as a command or what turns the direction of writing.
pub fn harmless(name: &str) -> String {
    let bad = |c: char| c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    name.chars().map(|c| if bad(c) { '\u{FFFD}' } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_they_are_written() {
        assert_eq!([count(0), count(999), count(1234567)], ["0", "999", "1.234.567"]);
        assert_eq!([bytes(508), bytes(1024), bytes(1 << 30)], ["508 B", "1,0 KB", "1,0 GB"]);
        assert_eq!([bytes(1048575), bytes(5 << 50)], ["1,0 MB", "5120,0 TB"]);
        assert_eq!([files(1), files(2), percent(0.1234)], ["1 Datei", "2 Dateien", "12,3 %"]);
        assert_eq!(harmless("a\x1b[2J\nü\u{202E}"), "a\u{FFFD}[2J\u{FFFD}ü\u{FFFD}");
    }

    #[cfg(windows)]
    #[test]
    fn reasons() {
        let say = |code| reason(&Error::from_raw_os_error(code));
        assert_eq!([2, 5].map(say), ["Das gibt es nicht (mehr).", "Der Zugriff ist gesperrt."]);
        assert_eq!([32, 33].map(say), ["Ein anderes Programm benutzt es gerade."; 2]);
        assert_eq!([53, 64, 67].map(say), ["Das Netzlaufwerk ist nicht erreichbar."; 3]);
    }

    #[test]
    fn dates() {
        // all at noon UTC, which is the same day from UTC-12 to UTC+11; the last is the last noon that fits
        assert_eq!(
            [0, 1_699_963_200, 1_709_208_000, 4_294_900_800].map(date),
            ["", "14.11.2023", "29.02.2024", "06.02.2106"]
        );
    }
}
