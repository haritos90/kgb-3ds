use super::*;

/// A step of `kind`; `fields` alternates names and values.
fn step(kind: &str, fields: &[&str]) -> Result<Step, Fault> {
    let fields: Vec<String> = fields.iter().map(|field| (*field).into()).collect();
    Step::parse(kind, &fields)
}

fn plan(steps: &[(&str, &[&str])]) -> Plan {
    let steps = steps.iter().map(|(kind, fields)| step(kind, fields).unwrap()).collect();
    Plan { steps, ..Plan::default() }
}

fn refused(failure: Failure, detail: &str) -> Result<Step, Fault> {
    Err(Fault { failure, detail: Some(detail.into()) })
}

/// Every kind this console runs, with the fields it needs.
const WHOLE: [(&str, &[&str]); 10] = [
    ("downloadFile", &["file", "https://example.com/a.zip", "output", "/a.zip"]),
    ("downloadRelease", &["file", "a.zip", "output", "/a.zip", "repo", "sample/app"]),
    ("extractFile", &["file", "/a.zip", "input", "^3ds", "output", "/3ds"]),
    ("installCia", &["file", "/a.cia"]),
    ("deleteFile", &["file", "/a.zip"]),
    ("move", &["old", "/a", "new", "/b"]),
    ("mkdir", &["directory", "/a/"]),
    ("rmdir", &["directory", "/a"]),
    ("promptMessage", &["message", "Go on?", "count", "2"]),
    ("skip", &["count", "1"]),
];

#[test]
fn every_kind_reads_its_fields() {
    let output = Output::parse("/3ds").unwrap();
    let wanted = [
        Step::Download { link: "https://example.com/a.zip".into(), to: "/a.zip".into() },
        Step::Release {
            project: "sample/app".into(),
            file: Pattern::parse("a.zip").unwrap(),
            to: "/a.zip".into(),
            takes_prereleases: false,
        },
        Step::Extract { archive: "/a.zip".into(), members: Pattern::parse("^3ds").unwrap(), to: output },
        Step::Install { package: "/a.cia".into() },
        Step::Delete { path: "/a.zip".into() },
        Step::Move { from: "/a".into(), to: "/b".into() },
        Step::MakeFolder { path: "/a".into() },
        Step::RemoveFolder { path: "/a".into() },
        Step::Ask { question: "Go on?".into(), passes: 2, name: None },
        Step::Skip { steps: 1 },
    ];
    for ((kind, fields), wanted) in WHOLE.into_iter().zip(wanted) {
        assert_eq!(step(kind, fields), Ok(wanted), "{kind}");
    }
}

#[test]
fn a_missing_field_is_named() {
    for (kind, fields) in WHOLE {
        for at in (0..fields.len()).step_by(2) {
            let mut fewer = fields.to_vec();
            let name = fewer.drain(at..at + 2).next().unwrap();
            assert_eq!(step(kind, &fewer), refused(Failure::ScriptStep, &format!("{kind} {name}")));
        }
    }
}

#[test]
fn a_kind_not_run_is_named() {
    for kind in ["copy", "exit", "bootTitle", "", "DownloadFile"] {
        assert_eq!(step(kind, &["file", "/a"]), refused(Failure::ScriptStep, kind));
    }
}

#[test]
fn fields_not_known_are_passed_over() {
    assert!(step("extractFile", &["file", "/a.zip", "input", "", "output", "/", "message", "Wait"]).is_ok());
    // A field cut from its value is no field.
    assert_eq!(step("installCia", &["file"]), refused(Failure::ScriptStep, "installCia file"));
}

#[test]
fn a_link_is_encrypted_short_and_without_credentials() {
    assert_eq!(link("https://example.com:8443/a?b=1"), Ok("https://example.com:8443/a?b=1".into()));
    let failure = |text: &str| link(text).unwrap_err().failure;
    assert_eq!(link("http://example.com/a").unwrap_err().detail.as_deref(), Some("example.com"));
    assert_eq!(failure("http://example.com/a"), Failure::NotEncrypted);
    assert_eq!(failure("https://user:word@example.com/a"), Failure::LinkCredentials);
    assert_eq!(failure("https://example.com@192.168.1.9/a"), Failure::LinkCredentials);
    assert_eq!(failure("ftp://example.com/a"), Failure::LinkUnsupported);
    for text in ["", "example.com/a", "https://", "https://exam ple.com/", "https://example.com/a\nb"] {
        assert_eq!(failure(text), Failure::LinkInvalid, "{text:?}");
    }
    let start = "https://example.com/";
    let long = |bytes: usize| format!("{start}{}", "a".repeat(bytes - start.len()));
    assert!(link(&long(MOST_LINK_BYTES)).is_ok());
    assert_eq!(failure(&long(MOST_LINK_BYTES + 1)), Failure::LinkTooLong);
    assert_eq!(failure_of("downloadFile", &["file", "http://example.com/a", "output", "/a"]), Failure::NotEncrypted);
}

fn failure_of(kind: &str, fields: &[&str]) -> Failure {
    step(kind, fields).unwrap_err().failure
}

#[test]
fn a_question_and_every_reason_show_plain_letters() {
    let question = step("promptMessage", &["message", "Go\u{202e}\n\n\non?\u{1b}", "count", "0", "name", "a\nb"]);
    assert_eq!(question, Ok(Step::Ask { question: "Go\non?".into(), passes: 0, name: Some("a b".into()) }));
    let hidden = ["message", "\u{202e}\n", "count", "0"];
    assert_eq!(step("promptMessage", &hidden), refused(Failure::ScriptStep, "promptMessage message"));
    assert_eq!(step("co\u{202e}py\n", &[]), refused(Failure::ScriptStep, "copy"));
    assert_eq!(step(&"a".repeat(9000), &[]).unwrap_err().detail.unwrap().len(), 240);
    let pattern = ["file", "/a.zip", "input", "(\u{7}\n\na", "output", "/"];
    assert_eq!(step("extractFile", &pattern), refused(Failure::ScriptPattern, "( a"));
}

#[test]
fn a_plan_tells_what_it_does_to_old_files() {
    let all = plan(&[
        WHOLE[0],
        ("downloadFile", &["file", "https://example.com/a", "output", "/a"]),
        ("extractFile", &["file", "/a.zip", "input", "", "output", "/"]),
        ("extractFile", &["file", "/a.zip", "input", "", "output", "/3ds/"]),
        WHOLE[4],
        ("move", &["old", "/b", "new", "/c"]),
        ("rmdir", &["directory", "/d"]),
        ("rmdir", &["directory", "/d"]),
        ("deleteFile", &["file", "/e"]),
        WHOLE[6],
    ]);
    let moved = Effect::Moves { from: "/b", to: "/c" };
    let rest = [Effect::Covers("/a"), Effect::Fills("/"), Effect::Fills("/3ds"), moved, Effect::Removes("/d")];
    let wanted = [&rest[..], &[Effect::Deletes("/e")]].concat();
    assert_eq!(all.effects(), wanted, "a file made and deleted is no one's");
    // Passed over, the delete leaves the download there.
    let kept = plan(&[WHOLE[0], ("skip", &["count", "1"]), WHOLE[4]]);
    assert_eq!(kept.effects(), [Effect::Covers("/a.zip"), Effect::Deletes("/a.zip")]);
}

#[test]
fn the_longest_script_tells_each_effect_once_whatever_its_case() {
    let long = "a".repeat(200);
    let paths: Vec<String> = (0..MOST_STEPS / 4).map(|at| format!("/{long}/{at:02}.CIA")).collect();
    let lower: Vec<String> = paths.iter().map(|path| path.to_lowercase()).collect();
    let mut steps = Vec::new();
    for (at, (path, lower)) in paths.iter().zip(&lower).enumerate() {
        let download = Step::Download { link: "https://example.com/a.cia".into(), to: path.clone() };
        // Scratch when even, else deleted before too.
        let delete = Step::Delete { path: lower.clone() };
        steps.extend(if at % 2 == 0 { vec![download, delete] } else { vec![delete.clone(), download, delete] });
    }
    let wanted: Vec<Effect<'_>> =
        (1..paths.len()).step_by(2).flat_map(|at| [Effect::Deletes(&lower[at]), Effect::Covers(&paths[at])]).collect();
    assert!(steps.len() <= MOST_STEPS);
    assert_eq!(Plan { steps, ..Plan::default() }.effects(), wanted);
}

#[test]
fn a_rar_archive_is_refused_by_its_name() {
    for name in ["/a.rar", "/s/B.RAR"] {
        let fields = ["file", name, "input", "", "output", "/"];
        assert_eq!(step("extractFile", &fields), refused(Failure::ScriptRar, name));
    }
    assert_eq!((format("/a.7z"), format("/a.txt")), (Ok(Some(Format::SevenZip)), Ok(None)));
}

#[test]
fn a_script_names_no_path_that_its_store_may_not_change() {
    let added = Origin::Added("https://example.org/store".into());
    let check = |kind: &str, fields: &[&str], from: &Origin| {
        let plan = plan(&[(kind, fields), ("skip", &["count", "0"])]);
        plan.check(from).map_err(|fault| (fault.failure, fault.detail.unwrap()))
    };
    let link = "https://example.com/a";
    let of = |path: &'static str| -> [(&str, Vec<&str>); 9] {
        [
            ("downloadFile", vec!["file", link, "output", path]),
            ("downloadRelease", vec!["repo", "a/b", "file", "c", "output", path]),
            ("extractFile", vec!["file", "/a.zip", "input", "", "output", path]),
            ("extractFile", vec!["file", path, "input", "", "output", "/"]),
            ("installCia", vec!["file", path]),
            ("deleteFile", vec!["file", path]),
            ("move", vec!["old", path, "new", "/a"]),
            ("move", vec!["old", "/a", "new", path]),
            ("rmdir", vec!["directory", path]),
        ]
    };
    let own = [
        "/luma/titles/000400000F3D5E00/code.ips",
        "/luma/plugins/a.3gx",
        "/luma/plugins/default.3gx",
        "/luma/plugins/user_param.bin",
    ];
    for path in ["/boot.firm", "/luma/x", "/gm9/scripts", "/3ds/A/b.firm"].into_iter().chain(own) {
        for (kind, fields) in of(path) {
            assert_eq!(check(kind, &fields, &added), Err((Failure::ScriptUnsigned, path.into())), "{kind} {fields:?}");
            assert_eq!(check(kind, &fields, &Origin::Table), Ok(()), "{kind} {fields:?}");
        }
    }
    for path in ["/luma/plugins/0004000000000100/a.3gx", "/luma/plugins"] {
        for (kind, fields) in of(path) {
            assert_eq!(check(kind, &fields, &added), Ok(()), "{kind} {fields:?}");
        }
    }
}

#[test]
fn every_path_of_a_step_is_checked() {
    let closed = "/3ds/kgb/settings.ini";
    let cases: [(&str, &[&str]); 9] = [
        ("downloadFile", &["file", "https://example.com/a", "output", closed]),
        ("downloadRelease", &["file", "a", "output", closed, "repo", "a/b"]),
        ("extractFile", &["file", closed, "input", "", "output", "/"]),
        ("extractFile", &["file", "/a.zip", "input", "", "output", closed]),
        ("installCia", &["file", closed]),
        ("deleteFile", &["file", closed]),
        ("move", &["old", closed, "new", "/a"]),
        ("move", &["old", "/a", "new", closed]),
        ("rmdir", &["directory", closed]),
    ];
    for (kind, fields) in cases {
        assert_eq!(step(kind, fields), refused(Failure::ScriptPath, closed), "{kind}");
    }
    assert_eq!(failure_of("mkdir", &["directory", closed]), Failure::ScriptPath);
}

#[test]
fn a_pattern_not_matched_here_is_refused() {
    let fields = ["file", "/a.zip", "input", "(a|b)", "output", "/"];
    assert_eq!(step("extractFile", &fields), refused(Failure::ScriptPattern, "(a|b)"));
    let fields = ["file", "a{2}", "output", "/a", "repo", "a/b"];
    assert_eq!(step("downloadRelease", &fields), refused(Failure::ScriptPattern, "a{2}"));
}

#[test]
fn a_project_is_an_account_and_a_name() {
    let of = |project: &str| step("downloadRelease", &["file", "a", "output", "/a", "repo", project]);
    assert!(of("sample-dev/Sample.App_2").is_ok());
    let long = format!("a/{}", "b".repeat(MOST_PROJECT_BYTES - 1));
    for project in ["", "sample", "/app", "sample/", "a/b/c", "../app", "a/..", "a/b?c", "a/b#c", "a b/c", &long] {
        assert_eq!(of(project), refused(Failure::ScriptStep, "downloadRelease repo"), "{project}");
    }
}

#[test]
fn counts_and_flags_are_plain() {
    for count in ["", "-1", "+1", "a", "1.5", "99999999999999999999999"] {
        assert_eq!(step("skip", &["count", count]), refused(Failure::ScriptStep, "skip count"), "{count}");
    }
    let of =
        |flag: &str| step("downloadRelease", &["file", "a", "output", "/a", "repo", "a/b", "includePrereleases", flag]);
    let takes = |flag: &str| matches!(of(flag), Ok(Step::Release { takes_prereleases: true, .. }));
    assert!(takes("true") && !takes("false") && of("yes").is_err());
}

#[test]
fn a_question_and_its_name_are_bounded() {
    let of = |question: usize, name: usize| {
        step("promptMessage", &["message", &"a".repeat(question), "count", "0", "name", &"b".repeat(name)])
    };
    assert!(of(MOST_QUESTION_BYTES, MOST_ANSWER_BYTES).is_ok());
    assert!(of(MOST_QUESTION_BYTES + 1, 1).is_err() && of(1, MOST_ANSWER_BYTES + 1).is_err());
}

const DOWNLOAD: (&str, &[&str]) = ("downloadFile", &["file", "https://example.com/a", "output", "/a.cia"]);
const DELETE: (&str, &[&str]) = ("deleteFile", &["file", "/A.cia"]);

fn is_scratch(plan: &Plan, path: &str) -> bool {
    plan.scratches().contains(&folded(path))
}

#[test]
fn a_file_made_and_later_deleted_is_scratch() {
    let whole = plan(&[DOWNLOAD, ("installCia", &["file", "/a.cia"]), DELETE]);
    assert!(
        is_scratch(&whole, "/a.cia") && whole.is_deleted_after(1, "/a.cia") && !whole.is_deleted_after(3, "/a.cia")
    );
    assert!(!is_scratch(&whole, "/b.cia"));
    // Kept, or gone before it is made.
    assert!(!is_scratch(&plan(&[DOWNLOAD]), "/a.cia"));
    assert!(!is_scratch(&plan(&[DELETE, DOWNLOAD]), "/a.cia"));
    assert!(!is_scratch(&plan(&[DELETE]), "/a.cia"));
    assert!(!is_scratch(&plan(&[DELETE, DOWNLOAD, DELETE]), "/a.cia"));
    // Made again, or moved in between.
    assert!(!is_scratch(&plan(&[DOWNLOAD, DELETE, DOWNLOAD]), "/a.cia"));
    assert!(!is_scratch(&plan(&[DOWNLOAD, ("move", &["old", "/A.cia", "new", "/b.cia"]), DELETE]), "/a.cia"));
}

#[test]
fn a_file_that_one_answer_leaves_or_takes_is_not_scratch() {
    let skip = ("skip", &["count", "1"][..]);
    let ask = ("promptMessage", &["message", "Go on?", "count", "1"][..]);
    let end = ("promptMessage", &["message", "Go on?", "count", "0"][..]);
    for passing in [skip, ask] {
        for steps in [[passing, DOWNLOAD, DELETE], [DOWNLOAD, passing, DELETE]] {
            assert!(!is_scratch(&plan(&steps), "/a.cia"), "{steps:?}");
        }
        assert!(is_scratch(&plan(&[DOWNLOAD, DELETE, passing]), "/a.cia"), "{passing:?}");
    }
    assert!(!is_scratch(&plan(&[DOWNLOAD, end, DELETE]), "/a.cia"), "a No ends it with the file there");
    assert!(is_scratch(&plan(&[end, DOWNLOAD, DELETE]), "/a.cia"));
}

#[test]
fn what_a_script_brings_and_removes_around_a_question_is_scratch() {
    let member =
        |from: &'static str, to: &'static str| ("extractFile", vec!["file", "/a.7z", "input", from, "output", to]);
    let steps = [
        ("downloadRelease", vec!["repo", "a/b", "file", "a.7z", "output", "/a.7z"]),
        member("^_menu", "/_menu"),
        member("^Menu.cia", "/Menu.cia"),
        ("installCia", vec!["file", "/Menu.cia"]),
        ("deleteFile", vec!["file", "/Menu.cia"]),
        ("promptMessage", vec!["message", "Add folders?", "count", "1"]),
        member("^games", "/games"),
        ("deleteFile", vec!["file", "/a.7z"]),
    ];
    let steps: Vec<(&str, &[&str])> = steps.iter().map(|(kind, fields)| (*kind, fields.as_slice())).collect();
    assert_eq!(plan(&steps).effects(), [Effect::Fills("/_menu"), Effect::Fills("/games")]);
}

#[test]
fn a_member_put_at_its_own_path_can_be_scratch() {
    let whole = plan(&[
        ("extractFile", &["file", "/a.zip", "input", "^a.cia", "output", "/a.cia"]),
        ("installCia", &["file", "/a.cia"]),
        DELETE,
    ]);
    assert!(is_scratch(&whole, "/a.cia"));
}

#[test]
fn what_an_archive_fills_is_told_unless_the_script_reads_it_as_one_file() {
    let fill = |to: &'static str| ("extractFile", vec!["file", "/a.zip", "input", "", "output", to]);
    let delete = |path: &'static str| ("deleteFile", vec!["file", path]);
    let install = |path: &'static str| ("installCia", vec!["file", path]);
    let unpack = |path: &'static str| ("extractFile", vec!["file", path, "input", "", "output", "/b"]);
    let cases = [
        (vec![fill("/3ds/lamp"), delete("/3ds/lamp")], true),
        (vec![fill("/3ds/lamp/"), delete("/3DS/Lamp")], true),
        // No folder of programs passes for a package.
        (vec![fill("/3ds/lamp"), install("/3ds/lamp"), delete("/3ds/lamp")], true),
        (vec![fill("/lamp.cia"), delete("/lamp.cia")], true),
        (vec![fill("/lamp.cia"), delete("/lamp.cia"), install("/lamp.cia")], true),
        (vec![fill("/lamp.cia"), fill("/lamp.cia"), install("/lamp.cia"), delete("/lamp.cia")], true),
        (vec![fill("/lamp.cia"), install("/LAMP.cia"), delete("/lamp.cia")], false),
        (vec![fill("/lamp.7z"), unpack("/lamp.7z"), delete("/lamp.7z")], false),
    ];
    for (steps, is_told) in cases {
        let steps: Vec<(&str, &[&str])> = steps.iter().map(|(kind, fields)| (*kind, fields.as_slice())).collect();
        let whole = plan(&steps);
        let is_filled = |effect: &Effect<'_>| matches!(effect, Effect::Fills(path) if *path != "/b");
        assert_eq!(whole.effects().iter().any(is_filled), is_told, "{steps:?}");
    }
    let guarded = plan(&[
        ("extractFile", &["file", "/a.zip", "input", "", "output", "/luma/payloads"]),
        ("deleteFile", &["file", "/luma/payloads"]),
    ]);
    assert_eq!(guarded.guarded(), ["/luma/payloads"]);
}

#[test]
fn a_folder_named_like_a_package_is_filled() {
    for to in ["/lamp.cia", "/luma/lamp.zip"] {
        let read = if to.ends_with("cia") { "installCia" } else { "extractFile" };
        let fields = ["file", to, "input", "", "output", "/b"];
        let whole = plan(&[
            ("extractFile", &["file", "/a.zip", "input", "", "output", to]),
            (read, if read == "installCia" { &fields[..2] } else { &fields }),
            ("deleteFile", &["file", to]),
        ]);
        let tells = |plan: &Plan| (plan.effects().contains(&Effect::Fills(to)), plan.guarded().contains(&to));
        assert_eq!(tells(&whole.clone().on_card(|_| false)), (false, false), "{to}");
        assert_eq!(tells(&whole.on_card(|path| path == to)), (true, to.starts_with("/luma")), "{to}");
    }
}

#[test]
fn guarded_paths_are_named_once_and_scratch_never() {
    let whole = plan(&[
        ("downloadFile", &["file", "https://example.com/a", "output", "/a.firm"]),
        ("extractFile", &["file", "/a.zip", "input", "^boot.firm", "output", "/boot.firm"]),
        ("extractFile", &["file", "/a.zip", "input", "^config", "output", "/config"]),
        ("move", &["old", "/BOOT.firm", "new", "/luma/payloads/b.firm"]),
        ("mkdir", &["directory", "/gm9/scripts"]),
        ("rmdir", &["directory", "/luma/titles/0004000000000100"]),
        ("deleteFile", &["file", "/luma/config.ini"]),
        ("deleteFile", &["file", "/a.firm"]),
    ]);
    assert_eq!(whole.guarded(), ["/boot.firm", "/luma/payloads/b.firm", "/gm9/scripts", "/luma/config.ini"]);
}
