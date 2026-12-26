//! The Store's homebrew apps as the page asks for them.

use std::sync::Arc;

use server::homebrew::standing::Standing;
use server::homebrew::{Release, Releases};
use server::store::CheckState;
use server::store::homebrew::Apps;
use server::store::shelf::Share;
use server::titles::found::{Installed, Proof, Source};
use server::titles::ready::Readiness;

use crate::fixture::Fixture;
use crate::store::{number, refuses, store_turn};

/// Made-up apps after the two that are here.
const FILLERS: usize = 118;
const FERRY: u64 = 0x0004_0000_0F7A_0100;

fn release(name: &str, author: &str, day: &str, categories: &[&str], stars: Option<u32>) -> Release {
    Release {
        name: name.into(),
        version: "v2.4.1".into(),
        released: day.into(),
        author: author.into(),
        categories: categories.iter().map(ToString::to_string).collect(),
        licence: "mit".into(),
        stars,
        description: format!("{name}, made up."),
        app: format!("{:032x}", name.len()),
        ..Release::default()
    }
}

/// Ferry is outdated, Harbor's file is here, one is new.
fn apps() -> Apps {
    let mut releases = vec![
        release("Ferry Backup", "Dara Quill", "2026-08-03", &["utility", "save-tool"], Some(211)),
        release("Harbor \"Sync\"", "Ivo Penn", "", &["utility"], None),
    ];
    let filler = |at: usize| release(&format!("Kite {at:03}"), "Lena Brook", "2026-01-02", &["game"], Some(at as u32));
    releases.extend((0..FILLERS).map(filler));
    let found = |release, proof, standing, (version, source): (Option<&str>, Source), readiness| Installed {
        release,
        proofs: vec![proof],
        standing,
        version: version.map(String::from),
        source,
        judge: source,
        is_shared: false,
        is_told: false,
        readiness,
    };
    let here = vec![
        found(0, Proof::Title(FERRY), Standing::Outdated, (Some("2.3.0"), Source::Title), None),
        found(
            1,
            Proof::Path("/HarborSync.nds".into()),
            Standing::Unknown,
            (Some("v2.4.0"), Source::Record),
            Some(Readiness::NoTitle),
        ),
    ];
    releases.iter_mut().filter(|release| release.name == "Kite 007").for_each(|release| release.added = Some(0));
    Apps::new(&Arc::new(Releases { releases, skipped: 0 }), 1, here)
}

fn publish(fixture: &Fixture, homebrew: CheckState) {
    fixture.state.shelf().publish(Share { apps: Some(Arc::new(apps())), homebrew, ..Share::default() });
}

/// A server whose console has read the made-up apps.
fn console() -> Fixture {
    let fixture = Fixture::new();
    publish(&fixture, CheckState::Never);
    fixture
}

fn asked(fixture: &Fixture, query: &str) -> String {
    let reply = fixture.call("GET", &format!("/:api/store/homebrew?{query}"), &[], b"");
    assert_eq!((reply.status, reply.headers["cache-control"].as_str()), (200, "no-store"), "{query}");
    reply.text().to_string()
}

/// The apps' names, in order.
fn names(answer: &str) -> Vec<String> {
    let (_, rows) = answer.split_once(r#""apps":[{"key""#).unwrap_or_default();
    rows.split(r#""name":""#).skip(1).map(|row| row.split(r#"","author""#).next().unwrap().to_string()).collect()
}

fn counts(answer: &str) -> [u64; 4] {
    ["all", "installed", "updates", "new"].map(|key| number(answer, key))
}

#[test]
fn before_the_console_tells_its_apps_the_answer_is_loading() {
    let fixture = Fixture::new();
    let empty = |state: &str| {
        format!(
            r#"{{"state":"{state}","table":false,"total":0,"matched":0,"counts":{{"all":0,"installed":0,"updates":0,"new":0,"essentials":0}},"categories":[],"first":0,"apps":[]}}"#
        )
    };
    let share = |apps, homebrew| fixture.state.shelf().publish(Share { apps, homebrew, ..Share::default() });
    assert_eq!(asked(&fixture, ""), empty("loading"));
    share(None, CheckState::Checking);
    assert_eq!(asked(&fixture, ""), empty("loading"));
    let none = Some(Arc::new(Apps::default()));
    for (check, state) in [
        (CheckState::Never, "never"),
        (CheckState::Current, "never"),
        (CheckState::Checking, "checking"),
        (CheckState::Failed, "failed"),
    ] {
        share(none.clone(), check);
        assert_eq!(asked(&fixture, "first=3"), empty(state).replace(r#""first":0"#, r#""first":3"#));
    }
    for (check, state) in [(CheckState::Never, "current"), (CheckState::Failed, "failed")] {
        publish(&fixture, check);
        assert!(asked(&fixture, "count=1").starts_with(&format!(r#"{{"state":"{state}","table":true"#)));
    }
}

#[test]
fn a_row_carries_what_the_page_shows() {
    let fixture = console();
    let answer = asked(&fixture, "filter=installed");
    let ferry = r#"{"key":"0000000000000000000000000000000c","name":"Ferry Backup","author":"Dara Quill","version":"v2.4.1","installed":"2.3.0","installed_from":"title","standing_from":"title","released":"2026-08-03","stars":211,"licence":"MIT","categories":["utility","save-tool"],"standing":"update","state":null,"title":"000400000F7A0100","file":null,"told_by":"title","description":"Ferry Backup, made up."}"#;
    let harbor = r#"{"key":"0000000000000000000000000000000d","name":"Harbor \"Sync\"","author":"Ivo Penn","version":"v2.4.1","installed":"v2.4.0","installed_from":"record","standing_from":"record","released":null,"stars":null,"licence":"MIT","categories":["utility"],"standing":"installed","state":"title_missing","title":null,"file":"/HarborSync.nds","told_by":"file","description":"Harbor \"Sync\", made up."}"#;
    let head = r#"{"state":"current","table":true,"total":120,"matched":2,"counts":{"all":120,"installed":2,"updates":1,"new":1,"essentials":0},"categories":[{"name":"save-tool","apps":1},{"name":"utility","apps":2}],"first":0,"apps":"#;
    assert_eq!(answer, format!("{head}[{ferry},{harbor}]}}"));
}

#[test]
fn an_app_here_as_a_title_and_a_file_names_the_copy_that_tells() {
    let fixture = Fixture::new();
    let (title, file) = (Proof::Title(FERRY), Proof::Path("/luma/payloads/ferry.firm".into()));
    let both = r#""title":"000400000F7A0100","file":"/luma/payloads/ferry.firm","#;
    for (proofs, told) in [
        (vec![title.clone(), file.clone()], format!(r#"{both}"told_by":"title""#)),
        (vec![file, title], format!(r#"{both}"told_by":"file""#)),
        (vec![Proof::Running], r#""title":null,"file":null,"told_by":null"#.into()),
    ] {
        let here = Installed {
            release: 0,
            proofs,
            standing: Standing::Current,
            version: None,
            source: Source::File,
            judge: Source::File,
            is_shared: false,
            is_told: false,
            readiness: None,
        };
        let releases = vec![release("Ferry Backup", "Dara Quill", "", &[], None)];
        let apps = Apps::new(&Arc::new(Releases { releases, skipped: 0 }), 1, vec![here]);
        fixture.state.shelf().publish(Share { apps: Some(Arc::new(apps)), ..Share::default() });
        assert!(asked(&fixture, "").contains(&told), "{told}");
    }
}

#[test]
fn windows_join_into_the_whole_list() {
    let fixture = console();
    let window =
        |first: usize, count: usize| names(&asked(&fixture, &format!("sort=name&first={first}&count={count}")));
    let mut all = window(0, 100);
    all.extend(window(100, 100));
    assert_eq!((all.len(), all[0].as_str()), (FILLERS + 2, "Ferry Backup"));
    assert!(all.is_sorted());
    assert_eq!(window(60, 7), all[60..67]);
    assert_eq!(names(&asked(&fixture, "sort=name")), all[..50], "the count when none is named");
    for past in [all.len(), 5000] {
        let empty = asked(&fixture, &format!("first={past}"));
        assert_eq!((names(&empty).len(), number(&empty, "matched") as usize), (0, all.len()));
    }
}

#[test]
fn filters_categories_words_and_orders_are_the_requests() {
    let fixture = console();
    let new = asked(&fixture, "filter=new&category=&q=");
    assert_eq!((names(&new), counts(&new)), (vec!["Kite 007".to_string()], [120, 2, 1, 1]));
    let tools = asked(&fixture, "category=save-tool");
    assert_eq!((names(&tools), counts(&tools)), (vec!["Ferry Backup".to_string()], [1, 1, 1, 0]));
    assert!(tools.contains(r#"{"name":"game","apps":118}"#), "each category still counts its own");
    assert!(names(&asked(&fixture, "category=gone")).is_empty());
    let search = asked(&fixture, "q=BROOK++00");
    assert_eq!((names(&search).len(), counts(&search)), (11, [11, 0, 0, 1]), "000 to 009, and 100");
    assert_eq!(names(&asked(&fixture, "q=00+brook")), names(&search));
    let stars = names(&asked(&fixture, "sort=stars&count=100"));
    assert_eq!(stars[..2], ["Ferry Backup", "Kite 117"]);
    assert_eq!(names(&asked(&fixture, "sort=stars&desc=0&count=1")), ["Kite 000"]);
    assert_eq!(names(&asked(&fixture, "sort=newest&count=1")), ["Ferry Backup"]);
    assert_eq!(names(&asked(&fixture, "sort=name&desc=1&count=1")), ["Kite 117"]);
    let bad = [("filter", "not_installed"), ("filter", "play_later"), ("sort", "added"), ("sort", "publisher")];
    for (key, value) in bad.into_iter().chain([("desc", "up"), ("first", "-2"), ("count", "101")]) {
        refuses(&fixture, &format!("/:api/store/homebrew?{key}={value}"), key);
    }
    assert_eq!(fixture.call("POST", "/:api/store/homebrew", &[], b"").status, 405);
}

#[test]
fn a_published_reading_tells_pages_to_ask_again() {
    let fixture = Fixture::new();
    let turns = |fixture: &Fixture| store_turn(fixture);
    let before = turns(&fixture);
    publish(&fixture, CheckState::Never);
    let told = turns(&fixture);
    assert_ne!(told, before);
    publish(&fixture, CheckState::Checking);
    assert_ne!(turns(&fixture), told);
}
