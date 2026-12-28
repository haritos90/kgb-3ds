//! One entry opened: its details, and its scripts' checks.

use super::*;
use crate::store::details::{Shot, ShotLayout};

/// The scripts of an entry whose downloads are `downloads`.
fn scripts(downloads: &str) -> Vec<(String, Result<usize, Fault>)> {
    let text = store(1, &[&format!(r#"{{"info":{{"title":"A"}},{downloads}}}"#)]);
    let of = |script: crate::store::details::Script| (script.name, script.plan.map(|plan| plan.steps.len()));
    open(&text, 0).details.scripts.into_iter().map(of).collect()
}

/// Why a script of the one step `step` is refused.
fn refusal(step: &str) -> Option<Fault> {
    let found = scripts(&format!(r#""a":[{step}]"#));
    found.into_iter().next().unwrap().1.err()
}

/// The same step through a signed details file.
fn signed_refusal(cells: &[&str]) -> Option<Fault> {
    let fields: Vec<String> = cells[1..].iter().map(ToString::to_string).collect();
    Step::parse(cells[0], &fields).err()
}

#[test]
fn an_app_opens_with_all_it_says() {
    let App { release, details } = open(&store(5, &[&entry("Paper"), FULL]), 1);
    assert_eq!(release.name, "Relay é 🎮");
    assert_eq!(
        (release.licence.as_str(), release.description.as_str()),
        ("MIT  License", "Relays things at 10:30 daily")
    );
    assert_eq!(
        (details.wiki.as_deref(), details.before.as_deref()),
        (Some("https://example.org/wiki"), Some("Read\nthis"))
    );
    assert_eq!(details.notes, "# Notes\n one");
    let shot =
        |link: &str, caption: &str| Shot { link: link.into(), caption: caption.into(), layout: ShotLayout::Auto };
    assert_eq!(details.shots, [shot("https://example.org/a.png", "Menu"), shot("https://example.org/b.png", "none")]);
    assert!(details.saves.is_empty());
    let [cia, nds] = &details.scripts[..] else { panic!("{:?}", details.scripts) };
    assert_eq!((cia.name.as_str(), cia.size.as_deref(), cia.build.as_deref()), ("Relay.cia", None, None));
    let steps = &cia.plan.as_ref().unwrap().steps;
    assert!(matches!(&steps[0], Step::Release { project, takes_prereleases: true, .. } if project == "oakes/relay"));
    assert_eq!((steps.len(), nds.name.as_str()), (3, "Relay.nds"));
    assert_eq!((nds.size.as_deref(), nds.build.as_deref()), (Some("2 MiB"), Some("nightly")));
    let wanted = Step::Download { link: "https://files.example.org/relay.nds".into(), to: "/relay.nds".into() };
    assert_eq!(nds.plan.as_ref().unwrap().steps, [wanted]);
}

#[test]
fn links_that_are_not_encrypted_are_left_out() {
    let of = |link: &str| {
        let text = format!(r#"{{"info":{{"title":"A","wiki":"{link}","screenshots":[{{"url":"{link}"}}]}}}}"#);
        let details = open(&store(1, &[&text]), 0).details;
        (details.wiki.is_some(), details.shots.len())
    };
    assert_eq!(of("https://example.org/a"), (true, 1));
    for link in ["http://example.org/a", "https://me:word@example.org/a", "javascript:alert(1)", "example.org"] {
        assert_eq!(of(link), (false, 0), "{link}");
    }
}

#[test]
fn a_store_script_is_refused_for_what_a_signed_one_is() {
    let cases: [(&str, &[&str]); 16] = [
        (
            r#"{"type":"downloadFile","file":"http://example.org/a","output":"/a"}"#,
            &["downloadFile", "file", "http://example.org/a", "output", "/a"],
        ),
        (
            r#"{"type":"downloadFile","file":"https://example.org/a","output":"a"}"#,
            &["downloadFile", "file", "https://example.org/a", "output", "a"],
        ),
        (
            r#"{"type":"downloadFile","file":"https://example.org/a","output":"/3ds/kgb/settings.ini"}"#,
            &["downloadFile", "file", "https://example.org/a", "output", "/3ds/kgb/settings.ini"],
        ),
        (
            r#"{"type":"downloadFile","file":"https://example.org/a","output":"/3ds/kgb/stores-v1"}"#,
            &["downloadFile", "file", "https://example.org/a", "output", "/3ds/kgb/stores-v1"],
        ),
        (
            r#"{"type":"deleteFile","file":"/3ds/kgb/stores/0.index"}"#,
            &["deleteFile", "file", "/3ds/kgb/stores/0.index"],
        ),
        (r#"{"type":"deleteFile","file":"/Nintendo 3DS/a"}"#, &["deleteFile", "file", "/Nintendo 3DS/a"]),
        (r#"{"type":"deleteFile","file":"/a/../b"}"#, &["deleteFile", "file", "/a/../b"]),
        (r#"{"type":"rmdir","directory":"/"}"#, &["rmdir", "directory", "/"]),
        (
            r#"{"type":"downloadRelease","repo":"a","file":"x","output":"/x"}"#,
            &["downloadRelease", "repo", "a", "file", "x", "output", "/x"],
        ),
        (
            r#"{"type":"downloadRelease","repo":"a/b","file":"(x","output":"/x"}"#,
            &["downloadRelease", "repo", "a/b", "file", "(x", "output", "/x"],
        ),
        (
            r#"{"type":"downloadRelease","repo":"a/b","file":"x","output":"/x","includePrereleases":1}"#,
            &["downloadRelease", "repo", "a/b", "file", "x", "output", "/x", "includePrereleases", "1"],
        ),
        (
            r#"{"type":"downloadRelease","repo":"a/b","file":"x","output":"/x","includePrereleases":null}"#,
            &["downloadRelease", "repo", "a/b", "file", "x", "output", "/x", "includePrereleases", ""],
        ),
        (r#"{"type":"skip","count":-1}"#, &["skip", "count", "-1"]),
        (r#"{"type":"promptMessage","message":"Go on?"}"#, &["promptMessage", "message", "Go on?"]),
        (r#"{"type":"bootTitle","TitleID":"1"}"#, &["bootTitle", "TitleID", "1"]),
        (r#"{"file":"/a"}"#, &["", "file", "/a"]),
    ];
    for (step, cells) in cases {
        let refused = refusal(step);
        assert!(refused.is_some(), "{step}");
        assert_eq!(refused, signed_refusal(cells), "{step}");
    }
}

#[test]
fn a_script_of_an_added_store_reaches_no_start_up_path() {
    for step in [
        r#"{"type":"downloadFile","file":"https://example.org/a","output":"/luma/payloads/a.firm"}"#,
        r#"{"type":"extractFile","file":"/a.zip","input":"","output":"/gm9/"}"#,
        r#"{"type":"move","old":"/boot.firm","new":"/a"}"#,
        r#"{"type":"rmdir","directory":"/luma/payloads"}"#,
    ] {
        assert_eq!(refusal(step).map(|fault| fault.failure), Some(Failure::ScriptUnsigned), "{step}");
        let entry = format!(r#"{{"info":{{"title":"A"}},"a":[{step}]}}"#);
        let signed = App::read(&mut entry.as_bytes(), &Origin::Table).unwrap();
        assert!(signed.details.scripts[0].plan.is_ok(), "{step}");
    }
}

#[test]
fn a_step_of_more_fields_than_any_kind_knows_is_refused() {
    let step = |count: usize| {
        let others: Vec<String> = (0..count).map(|at| format!(r#""{}":0,"#, at / 2)).collect();
        format!(r#"{{{}"type":"skip","count":1}}"#, others.concat())
    };
    assert_eq!((refusal(&step(7)), refusal(&step(8))), (None, Some(Failure::ScriptStep.into())));
    // What follows it in the entry is still read.
    let found = scripts(&format!(r#""a":[{}],"b":[{}]"#, step(9000), step(0)));
    assert_eq!(found, [("a".into(), Err(Failure::ScriptStep.into())), ("b".into(), Ok(1))]);
}

#[test]
fn an_app_keeps_so_many_patterns_and_no_more() {
    let step = |input: &str| format!(r#"{{"type":"extractFile","file":"/a.zip","input":"{input}","output":"/a"}}"#);
    // Seven parts: one place of six runs.
    let spaces = r"\\s".repeat(8);
    let script = |count: usize, input: &str| format!("[{}]", vec![step(input); count].join(","));
    let kept = |second: usize| {
        let steps = [(64, spaces.as_str()), (second, &spaces), (9, "x"), (8, "x")];
        let entry: Vec<String> = steps
            .iter()
            .enumerate()
            .map(|(at, (count, input))| format!(r#""{at}":{}"#, script(*count, input)))
            .collect();
        scripts(&entry.join(",")).into_iter().map(|(_, plan)| plan.map_err(|fault| fault.failure)).collect::<Vec<_>>()
    };
    let refused = Err(Failure::ScriptPattern);
    assert_eq!(kept(9), [Ok(64), Ok(9), refused, Ok(8)], "to the last part");
    // One refused takes none of the room.
    assert_eq!(kept(10), [Ok(64), refused, Ok(9), Ok(8)]);
}

#[test]
fn a_nested_value_never_reads_as_a_field_left_out() {
    let step = r#"{"type":"downloadRelease","repo":"a/b","file":"x","output":"/x","includePrereleases":{"a":[true]}}"#;
    assert!(refusal(step).is_some());
    assert!(refusal(r#"{"type":["skip"],"count":1}"#).is_some() && refusal(r#"{"type":"skip","count":[1]}"#).is_some());
    assert!(refusal(r#""installCia""#).is_some() && refusal("[]").is_some() && refusal("null").is_some());
}

#[test]
fn one_refused_step_refuses_the_script_and_no_other() {
    let good = r#"{"type":"deleteFile","file":"/a"}"#;
    let bad = r#"{"type":"unknown"}"#;
    let found = scripts(&format!(r#""a":[{good},{bad}],"b":[{good}],"c":[],"d":{{"script":[{good},{good}]}}"#));
    let outcome = |at: usize| found[at].1.as_ref().map_err(|fault| fault.failure);
    assert_eq!([outcome(0), outcome(2)], [Err(Failure::ScriptStep); 2]);
    assert_eq!([outcome(1), outcome(3)], [Ok(&1), Ok(&2)]);
}

#[test]
fn scripts_and_steps_are_bounded_as_signed_ones() {
    let step = r#"{"type":"deleteFile","file":"/a"}"#;
    let steps = |count: usize| scripts(&format!(r#""a":[{}]"#, vec![step; count].join(","))).remove(0).1;
    assert_eq!((steps(64), steps(65).is_err()), (Ok(64), true));
    let many: Vec<String> = (0..40).map(|at| format!(r#""{at}":[{step}]"#)).collect();
    assert_eq!(scripts(&many.join(",")).len(), 32);
    let long = "x".repeat(241);
    assert_eq!(scripts(&format!(r#""{long}":[{step}],"":[{step}],"a":[{step}]"#)).len(), 1);
}

#[test]
fn long_texts_are_cut_and_long_links_dropped() {
    let (notes, before, link) =
        ("é".repeat(60_000), "b".repeat(2000), format!("https://example.org/{}", "l".repeat(1100)));
    let text = format!(
        r#"{{"info":{{"title":"A","releasenotes":"{notes}","preinstall_message":"{before}","wiki":"{link}","author":"{before}",
        "description":"{before}","version":"{before}","screenshots":[{{"url":"{link}"}},{{"url":"https://example.org/a","description":"{before}"}}]}}}}"#
    );
    let App { release, details } = open(&store(1, &[&text]), 0);
    assert_eq!((details.notes.len(), details.before.unwrap().len()), (64 << 10, 1024));
    assert_eq!((release.author.len(), release.version.len(), release.description.len()), (240, 0, 1024));
    assert_eq!((details.wiki, details.shots.len(), details.shots[0].caption.len()), (None, 1, 240));
}

#[test]
fn an_entry_is_read_from_its_first_byte_to_its_last() {
    let text = entry("Paper");
    assert!(App::read(&mut text.as_bytes(), &added()).is_ok());
    for wrong in [&text[1..], &text[..text.len() - 1], &format!("{text}x"), "[]", "{}", r#"{"a":[]}"#] {
        assert!(App::read(&mut wrong.as_bytes(), &added()).is_err());
    }
}
