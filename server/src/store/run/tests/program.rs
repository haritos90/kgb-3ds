//! No store's script changes the app that runs it.

use super::*;
use crate::platform::Media;
use crate::store::tests::{Line, rig_with};
use crate::title_id;

const OWN: &str = "/3ds/tools/kgb.3dsx";
const PACKAGE: Line<'static> = ("installCia", &["file", "/a.cia"]);

/// A card whose program at `OWN` is the running app.
fn running(test: &str) -> Rig {
    let mut system = HostSystem::default();
    system.program = Some(OWN.into());
    let rig = rig_with(test, system, None, Box::new(|_| None));
    rig.put(&OWN[1..], "running");
    rig.put("3ds/tools/other.3dsx", "other");
    rig.put("mine", "mine");
    rig.serve("/new", b"new");
    rig.serve("/a.zip", &zip(&[("kgb.3dsx", b"zip")]));
    rig
}

fn orders(steps: &[Line<'_>]) -> [Order; 2] {
    let order = order("Sample", "a", steps);
    [Order { origin: Origin::Added("store".into()), ..order.clone() }, order]
}

#[test]
fn no_script_changes_the_file_the_app_runs_from() {
    let link = "https://example.com/new";
    let steps: [&[Line<'_>]; 9] = [
        &[("downloadFile", &["file", link, "output", OWN])],
        &[("downloadFile", &["file", link, "output", "/3DS/Tools/KGB.3dsx"])],
        // A short name may stand for it.
        &[("downloadFile", &["file", link, "output", "/3ds/tools/KGB~1.3DS"])],
        &[ARCHIVE, ("extractFile", &["file", "/a.zip", "input", "", "output", "/3ds/tools/"])],
        &[("deleteFile", &["file", OWN])],
        &[("move", &["old", OWN, "new", "/b"])],
        &[("move", &["old", "/mine", "new", OWN])],
        &[("move", &["old", "/3ds/tools", "new", "/b"])],
        &[("rmdir", &["directory", "/3ds/tools"])],
    ];
    for steps in steps {
        for order in orders(steps) {
            let rig = running("program-kept");
            let ended = rig.end(&rig.start(order)).unwrap_err();
            let detail = ended.detail.clone().unwrap_or_default();
            assert!(
                ended.failure == Failure::RunningAppReplace && place::may_name(&detail, OWN),
                "{steps:?}: {ended:?}"
            );
            let card = rig.card();
            assert!(card.iter().any(|file| file == "3ds/tools/kgb.3dsx=running"), "{steps:?}: {card:?}");
            assert!(card.iter().any(|file| file == "mine=mine"), "{steps:?}: {card:?}");
        }
    }
}

#[test]
fn a_script_changes_what_lies_beside_the_app() {
    let steps = [("move", &["old", "/3ds/tools/other.3dsx", "new", "/3ds/tools/kgb.3dsx.old"][..])];
    let rig = running("program-beside");
    rig.run(&steps).unwrap();
    assert!(rig.card().iter().any(|file| file == "3ds/tools/kgb.3dsx.old=other"), "{:?}", rig.card());
}

#[test]
fn no_script_installs_the_app_or_its_update_title() {
    let own = title_id::OWN;
    for title in [own, own | 0xE_0000_0000] {
        // Run as a `.3dsx`, it has no title.
        for own in [None, Some((own, Media::Sd))] {
            for order in orders(&[PACKAGE]) {
                let mut system = HostSystem::default();
                (system.own, system.replaces) = (own, true);
                let rig = rig_with("program-title", system, None, Box::new(|_| None));
                std::fs::write(rig.root.join("a.cia"), test_cia(title)).unwrap();
                assert_eq!(rig.end(&rig.start(order)).unwrap_err().failure, Failure::RunningAppReplace, "{title:X}");
                assert!(rig.titles().is_empty());
            }
        }
    }
}

#[test]
fn no_removal_takes_the_file_the_app_runs_from() {
    let rig = rig("program-placed");
    rig.serve("/new", b"new");
    let download = |to: &'static str| ["file", "https://example.com/new", "output", to];
    let (own, other) = (download(OWN), download("/3ds/tools/other.3dsx"));
    rig.run(&[("downloadFile", &own), ("downloadFile", &other)]).unwrap();
    let noted = rig.store.noted().unwrap();
    for (program, goes) in [(None, 2), (Some(OWN.to_string()), 1)] {
        let left: Vec<String> = program.iter().cloned().collect();
        let mut system = HostSystem::default();
        system.program = program;
        let told = Removal::noted(rig.fs.as_ref(), &system, &noted, &Origin::Table, "Sample").unwrap();
        assert_eq!((told.files.len(), &told.left), (goes, &left));
        let row = Removal::listed(rig.fs.as_ref(), &system, &noted, "Sample", &[OWN, "/3ds/tools/other.3dsx"], &[]);
        assert_eq!(row.map(|row| (row.files.len(), row.left)), Ok((goes, left)));
    }
}
