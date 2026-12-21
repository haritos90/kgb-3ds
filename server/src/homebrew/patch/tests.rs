use super::*;

const ROW_A: &str = "a\tv1\t2026-01-01\t1\ta.3dsx";
const ROW_B: &str = "b\tv1\t2026-01-02\t2\tb.3dsx";
const ROW_C: &str = "c\tv1\t2026-01-03\t3\tc.3dsx";

fn digest(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes())).to_ascii_lowercase()
}

fn table(checked: u64, rows: &[&str]) -> String {
    let lines = rows.iter().flat_map(|row| [*row, "\n"]).collect::<String>();
    format!("checked\t{checked}\n{HEADER}\n{lines}")
}

/// A patch from `old` to `new` with `edits`.
fn patch(old: &str, new: &str, edits: &[&str]) -> String {
    let checked = new.lines().next().unwrap();
    let rows = edits.iter().flat_map(|edit| [*edit, "\n"]).collect::<String>();
    format!("from {}\nto {}\n{checked}\n{rows}", digest(old), digest(new))
}

fn run(old: &str, text: &str, new: &str) -> Option<String> {
    apply(old, text, &digest(old), &digest(new))
}

#[test]
fn a_good_patch_gives_the_new_table() {
    let (old, new) = (table(1, &[ROW_A, ROW_B]), table(9, &[ROW_A, ROW_C]));
    let text = patch(&old, &new, &[&format!("-{ROW_B}"), &format!("+{ROW_C}")]);
    assert_eq!(run(&old, &text, &new), Some(new));
}

#[test]
fn rows_go_in_order_whatever_the_patch_says() {
    let (old, new) = (table(1, &[ROW_B]), table(2, &[ROW_A, ROW_B, ROW_C]));
    let text = patch(&old, &new, &[&format!("+{ROW_C}"), &format!("+{ROW_A}")]);
    assert_eq!(run(&old, &text, &new), Some(new));
}

#[test]
fn a_patch_for_another_table_is_refused() {
    let (old, new) = (table(1, &[ROW_A]), table(2, &[ROW_A, ROW_B]));
    let text = patch(&old, &new, &[&format!("+{ROW_B}")]);
    assert_eq!(apply(&old, &text, &digest(&table(1, &[ROW_C])), &digest(&new)), None);
    assert_eq!(apply(&old, &text, &digest(&old), &digest(&table(2, &[ROW_A]))), None);
}

#[test]
fn a_row_to_remove_must_be_there() {
    let (old, new) = (table(1, &[ROW_A]), table(2, &[ROW_A]));
    assert_eq!(run(&old, &patch(&old, &new, &[&format!("-{ROW_B}")]), &new), None);
}

#[test]
fn a_row_to_add_must_be_new() {
    let (old, new) = (table(1, &[ROW_A]), table(2, &[ROW_A]));
    assert_eq!(run(&old, &patch(&old, &new, &[&format!("+{ROW_A}")]), &new), None);
}

#[test]
fn a_wrong_hash_is_refused() {
    let (old, new) = (table(1, &[ROW_A]), table(2, &[ROW_A, ROW_B]));
    assert_eq!(run(&old, &patch(&old, &new, &[&format!("+{ROW_C}")]), &new), None);
    assert_eq!(run(&old, &patch(&old, &new, &[]), &new), None);
}

#[test]
fn damage_is_refused() {
    let (old, new) = (table(1, &[ROW_A]), table(2, &[ROW_A, ROW_B]));
    let good = patch(&old, &new, &[&format!("+{ROW_B}")]);
    assert!(run(&old, &good, &new).is_some());
    for bad in [
        String::new(),
        good.replace("checked\t2", "checked\tsoon"),
        format!("{good}?{ROW_C}\n"),
        format!("{good}\n"),
        good.replacen("from ", "from  ", 1),
    ] {
        assert_eq!(run(&old, &bad, &new), None, "{bad:?}");
    }
    let other = Releases { checked: 1, ..Releases::default() }.serialize().replace(HEADER, "name");
    assert_eq!(run(&other, &good, &new), None);
    assert_eq!(run("", &good, &new), None);
}

#[test]
fn the_python_patch_gives_the_python_table() {
    let older = include_str!("../../../../tools/fixtures/older.tsv");
    let sample = include_str!("../../../../tools/fixtures/sample.tsv");
    let text = include_str!("../../../../tools/fixtures/older-to-sample.txt");
    assert_eq!(run(older, text, sample).as_deref(), Some(sample));
    assert_eq!(Releases::parse(sample).serialize(), sample);
}
