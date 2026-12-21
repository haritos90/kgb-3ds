//! The page's number marks follow the settings.

use lang::NumberFormat;
use server::config::Settings;
use server::host::HostSystem;

use crate::fixture::Fixture;

fn marks(settings: &Settings) -> String {
    let open = Settings { is_pin_enabled: false, ..*settings };
    let fixture = Fixture::configured(&open, HostSystem::default(), None);
    let text = fixture.call("GET", "/:api/info", &[], b"").text().to_string();
    let start = text.find("\"marks\":").unwrap();
    text[start..].split_once('}').unwrap().0.to_string()
}

#[test]
fn info_names_the_marks_the_settings_choose() {
    assert_eq!(marks(&Settings::default()), "\"marks\":{\"decimal\":\".\",\"group\":\",\"");
    let spaced = Settings { number_format: NumberFormat::SpaceComma, ..Settings::default() };
    assert_eq!(marks(&spaced), "\"marks\":{\"decimal\":\",\",\"group\":\"\u{a0}\"");
    let plain = Settings { number_format: NumberFormat::NoneComma, ..Settings::default() };
    assert_eq!(marks(&plain), "\"marks\":{\"decimal\":\",\",\"group\":\"\"");
}
