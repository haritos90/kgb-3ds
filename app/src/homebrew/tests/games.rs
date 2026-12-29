//! The games table's check beside the others.

use server::homebrew::signed::IMPORT_DIR;
use server::state::Checks;
use server::storage::{GAMES_FILE, GAMES_INDEX_FILE};

use super::*;
use crate::tests::{SlowFs, cancel_checks, game_row, games_signer, games_site};

const GAMES: Check = Check::Games;
const ID: u64 = 0x0004_0000_0012_3400;

fn settings(app: AppUpdates, has_list_check: bool, has_games_check: bool) -> Settings {
    Settings { app_check: app, has_list_check, has_games_check, ..answered() }
}

fn games_only() -> Settings {
    settings(AppUpdates::Off, false, true)
}

/// A table of one made-up game.
fn one_game(name: &str) -> Served {
    games_site(&game_row(name, ID, "Brindle Works"), &games_signer())
}

/// How each check ended, in the order they did.
fn ends(app: &App) -> Vec<(Check, JobEnd)> {
    let ended = app.state.finished().into_iter().filter_map(|finished| match finished {
        Finished::Job(ended) => Some((ended.job.subject, ended.end)),
        Finished::Install(_) => None,
    });
    ended
        .filter_map(|(subject, end)| if let Subject::Check(check) = subject { Some((check, end)) } else { None })
        .collect()
}

fn log(app: &App) -> Vec<String> {
    app.state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(ui::Language::DEFAULT.locale())).collect())
}

fn has_logged(app: &App, line: &str) {
    let lines = log(app);
    assert!(lines.iter().any(|logged| logged == line), "{line}: {lines:?}");
}

/// The next launch on `bench`'s card, settled and checked.
fn next_launch(bench: &Bench, site: Served) -> Bench {
    let next = crate::tests::restarted(bench, site);
    next.tick();
    next
}

#[test]
fn the_games_check_keeps_the_signed_table_and_asks_once_when_unchanged() {
    let bench = Bench::on_console("games-new", &games_only(), Fake::installed(OWN, one_game("Zorbel Fennick")));
    assert_eq!((bench.app.homebrew.last_checked(GAMES), bench.app.homebrew.library().games()), (None, 0));
    bench.tick();
    let wanted: Vec<String> = one_game("").into_iter().map(|(url, _)| url).collect();
    assert_eq!((ends(&bench.app), bench.asked()), (vec![(GAMES, JobEnd::Done)], wanted.clone()));
    assert_eq!(*bench.fake.trusted.lock().unwrap(), [Trust::Public; 3], "the certificate must check out");
    assert_eq!(bench.app.sd.read_all(GAMES_FILE).unwrap(), one_game("Zorbel Fennick")[2].1);
    let homebrew = &bench.app.homebrew;
    assert_eq!((homebrew.check_state(GAMES), homebrew.library().games()), (CheckState::Ok, 1));
    assert!(homebrew.last_checked(GAMES).is_some() && homebrew.library().take_new());
    assert!(!homebrew.library().take_new() && !homebrew.take_new());
    has_logged(&bench.app, "Check game library 1 game, table updated");
    let next = next_launch(&bench, one_game("Zorbel Fennick"));
    assert_eq!((ends(&next.app), next.asked()), (vec![(GAMES, JobEnd::Done)], vec![wanted[0].clone()]));
    assert_eq!((next.app.homebrew.library().games(), next.app.homebrew.library().take_new()), (1, false));
}

#[test]
fn the_games_check_does_not_run_while_its_switch_is_off() {
    let off = settings(AppUpdates::Off, false, false);
    let bench = Bench::on_console("games-off", &off, Fake::installed(OWN, one_game("Zorbel")));
    bench.tick();
    assert!(bench.asked().is_empty() && ends(&bench.app).is_empty());
    // By hand it runs whatever the switch says.
    bench.app.check_by_hand(Checks::of(|check| check == GAMES).unwrap());
    assert_eq!(ends(&bench.app), [(GAMES, JobEnd::Done)]);
}

#[test]
fn a_failed_table_leaves_the_other_checks_result() {
    let apps = || table_site(&paddle("v1.0.0"), &table_signer());
    let release = || site(NEWER, &package(), &stand_in());
    let every = settings(AppUpdates::Download, true, true);
    let newer = JobEnd::Newer(NEWER.into());
    let run = |name: &str, served: Vec<Served>| {
        let bench = Bench::on_console(name, &every, Fake::installed(OWN, served.concat()));
        bench.tick();
        let states = Check::ALL.map(|check| matches!(bench.app.homebrew.check_state(check), CheckState::Failed(_)));
        (ends(&bench.app), states, bench.app.homebrew.take_new(), bench.app.homebrew.library().take_new())
    };
    let missing = || JobEnd::Failed(server::failure::Fault::answered(Some("GitHub"), 404));
    let (ended, failed, has_apps, has_games) = run("games-failed", vec![apps(), release()]);
    assert_eq!(ended, [(Check::App, newer.clone()), (Check::List, JobEnd::Done), (GAMES, missing())]);
    assert_eq!((failed, has_apps, has_games), ([false, false, true], true, false));
    let (ended, failed, has_apps, has_games) = run("apps-failed", vec![one_game("Mivvik"), release()]);
    assert_eq!(ended, [(Check::App, newer.clone()), (Check::List, missing()), (GAMES, JobEnd::Done)]);
    assert_eq!((failed, has_apps, has_games), ([false, true, false], false, true));
    let (ended, failed, ..) = run("all-checked", vec![apps(), one_game("Mivvik"), release()]);
    assert_eq!(ended, [(Check::App, newer), (Check::List, JobEnd::Done), (GAMES, JobEnd::Done)]);
    assert_eq!(failed, [false; 3]);
}

#[test]
fn each_bad_answer_ends_the_games_check_and_keeps_the_table() {
    let first = Bench::on_console("games-bad", &games_only(), Fake::installed(OWN, one_game("Zorbel")));
    first.tick();
    let files = |app: &App| [GAMES_FILE, GAMES_INDEX_FILE].map(|path| app.sd.read_all(path).unwrap());
    let kept = files(&first.app);
    let mut wrong_hash = one_game("Quintaro");
    wrong_hash[2].1[80] ^= 1;
    let sites = [
        (wrong_hash, None, Failure::HashMismatch),
        (games_site(&game_row("Quintaro", ID, ""), &stand_in()), None, Failure::PublishedSignatureWrong),
        (one_game("Quintaro"), Some(2), Failure::ConnectionClosed),
        (one_game("Quintaro")[..2].to_vec(), None, Failure::SiteMissing),
        (games_site("", &games_signer()), None, Failure::PublishedUnreadable),
    ];
    for (served, cut, why) in sites {
        let cut = cut.map(|file: usize| served[file].0.clone());
        let mut fake = Fake::installed(OWN, served);
        fake.cut = cut;
        let app = App::trusting(Arc::new(fake), first.app.sd.clone(), trusted());
        app.tick_homebrew(true, Instant::now() + UPDATE_CHECK_SETTLE);
        let ended = ends(&app);
        let [(GAMES, JobEnd::Failed(fault))] = ended.as_slice() else { panic!("{why:?}: {ended:?}") };
        assert_eq!((fault.failure, files(&app) == kept), (why, true));
        assert_eq!(app.homebrew.check_state(GAMES), CheckState::Failed(fault.clone()));
        assert_eq!((app.homebrew.library().games(), app.homebrew.library().take_new()), (1, false), "{why:?}");
    }
}

#[test]
fn a_cancelled_games_check_ends_so_and_the_others_go_on() {
    let every = settings(AppUpdates::Off, true, true);
    let served = [table_site(&paddle("v1.0.0"), &table_signer()), one_game("Zorbel")].concat();
    let bench = Bench::on_console("games-cancelled", &every, Fake::installed(OWN, served));
    let (state, table) = (bench.app.state.clone(), one_game("")[2].0.clone());
    *bench.fake.during.lock().unwrap() = Some(Arc::new(move |url| {
        if url == table {
            let is_games = |job: &server::state::Job| job.subject == Subject::Check(GAMES);
            state.with_transfers(|list| list.iter().filter(|row| is_games(row.job())).for_each(|row| row.cancel()));
        }
    }));
    bench.tick();
    assert_eq!(ends(&bench.app), [(Check::List, JobEnd::Done), (GAMES, JobEnd::Cancelled)]);
    assert_eq!(bench.app.homebrew.check_state(GAMES), CheckState::Idle);
    assert!(bench.app.sd.stat(GAMES_FILE).is_err() && !bench.app.homebrew.is_running());
    assert!(!log(&bench.app).iter().any(|line| line.starts_with("Check game library")));
}

#[test]
fn a_kept_table_without_an_index_gets_one_at_once_without_wifi() {
    let first = Bench::on_console("games-index", &games_only(), Fake::installed(OWN, one_game("Zorbel")));
    first.tick();
    first.app.update_settings(|settings| settings.has_games_check = false);
    first.app.sd.remove_file(GAMES_INDEX_FILE).unwrap();
    let next = crate::tests::restarted(&first, Vec::new());
    assert_eq!(next.app.homebrew.library().games(), 0);
    next.app.tick_homebrew(false, Instant::now());
    assert_eq!((ends(&next.app), next.asked()), (vec![(GAMES, JobEnd::Done)], Vec::new()));
    let library = next.app.homebrew.library();
    assert_eq!((library.games(), library.take_new()), (1, true));
    assert!(next.app.sd.stat(GAMES_INDEX_FILE).is_ok());
    next.app.tick_homebrew(false, Instant::now());
    assert_eq!(ends(&next.app).len(), 1, "made once");
}

#[test]
fn an_index_that_cannot_be_made_is_tried_once_and_says_why() {
    let first = Bench::on_console("games-index-bad", &games_only(), Fake::installed(OWN, one_game("Zorbel")));
    first.tick();
    first.app.update_settings(|settings| settings.has_games_check = false);
    first.app.sd.write_all(GAMES_FILE, b"no table\n").unwrap();
    let next = crate::tests::restarted(&first, Vec::new());
    (0..3).for_each(|_| next.app.tick_homebrew(false, Instant::now()));
    let ended = ends(&next.app);
    let [(GAMES, JobEnd::Failed(fault))] = ended.as_slice() else { panic!("{ended:?}") };
    assert_eq!(next.app.homebrew.check_state(GAMES), CheckState::Failed(fault.clone()));
    let why = format!("Check game library: {}", fault.cause(crate::language::current()));
    assert!(log(&next.app).iter().any(|line| line.starts_with(&why)), "{why}");
}

#[test]
fn a_cancelled_index_spends_one_try_of_three() {
    let first = Bench::on_console("games-index-cancelled", &games_only(), Fake::installed(OWN, one_game("Zorbel")));
    first.tick();
    first.app.update_settings(|settings| settings.has_games_check = false);
    for (cancels, end) in [(2, JobEnd::Done), (3, JobEnd::Cancelled)] {
        first.app.sd.remove_file(GAMES_INDEX_FILE).unwrap();
        let card = SlowFs::new(first.app.sd.clone());
        let app = App::trusting(Arc::new(Fake::installed(OWN, Vec::new())), card.clone(), trusted());
        cancel_checks(&card, &app);
        for _ in 0..cancels {
            app.tick_homebrew(false, Instant::now());
            assert_eq!(ends(&app), [(GAMES, JobEnd::Cancelled)]);
        }
        card.open_gate.watch(|| ());
        app.tick_homebrew(false, Instant::now());
        assert_eq!(ends(&app), [(GAMES, end)], "after {cancels} cancels");
    }
}

#[test]
fn an_index_found_missing_later_is_made_again_a_few_times() {
    let bench = Bench::on_console("games-index-again", &games_only(), Fake::installed(OWN, one_game("Zorbel")));
    bench.tick();
    assert!(bench.app.homebrew.library().take_new());
    let mut made = 0;
    for _ in 0..5 {
        bench.app.sd.remove_file(GAMES_INDEX_FILE).ok();
        bench.app.tick_homebrew(false, Instant::now());
        assert!(bench.app.sd.stat(GAMES_INDEX_FILE).is_err(), "only when asked");
        bench.app.homebrew.library().want_index();
        bench.app.tick_homebrew(false, Instant::now());
        made += usize::from(bench.app.homebrew.library().take_new());
    }
    assert_eq!(made, 3, "a card that loses each one is left alone");
}

#[test]
fn both_tables_placed_on_the_card_are_taken_without_wifi() {
    let bench = Bench::on_console("games-import", &answered(), Fake::installed(OWN, Vec::new()));
    let sd = &bench.app.sd;
    sd.mkdirs(IMPORT_DIR).unwrap();
    for (url, bytes) in [table_site(&paddle("v1.0.0"), &table_signer()), one_game("Zorbel")].concat() {
        sd.write_all(&format!("{IMPORT_DIR}/{}", url.rsplit('/').next().unwrap()), &bytes).unwrap();
    }
    bench.app.check_updates();
    assert_eq!(ends(&bench.app), [(Check::List, JobEnd::Done), (GAMES, JobEnd::Done)]);
    assert_eq!(bench.app.homebrew.check_state(Check::App), CheckState::Failed(Failure::NoWifi.into()));
    assert!(sd.stat(IMPORT_DIR).is_err() && bench.asked().is_empty());
    let homebrew = &bench.app.homebrew;
    assert!(homebrew.take_new() && homebrew.library().take_new());
    has_logged(&bench.app, "Check game library 1 game, table from card");
}

#[test]
fn games_check_refreshes_signed_store_indexes_without_preloading_platforms() {
    use server::host::{Served as HostServed, Site as HostSite};
    use server::lock::LockExt;
    use server::store::catalog::sync::StoreSources;
    use sha2::{Digest, Sha256};

    use crate::nav::RETRO_TURN_TEST;
    use crate::nav::store_platforms as platforms;
    use crate::tests::updates::{extras_signer, retro_signer};

    let _serial = RETRO_TURN_TEST.locked();
    let sha_hex = |bytes: &[u8]| server::bytes::hex(&Sha256::digest(bytes)).to_ascii_lowercase();
    let serve = |bench: &Bench, url: &str, bytes: Vec<u8>| {
        bench.fake.host.sites.serve(url, HostSite::File(HostServed { bytes, ..HostServed::default() }));
    };

    // Unreachable Store indexes never fail Check::Games or bump turn.
    let before_empty = platforms::catalog_refresh_turn();
    let unreachable = Bench::on_console("games-store-offline", &games_only(), Fake::installed(OWN, one_game("Zorbel")));
    unreachable.tick();
    assert_eq!(ends(&unreachable.app), [(GAMES, JobEnd::Done)]);
    assert_eq!(platforms::catalog_refresh_turn(), before_empty);

    // Valid signed Store indexes refresh and bump without preloading tables.
    let extras_pair = extras_signer();
    let retro_pair = retro_signer();
    let sources = StoreSources::with_keys(Some(*extras_pair.pk), *retro_pair.pk);
    let extras = &sources.extras_base_url;
    let retro = &sources.retro_base_url;
    let dummy_sha = sha_hex(b"dummy");
    let retro_idx =
        format!("table\trows\tsha256\tbytes\tpacked\ngba\t1\t{dummy_sha}\t10\t10\nsnes\t1\t{dummy_sha}\t10\t10\n");
    let retro_sig = retro_pair.sk.sign(retro_idx.as_bytes(), None).as_ref().to_vec();
    let ranks_idx = format!("table\trows\tsha256\tbytes\tpacked\ngba.ranks\t1\t{dummy_sha}\t10\t10\n");
    let ranks_sig = retro_pair.sk.sign(ranks_idx.as_bytes(), None).as_ref().to_vec();
    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700009000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t0123456789abcdef0123456789abcdef01234567\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n",
        sha_hex(retro_idx.as_bytes()),
    );
    let store_sig = extras_pair.sk.sign(store_idx.as_bytes(), None).as_ref().to_vec();

    let bench = Bench::on_console("games-store-indexes", &games_only(), Fake::installed(OWN, one_game("Zorbel")));
    serve(&bench, &format!("{extras}/store.index.tsv"), store_idx.into_bytes());
    serve(&bench, &format!("{extras}/store.index.tsv.sig"), store_sig);
    serve(&bench, &format!("{retro}/tables/index.tsv"), retro_idx.as_bytes().to_vec());
    serve(&bench, &format!("{retro}/tables/index.tsv.sig"), retro_sig.clone());
    serve(&bench, &format!("{retro}/tables/ranks.index.tsv"), ranks_idx.as_bytes().to_vec());
    serve(&bench, &format!("{retro}/tables/ranks.index.tsv.sig"), ranks_sig.clone());
    serve(&bench, &format!("{retro}/tables/gba.tsv.gz"), b"unused".to_vec());
    serve(&bench, &format!("{retro}/tables/snes.tsv.gz"), b"unused".to_vec());
    serve(&bench, &format!("{retro}/tables/gba.ranks.tsv.gz"), b"unused".to_vec());

    let before_ok = platforms::catalog_refresh_turn();
    bench.tick();
    assert_eq!(ends(&bench.app), [(GAMES, JobEnd::Done)]);
    assert_ne!(platforms::catalog_refresh_turn(), before_ok);
    let sync = platforms::store_sync();
    assert!(sync.load_cached_index(bench.app.sd.as_ref()).unwrap().is_some());
    assert!(sync.load_cached_retro_index(bench.app.sd.as_ref()).unwrap().is_some());
    assert!(sync.load_cached_retro_ranks_index(bench.app.sd.as_ref()).unwrap().is_some());
    let asked = bench.fake.host.sites.asked();
    assert!(!asked.iter().any(|url| url.ends_with(".tsv.gz")), "must not preload tables: {asked:?}");

    // Unreachable extras still lets retro indexes refresh cleanly.
    let retro_only = Bench::on_console("games-retro-only", &games_only(), Fake::installed(OWN, one_game("Zorbel")));
    serve(&retro_only, &format!("{retro}/tables/index.tsv"), retro_idx.into_bytes());
    serve(&retro_only, &format!("{retro}/tables/index.tsv.sig"), retro_sig);
    serve(&retro_only, &format!("{retro}/tables/ranks.index.tsv"), ranks_idx.into_bytes());
    serve(&retro_only, &format!("{retro}/tables/ranks.index.tsv.sig"), ranks_sig);
    let before_retro = platforms::catalog_refresh_turn();
    retro_only.tick();
    assert_eq!(ends(&retro_only.app), [(GAMES, JobEnd::Done)]);
    assert_ne!(platforms::catalog_refresh_turn(), before_retro);
    assert!(sync.load_cached_retro_ranks_index(retro_only.app.sd.as_ref()).unwrap().is_some());
}
