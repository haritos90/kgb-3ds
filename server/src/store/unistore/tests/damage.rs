//! What each damaged or oversized store file is refused for.

use super::*;

/// The fault of a whole store that `change` spoils.
fn spoiled(from: &str, to: &str) -> Fault {
    let text = store(5, &[&entry("Paper")]);
    assert!(text.contains(from), "{from}");
    fault(text.replace(from, to).as_bytes())
}

fn not_a_store(detail: &str) -> Fault {
    Fault { failure: Failure::NotAStore, detail: Some(detail.into()) }
}

#[test]
fn a_store_cut_anywhere_is_refused() {
    let text = store(5, &[&entry("Paper")]);
    for end in 0..text.len() {
        assert_eq!(fault(&text.as_bytes()[..end]).failure, Failure::InvalidReply, "{end}");
    }
    assert_eq!(fault((text.clone() + "x").as_bytes()), not_a_store(&format!("byte {}", text.len())));
}

#[test]
fn what_is_no_store_is_refused_by_what_it_lacks() {
    assert_eq!(fault(b"<!DOCTYPE html>"), not_a_store("byte 0"));
    assert_eq!(fault(b"[]"), not_a_store("byte 0"));
    assert_eq!(fault(b"{}"), not_a_store("storeInfo"));
    assert_eq!(spoiled("storeInfo", "info"), not_a_store("storeInfo"));
    assert_eq!(spoiled("storeContent", "content"), not_a_store("storeContent"));
    assert_eq!(fault(br#"{"storeInfo":[]}"#), not_a_store("storeInfo"));
    let own = own_lines(5);
    assert_eq!(fault(format!(r#"{{"storeInfo":{own},"storeContent":{{}}}}"#).as_bytes()), not_a_store("storeContent"));
}

#[test]
fn a_store_needs_a_title_a_format_and_a_whole_revision() {
    assert_eq!(spoiled(r#""title":"Lantern Skins","#, ""), not_a_store("storeInfo.title"));
    assert_eq!(spoiled(r#""Lantern Skins""#, "4"), not_a_store("storeInfo.title"));
    assert_eq!(spoiled(r#""version":3,"#, ""), not_a_store("storeInfo.version"));
    assert_eq!(spoiled(r#""version":3,"#, r#""version":"3","#), not_a_store("storeInfo.version"));
    for revision in ["null", "\"5\"", "5.0", "5e1", "99999999999999999999"] {
        assert_eq!(spoiled(r#""revision":5"#, &format!(r#""revision":{revision}"#)), not_a_store("storeInfo.revision"));
    }
}

#[test]
fn a_format_not_known_names_its_number() {
    for version in ["2", "5", "-3", "0"] {
        let wanted = Fault { failure: Failure::StoreVersion, detail: Some(version.into()) };
        assert_eq!(spoiled(r#""version":3"#, &format!(r#""version":{version}"#)), wanted);
    }
}

#[test]
fn nesting_past_the_limit_is_refused() {
    let nested = |depth: usize| format!(r#"{{"x":{}{},"storeInfo":{{}}}}"#, "[".repeat(depth), "]".repeat(depth));
    assert_eq!(fault(nested(7).as_bytes()), not_a_store("storeInfo.version"));
    assert_eq!(fault(nested(8).as_bytes()), not_a_store("depth 9"));
}

#[test]
fn bytes_that_are_no_utf_8_are_refused_wherever_they_lie() {
    let text = store(5, &[&entry("Papér"), r#"{"info":{"title":"B","releasenotes":"😀😀"}}"#])
        .replace("storeContent\":[", "x\":\"é\",\"storeContent\":[");
    assert!(apps(&text).is_ok());
    let letters: Vec<usize> = text.bytes().enumerate().filter(|(_, byte)| !byte.is_ascii()).map(|(at, _)| at).collect();
    assert!(letters.len() > 10);
    for at in letters {
        for wrong in [b'?', 0xFF] {
            let mut bytes = text.clone().into_bytes();
            bytes[at] = wrong;
            assert_eq!(fault(&bytes), not_a_store("UTF-8"), "{at} {wrong}");
        }
    }
    // Outside the texts the grammar would not see it.
    let mut end = store(5, &[]).into_bytes();
    end.push(0xC3);
    assert_eq!(fault(&end).failure, Failure::NotAStore);
}

/// Gives `bytes` in pieces of `size`.
struct Pieces<'a> {
    bytes: &'a [u8],
    size: usize,
}

impl std::io::Read for Pieces<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.size.min(self.bytes.len()).min(buffer.len());
        let (now, rest) = self.bytes.split_at(count);
        buffer[..count].copy_from_slice(now);
        self.bytes = rest;
        Ok(count)
    }
}

#[test]
fn a_letter_split_between_two_reads_is_whole() {
    let text = store(5, &[&entry("é漢😀"), &entry("Paper")]);
    for size in 1..=5 {
        let found = read(&mut Pieces { bytes: text.as_bytes(), size }, None).unwrap().unwrap();
        assert_eq!(found.rows, apps(&text).unwrap().rows, "{size}");
        let mut bytes = text.clone().into_bytes();
        let last = text.find('漢').unwrap() + 2;
        bytes[last] = b'x';
        let broken = read(&mut Pieces { bytes: &bytes, size }, None).err().unwrap();
        assert_eq!(Fault::of_io(&broken), not_a_store("UTF-8"), "{size}");
    }
}

#[test]
fn two_entries_of_one_title_leave_the_first() {
    let second = entry("Paper").replace("v1.0", "v9.9");
    // Read as one line, both have the same name.
    let third = entry("Paper").replace(r#""title":"Paper""#, r#""title":" Paper\u202e""#);
    let text = store(1, &[&entry("Paper"), &second, &entry("Stone"), &third, &entry("paper")]);
    let found = catalogue(&text);
    assert_eq!(names(&found), ["Paper", "Stone", "paper"]);
    assert_eq!(found.releases.releases[0].version, "v1.0");
    assert_eq!((found.left_out, found.releases.skipped), (LeftOut { unnamed: 0, doubled: 2 }, 2));
}

#[test]
fn entries_without_a_usable_title_are_left_out() {
    let long = "x".repeat(241);
    let entries = [
        "7",
        "[[1]]",
        "{}",
        r#"{"info":[{"title":"A"}]}"#,
        r#"{"info":{"title":{"a":[1]}}}"#,
        r#"{"info":{"title":" \u200b\n "}}"#,
        &format!(r#"{{"info":{{"title":"{long}"}}}}"#),
        &entry("Paper"),
    ];
    let found = catalogue(&store(1, &entries));
    assert_eq!((names(&found), found.left_out), (vec!["Paper"], LeftOut { unnamed: 7, doubled: 0 }));
}

#[test]
fn a_store_holds_so_many_apps_and_no_more() {
    let entries = |count: usize| (0..count).map(|at| format!(r#"{{"info":{{"title":"{at}"}}}}"#)).collect::<Vec<_>>();
    let store = |count: usize| {
        let entries = entries(count);
        store(1, &entries.iter().map(String::as_str).collect::<Vec<_>>())
    };
    assert_eq!(apps(&store(MOST_APPS)).unwrap().count, MOST_APPS);
    assert_eq!(fault(store(MOST_APPS + 1).as_bytes()).failure, Failure::StoreTooManyApps);
}

#[test]
fn rows_too_long_to_index_count_as_too_many() {
    let files: Vec<String> = (0..32).map(|at| format!("\"/{at}{}\"", "x".repeat(230))).collect();
    let entries: Vec<String> =
        (0..80).map(|at| format!(r#"{{"info":{{"title":"{at}","installed_files":[{}]}}}}"#, files.join(","))).collect();
    let few: Vec<&str> = entries.iter().map(String::as_str).collect();
    assert!(apps(&store(1, &few[..60])).is_ok());
    assert_eq!(fault(store(1, &few).as_bytes()).failure, Failure::StoreTooManyApps);
}

#[test]
fn the_first_of_two_equal_keys_counts() {
    let twice = r#"{"info":{"title":"A","version":"1","version":"2","title":"B"},"info":{"title":"C"},
        "x":{"size":"1","size":"2","script":[{"type":"skip","count":1,"type":"mkdir","count":2}],"script":[]},"x":[]}"#;
    let text = format!(
        r#"{{"storeInfo":{},"storeInfo":{},"storeContent":[{twice}],"storeContent":[]}}"#,
        own_lines(5),
        own_lines(6)
    );
    let found = apps(&text).unwrap();
    assert_eq!((found.info.revision, found.count), (5, 1));
    assert_eq!(names(&catalogue(&text)), ["A"]);
    let app = open(&text, 0);
    assert_eq!((app.release.name.as_str(), app.release.version.as_str()), ("A", "1"));
    let [script] = &app.details.scripts[..] else { panic!("{:?}", app.details.scripts) };
    assert_eq!(
        (script.size.as_deref(), &script.plan.as_ref().unwrap().steps[..]),
        (Some("1"), &[Step::Skip { steps: 1 }][..])
    );
}
