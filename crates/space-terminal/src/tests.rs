use super::*;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use space::tree::{Builder, Kind};
use space::{Left, Mark, Outcome};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn view() -> View {
    let stays = |tree: &Tree, ids: &[u32]| -> Vec<Option<String>> {
        ids.iter().map(|&i| (tree.name(i) == "bleibt").then(|| "Das braucht das System.".into())).collect()
    };
    View::new(Arc::new(stays), || {})
}

fn picture_of(v: &mut View, width: u16, height: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
    term.draw(|f| v.draw(f, f.area())).unwrap();
    term.backend().to_string()
}

fn picture(v: &mut View) -> String {
    picture_of(v, 110, 20)
}

fn press(v: &mut View, keys: &[KeyCode]) {
    for &k in keys {
        v.key(k.into());
        // the question comes from another thread
        settle(v);
    }
}

fn settle(v: &mut View) {
    let since = Instant::now();
    v.collect();
    while v.is_waiting() && v.session.deleting().is_none() {
        assert!(since.elapsed().as_secs() < 20);
        std::thread::sleep(Duration::from_millis(2));
        v.collect();
    }
}

/// Does what the view asks for, as a program would.
fn obey(v: &mut View) -> Vec<Action> {
    let actions = v.actions();
    for a in &actions {
        if let Action::Delete { paths, .. } = a {
            let gone = |path: &PathBuf| {
                if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }.unwrap();
                Outcome { path: path.clone(), left: Left::Nothing, why: None }
            };
            v.session.deleted(paths.iter().map(gone).collect());
        }
    }
    settle(v);
    actions
}

fn folder() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = space::scan::tidy(dir.path().to_str().unwrap());
    (dir, path)
}

/// The whole way through without a terminal: read, walk, search, delete, go back to the drives.
#[test]
fn a_session() {
    let (_keep, dir) = folder();
    std::fs::create_dir_all(dir.join("bilder").join("tief")).unwrap();
    std::fs::write(dir.join("bilder").join("tief").join("urlaub.jpg"), vec![1; 90_000]).unwrap();
    std::fs::write(dir.join("notiz.txt"), vec![1; 9_000]).unwrap();
    std::fs::write(dir.join("bleibt"), vec![1; 5_000]).unwrap();
    let mut v = view();
    v.go_to(&dir);
    assert!(picture(&mut v).contains("abbrechen"));
    settle(&mut v);
    let p = picture(&mut v);
    assert!(p.contains("▸ bilder") && p.contains("notiz.txt") && p.contains("3 Dateien") && p.contains("1/3"), "{p}");

    // down into the folder and back out, where it is still the chosen one
    press(&mut v, &[KeyCode::Enter, KeyCode::Right]);
    assert!(picture(&mut v).contains("▸ urlaub.jpg"));
    press(&mut v, &[KeyCode::Left]);
    assert!(picture(&mut v).contains("▸ tief"));

    // a letter that is a command elsewhere belongs to the search
    press(&mut v, &[KeyCode::Char('/'), KeyCode::Char('d'), KeyCode::Backspace, KeyCode::Char('n')]);
    press(&mut v, &[KeyCode::Char('o')]);
    let p = picture(&mut v);
    assert!(p.contains("/no") && p.contains("▸ notiz.txt") && !p.contains("urlaub"), "{p}");
    press(&mut v, &[KeyCode::Enter, KeyCode::Enter]);
    assert!(v.show == Show::Folders && v.at == 1 && v.actions().is_empty());

    // only a clear yes deletes
    press(&mut v, &[KeyCode::Delete]);
    assert!(picture(&mut v).contains("In den Papierkorb?"));
    press(&mut v, &[KeyCode::Down]);
    assert!(v.session.question().is_none() && v.actions().is_empty());
    press(&mut v, &[KeyCode::Char('D'), KeyCode::Enter]);
    assert!(v.actions().is_empty(), "for good it takes more than Enter");
    press(&mut v, &[KeyCode::Delete, KeyCode::Enter]);
    assert!(picture(&mut v).contains("Kommt in den Papierkorb"));
    assert_eq!(obey(&mut v), [Action::Delete { paths: vec![dir.join("notiz.txt")], way: Way::Bin }]);
    let p = picture(&mut v);
    assert!(p.contains("im Papierkorb") && p.contains("2/2"), "{p}");
    // what the system needs is not even asked about
    press(&mut v, &[KeyCode::Delete]);
    let p = picture(&mut v);
    assert!(p.contains("Das braucht das System.") && p.contains("bleibt") && v.session.question().is_none(), "{p}");

    // reading a folder again finds what is new
    press(&mut v, &[KeyCode::Home, KeyCode::Enter]);
    std::fs::write(dir.join("bilder").join("neu.bin"), vec![1; 200_000]).unwrap();
    press(&mut v, &[KeyCode::Char('r')]);
    assert!(picture(&mut v).contains("▸ neu.bin"));
    press(&mut v, &[KeyCode::Char('o'), KeyCode::Char('e'), KeyCode::Char('c')]);
    let path = dir.join("bilder").join("neu.bin");
    let copy = Action::Copy(path.display().to_string());
    assert_eq!(v.actions(), [Action::Open(path.clone()), Action::Reveal(path), copy]);

    press(&mut v, &[KeyCode::Left, KeyCode::Left]);
    assert!(v.session.tree().is_none() && picture(&mut v).contains("Welches Laufwerk?"));
    // now they are for the program
    for k in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Tab, KeyCode::Char('1')] {
        assert!(!v.key(k.into()), "{k:?}");
    }
}

#[test]
fn duplicates_and_deleting_for_good() {
    let (_keep, dir) = folder();
    std::fs::create_dir_all(dir.join("alt")).unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(90_000);
    for (name, what) in [("alt/a.jpg", 1), ("neu.jpg", 1), ("alt/b.jpg", 1), ("x.bin", 2), ("y.bin", 2), ("z", 3)] {
        std::fs::write(dir.join(name), vec![what; 9_000 * what as usize]).unwrap();
        if name.starts_with("alt") {
            std::fs::File::options().write(true).open(dir.join(name)).unwrap().set_modified(old).unwrap();
        }
    }
    let mut v = view();
    v.dup_least = 1;
    v.go_to(&dir);
    settle(&mut v);
    press(&mut v, &[KeyCode::Char('u')]);
    let p = picture(&mut v);
    assert!(p.contains("3 ×") && p.contains("2 ×") && p.contains("1/5") && !p.contains(" z "), "{p}");

    // all copies of a file: that is said, and Enter is not enough
    while v.marked.len() < 5 {
        press(&mut v, &[KeyCode::Char(' ')]);
    }
    press(&mut v, &[KeyCode::Char('D')]);
    let p = picture(&mut v);
    assert!(p.contains("Endgültig löschen?") && p.contains("keine Datei übrig bleibt: 2"), "{p}");
    press(&mut v, &[KeyCode::Enter]);
    assert!(v.actions().is_empty() && v.marked.len() == 5);

    // the newest of each stays
    press(&mut v, &[KeyCode::Char('a'), KeyCode::Char('a')]);
    assert!(v.marked.len() == 3 && picture(&mut v).contains("3 markiert"));
    v.key(KeyEvent::new(KeyCode::Delete, KeyModifiers::SHIFT));
    settle(&mut v);
    assert!(!picture(&mut v).contains("übrig bleibt"));
    press(&mut v, &[KeyCode::Char('j')]);
    obey(&mut v);
    let p = picture(&mut v);
    assert!(p.contains("(3) gelöscht") && p.contains("Keine Duplikate"), "{p}");
    let there = |name: &str| dir.join(name).exists();
    assert!(there("neu.jpg") && there("z") && !there("alt/a.jpg") && !there("alt/b.jpg"));

    // reading again looks again, and back leads to the folders
    std::fs::copy(dir.join("neu.jpg"), dir.join("kopie.jpg")).unwrap();
    press(&mut v, &[KeyCode::Char('r')]);
    assert!(picture(&mut v).contains("kopie.jpg") && v.rows.len() == 2);
    press(&mut v, &[KeyCode::Esc]);
    assert!(v.show == Show::Folders && picture(&mut v).contains("alt"));
}

/// `X:` ─ gross (a.bin 60, tief ─ b.bin 30), bleibt 10
fn invented() -> View {
    let mut b = Builder::new("X:");
    let big = b.add(0, "gross", Kind::Folder, 0);
    b.add(big, "a.bin", Kind::File(60), 0);
    let deep = b.add(big, "tief", Kind::Folder, 0);
    b.add(deep, "b\x1b[2J.bin", Kind::File(30), 0);
    b.add(0, "bleibt", Kind::File(10), 0);
    let mut v = view();
    v.session.invent(Vec::new(), b.build(), Duration::from_secs(1));
    v.session.read("X:".as_ref());
    v
}

#[test]
fn fits_into_any_window() {
    let mut v = invented();
    for (w, h) in [(1, 1), (3, 2), (12, 4), (40, 8), (300, 90)] {
        for show in [Show::Folders, Show::Files, Show::Dups] {
            v.show(show);
            picture_of(&mut v, w, h);
            v.session.ask(vec![1, 2, 3, 4], Way::ForGood);
            settle(&mut v);
            picture_of(&mut v, w, h);
            v.key(KeyCode::Esc.into());
        }
        // a real one, never finished
        let mut real = view();
        real.go_to(".".as_ref());
        picture_of(&mut real, w, h);
        real.session.stop();
    }
}

#[test]
fn signs_and_names_from_outside() {
    let mut v = invented();
    let path = PathBuf::from("X:").join("gross");
    v.session.set_marks(vec![Mark { path: path.clone(), text: "Kann weg".into(), bytes: 90, id: 5 }]);
    let p = picture(&mut v);
    assert!(p.contains("Kann weg · 90 B") && p.contains("m zum Fund"), "{p}");
    press(&mut v, &[KeyCode::Char('m'), KeyCode::Down, KeyCode::Char('m')]);
    assert_eq!(v.actions(), [Action::Mark(5)]);
    v.go_to(&path.join("tief"));
    assert!(picture(&mut v).contains("▸ tief"));
    v.show(Show::Files);
    assert!(!picture(&mut v).contains('\x1b'), "a name commands no terminal");
}

#[test]
fn why_it_failed_is_seen_with_any_path() {
    let mut b = Builder::new("X:");
    let deep = (0..9).fold(0, |at, _| b.add(at, "ein Ordner mit langem Namen", Kind::Folder, 0));
    let id = b.add(deep, "Rechnung.pdf", Kind::File(9), 0);
    let tree = b.build();
    let path = tree.path_of(id);
    let mut v = view();
    v.session.invent(Vec::new(), tree, Duration::ZERO);
    v.go_to(&path);
    settle(&mut v);
    press(&mut v, &[KeyCode::Delete, KeyCode::Enter]);
    let why = "Hier geht es nicht in den Papierkorb. Endgültig löschen: Umschalt+Entf.";
    v.session.deleted(vec![Outcome { path, left: Left::All, why: Some(why.into()) }]);
    settle(&mut v);
    let p = picture_of(&mut v, 80, 12);
    assert!(p.contains(why) && p.contains("Rechnung.pdf"), "{p}");
}

#[test]
fn keys_give_way_in_a_narrow_window() {
    let mut v = invented();
    let wide = picture_of(&mut v, 200, 10);
    assert!(wide.contains("bewegen") && wide.contains("⇧Entf löschen") && wide.contains("c Pfad kopieren"), "{wide}");
    let narrow = picture_of(&mut v, 76, 10);
    for key in ["u Duplikate", "Entf Papierkorb", "/ suchen"] {
        assert!(narrow.contains(key), "{narrow}");
    }
}

/// `cargo test -p space-terminal pictures -- --ignored --nocapture` shows how it looks.
#[test]
#[ignore = "to look at"]
fn pictures() {
    let mut v = invented();
    v.session.set_marks(vec![Mark { path: "X:/gross".into(), text: "Kann weg".into(), bytes: 90, id: 5 }]);
    println!("{}", picture(&mut v));
    v.show(Show::Files);
    println!("{}", picture(&mut v));
    v.session.ask(vec![1, 5], Way::ForGood);
    settle(&mut v);
    println!("{}", picture(&mut v));
    println!("{}", picture(&mut view()));
}
