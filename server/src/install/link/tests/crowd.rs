//! Links that take DSiWare past the HOME Menu's room.

use super::*;
use crate::platform::{Media, Title};
use crate::state::Outcome;

const FIRST: u64 = 0x0004_8004_0000_1000;
const WARNING: &str = "HOME Menu DSiWare 41 of 40";

fn dsiware(n: u64) -> u64 {
    FIRST + n
}

/// A console holding `count` DSiWare titles, links to new ones.
fn crowded(test: &str, count: u64, names: &[&str]) -> Rig {
    let rig = rig(test);
    for n in 0..count {
        rig.system.add_title(Title { id: dsiware(n), media: Some(Media::Nand), ..Title::default() });
    }
    for (at, name) in names.iter().enumerate() {
        rig.body(&format!("{SITE}/{name}"), &cia(dsiware(count + at as u64)), None);
    }
    rig
}

fn send_all(rig: &Rig, names: &[&str]) {
    rig.send(&names.iter().map(|name| format!("{SITE}/{name}")).collect::<Vec<_>>().join("\n"));
}

/// The log lines that speak of DSiWare.
fn told(rig: &Rig) -> Vec<String> {
    log_lines(&rig.state).into_iter().filter(|line| line.contains("DSiWare")).collect()
}

#[test]
fn a_link_that_takes_the_count_past_forty_installs_and_says_so() {
    let rig = crowded("past", 40, &["new.cia"]);
    send_all(&rig, &["new.cia"]);
    assert_eq!(rig.failure("new.cia"), None);
    assert_eq!(rig.installed().len(), 41, "it is installed all the same");
    let ended = rig.ended("new.cia");
    assert_eq!((ended.dsiware, ended.outcome()), (Some(41), Outcome::Warning));
    assert_eq!(told(&rig), [format!("INSTALL new.cia: {WARNING}")]);
}

#[test]
fn a_link_that_stays_within_forty_says_nothing() {
    let rig = crowded("within", 39, &["new.cia"]);
    send_all(&rig, &["new.cia"]);
    assert_eq!(rig.installed().len(), 40);
    let ended = rig.ended("new.cia");
    assert_eq!((ended.dsiware, ended.outcome()), (None, Outcome::Success));
    assert_eq!(told(&rig), Vec::<String>::new());
}

#[test]
fn a_new_version_of_a_held_title_a_game_and_a_program_take_no_place() {
    let rig = crowded("places", 40, &[]);
    rig.body(&format!("{SITE}/update.cia"), &cia(dsiware(3)), None);
    rig.body(&format!("{SITE}/game.cia"), &cia(TITLE), None);
    rig.body(&format!("{SITE}/tool.3dsx"), &program(64), None);
    rig.body(&format!("{SITE}/key.tik"), &ticket(dsiware(99)), None);
    send_all(&rig, &["update.cia", "game.cia", "tool.3dsx", "key.tik"]);
    for name in ["update.cia", "game.cia", "tool.3dsx", "key.tik"] {
        let ended = rig.ended(name);
        assert_eq!((ended.failure.is_none(), ended.dsiware), (true, None), "{name}");
    }
    assert_eq!(told(&rig), Vec::<String>::new());
}

#[test]
fn a_request_tells_the_first_install_past_forty_and_sums_up_the_later_ones() {
    let names = ["a.cia", "b.cia", "c.cia"];
    let rig = crowded("three", 39, &names);
    send_all(&rig, &names);
    let counts: Vec<Option<usize>> = names.iter().map(|name| rig.ended(name).dsiware).collect();
    assert_eq!(counts, [None, Some(41), None], "only the first install past 40 carries it");
    assert_eq!(told(&rig), [format!("INSTALL b.cia: {WARNING}"), "INSTALL 1 more title: DSiWare 42 of 40".to_string()]);
    let rig = crowded("three-over", 40, &names);
    send_all(&rig, &names);
    let counts: Vec<Option<usize>> = names.iter().map(|name| rig.ended(name).dsiware).collect();
    assert_eq!(counts, [Some(41), None, None]);
    assert_eq!(
        told(&rig),
        [format!("INSTALL a.cia: {WARNING}"), "INSTALL 2 more titles: DSiWare 43 of 40".to_string()]
    );
}

#[test]
fn another_request_tells_again() {
    let rig = crowded("again", 40, &["a.cia", "b.cia"]);
    send_all(&rig, &["a.cia"]);
    send_all(&rig, &["b.cia"]);
    assert_eq!((rig.ended("a.cia").dsiware, rig.ended("b.cia").dsiware), (Some(41), Some(42)));
    assert_eq!(told(&rig).len(), 2);
}

#[test]
fn an_install_from_the_files_tab_tells_nothing_as_its_question_told_it() {
    let rig = crowded("files", 40, &[]);
    std::fs::write(rig.root.join("new.cia"), cia(dsiware(40))).unwrap();
    rig.installer.install_file("/new.cia", "new.cia", false).unwrap();
    rig.settle();
    assert_eq!((rig.failure("new.cia"), rig.ended("new.cia").dsiware), (None, None));
    assert_eq!(rig.installed().len(), 41);
    assert_eq!(told(&rig), Vec::<String>::new());
}

fn seeded_cia(title: u64) -> Vec<u8> {
    let mut bytes = vec![0; 0x2600];
    bytes[..4].copy_from_slice(&0x2020u32.to_le_bytes());
    bytes[0x10..0x14].copy_from_slice(&0x200u32.to_le_bytes());
    bytes[0x18..0x20].copy_from_slice(&0x3C0u64.to_le_bytes());
    bytes[0x2040..0x2044].copy_from_slice(&0x10004u32.to_be_bytes());
    bytes[0x21CC..0x21D4].copy_from_slice(&title.to_be_bytes());
    bytes[0x2340..0x2344].copy_from_slice(b"NCCH");
    bytes[0x23CF] = 0x20;
    bytes
}

#[test]
fn a_seeded_link_installs_and_warns_while_files_tab_stays_silent() {
    let rig = rig("seeded");
    let package = seeded_cia(TITLE);
    rig.body(&format!("{SITE}/seeded.cia"), &package, None);
    send_all(&rig, &["seeded.cia"]);
    let ended = rig.ended("seeded.cia");
    assert_eq!((ended.failure.is_none(), ended.needs_seed, ended.outcome()), (true, true, Outcome::Warning));
    let lines: Vec<String> = log_lines(&rig.state).into_iter().filter(|line| line.contains("needs a seed")).collect();
    assert_eq!(lines, ["INSTALL seeded.cia: needs a seed to start"]);
    std::fs::write(rig.root.join("card.cia"), &package).unwrap();
    rig.installer.install_file("/card.cia", "card.cia", false).unwrap();
    rig.settle();
    let card = rig.ended("card.cia");
    assert_eq!((card.failure.is_none(), card.needs_seed, card.outcome()), (true, false, Outcome::Success));
    let lines: Vec<String> = log_lines(&rig.state)
        .into_iter()
        .filter(|line| line.contains("card.cia") && line.contains("needs a seed"))
        .collect();
    assert_eq!(lines, Vec::<String>::new());
}
