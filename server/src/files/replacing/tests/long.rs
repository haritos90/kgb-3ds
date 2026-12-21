//! A replace failing at each step, on 255-unit names.

use super::*;
use crate::card::{Wrap, read_capped};
use crate::paths;
use crate::platform::Fs;

/// `/<name>` new and `/dest/<name>` old, named as the card does.
fn long_card(test: &str, name: &str, at: Moment) -> (Snag, Arc<State>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/replacing-long").join(test);
    std::fs::remove_dir_all(&root).ok();
    let inner = HostFs::new(&root).unwrap().with_card_names().without_path_limit();
    inner.mkdir("/dest").unwrap();
    for (folder, bytes) in [("/", b"new"), ("/dest", b"old")] {
        let mut file = inner.create(&paths::join(folder, name), None).unwrap();
        file.write(bytes).unwrap();
        file.finish().unwrap();
    }
    let state = State::new(Settings { undo_space: UndoSpace::OFF, ..Settings::default() });
    (Snag { inner, state: state.clone(), at }, state)
}

/// What `/dest` holds, each file with its bytes.
fn held(fs: &dyn Fs) -> Vec<String> {
    let mut names = Vec::new();
    fs.list("/dest", &mut |entry| {
        names.push(entry.name);
        true
    })
    .unwrap();
    let bytes = |name: &String| read_capped(fs, &paths::join("/dest", name), 16).unwrap();
    let mut held: Vec<String> =
        names.iter().map(|name| format!("{name}={}", String::from_utf8_lossy(&bytes(name)))).collect();
    held.sort();
    held
}

/// Acts at the rename onto `to`, from `from` when given.
fn renaming(act: Act, from: Option<&str>, to: &str) -> Moment {
    let (from, to) = (from.map(str::to_string), to.to_string());
    on(
        act,
        move |op| matches!(op, Op::Rename(made, onto) if onto == to && from.as_deref().is_none_or(|from| made == from)),
    )
}

#[test]
fn a_failure_at_each_step_of_a_long_replace_leaves_one_whole_file() {
    for letter in ['x', '\u{436}', '\u{6f22}'] {
        let name = format!("{}.sav", String::from(letter).repeat(251));
        let to = paths::join("/dest", &name);
        let [spare, aside] = [Wrap::Spare, Wrap::Aside].map(|wrap| wrap.around(&to));
        let [old, new] = ["old", "new"].map(|bytes| vec![format!("{name}={bytes}")]);
        let (fail_create, fail_drop) = (spare.clone(), aside.clone());
        let left = format!("{}=old", paths::name(&aside));
        let steps = [
            ("spare", on(Act::Fail, move |op| op == Op::Create(&fail_create)), old.clone(), new.clone()),
            ("aside", renaming(Act::Fail, Some(&to), &aside), old.clone(), new.clone()),
            ("landing", renaming(Act::Fail, Some(&spare), &to), old.clone(), new.clone()),
            ("cancel", renaming(Act::Cancel, Some(&to), &aside), new.clone(), new.clone()),
            (
                "drop",
                on(Act::Fail, move |op| op == Op::Remove(&fail_drop)),
                vec![left.clone(), new[0].clone()],
                new.clone(),
            ),
            // Stranded aside, as with a short name: said and kept.
            ("stranded", renaming(Act::Fail, None, &to), vec![left.clone()], vec![left.clone(), new[0].clone()]),
        ];
        for (step, at, failed, next) in steps {
            let (fs, state) = long_card(&format!("{letter}-{step}"), &name, at);
            paste(&fs, &state, Job::Copy, &paths::join("/", &name));
            assert_eq!(held(&fs), failed, "{step}");
            assert_eq!(logged(&state, &format!("REPLACE {to}, old kept as {aside}: ")), step == "stranded");
            // The next replace finds what was left by its name.
            let fs = Snag { inner: fs.inner, state: state.clone(), at: Box::new(|_| None) };
            paste(&fs, &state, Job::Copy, &paths::join("/", &name));
            assert_eq!(held(&fs), next, "{step} then again");
        }
    }
}
