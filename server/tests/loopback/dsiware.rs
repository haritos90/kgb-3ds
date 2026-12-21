//! Installs that ask nothing, told when they pass 40.

use server::config::Settings;
use server::host::{HostSystem, Site};
use server::platform::{Media, Title};

use crate::fixture::{Fixture, cia, wait_until};

const FIRST: u64 = 0x0004_8004_0000_1000;
const LINK: &str = "http://192.168.1.20/files/new.cia";
const TWO_NUMBERS: &str = r#""dsiware":{"installed":41,"limit":40}"#;

/// A console already holding `count` DSiWare titles.
fn holding(count: u64) -> Fixture {
    let system = HostSystem::default();
    for n in 0..count {
        system.add_title(Title { id: FIRST + n, media: Some(Media::Nand), ..Title::default() });
    }
    system.sites.serve(LINK, Site::Body { bytes: cia(FIRST + count, 0x400), length: None });
    Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, system, None)
}

fn recent(fixture: &Fixture) -> String {
    fixture.call("GET", "/:api/recent", &[], b"").text().to_string()
}

#[test]
fn a_direct_install_past_forty_answers_with_the_titles_held_and_the_limit() {
    let fixture = holding(40);
    let put = fixture.call("PUT", "/:api/install/new.cia", &[], &cia(FIRST + 40, 0x400));
    assert_eq!(put.status, 201, "{}", put.text());
    assert!(put.text().contains(TWO_NUMBERS), "{}", put.text());
    let rows = recent(&fixture);
    assert!(rows.contains(TWO_NUMBERS) && rows.contains(r#""state":"warning""#), "{rows}");
    assert!(rows.contains(r#""ok":true"#), "the install itself went through: {rows}");
}

#[test]
fn a_direct_install_within_forty_answers_as_before() {
    let fixture = holding(39);
    let put = fixture.call("PUT", "/:api/install/new.cia", &[], &cia(FIRST + 39, 0x400));
    assert_eq!(put.status, 201, "{}", put.text());
    assert!(!put.text().contains("dsiware"), "{}", put.text());
    let rows = recent(&fixture);
    assert!(!rows.contains("dsiware") && rows.contains(r#""state":"done""#), "{rows}");
}

#[test]
fn a_link_install_past_forty_tells_the_log_and_the_finished_row() {
    let fixture = holding(40);
    let queued = fixture.call("POST", "/:api/install", &[("Content-Type", "text/plain")], LINK.as_bytes());
    assert_eq!(queued.status, 202, "{}", queued.text());
    wait_until(|| fixture.state.installs_ok() == 1 && !fixture.state.is_installing());
    let rows = recent(&fixture);
    assert!(rows.contains(TWO_NUMBERS) && rows.contains(r#""state":"warning""#), "{rows}");
    assert!(rows.contains("DSiWare 41 of 40"), "{rows}");
    let told: Vec<String> = fixture.logged().into_iter().filter(|line| line.contains("DSiWare")).collect();
    assert_eq!(told, ["INSTALL new.cia: HOME Menu DSiWare 41 of 40"]);
}

#[test]
fn a_package_the_page_names_on_the_card_tells_as_a_link_does() {
    let fixture = holding(40);
    std::fs::write(fixture.root.join("new.cia"), cia(FIRST + 40, 0x400)).unwrap();
    let queued = fixture.call("POST", "/:api/install?path=/new.cia", &[], b"");
    assert_eq!(queued.status, 202, "{}", queued.text());
    wait_until(|| fixture.state.installs_ok() == 1 && !fixture.state.is_installing());
    assert!(recent(&fixture).contains(TWO_NUMBERS), "{}", recent(&fixture));
}
