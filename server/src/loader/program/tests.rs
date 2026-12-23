use std::path::PathBuf;

use lang::Language;

use crate::failure::Fault;
use crate::json::Object;

use super::*;
use crate::host::HostFs;
use crate::loader::{Target, Unfit};

/// An empty card in its own folder.
fn card(name: &str) -> HostFs {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/program-unit").join(name);
    let _ = std::fs::remove_dir_all(&root);
    HostFs::new(root).unwrap()
}

/// Writes `bytes` as `/name.3dsx`; whether the loader takes it.
fn judge(sd: &HostFs, name: &str, bytes: &[u8]) -> Result<(), Unfit> {
    std::fs::write(sd.root().join(format!("{name}.3dsx")), bytes).unwrap();
    check_program(sd, &format!("/{name}.3dsx"))
}

/// `judge`, with a broken file's code for the error.
fn check(sd: &HostFs, name: &str, bytes: &[u8]) -> Result<(), &'static str> {
    judge(sd, name, bytes).map_err(|unfit| match unfit {
        Unfit::Broken(broken) => broken.flaw.code(),
        Unfit::Failure(failure) => failure.key(),
    })
}

/// A broken file's flaw and reach.
fn broken(sd: &HostFs, name: &str, bytes: &[u8]) -> (Flaw, Option<(u64, u64)>) {
    let Err(Unfit::Broken(broken)) = judge(sd, name, bytes) else { panic!("{name} is no broken file") };
    (broken.flaw, broken.reach.map(|reach| (reach.need, reach.have)))
}

fn put(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// A program's fields, laid out as the loader reads them.
struct Spec {
    /// What the header says; the bytes before the relocation headers.
    header_size: usize,
    sizes: [u32; 3],
    bss: u32,
    /// The relocation counts of the three segments, tables in order.
    counts: Vec<u32>,
}

impl Spec {
    /// The smallest whole program: one absolute and one relative relocation.
    fn minimal() -> Spec {
        Spec { header_size: 0x20, sizes: [16, 8, 12], bss: 4, counts: vec![1, 1, 0, 0, 0, 0] }
    }

    /// Each part of the file, named.
    fn parts(&self) -> Vec<(&'static str, Vec<u8>)> {
        let tables = self.counts.len() / 3;
        let mut head = [b"3DSX".as_slice(), &(self.header_size as u16).to_le_bytes()].concat();
        head.extend(((tables * 4) as u16).to_le_bytes());
        head.extend([0; 8]);
        head.extend(self.sizes.iter().chain(&[self.bss]).flat_map(|size| size.to_le_bytes()));
        let zeros = |bytes: u32| vec![0; bytes as usize];
        let relocations = self.counts.iter().enumerate().flat_map(|(index, count)| {
            // Later tables are stepped over, a byte per count.
            if index % tables < 2 { [0, 0, 1, 0].repeat(*count as usize) } else { vec![0; *count as usize] }
        });
        vec![
            ("header", head),
            ("header extension", zeros(self.header_size.saturating_sub(HEADER_BYTES) as u32)),
            ("relocation headers", self.counts.iter().flat_map(|count| count.to_le_bytes()).collect()),
            ("code", zeros(self.sizes[0])),
            ("read-only data", zeros(self.sizes[1])),
            ("data", zeros(self.sizes[2].saturating_sub(self.bss))),
            ("relocation tables", relocations.collect()),
        ]
    }

    fn bytes(&self) -> Vec<u8> {
        self.parts().into_iter().flat_map(|(_, bytes)| bytes).collect()
    }
}

#[test]
fn a_minimal_program_is_taken_with_a_plain_or_an_extended_header() {
    let sd = card("minimal");
    let plain = Spec::minimal();
    assert_eq!(plain.bytes().len(), 96);
    let extended = Spec { header_size: 0x2C, ..Spec::minimal() };
    for (name, spec) in [("plain", plain), ("extended", extended)] {
        assert_eq!(check(&sd, name, &spec.bytes()), Ok(()), "{name}");
        assert!(Target::new(&sd, &format!("/{name}.3dsx")).is_ok(), "{name}");
    }
}

/// The flaw a file ending inside each named part shows.
fn flaw_of(part: &str) -> Flaw {
    match part {
        "header" | "header extension" => Flaw::Short,
        "relocation headers" => Flaw::Counts,
        "code" => Flaw::Code,
        "read-only data" => Flaw::Rodata,
        "data" => Flaw::Data,
        _ => Flaw::Tables,
    }
}

#[test]
fn a_program_cut_short_anywhere_is_refused_with_the_code_of_its_part() {
    let sd = card("cut");
    for spec in [Spec::minimal(), Spec { header_size: 0x2C, ..Spec::minimal() }] {
        let whole = spec.bytes();
        let mut start = 0;
        for (part, bytes) in spec.parts() {
            let end = start + bytes.len();
            for cut in start..end {
                let (flaw, reach) = broken(&sd, "cut", &whole[..cut]);
                assert_eq!(flaw, flaw_of(part), "in the {part}, at {cut}");
                let need = match flaw {
                    // A table's entries are read one table at a time.
                    Flaw::Tables => start + 4 * ((cut - start) / 4 + 1),
                    Flaw::Short if cut < HEADER_BYTES => HEADER_BYTES,
                    Flaw::Short => spec.header_size,
                    _ => end,
                };
                assert_eq!(reach, Some((need as u64, cut as u64)), "in the {part}, at {cut}");
            }
            start = end;
        }
        assert_eq!(start, whole.len());
        assert_eq!(check(&sd, "cut", &whole), Ok(()));
        let longer = [whole, vec![9; 50]].concat();
        assert_eq!(check(&sd, "cut", &longer), Ok(()), "a longer file");
    }
}

#[test]
fn each_check_has_its_own_stable_code() {
    let sd = card("codes");
    let whole = Spec::minimal().bytes();
    let mut lower = whole.clone();
    lower[..4].copy_from_slice(b"3dsx");
    let mut bss = whole.clone();
    put(&mut bss, 28, 13);
    let files = [
        ("empty", Vec::new()),
        ("magic", lower),
        ("sizes", bss),
        ("headers", whole[..HEADER_BYTES + 23].to_vec()),
        ("code", whole[..HEADER_BYTES + 24 + 15].to_vec()),
        ("rodata", whole[..HEADER_BYTES + 24 + 16 + 7].to_vec()),
        ("data", whole[..HEADER_BYTES + 24 + 16 + 8 + 7].to_vec()),
        ("tables", whole[..whole.len() - 1].to_vec()),
    ];
    let seen: Vec<&str> = files.iter().map(|(name, bytes)| check(&sd, name, bytes).unwrap_err()).collect();
    let codes = ["3DSX-1", "3DSX-2", "3DSX-3", "3DSX-4", "3DSX-5", "3DSX-6", "3DSX-7", "3DSX-8"];
    assert_eq!(seen, codes);
    assert_eq!(Flaw::ALL.map(Flaw::code), codes);
    let mut words: Vec<Label> = Flaw::ALL.map(Flaw::words).to_vec();
    words.dedup();
    assert_eq!(words.len(), codes.len(), "each code has its own words");
}

#[test]
fn a_file_without_the_loaders_header_is_refused_by_its_size_or_magic() {
    let sd = card("no-header");
    let whole = Spec::minimal().bytes();
    let mut lower = whole.clone();
    lower[..4].copy_from_slice(b"3dsx");
    let mut apple = whole.clone();
    apple[..8].copy_from_slice(&[0, 5, 0x16, 7, 0, 2, 0, 0]);
    let cases = [
        ("empty", Vec::new(), "3DSX-1"),
        ("three bytes", b"3DS".to_vec(), "3DSX-1"),
        ("magic only", b"3DSX".to_vec(), "3DSX-1"),
        ("one byte short", whole[..HEADER_BYTES - 1].to_vec(), "3DSX-1"),
        ("lower case magic", lower, "3DSX-2"),
        ("sidecar", apple, "3DSX-2"),
        ("shifted", [&b" "[..], &whole].concat(), "3DSX-2"),
    ];
    for (name, bytes, code) in cases {
        assert_eq!(check(&sd, &name.replace(' ', "-"), &bytes), Err(code), "{name}");
    }
}

#[test]
fn sizes_the_loader_would_wrap_are_refused() {
    let sd = card("wrapping");
    let with = |sizes: [u32; 3], bss: u32| {
        let mut bytes = Spec { counts: vec![0; 6], ..Spec::minimal() }.bytes();
        [sizes[0], sizes[1], sizes[2], bss]
            .iter()
            .enumerate()
            .for_each(|(at, size)| put(&mut bytes, 16 + at * 4, *size));
        // Only the bss goes unread; the files hold the rest.
        bytes.truncate(HEADER_BYTES + 24);
        check(&sd, "wrapping", &bytes)
    };
    assert_eq!(with([0, 0, 0xFFFF_E000], 0xFFFF_E000), Ok(()), "the most a word holds");
    assert_eq!(with([0, 0, 0xFFFF_F000], 0xFFFF_F000), Err("3DSX-3"), "with the extra page, a wrap");
    assert_eq!(with([0, 0, 0xFFFF_F001], 0xFFFF_F001), Err("3DSX-3"), "rounding wraps");
    for sizes in [[0xFFFF_F001, 0, 0], [0, 0xFFFF_FFFF, 0]] {
        assert_eq!(with(sizes, 0), Err("3DSX-3"), "{sizes:x?}");
    }
}

#[test]
fn a_bss_beyond_the_data_is_refused() {
    let sd = card("bss");
    let whole = |bss| Spec { bss, ..Spec::minimal() }.bytes();
    assert_eq!(check(&sd, "all-bss", &whole(12)), Ok(()), "all of the data may be bss");
    assert_eq!(check(&sd, "no-bss", &whole(0)), Ok(()));
    let mut bytes = Spec::minimal().bytes();
    put(&mut bytes, 28, 13);
    bytes.extend([0; 64]);
    assert_eq!(check(&sd, "more-bss", &bytes), Err("3DSX-3"), "a file holding all the loader would read");
}

#[test]
fn counts_the_file_cannot_hold_are_refused() {
    let sd = card("counts");
    let mut more = Spec::minimal();
    more.counts[0] = 2;
    let whole = more.bytes();
    assert_eq!(check(&sd, "two-entries", &whole), Ok(()));
    assert_eq!(check(&sd, "one-entry-short", &whole[..whole.len() - 1]), Err("3DSX-8"));
    let mut absent = Spec::minimal().bytes();
    put(&mut absent, HEADER_BYTES, 2);
    assert_eq!(check(&sd, "entry-missing", &absent), Err("3DSX-8"));
    // Past a signed word, no size; below it, entries missing.
    for (count, code) in [
        (1000, "3DSX-8"),
        (0x4000_0000, "3DSX-8"),
        (0x7FFF_FFFF, "3DSX-8"),
        (0x8000_0000, "3DSX-3"),
        (u32::MAX, "3DSX-3"),
    ] {
        let mut bytes = Spec::minimal().bytes();
        put(&mut bytes, HEADER_BYTES + 4 * 5, count);
        bytes.resize(bytes.len() + 100, 0);
        assert_eq!(check(&sd, "huge", &bytes), Err(code), "{count:#x}");
    }
}

#[test]
fn tables_after_the_second_are_stepped_over_by_their_count() {
    let sd = card("stepped");
    let spec = Spec { counts: vec![0, 0, 1000, 1, 0, 0, 0, 0, 0], ..Spec::minimal() };
    let whole = spec.bytes();
    assert_eq!(check(&sd, "stepped", &whole), Ok(()));
    // Without the stepped bytes, the next table passes the end.
    let end = whole.len();
    let skipped = [&whole[..end - 4 - 1000], &whole[end - 4..]].concat();
    assert_eq!(check(&sd, "unstepped", &skipped), Err("3DSX-8"));
    // A count read as negative, with no table after it.
    let mut negative = Spec { counts: vec![0; 9], ..Spec::minimal() }.bytes();
    assert_eq!(check(&sd, "negative", &negative), Ok(()));
    put(&mut negative, HEADER_BYTES + 4 * 8, 0x8000_0000);
    assert_eq!(check(&sd, "negative", &negative), Err("3DSX-3"));
}

#[test]
fn offsets_past_a_word_are_no_reads_the_loader_could_make() {
    assert!(Reads::of(1 << 33, 0).take(u64::from(u32::MAX)));
    assert!(!Reads::of(1 << 33, 0).take(1 << 32));
    assert!(!Reads::of(1 << 33, u64::from(u32::MAX)).take(1));
    assert!(Reads::of(10, 20).take(0), "an empty read never fails");
}

#[test]
fn a_header_the_loader_would_misread_is_refused() {
    let sd = card("misread");
    let whole = Spec::minimal().bytes();
    let with = |at: usize, value: u16, padding: usize| {
        let mut bytes = whole.clone();
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
        bytes.resize(bytes.len() + padding, 0);
        check(&sd, "misread", &bytes)
    };
    // Room to spare: only the header size is at fault.
    for header_size in [0, 4, 28, 31] {
        assert_eq!(with(4, header_size, 64), Err("3DSX-3"), "header size {header_size}");
    }
    assert_eq!(with(4, 0x2C, 0), Err("3DSX-7"), "the body then passes the file's end");
    assert_eq!(with(4, 0xFFFF, 64), Err("3DSX-1"), "beyond the file");
    for headers_size in [1, 6, 10, 0xFFFF] {
        assert_eq!(with(6, headers_size, 64), Err("3DSX-3"), "relocation header size {headers_size}");
    }
    let tables = |count: usize| check(&sd, "tables", &Spec { counts: vec![0; 3 * count], ..Spec::minimal() }.bytes());
    assert_eq!(tables(341), Ok(()), "the most the loader's page holds");
    assert_eq!(tables(342), Err("3DSX-3"));
    assert_eq!(tables(0), Ok(()), "none is fine too");
}

#[test]
fn fields_the_loader_does_not_look_at_may_hold_anything() {
    let sd = card("other-fields");
    let mut bytes = Spec::minimal().bytes();
    bytes[8..16].fill(0xFF);
    assert_eq!(check(&sd, "other", &bytes), Ok(()));
}

#[test]
fn a_folder_or_a_missing_file_is_refused_for_what_it_is() {
    let sd = card("not-files");
    std::fs::create_dir(sd.root().join("Folder.3dsx")).unwrap();
    assert_eq!(check_program(&sd, "/Folder.3dsx"), Err(Failure::NotAFile.into()));
    assert_eq!(check_program(&sd, "/Gone.3dsx"), Err(Failure::NotFound.into()));
    assert_eq!(Target::new(&sd, "/Gone.3dsx").err(), Some(Failure::NotFound.into()));
}

#[test]
fn a_path_the_loader_cannot_keep_is_refused_first() {
    let sd = card("bad-path");
    std::fs::write(sd.root().join("a.3dsx"), Spec::minimal().bytes()).unwrap();
    assert_eq!(Target::new(&sd, "a.3dsx").err(), Some(Failure::InvalidPath.into()));
    assert_eq!(Target::new(&sd, &format!("/{}", "a".repeat(300))).err(), Some(Failure::PathTooLong.into()));
}

#[test]
fn a_broken_file_answers_as_not_a_program_with_its_code() {
    let sd = card("answer");
    let whole = Spec::minimal().bytes();
    let Err(unfit) = judge(&sd, "answer", &whole[..40]) else { panic!("a cut file") };
    let fault = Fault::from(unfit);
    assert_eq!((fault.failure, fault.detail.as_deref()), (Failure::NotAProgram, Some("3DSX-4")));
    let answer = fault.json(Object::new(), Language::DEFAULT).end();
    let said = r#"{"code":"not_a_program","error":"Not a 3DSX program","fix":"Check the file","detail":"3DSX-4"}"#;
    assert_eq!(answer, said);
    assert_eq!(fault.status(), 415);
    assert_eq!(fault.line(Language::DEFAULT), "Not a 3DSX program, check the file (3DSX-4)");
    let plain = Fault::from(Unfit::from(Failure::NotFound));
    assert_eq!((plain.failure, plain.detail), (Failure::NotFound, None));
}

#[test]
fn a_launch_refused_for_a_header_or_a_cut_logs_its_code_and_numbers() {
    let sd = card("logged");
    let whole = Spec::minimal().bytes();
    let line = |name: &str, bytes: &[u8]| {
        let Err(Unfit::Broken(broken)) = judge(&sd, name, bytes) else { panic!("{name} is no broken file") };
        broken.note(&format!("/3ds/{name}.3dsx")).text(Language::DEFAULT.locale())
    };
    assert_eq!(line("empty", &[]), "LAUNCH /3ds/empty.3dsx: 3DSX-1, has 0B of 32B");
    let lower = [b"3dsx".as_slice(), &whole[4..]].concat();
    assert_eq!(line("magic", &lower), "LAUNCH /3ds/magic.3dsx: 3DSX-2");
    assert_eq!(line("cut", &whole[..60]), "LAUNCH /3ds/cut.3dsx: 3DSX-5, has 60B of 72B");
    assert_eq!(line("tables", &whole[..95]), "LAUNCH /3ds/tables.3dsx: 3DSX-8, has 95B of 96B");
}
