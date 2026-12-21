use super::*;

#[test]
fn a_file_never_sent_takes_its_guard_wherever_it_lies() {
    // Renamed on the console, a folder holds the only originals.
    let moved = [
        "/:ctrnand/rw/sys-before/SecureInfo_A",
        "/:ctrnand/rw/sys-before/LocalFriendCodeSeed_B",
        "/:ctrnand/data/kept/movable.sed",
        "/:ctrnand/title/HWCAL0.dat",
        "/:twlnand/SecureInfo_C",
        "/:twlnand/shared1/HWCAL1.dat",
    ];
    for path in moved {
        assert!(is_identifying(path), "{path}");
        assert_eq!(guard(&delete(&[path])), Some(Protection::ConsoleUnique), "{path}");
    }
    assert_eq!(guard(&delete(&["/:ctrnand/data/kept/ticket.db"])), Some(Protection::TitleDatabase));
    // Without listing it, nothing tells what the folder holds.
    assert_eq!(guard(&delete(&["/:ctrnand/rw/sys-before"])), None);
    assert_eq!(guard(&delete(&["/:ctrnand/data/kept/notes.txt", "/rw/sys/SecureInfo_A"])), None);
}

#[test]
fn a_replace_target_the_read_guard_refuses_is_guarded_too() {
    let copy = |name: &str, target: &str| Change::Copy {
        sources: vec![format!("/{name}")],
        target: target.into(),
        on_clash: OnClash::Replace,
    };
    let asked = [
        ("SECUREIN", "/:ctrnand/rw/sys"),
        ("LOCALFRI", "/:ctrnand/rw/sys"),
        ("sys\u{FF0F}SecureInfo_A", "/:ctrnand/rw"),
        ("Secure\u{202E}Info_A", "/:ctrnand/rw/sys"),
        ("SecureInfo_A", "/:ctrnand/data/kept"),
        ("MOVABLES.HUB", "/:ctrnand/title"),
        ("SecureInfo_B", "/:twlnand"),
    ];
    for (name, target) in asked {
        let placed = paths::join(target, name);
        assert!(is_identifying(&placed), "{placed}");
        assert_eq!(guard(&copy(name, target)), Some(Protection::ConsoleUnique), "{placed}");
    }
    assert_eq!(guard(&copy("notes.txt", "/:ctrnand/data/kept")), None);
}
