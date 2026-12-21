//! Moved or copied within NAND, files stay unread.

use std::fs;

use server::files::{Job, begin, run, run_as};
use server::platform::Fs;
use server::state::Reach;
use server::storage::{OnClash, Storage};

use super::{TEXT, TWL_UNIQUE, UNIQUE, bytes_of, console, refused, row};
use crate::fixture::{Fixture, nand_root};
use crate::nand::call;

/// The name of `file`, its last part.
fn name_of(file: &str) -> &str {
    file.rsplit('/').next().unwrap()
}

/// Each of `held` refused and marked at `folder` of `area`.
fn refused_in(fixture: &Fixture, area: &str, folder: &str, held: &[&str]) {
    let listed = call(fixture, "GET", &format!("/:api/ls?path=/{area}/{folder}"), &[], b"");
    for file in held {
        let path = format!("/{area}/{folder}/{}", name_of(file));
        refused(&call(fixture, "GET", &path, &[], b""), TEXT, &path);
        assert!(row(listed.text(), name_of(file)).contains("\"unreadable\":true"), "{path}");
    }
}

/// The files of `UNIQUE` or `TWL_UNIQUE` that lie in `folder`.
fn held_in(files: &[&'static str], folder: &str) -> Vec<&'static str> {
    files.iter().copied().filter(|file| file.starts_with(folder)).collect()
}

#[test]
fn a_folder_renamed_on_the_console_keeps_its_files_refused() {
    let fixture = console();
    let own = fixture.storages.with_nand_writes();
    own.rename("/:ctrnand/rw/sys", "/:ctrnand/rw/sys-before").unwrap();
    refused_in(&fixture, "!ctrnand", "rw/sys-before", &held_in(&UNIQUE, "rw/sys/"));
    own.rename("/:twlnand/sys", "/:twlnand/sys-before").unwrap();
    own.rename("/:twlnand/shared1", "/:twlnand/shared1-before").unwrap();
    refused_in(&fixture, "!twlnand", "sys-before", &held_in(&TWL_UNIQUE, "sys/"));
    refused_in(&fixture, "!twlnand", "shared1-before", &held_in(&TWL_UNIQUE, "shared1/"));
}

#[test]
fn files_copied_inside_nand_on_the_console_stay_refused() {
    let fixture = console();
    let own = fixture.storages.with_nand_writes();
    fs::create_dir_all(nand_root(&fixture.root, Storage::CtrNand).join("data/kept/deep")).unwrap();
    let sources =
        ["/:ctrnand/rw/sys".to_string(), "/:ctrnand/private/movable.sed".into(), "/:ctrnand/dbs/ticket.db".into()];
    run(&own, &fixture.state, Job::Copy, &sources, "/:ctrnand/data/kept/deep", Reach::Console);
    run(&own, &fixture.state, Job::Copy, &["/:ctrnand/ro/sys".into()], "/:ctrnand/data/kept", Reach::Console);
    refused_in(&fixture, "!ctrnand", "data/kept/deep/sys", &held_in(&UNIQUE, "rw/sys/"));
    for file in ["deep/movable.sed", "deep/ticket.db", "sys/HWCAL0.dat", "sys/HWCAL1.dat"] {
        let path = format!("/!ctrnand/data/kept/{file}");
        refused(&call(&fixture, "GET", &path, &[], b""), TEXT, &path);
    }
    // Copied beside itself, a file takes a number.
    let beside = ["/:ctrnand/rw/sys/SecureInfo_A".to_string(), "/:ctrnand/private/movable.sed".into()];
    for source in &beside {
        let one = [source.clone()];
        let target = &source[..source.rfind('/').unwrap()];
        run_as(
            begin(&fixture.state, Job::Copy, &one, Reach::Console),
            &own,
            &fixture.state,
            Job::Copy,
            &one,
            target,
            OnClash::Rename,
        );
    }
    for file in ["rw/sys/SecureInfo_A (2)", "private/movable (2).sed"] {
        assert!(nand_root(&fixture.root, Storage::CtrNand).join(file).exists(), "{file}");
        let path = format!("/!ctrnand/{}", file.replace(' ', "%20"));
        refused(&call(&fixture, "GET", &path, &[], b""), TEXT, &path);
    }
}

#[test]
fn any_file_of_those_names_in_ctr_nand_is_refused() {
    let fixture = console();
    let ctr = nand_root(&fixture.root, Storage::CtrNand);
    fs::create_dir_all(ctr.join("data/other")).unwrap();
    for name in ["ticket.db", "secureinfo_a", "HWCAL0.DAT", "dev.kp", "twlcfg0.dat", "HWINFO_S.DAT", "hwinfo_n.dat"] {
        fs::write(ctr.join("data/other").join(name), b"made-up bytes of another file").unwrap();
        let path = format!("/!ctrnand/data/other/{name}");
        refused(&call(&fixture, "GET", &path, &[], b""), TEXT, &path);
    }
    fs::write(ctr.join("SecureInfo_B"), b"made-up bytes at the top").unwrap();
    refused(&call(&fixture, "GET", "/!ctrnand/SecureInfo_B", &[], b""), TEXT, "/!ctrnand/SecureInfo_B");
}

/// The guard knows names, not contents: renamed, a file reads.
#[test]
fn a_file_renamed_on_the_console_is_read_under_its_new_name() {
    let fixture = console();
    fixture.storages.with_nand_writes().rename("/:ctrnand/rw/sys/SecureInfo_A", "/:ctrnand/rw/sys/old.bin").unwrap();
    let answer = call(&fixture, "GET", "/!ctrnand/rw/sys/old.bin", &[], b"");
    assert_eq!((answer.status, answer.body), (200, bytes_of("rw/sys/SecureInfo_A")));
}

#[test]
fn a_copy_in_twl_nand_is_refused_like_one_in_ctr_nand() {
    let fixture = console();
    let own = fixture.storages.with_nand_writes();
    run(&own, &fixture.state, Job::Copy, &["/:ctrnand/rw/sys/SecureInfo_A".into()], "/:twlnand", Reach::Console);
    assert!(nand_root(&fixture.root, Storage::TwlNand).join("SecureInfo_A").exists());
    let copies = UNIQUE.iter().map(|file| format!("/!twlnand/{file}"));
    for path in copies.chain(["/!twlnand/SecureInfo_A".to_string()]) {
        refused(&call(&fixture, "GET", &path, &[], b""), TEXT, &path);
    }
    let neighbour = call(&fixture, "GET", "/!twlnand/rw/sys/notes.dat", &[], b"");
    assert_eq!((neighbour.status, neighbour.body), (200, bytes_of("rw/sys/notes.dat")));
}

#[test]
fn a_dsi_file_renamed_on_the_console_is_read_under_its_new_name() {
    let fixture = console();
    fixture.storages.with_nand_writes().rename("/:twlnand/sys/HWINFO_N.dat", "/:twlnand/sys/old.bin").unwrap();
    let answer = call(&fixture, "GET", "/!twlnand/sys/old.bin", &[], b"");
    assert_eq!((answer.status, answer.body), (200, bytes_of("sys/HWINFO_N.dat")));
}

#[test]
fn dsi_files_copied_inside_nand_on_the_console_stay_refused() {
    let fixture = console();
    let own = fixture.storages.with_nand_writes();
    fs::create_dir_all(nand_root(&fixture.root, Storage::CtrNand).join("data/kept")).unwrap();
    let folders = ["/:twlnand/sys".to_string(), "/:twlnand/shared1".into()];
    run(&own, &fixture.state, Job::Copy, &folders, "/:ctrnand/data/kept", Reach::Console);
    for file in TWL_UNIQUE {
        let path = format!("/!ctrnand/data/kept/{file}");
        refused(&call(&fixture, "GET", &path, &[], b""), TEXT, &path);
    }
    // Copied beside itself, a file takes a number.
    for source in ["/:twlnand/sys/HWINFO_S.dat", "/:twlnand/shared1/TWLCFG0.dat", "/:twlnand/sys/dev.kp"] {
        let one = [source.to_string()];
        let target = &source[..source.rfind('/').unwrap()];
        run_as(
            begin(&fixture.state, Job::Copy, &one, Reach::Console),
            &own,
            &fixture.state,
            Job::Copy,
            &one,
            target,
            OnClash::Rename,
        );
    }
    for file in ["sys/HWINFO_S (2).dat", "shared1/TWLCFG0 (2).dat", "sys/dev (2).kp"] {
        assert!(nand_root(&fixture.root, Storage::TwlNand).join(file).exists(), "{file}");
        let path = format!("/!twlnand/{}", file.replace(' ', "%20"));
        refused(&call(&fixture, "GET", &path, &[], b""), TEXT, &path);
    }
}
