use super::*;

/// A made-up ID0 folder.
const ID0: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn all_in_the_system_saves_is_never_sent_in_any_spelling() {
    let inside = [
        format!("/:ctrnand/data/{ID0}/sysdata/00010017/00000000"),
        format!("/:ctrnand/data/{ID0}/sysdata/00010032/00000000"),
        format!("/:ctrnand/DATA/{ID0}/SYSDATA/0001000f/00000000"),
        format!("/:ctrnand/data/{ID0}/SYSDAT~1/00010017/00000000"),
        format!("/:ctrnand/data/{ID0}/.sysdata.kgb-old/00010017/00000000"),
        format!("/:ctrnand/data/{ID0}/sysdata (2)/00010017/00000000"),
        format!("/:ctrnand/data\u{FF0F}{ID0}\u{FF0F}sysdata/00010017/00000000"),
        format!("/:ctrnand/data/{ID0}/sysdata/00010017"),
        "/:ctrnand/data/other/sysdata/a".to_string(),
    ];
    for path in &inside {
        assert!(is_identifying(path) && holds_identifying(path), "{path}");
        assert_eq!(guard(&delete(&[path.as_str()])), Some(Protection::ConsoleUnique), "{path}");
    }
    // Folders on the way hold them, yet are not them.
    for folder in
        ["/:ctrnand/data".to_string(), format!("/:ctrnand/data/{ID0}"), format!("/:ctrnand/data/{ID0}/sysdata")]
    {
        assert!(holds_identifying(&folder) && !is_identifying(&folder), "{folder}");
        assert_eq!(guard(&delete(&[folder.as_str()])), Some(Protection::ConsoleUnique), "{folder}");
    }
    let beside = [
        format!("/:ctrnand/data/{ID0}/extdata/00048000/f000000b/00000001"),
        format!("/:ctrnand/data/{ID0}/sysdata-old/00010017/00000000"),
        "/:ctrnand/data/sysdata/00010017/00000000".to_string(),
        "/:ctrnand/fixdata/sysdata/00010026/00000000".to_string(),
        format!("/data/{ID0}/sysdata/00010017/00000000"),
    ];
    for path in &beside {
        assert!(!is_identifying(path) && guard(&delete(&[path.as_str()])).is_none(), "{path}");
    }
}
