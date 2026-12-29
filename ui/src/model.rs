//! What the screens show; `screens` draws these.

mod card;
mod clocks;
pub mod controls;
mod diag;
mod editor;
mod files;
mod held;
mod jobs;
mod lists;
mod log;
mod menu;
mod music;
mod pager;
mod prompt;
mod reader;
mod scan;
mod scroll;
mod search;
mod settings;
mod setup;
mod store;
mod touch;
mod unlock;
mod values;

use std::borrow::Cow;
use std::sync::Arc;

pub use card::{
    ATTRIBUTE_KEYS, Attribute, CardPlace, CardType, CellValue, Column, Letter, TABLE_ROWS, TYPE_KEYS, TableCell,
};
pub use clocks::{ClockPage, Readings, Sheet, SheetButton, SheetField, Step};
pub use controls::Binding;
pub use diag::{Axes, Facts, Gauge, Graph, Monitor, Motion, Pad, Panel, Table, TableRow, Trace};
pub use editor::{
    Back, Band, Capital, Caret, CaretMove, ENGLISH, EditorPage, EditorRow, HeldLetter, KeyAction, KeyDef, KeyPage,
    KeyRow, Keyboard, LETTERS, Letters, LineField, ROW_KEYS, Shift, Spot, Spots, VimBoard, VimMode, VimNote, VimPage,
};
pub use files::{
    Acts, Cell, Fact, FileEntry, FileInfo, FileKind, FileList, FilePanel, Grid, Mark, MiniPlayer, MusicView,
    PREVIEW_HEIGHT, PREVIEW_WIDTH, PanelEmpty, PictureControls, PictureSwitch, Preview, Properties, Seen, ShotScreen,
    Storage, Zooming,
};
pub use held::Held;
pub use jobs::{Counts, JobDetail, JobLine, JobList, JobMotion, JobRow, Kind, Stage, WhenDone};
pub use lists::{
    Action, Focus, Part, Slot, TicketFact, TicketList, TicketPanel, TicketPart, TicketRow, TitleFilter, TitleList,
    TitlePanel,
};
pub use log::{LogLine, LogLines, LogPage};
pub use menu::{Menu, MenuRow, Opens, Switch};
pub use music::{Flowing, PlayerPanel, Playing, Queued, Repeat};
pub use pager::{DumpPage, DumpRow, FactGroup, FactPage, FactRow, Pager, TextPage, Word};
pub use prompt::{CONFIRM_KEY, Choice, PICK_KEY, Prompt};
pub use reader::{ReaderRow, ReaderSize, ReaderView, Release, STICK_REST, Scroll, ScrollPace, Steer};
pub use scan::{Corner, ScanCard, Viewfinder};
pub(crate) use scroll::{Glide, Trail};
pub use scroll::{Place, Window, wrap};
pub use search::{SEARCH_CHARS, Search};
pub use settings::{Draft, Edit, Picker, SettingHelp};
pub use setup::{SetupAnswer, SetupAnswers, SetupQuestion};
pub use store::{
    AddedList, AddedPanel, AddedStore, Found, GameDetail, Standing, StoreCheck, StoreDetail, StoreFilter, StoreItem,
    StoreList, StorePanel, StoreRow, StoreSection,
};
pub use touch::Touch;
pub use unlock::{KeySequence, SEQUENCE_KEYS};
pub use values::{
    CodeTimer, Command, Line, MarkBand, MarkGauge, Pair, PinClock, Progress, Speed, StatusMarks, WebAccess,
};

/// A square RGB565 image, row-major.
pub type Icon = Arc<[u16]>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Home,
    Titles,
    Files,
    Music,
    Homebrew,
    Store,
    System,
}

impl Tab {
    pub const ALL: [Tab; 7] = [Tab::Home, Tab::Titles, Tab::Files, Tab::Music, Tab::Homebrew, Tab::Store, Tab::System];
}

/// Buttons shown as badges and returned by taps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[expect(clippy::min_ident_chars, reason = "the console's button names")]
pub enum Key {
    A,
    B,
    X,
    Y,
    L,
    R,
    Left,
    Right,
    Up,
    Down,
    Select,
    Start,
    /// The New 3DS shoulder keys; together they save a screenshot.
    ZL,
    ZR,
}

impl Key {
    /// Named on the bottom line; other keys have buttons.
    pub fn is_general(self) -> bool {
        matches!(self, Key::A | Key::B | Key::L | Key::R)
    }

    /// A, B, X and Y: the face buttons.
    pub fn is_face(self) -> bool {
        matches!(self, Key::A | Key::B | Key::X | Key::Y)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Plain,
    Muted,
    Accent,
    Good,
    Warn,
    Bad,
    /// A label over the rows below; it answers nothing.
    Heading,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Serve {
    On,
    Off,
    Waiting,
}

/// The bar across the top screen.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Status {
    pub version: String,
    pub date: String,
    pub clock: String,
    /// Percent.
    pub battery: Option<u8>,
    pub is_charging: bool,
    /// Bars, 0 to 3.
    pub wifi: u8,
    pub is_debug: bool,
    /// Shows the NAND access pill in place of debug.
    pub has_nand_access: bool,
    /// An open page shows a warning pill on every tab.
    pub web: WebAccess,
    /// CPU and RAM gauges shown in place of the date.
    pub marks: Option<StatusMarks>,
}

/// One entry of the top screen's hint strip.
#[derive(Clone, PartialEq, Debug)]
pub struct Hint {
    pub keys: Cow<'static, [Key]>,
    pub label: Cow<'static, str>,
    /// Shown as one `+`-joined pill; otherwise separate caps.
    pub is_chord: bool,
}

impl Hint {
    pub fn new(keys: impl Into<Cow<'static, [Key]>>, label: impl Into<Cow<'static, str>>) -> Hint {
        Hint { keys: keys.into(), label: label.into(), is_chord: false }
    }

    /// Fixed keys and label; nothing is copied.
    pub const fn fixed(keys: &'static [Key], label: &'static str) -> Hint {
        Hint { keys: Cow::Borrowed(keys), label: Cow::Borrowed(label), is_chord: false }
    }

    /// Keys pressed together, shown in one pill.
    pub fn chord(keys: impl Into<Cow<'static, [Key]>>, label: impl Into<Cow<'static, str>>) -> Hint {
        Hint { keys: keys.into(), label: label.into(), is_chord: true }
    }

    /// Fixed chord keys and label; nothing is copied.
    pub const fn fixed_chord(keys: &'static [Key], label: &'static str) -> Hint {
        Hint { keys: Cow::Borrowed(keys), label: Cow::Borrowed(label), is_chord: true }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct TopScreen {
    pub status: Status,
    pub body: Top,
    pub hints: Vec<Hint>,
    /// Adds "L R Tabs" at the bottom line's right end.
    pub has_tabs: bool,
    /// The keys named "Screenshot" at the right, before any tabs.
    pub screenshot: Option<[Key; 2]>,
    /// A key held alone; what it acts through lights.
    pub held: Option<Key>,
}

impl TopScreen {
    /// Whether the bottom line names `key`, tabs included.
    pub fn names(&self, key: Key) -> bool {
        self.hints.iter().any(|hint| hint.keys.contains(&key)) || (self.has_tabs && controls::TABS.contains(&key))
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Top {
    /// Boxed: every top screen would take its size.
    Home(Box<Home>),
    /// The folder's list.
    Files(FileList),
    Titles(TitleList),
    /// A title's tickets.
    Tickets(TicketList),
    /// A text file, a screenful at a time.
    Text(TextPage),
    /// Labels and values; a long value takes more rows.
    Properties(FactPage),
    /// A crash dump's facts and registers.
    Dump(DumpPage),
    /// Four groups of live readings.
    System(Vec<Panel>),
    Setting(SettingHelp),
    Code(CodeTimer),
    Debug(DebugInfo),
    Log(LogLines),
    /// A message alone on the screen, such as an update.
    Notice(Notice),
    /// Release notes to the bottom edge; no key line.
    Reader(ReaderView),
    /// The whole screen as RGB565 rows.
    Picture(Arc<[u16]>),
    /// The camera's live picture, whole.
    Scan(Viewfinder),
    Facts(Facts),
    Pad(Pad),
    Monitor(Monitor),
    /// Values in their colours, such as the clocks.
    Readings(Readings),
    /// A start question and why it is asked.
    Setup(SetupQuestion),
    /// Mixed lines through the console's font.
    FontTest,
    /// A text file being edited, its caret's line marked.
    Editor(EditorPage),
    /// The song that plays, and the queue.
    Playing(Playing),
    Store(StoreList),
    /// Boxed: every page would take its size.
    AddedStore(Box<AddedList>),
}

impl Top {
    /// Marks what the open menu acts on, in a list.
    pub fn set_focus(&mut self, focus: Focus) {
        match self {
            Top::Files(list) => list.focus = focus,
            Top::Titles(list) => list.focus = focus,
            Top::Store(list) => list.focus = focus,
            Top::AddedStore(added) => added.list.focus = focus,
            _ => {}
        }
    }
}

/// The server on the top screen.
#[derive(Clone, PartialEq, Debug)]
pub struct Home {
    pub serve: Serve,
    /// Shown as the state when not serving.
    pub note: String,
    /// The large address.
    pub address: String,
    /// Beside the state, such as the other address.
    pub second: String,
    pub pin: Option<String>,
    /// The NAND PIN while NAND access is on.
    pub nand_pin: Option<String>,
    /// The PIN's time left, drawn as a pie.
    pub clock: Option<PinClock>,
    /// The NAND PIN's time left, drawn the same.
    pub nand_clock: Option<PinClock>,
    /// Five, in cells of one width.
    pub facts: Vec<Pair>,
    /// Devices heard from lately, the most recent first.
    pub devices: Vec<Device>,
    pub speed: AllSpeed,
    /// The last row's values, in plaques.
    pub values: Vec<Plaque>,
}

/// The speed of all jobs together, in bytes per second.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct AllSpeed {
    pub now: u64,
    /// The fastest of the last minute.
    pub peak: u64,
    /// The last minute, oldest first.
    pub history: Vec<u32>,
}

/// A value of the row under the tiles.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Plaque {
    pub fact: Pair,
    /// Yellow; the last one fills the rest of the row.
    pub is_warning: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct TitleDetail {
    pub name: String,
    /// A line under the name; empty when it adds nothing.
    pub description: String,
    /// The pills under the name, such as "2015" and "EUR".
    pub tags: Vec<String>,
    /// A pill at the strip's right, such as "Files missing".
    pub state: Option<Line>,
    pub card: CardType,
    /// A cell for each attribute the type's places name.
    pub cells: Vec<TableCell>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct DebugInfo {
    /// Up to two.
    pub tests: Vec<Speed>,
    pub note: String,
    /// Up to six, three per row.
    pub facts: Vec<Pair>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct BottomScreen {
    pub tab: Tab,
    pub body: Bottom,
    /// Drawn over a dimmed body.
    pub prompt: Option<Arc<Prompt>>,
    /// What moves on the tabs; none while all rests.
    pub flow: Option<Flowing>,
    /// Lights what it acts through; L and R, their tab.
    pub held: Option<Held>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Bottom {
    Home(HomeControls),
    FilePanel(FilePanel),
    TitlePanel(TitlePanel),
    TicketPanel(TicketPanel),
    Grid(Grid),
    Properties(Properties),
    Picture(PictureControls),
    /// Under rows on the top screen.
    Pager(Pager),
    /// System, Settings, Debug and other lists of rows.
    Menu(Menu),
    /// A message that takes the whole screen.
    Notice(Notice),
    Log(LogPage),
    Pad(Pad),
    /// Debug: the Clocks menu and its sheets.
    Clocks(ClockPage),
    Unlock(KeySequence),
    /// Release notes from edge to edge; B alone leaves.
    Reader(ReaderView),
    /// A start question's answers.
    Setup(SetupAnswers),
    /// A full-screen QR code; any key closes it.
    Qr(QrCode),
    /// A picture's bottom screen under its top screen.
    Shot(ShotScreen),
    /// What to do while the camera looks.
    Scan(ScanCard),
    /// The editor's keys under the file.
    Keyboard(Keyboard),
    Player(PlayerPanel),
    /// Boxed: every page would take its size.
    StorePanel(Box<StorePanel>),
    /// Boxed: every page would take its size.
    AddedStore(Box<AddedPanel>),
}

/// A link drawn as a code over the touch screen.
#[derive(Clone, PartialEq, Debug)]
pub struct QrCode {
    pub link: String,
}

/// The server's controls, the jobs, and the selected job's.
#[derive(Clone, PartialEq, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct HomeControls {
    /// The server's button stops it; otherwise it starts it.
    pub stops_server: bool,
    /// Wi-Fi is up, which Remote install needs.
    pub is_online: bool,
    /// The server answers, which the QR code needs.
    pub is_serving: bool,
    pub jobs: JobList,
    /// Something can be done with the selected job.
    pub has_options: bool,
    pub when_done: WhenDone,
    /// Such as "1:13 left in all".
    pub summary: String,
    /// The values of `when_done`, while choosing.
    pub picker: Option<Picker>,
}

/// A device using the server.
#[derive(Clone, PartialEq, Debug)]
pub struct Device {
    /// Its address, when it gave no name.
    pub name: String,
    pub is_named: bool,
    /// Uploaded to the console, such as "1.9 GB".
    pub received: String,
    /// Sent by the console, such as "12 MB".
    pub sent: String,
    pub is_active: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Notice {
    /// Empty on the touch screen: the buttons stand alone.
    pub title: String,
    /// Without a title: small text under the first button.
    pub lines: Vec<Line>,
    pub progress: Option<Progress>,
    /// Buttons at the bottom, up to three.
    pub actions: Vec<Command>,
    /// A button acted on: in warning, others greyed, none answer.
    pub pressed: Option<Key>,
}

/// The visible part of a longer list.
#[derive(Clone, PartialEq, Debug)]
pub struct List<T> {
    pub rows: Vec<T>,
    /// Index into `rows`.
    pub cursor: Option<usize>,
    /// Position of `rows[0]` in the whole list.
    pub first: usize,
    pub total: usize,
}

/// A title list line: a section, or a title.
#[derive(Clone, PartialEq, Debug)]
pub enum TitleLine {
    /// Such as "Games" and how many rows it holds.
    Section {
        name: String,
        count: usize,
    },
    Title(TitleRow),
}

/// What a title row shows before its name.
#[derive(Clone, PartialEq, Debug)]
pub enum Badge {
    /// Game, update and DLC, in that order.
    Parts([Part; 3]),
    /// A homebrew's form, such as "APP".
    Form(String),
}

#[derive(Clone, PartialEq, Debug)]
pub struct TitleRow {
    /// 18 by 18, as `screens::list_icon` makes it.
    pub icon: Option<Icon>,
    pub name: String,
    /// None while its column is hidden; the name starts there.
    pub badge: Option<Badge>,
    /// Region, version or day, such as "EUR", or empty.
    pub detail: String,
    /// Whether KGB's record alone tells the detail.
    pub is_recorded: bool,
    /// The detail's colour.
    pub tone: Tone,
    /// Empty while hidden; the detail moves to the end.
    pub size: String,
    /// What the app's install does now, in place of both.
    pub doing: Option<Line>,
}
