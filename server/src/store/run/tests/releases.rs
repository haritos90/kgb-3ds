//! Release lookups against made-up answers.

use super::*;

const LATEST: &str = "https://api.github.com/repos/sample/app/releases/latest";
const NEWEST: &str = "https://api.github.com/repos/sample/app/releases?per_page=1";

/// A step that downloads the release file `file` matches.
fn step<'a>(fields: &'a [&'a str]) -> (&'a str, &'a [&'a str]) {
    ("downloadRelease", fields)
}

const PLAIN: [&str; 6] = ["file", r"sample-[\d.]+\.3dsx", "output", "/s.3dsx", "repo", "sample/app"];

fn answer(rig: &Rig, link: &str, body: &str) {
    let bytes = body.as_bytes().to_vec();
    let length = Some(bytes.len() as u64);
    rig.system.sites.serve(link, Site::Body { bytes, length });
}

/// A release of `files`, each served under its name.
fn release(files: &[&str]) -> String {
    let asset = |name: &&str| {
        format!(
            r#"{{"url":"u","name":"{name}","uploader":{{"name":"other","n":[1]}},"browser_download_url":"{SITE}/{name}"}}"#
        )
    };
    let assets: Vec<String> = files.iter().map(asset).collect();
    format!(r#"{{"tag_name":"v2","author":{{"assets":[1]}},"assets":[{}],"body":"notes"}}"#, assets.join(","))
}

#[test]
fn the_first_file_whose_whole_name_matches_is_downloaded() {
    let rig = rig("release");
    answer(&rig, LATEST, &release(&["sample-1.2.3dsx.zip", "sample-1.2.3dsx", "sample-1.3.3dsx"]));
    rig.serve("/sample-1.2.3dsx", b"program");
    rig.run(&[step(&PLAIN)]).unwrap();
    assert_eq!(rig.card(), ["s.3dsx=program"]);
    assert_eq!(rig.system.sites.asked(), [LATEST.to_string(), format!("{SITE}/sample-1.2.3dsx")]);
}

#[test]
fn prereleases_count_when_the_step_says_so() {
    let rig = rig("release-any");
    let newest = format!("[{}]", release(&["sample-2.0.3dsx"]));
    answer(&rig, NEWEST, &newest);
    rig.serve("/sample-2.0.3dsx", b"newer");
    let fields = [&PLAIN[..], &["includePrereleases", "true"]].concat();
    rig.run(&[step(&fields)]).unwrap();
    assert_eq!(rig.card(), ["s.3dsx=newer"]);
    answer(&rig, NEWEST, "[]");
    assert_eq!(rig.failure(&[step(&fields)]), Failure::ReleaseFileMissing);
}

#[test]
fn nothing_past_the_first_releases_files_is_read() {
    let rig = rig("release-cut");
    rig.serve("/sample-2.0.3dsx", b"newer");
    let whole = release(&["sample-2.0.3dsx"]);
    // The rest never arrives: a longer read would fail.
    let cut = &whole[..=whole.find(r#"],"body""#).unwrap()];
    let site = Site::Body { bytes: cut.as_bytes().to_vec(), length: Some(100_000) };
    rig.system.sites.serve(LATEST, site);
    assert_eq!(rig.run(&[step(&PLAIN)]), Ok(()));
    let other = ["file", "other", "output", "/s.3dsx", "repo", "sample/app"];
    assert_eq!(rig.failure(&[step(&other)]), Failure::ReleaseFileMissing);
}

#[test]
fn a_release_without_the_file_names_that_cause() {
    let rig = rig("release-none");
    answer(&rig, LATEST, &release(&["other.zip"]));
    assert_eq!(rig.failure(&[step(&PLAIN)]), Failure::ReleaseFileMissing);
    answer(&rig, LATEST, &release(&[]));
    assert_eq!(rig.failure(&[step(&PLAIN)]), Failure::ReleaseFileMissing);
    assert!(rig.card().is_empty());
}

#[test]
fn githubs_limit_is_a_cause_of_its_own() {
    let rig = rig("release-limit");
    let status = |link: &str, status: u32| {
        let wire = format!("HTTP/1.1 {status} \r\nContent-Length: 0\r\nx-ratelimit-remaining: 0\r\n\r\n").into_bytes();
        rig.system.sites.serve(link, Site::Dripped { wire, every: std::time::Duration::ZERO });
    };
    for limited in [403, 429] {
        status(LATEST, limited);
        assert_eq!(rig.failure(&[step(&PLAIN)]), Failure::ReleaseLimit, "{limited}");
    }
    status(LATEST, 404);
    assert_eq!(rig.failure(&[step(&PLAIN)]), Failure::SiteMissing);
    // The same status from another site is no limit.
    status(&format!("{SITE}/a.3dsx"), 403);
    assert_eq!(rig.failure(&[DOWNLOAD]), Failure::SiteAnswered);
}

#[test]
fn an_answer_that_is_no_release_is_refused() {
    let rig = rig("release-malformed");
    let cases =
        ["", "<html>", "1", "{}", r#"{"assets":1}"#, r#"{"assets":[{"name":{}}]}"#, r"[1]", r#"{"assets":[{"name":"a"#];
    for body in cases {
        answer(&rig, LATEST, body);
        assert_eq!(rig.failure(&[step(&PLAIN)]), Failure::InvalidReply, "{body}");
    }
    let long = format!(r#"{{"a":"{}","assets":[]}}"#, "b".repeat(600 * 1024));
    answer(&rig, LATEST, &long);
    assert_eq!(rig.failure(&[step(&PLAIN)]), Failure::ReplyTooLarge);
}

#[test]
fn the_files_address_is_checked_as_a_links() {
    let rig = rig("release-address");
    let of = |link: &str| format!(r#"{{"assets":[{{"name":"sample-1.3dsx","browser_download_url":"{link}"}}]}}"#);
    answer(&rig, LATEST, &of("http://example.com/a"));
    assert_eq!(rig.failure(&[step(&PLAIN)]), Failure::NotEncrypted);
    answer(&rig, LATEST, &of("https://user@example.com/a"));
    assert_eq!(rig.failure(&[step(&PLAIN)]), Failure::LinkCredentials);
    assert_eq!(rig.system.sites.asked(), [LATEST, LATEST]);
}
