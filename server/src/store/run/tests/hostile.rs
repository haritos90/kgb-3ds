//! Sites, archives and patterns that mean harm.

use super::*;
use crate::homebrew::fetch::FetchError;
use crate::x509::Refusal;

#[test]
fn a_refused_certificate_ends_the_script() {
    let mut system = HostSystem::default();
    system.web_error = Some(FetchError::Certificate(Refusal::WrongName));
    let rig = rig_with("certificate", system, None, Box::new(|_| None));
    rig.serve("/a.3dsx", b"program");
    assert_eq!(rig.failure(&[DOWNLOAD]), Failure::CertificateWrongName);
    assert!(rig.card().is_empty());
}

#[test]
fn a_redirect_is_followed_only_to_checked_addresses() {
    let rig = rig("redirects");
    let link = format!("{SITE}/a.3dsx");
    let moved = |to: &str| rig.system.sites.serve(&link, Site::Moved(to.into()));
    rig.serve("/b", b"program");
    moved("/b");
    assert_eq!((rig.run(&[DOWNLOAD]), rig.card()), (Ok(()), vec!["3ds/Sample/a.3dsx=program".into()]));
    let refused = [
        ("http://example.com/b", Failure::InsecureRedirect),
        ("https://user:word@example.com/b", Failure::LinkCredentials),
        ("ftp://example.com/b", Failure::LinkUnsupported),
        ("https:///b", Failure::LinkInvalid),
    ];
    for (to, failure) in refused {
        moved(to);
        let before = rig.system.sites.asked().len();
        assert_eq!(rig.failure(&[DOWNLOAD]), failure, "{to}");
        assert_eq!(rig.system.sites.asked().len(), before + 1, "{to}: never asked");
    }
    moved(&format!("/{}", "b".repeat(5000)));
    assert_eq!(rig.failure(&[DOWNLOAD]), Failure::LinkTooLong);
    moved("/a.3dsx");
    let before = rig.system.sites.asked().len();
    assert_eq!(rig.failure(&[DOWNLOAD]), Failure::TooManyRedirects);
    assert_eq!(rig.system.sites.asked().len(), before + 6);
}

#[test]
fn an_answer_that_is_not_the_whole_file_is_refused() {
    let rig = rig("part-answer");
    for head in ["HTTP/1.1 206 \r\nContent-Range: bytes 0-1/9", "HTTP/1.1 200 \r\nContent-Encoding: gzip"] {
        let wire = format!("{head}\r\nContent-Length: 2\r\n\r\nab").into_bytes();
        rig.system.sites.serve(&format!("{SITE}/a.3dsx"), Site::Dripped { wire, every: std::time::Duration::ZERO });
        assert_eq!(rig.failure(&[DOWNLOAD]), Failure::InvalidReply, "{head}");
    }
    assert!(rig.card().is_empty());
}

#[test]
fn a_member_that_would_leave_its_folder_refuses_the_archive() {
    let rig = rig("escape");
    let steps = |input: &'static str, output: &'static str| {
        let fields: &'static [&'static str] = Box::leak(Box::new(["file", "/a.zip", "input", input, "output", output]));
        [ARCHIVE, ("extractFile", fields), DELETE_ARCHIVE]
    };
    let cases = [
        ("s/../../boot.firm", "^s", "/3ds/Sample", Failure::ArchiveNameRefused),
        ("s\\..\\..\\boot.firm", "^s", "/3ds/Sample", Failure::ArchiveNameRefused),
        ("Nintendo 3DS/a", "", "/", Failure::ScriptPath),
        ("nintendo 3ds/a", "", "/", Failure::ScriptPath),
        ("3ds/kgb/settings.ini", "", "/", Failure::ScriptPath),
        ("gb/settings.ini", "^", "/3ds/k", Failure::ScriptPath),
        (":ctrnand/a", "", "/", Failure::ArchiveNameRefused),
    ];
    for (name, input, output, failure) in cases {
        rig.serve("/a.zip", &zip(&[("s/fine", b"1"), (name, b"2")]));
        assert_eq!(rig.failure(&steps(input, output)), failure, "{name}");
        assert!(rig.card().is_empty(), "{name}: {:?}", rig.card());
    }
}

#[test]
fn an_archive_with_one_path_as_file_and_folder_changes_nothing() {
    let rig = rig("file-and-folder");
    rig.put("s/b", "old b");
    let steps = [ARCHIVE, extract(&["file", "/a.zip", "input", "", "output", "/"]), DELETE_ARCHIVE];
    let packs: [&[(&str, &[u8])]; 3] = [
        &[("s/b", b"new b"), ("s/x", b"file"), ("s/X/y", b"inner"), ("s/z", b"z")],
        &[("s/b", b"new b"), ("n/", b""), ("s/x/", b""), ("s/x", b"file")],
        &[("n/", b""), ("s/b", b"new b"), ("s/x/y/z", b"inner"), ("S/X", b"file")],
    ];
    for members in packs {
        rig.serve("/a.zip", &zip(members));
        assert_eq!(rig.failure(&steps), Failure::ArchiveNameRefused, "{members:?}");
        assert_eq!((rig.card(), rig.undone().len()), (vec!["s/b=old b".into()], 0), "{members:?}");
    }
    // The card's own file where a folder should be.
    rig.serve("/a.zip", &zip(&[("n/", b""), ("s/a", b"a"), ("s/b/c", b"c")]));
    assert_eq!((rig.failure(&steps), rig.card()), (Failure::NotAFolder, vec!["s/b=old b".into()]));
}

#[test]
fn a_body_without_a_length_lands_only_when_it_ended_in_order() {
    let rig = rig("cut-body");
    rig.put("3ds/Sample/a.3dsx", "old program");
    let every = std::time::Duration::ZERO;
    let serve = |site: Site| rig.system.sites.serve(&format!("{SITE}/a.3dsx"), site);
    serve(Site::Dripped { wire: b"HTTP/1.1 200 OK\r\n\r\nhalf of the new pro".to_vec(), every });
    assert_eq!(rig.failure(&[DOWNLOAD]), Failure::ConnectionClosed);
    assert_eq!((rig.card(), rig.undone().len()), (vec!["3ds/Sample/a.3dsx=old program".into()], 0));
    // Chunks tell their own end.
    let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nnew\r\n";
    serve(Site::Dripped { wire: head.into(), every });
    assert_eq!(rig.failure(&[DOWNLOAD]), Failure::ConnectionClosed);
    serve(Site::Dripped { wire: format!("{head}0\r\n\r\n").into(), every });
    rig.run(&[DOWNLOAD]).unwrap();
    assert_eq!(rig.card(), ["3ds/Sample/a.3dsx=new"]);
    serve(Site::Body { bytes: b"newer".into(), length: None });
    rig.run(&[DOWNLOAD]).unwrap();
    assert_eq!(rig.card(), ["3ds/Sample/a.3dsx=newer"]);
}

#[test]
fn every_fetch_of_a_script_has_a_lowest_speed() {
    let rig = rig("paced");
    rig.system.sites.serve(&format!("{SITE}/a.3dsx"), Site::Moved("https://example.org/b".into()));
    rig.system.sites.serve("https://example.org/b", Site::Body { bytes: b"program".into(), length: None });
    rig.run(&[DOWNLOAD]).unwrap();
    let release = ("downloadRelease", &["repo", "a/b", "file", "c", "output", "/c"][..]);
    rig.failure(&[release]);
    assert_eq!(rig.system.sites.paced(), [true; 3]);
}

#[test]
fn a_run_matches_names_only_so_long() {
    let rig = rig("looks");
    let names: Vec<String> = (0..400).map(|at| format!("{}{at:03}", "a".repeat(28))).collect();
    let mut members: Vec<(&str, &[u8])> = names.iter().map(|name| (name.as_str(), &b""[..])).collect();
    members.push(("b", b"1"));
    rig.serve("/a.zip", &zip(&members));
    // Each name and each step alone stays below its bound.
    let unpack = extract(&["file", "/a.zip", "input", "a*a*a*b", "output", "/b"]);
    rig.run(&[ARCHIVE, unpack, DELETE_ARCHIVE]).unwrap();
    assert_eq!(rig.failure(&[ARCHIVE, unpack, unpack, DELETE_ARCHIVE]), Failure::ScriptLooks);
}

#[test]
fn a_pattern_that_never_ends_is_given_up() {
    let rig = rig("endless");
    let name = "a".repeat(200);
    rig.serve("/a.zip", &zip(&[(&name, b"1")]));
    let steps = [ARCHIVE, extract(&["file", "/a.zip", "input", ".*.*.*.*.*b", "output", "/b"]), DELETE_ARCHIVE];
    assert_eq!(rig.failure(&steps), Failure::ScriptPattern);
}

#[test]
fn start_up_files_not_named_before_are_asked_about() {
    let rig = rig("guarded");
    rig.serve("/a.zip", &zip(&[("boot.firm", b"1"), ("luma/config.ini", b"2"), ("a.txt", b"3")]));
    let steps = [ARCHIVE, extract(&["file", "/a.zip", "input", "", "output", "/"]), DELETE_ARCHIVE];
    let asked = Ask::Guarded(listed(&["/boot.firm", "/luma/config.ini"]));
    let follow = rig.start(order("Sample", "a", &steps));
    assert_eq!(answer(&follow, false), asked);
    assert_eq!((rig.end(&follow), rig.card().len()), (Err(Fault::cancelled()), 0));
    let follow = rig.start(order("Sample", "a", &steps));
    assert_eq!(answer(&follow, true), asked);
    assert_eq!((rig.end(&follow), rig.card().len()), (Ok(()), 3));
    // Named up front, no question comes.
    rig.serve("/a.zip", &zip(&[("luma/sysmodules/0004013000004002.ips", b"1")]));
    let named = [ARCHIVE, extract(&["file", "/a.zip", "input", "^luma", "output", "/luma"]), DELETE_ARCHIVE];
    assert_eq!(rig.run(&named), Ok(()));
}
