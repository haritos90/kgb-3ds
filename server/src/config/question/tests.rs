use super::*;
use crate::time::Formats;

/// A settings file as 0.29.15 wrote it, before any question.
const OLD_FILE: &str = "pin=on\npin_code=112233\nautostart=on\nweb=on\nport=8080\nlid=sleep\nmdns=on\ntheme=light\n\
language=en\nupdate_check=weekly\n";

fn parse(text: &str) -> Settings {
    Settings::parse(text, Formats::default())
}

/// The app's own updates and the homebrew check at start.
fn checks(settings: &Settings) -> (AppUpdates, bool) {
    (settings.app_check, settings.has_list_check)
}

/// What the next start reads back.
fn saved(settings: &Settings) -> Settings {
    parse(&settings.serialize(Formats::default()))
}

#[test]
fn a_start_without_a_file_asks_every_offered_question() {
    let fresh = Settings::default();
    let offered: Vec<Question> = Question::ALL.into_iter().filter(|question| question.is_offered()).collect();
    assert_eq!(fresh.questions(), offered);
    assert_eq!(fresh.answered.waiting(&Question::ALL), Question::ALL);
    assert!(fresh.is_waiting(Question::AppCheck) && fresh.is_waiting(Question::Lid));
    assert!(!fresh.serialize(Formats::default()).contains("answered"));
}

#[test]
fn the_undo_question_waits_for_its_feature() {
    assert_eq!(Question::UndoSpace.is_offered(), UNDO_SPACE_OFFERED);
    assert_eq!(Settings::default().is_waiting(Question::UndoSpace), UNDO_SPACE_OFFERED);
    assert!(Question::ALL.into_iter().filter(|question| *question != Question::UndoSpace).all(Question::is_offered));
}

#[test]
fn each_answer_is_kept_on_its_own_and_asked_once() {
    let mut settings = Settings::default();
    settings.answer(Question::AppCheck, Answer::Keep);
    let next = saved(&settings);
    assert!(settings.serialize(Formats::default()).ends_with("answered_app_check=on\n"));
    assert_eq!(next.answered.waiting(&Question::ALL), [Question::UndoSpace, Question::Lid]);
    assert!(!next.is_waiting(Question::AppCheck));
    let mut next = next;
    next.answer(Question::Lid, Answer::Turn);
    let last = saved(&next);
    assert_eq!(last.answered.waiting(&Question::ALL), [Question::UndoSpace]);
    assert!(!last.serves_with_lid_closed && last.questions().iter().all(|question| *question == Question::UndoSpace));
}

#[test]
fn a_later_question_is_asked_once_of_those_who_answered_the_others() {
    let answered = parse("answered_app_check=on\nanswered_lid=on\n");
    assert_eq!(answered.answered.waiting(&Question::ALL), [Question::UndoSpace]);
    let mut asked = answered;
    asked.answer(Question::UndoSpace, Answer::Size(UndoSpace::ALL[1]));
    let next = saved(&asked);
    assert!(next.answered.waiting(&Question::ALL).is_empty() && next.questions().is_empty());
    assert_eq!(next.undo_space.megabytes(), 64);
}

#[test]
fn an_old_settings_file_is_asked_and_keeps_its_values() {
    let old = parse(OLD_FILE);
    assert_eq!(old.answered, Answered::default());
    // Its lid already sleeps, so that question is not asked.
    assert!(!old.is_waiting(Question::Lid) && old.is_waiting(Question::AppCheck));
    assert_eq!(
        (old.port, old.serves_with_lid_closed, old.app_check, old.has_list_check),
        (8080, false, AppUpdates::Download, true)
    );
    assert_eq!(old.undo_space, UndoSpace::default());
}

#[test]
fn a_damaged_record_asks_again_and_spares_the_rest() {
    let damaged = ["answered_lid=maybe", "answered_lid=", "answered_lid", "answered_lids=on", "#answered_lid=on"];
    for line in damaged {
        let settings = parse(&format!("port=8080\n{line}\nanswered_app_check=yes\n"));
        assert!(settings.is_waiting(Question::Lid), "{line}");
        assert!(!settings.is_waiting(Question::AppCheck) && settings.port == 8080, "{line}");
    }
    assert!(parse("answered_lid=off").is_waiting(Question::Lid));
    assert!(!parse("answered_lid=off\nanswered_lid=on").is_waiting(Question::Lid));
    let bad_sizes = ["undo_space=100", "undo_space=", "undo_space=128MB", "undo_space=-64"];
    assert!(bad_sizes.iter().all(|line| parse(line).undo_space == UndoSpace::default()));
}

#[test]
fn answers_keep_or_turn_their_setting() {
    let mut kept = Settings { app_check: AppUpdates::Install, serves_with_lid_closed: false, ..Settings::default() };
    let before = kept;
    Question::ALL.into_iter().for_each(|question| kept.answer(question, Answer::Keep));
    assert_eq!(kept, Settings { answered: kept.answered, ..before });
    assert!(Question::ALL.into_iter().all(|question| kept.answered.has(question)));
    let turned = |settings: Settings, question: Question| {
        let mut settings = settings;
        settings.answer(question, Answer::Turn);
        settings
    };
    // The homebrew check keeps its own setting.
    for has_list_check in [true, false] {
        let own = Settings { has_list_check, ..before };
        assert_eq!(checks(&turned(own, Question::AppCheck)), (AppUpdates::Off, has_list_check));
    }
    assert!(
        !turned(Settings::default(), Question::Lid).serves_with_lid_closed
            && !turned(before, Question::Lid).serves_with_lid_closed
    );
    assert_eq!(turned(before, Question::UndoSpace).undo_space, UndoSpace::OFF);
    let mut sized = before;
    sized.answer(Question::Lid, Answer::Size(UndoSpace::OFF));
    assert_eq!(sized, before);
}

#[test]
fn sizes_read_back_from_their_words() {
    for size in UndoSpace::ALL {
        let settings = Settings { undo_space: size, ..Settings::default() };
        let file = settings.serialize(Formats::default());
        assert_eq!(file.contains("undo_space="), size != UndoSpace::default(), "{file}");
        assert_eq!(saved(&settings).undo_space, size);
    }
    assert_eq!(parse("undo_space=off").undo_space, UndoSpace::OFF);
    assert_eq!(parse("undo_space=2048").undo_space.megabytes(), 2048);
}

#[test]
fn each_question_has_one_wording() {
    let words = |question: Question| question.wording().replies.iter().map(|reply| reply.label).collect::<Vec<_>>();
    assert_eq!(words(Question::Lid), [Label::SetupKeep, Label::SetupSleep]);
    let lid = Question::Lid.wording();
    assert_eq!(lid.lines, &[Label::SetupLidServeWhat][..]);
    assert_eq!(lid.reply(Press::Other).and_then(|reply| reply.detail), Some(Label::SetupSleepDetail));
    let undo = Question::UndoSpace.wording();
    assert_eq!(
        (words(Question::UndoSpace), undo.setting),
        (vec![Label::SetupAgree, Label::SetupOff], Label::SettingUndoSpace)
    );
    assert_eq!(undo.reply(Press::Third), None);
    let keys = Question::ALL.map(Question::key);
    assert_eq!(keys, ["app_check", "undo_space", "lid"]);
}

#[test]
fn the_update_question_offers_each_value_in_the_lists_order() {
    let wording = Question::AppCheck.wording();
    let answers: Vec<Answer> = wording.replies.iter().map(|reply| reply.answer).collect();
    assert_eq!(answers, AppUpdates::ALL.map(Answer::Updates));
    let presses: Vec<Press> = wording.replies.iter().map(|reply| reply.press).collect();
    assert_eq!(presses, [Press::Third, Press::Agree, Press::Other]);
    assert_eq!(wording.reply(Press::Agree).map(|reply| reply.answer), Some(Answer::Updates(AppUpdates::Download)));
    let hints: Vec<Label> = wording.replies.iter().map(|reply| reply.hint).collect();
    assert_eq!(hints, [Label::SettingPreviewOff, Label::SettingPreviewDownload, Label::SettingPreviewInstall]);
    for updates in AppUpdates::ALL {
        let mut settings = Settings::default();
        settings.answer(Question::AppCheck, Answer::Updates(updates));
        assert_eq!(saved(&settings).app_check, updates);
        assert!(settings.answered.has(Question::AppCheck));
    }
    let mut lid = Settings::default();
    lid.answer(Question::Lid, Answer::Updates(AppUpdates::Off));
    assert_eq!(lid, Settings::default());
}

#[test]
fn a_console_whose_check_is_off_is_not_asked() {
    let mut off = parse("app_check=off");
    assert!(!off.is_waiting(Question::AppCheck) && !off.questions().contains(&Question::AppCheck));
    assert!(!off.serialize(Formats::default()).contains("answered"));
    // Recorded at start, it stays answered when turned on.
    off.settle_questions();
    assert!(off.serialize(Formats::default()).ends_with("answered_app_check=on\n"));
    let on = saved(&Settings { app_check: AppUpdates::Install, ..off });
    assert!(!on.is_waiting(Question::AppCheck) && on.app_check == AppUpdates::Install);
    assert!(parse("app_check=daily").is_waiting(Question::AppCheck));
}

#[test]
fn a_console_set_to_sleep_is_not_asked() {
    let mut sleep = parse("lid=sleep");
    assert!(!sleep.is_waiting(Question::Lid) && !sleep.questions().contains(&Question::Lid));
    sleep.settle_questions();
    assert!(sleep.serialize(Formats::default()).ends_with("answered_lid=on\n"));
    let serve = saved(&Settings { serves_with_lid_closed: true, ..sleep });
    assert!(!serve.is_waiting(Question::Lid) && serve.serves_with_lid_closed);
    let both = parse("lid=sleep\napp_check=off");
    let asked: Vec<Question> = Question::ALL.into_iter().filter(|question| question.is_offered()).collect();
    let left: Vec<Question> = asked.into_iter().filter(|question| *question == Question::UndoSpace).collect();
    assert_eq!(both.questions(), left);
}

#[test]
fn waiting_or_answered_changes_nothing_the_server_reads() {
    let mut answered = Settings::default();
    Question::ALL.into_iter().for_each(|question| answered.answer(question, Answer::Keep));
    let records = |entry: &&Entry| entry.key.starts_with("answered_");
    for entry in ENTRIES.iter().filter(|entry| !records(entry)) {
        assert_eq!(entry.value(&answered), entry.value(&Settings::default()), "{}", entry.key);
    }
    let kept: Vec<&Entry> = ENTRIES.iter().filter(records).collect();
    assert_eq!(kept.len(), Question::ALL.len());
    assert!(kept.iter().all(|entry| !entry.is_reported && entry.row.is_none()));
}

#[test]
fn every_question_has_its_setting() {
    for question in Question::ALL {
        let entry = question.entry().unwrap();
        assert_eq!((entry.key, entry.kind()), (question.key(), crate::config::registry::Kind::Choice));
    }
}
