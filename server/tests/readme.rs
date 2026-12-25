//! README.md tells how to sign in as the console does.

#![expect(clippy::expect_used, reason = "a failure here fails the test")]

use lang::{Label, Language};

const README: &str = include_str!("../../README.md");
const SECTION: &str = "\n## Connect\n";
const NEXT_SECTION: &str = "\n## ";

/// The section that tells how to connect.
fn connecting() -> &'static str {
    let (_, rest) = README.split_once(SECTION).expect("the section is there");
    rest.split_once(NEXT_SECTION).map_or(rest, |(section, _)| section)
}

#[test]
fn programs_are_told_of_the_app_password_and_where_it_is() {
    let text = |label| Language::DEFAULT.text(label);
    for named in [
        format!("`Settings → {}`", text(Label::SettingAppPassword)),
        format!("`{}`", text(Label::SettingNewAppPassword)),
        format!("`Settings → {}`", text(Label::SettingQrLife)),
    ] {
        assert!(connecting().contains(&named), "{named}");
    }
}

#[test]
fn the_choice_of_updates_is_named_on_its_own_page() {
    let [system, page, choice] =
        [Label::HeadSystem, Label::HeadUpdates, Label::SettingAppCheck].map(|label| Language::DEFAULT.text(label));
    let named = format!("`{system} → {page} → {choice}`");
    assert!(README.contains(&named), "{named}");
}

#[test]
fn no_program_is_told_to_send_the_pin() {
    let password = Language::DEFAULT.text(Label::SettingAppPassword).to_lowercase();
    let ways: Vec<&str> =
        connecting().lines().filter(|line| line.contains("WebDAV") || line.contains("dav://")).collect();
    assert_eq!(ways.len(), 3, "{ways:#?}");
    for way in ways {
        assert!(way.contains(&password) && !way.contains("PIN"), "{way}");
    }
}
