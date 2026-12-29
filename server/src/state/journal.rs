//! The log: typed lines, newest last, a fixed number kept.

use std::collections::VecDeque;
use std::collections::vec_deque;

use lang::{Language, Locale};

use crate::failure::Fault;
use crate::json::Object;
use crate::message::{Kind, Level, Message, Value};
use crate::time::{DateFormat, clock_seconds, format_date};

/// The header line of the saved records.
pub const SAVED_HEADER: &str = "time\tid\ttype\tlang\ttext";

/// A value with tabs and breaks as spaces.
fn field(value: &str) -> String {
    value.replace(['\t', '\r', '\n'], " ")
}

/// A message and its values, typed until shown.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Note {
    pub message: Message,
    /// In the order of the message's text.
    values: Box<[Value]>,
}

const _: () = assert!(size_of::<Note>() <= 64);

impl Note {
    /// `message` with its values, in its text's order.
    #[optimize(size)]
    pub(crate) fn of(message: Message, values: Box<[Value]>) -> Note {
        Note { message, values }
    }

    /// `message` with no values.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn plain(message: Message) -> Note {
        Note { message, values: Box::default() }
    }

    /// `message` with one text value.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn of_text(message: Message, text: &str) -> Note {
        Note { message, values: Box::new([Value::Text(text.into())]) }
    }

    /// `message` with one cause.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn of_cause(message: Message, cause: Fault) -> Note {
        Note { message, values: Box::new([Value::Cause(cause)]) }
    }

    /// `message` with one text and one cause.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn of_text_cause(message: Message, text: &str, cause: Fault) -> Note {
        Note { message, values: Box::new([Value::Text(text.into()), Value::Cause(cause)]) }
    }

    /// `message` with two text values.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn of_texts(message: Message, first: &str, second: &str) -> Note {
        Note { message, values: Box::new([Value::Text(first.into()), Value::Text(second.into())]) }
    }

    /// `message` with one count value.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn of_count(message: Message, count: u64) -> Note {
        Note { message, values: Box::new([Value::Count(count)]) }
    }

    /// `message` with one text and one byte size.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn of_text_size(message: Message, text: &str, size: u64) -> Note {
        Note { message, values: Box::new([Value::Text(text.into()), Value::Size(size)]) }
    }

    pub fn kind(&self) -> Kind {
        self.message.kind()
    }

    pub fn values(&self) -> &[Value] {
        &self.values
    }

    /// The values in `language`'s words, in order.
    #[optimize(size)]
    pub fn words(&self, locale: Locale) -> Vec<String> {
        self.values.iter().map(|value| value.text(locale)).collect()
    }

    #[optimize(size)]
    pub fn text(&self, locale: Locale) -> String {
        let words = self.words(locale);
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        match self.count() {
            Some(n) => locale.language.counted_with(self.message.label(), n, &words),
            None => locale.language.fill(self.message.label(), &words),
        }
    }

    /// The count that picks a counted text's form.
    #[optimize(size)]
    pub fn count(&self) -> Option<usize> {
        match self.values.get(self.message.plural_at()?) {
            Some(Value::Count(n)) => Some(*n as usize),
            _ => None,
        }
    }

    /// The values as fields, by their names.
    #[optimize(size)]
    pub fn json(&self, locale: Locale) -> Object {
        let fields = self.message.names().iter().zip(&self.values);
        fields.fold(Object::new(), |obj, (name, value)| value.json(obj, name, locale))
    }

    /// The bytes its values take beside the log's ring.
    #[optimize(size)]
    pub fn held_bytes(&self) -> usize {
        size_of_val(&*self.values) + self.values.iter().map(Value::heap_bytes).sum::<usize>()
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Line {
    /// When it was written, seconds since the epoch.
    pub at: u64,
    pub note: Note,
}

impl Line {
    /// A line written at `at` seconds.
    pub fn new(at: u64, note: Note) -> Line {
        Line { at, note }
    }

    pub fn kind(&self) -> Kind {
        self.note.kind()
    }

    pub fn level(&self) -> Level {
        self.note.message.level()
    }

    /// When it was written, as `HH:MM:SS`.
    pub fn time(&self) -> String {
        clock_seconds(self.at)
    }

    pub fn text(&self, locale: Locale) -> String {
        self.note.text(locale)
    }

    /// One tab-separated record, its day in `date`.
    #[optimize(size)]
    pub fn saved(&self, locale: Locale, date: DateFormat) -> String {
        let language: Language = locale.language;
        let (date, time) = (format_date(self.at, date, language), self.time());
        let text = field(&self.text(locale));
        format!("{date} {time}\t{}\t{}\t{}\t{text}", self.note.message.key(), self.kind().name(), language.code())
    }

    /// Time, message key, type, level, text and values.
    #[optimize(size)]
    pub fn json(&self, locale: Locale) -> Object {
        let obj = Object::new().string("time", &self.time()).string("key", self.note.message.key());
        let obj = obj.string("type", self.kind().name()).string("level", self.level().name());
        let obj = obj.string("text", &self.text(locale));
        obj.object("values", self.note.json(locale))
    }
}

/// The lines `level` shows, lent under the log's lock.
pub struct Shown<'a> {
    lines: vec_deque::Iter<'a, Line>,
    level: Level,
    /// How many are still to come.
    left: usize,
}

impl<'a> Iterator for Shown<'a> {
    type Item = &'a Line;

    fn next(&mut self) -> Option<&'a Line> {
        let level = self.level;
        let line = self.lines.find(|line| level.shows(line.level())).filter(|_| self.left > 0)?;
        self.left -= 1;
        Some(line)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl ExactSizeIterator for Shown<'_> {}

/// A page of the log, lent under its lock.
pub struct LogPage<'a> {
    pub lines: Shown<'a>,
    /// The first line's place among those shown.
    pub first: usize,
    /// Lines shown at the page's level.
    pub total: usize,
}

/// Lines after a sequence number, lent under the log's lock.
pub struct LogSince<'a> {
    pub lines: vec_deque::Iter<'a, Line>,
    /// The latest sequence number.
    pub seq: u64,
}

impl<'a> LogSince<'a> {
    /// The new lines a view at `level` shows.
    pub fn shown(self, level: Level) -> impl DoubleEndedIterator<Item = &'a Line> {
        self.lines.filter(move |line| level.shows(line.level()))
    }
}

pub(super) struct Journal {
    seq: u64,
    lines: VecDeque<Line>,
    capacity: usize,
    /// Most bytes the lines may hold beside the ring.
    budget: usize,
    /// Bytes the lines hold beside the ring.
    held: usize,
}

impl Journal {
    pub(super) fn new(capacity: usize, budget: usize) -> Journal {
        Journal { seq: 0, lines: VecDeque::with_capacity(capacity), capacity, budget, held: 0 }
    }

    /// Adds `line`; the oldest go to keep count and budget.
    pub(super) fn push(&mut self, line: Line) {
        let bytes = line.note.held_bytes();
        while self.lines.len() >= self.capacity || (!self.lines.is_empty() && self.held + bytes > self.budget) {
            let oldest = self.lines.pop_front().map_or(0, |oldest| oldest.note.held_bytes());
            self.held -= oldest;
        }
        self.held += bytes;
        self.lines.push_back(line);
        self.seq += 1;
    }

    /// Bytes the lines hold beside the ring.
    #[cfg(test)]
    pub(super) fn held_bytes(&self) -> usize {
        self.held
    }

    /// How many lines a view at `level` shows.
    pub(super) fn count(&self, level: Level) -> usize {
        self.lines.iter().filter(|line| level.shows(line.level())).count()
    }

    /// `rows` lines `level` shows from `first`, or the newest.
    pub(super) fn page(&self, level: Level, first: Option<usize>, rows: usize) -> LogPage<'_> {
        let total = self.count(level);
        let first = first.unwrap_or(usize::MAX).min(total.saturating_sub(rows));
        let mut places = self.lines.iter().enumerate().filter(|(_, line)| level.shows(line.level()));
        let start = places.nth(first).map_or(self.lines.len(), |(at, _)| at);
        let lines = Shown { lines: self.lines.range(start..), level, left: rows.min(total - first) };
        LogPage { lines, first, total }
    }

    /// Lines logged after `seq`.
    pub(super) fn since(&self, seq: u64) -> LogSince<'_> {
        let fresh = usize::try_from(self.seq.saturating_sub(seq)).unwrap_or(usize::MAX).min(self.lines.len());
        LogSince { lines: self.lines.range(self.lines.len() - fresh..), seq: self.seq }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::failure::{Failure, Fault};
    use crate::state::Figures;

    /// 2026-11-26 14:16:31.
    const AT: u64 = 1_795_702_591;

    fn line(note: Note) -> Line {
        Line::new(AT, note)
    }

    #[test]
    fn the_saved_form_is_a_tab_separated_record() {
        let saved = |note| line(note).saved(Language::DEFAULT.locale(), DateFormat::YearMonthDay);
        let first = "2026-11-26 14:16:31";
        assert_eq!(
            saved(Note::device_connected("a")),
            format!("{first}\tdevice_connected\tinfo\ten\tDevice a connected")
        );
        assert_eq!(saved(Note::dav_folder_made("/b")), format!("{first}\tdav_folder_made\tsuccess\ten\tMKCOL /b"));
        let dotted =
            line(Note::device_connected("a")).saved(Language::DEFAULT.locale(), DateFormat::DayMonthYearDotted);
        assert!(dotted.starts_with(&format!(
            "{} 14:16:31\t",
            format_date(AT, DateFormat::DayMonthYearDotted, Language::DEFAULT)
        )));
        assert_eq!(saved(Note::wifi_lost("Home")), format!("{first}\twifi_lost\twarning\ten\tWIFI Home lost"));
        let failed = saved(Note::list_failed("/c", Failure::NotFound));
        assert_eq!(failed, format!("{first}\tlist_failed\terror\ten\tLIST /c: not found"));
        assert_eq!(SAVED_HEADER.split('\t').count(), 5);
    }

    #[test]
    fn a_tab_or_break_in_a_value_stays_in_the_record() {
        let saved =
            line(Note::device_connected("a\tb\r\nc")).saved(Language::DEFAULT.locale(), DateFormat::YearMonthDay);
        assert!(saved.ends_with("\ten\tDevice a b  c connected"));
        assert_eq!(saved.matches('\t').count(), 4);
    }

    #[test]
    fn the_date_follows_midnight_and_the_screen_keeps_the_time() {
        let before = Line::new(AT - 14 * 3600 - 16 * 60 - 32, Note::device_connected("a"));
        let after = Line::new(AT - 14 * 3600 - 16 * 60 - 31, Note::device_connected("a"));
        assert!(
            before.saved(Language::DEFAULT.locale(), DateFormat::YearMonthDay).starts_with("2026-11-25 23:59:59\t")
        );
        assert!(after.saved(Language::DEFAULT.locale(), DateFormat::YearMonthDay).starts_with("2026-11-26 00:00:00\t"));
        assert_eq!((before.time(), after.time()), ("23:59:59".into(), "00:00:00".into()));
    }

    #[test]
    fn the_json_carries_the_key_type_and_level() {
        let json = line(Note::device_connected("say \"hi\"")).json(Language::DEFAULT.locale()).end();
        let text = r#""key":"device_connected","type":"info","level":"normal","text":"Device say \"hi\" connected","values":{"device":"say \"hi\""}}"#;
        assert_eq!(json, format!(r#"{{"time":"14:16:31",{text}"#));
    }

    #[test]
    fn the_json_keeps_values_typed_by_name() {
        let failed = Note::install_failed("a.cia", 2048, Failure::SdFull).json(Language::DEFAULT.locale()).end();
        assert!(failed.starts_with(r#"{"name":"a.cia","size":2048,"cause":{"code":"sd_full","#), "{failed}");
        let figures = Figures { bytes: 3 << 20, rate: Some(1 << 20), busy: None };
        let uploaded = Note::file_uploaded("/a", figures).json(Language::DEFAULT.locale()).end();
        assert_eq!(uploaded, r#"{"path":"/a","figures":{"bytes":3145728,"rate":1048576,"busy":null}}"#);
        let paths = ["/a.png".to_string(), "/b.png".to_string()];
        let shot = Note::screenshot_saved(std::time::Duration::from_millis(380), &paths);
        assert_eq!(shot.json(Language::DEFAULT.locale()).end(), r#"{"paths":["/a.png","/b.png"],"took":380}"#);
        assert_eq!(shot.text(Language::DEFAULT.locale()), "SAVE screenshot /a.png, /b.png in 0.4 s");
    }

    #[test]
    fn values_keep_their_order_and_are_put_in_words_when_shown() {
        let note = Note::dav_copied("/a", "");
        assert_eq!(note.words(Language::DEFAULT.locale()), ["/a", ""]);
        assert!(Note::autostart_off().values().is_empty());
        assert_eq!(note.text(Language::DEFAULT.locale()), "COPY /a to ");
        let failed = Note::list_failed("/c", Fault::of_io(&std::io::Error::other("rc 1")));
        assert_eq!(failed.values()[1], Value::Cause(Fault { failure: Failure::Failed, detail: Some("rc 1".into()) }));
        assert_eq!(failed.text(Language::DEFAULT.locale()), "LIST /c: operation failed (rc 1)");
        assert_eq!(Note::handler_panic(None).text(Language::DEFAULT.locale()), "PANIC request: without a message");
    }

    #[test]
    fn counts_are_grouped_by_the_marks_and_ports_are_not() {
        let spaced = Locale::new(Language::DEFAULT, lang::NumberFormat::SpacePoint);
        let swept = Note::undo_swept(1500);
        assert_eq!(swept.text(Language::DEFAULT.locale()), "CLEAR 1,500 unlisted items from the undo space");
        assert_eq!(swept.text(spaced), "CLEAR 1\u{a0}500 unlisted items from the undo space");
        assert_eq!(Note::undo_swept(999).words(spaced), ["999"]);
        assert_eq!(Note::listening(8080).text(spaced), "LISTEN on port 8080");
    }

    #[test]
    fn pages_and_new_lines_are_lent_in_order() {
        let mut journal = Journal::new(4, usize::MAX);
        (0..6).for_each(|i| journal.push(line(Note::device_connected(&i.to_string()))));
        let shown = |lines: vec_deque::Iter<'_, Line>| {
            lines.map(|line| line.note.words(Language::DEFAULT.locale()).concat()).collect::<Vec<_>>()
        };
        let newest = journal.page(Level::Normal, None, 3);
        let words = |lines: Shown<'_>| {
            lines.map(|line| line.note.words(Language::DEFAULT.locale()).concat()).collect::<Vec<_>>()
        };
        assert_eq!((newest.first, newest.total, words(newest.lines)), (1, 4, vec!["3".into(), "4".into(), "5".into()]));
        let fresh = journal.since(4);
        assert_eq!((fresh.seq, shown(fresh.lines)), (6, vec!["4".into(), "5".into()]));
        assert_eq!(shown(journal.since(0).lines).len(), 4);
        assert_eq!(journal.page(Level::Normal, Some(0), 9).lines.len(), 4);
    }

    #[test]
    fn a_page_counts_and_lends_only_what_its_level_shows() {
        let mut journal = Journal::new(8, usize::MAX);
        let asked = |i: u64| Note::device_name_asked(&i.to_string(), 1);
        (0..6).for_each(|i| journal.push(line(if i % 2 == 0 { asked(i) } else { Note::listening(i) })));
        let words = |page: LogPage<'_>| {
            (
                page.first,
                page.total,
                page.lines.map(|line| line.note.words(Language::DEFAULT.locale())[0].clone()).collect::<Vec<_>>(),
            )
        };
        assert_eq!((journal.count(Level::Key), journal.count(Level::Verbose)), (3, 6));
        assert_eq!(words(journal.page(Level::Key, None, 2)), (1, 3, vec!["3".into(), "5".into()]));
        assert_eq!(words(journal.page(Level::Key, Some(0), 2)), (0, 3, vec!["1".into(), "3".into()]));
        assert_eq!(words(journal.page(Level::Verbose, Some(4), 9)).2.len(), 6);
        let page = journal.page(Level::Normal, Some(1), 5);
        assert_eq!((page.lines.len(), page.first), (3, 0));
        assert_eq!(words(Journal::new(4, usize::MAX).page(Level::Key, None, 3)), (0, 0, Vec::new()));
    }
}

#[cfg(test)]
mod budget {
    use super::*;

    fn line(note: Note) -> Line {
        Line::new(0, note)
    }

    fn held(journal: &Journal) -> usize {
        journal.since(0).lines.map(|line| line.note.held_bytes()).sum()
    }

    #[test]
    fn the_lines_stay_within_their_byte_budget() {
        let stats = |text: &str| Note::transfer_stats_in("PUT /a", text);
        let large = "x".repeat(400);
        let each = stats(&large).held_bytes();
        let mut journal = Journal::new(64, each * 10);
        (0..30).for_each(|_| journal.push(line(stats(&large))));
        assert_eq!((journal.since(0).lines.len(), journal.held_bytes(), journal.since(0).seq), (10, each * 10, 30));
        // Small lines take the room the large ones leave.
        (0..64).for_each(|i| journal.push(line(Note::listening(i))));
        assert_eq!((journal.since(0).lines.len(), journal.held_bytes()), (64, held(&journal)));
        // A line over the budget stays, alone.
        journal.push(line(stats(&"y".repeat(each * 20))));
        assert_eq!((journal.since(0).lines.len(), journal.held_bytes()), (1, held(&journal)));
        assert!(journal.held_bytes() > each * 10);
    }

    #[test]
    fn a_line_holds_its_values_and_their_words() {
        let one = size_of::<Value>();
        assert_eq!(Note::listening(80).held_bytes(), one);
        assert_eq!(Note::device_connected("abc").held_bytes(), one + 3);
        assert_eq!(Note::dav_copied("/a", "/bc").held_bytes(), 2 * one + 5);
        let paths = ["/a.png".to_string()];
        let shot = Note::screenshot_saved(std::time::Duration::ZERO, &paths);
        assert_eq!(shot.held_bytes(), 2 * one + size_of::<Box<str>>() + 6);
    }
}
