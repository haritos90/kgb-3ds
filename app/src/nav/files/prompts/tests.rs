use server::failure::Failure;

use super::*;

fn lines(prompt: &Prompt) -> Vec<(&str, Tone)> {
    prompt.lines.iter().map(|line| (line.text.as_str(), line.tone)).collect()
}

#[test]
fn a_package_that_needs_a_seed_says_so_before_it_installs() {
    let one = install(&["/cias/Crystal Harbor 3D.cia".into()], false, (None, None, 1), &[], None, SaveHint::None);
    assert_eq!(lines(&one), [("Needs a seed to start", Tone::Warn)]);
    let paths = ["/a.cia".to_string(), "/b.cia".into(), "/c.cia".into()];
    assert_eq!(
        lines(&install(&paths, false, (None, None, 2), &[], None, SaveHint::None)),
        [("2 need a seed to start", Tone::Warn)]
    );
    assert!(install(&paths, false, (None, None, 0), &[], None, SaveHint::None).lines.is_empty());
}

#[test]
fn reinstall_prompts_tell_how_save_data_is_handled() {
    let path = ["/cias/Crystal Harbor 3D.cia".to_string()];
    assert_eq!(
        lines(&install(&path, false, (None, None, 0), &[], None, SaveHint::Kept)),
        [("Save data is kept", Tone::Plain)]
    );
    assert_eq!(
        lines(&install(&path, false, (None, None, 0), &[], None, SaveHint::ReinstallKept)),
        [("Reinstalling: save data is kept", Tone::Plain)]
    );
    assert_eq!(
        lines(&install(
            &path,
            false,
            (None, Some("Current: 2.0.0, downgrade to 1.0.0"), 0),
            &[],
            None,
            SaveHint::BackedUp
        )),
        [("Current: 2.0.0, downgrade to 1.0.0", Tone::Plain), ("Save data is backed up and restored", Tone::Plain),]
    );
    assert_eq!(
        lines(&install(&path, false, (None, None, 0), &[], None, SaveHint::ReinstallBackedUp)),
        [("Reinstalling: save backed up and restored", Tone::Plain)]
    );
}

#[test]
fn an_encrypted_image_names_the_way_to_decrypt_it() {
    let refused = blocked("game.3ds", &Blocked::Image(Failure::ImageEncrypted));
    let steps = ("NCSD image options, then Decrypt file", Tone::Muted);
    assert_eq!(lines(&refused)[1..], [("Decrypt it in GodMode9 first", Tone::Muted), steps]);
    assert_eq!(blocked("game.3ds", &Blocked::Image(Failure::ImageDamaged)).lines.len(), 2);
}
