//! A row is marked exactly when its file is refused.

use std::fs;

use server::storage::Storage;

use super::{NEIGHBOURS, SHORT, TEXT, TWL_NEIGHBOURS, TWL_UNIQUE, UNIQUE, console, row};
use crate::fixture::{Fixture, nand_root};
use crate::nand::call;

/// More files in CTR NAND, and whether each is refused.
const FILES: &[(&str, bool)] = &[
    ("rw/sys/.SecureInfo_A.kgb-old", true),
    ("rw/sys/SecureInfo_B.part", true),
    ("rw/sys/SECURE~4", true),
    ("rw/sys/notes~1.txt", true),
    ("rw/sys/backup~2", true),
    ("rw/sys/SECRET~1.TXT", true),
    ("data/other/ticket.db", true),
    ("data/other/notes~1.txt", true),
    ("data/other/notes.txt", false),
    ("rw/sys/notes.part", false),
    ("rw/sys/rand_seed", false),
    ("data/notes~final-version.txt", false),
    ("data/backup~2026-12-03.bin", false),
    ("rw/sys/SECURE~1.HUB3", false),
    ("rw/sys/SECUREIN", true),
    ("rw/sys/LOCALFRI.PAR", true),
    ("private/MOVABLES.HUB", true),
    ("dbs/TICKETDB.PAR", true),
    ("rw/sys/SECUREI", false),
    ("dbs/tmp_t.db", true),
    ("dbs/TMP_TDB.PAR", true),
    ("dbs/tmp_i.db", false),
    ("dbs/import.db", false),
    ("dbs/certs.db", false),
];

/// More files in TWL NAND, and whether each is refused.
const TWL_FILES: &[(&str, bool)] = &[
    ("sys/log/inspect.log", true),
    ("sys/log/product.log", true),
    ("sys/log/.product.log.kgb-old", true),
    ("sys/log/INSPECTL.PAR", true),
    ("sys/log/other.log", false),
    ("shared1/SecureInfo_A", true),
    ("sys/.HWINFO_S.dat.kgb-old", true),
    ("sys/HWINFO_N.dat.part", true),
    ("shared1/.TWLCFG0.dat.kgb-old", true),
    ("shared1/TWLCFG1D.HUB", true),
    ("shared1/TWLCFG~1.DAT", true),
    ("sys/.dev.kp.kgb-old", true),
    ("sys/DEVKP.PAR", true),
    ("sys/DEV(2).KP", true),
    ("sys/HWINFO_X.dat", false),
    ("shared1/TWLCFG2.dat", false),
    ("sys/dev.kpx", false),
    ("shared1/other.dat", false),
];

/// `path` with every byte but letters, digits and `/._-~` escaped.
fn escaped(path: &str) -> String {
    let kept = |byte: u8| byte.is_ascii_alphanumeric() || b"/._-~".contains(&byte);
    let byte = |byte: u8| if kept(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") };
    path.bytes().map(byte).collect()
}

/// Whether each of `files` is marked and refused as stated.
fn marked_as_refused(fixture: &Fixture, storage: Storage, files: impl Iterator<Item = (&'static str, bool)>) {
    let shared = if storage == Storage::CtrNand { "!ctrnand" } else { "!twlnand" };
    for (file, expected) in files {
        let (folder, name) = file.rsplit_once('/').unwrap();
        let rows = call(fixture, "GET", &format!("/:api/ls?path=/{shared}/{}", escaped(folder)), &[], b"");
        let is_marked = row(rows.text(), name).contains("\"unreadable\":true");
        let answer = call(fixture, "GET", &format!("/{shared}/{}", escaped(file)), &[], b"");
        let is_refused = answer.status == 403 && answer.text() == TEXT;
        assert_eq!((is_marked, is_refused), (expected, expected), "{shared}/{file}: {}", answer.status);
    }
}

#[test]
fn a_row_is_marked_exactly_when_its_file_is_refused() {
    let fixture = console();
    for (storage, files) in [(Storage::CtrNand, FILES), (Storage::TwlNand, TWL_FILES)] {
        let root = nand_root(&fixture.root, storage);
        for (file, _) in files {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            fs::write(root.join(file), b"made-up neighbour").unwrap();
        }
    }
    let listed = UNIQUE.iter().chain(&SHORT).map(|file| (*file, true));
    let asked = listed.chain(NEIGHBOURS.iter().map(|file| (*file, false))).chain(FILES.iter().copied());
    marked_as_refused(&fixture, Storage::CtrNand, asked);
    let twl_listed = UNIQUE.iter().chain(&TWL_UNIQUE).chain(&SHORT).map(|file| (*file, true));
    let twl_asked = twl_listed.chain(NEIGHBOURS.iter().chain(&TWL_NEIGHBOURS).map(|file| (*file, false)));
    marked_as_refused(&fixture, Storage::TwlNand, twl_asked.chain(TWL_FILES.iter().copied()));
}
