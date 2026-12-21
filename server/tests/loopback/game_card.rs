//! The game card over the network: read-only while inserted.

use std::fs;
use std::sync::Arc;

use server::host::HostFs;
use server::platform::Fs;
use server::storage::{GameCard, Storage};

use crate::fixture::{Ask, Fixture, ask, nand_root};

const SAVE: &[u8] = b"save bytes";
const SAVE_PATH: &str = "/!card/Save%20data/00000001.sav";

/// A server with a card, its parts on the host.
fn inserted() -> Fixture {
    let fixture = Fixture::new();
    fs::write(fixture.root.join("a.txt"), b"sd").unwrap();
    let card = nand_root(&fixture.root, Storage::GameCard);
    fs::create_dir_all(card.join("save")).unwrap();
    fs::create_dir_all(card.join("romfs/sound")).unwrap();
    fs::write(card.join("save/00000001.sav"), SAVE).unwrap();
    fs::write(card.join("romfs/sound/bgm.bcstm"), b"music").unwrap();
    let part = |name: &str| -> Arc<dyn Fs> { Arc::new(HostFs::new(card.join(name)).unwrap()) };
    fixture.slot.set(Some(Arc::new(GameCard::new(Some(part("save")), Some(part("romfs"))))));
    fixture
}

#[test]
fn the_game_card_is_listed_and_read_only_while_inserted() {
    let fixture = inserted();
    let root = fixture.call("GET", "/:api/ls?path=/", &[], b"").text().to_string();
    assert!(root.contains("{\"name\":\"!card\",\"dir\":true,\"read_only\":true}"), "{root}");
    let top = fixture.call("GET", "/:api/ls?path=/!card", &[], b"");
    assert!(top.text().starts_with("{\"path\":\"/!card\",\"read_only\":true,"), "{}", top.text());
    assert!(top.text().contains("\"name\":\"RomFS\"") && top.text().contains("\"name\":\"Save data\""));
    let save = fixture.call("GET", SAVE_PATH, &[], b"");
    assert_eq!((save.status, save.body.as_slice()), (200, SAVE));
    let part = fixture.call("GET", "/!card/RomFS/sound/bgm.bcstm", &[("Range", "bytes=2-")], b"");
    assert_eq!((part.status, part.text()), (206, "sic"));
    let found = fixture.call("PROPFIND", "/!card/", &[("Depth", "1")], b"");
    assert!(found.status == 207 && found.text().contains("<D:href>/!card/RomFS/</D:href>"), "{}", found.text());
    let walk = fixture.call("GET", "/:api/tree?path=/", &[], b"").text().to_string();
    assert!(walk.contains("{\"path\":\"/!card\",\"dir\":true}") && !walk.contains("bgm"), "{walk}");
    let inside = fixture.call("GET", "/:api/tree?path=/!card", &[], b"").text().to_string();
    assert!(inside.contains("{\"path\":\"/!card/RomFS/sound/bgm.bcstm\",\"size\":5}"), "{inside}");
    fixture.slot.set(None);
    let root = fixture.call("GET", "/:api/ls?path=/", &[], b"").text().to_string();
    assert!(!root.contains("!card"), "{root}");
    assert_eq!(fixture.call("GET", SAVE_PATH, &[], b"").status, 404);
    assert_eq!(fixture.call("GET", "/:api/ls?path=/!card", &[], b"").status, 404);
}

#[test]
fn every_change_on_the_game_card_is_refused_and_copies_come_out() {
    let fixture = inserted();
    let into = [("Destination", "/!card/RomFS/a.txt")];
    let out = [("Destination", "/moved.sav")];
    let asks = [
        ask("PUT", SAVE_PATH, &[], b"overwritten"),
        ask("PUT", "/!card/RomFS/new.bin", &[], b"new"),
        ask("DELETE", SAVE_PATH, &[], b""),
        ask("DELETE", "/!card", &[], b""),
        ask("MKCOL", "/!card/RomFS/made", &[], b""),
        ask("MOVE", "/a.txt", &into, b""),
        ask("COPY", "/a.txt", &into, b""),
        ask("MOVE", SAVE_PATH, &out, b""),
        ask("PROPPATCH", SAVE_PATH, &[], b""),
        ask("LOCK", SAVE_PATH, &[], b""),
        ask("DELETE", "/:api/part?path=/!card/RomFS/x", &[], b""),
        ask("POST", "/:api/extract?path=/!card/Save%20data/00000001.sav", &[], b""),
    ];
    for Ask { method, path, headers, body } in asks {
        let answer = fixture.call(method, path, headers, body);
        assert_eq!(answer.status, 403, "{method} {path}: {}", answer.text());
        let expected = if path.starts_with("/:api/") {
            "{\"code\":\"game_card_read_only\",\"error\":\"the game card is read-only\",\"fix\":\"Choose another place\"}"
        } else {
            "the game card is read-only, choose another place"
        };
        assert_eq!(answer.text(), expected, "{method} {path}");
    }
    let copied = fixture.call("COPY", SAVE_PATH, &[("Destination", "/backup.sav")], b"");
    assert_eq!(copied.status, 201, "{}", copied.text());
    assert_eq!(fs::read(fixture.root.join("backup.sav")).unwrap(), SAVE);
    let card = nand_root(&fixture.root, Storage::GameCard);
    assert_eq!(fs::read(card.join("save/00000001.sav")).unwrap(), SAVE);
    assert!(!card.join("romfs/a.txt").exists() && !card.join("romfs/made").exists());
    assert!(fixture.root.join("a.txt").exists() && !fixture.root.join("moved.sav").exists());
}
