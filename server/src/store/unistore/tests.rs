//! Made-up store files, read, indexed and opened.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use super::index::Stamp;
use super::*;
use crate::card;
use crate::failure::{Failure, Fault};
use crate::paths;
use crate::platform::Fs;
use crate::store::note::Origin;
use crate::store::script::Step;

mod damage;
mod opened;

/// A store of `entries`, its own lines last.
pub(in crate::store) fn store(revision: i64, entries: &[&str]) -> String {
    format!(r#"{{"storeContent":[{}],"storeInfo":{}}}"#, entries.join(","), own_lines(revision))
}

/// A store's own lines, as an info file holds them.
pub(in crate::store) fn own_lines(revision: i64) -> String {
    format!(
        r#"{{"title":"Lantern Skins","author":"Mika Oakes","url":"https://store.example.org/skins.unistore",
        "infoURL":"https://store.example.org/info.json","file":"skins.unistore","sheet":["skins.t3x"],
        "sheetURL":["https://store.example.org/skins.t3x"],"version":3,"revision":{revision}}}"#
    )
}

/// An entry of `title` with one good download.
pub(in crate::store) fn entry(title: &str) -> String {
    format!(
        r#"{{"info":{{"title":"{title}","version":"v1.0","last_updated":"2026-05-01 at 10:00 (UTC)"}},
        "{title}.zip":[{{"type":"downloadFile","file":"https://files.example.org/a.zip","output":"/a.zip"}},
        {{"type":"extractFile","file":"/a.zip","input":"","output":"/skins/"}},
        {{"type":"deleteFile","file":"/a.zip"}}]}}"#
    )
}

/// A step that downloads to `to`.
pub(in crate::store) fn download(to: &str) -> String {
    format!(r#"{{"type":"downloadFile","file":"https://files.example.org/x","output":"{to}"}}"#)
}

/// A download to each file that `release` names.
pub(in crate::store) fn honest(release: &Release) -> Vec<String> {
    release.files.iter().map(|file| download(file)).collect()
}

/// `releases` in a store's file, with scripts of `steps`.
pub(in crate::store) fn kept(
    fs: &dyn Fs,
    path: &str,
    releases: Vec<Release>,
    steps: impl Fn(&Release) -> Vec<String>,
) -> Catalogue {
    let (mut text, mut marks) = (String::new(), Vec::new());
    for release in &releases {
        let info = format!(r#""info":{{"title":"{}"}}"#, release.name);
        let scripts = steps(release).into_iter().enumerate().map(|(at, steps)| format!(r#""{at}":[{steps}]"#));
        let entry = format!("{{{}}}", std::iter::once(info).chain(scripts).collect::<Vec<_>>().join(","));
        marks.push(Mark { at: text.len() as u64, length: entry.len() as u32, scripts: 1, ..Mark::default() });
        text += &entry;
    }
    card::ensure_dirs(fs, paths::parent(path)).unwrap();
    card::write_whole(fs, path, text.as_bytes()).unwrap();
    let stamp = Stamp::of(fs, path).unwrap().unwrap();
    let releases = Arc::new(Releases { releases, skipped: 0 });
    Catalogue { stamp, releases, marks, ..Catalogue::default() }
}

fn apps(text: &str) -> std::io::Result<Apps> {
    read(&mut text.as_bytes(), None).map(Option::unwrap)
}

fn catalogue(text: &str) -> Catalogue {
    apps(text).unwrap().catalogue(Stamp::default()).unwrap()
}

fn added() -> Origin {
    Origin::Added("0a".into())
}

/// Opens the app in `row`, by its place alone.
fn open(text: &str, row: usize) -> App {
    let mark = &catalogue(text).marks[row];
    let at = mark.at as usize;
    App::read(&mut &text.as_bytes()[at..at + mark.length as usize], &added()).unwrap()
}

fn fault(text: &[u8]) -> Fault {
    let error = read(&mut &*text, None).err().unwrap();
    Fault::of_io(&error)
}

fn names(catalogue: &Catalogue) -> Vec<&str> {
    catalogue.releases.releases.iter().map(|release| release.name.as_str()).collect()
}

/// An app with every field, its facts after its downloads.
const FULL: &str = r#"{
    "Relay.cia": [{"type":"downloadRelease","repo":"oakes/relay","file":"relay\\.cia","output":"/relay.cia",
        "includePrereleases":true,"message":"Downloading"},
        {"type":"installCia","file":"/relay.cia"},{"type":"deleteFile","file":"/relay.cia"}],
    "Relay.nds": {"size":"2 MiB","type":"nightly","script":[
        {"type":"downloadFile","file":"https://files.example.org/relay.nds","output":"%NDS%/relay.nds"}]},
    "info": {"title":"Relay\u0020\u00e9 \ud83c\udfae","version":"v2.1","last_updated":"2026-04-02 at 01:02 (UTC)",
        "author":"Mika\nOakes","license":"MIT  License","stars":14,"title_ids":[1044481,1044481,-1,4294967296],
        "installed_files":["%NDS%/relay.nds","relative.nds","%NDS%/relay.nds"],"category":["utility","tool"],
        "console":["3DS","NDS"],"description":"Relays :rocket: things\n at 10:30  daily","wiki":"https://example.org/wiki",
        "preinstall_message":"Read\nthis","releasenotes":"\u0023 Notes\r\n\tone",
        "screenshots":[{"url":"https://example.org/a.png","description":"Menu"},{"url":"javascript:alert(1)"},7,
            {"description":"none","url":"https://example.org/b.png"}],"icon_index":4,"color":"\u0023ffffff"}}"#;

#[test]
fn an_app_lists_what_a_row_needs() {
    let text = store(5, &[FULL, &entry("Paper")]);
    let found = catalogue(&text);
    assert_eq!(names(&found), ["Relay é 🎮", "Paper"]);
    let (relay, mark) = (&found.releases.releases[0], &found.marks[0]);
    assert_eq!((relay.version.as_str(), relay.released.as_str(), relay.stars), ("v2.1", "2026-04-02", Some(14)));
    assert_eq!((relay.author.as_str(), relay.ids.as_slice()), ("Mika Oakes", &[1_044_481][..]));
    assert_eq!(
        (&relay.files[..], &relay.categories[..]),
        (&["%NDS%/relay.nds".into()][..], &["utility".into(), "tool".into()][..])
    );
    assert_eq!((&mark.consoles[..], mark.scripts, mark.has_3ds_file), (&["3DS".into(), "NDS".into()][..], 2, true));
    assert!(relay.description.is_empty() && relay.licence.is_empty() && relay.app.is_empty());
    let at = mark.at as usize;
    assert_eq!(&text[at..at + mark.length as usize], FULL);
    assert_eq!((found.left_out, found.releases.skipped), (LeftOut::default(), 0));
}

#[test]
fn a_store_says_who_it_is_first_or_last() {
    let last = apps(&store(5, &[&entry("Paper")])).unwrap();
    let info = Info {
        title: "Lantern Skins".into(),
        author: "Mika Oakes".into(),
        revision: 5,
        info_link: Some("https://store.example.org/info.json".into()),
        link: Some("https://store.example.org/skins.unistore".into()),
    };
    assert_eq!(last.info, info);
    let first = format!(r#"{{"extra":[1,{{}}],"storeInfo":{},"storeContent":[{}]}}"#, own_lines(5), entry("Paper"));
    let first = apps(&first).unwrap();
    assert_eq!((first.info, first.rows.is_empty(), first.count), (info.clone(), false, 1));
    assert_eq!(super::info(&mut own_lines(5).as_bytes()).unwrap(), info);
    let four = store(5, &[&entry("Paper")]).replace(r#""version":3"#, r#""version":4"#);
    assert_eq!(apps(&four).unwrap().info, info);
}

#[test]
fn a_store_of_the_known_revision_is_left_where_that_is_read() {
    let first =
        |revision: i64| format!(r#"{{"storeInfo":{},"storeContent":[{}"#, own_lines(revision), "x".repeat(9999));
    assert!(read(&mut first(5).as_bytes(), Some(5)).unwrap().is_none());
    assert!(read(&mut store(5, &[&entry("Paper")]).as_bytes(), Some(5)).unwrap().is_none());
    for revision in [-1, 4, 6] {
        assert!(read(&mut first(revision).as_bytes(), Some(5)).is_err(), "{revision} is read on");
        assert_eq!(read(&mut store(revision, &[]).as_bytes(), Some(5)).unwrap().unwrap().info.revision, revision);
    }
}

#[test]
fn a_store_of_skins_names_no_title_and_no_console() {
    let found = catalogue(&store(1, &[&entry("Paper")]));
    let (release, mark) = (&found.releases.releases[0], &found.marks[0]);
    assert!(release.ids.is_empty() && release.files.is_empty() && mark.consoles.is_empty());
    assert!(mark.is_for_3ds() && !mark.has_3ds_file);
}

#[test]
fn a_row_tells_what_console_it_is_for() {
    let named = |consoles: &str, download: &str| {
        let text = format!(r#"{{"info":{{"title":"A","console":{consoles}}},"{download}":[]}}"#);
        catalogue(&store(1, &[&text])).marks[0].is_for_3ds()
    };
    assert!(named(r#"["3ds"]"#, "a.nds") && named(r#"["NDS","3DS"]"#, "a.nds") && named("[]", "a.nds"));
    assert!(named(r#"["NDS"]"#, "a.CIA"), "a download by its name");
    assert!(!named(r#"["NDS"]"#, "a.nds"));
    let by_link = r#"{"info":{"title":"A","console":["NDS"]},"get":[{"file":"https://example.org/a.3dsx"}]}"#;
    assert!(catalogue(&store(1, &[by_link])).marks[0].is_for_3ds());
}

#[test]
fn apps_for_other_consoles_go_with_their_marks() {
    let ds = r#"{"info":{"title":"Dusk","console":["NDS"]},"a.nds":[]}"#;
    let whole = catalogue(&store(1, &[&entry("Paper"), ds, &entry("Stone")]));
    let kept = whole.clone().for_3ds();
    let names: Vec<&str> = kept.releases.releases.iter().map(|release| release.name.as_str()).collect();
    assert_eq!(names, ["Paper", "Stone"]);
    assert_eq!(kept.marks, [whole.marks[0].clone(), whole.marks[2].clone()]);
    assert_eq!(kept.clone().for_3ds(), kept);
}

#[test]
fn downloads_are_counted_by_their_steps() {
    let text = r#"{"info":{"title":"A"},"a":[],"b":{"script":[[]],"size":"1"},"c":{"size":"1"},"d":"x","e":{"x":{"script":[]}},"f":null}"#;
    assert_eq!(catalogue(&store(1, &[text])).marks[0].scripts, 2);
    assert_eq!(open(&store(1, &[text]), 0).details.scripts.len(), 2);
}

#[test]
fn an_index_reads_back_as_it_was_written() {
    let found = apps(&store(5, &[FULL, &entry("Paper"), "7", &entry("Paper")])).unwrap();
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/unistore-unit/index");
    std::fs::create_dir_all(&root).unwrap();
    let fs = crate::host::HostFs::new(&root).unwrap();
    std::fs::write(root.join("a.unistore"), "store").unwrap();
    let stamp = Stamp::of(&fs, "/a.unistore").unwrap().unwrap();
    index::write(&fs, "/a.index", stamp, &found).unwrap();
    let read = |stamp: Stamp| index::read(&fs, "/a.index", stamp).unwrap();
    assert_eq!(read(stamp), found.catalogue(stamp));
    assert_eq!(read(stamp).unwrap().left_out, LeftOut { unnamed: 1, doubled: 1 });
    assert_eq!(read(Stamp { size: 6, ..stamp }), None, "the index of another file");
    let whole = std::fs::read(root.join("a.index")).unwrap();
    for at in 0..whole.len() {
        let mut bytes = whole.clone();
        bytes[at] ^= 1;
        std::fs::write(root.join("a.index"), &bytes).unwrap();
        assert_eq!(read(stamp), None, "byte {at}");
        std::fs::write(root.join("a.index"), &whole[..at]).unwrap();
        assert_eq!(read(stamp), None, "cut at {at}");
    }
    std::fs::write(root.join("a.index"), vec![b'x'; 2 << 20]).unwrap();
    assert_eq!(read(stamp), None);
    std::fs::remove_file(root.join("a.index")).unwrap();
    assert_eq!((read(stamp), Stamp::of(&fs, "/none").unwrap()), (None, None));
}

#[test]
fn lists_and_pictures_past_their_limits_are_left_out() {
    let many = |count: usize, item: fn(usize) -> String| (1..=count).map(item).collect::<Vec<_>>().join(",");
    let text = format!(
        r#"{{"info":{{"title":"A","title_ids":[{}],"category":[{}],"screenshots":[{}]}}}}"#,
        many(40, |at| at.to_string()),
        many(40, |at| format!("\"c{at}\"")),
        many(70, |at| format!(r#"{{"url":"https://example.org/{at}.png"}}"#)),
    );
    let App { release, details } = open(&store(1, &[&text]), 0);
    assert_eq!((release.ids.len(), release.categories.len(), details.shots.len()), (32, 32, 64));
    assert_eq!((release.ids.last(), details.shots[63].link.as_str()), (Some(&32), "https://example.org/64.png"));
}

#[test]
fn hidden_letters_make_no_second_app_and_no_other_name() {
    let of = |title: &str| {
        let info = format!(r#"{{"title":"{title}","version":"1{title}","category":["a|b"],"author":"\u202eM\n\nO"}}"#);
        let download = r#"{"size":"2\u202e MiB","type":"night\u200bly","script":[]}"#;
        format!(r#"{{"info":{info},"x\u202e.3dsx":{download}}}"#)
    };
    let text =
        store(1, &[&of("Pa\\u202eper\\u200b"), &of("Paper"), &of("\\u2066 ")]).replace("Lantern", "La\\u202entern");
    let found = catalogue(&text);
    assert_eq!((names(&found), found.left_out), (vec!["Paper"], LeftOut { unnamed: 1, doubled: 1 }));
    let release = &found.releases.releases[0];
    assert_eq!((release.version.as_str(), release.author.as_str()), ("1Paper", "M O"));
    assert_eq!(
        (&release.categories[..], apps(&text).unwrap().info.title),
        (&["a b".into()][..], "Lantern Skins".into())
    );
    let script = open(&text, 0).details.scripts.remove(0);
    assert_eq!((script.name.as_str(), script.size.as_deref()), ("x.3dsx", Some("2 MiB")));
    assert_eq!(script.build.as_deref(), Some("nightly"));
}

#[test]
fn a_time_without_a_real_day_tells_none() {
    for (time, day) in [
        ("2026-02-28", "2026-02-28"),
        ("2026-13-01 at 1", ""),
        ("2026-01-32", ""),
        ("yesterday, late", ""),
        ("2026-2-3", ""),
    ] {
        let text = entry("Paper").replace("2026-05-01 at 10:00 (UTC)", time);
        assert_eq!(catalogue(&store(1, &[&text])).releases.releases[0].released, day, "{time}");
    }
}
