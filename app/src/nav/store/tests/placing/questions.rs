//! Each question a run asks, answered yes and no.

use server::archive::pack::Zip;

use super::*;

/// A foreign file where Lantern goes, and no undo.
fn foreign(test: &str) -> Bench {
    let settings = Settings { undo_space: no_undo(), ..unchecked() };
    let mut bench = placed_on(test, &[lantern("")], &[("lantern.3dsx", b"new")], &settings);
    bench.app.sd.mkdirs("/3ds/lantern").unwrap();
    bench.app.sd.write_all(LANTERN, b"mine").unwrap();
    bench.press(Key::X);
    let label = pairs(&menu(&mut bench))[0].0.to_string();
    bench.press(Key::B);
    run(&mut bench, &label);
    bench
}

#[test]
fn a_foreign_file_past_undo_is_asked_about_and_yes_replaces_it() {
    let mut bench = foreign("store-lost-yes");
    let asked_now = question(&mut bench);
    assert_eq!((asked_now.title.as_str(), asked_now.name.as_str()), ("Continue without undo?", "Lantern Sync"));
    assert_eq!(asked_now.lines[0].text, "lantern.3dsx");
    assert!(asked_now.is_dangerous);
    assert_eq!(on_card(&bench, LANTERN).as_deref(), Some(&b"mine"[..]));
    bench.press(Key::Y);
    bench.press(Key::B);
    assert!(asked(&mut bench).is_some(), "keys held for something else answer nothing");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(on_card(&bench, LANTERN).as_deref(), Some(&b"new"[..]));
}

#[test]
fn a_foreign_file_past_undo_stays_when_the_answer_is_no() {
    let mut bench = foreign("store-lost-no");
    question(&mut bench);
    answer(&mut bench, Key::B);
    finish(&mut bench);
    assert_eq!(on_card(&bench, LANTERN).as_deref(), Some(&b"mine"[..]));
    let ended = bench.app.state.finished_installs();
    assert_eq!(ended.len(), 1);
    assert!(!ended[0].is_ok());
}

/// The CRC-32 a ZIP keeps of a member.
fn crc(bytes: &[u8]) -> u32 {
    let step = |crc: u32, _| if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
    !bytes.iter().fold(u32::MAX, |crc, byte| (0..8).fold(crc ^ u32::from(*byte), step))
}

/// A ZIP that holds one file.
fn zip(name: &str, bytes: &[u8]) -> Vec<u8> {
    let mut zip = Zip::new(0);
    let head = zip.begin(name);
    let end = zip.end(crc(bytes), bytes.len() as u64);
    [head, bytes.to_vec(), end, zip.finish()].concat()
}

#[test]
fn a_start_up_file_an_archive_brings_is_asked_about_by_name() {
    for (is_yes, test) in [(true, "store-guarded-yes"), (false, "store-guarded-no")] {
        let unpack = step("extractFile", &["file", "/lantern.zip", "input", "", "output", "/"]);
        let app = with_steps(&[download("lantern.zip", "/lantern.zip"), unpack]);
        let pack = zip("boot.3dsx", b"menu");
        let mut bench = placed(test, &[app], &[("lantern.3dsx", b"new"), ("lantern.zip", &pack)]);
        run(&mut bench, "Install");
        let asked_now = question(&mut bench);
        assert_eq!((asked_now.title.as_str(), lines(&asked_now)[0]), ("Change start-up files?", "boot.3dsx"));
        assert_eq!(value(&page(&mut bench), "Start-up file"), Some("/boot.3dsx"));
        answer(&mut bench, if is_yes { Key::Y } else { Key::B });
        finish(&mut bench);
        assert_eq!(on_card(&bench, "/boot.3dsx").is_some(), is_yes);
    }
}

#[test]
fn a_system_file_among_start_up_files_names_the_question_and_each_kind() {
    let unpack = |name: &str| step("extractFile", &["file", name, "input", "", "output", "/"]);
    let (menu, system) = (zip("boot.3dsx", b"menu"), zip("luma/config.ini", b"set"));
    let both = [download("a.zip", "/a.zip"), unpack("/a.zip"), download("b.zip", "/b.zip"), unpack("/b.zip")];
    let bodies: [(&str, &[u8]); 3] = [("lantern.3dsx", b"new"), ("a.zip", &menu), ("b.zip", &system)];
    let mut bench = placed("store-guarded-both", &[with_steps(&both)], &bodies);
    run(&mut bench, "Install");
    let first = question(&mut bench);
    assert_eq!((first.title.as_str(), lines(&first)[0]), ("Change start-up files?", "boot.3dsx"));
    answer(&mut bench, Key::Y);
    let second = question(&mut bench);
    assert_eq!((second.title.as_str(), lines(&second)[0]), ("Change system files?", "config.ini"));
    assert_eq!(value(&page(&mut bench), "System file"), Some("/luma/config.ini"));
    answer(&mut bench, Key::B);
    finish(&mut bench);
}

#[test]
fn a_folder_with_files_is_asked_about_and_no_keeps_it() {
    for (is_yes, test) in [(true, "store-folder-yes"), (false, "store-folder-no")] {
        let app = with_steps(&[step("rmdir", &["directory", "/3ds/old-lantern/"])]);
        let mut bench = placed(test, &[app], &[("lantern.3dsx", b"new")]);
        bench.app.sd.mkdirs("/3ds/old-lantern").unwrap();
        bench.app.sd.write_all("/3ds/old-lantern/notes.txt", b"mine").unwrap();
        run(&mut bench, "Install");
        let asked_now = question(&mut bench);
        assert_eq!((asked_now.title.as_str(), lines(&asked_now)[0]), ("Delete?", "old-lantern"));
        assert!(lines(&asked_now)[1].contains("with its contents"));
        answer(&mut bench, if is_yes { Key::Y } else { Key::B });
        finish(&mut bench);
        assert_eq!(on_card(&bench, "/3ds/old-lantern/notes.txt").is_none(), is_yes);
        assert!(on_card(&bench, LANTERN).is_some(), "the run went on");
    }
}

#[test]
fn a_stores_own_question_shows_its_words_and_the_answer_chooses_the_steps() {
    for (is_yes, test) in [(true, "store-words-yes"), (false, "store-words-no")] {
        let ask = step("promptMessage", &["message", "Add the theme too?\\nIt is large.", "count", "1"]);
        let app = with_steps(&[ask, download("theme.zip", "/lantern-theme.zip")]);
        let mut bench = placed(test, &[app], &[("lantern.3dsx", b"new"), ("theme.zip", b"theme")]);
        run(&mut bench, "Install");
        bench.tap(Touch::Tab(Tab::Home));
        let asked_now = question(&mut bench);
        assert_eq!(asked_now.title, "The store asks", "on any tab");
        assert_eq!(lines(&asked_now), ["Add the theme too?", "It is large."]);
        answer(&mut bench, if is_yes { Key::Y } else { Key::B });
        finish(&mut bench);
        assert_eq!(on_card(&bench, "/lantern-theme.zip").is_some(), is_yes);
        assert!(on_card(&bench, LANTERN).is_some());
    }
}
