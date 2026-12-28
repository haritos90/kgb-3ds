//! Settings > Games samples for New 3DS and Old 3DS views.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Key, List, Menu, MenuRow, Opens, Picker, SettingHelp, Switch, Tab, Tone, TopScreen,
};

use super::super::texts::{fill, text};
use super::super::{own, picking};
use super::card;

fn row_list(name: String, value: String, note: String, is_enabled: bool) -> MenuRow {
    MenuRow { name, value, note, tone: Tone::Accent, opens: Opens::List, is_enabled }
}

fn menu_screen(
    title: String,
    rows: Vec<MenuRow>,
    cursor: usize,
    first: usize,
    total: usize,
    picker: Option<Picker>,
) -> BottomScreen {
    BottomScreen {
        tab: Tab::System,
        body: Bottom::Menu(Menu {
            title,
            note: String::new(),
            has_back: true,
            rows: List { rows, cursor: Some(cursor), first, total },
            shift: 0,
            actions: Vec::new(),
            header: None,
            picker,
        }),
        prompt: None,
        flow: None,
        held: None,
    }
}

fn section_top() -> TopScreen {
    let detected = fill(
        Label::SettingGamesDetected,
        &[&format!("{}, {}", text(Label::EmuAppRedViper), text(Label::EmuAppSnes9x3ds))],
    );
    card(SettingHelp {
        group: text(Label::SettingGroupGames),
        name: text(Label::SettingGamesSystems),
        preview: text(Label::SettingGamesModelOldCard),
        is_path: false,
        default: None,
        needs: None,
        last: None,
        note: Some(format!("{} {detected}", text(Label::SettingGamesSystemsNote))),
    })
}

fn section_bottom() -> BottomScreen {
    let rows = vec![
        MenuRow::heading(text(Label::SettingGroupGames), String::new()),
        row_list(text(Label::SettingGamesDefaultMode), text(Label::EmuModeHomeIconsRow), String::new(), true),
        MenuRow {
            name: text(Label::SettingGamesSystems),
            value: text(Label::SettingGamesAutoTag),
            note: String::new(),
            tone: Tone::Muted,
            opens: Opens::Page,
            is_enabled: true,
        },
        MenuRow::heading(text(Label::SettingGroupDebug), String::new()),
        MenuRow {
            name: text(Label::SettingDebug),
            value: String::new(),
            note: String::new(),
            tone: Tone::Accent,
            opens: Opens::Switch(Switch { is_on: false, default: Some(false) }),
            is_enabled: true,
        },
        MenuRow {
            name: text(Label::SettingNandAccess),
            value: String::new(),
            note: String::new(),
            tone: Tone::Accent,
            opens: Opens::Switch(Switch { is_on: false, default: Some(false) }),
            is_enabled: false,
        },
    ];
    menu_screen(text(Label::HeadSettings), rows, 2, 26, 32, None)
}

fn new_3ds_top() -> TopScreen {
    let value = fill(Label::EmuValueAutoTag, &["Snes9x 2010"]);
    card(SettingHelp {
        group: text(Label::SettingGroupGames),
        name: text(Label::EmuSysSnes),
        preview: value,
        is_path: false,
        default: None,
        needs: None,
        last: None,
        note: Some(text(Label::EmuNoteRaHardcore)),
    })
}

fn new_3ds_bottom() -> BottomScreen {
    let auto = |runner: &str| fill(Label::EmuValueAutoTag, &[runner]);
    let rows = vec![
        row_list(text(Label::SettingGamesDefaultMode), text(Label::EmuModeHomeIconsRow), String::new(), true),
        MenuRow::heading(text(Label::SettingGamesHeadingSystems), text(Label::SettingGamesModelNew)),
        row_list(text(Label::EmuSysGbGbc), auto("Gambatte"), String::new(), true),
        row_list(text(Label::EmuSysNes), auto("FCeumm"), String::new(), true),
        row_list(text(Label::EmuSysSnes), auto("Snes9x 2010"), String::new(), true),
        row_list(text(Label::EmuSysMd), auto("GenPlus GX"), String::new(), true),
    ];
    menu_screen(text(Label::HeadGames), rows, 4, 0, 12, None)
}

fn old_3ds_top() -> TopScreen {
    let snes = text(Label::EmuAppSnes9x3ds);
    let value = fill(Label::EmuValueAutoTag, &[&snes]);
    let note = format!("{} {}", text(Label::EmuNoteSnesOld), fill(Label::EmuNoteInstalled, &[&snes]));
    card(SettingHelp {
        group: text(Label::SettingGroupGames),
        name: text(Label::EmuSysSnes),
        preview: value,
        is_path: false,
        default: None,
        needs: None,
        last: None,
        note: Some(note),
    })
}

fn old_3ds_bottom() -> BottomScreen {
    let auto = |runner: &str| fill(Label::EmuValueAutoTag, &[runner]);
    let rows = vec![
        row_list(text(Label::SettingGamesDefaultMode), text(Label::EmuModeHomeIconsRow), String::new(), true),
        MenuRow::heading(text(Label::SettingGamesHeadingSystems), text(Label::SettingGamesModelOld)),
        row_list(text(Label::EmuSysGbGbc), auto("Gambatte"), String::new(), true),
        row_list(text(Label::EmuSysNes), auto("QuickNES"), String::new(), true),
        row_list(text(Label::EmuSysSnes), auto(&text(Label::EmuAppSnes9x3ds)), String::new(), true),
        row_list(text(Label::EmuSysMd), auto("Picodrive"), String::new(), true),
    ];
    menu_screen(text(Label::HeadGames), rows, 4, 0, 12, None)
}

fn old_3ds_unsupported_top() -> TopScreen {
    let mut screen = card(SettingHelp {
        group: text(Label::SettingGroupGames),
        name: text(Label::EmuSysPsx),
        preview: text(Label::EmuValueNew3dsOnly),
        is_path: false,
        default: None,
        needs: Some(text(Label::SettingNew3ds)),
        last: None,
        note: Some(text(Label::EmuCardUnsupportedOld)),
    });
    screen.hints = vec![ui::model::Hint::new(vec![Key::B], text(Label::ControlBack))];
    screen
}

fn old_3ds_unsupported_bottom() -> BottomScreen {
    let auto = |runner: &str| fill(Label::EmuValueAutoTag, &[runner]);
    let sms_gg = fill(Label::EmuSysPair, &[&text(Label::SystemSms), &text(Label::FormGg)]);
    let unsupported = text(Label::EmuNoteUnsupportedOld);
    let rows = vec![
        row_list(sms_gg, auto("Picodrive"), String::new(), true),
        row_list(text(Label::EmuSysPce), auto(&text(Label::EmuAppTemperPce)), String::new(), true),
        row_list(text(Label::EmuSysVb), auto(&text(Label::EmuAppRedViper)), String::new(), true),
        row_list(text(Label::EmuSysPsx), String::new(), unsupported.clone(), false),
        row_list(text(Label::EmuSysN64), String::new(), unsupported.clone(), false),
        row_list(text(Label::EmuSysArcade), String::new(), unsupported, false),
    ];
    menu_screen(text(Label::HeadGames), rows, 3, 6, 12, None)
}

fn picker_bottom() -> BottomScreen {
    let snes_app = text(Label::EmuAppSnes9x3ds);
    let picker = Picker {
        title: text(Label::EmuSysSnes),
        options: vec![
            text(Label::EmuValueAuto),
            snes_app.clone(),
            own("Snes9x 2010"),
            own("Snes9x 2005"),
            own("Snes9x 2005+"),
            text(Label::EmuModeRomFolders),
        ],
        samples: vec![
            Some(snes_app),
            Some(text(Label::EmuStatusInstalled)),
            None,
            None,
            None,
            Some(text(Label::EmuModeRomFoldersSample)),
        ],
        selected: Some(0),
        default: Some(0),
        cursor: 1,
        offset: 0,
    };
    let auto = |runner: &str| fill(Label::EmuValueAutoTag, &[runner]);
    let rows = vec![
        row_list(text(Label::SettingGamesDefaultMode), text(Label::EmuModeHomeIconsRow), String::new(), true),
        MenuRow::heading(text(Label::SettingGamesHeadingSystems), text(Label::SettingGamesModelOld)),
        row_list(text(Label::EmuSysGbGbc), auto("Gambatte"), String::new(), true),
        row_list(text(Label::EmuSysNes), auto("QuickNES"), String::new(), true),
        row_list(text(Label::EmuSysSnes), auto(&text(Label::EmuAppSnes9x3ds)), String::new(), true),
        row_list(text(Label::EmuSysMd), auto("Picodrive"), String::new(), true),
    ];
    menu_screen(text(Label::HeadGames), rows, 4, 0, 12, Some(picker))
}

pub(super) fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("settings-games-section", section_top()),
        ("settings-games-new", new_3ds_top()),
        ("settings-games-old", old_3ds_top()),
        ("settings-games-old-unsupported", old_3ds_unsupported_top()),
        ("settings-games-picker", picking(old_3ds_top())),
    ]
}

pub(super) fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("settings-games-section", section_bottom()),
        ("settings-games-new", new_3ds_bottom()),
        ("settings-games-old", old_3ds_bottom()),
        ("settings-games-old-unsupported", old_3ds_unsupported_bottom()),
        ("settings-games-picker", picker_bottom()),
    ]
}
