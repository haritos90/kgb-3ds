//! The page's date and time patterns follow the settings.

use server::config::Settings;
use server::host::HostSystem;
use server::time::{DateFormat, TimeFormat};

use crate::fixture::Fixture;

fn formats(settings: &Settings) -> String {
    let open = Settings { is_pin_enabled: false, ..*settings };
    let fixture = Fixture::configured(&open, HostSystem::default(), None);
    let text = fixture.call("GET", "/:api/info", &[], b"").text().to_string();
    let start = text.find("\"date\":\"").unwrap();
    text[start..].split_once(",\"web_theme\"").unwrap().0.to_string()
}

#[test]
fn info_names_the_patterns_the_settings_choose() {
    assert_eq!(formats(&Settings::default()), "\"date\":\"MM/DD/YYYY\",\"time\":\"HH:MM\"");
    let chosen =
        Settings { date: DateFormat::DayMonthNameYear, time: TimeFormat::TwelveHourSeconds, ..Settings::default() };
    assert_eq!(formats(&chosen), "\"date\":\"DD MMM YYYY\",\"time\":\"h:MM:SS AM\"");
}
