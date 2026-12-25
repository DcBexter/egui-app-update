//! Updates from the GitHub releases, going back to older versions and the window about the program, the same in every
//! program with egui. `core` does the work and knows no window, `window` shows it.
mod core;
mod window;

pub use crate::core::{checksum_matches, clean_up, download, find_newer_version, install, is_due, is_newer};
pub use crate::window::{Event, Updater};
use serde::{Deserialize, Serialize};

/// What differs from program to program.
#[derive(Clone, Copy)]
pub struct Program {
    pub name: &'static str,
    /// one English sentence on what it does; goes through `translate`
    pub about: &'static str,
    /// `https://github.com/<owner>/<repo>`, so `env!("CARGO_PKG_REPOSITORY")`
    pub repo: &'static str,
    /// `env!("CARGO_PKG_VERSION")`
    pub version: &'static str,
    pub licence: &'static str,
    // The files of a release; `{version}` in a name stands for the version, also in `in_archive`. Published versions look
    // for these names, so they must never change. From `tar_gz`, `deb` and `rpm` they also derive the files with only the
    // program for the terminal, with `-cli` before the last `-Linux`, and from `packaged` the name of its package,
    // `<program>-cli`.
    pub exe: &'static str,
    pub tar_gz: &'static str,
    pub deb: &'static str,
    pub rpm: &'static str,
    /// with the licence texts of the libraries
    pub licences: &'static str,
    /// where the program is in the `tar_gz`
    pub in_archive: &'static str,
    /// where the packages for Linux put the program
    pub packaged: &'static str,
    /// Further programs, swapped together with this one when they lie beside it: the file of the release for Windows,
    /// which is also its name there, and the place in the `tar_gz`.
    pub companions: &'static [(&'static str, &'static str)],
    /// given to the new version, which starts while the old one still runs; in a terminal something it only answers,
    /// such as `--version`
    pub start_args: &'static [&'static str],
    /// runs in a terminal: the password for a package is asked there
    pub terminal: bool,
    /// For an installation that is more than a program file. None where the usual way fits.
    pub special: fn() -> Option<Special>,
    /// The text in the language of the person. It gets the English ones of [`TEXTS`], and `about`.
    pub translate: fn(&'static str) -> &'static str,
}

/// An installation only this one program has, such as an MSI or a whole folder. Looking for it, loading and checking stay
/// the same.
pub struct Special {
    /// the file of the release
    pub file: &'static str,
    /// older versions are not on offer
    pub oldest: &'static str,
    /// Puts the checked content of `file` in place and starts the new version. Until that runs, nothing may be lost.
    pub install: fn(Vec<u8>) -> Result<(), String>,
}

/// What the program keeps with its own settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// do not look at start
    #[serde(rename = "update_off")]
    pub off: bool,
    /// when it looked last, in Unix seconds
    #[serde(rename = "update_last")]
    pub last: i64,
    /// the newer version it found, or nothing
    #[serde(rename = "update_found")]
    pub found: String,
    /// what is new in it, as Markdown
    #[serde(rename = "update_notes")]
    pub notes: String,
}

/// Every text shown, in English and German; `{}` is filled in.
pub const TEXTS: &[(&str, &str)] = &[
    ("All versions on GitHub", "Alle Versionen auf GitHub"),
    ("Another version …", "Andere Version …"),
    (
        "Another window of the program is in the way. Please close all its windows, start it again and try again.",
        "Ein anderes Fenster des Programms ist im Weg. Bitte alle seine Fenster schließen, es neu starten und es noch einmal versuchen.",
    ),
    ("Cancel", "Abbrechen"),
    ("Close", "Schließen"),
    ("Download the licence texts", "Lizenztexte herunterladen"),
    (
        "Everyone may use, change and pass on the program free of charge. There is no warranty.",
        "Jeder darf das Programm kostenlos benutzen, verändern und weitergeben. Es gibt keine Gewähr.",
    ),
    (
        "GitHub takes no requests at the moment. Please try again later.",
        "GitHub nimmt gerade keine Anfragen an. Bitte später noch einmal versuchen.",
    ),
    (
        "If a new version causes trouble, an earlier one can be installed here. All settings are kept.",
        "Macht eine neue Version Probleme, lässt sich hier eine frühere installieren. Alle Einstellungen bleiben erhalten.",
    ),
    ("Install", "Installieren"),
    ("Install another version", "Andere Version installieren"),
    ("Install now", "Jetzt installieren"),
    ("Installed is version {}.", "Installiert ist Version {}."),
    ("Installing version {}", "Installiere Version {}"),
    ("Later", "Später"),
    ("Libraries", "Bibliotheken"),
    ("Licence", "Lizenz"),
    ("Loading the versions", "Versionen laden"),
    ("Loading what is new", "Neuerungen laden"),
    ("Look for updates", "Nach Updates suchen"),
    ("Look for updates at start (every 6 hours at most)", "Beim Start nach Updates suchen (höchstens alle 6 Stunden)"),
    ("Looking for updates", "Suche nach Updates"),
    ("Made by", "Entwickelt von"),
    ("New in {}", "Neu in {}"),
    (
        "No connection to GitHub. Is the computer connected to the internet?",
        "Keine Verbindung zu GitHub. Ist der Computer mit dem Internet verbunden?",
    ),
    ("No version has been published yet.", "Es ist noch keine Version veröffentlicht."),
    ("OK", "OK"),
    ("On GitHub", "Auf GitHub"),
    ("Please download the program again.", "Bitte das Programm neu herunterladen."),
    ("Report a bug", "Fehler melden"),
    ("Show the licence text", "Lizenztext anzeigen"),
    ("Source code", "Quelltext"),
    ("That did not work", "Das hat nicht geklappt"),
    ("The download broke off:", "Der Download wurde unterbrochen:"),
    (
        "The file loaded is damaged. Nothing was changed.",
        "Die geladene Datei ist beschädigt. Es wurde nichts verändert.",
    ),
    ("The program cannot be replaced:", "Das Programm lässt sich nicht austauschen:"),
    (
        "The program loads the new version and then starts again by itself. All settings are kept.",
        "Das Programm lädt die neue Version und startet dann von selbst neu. Alle Einstellungen bleiben erhalten.",
    ),
    ("The version before stays.", "Die bisherige Version bleibt installiert."),
    (
        "The work broke off unexpectedly. Please try again.",
        "Die Arbeit ist unerwartet abgebrochen. Bitte noch einmal versuchen.",
    ),
    ("Unexpected answer from GitHub:", "Unerwartete Antwort von GitHub:"),
    ("Up to date", "Alles aktuell"),
    ("Version {}", "Version {}"),
    ("Version {} has no file for this system.", "Version {} enthält keine Datei für dieses System."),
    ("Version {} is here", "Version {} ist da"),
    ("Version {} is the newest one.", "Version {} ist die neueste."),
    ("What is new?", "Was ist neu?"),
    ("is installed", "ist installiert"),
];

impl Program {
    /// The text in the language of the person, with `{}` filled in one after the other.
    fn text(&self, english: &'static str, with: &[&str]) -> String {
        let text = (self.translate)(english).to_string();
        with.iter().fold(text, |text, value| text.replacen("{}", value, 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn german(english: &'static str) -> &'static str {
        TEXTS.iter().find(|text| text.0 == english).map_or(english, |text| text.1)
    }

    pub const PROGRAM: Program = Program {
        name: "My Tool",
        about: "Does something.",
        repo: "https://github.com/DcBexter/my-tool",
        version: "1.1.0",
        licence: "MIT License",
        exe: "My-Tool.exe",
        tar_gz: "My-Tool-Linux-x86_64.tar.gz",
        deb: "My-Tool-Linux-amd64.deb",
        rpm: "My-Tool-Linux-x86_64.rpm",
        licences: "LIZENZEN.txt",
        in_archive: "bin/my-tool",
        packaged: "/usr/bin/my-tool",
        companions: &[("my-tool-cli.exe", "bin/my-tool-cli")],
        start_args: &[],
        terminal: false,
        special: || None,
        translate: german,
    };

    /// Programs translate what is in `TEXTS`, so nothing may be missing there.
    #[test]
    fn every_text_is_listed() {
        let source = [include_str!("core.rs"), include_str!("window.rs")];
        let code: String = source
            .iter()
            .map(|file| {
                file.split(
                    "#[cfg(test)]
mod tests",
                )
                .next()
                .unwrap()
            })
            .collect();
        let after = |start: &str| code.split(start).skip(1).map(str::trim_start).map(String::from).collect::<Vec<_>>();
        let used: Vec<String> = after(".text(")
            .iter()
            .filter_map(|rest| Some(rest.strip_prefix('"')?.split('"').next()?.to_string()))
            .collect();
        assert!(used.len() > 30);
        for text in &used {
            assert!(TEXTS.iter().any(|(english, _)| english == text), "missing: {text}");
        }
        for (english, german) in TEXTS {
            assert!(used.iter().any(|text| text == english), "unused: {english}");
            assert_eq!(english.matches("{}").count(), german.matches("{}").count(), "{english}");
        }
    }

    #[test]
    fn the_settings_keep_their_names() {
        let settings: Settings = serde_json::from_str(r#"{"update_off": true, "update_found": "0.5.0"}"#).unwrap();
        assert_eq!(settings, Settings { off: true, found: "0.5.0".into(), ..Default::default() });
        let written = serde_json::to_value(settings).unwrap();
        assert!(
            ["update_off", "update_last", "update_found", "update_notes"].iter().all(|key| !written[key].is_null())
        );
    }
}
