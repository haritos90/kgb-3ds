//! Every release carries its notes.

use server::VERSION;
use server::changes::sections;
use server::version::Version;

const NOTES: &str = include_str!("../../CHANGES.md");

#[test]
fn the_current_version_has_notes() {
    let found = sections(NOTES);
    let current = found.iter().find(|section| section.version == VERSION);
    assert!(current.is_some_and(|section| !section.notes.is_empty()), "CHANGES.md has no notes for {VERSION}");
}

#[test]
fn versions_descend_and_each_has_notes() {
    let found = sections(NOTES);
    let versions: Vec<Option<Version>> = found.iter().map(|section| Version::parse(section.version)).collect();
    assert!(versions.iter().all(Option::is_some), "a section title is not a version");
    assert!(versions.windows(2).all(|pair| pair[0] > pair[1]), "versions must descend, each once");
    assert!(found.iter().all(|section| !section.notes.is_empty()), "a version has no notes");
    assert_eq!(
        versions.first().copied().flatten(),
        Version::parse(VERSION),
        "the newest section is the current version"
    );
}
