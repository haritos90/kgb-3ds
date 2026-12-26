//! Titles that another tool replaced since the app's own run.

use super::*;
use crate::time::DAY_SECONDS;

/// Another tool puts `name`'s title there.
fn exchange(rig: &Rig, name: &str) {
    rig.system.delete_title(TITLE, Media::Sd).unwrap();
    let title = Title { id: TITLE, media: Some(Media::Sd), version: OLD, ..Title::default() };
    rig.system.add_title(Title { name: name.into(), ..title });
}

/// Dates the title's install, in seconds since 1970.
fn dated(rig: &Rig, on: u64) {
    let content = "Nintendo 3DS/0123456789abcdef0123456789abcdef/00000000000000000000000000000000/title";
    let content = format!("{content}/00040000/00099900/content/00000000.tmd");
    rig.put(&content, "");
    let file = std::fs::File::options().write(true).open(rig.root.join(content)).unwrap();
    file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(on)).unwrap();
}

#[test]
fn a_title_replaced_since_the_apps_own_run_is_asked_about() {
    // Days since the run, its name, whether known.
    let cases = [
        (0, "Good Fork", false, false),
        (3, "Good Fork", false, true),
        (3, "Good Fork", true, false),
        (3, "Lantern Bay", true, true),
    ];
    for (later, name, is_known, is_asked) in cases {
        let rig = rig(&format!("replaced-title-{later}-{is_known}-{is_asked}"));
        rig.serve("/a.cia", &package(OLD));
        good(&rig, &Origin::Table, &PACKAGE);
        let when = rig.store.noted().unwrap().installed[0].when;
        exchange(&rig, name);
        dated(&rig, when + later * DAY_SECONDS);
        rig.serve("/a.cia", &package(NEW));
        let titles = if is_known { vec![TITLE] } else { Vec::new() };
        let follow = rig.start(Order { ids: vec![TITLE], titles, ..order("Good", "a", &PACKAGE) });
        if is_asked {
            let Ask::Title(asked) = answer(&follow, true) else { panic!("another question") };
            assert_eq!((asked.title, asked.name.as_deref()), (TITLE, Some(name)));
        }
        assert_eq!((rig.end(&follow), version(&rig)), (Ok(()), Some(NEW)), "{later} {name}");
    }
}

#[test]
fn a_title_that_a_run_left_there_is_the_apps_only_if_it_installed_it() {
    for is_own in [true, false] {
        let rig = rig(&format!("left-title-{is_own}"));
        rig.serve("/a.cia", &package(OLD));
        good(&rig, &Origin::Table, &PACKAGE);
        let when = rig.store.noted().unwrap().installed[0].when;
        if !is_own {
            exchange(&rig, "Lantern Bay");
        }
        dated(&rig, when + if is_own { 0 } else { 3 * DAY_SECONDS });
        // The next release places a file alone, the third both.
        rig.serve("/new", b"new");
        let next =
            |version: &str, steps| Order { ids: vec![TITLE], version: version.into(), ..order("Good", "a", steps) };
        assert_eq!(rig.end(&rig.start(next("v2", &[FETCH]))), Ok(()));
        rig.serve("/a.cia", &package(NEW));
        let follow = rig.start(next("v3", &PACKAGE));
        if !is_own {
            let Ask::Title(asked) = answer(&follow, true) else { panic!("another question") };
            assert_eq!(asked.name.as_deref(), Some("Lantern Bay"));
        }
        assert_eq!((rig.end(&follow), version(&rig)), (Ok(()), Some(NEW)), "{is_own}");
    }
}
