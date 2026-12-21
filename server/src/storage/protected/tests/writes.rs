use super::*;

#[test]
fn writes_count_where_they_land_and_moves_on_both_ends() {
    let on_clash = OnClash::Fail;
    let copy =
        |sources: &[&str], target: &str| Change::Copy { sources: list(sources), target: target.into(), on_clash };
    let shift =
        |sources: &[&str], target: &str| Change::Move { sources: list(sources), target: target.into(), on_clash };
    assert_eq!(guard(&copy(&[SECURE_INFO], "/backup")), None);
    assert_eq!(guard(&copy(&["/backup/SecureInfo_A"], "/:ctrnand/rw/sys")), Some(Protection::ConsoleUnique));
    assert_eq!(guard(&copy(&["/backup/sys"], "/:ctrnand/rw")), Some(Protection::ConsoleUnique));
    assert_eq!(guard(&copy(&["/backup/other"], "/:ctrnand/rw/sys")), None);
    assert_eq!(guard(&shift(&[SECURE_INFO], "/backup")), Some(Protection::ConsoleUnique));
    assert_eq!(guard(&shift(&["/backup/title.db"], "/:ctrnand/dbs")), Some(Protection::TitleDatabase));
    let rename = |from: &str, to: &str| Change::Rename { from: from.into(), to: to.into() };
    assert_eq!(guard(&rename("/:ctrnand/dbs/title.db", "/:ctrnand/dbs/old.db")), Some(Protection::TitleDatabase));
    assert_eq!(guard(&rename("/:ctrnand/data/a", "/:ctrnand/data/movable.sed")), Some(Protection::ConsoleUnique));
    assert_eq!(guard(&rename("/:ctrnand/title/a", "/:ctrnand/title/b")), None);
    assert_eq!(guard(&rename("/:ctrnand/data/a", "/:ctrnand/private/movable.sed")), Some(Protection::ConsoleUnique));
}

#[test]
fn extracting_counts_its_destination_and_installing_its_removals() {
    let extract = |archive: &str, is_into_folder: bool, deletes_after: bool| {
        guard(&Change::Extract { archive: archive.into(), how: Unpack { is_into_folder, deletes_after } })
    };
    assert_eq!(extract("/:ctrnand/title/a.zip", true, true), None);
    assert_eq!(extract("/:ctrnand/a.zip", false, false), Some(Protection::ConsoleUnique));
    assert_eq!(extract("/:ctrnand/rw.zip", true, false), Some(Protection::ConsoleUnique));
    assert_eq!(extract("/:twlnand/sys/a.zip", true, false), Some(Protection::TwlSystem));
    let install =
        |deletes_source: bool| guard(&Change::Install { paths: list(&["/:ctrnand/dbs/title.db"]), deletes_source });
    assert_eq!((install(false), install(true)), (None, Some(Protection::TitleDatabase)));
}
