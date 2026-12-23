//! The install question with its DSiWare count and seed line.

use ui::lang::Label;
use ui::model::{BottomScreen, Command, Key, Line, Prompt, Tone};

use super::browse_bottom::{asking, fact, package_panel};
use super::own;
use super::texts::{fill, language, text};

/// The question over `base`: one, at the limit, many, seeds.
pub(super) fn asks(base: &Prompt) -> Vec<(&'static str, BottomScreen)> {
    let mut one = base.clone();
    one.title = text(Label::PromptInstallOne);
    one.name = own("Puzzle Blocks.cia");
    one.lines.clear();
    one.facts = vec![fact(&text(Label::TitleTypeDsiware), &fill(Label::AmountOf, &["3", "40"]), Tone::Plain)];
    let mut limit = one.clone();
    limit.facts[0].value = fill(Label::AmountOf, &["40", "40"]);
    limit.lines = vec![Line::new(text(Label::PromptDsiwareLimit), Tone::Warn)];
    // The count of three packages, not read yet, then read.
    let mut unknown = one.clone();
    unknown.title = language().locale().counted(Label::PromptInstallMany, 3);
    unknown.name = own("Blocks.cia, Pets.cia, Karts.cia");
    unknown.facts.clear();
    let mut known = unknown.clone();
    known.facts.clone_from(&limit.facts);
    known.facts[0].value = fill(Label::AmountOf, &["39", "40"]);
    known.lines.clone_from(&limit.lines);
    let mut seed = base.clone();
    seed.title = text(Label::PromptInstallOne);
    seed.name = own("Crystal Harbor 3D.cia");
    seed.lines = vec![Line::new(text(Label::PromptNeedsSeed), Tone::Warn)];
    // A DSiWare package and a seeded game, chosen together.
    let mut both = limit.clone();
    both.title = language().locale().counted(Label::PromptInstallMany, 2);
    both.name = own("Puzzle Blocks.cia, Crystal Harbor 3D.cia");
    let seeded = language().locale().counted(Label::PromptNeedsSeedMany, 1);
    both.lines.push(Line::new(seeded, Tone::Warn));
    // Three games chosen; one needs a seed.
    let mut seeds = seed.clone();
    seeds.title = language().locale().counted(Label::PromptInstallMany, 3);
    seeds.name = own("Crystal Harbor 3D.cia, Lantern Quest.cia, Orbit Gardener.cia");
    seeds.lines = vec![Line::new(language().locale().counted(Label::PromptNeedsSeedMany, 1), Tone::Warn)];
    // Same-version SD reinstall keeps its save.
    let mut reinstall_sd = base.clone();
    reinstall_sd.title = text(Label::PromptInstallOne);
    reinstall_sd.name = own("Lantern Bay.cia");
    reinstall_sd.lines = vec![Line::new(text(Label::PromptReinstallSaveKept), Tone::Plain)];
    reinstall_sd.confirm = Some(Command::new(Key::Y, text(Label::ButtonInstall)));
    // Downgrading an SD game backs up and restores its save.
    let mut downgrade_sd = reinstall_sd.clone();
    downgrade_sd.title = text(Label::PromptInstallOneOlder);
    downgrade_sd.title_warning = Some(text(Label::PromptWithDowngrade));
    downgrade_sd.lines = vec![
        Line::new(fill(Label::PromptOlder, &["2.0.0", "1.0.0"]), Tone::Plain),
        Line::new(text(Label::PromptSaveBackedUp), Tone::Plain),
    ];
    downgrade_sd.confirm = Some(Command::new(Key::Y, text(Label::ButtonInstallOlder)));
    // Reinstalling DSiWare backs up and restores its save.
    let mut reinstall_dsiware = one.clone();
    reinstall_dsiware.lines = vec![Line::new(text(Label::PromptReinstallSaveBackedUp), Tone::Plain)];
    reinstall_dsiware.confirm = Some(Command::new(Key::Y, text(Label::ButtonInstall)));
    // KGB itself, under a game's name, alone and among others.
    let itself = |count| Line::new(language().locale().counted(Label::PromptOwnPackage, count), Tone::Warn);
    let mut own_one = seed.clone();
    own_one.lines = vec![itself(1)];
    let mut own_many = seeds.clone();
    own_many.lines = vec![itself(3)];
    vec![
        ("browse-ask-install-own", asking(package_panel(), own_one)),
        ("browse-ask-install-own-many", asking(package_panel(), own_many)),
        ("browse-ask-install-dsiware", asking(package_panel(), one)),
        ("browse-ask-install-dsiware-limit", asking(package_panel(), limit)),
        ("browse-ask-install-dsiware-unknown", asking(package_panel(), unknown)),
        ("browse-ask-install-dsiware-many", asking(package_panel(), known)),
        ("browse-ask-install-seed", asking(package_panel(), seed)),
        ("browse-ask-install-seed-many", asking(package_panel(), seeds)),
        ("browse-ask-install-seed-dsiware", asking(package_panel(), both)),
        ("browse-ask-install-reinstall-sd", asking(package_panel(), reinstall_sd)),
        ("browse-ask-install-downgrade-save", asking(package_panel(), downgrade_sd)),
        ("browse-ask-install-reinstall-dsiware", asking(package_panel(), reinstall_dsiware)),
    ]
}
