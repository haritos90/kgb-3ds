use server::store::follow::Held;
use server::store::note::{Holder, Origin};

use super::*;

/// Two files of another store's app; undo cannot keep `lost`.
fn theirs(lost: usize) -> Theirs {
    let holder = Some(Holder { origin: Origin::Added("1".into()), app: "Cedar Chat".into() });
    let held = |path: &str| Held { path: path.into(), holder: holder.clone() };
    Theirs { first: vec![held("/cedar/textures.bin"), held("/cedar/levels.bin")], count: 2, lost }
}

#[test]
fn what_undo_cannot_bring_back_of_others_files_is_told() {
    let told = |lost| {
        let lines = changing(&theirs(lost)).lines;
        lines.into_iter().filter(|line| line.tone == Tone::Bad).map(|line| line.text).collect::<Vec<_>>()
    };
    assert!(told(0).is_empty());
    assert_eq!(told(1), ["No way back for 1 item"]);
    assert_eq!(told(2), ["Undo cannot keep them: no way back"]);
}
