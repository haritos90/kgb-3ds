use lang::Language;

use super::*;
use crate::NAME;

fn english() -> Locale {
    Language::DEFAULT.locale()
}

#[test]
fn titles_come_from_the_kind_and_its_subject() {
    let sources = ["/a/one.zip".to_string(), "/b".to_string()];
    assert_eq!(Job::new(Kind::Copy, Subject::of(&sources)).title(english()), "Copy 2 items");
    assert_eq!(Job::new(Kind::Delete, Subject::of(&sources[..1])).title(english()), "Delete one.zip");
    assert_eq!(Job::from(Kind::TitleScan).title(english()), "Installed titles");
    assert_eq!(Job::new(Kind::Upload, Subject::SpeedTest).title(english()), "Speed test");
    let titles = Check::ALL.map(|check| Job::new(Kind::Check, Subject::Check(check)).title(english()));
    assert_eq!(titles, [format!("{NAME} updates").as_str(), "Homebrew updates", "Games updates"]);
    let read = Job::new(Kind::Download, Subject::Path("/3ds/a.cia".into()));
    assert_eq!((read.title(english()), read.name(english())), ("a.cia".into(), "/3ds/a.cia".into()));
}

#[test]
fn an_action_is_named_by_its_path_else_its_count_and_folder() {
    let one = ["/3ds/Old Saves".to_string()];
    let three = ["/music/a.mp3", "/music/b.mp3", "/music/c.mp3"].map(String::from);
    let spread = ["/a.txt".to_string(), "/b/c.txt".to_string()];
    let name = |kind, sources: &[String]| Job::new(kind, Subject::of(sources)).name(english());
    assert_eq!(
        (name(Kind::Delete, &one), name(Kind::Copy, &three)),
        ("/3ds/Old Saves".into(), "/music/3 items".into())
    );
    assert_eq!(name(Kind::Move, &spread), "2 items");
    let sweep = Job::new(Kind::Delete, Subject::UnusedTickets);
    assert_eq!(
        (sweep.title(english()), sweep.name(english())),
        ("Delete unused tickets".into(), "Unused tickets".into())
    );
    let measure = Job::new(Kind::Measure, Subject::of(&three));
    assert_eq!(measure.name(english()), measure.title(english()), "other work keeps its title");
    assert_eq!(Job::new(Kind::Delete, Subject::of(&one)).title(english()), "Delete Old Saves");
}

#[test]
fn the_due_checks_are_those_named() {
    assert_eq!(Checks::of(|_| true), Some(Checks::ALL));
    assert_eq!(Checks::of(|_| false), None);
    assert!(Check::ALL.into_iter().all(|check| Checks::ALL.has(check)));
    for due in Check::ALL {
        let one = Checks::of(|check| check == due).unwrap();
        assert!(one.has(due) && one.each().eq([due]), "{due:?}");
    }
    let tables = Checks::of(|check| check != Check::App).unwrap();
    assert!(tables.each().eq([Check::List, Check::Games]));
}

#[test]
fn only_installs_name_a_package_and_only_paths_a_path() {
    let install = Job::new(Kind::Queued, Subject::Name("FBI.cia".into()));
    assert_eq!((install.package(), install.path()), (Some("FBI.cia"), None));
    assert_eq!(Job::new(Kind::Upload, Subject::Name("FBI.cia".into())).package(), None);
    assert_eq!((Kind::Extract.group(), Kind::NewFolder.group()), ("files", "files"));
    assert_eq!((Kind::TitleScan.group(), Kind::Hash.group()), ("scan", "hash"));
    assert_eq!((Kind::Replace.group(), Kind::Replace.as_str()), ("upload", "replace"));
}

#[test]
fn every_kind_is_listed_in_order_and_found_by_its_key() {
    // A new kind stops this building until it is counted.
    let is_last = |kind: Kind| match kind {
        Kind::Export => true,
        Kind::Upload
        | Kind::Replace
        | Kind::Download
        | Kind::Install
        | Kind::Queued
        | Kind::Hash
        | Kind::Copy
        | Kind::Move
        | Kind::Delete
        | Kind::Measure
        | Kind::Extract
        | Kind::Convert
        | Kind::CardTest
        | Kind::TitleScan
        | Kind::Check
        | Kind::Uninstall
        | Kind::Rename
        | Kind::NewFolder
        | Kind::Undo
        | Kind::Clear
        | Kind::Backup
        | Kind::Restore => false,
    };
    assert!(Kind::ALL.iter().enumerate().all(|(place, kind)| *kind as usize == place));
    assert!(Kind::ALL.last().is_some_and(|kind| is_last(*kind)));
    assert!(Kind::ALL.iter().all(|kind| Kind::of(kind.as_str()) == Some(*kind)));
    assert_eq!(Kind::of("teleport"), None);
}

#[test]
fn running_jobs_are_counted_by_kind_in_one_order() {
    let kinds = [Kind::Copy, Kind::Upload, Kind::Queued, Kind::Upload, Kind::Install];
    assert_eq!(running(kinds, english()), "2 uploads, 2 installs, 1 file job");
    assert_eq!(running([Kind::TitleScan, Kind::Check], english()), "1 scan, 1 update check");
    assert_eq!(running([], english()), "");
}
