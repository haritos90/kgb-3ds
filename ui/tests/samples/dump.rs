//! A Luma3DS crash dump, laid out as the app does.

use ui::model::{Bottom, BottomScreen, DumpPage, DumpRow, FileKind, Key, List, Pager, Tab, Top, TopScreen, Word};
use ui::screens::{DUMP_WORDS, PROPERTY_ROWS, PROPERTY_WINDOW, fact_column};

use super::dates;
use super::{hints, own, status};

pub const NAME: &str = "crash_dump_00000002.dmp";
const DETAIL: &str = "4.0 KB · {2026-11-26}, 21:47";
const ARM11_NAMES: [&str; 23] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "sp", "lr", "pc", "cpsr", "dfsr",
    "ifsr", "far", "fpexc", "fpinst", "fpinst2",
];
const ARM11_VALUES: [u32; 23] = [
    0x0811_2C40,
    0x0000_0001,
    0x0000_0000,
    0x0811_2C40,
    0x0000_0000,
    0x0846_51F0,
    0x0000_0003,
    0xFFFF_FFFF,
    0x0848_4410,
    0x0811_2C40,
    0x0023_E1A4,
    0x1FFA_F600,
    0x0848_4418,
    0x0846_5158,
    0x001E_4F2C,
    0x001C_E9B8,
    0x2007_0010,
    0x0000_0005,
    0x0000_0001,
    0x0000_0000,
    0x0000_0000,
    0xEE20_0B01,
    0xEE20_0B01,
];
const STACK: [u32; 8] =
    [0x0848_4410, 0x0000_0001, 0x0000_0000, 0x0000_000C, 0x0000_0000, 0x0804_4300, 0x0000_0000, 0x0804_4310];

fn fact(label: &str, value: &str) -> DumpRow {
    DumpRow::Fact { label: own(label), value: own(value) }
}

/// Words in rows, as the app groups them.
fn grid(words: impl Iterator<Item = (String, u32)>) -> Vec<DumpRow> {
    let words: Vec<Word> = words.map(|(name, value)| Word { name, value: format!("{value:08X}") }).collect();
    words.chunks(DUMP_WORDS).map(|row| DumpRow::Words(row.to_vec())).collect()
}

/// Every row of a dump, as the app builds them.
fn rows(processor: &str, exception: &str, process: Option<(&str, &str)>, registers: usize) -> Vec<DumpRow> {
    let head = [fact("Processor", processor), fact("Exception", exception)];
    let process = process.into_iter().flat_map(|(name, title)| [fact("Process", name), fact("Title ID", title)]);
    let named = ARM11_NAMES.iter().zip(ARM11_VALUES).take(registers).map(|(name, value)| (own(name), value));
    let sizes = [fact("Code dump", "96 B"), fact("Stack dump", "3.8 KB")];
    let stack = STACK.iter().enumerate().map(|(i, value)| (format!("+{:02X}", i * 4), *value));
    head.into_iter().chain(process).chain(grid(named)).chain(sizes).chain(grid(stack)).collect()
}

fn arm11() -> Vec<DumpRow> {
    rows("Arm11, core 1", "Data abort", Some(("kgb", "000400000F3D5E00")), 23)
}

fn arm9() -> Vec<DumpRow> {
    rows("Arm9", "Prefetch abort (svcBreak)", None, 17)
}

/// The rows the page touches from `offset` pixels.
fn page(all: &[DumpRow], offset: i32) -> Top {
    let offset = PROPERTY_WINDOW.clamp(offset, all.len());
    let touched = PROPERTY_WINDOW.touched(offset, all.len());
    let rows = List { first: touched.start, rows: all[touched].to_vec(), cursor: None, total: all.len() };
    let value_left = fact_column(all.iter().filter_map(DumpRow::label));
    Top::Dump(DumpPage { rows, shift: PROPERTY_WINDOW.shift(offset), empty: String::new(), value_left })
}

fn top(body: Top) -> TopScreen {
    TopScreen {
        status: status(),
        body,
        hints: hints(&[(&[Key::B], "Back")]),
        has_tabs: true,
        screenshot: None,
        held: None,
    }
}

fn reader(all: &[DumpRow], offset: i32) -> BottomScreen {
    let offset = PROPERTY_WINDOW.clamp(offset, all.len());
    let (first, total) = (PROPERTY_WINDOW.first(offset), all.len());
    let body = Pager {
        head: own("Crash dump"),
        name: own(NAME),
        detail: dates::with(DETAIL),
        icon: None,
        kind: FileKind::Other,
        window: PROPERTY_WINDOW,
        first,
        shown: total.saturating_sub(first).min(PROPERTY_ROWS),
        total,
        shift: PROPERTY_WINDOW.shift(offset),
        header: None,
        more: None,
    };
    BottomScreen { tab: Tab::Files, body: Bottom::Pager(body), prompt: None, flow: None, held: None }
}

/// The end of the page, in pixels.
fn end(all: &[DumpRow]) -> i32 {
    PROPERTY_WINDOW.end(all.len())
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let loading = DumpPage {
        rows: List { rows: Vec::new(), cursor: None, first: 0, total: 0 },
        shift: 0,
        empty: own("Loading"),
        value_left: fact_column([]),
    };
    vec![
        ("browse-dump", top(page(&arm11(), 0))),
        ("browse-dump-end", top(page(&arm11(), end(&arm11())))),
        ("browse-dump-part", top(page(&arm11(), 7))),
        ("browse-dump-arm9", top(page(&arm9(), 0))),
        ("browse-dump-loading", top(Top::Dump(loading))),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("browse-dump", reader(&arm11(), 0)),
        ("browse-dump-end", reader(&arm11(), end(&arm11()))),
        ("browse-dump-loading", reader(&[], 0)),
    ]
}
