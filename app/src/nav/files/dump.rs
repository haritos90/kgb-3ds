//! A Luma3DS crash dump on the top screen, read off-thread.

use std::io;

use server::dump::{self, Dump, Exception, Processor};
use server::platform::{Entry, Fs};
use server::state::Note;
use ui::Label;
use ui::model::{Bottom, DumpPage, DumpRow, FileKind, List, Pager, Top, Word};
use ui::screens::{DUMP_WORDS, PROPERTY_ROWS, PROPERTY_WINDOW, fact_column};

use super::looks::Item;
use super::panel::stamp;
use super::prompts::Blocked;
use super::reading::Reading;
use super::{Ask, Frame, Keys, Page, State};
use crate::app::App;
use crate::language;

const STACK_WORD_BYTES: usize = 4;

/// A dump laid out in rows.
pub struct Shown(Vec<DumpRow>);

fn fact(label: Label, value: String) -> DumpRow {
    DumpRow::Fact { label: language::string(label), value }
}

fn word(name: String, value: u32) -> Word {
    Word { name, value: format!("{value:08X}") }
}

/// Words in rows of `DUMP_WORDS`.
fn grid(words: &[Word]) -> Vec<DumpRow> {
    words.chunks(DUMP_WORDS).map(|row| DumpRow::Words(row.to_vec())).collect()
}

fn processor(processor: Processor) -> String {
    match processor {
        Processor::Arm9 => language::string(Label::DumpArm9),
        Processor::Arm11 { core } => language::fill(Label::DumpArm11, &[&core.to_string()]),
    }
}

fn exception(exception: Exception) -> String {
    let label = match exception {
        Exception::Fiq => Label::DumpFiq,
        Exception::UndefinedInstruction => Label::DumpUndefinedInstruction,
        Exception::PrefetchAbort => Label::DumpPrefetchAbort,
        Exception::DataAbort => Label::DumpDataAbort,
        Exception::KernelPanic => Label::DumpKernelPanic,
        Exception::SvcBreak => Label::DumpSvcBreak,
        Exception::Other(kind) => return language::fill(Label::DumpOther, &[&kind.to_string()]),
    };
    language::string(label)
}

/// Facts, registers, then the sizes and the stack's first words.
fn rows(dump: &Dump) -> Vec<DumpRow> {
    let head =
        [fact(Label::FactProcessor, processor(dump.processor)), fact(Label::FactException, exception(dump.exception))];
    let process = dump.process.iter().flat_map(|process| {
        [fact(Label::FactProcess, process.name.clone()), fact(Label::FactTitleId, format!("{:016X}", process.title))]
    });
    let registers: Vec<Word> =
        dump.registers.iter().map(|register| word(register.name.to_string(), register.value)).collect();
    let sizes = [
        fact(Label::FactCodeDump, language::size(u64::from(dump.code_bytes))),
        fact(Label::FactStackDump, language::size(u64::from(dump.stack_bytes))),
    ];
    let stack: Vec<Word> = dump
        .stack
        .iter()
        .enumerate()
        .map(|(i, value)| word(format!("+{:02X}", i * STACK_WORD_BYTES), *value))
        .collect();
    let rows = head.into_iter().chain(process).chain(grid(&registers)).chain(sizes);
    rows.chain(grid(&stack)).collect()
}

/// Reads the dump at `item` and lays it out.
#[optimize(size)]
fn read(fs: &dyn Fs, state: &server::state::State, item: &Item) -> Result<Shown, Blocked> {
    match dump::read(fs, &item.path) {
        Ok(dump) => Ok(Shown(rows(&dump))),
        Err(error) if matches!(error.kind(), io::ErrorKind::InvalidData | io::ErrorKind::FileTooLarge) => {
            Err(Blocked::NotCrashDump)
        }
        Err(error) => {
            state.log(Note::view_failed(item.name(), &error));
            Err(Blocked::Unreadable)
        }
    }
}

fn dump_rows(dumping: &Reading<Shown>) -> &[DumpRow] {
    dumping.shown().map_or(&[], |shown| shown.0.as_slice())
}

impl State {
    /// Shows the dump at `item` on top once read.
    pub(super) fn read_dump(&mut self, item: Item) {
        self.page = Page::Dump;
        self.dumping.open(item);
    }

    /// Takes a finished read, starts the wanted one; may ask.
    pub(super) fn dump_prepare(&mut self, app: &App) -> Option<Ask> {
        let step = self.dumping.advance(app, self.page == Page::Dump, read);
        self.take_step(step)
    }

    /// B leaves; the pad scrolls.
    pub(super) fn dump_input(&mut self, keys: &Keys) {
        let step = self.dumping.input(keys, PROPERTY_WINDOW, dump_rows(&self.dumping).len());
        self.take_step(step);
    }

    pub(super) fn dump_top(&self) -> Top {
        let rows = dump_rows(&self.dumping);
        let offset = self.dumping.scrolled(PROPERTY_WINDOW, rows.len());
        let touched = PROPERTY_WINDOW.touched(offset, rows.len());
        let list = List { first: touched.start, rows: rows[touched].to_vec(), cursor: None, total: rows.len() };
        let empty = if self.dumping.is_read() { String::new() } else { language::string(Label::EmptyLoading) };
        let value_left = fact_column(rows.iter().filter_map(DumpRow::label));
        Top::Dump(DumpPage { rows: list, shift: PROPERTY_WINDOW.shift(offset), empty, value_left })
    }

    pub(super) fn dump_bottom(&self, frame: &Frame) -> Bottom {
        let item = self.dumping.items().next();
        // The row tells the date while it is the dump's.
        let is_shown = |entry: &&Entry| item.is_some_and(|item| item.name() == entry.name);
        let entry = self.entries.get(self.file.cursor()).filter(is_shown);
        let total = dump_rows(&self.dumping).len();
        let offset = self.dumping.scrolled(PROPERTY_WINDOW, total);
        let first = PROPERTY_WINDOW.first(offset);
        let size = item.map_or_default(|item| language::size(item.size));
        let detail = match entry.and_then(|entry| self.mtime_of(entry)) {
            Some(at) => language::fill(Label::FilesSummary, &[&size, &stamp(frame, at, Label::TimeMoment)]),
            None => size,
        };
        Bottom::Pager(Pager {
            head: language::string(Label::HeadCrashDump),
            name: item.map_or_default(|item| item.name().to_string()),
            detail,
            icon: None,
            kind: FileKind::Other,
            window: PROPERTY_WINDOW,
            first,
            shown: total.saturating_sub(first).min(PROPERTY_ROWS),
            total,
            shift: PROPERTY_WINDOW.shift(offset),
            header: None,
            more: None,
        })
    }
}
