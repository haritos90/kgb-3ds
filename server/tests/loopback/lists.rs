//! What the page's lists show: regions, other devices' work.

use std::sync::Arc;
use std::time::{Duration, Instant};

use server::platform::{Media, Named, Starts, Title};
use server::state::{Job, Kind, Subject};

use crate::fixture::Fixture;

#[test]
fn titles_name_their_region_from_the_icon_else_the_product_code() {
    let fixture = Fixture::new();
    let named = Named { region: 0x0C, ..Named::default() };
    let europe =
        Title { id: 0x0004_0000_0012_3400, media: Some(Media::Sd), named: Some(Arc::new(named)), ..Title::default() };
    let coded =
        Title { id: 0x0004_0000_0045_6700, media: Some(Media::Sd), product: "CTR-P-ABCE".into(), ..Title::default() };
    let open = Title { id: 0x0004_0000_0078_9A00, media: Some(Media::Sd), ..Title::default() };
    for title in [europe, coded, open] {
        fixture.system.add_title(title);
    }
    let text = fixture.call("GET", "/:api/titles", &[], b"").text().to_string();
    assert!(text.contains("\"id\":\"0004000000123400\"") && text.contains("\"region\":\"EUR\""), "{text}");
    assert!(text.contains("\"product\":\"CTR-P-ABCE\",\"name\":\"\",\"region\":\"USA\""), "{text}");
    assert!(text.contains("\"name\":\"\",\"region\":null"), "{text}");
}

#[test]
fn a_forwarder_names_its_game_and_the_folder_list_counts_icons() {
    let fixture = Fixture::new();
    let starts = |path: &str, is_there| Some(Arc::new(Starts { path: path.into(), is_there, ..Starts::default() }));
    let racer = Title {
        id: 0x0004_0000_0FF4_0100,
        media: Some(Media::Sd),
        starts: starts("/roms/nds/Star Racer.nds", Some(true)),
        ..Title::default()
    };
    let puzzle = Title {
        id: 0x0004_8004_4B5A_5A41,
        media: Some(Media::Nand),
        starts: starts("/roms/nds/more/Puzzle Town.nds", Some(false)),
        ..Title::default()
    };
    let vb = Title {
        id: 0x0004_0000_0931_0200,
        media: Some(Media::Sd),
        starts: Some(Arc::new(Starts {
            path: String::new(),
            runner: server::platform::Runner::RedViper,
            ..Starts::default()
        })),
        ..Title::default()
    };
    [racer, puzzle, vb].into_iter().for_each(|title| fixture.system.add_title(title));
    let text = fixture.call("GET", "/:api/titles", &[], b"").text().to_string();
    assert!(text.contains("\"starts\":\"/roms/nds/Star Racer.nds\",\"game_missing\":false"), "{text}");
    assert!(text.contains("\"starts\":\"/roms/nds/more/Puzzle Town.nds\",\"game_missing\":true"), "{text}");
    assert!(!text.contains("\"starts\":\"\""), "{text}");
    fixture.call("MKCOL", "/roms", &[], b"");
    fixture.call("MKCOL", "/roms/nds", &[], b"");
    fixture.call("PUT", "/roms/nds/Star%20Racer.nds", &[], b"game");
    fixture.call("PUT", "/roms/nds/Other.nds", &[], b"game");
    let root = fixture.call("GET", "/:api/ls?path=%2F", &[], b"").text().to_string();
    let games = fixture.call("GET", "/:api/ls?path=%2Froms%2Fnds", &[], b"").text().to_string();
    let entry =
        |list: &str, name: &str| list.split('{').find(|part| part.contains(name)).unwrap_or_default().to_string();
    assert!(entry(&root, "\"roms\"").contains("\"icons\":2"), "{root}");
    assert!(entry(&games, "Star Racer.nds").contains("\"icons\":1"), "{games}");
    assert!(!entry(&games, "Other.nds").contains("icons"), "{games}");
}

#[test]
fn another_devices_transfer_names_the_device() {
    let fixture = Fixture::new();
    let phone = "192.168.1.20".parse().unwrap();
    fixture.state.seen(phone);
    let job = || Job::new(Kind::Upload, Subject::Path("/a.bin".into()));
    let theirs = fixture.state.begin_from(phone, job(), 10, 0);
    let ours = fixture.state.begin_from("127.0.0.1".parse().unwrap(), job(), 10, 0);
    let text = fixture.call("GET", "/:api/transfers", &[], b"").text().to_string();
    assert!(text.contains("\"device\":\"192.168.1.20\"") && text.contains("\"device\":null"), "{text}");
    assert!(fixture.state.names_due(Instant::now(), Duration::ZERO, 1).contains(&"192.168.1.20".parse().unwrap()));
    assert!(fixture.state.name_device("192.168.1.20".parse().unwrap(), "Spare-Phone".into()));
    assert!(fixture.call("GET", "/:api/transfers", &[], b"").text().contains("\"device\":\"Spare-Phone\""));
    drop((theirs, ours));
}
