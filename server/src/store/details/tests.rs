use super::*;

const STEPS: &str = "step\tdownloadFile\tfile\thttps://example.com/a.cia\toutput\t/a.cia\n\
    step\tinstallCia\tfile\t/a.cia\nstep\tdeleteFile\tfile\t/a.cia\n";

/// Reads `text` under its true name.
fn read(text: &str) -> Result<Details, Fault> {
    Details::read(text.as_bytes(), &name_of(text.as_bytes()))
}

fn failure(text: &str) -> Failure {
    read(text).unwrap_err().failure
}

#[test]
fn every_line_kind_reads() {
    let text = format!(
        "wiki\thttps://example.com/wiki\nbefore\tRead this\\nfirst\nnotes\t# One\\r\\n\\ttwo\\\\three\n\
        shot\thttps://example.com/a.png\tThe menu\nshot\thttps://example.com/b.png\t\n\
        save\t3dsx\tsdmc:/3ds/Sample/\t*.sav\t*.bak|log/\tprogress\tyes\tsource\n\
        script\tSample.cia\tsize\t3 MiB\ttype\tprerelease\n{STEPS}\
        script\tSample.3dsx\n\
        step\tdownloadFile\tfile\thttps://example.com/a.3dsx\toutput\t%3DSX%/a.3dsx\n"
    );
    let details = read(&text).unwrap();
    assert_eq!(details.wiki.as_deref(), Some("https://example.com/wiki"));
    assert_eq!(details.before.as_deref(), Some("Read this\nfirst"));
    assert_eq!(details.notes, "# One\n two\\three");
    let shot =
        |link: &str, caption: &str| Shot { link: link.into(), caption: caption.into(), layout: ShotLayout::Auto };
    assert_eq!(details.shots, [shot("https://example.com/a.png", "The menu"), shot("https://example.com/b.png", "")]);
    let save = &details.saves[0];
    let fields = [&save.form, &save.path, &save.files, &save.not_save, &save.holds, &save.makes_folder, &save.trust];
    assert_eq!(fields, ["3dsx", "/3ds/Sample/", "*.sav", "*.bak|log/", "progress", "yes", "source"]);
    let [first, second] = &details.scripts[..] else { panic!("{:?}", details.scripts) };
    assert_eq!((first.name.as_str(), first.size.as_deref()), ("Sample.cia", Some("3 MiB")));
    assert_eq!((first.build.as_deref(), first.plan.as_ref().unwrap().steps.len()), (Some("prerelease"), 3));
    assert_eq!((second.size.as_deref(), second.build.as_deref()), (None, None));
    assert_eq!(second.plan.as_ref().unwrap().steps.len(), 1);
}

#[test]
fn only_the_named_bytes_are_read() {
    let text = format!("script\ta\n{STEPS}");
    let name = name_of(text.as_bytes());
    assert_eq!(name.len(), NAME_DIGITS);
    assert!(Details::read(text.as_bytes(), &name).is_ok());
    assert!(Details::read(text.as_bytes(), &name.to_uppercase()).is_ok());
    let mismatch = |bytes: &[u8], name: &str| Details::read(bytes, name).unwrap_err().failure;
    let changed = text.replace("a.cia", "b.cia");
    assert_eq!(mismatch(changed.as_bytes(), &name), Failure::DetailsMismatch);
    // A cut file is another file.
    for end in 0..text.len() {
        assert_eq!(mismatch(&text.as_bytes()[..end], &name), Failure::DetailsMismatch, "{end}");
    }
    for wrong in ["", &name[..NAME_DIGITS - 1], &format!("{name}0")] {
        assert_eq!(mismatch(text.as_bytes(), wrong), Failure::DetailsMismatch, "{wrong}");
    }
}

#[test]
fn a_wrong_escape_refuses_the_file() {
    for line in ["notes\ta\\", "notes\ta\\x", "script\ta\\0", "step\tinstallCia\tfile\t/a\\"] {
        assert_eq!(failure(&format!("script\ta\n{STEPS}{line}\n")), Failure::InvalidReply, "{line}");
    }
    assert_eq!(Details::read(b"notes\t\xFF\n", &name_of(b"notes\t\xFF\n")), Err(Failure::InvalidReply.into()));
}

#[test]
fn later_line_kinds_are_passed_over() {
    let details = read(&format!("licence\ta\\x\n\nscript\ta\n{STEPS}later\n")).unwrap();
    assert_eq!(details.scripts.len(), 1);
}

#[test]
fn a_known_line_without_its_cells_refuses_the_file() {
    for line in ["wiki", "before", "notes", "shot", "script", "save\tcia\t/a\t*\t\tprogress\tyes"] {
        assert_eq!(failure(line), Failure::InvalidReply, "{line}");
    }
    // A step needs a script to belong to.
    assert_eq!(failure(STEPS), Failure::InvalidReply);
}

#[test]
fn a_file_has_a_largest_size() {
    let of = |bytes: usize| format!("notes\t{}", "a".repeat(bytes - "notes\t".len()));
    assert!(read(&of(MOST_FILE_BYTES)).is_ok());
    assert_eq!(failure(&of(MOST_FILE_BYTES + 1)), Failure::ReplyTooLarge);
}

#[test]
fn lines_and_texts_are_bounded() {
    let script = format!("script\ta\n{STEPS}");
    let cases: [(&dyn Fn(usize) -> String, usize); 7] = [
        (&|count| script.repeat(count), MOST_SCRIPTS),
        (&|count| "shot\thttps://example.com/a\ta\n".repeat(count), MOST_SHOTS),
        (&|count| "save\tcia\t/a\t*\t\ta\tyes\tsource\n".repeat(count), MOST_SAVES),
        (&|bytes| format!("before\t{}", "a".repeat(bytes)), MOST_BEFORE_BYTES),
        (&|bytes| format!("shot\ta\t{}", "a".repeat(bytes)), MOST_NAME_BYTES),
        (&|bytes| format!("script\t{}\n{STEPS}", "a".repeat(bytes)), MOST_NAME_BYTES),
        (&|bytes| format!("script\ta\tsize\t{}\n{STEPS}", "a".repeat(bytes)), MOST_NAME_BYTES),
    ];
    for (at, (text, most)) in cases.into_iter().enumerate() {
        assert!(read(&text(most)).is_ok(), "{at}");
        assert_eq!(failure(&text(most + 1)), Failure::InvalidReply, "{at}");
    }
}

#[test]
fn no_text_hides_a_letter_or_shows_an_empty_line() {
    let details = read(&format!(
        "before\tRead\u{202e}\\n\\n \\nthis\nnotes\t\u{7}One\\r\\n\\r\\n\\r\\nTwo\n\
        shot\thttps://example.com/a\tThe\\nmenu\u{0}\n\
        save\tcia\t/a\t*\t\t\u{2066}all\tyes\t\n\
        script\tSample\\n\\n.cia\tsize\t\u{200f}3 MiB\n{STEPS}script\tb\nstep\tcopy\u{202e}\\n\n"
    ))
    .unwrap();
    assert_eq!((details.before.as_deref(), details.notes.as_str()), (Some("Read\nthis"), "One\nTwo"));
    assert_eq!((details.shots[0].caption.as_str(), details.saves[0].holds.as_str()), ("The menu", "all"));
    assert_eq!((details.scripts[0].name.as_str(), details.scripts[0].size.as_deref()), ("Sample .cia", Some("3 MiB")));
    assert_eq!(details.scripts[1].plan.as_ref().unwrap_err().detail.as_deref(), Some("copy"));
}

#[test]
fn long_release_notes_are_cut() {
    let details = read(&format!("notes\t{}", "a".repeat(MOST_NOTES_BYTES + 1))).unwrap();
    assert_eq!(details.notes.len(), MOST_NOTES_BYTES);
}

#[test]
fn a_script_not_run_keeps_the_others() {
    let details = read(&format!(
        "script\tfirst\nstep\tcopy\tsource\t/a\tdestination\t/b\nstep\texit\n\
        script\tsecond\n{STEPS}script\tthird\nscript\tfourth\nstep\n"
    ))
    .unwrap();
    let reasons: Vec<_> = details.scripts.iter().map(|script| script.plan.as_ref().err().cloned()).collect();
    let refused = |detail: Option<&str>| Some(Fault { failure: Failure::ScriptStep, detail: detail.map(Into::into) });
    // The first step refused is the reason.
    assert_eq!(reasons, [refused(Some("copy")), None, refused(None), refused(None)]);
}

#[test]
fn a_script_has_a_most_steps() {
    let of = |count: usize| read(&format!("script\ta\n{}", "step\tskip\tcount\t0\n".repeat(count))).unwrap();
    assert_eq!(of(MOST_STEPS).scripts[0].plan.as_ref().unwrap().steps.len(), MOST_STEPS);
    assert_eq!(of(MOST_STEPS + 1).scripts[0].plan, Err(Failure::ScriptStep.into()));
}

#[test]
fn a_link_no_script_may_follow_is_left_out() {
    let of = |link: &str| read(&format!("wiki\t{link}\nshot\t{link}\tMenu\nscript\ta\n{STEPS}")).unwrap();
    let long = format!("https://example.com/{}", "a".repeat(1024));
    let refused =
        ["http://example.com/a", "https://user@example.com/a", "javascript:a", "/a", "", "https://a\u{202e}b/", &long];
    for link in refused {
        let details = of(link);
        assert_eq!((details.wiki, details.shots.len(), details.scripts.len()), (None, 0, 1), "{link}");
    }
    assert_eq!((of(&long[..1024]).wiki.as_deref(), of("https://example.com/a").shots.len()), (Some(&long[..1024]), 1));
}

#[test]
fn a_save_folder_no_script_may_reach_is_left_out() {
    let of = |path: &str| read(&format!("save\tany\t{path}\t*\t\ta\tyes\tsource\n")).unwrap().saves.pop();
    let folder = |path: &str| of(path).map(|save| save.path);
    for (path, wanted) in
        [("sdmc:/3ds/A/", "/3ds/A/"), ("sdmc:/", "/"), ("/a", "/a/"), ("./", "./"), ("./a/b", "./a/b/")]
    {
        assert_eq!(folder(path).as_deref(), Some(wanted), "{path}");
    }
    for path in ["sdmc:/Nintendo 3DS/a/", "/3ds/kgb/", "../a/", "/3ds/../a/", "a/", ".a/", "", "/a\u{202e}/"] {
        assert_eq!(folder(path), None, "{path}");
    }
}
