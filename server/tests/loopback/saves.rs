//! Save data over the network: read-only, backed up on request.

use std::fs;
use std::path::PathBuf;

use server::card::dirs;
use server::config::Settings;
use server::host::HostSystem;
use server::platform::{Media, Title};

use crate::fixture::Fixture;

const GAME: u64 = 0x0004_0000_0012_6300;

/// A console whose one game keeps `save.bin`.
fn console(name: &str) -> HostSystem {
    let saves = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/loopback-saves").join(name);
    let _ = fs::remove_dir_all(&saves);
    fs::create_dir_all(saves.join("0004000000126300")).unwrap();
    fs::write(saves.join("0004000000126300/save.bin"), b"save").unwrap();
    let mut system = HostSystem::default();
    system.saves = Some(saves);
    system.add_title(Title { id: GAME, media: Some(Media::Sd), name: "Skyglider Resort".into(), ..Title::default() });
    system
}

#[test]
fn saves_are_shared_read_only_and_backed_up_on_request() {
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let fixture = Fixture::configured(&quiet, console("web"), None);
    let listed = fixture.call("GET", "/:api/ls?path=/!saves", &[], b"");
    assert!(listed.text().starts_with("{\"path\":\"/!saves\",\"read_only\":true,"), "{}", listed.text());
    assert!(listed.text().contains("\"name\":\"Skyglider Resort\""), "{}", listed.text());
    let timeless = fixture.call("PROPFIND", "/!saves", &[("Depth", "0")], b"");
    assert!(timeless.status == 207 && !timeless.text().contains("getlastmodified"), "{}", timeless.text());
    assert_eq!(fixture.call("GET", "/!saves/Skyglider%20Resort/save.bin", &[], b"").text(), "save");
    assert_eq!(fixture.call("PUT", "/!saves/Skyglider%20Resort/save.bin", &[], b"edit").status, 403);
    assert_eq!(fixture.call("DELETE", "/!saves/Skyglider%20Resort/save.bin", &[], b"").status, 403);
    assert!(fixture.call("GET", "/:api/titles", &[], b"").text().contains("\"save\":true"));
    assert_eq!(fixture.call("POST", "/:api/backup?id=0004000000055D00", &[], b"").status, 404);
    assert_eq!(fixture.call("POST", "/:api/backup?id=0004000000126300", &[], b"").status, 204);
    let kept = fixture.root.join(dirs::SAVES.trim_start_matches('/')).join("3ds/0004000000126300 Skyglider Resort");
    let made: Vec<PathBuf> = fs::read_dir(&kept).unwrap().map(|entry| entry.unwrap().path()).collect();
    assert_eq!(made.len(), 1, "{made:?}");
    assert_eq!(fs::read(made[0].join("save/save.bin")).unwrap(), b"save");
    assert!(made[0].join("backup.ini").is_file());
    let stamp = made[0].file_name().unwrap().to_str().unwrap().to_string();
    let folder = format!("{}/3ds/0004000000126300%20Skyglider%20Resort/{stamp}/", dirs::SAVES);
    assert_eq!(fixture.call("PROPFIND", &folder, &[("Depth", "1")], b"").status, 207);
}
