//! The pages' theme: the one setting the page changes.

use server::config::{Settings, Theme, WebTheme};
use server::host::HostSystem;

use crate::fixture::{Fixture, session_cookie, wrong_basic};

const RIGHT: (&str, &str) = ("Authorization", "Basic dXNlcjoxMjM0NTY=");
const HTML: (&str, &str) = ("Accept", "text/html");
const HOST: (&str, &str) = ("Host", "192.168.1.20");
const LIGHT: &str = "/:api/web_theme?value=light";

fn guarded() -> Fixture {
    Fixture::configured(&Settings::default(), HostSystem::default(), None)
}

fn light(settings: &Settings) -> Settings {
    Settings { web_theme: WebTheme::Theme(Theme::Light), ..*settings }
}

#[test]
fn the_page_changes_its_theme_and_nothing_else() {
    let fixture = guarded();
    let before = fixture.state.settings();
    let page_tag = fixture.call("GET", "/", &[RIGHT, HTML], b"").headers["etag"].clone();
    assert_eq!(fixture.call("POST", LIGHT, &[RIGHT], b"").status, 204);
    assert_eq!(fixture.state.settings(), light(&before));
    assert!(fixture.state.take_unsaved());
    // The theme in use again needs no save.
    assert_eq!(fixture.call("POST", LIGHT, &[RIGHT], b"").status, 204);
    assert!(!fixture.state.take_unsaved());
    let info = fixture.call("GET", "/:api/info", &[RIGHT], b"");
    assert!(info.text().contains("\"web_theme\":\"light\""), "{}", info.text());
    // The packed page stays; its script reads the setting.
    assert_eq!(fixture.call("GET", "/", &[RIGHT, HTML], b"").headers["etag"], page_tag);
    let others = "/:api/web_theme?value=dark&pin=off&web=off&debug=on&web_theme=light";
    assert_eq!(fixture.call("POST", others, &[RIGHT], b"").status, 204);
    assert_eq!(fixture.state.settings(), Settings { web_theme: WebTheme::Theme(Theme::Dark), ..before });
    assert_eq!(fixture.call("POST", "/:api/web_theme?value=browser", &[RIGHT], b"").status, 204);
    assert_eq!(fixture.state.settings(), before);
}

#[test]
fn a_page_kept_from_an_earlier_release_still_names_its_theme() {
    let fixture = guarded();
    assert_eq!(fixture.call("POST", "/:api/web_theme?value=hacker", &[RIGHT], b"").status, 204);
    assert_eq!(fixture.state.settings().web_theme, WebTheme::from_key("winamp").unwrap());
    let info = fixture.call("GET", "/:api/info", &[RIGHT], b"");
    assert!(info.text().contains("\"web_theme\":\"winamp\""), "{}", info.text());
}

#[test]
fn unknown_themes_and_other_settings_are_refused() {
    let fixture = guarded();
    let before = fixture.state.settings();
    let refused = ["value=sepia", "value=Light", "value=", "", "theme=light", "value=light%0Apin%3Doff", "value=pin"];
    for query in refused {
        let response = fixture.call("POST", &format!("/:api/web_theme?{query}"), &[RIGHT], b"");
        assert_eq!(response.status, 400, "{query}: {}", response.text());
        assert!(response.text().contains("\"error\""), "{query}");
    }
    assert_eq!(fixture.call("GET", LIGHT, &[RIGHT], b"").status, 405);
    assert_eq!(fixture.state.settings(), before);
    assert!(!fixture.state.take_unsaved());
}

#[test]
fn changing_the_theme_needs_the_pin_and_this_consoles_page() {
    let fixture = guarded();
    let before = fixture.state.settings();
    assert_eq!(fixture.call("POST", LIGHT, &[], b"").status, 401);
    assert_eq!(fixture.call("POST", LIGHT, &[("Authorization", &wrong_basic())], b"").status, 401);
    assert_eq!(fixture.call("POST", LIGHT, &[("Cookie", &session_cookie("stale"))], b"").status, 401);
    let other = [RIGHT, HOST, ("Origin", "https://some.example")];
    assert_eq!(fixture.call("POST", LIGHT, &other, b"").status, 403);
    let framed = [RIGHT, HOST, ("Sec-Fetch-Site", "cross-site"), ("Sec-Fetch-Mode", "no-cors")];
    assert_eq!(fixture.call("POST", LIGHT, &framed, b"").status, 403);
    assert_eq!(fixture.call("POST", LIGHT, &[RIGHT, ("Host", "some.example")], b"").status, 421);
    assert_eq!(fixture.state.settings(), before);
    let own = [RIGHT, HOST, ("Origin", "http://192.168.1.20"), ("Sec-Fetch-Site", "same-origin")];
    assert_eq!(fixture.call("POST", LIGHT, &own, b"").status, 204);
    assert_eq!(fixture.state.settings(), light(&before));
}

#[test]
fn the_pin_page_takes_the_theme_and_no_other_setting() {
    let fixture = guarded();
    let page = || {
        let response = fixture.call("GET", "/", &[HTML], b"");
        assert_eq!(response.status, 401);
        response.text().to_string()
    };
    assert!(page().contains("<html lang=\"en\" data-theme=\"\">"), "{}", page());
    fixture.state.edit_settings(|settings| settings.web_theme = WebTheme::Theme(Theme::Dark));
    let dark = page();
    assert!(dark.contains("<html lang=\"en\" data-theme=\"dark\">") && dark.contains("name=\"pin\""), "{dark}");
    assert!(!dark.contains("123456") && !dark.contains("<script"), "{dark}");
}
