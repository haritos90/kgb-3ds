//! A list the scan's game limit cut.

use std::time::{Duration, Instant};

use server::homebrew::games::{GameFolder, Games, Holds};
use server::homebrew::{Release, Releases};
use server::platform::Media;
use server::storage::RELEASES_FILE;
use ui::model::{Tab, TitleLine, Top, Touch};

use crate::nav::Flow;

use super::{RETRO_CHIP, installed, put};
use crate::nav::tests::on;
use crate::tests::Bench;

/// How long reading a few hundred games may take.
const READ_WAIT: Duration = Duration::from_secs(30);
const GBA_CHIP: usize = 3;
/// What an empty filter the limit left out says.
const ONLY: &str = "Only the first 300 games are listed";

/// The launchers reading `folders`, each for its games.
fn launchers(bench: &Bench, folders: &[(Holds, &str)]) {
    let release = |(holds, folder): &(Holds, &str)| {
        let folder = GameFolder { holds: *holds, default: (*folder).into(), reading: None };
        Release {
            name: format!("{holds:?}"),
            games: Games { folders: vec![folder], ..Games::default() },
            ..Release::default()
        }
    };
    let table = Releases { checked: 1, releases: folders.iter().map(release).collect() }.serialize();
    put(bench.app.sd.as_ref(), RELEASES_FILE, table.as_bytes());
}

/// A search for `text` typed.
fn search(bench: &mut Bench, text: &str) {
    let Flow::Type(_) = bench.tap(Touch::Search) else { panic!("no keyboard") };
    bench.nav.typed(&bench.app, Some(text.into()));
}

/// The list's headings and its empty words.
fn headings(bench: &mut Bench) -> (Vec<String>, String) {
    let (top, _) = bench.screens();
    let Top::Titles(list) = top.body else { panic!("not the Titles list") };
    let name = |line: &TitleLine| match line {
        TitleLine::Section { name, .. } => Some(name.clone()),
        TitleLine::Title(_) => None,
    };
    (list.rows.rows.iter().filter_map(name).collect(), list.empty)
}

/// `count` games in `folder`; the headings once one starts `section`.
fn listed(bench: &mut Bench, (folder, ending): (&str, &str), count: usize, section: &str) -> Vec<String> {
    let sd = bench.app.sd.as_ref();
    (0..count).for_each(|i| put(sd, &format!("{folder}/Game {i:03}.{ending}"), &[0; 0x200]));
    installed(bench, &[], Media::Sd);
    bench.tap(Touch::Tab(Tab::Titles));
    let until = Instant::now() + READ_WAIT;
    loop {
        let shown = headings(bench).0;
        if shown.iter().any(|heading| heading.starts_with(section)) || Instant::now() > until {
            return shown;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_list_cut_at_its_limit_says_so_on_all_and_on_retro() {
    let mut bench = on("retro-cut", Tab::Home);
    let heading = "Retro games · first 300".to_string();
    assert!(listed(&mut bench, ("/roms/nes", "nes"), 310, "Retro").contains(&heading), "on All");
    bench.tap(Touch::Filter(RETRO_CHIP));
    assert_eq!(headings(&mut bench).0, [heading], "once on Retro");
}

#[test]
fn a_list_of_exactly_the_limit_is_not_cut() {
    let mut bench = on("retro-cut-exact", Tab::Home);
    assert_eq!(listed(&mut bench, ("/roms/nes", "nes"), 300, "Retro"), ["Retro games"]);
}

#[test]
fn a_list_cut_before_older_systems_says_so_on_retro_even_in_a_search() {
    let mut bench = on("retro-cut-before", Tab::Home);
    launchers(&bench, &[(Holds::GbaGames, "/gba")]);
    put(bench.app.sd.as_ref(), "/roms/nes/Star Quest.nes", b"NES\x1a");
    // Every GBA game is listed; the NES game is not.
    assert_eq!(listed(&mut bench, ("/gba", "gba"), 300, "GBA"), ["GBA games"], "on All");
    bench.tap(Touch::Filter(RETRO_CHIP));
    assert_eq!(headings(&mut bench), (Vec::new(), ONLY.into()), "on Retro");
    search(&mut bench, "quest");
    assert_eq!(headings(&mut bench), (Vec::new(), ONLY.into()), "on Retro, searching");
}

#[test]
fn ds_games_filling_the_list_say_so_on_gba_and_on_retro() {
    let mut bench = on("retro-cut-ds", Tab::Home);
    launchers(&bench, &[(Holds::DsGames, "/roms/nds"), (Holds::GbaGames, "/gba")]);
    put(bench.app.sd.as_ref(), "/gba/Green Gem.gba", &[0; 0x200]);
    let shown = listed(&mut bench, ("/roms/nds", "nds"), 301, "DS");
    assert!(shown.iter().any(|heading| heading.starts_with("DS games · first ")), "on All: {shown:?}");
    for chip in [GBA_CHIP, RETRO_CHIP] {
        bench.tap(Touch::Filter(chip));
        assert_eq!(headings(&mut bench), (Vec::new(), ONLY.into()), "chip {chip}");
    }
    search(&mut bench, "gem");
    assert_eq!(headings(&mut bench), (Vec::new(), ONLY.into()), "on Retro, searching");
}
