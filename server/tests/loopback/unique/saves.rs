//! The system saves are never sent; their folders still list.

use std::fs;

use server::storage::Storage;

use super::{JSON, TEXT, bytes_of, console, refused, row, shows_bytes};
use crate::fixture::nand_root;
use crate::nand::call;

/// A made-up ID0 folder.
const ID0: &str = "0123456789abcdef0123456789abcdef";
/// Saves inside `sysdata`, each in its folder.
const SAVES: [&str; 3] = ["00010017/00000000", "00010032/00000000", "0001000f/00000000"];

#[test]
fn every_system_save_is_refused_and_marked_while_its_folders_list() {
    let fixture = console();
    let ctr = nand_root(&fixture.root, Storage::CtrNand);
    let extdata = format!("data/{ID0}/extdata/00048000/f000000b/00000001");
    for file in SAVES.iter().map(|save| format!("data/{ID0}/sysdata/{save}")).chain([extdata.clone()]) {
        fs::create_dir_all(ctr.join(&file).parent().unwrap()).unwrap();
        fs::write(ctr.join(&file), bytes_of(&file)).unwrap();
    }
    for save in SAVES {
        let path = format!("/!ctrnand/data/{ID0}/sysdata/{save}");
        let asks = [
            ("GET", path.clone(), vec![], TEXT),
            ("GET", path.clone(), vec![("Range", "bytes=0-3")], TEXT),
            ("GET", format!("/:api/hash?path={path}"), vec![], JSON),
            ("COPY", path.clone(), vec![("Destination", "/away")], TEXT),
            ("POST", format!("/:api/install?path={path}"), vec![], JSON),
        ];
        for (method, asked, headers, expected) in asks {
            refused(&call(&fixture, method, &asked, &headers, b""), expected, &format!("{method} {asked}"));
        }
        let (folder, name) = path.rsplit_once('/').unwrap();
        let listed = call(&fixture, "GET", &format!("/:api/ls?path={folder}"), &[], b"");
        assert!(row(listed.text(), name).contains("\"unreadable\":true"), "{}", listed.text());
    }
    let saves = call(&fixture, "GET", &format!("/:api/ls?path=/!ctrnand/data/{ID0}/sysdata"), &[], b"");
    assert!(saves.status == 200 && row(saves.text(), "00010017").contains("\"dir\":true"), "{}", saves.text());
    assert!(!saves.text().contains("\"unreadable\":true") && !shows_bytes(&saves));
    let beside = call(&fixture, "GET", &format!("/!ctrnand/{extdata}"), &[], b"");
    assert_eq!((beside.status, beside.body), (200, bytes_of(&extdata)));
    assert!(!fixture.root.join("away").exists());
}
