use super::super::{Document, UNDO_CAP_BYTES, rows};
use super::{FOUND, Fixed, open};
use crate::model::{CaretMove, KeyAction};

/// Undoes every step; how many there were.
fn undo_all(document: &mut Document) -> usize {
    std::iter::from_fn(|| document.undo().then_some(())).count()
}

#[test]
fn a_typed_run_is_one_step_and_a_new_line_ends_it() {
    let mut document = open("key = \n");
    document.move_caret(CaretMove::LineEnd);
    for action in [KeyAction::Char('o'), KeyAction::Char('n'), KeyAction::Enter, KeyAction::Char('x')] {
        document.apply(action);
    }
    assert_eq!(document.text(), "key = on\nx\n");
    assert!(document.apply(KeyAction::Undo));
    assert_eq!((document.text(), document.caret()), ("key = on\n\n", 9));
    assert!(document.undo());
    assert_eq!((document.text(), document.caret()), ("key = \n", 6));
    assert!(!document.is_unsaved(), "back to the text as read");
    assert!(!document.undo() && document.apply(KeyAction::Redo));
    assert_eq!((document.text(), document.caret(), document.is_unsaved()), ("key = on\n\n", 9, true));
}

#[test]
fn erasing_runs_moves_and_line_cuts_split_steps() {
    let mut document = open("alpha beta\ngamma\n");
    document.move_caret(CaretMove::LineEnd);
    (0..4).for_each(|_| assert!(document.backspace()));
    assert_eq!(document.text(), "alpha \ngamma\n");
    document.move_caret(CaretMove::Down);
    document.type_text("Z");
    document.move_caret(CaretMove::LineStart);
    document.delete_to_end();
    document.put_word("delta");
    assert_eq!(document.text(), "alpha \ndelta\n");
    let texts: Vec<String> = std::iter::from_fn(|| document.undo().then(|| document.text().to_string())).collect();
    assert_eq!(texts, ["alpha \n\n", "alpha \ngammaZ\n", "alpha \ngamma\n", "alpha beta\ngamma\n"]);
}

#[test]
fn undo_back_to_the_saved_text_reads_saved_until_its_steps_go() {
    let mut document = open("a\n");
    document.type_text("b");
    document.move_caret(CaretMove::Right);
    document.type_text("c");
    document.mark_saved();
    document.undo();
    assert!(document.is_unsaved());
    document.redo();
    assert!(!document.is_unsaved(), "redone to the saved text");
    document.undo();
    document.undo();
    document.type_text("d");
    assert!(document.is_unsaved());
    undo_all(&mut document);
    assert_eq!(document.text(), "a\n");
    assert!(document.is_unsaved(), "the saved text cannot come back");
}

/// Edits, undos and redos at random, the same every run.
fn shuffle(document: &mut Document, seed: u64) {
    let mut state = seed;
    let mut roll = |n: u64| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) % n
    };
    for _ in 0..150 {
        let _changed = match roll(8) {
            0 => document.type_text(["a", " ", "é", "\t"][roll(4) as usize]),
            1 => document.apply(KeyAction::Enter),
            2 => document.backspace(),
            3 => document.delete_to_end(),
            4 => document.undo(),
            5 => document.redo(),
            _ => document.move_caret([CaretMove::Right, CaretMove::Down, CaretMove::WordLeft][roll(3) as usize]),
        };
        assert_eq!(document.rows, rows::wrap_all(&document.text, document.layout), "{:?}", document.text);
    }
}

#[test]
fn every_step_undoes_and_redoes_to_the_same_bytes_and_rows() {
    for (found, seed) in [(FOUND[11], 13), (FOUND[6], 17), (FOUND[10], 19), (FOUND[4], 23)] {
        let mut document = open(found);
        shuffle(&mut document, seed);
        std::iter::from_fn(|| document.redo().then_some(())).for_each(drop);
        let tip = document.text().to_string();
        assert!(undo_all(&mut document) > 0);
        assert_eq!(document.text().as_bytes(), found.as_bytes());
        assert!(!document.is_unsaved(), "{found:?}");
        std::iter::from_fn(|| document.redo().then_some(())).for_each(drop);
        assert_eq!(document.text(), tip);
        assert_eq!(document.rows, rows::wrap_all(&document.text, document.layout), "{found:?}");
    }
}

#[test]
fn the_oldest_steps_drop_past_the_cap() {
    let mut document = Document::new(String::new(), 1 << 20, &Fixed);
    let steps = 2000;
    for _ in 0..steps {
        document.type_text("abcdefghi\n");
        document.move_caret(CaretMove::Right);
    }
    assert!(document.history.held_bytes() <= UNDO_CAP_BYTES);
    let undone = undo_all(&mut document);
    assert!(undone > 100 && undone < steps, "{undone}");
    assert_eq!(document.text().len(), (steps - undone) * 10);
}

#[test]
fn an_edit_larger_than_the_cap_is_done_but_cannot_be_undone() {
    let mut document = Document::new(String::new(), 1 << 20, &Fixed);
    document.type_text("kept");
    document.move_caret(CaretMove::Left);
    let large = "x".repeat(UNDO_CAP_BYTES + 1);
    assert!(document.type_text(&large));
    assert!(!document.can_undo() && !document.undo());
    assert_eq!(document.text().len(), large.len() + 4);
    document.type_text("y");
    assert!(document.undo());
    assert_eq!(document.text().len(), large.len() + 4);
}
