//! What ends NAND sign-ins ends every NAND download too.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use server::config::Settings;
use server::storage::Storage;

use crate::fixture::{Fixture, nand_root};
use crate::nand::{NAND_BASIC, console, open};

/// More than any socket buffer holds.
const BIG: u64 = 32 * 1024 * 1024;
/// Keeps a download out of the job list.
const UNLISTED: &str = "X-Unlisted: 1\r\n";

/// What of `path` arrives when `end` comes as it starts.
fn arrived(settings: &Settings, path: &str, header: &str, end: Move) -> u64 {
    let fixture = console(settings);
    for folder in [nand_root(&fixture.root, Storage::CtrNand), fixture.root.clone()] {
        fs::File::create(folder.join("big.bin")).unwrap().set_len(BIG).unwrap();
    }
    let mut client = TcpStream::connect(("127.0.0.1", fixture.server.port())).unwrap();
    client.set_read_timeout(Some(Duration::from_mins(1))).unwrap();
    let (name, value) = NAND_BASIC;
    write!(client, "GET {path} HTTP/1.1\r\nHost: localhost\r\n{name}: {value}\r\n{header}\r\n").unwrap();
    let mut buffer = vec![0; 1 << 16];
    let begun = client.read(&mut buffer).unwrap();
    assert!(buffer.starts_with(b"HTTP/1.1 200"), "{}", String::from_utf8_lossy(&buffer[..begun]));
    end(&fixture);
    let mut got = begun as u64;
    while got < BIG {
        match client.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => got += read as u64,
        }
    }
    got
}

/// What someone at the console switches or presses.
type Move = fn(&Fixture);

fn edit(fixture: &Fixture, edit: impl FnOnce(&mut Settings)) {
    fixture.state.edit_settings(edit);
}

#[test]
fn every_move_that_ends_nand_sign_ins_cuts_listed_and_unlisted_downloads() {
    let moves: [(&str, Move); 5] = [
        ("NAND access off", |fixture| edit(fixture, |settings| settings.is_nand_on = false)),
        ("debug options off", |fixture| edit(fixture, |settings| settings.is_debug = false)),
        ("page PIN on", |fixture| edit(fixture, |settings| settings.is_pin_enabled = true)),
        ("page PIN on and off", |fixture| {
            edit(fixture, |settings| settings.is_pin_enabled = true);
            edit(fixture, |settings| settings.is_pin_enabled = false);
        }),
        ("Sign out all browsers", |fixture| _ = fixture.state.sign_out_all()),
    ];
    for (name, end) in moves {
        for header in ["", UNLISTED] {
            let got = arrived(&open(), "/!ctrnand/big.bin", header, end);
            assert!(got < BIG, "{name}, {header:?}: the whole file came");
        }
    }
}

#[test]
fn a_card_download_outlives_the_nand_sign_ins() {
    let got = arrived(&open(), "/big.bin", "", |fixture| _ = fixture.state.sign_out_all());
    assert!(got >= BIG, "{got}");
}
