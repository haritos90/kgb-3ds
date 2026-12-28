//! Launch as options row, picker, and 300-title warning samples.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Command, Key, Line, List, Menu, MenuRow, Notice, Opens, Picker, SettingHelp, Tab, Tone, Top,
    TopScreen,
};

use super::title_menus::row;
use super::{fill, own, text, top};

/// Emulated game options menu highlighting `Launch as`.
fn options_menu(title: &str, mode: String, picker: Option<Picker>) -> BottomScreen {
    let launch_as = MenuRow {
        name: text(Label::TitleLaunchAs),
        value: mode,
        note: String::new(),
        tone: Tone::Accent,
        opens: Opens::List,
        is_enabled: true,
    };
    let rows = vec![
        row(Label::TitleLaunch, "", Tone::Plain, true, true),
        launch_as,
        row(Label::TitleShowInFiles, "", Tone::Plain, true, true),
        row(Label::TitleProperties, "", Tone::Plain, true, true),
        row(Label::TitleUninstall, "", Tone::Plain, true, true),
    ];
    let menu = Menu {
        title: own(title),
        note: text(Label::HeadOptions),
        has_back: true,
        rows: List { total: rows.len(), rows, cursor: Some(1), first: 0 },
        shift: 0,
        actions: Vec::new(),
        header: None,
        picker,
    };
    BottomScreen { tab: Tab::Titles, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

/// Top help card while picking a Launch as mode.
fn picker_top() -> TopScreen {
    let default = fill(Label::LaunchAsHomeIcon, &["Snes9x 2010"]);
    let note = format!("{} {}", text(Label::LaunchAsNoteStandaloneCompat), text(Label::LaunchAsNoteMenuOnly));
    let help = SettingHelp {
        group: own("Lantern Quest"),
        name: text(Label::TitleLaunchAs),
        preview: text(Label::ViaSnes9x3ds),
        is_path: false,
        default: Some(default),
        needs: None,
        last: None,
        note: Some(note),
    };
    top(Top::Setting(help), &[(&[Key::A], &text(Label::HintChoose)), (&[Key::B], &text(Label::HintBack))])
}

/// Bottom vertical Launch as picker showing concrete valid modes.
fn picker_bottom() -> BottomScreen {
    let home_2010 = fill(Label::LaunchAsHomeIcon, &["Snes9x 2010"]);
    let picker = Picker {
        title: text(Label::TitleLaunchAs),
        options: vec![
            home_2010.clone(),
            fill(Label::LaunchAsRomFolder, &["Snes9x 2010"]),
            text(Label::ViaSnes9x3ds),
            fill(Label::LaunchAsHomeIcon, &["Snes9x 2005"]),
            fill(Label::LaunchAsRomFolder, &["Snes9x 2005"]),
        ],
        selected: Some(0),
        default: Some(0),
        cursor: 2,
        offset: 0,
        samples: Vec::new(),
    };
    options_menu("Lantern Quest", home_2010, Some(picker))
}

/// Bottom warning notice when building a wrapper exceeds 300 titles.
fn limit_bottom() -> BottomScreen {
    let notice = Notice {
        title: text(Label::PromptHomeLimitTitle),
        lines: vec![
            Line::alone(fill(Label::PromptHomeLimitCount, &["301", "300"]), Tone::Warn),
            Line::alone(fill(Label::PromptHomeLimitMax, &["300"]), Tone::Muted),
            Line::alone(text(Label::PromptLaunchAsKeeps), Tone::Muted),
        ],
        progress: None,
        actions: vec![
            Command::new(Key::B, text(Label::ButtonKeepInFolder)),
            Command::new(Key::Y, text(Label::ButtonBuildAnyway)),
        ],
        pressed: None,
    };
    BottomScreen { tab: Tab::Titles, body: Bottom::Notice(notice), prompt: None, flow: None, held: None }
}

/// Launch as top preview screen.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![("titles-launch-as-picker", picker_top())]
}

/// Launch as bottom preview screens.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        (
            "titles-options-launch-as",
            options_menu("Starlight Harbor", fill(Label::LaunchAsHomeIcon, &["Gambatte"]), None),
        ),
        ("titles-launch-as-picker", picker_bottom()),
        ("titles-launch-as-limit", limit_bottom()),
    ]
}
