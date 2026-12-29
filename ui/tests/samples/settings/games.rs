//! Settings > Games samples for New 3DS and Old 3DS.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Key, List, Menu, MenuRow, Opens, Picker, SettingHelp, Switch, Tab, Tone, Top, TopScreen,
};

use super::super::texts::{fill, text};
use super::super::{own, picking, top};
use super::card;

fn row_list(name: String, value: String, is_enabled: bool) -> MenuRow {
    MenuRow {
        name,
        value,
        note: String::new(),
        tone: if is_enabled { Tone::Accent } else { Tone::Muted },
        opens: if is_enabled { Opens::List } else { Opens::Nothing },
        is_enabled,
    }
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
    let open = text(Label::ControlOpen);
    let back = text(Label::ControlBack);
    top(
        Top::Setting(SettingHelp {
            group: text(Label::SettingGroupGames),
            name: text(Label::SettingGamesSystems),
            preview: text(Label::SettingGamesModelOldCard),
            is_path: false,
            default: None,
            needs: None,
            last: None,
            note: Some(format!("{} {detected}", text(Label::SettingGamesSystemsNote))),
        }),
        &[(&[Key::A], &open), (&[Key::B], &back)],
    )
}

fn section_bottom() -> BottomScreen {
    let rows = vec![
        MenuRow::heading(text(Label::SettingGroupGames), String::new()),
        row_list(text(Label::SettingGamesDefaultMode), text(Label::EmuModeHomeIconsRow), true),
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
            name: text(Label::SettingDebugOptions),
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
        row_list(text(Label::SettingGamesDefaultMode), text(Label::EmuModeHomeIconsRow), true),
        MenuRow::heading(text(Label::SettingGamesHeadingSystems), text(Label::SettingGamesModelNew)),
        row_list(text(Label::EmuSysGbGbc), auto("Gambatte"), true),
        row_list(text(Label::EmuSysNes), auto("FCeumm"), true),
        row_list(text(Label::EmuSysSnes), auto("Snes9x 2010"), true),
        row_list(text(Label::EmuSysMd), auto("GenPlus GX"), true),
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
        row_list(text(Label::SettingGamesDefaultMode), text(Label::EmuModeHomeIconsRow), true),
        MenuRow::heading(text(Label::SettingGamesHeadingSystems), text(Label::SettingGamesModelOld)),
        row_list(text(Label::EmuSysGbGbc), auto("Gambatte"), true),
        row_list(text(Label::EmuSysNes), auto("QuickNES"), true),
        row_list(text(Label::EmuSysSnes), auto(&text(Label::EmuAppSnes9x3ds)), true),
        row_list(text(Label::EmuSysMd), auto("Picodrive"), true),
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
        row_list(sms_gg, auto("Picodrive"), true),
        row_list(text(Label::EmuSysPce), auto(&text(Label::EmuAppTemperPce)), true),
        row_list(text(Label::EmuSysVb), auto(&text(Label::EmuAppRedViper)), true),
        row_list(text(Label::EmuSysPsx), unsupported.clone(), false),
        row_list(text(Label::EmuSysN64), unsupported.clone(), false),
        row_list(text(Label::EmuSysArcade), unsupported, false),
    ];
    menu_screen(text(Label::HeadGames), rows, 3, 6, 12, None)
}

fn picker_bottom() -> BottomScreen {
    let snes_app = text(Label::EmuAppSnes9x3ds);
    let slow = text(Label::EmuStatusSlowOld);
    let picker = Picker {
        title: text(Label::EmuSysSnes),
        options: vec![
            text(Label::EmuValueAuto),
            snes_app.clone(),
            own("Snes9x 2005"),
            own("Snes9x 2002"),
            text(Label::EmuModeRomFolders),
            text(Label::EmuValueOff),
        ],
        samples: vec![
            Some(snes_app),
            Some(text(Label::EmuStatusInstalled)),
            Some(slow.clone()),
            Some(slow),
            Some(text(Label::EmuModeRomFoldersSample)),
            None,
        ],
        selected: Some(0),
        default: Some(0),
        cursor: 2,
        offset: 0,
    };
    let auto = |runner: &str| fill(Label::EmuValueAutoTag, &[runner]);
    let rows = vec![
        row_list(text(Label::SettingGamesDefaultMode), text(Label::EmuModeHomeIconsRow), true),
        MenuRow::heading(text(Label::SettingGamesHeadingSystems), text(Label::SettingGamesModelOld)),
        row_list(text(Label::EmuSysGbGbc), auto("Gambatte"), true),
        row_list(text(Label::EmuSysNes), auto("QuickNES"), true),
        row_list(text(Label::EmuSysSnes), auto(&text(Label::EmuAppSnes9x3ds)), true),
        row_list(text(Label::EmuSysMd), auto("Picodrive"), true),
    ];
    menu_screen(text(Label::HeadGames), rows, 4, 0, 12, Some(picker))
}

fn picker_new_bottom() -> BottomScreen {
    let picker = Picker {
        title: text(Label::EmuSysSnes),
        options: vec![
            text(Label::EmuValueAuto),
            text(Label::EmuAppSnes9x3ds),
            own("Snes9x 2010"),
            own("Snes9x 2005+"),
            own("Snes9x 2005"),
            own("Snes9x 2002"),
            text(Label::EmuModeRomFolders),
            text(Label::EmuValueOff),
        ],
        samples: vec![
            Some(own("Snes9x 2010")),
            Some(text(Label::EmuStatusNotInstalled)),
            None,
            None,
            None,
            None,
            Some(text(Label::EmuModeRomFoldersSample)),
            None,
        ],
        selected: Some(0),
        default: Some(0),
        cursor: 2,
        offset: 0,
    };
    let auto = |runner: &str| fill(Label::EmuValueAutoTag, &[runner]);
    let rows = vec![
        row_list(text(Label::SettingGamesDefaultMode), text(Label::EmuModeHomeIconsRow), true),
        MenuRow::heading(text(Label::SettingGamesHeadingSystems), text(Label::SettingGamesModelNew)),
        row_list(text(Label::EmuSysGbGbc), auto("Gambatte"), true),
        row_list(text(Label::EmuSysNes), auto("FCeumm"), true),
        row_list(text(Label::EmuSysSnes), auto("Snes9x 2010"), true),
        row_list(text(Label::EmuSysMd), auto("GenPlus GX"), true),
    ];
    menu_screen(text(Label::HeadGames), rows, 4, 0, 12, Some(picker))
}

fn custom_top() -> TopScreen {
    let first = fill(Label::EmuValueAutoTag, &["Gambatte"]);
    let second = text(Label::EmuAppGameyob);
    card(SettingHelp {
        group: text(Label::SettingGroupGames),
        name: text(Label::EmuSysGbGbc),
        preview: text(Label::EmuValueMixedCard),
        is_path: false,
        default: Some(own("Gambatte")),
        needs: None,
        last: None,
        note: Some(fill(Label::EmuNoteMixed, &[&first, &second])),
    })
}

fn custom_bottom() -> BottomScreen {
    let rows = vec![
        row_list(text(Label::SettingGamesDefaultMode), text(Label::EmuModeRomFoldersRow), true),
        MenuRow::heading(text(Label::SettingGamesHeadingSystems), text(Label::SettingGamesModelOld)),
        row_list(text(Label::EmuSysGbGbc), text(Label::EmuValueMixed), true),
        row_list(text(Label::EmuSysNes), fill(Label::EmuValueSharedCore, &["QuickNES"]), true),
        row_list(text(Label::EmuSysSnes), fill(Label::EmuValueHomeIconCore, &["Snes9x 2005"]), true),
        row_list(text(Label::EmuSysMd), fill(Label::EmuValueRomFolderCore, &["Picodrive"]), true),
    ];
    menu_screen(text(Label::HeadGames), rows, 2, 0, 12, None)
}

pub(super) fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("settings-games-section", section_top()),
        ("settings-games-new", new_3ds_top()),
        ("settings-games-old", old_3ds_top()),
        ("settings-games-old-unsupported", old_3ds_unsupported_top()),
        ("settings-games-picker", picking(old_3ds_top())),
        ("settings-games-picker-new", picking(new_3ds_top())),
        ("settings-games-custom", custom_top()),
    ]
}

pub(super) fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("settings-games-section", section_bottom()),
        ("settings-games-new", new_3ds_bottom()),
        ("settings-games-old", old_3ds_bottom()),
        ("settings-games-old-unsupported", old_3ds_unsupported_bottom()),
        ("settings-games-picker", picker_bottom()),
        ("settings-games-picker-new", picker_new_bottom()),
        ("settings-games-custom", custom_bottom()),
    ]
}
