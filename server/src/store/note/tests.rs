use super::*;

fn run(app: &str, script: &str, files: &[&str]) -> Installed {
    let mut placed = Placed::default();
    files.iter().for_each(|file| placed.add_file(file, false));
    let (version, released) = ("v1\t2".into(), "2026-05-01".into());
    Installed { app: app.into(), script: script.into(), version, released, when: 7, placed }
}

#[test]
fn runs_read_back_as_written() {
    let mut one = run("One\\ \n", "a.zip", &["/a", "/B/c"]);
    one.placed.add_file("/old", true);
    one.placed.add_folder("/B");
    one.placed.add_title(0x0004_0000_0009_9900);
    let runs = vec![one, run("Two", "b", &[])];
    let text: String = runs.iter().map(Installed::text).collect();
    assert_eq!(parse(&text), runs);
    assert!(text.contains("=\t0004000000099900\n") && text.contains("*\t/old\n"), "{text}");
}

#[test]
fn damaged_lines_are_passed_over() {
    let text = "+\t/stray\nrun\tOne\ta\tv\td\t5\n+\t/a\n+\t/b\\x\nlater\tx\n=\tnone\nrun\tTwo\n+\t/c\nrun\tThree\\x\ta\tv\td\t5\n+\t/d\n";
    let runs = parse(text);
    assert_eq!(runs.len(), 1);
    let files: Vec<&str> = runs[0].placed.files().map(|file| file.path.as_str()).collect();
    assert_eq!(files, ["/a"]);
}

#[test]
fn a_file_is_new_until_it_covers_a_foreign_one() {
    let mut placed = Placed::default();
    placed.add_file("/a", false);
    placed.add_file("/A", true);
    assert!(placed.is_new("/a") && placed.files().count() == 1, "its own file is none of the card's");
    placed.add_file("/b", true);
    placed.add_file("/b", true);
    assert!(!placed.is_new("/b"));
}

#[test]
fn renames_and_deletes_are_followed() {
    let mut placed = Placed::default();
    for path in ["/s/a", "/s/d/b", "/sample"] {
        placed.add_file(path, false);
    }
    placed.add_folder("/s");
    placed.moved("/s/a", "/t/a", true, false);
    placed.moved("/s", "/u", false, true);
    let files: Vec<(&str, bool)> = placed.files().map(|file| (file.path.as_str(), file.is_replaced)).collect();
    assert_eq!(files, [("/sample", false), ("/t/a", true), ("/u/d/b", false)]);
    assert_eq!(placed.folders().collect::<Vec<_>>(), ["/u"]);
    placed.forget("/U");
    assert_eq!((placed.files().count(), placed.folders().count()), (2, 0));
}

#[test]
fn the_oldest_runs_leave_when_the_note_is_full() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/store-unit/note-full");
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let fs = crate::host::HostFs::new(&root).unwrap();
    let notes = Notes::default();
    let long = |app: &str| run(app, &"a".repeat(MOST_NOTE_BYTES / 5 * 2), &["/a"]);
    for app in ["One", "Two", "Three"] {
        notes.add(&fs, long(app)).unwrap();
    }
    let apps: Vec<String> = notes.read(&fs).unwrap().into_iter().map(|run| run.app).collect();
    assert_eq!(apps, ["Three", "Two"]);
}
