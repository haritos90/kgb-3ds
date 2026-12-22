//! Where programs land; what a planted last-links file gives.

use super::*;

#[test]
fn a_program_lands_under_3ds_whatever_its_name() {
    let rig = rig("landing");
    std::fs::create_dir_all(rig.root.join("3ds/kgb")).unwrap();
    std::fs::write(rig.root.join("3ds/kgb/kgb.3dsx"), b"the app").unwrap();
    let cases = [
        ("..%2F..%2Fboot.3dsx", "3ds/.. .. boot.3dsx"),
        ("..%5C..%5Cboot2.3dsx", "3ds/.. .. boot2.3dsx"),
        ("boot.3dsx", "3ds/boot.3dsx"),
        ("a.3dsx.", "3ds/a.3dsx"),
        ("b.3dsx%20", "3ds/b.3dsx"),
        ("CON.3dsx", "3ds/CON.3dsx"),
        ("settings.ini", "3ds/settings.3dsx"),
        ("kgb.3dsx", "3ds/kgb/kgb.3dsx"),
    ];
    let mut links: Vec<String> = cases.iter().enumerate().map(|(n, (tail, _))| format!("{SITE}/{n}/{tail}")).collect();
    for (n, link) in links.iter().enumerate() {
        rig.body(link, &program(64 + n), None);
    }
    for unnamed in [format!("{SITE}/empty/"), format!("{SITE}/nul/%00.3dsx")] {
        rig.body(&unnamed, &program(64), None);
        links.push(unnamed);
    }
    rig.send(&links.join("\n"));
    for (n, (tail, path)) in cases.iter().enumerate() {
        assert_eq!(std::fs::read(rig.root.join(path)).unwrap_or_default(), program(64 + n), "{tail} lands at {path}");
    }
    assert_eq!(rig.failure("192.168.1.20"), Some(Failure::MissingFileStem), "without a name the host names the row");
    assert_eq!(rig.failure(".3dsx"), Some(Failure::MissingFileStem));
    let names = std::fs::read_dir(&rig.root).unwrap().map(|entry| entry.unwrap().file_name());
    let outside: Vec<_> = names.filter(|name| name != "3ds").collect();
    assert!(outside.is_empty(), "{outside:?}");
}

#[test]
fn a_program_and_its_icon_of_255_units_land_new_and_over_leaving_no_part() {
    let root = rig_root("long");
    let rig = rig_on(root.clone(), Arc::new(HostFs::new(&root).unwrap().with_card_names()));
    let mut landed = Vec::new();
    for letter in ['x', '\u{436}', '\u{6f22}'] {
        let stem = String::from(letter).repeat(250);
        for (extension, bytes) in [("3dsx", program(64)), ("smdh", homebrew(*b"SMDH", 0x36C0))] {
            let name = format!("{stem}.{extension}");
            rig.body(&format!("{SITE}/{name}"), &bytes, None);
            for _ in ["new", "over"] {
                rig.send(&format!("{SITE}/{name}"));
                assert_eq!(rig.failure(&name), None, "{extension}");
            }
            assert_eq!(crate::card::read_capped(rig.fs.as_ref(), &format!("/3ds/{name}"), 0x4000).unwrap(), bytes);
            landed.push(name);
        }
    }
    let mut found = Vec::new();
    rig.fs
        .list("/3ds", &mut |entry| {
            found.push(entry.name);
            true
        })
        .unwrap();
    found.retain(|name| name != crate::ID);
    found.sort();
    landed.sort();
    assert_eq!(found, landed);
}

#[test]
fn a_program_over_one_whose_aside_cannot_exist_is_refused_before_its_body() {
    use crate::files::tripwire::{Act, Moment, Op, Snag};
    let root = rig_root("tight");
    // Target and download part fit 70 units; aside does not.
    let name = format!("{}.3dsx", "n".repeat(54));
    let url = format!("{SITE}/{name}");
    std::fs::create_dir_all(root.join("3ds")).unwrap();
    std::fs::write(root.join("3ds").join(&name), b"old").unwrap();
    let data = part::data_path(&part::id_of(&url));
    let inner = HostFs::new(&root).unwrap().with_path_units(70);
    let at: Moment = Box::new(move |op| (op == Op::Create(&data)).then_some(Act::Fail));
    let rig = rig_on(root, Arc::new(Snag { inner, state: State::new(Settings::default()), at }));
    rig.body(&url, &program(64), None);
    rig.send(&url);
    assert_eq!(rig.failure(&name), Some(Failure::PathTooLong));
    assert_eq!(std::fs::read(rig.root.join("3ds").join(&name)).unwrap(), b"old");
}

#[test]
fn a_program_whose_nested_path_is_too_long_installs_flat() {
    let root = rig_root("flat");
    // Nested path passes 70 units; flat and part fit.
    let name = format!("{}.3dsx", "n".repeat(31));
    let fs = HostFs::new(&root).unwrap().with_path_units(70);
    let rig = rig_on(root, Arc::new(fs));
    let bytes = program(64);
    rig.body(&format!("{SITE}/{name}"), &bytes, None);
    rig.send(&format!("{SITE}/{name}"));
    assert_eq!(rig.failure(&name), None);
    assert_eq!(crate::card::read_capped(rig.fs.as_ref(), &format!("/3ds/{name}"), 0x4000).unwrap(), bytes);
}

#[test]
fn last_links_are_read_within_their_bound_and_after_a_stopped_save() {
    let rig = rig("planted");
    let file = rig.root.join(&LAST_LINKS_FILE[1..]);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "a\n".repeat(4 * MOST_LINKS_BODY)).unwrap();
    assert_eq!(rig.installer.last_links(), None, "larger than any list kept");
    std::fs::write(&file, b"\xff\xfe binary").unwrap();
    assert_eq!(rig.installer.last_links(), None);
    std::fs::write(&file, "a\n".repeat(MOST_LINKS_BODY / 2)).unwrap();
    std::fs::rename(&file, rig.root.join(&crate::card::aside_path(LAST_LINKS_FILE)[1..])).unwrap();
    let read = rig.installer.last_links().unwrap();
    assert_eq!(read.len(), MOST_LINKS_BODY);
    assert_eq!(rig.installer.check_links(&read).err().map(|fault| fault.failure), Some(Failure::TooManyLinks));
}
