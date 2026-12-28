//! The Store after a start scan that was cancelled.

use std::fs::File;

use server::config::Check;
use server::state::{Checks, JobEnd};
use ui::lang::Language;
use ui::model::StoreCheck;

use super::*;
use crate::tests::{Fake, OWN, root, table_signer, table_site};

/// Runs the start scan on `bench`, cancelled from its row.
fn cancel_scan(bench: &mut Bench) {
    let row = bench.app.state.scan_pass();
    row.transfer.cancel();
    settle(bench);
    row.end(JobEnd::Cancelled);
}

/// The table came from its site before the scan.
fn checked(name: &str) -> Bench {
    let fake = Fake::installed(OWN, table_site(&lines(&ROWS), &table_signer()));
    let bench = Bench::on_console(name, &unchecked(), fake);
    stock(&bench, &ROWS);
    bench.app.tick_homebrew(true, Instant::now());
    bench.app.check_by_hand(Checks::of(|check| check == Check::List).unwrap());
    assert!(bench.app.homebrew.last_checked(Check::List).is_some());
    bench
}

fn is_listed(bench: &mut Bench) -> bool {
    let shown = list(bench);
    (shown.check, shown.has_table, shown.rows.total) == (StoreCheck::Current, true, ROWS.len())
}

#[test]
fn a_visit_reads_again_what_a_cancelled_scan_left() {
    for tab in [Tab::Homebrew, Tab::Titles] {
        let mut bench = Bench::new(&format!("store-cancelled-{tab:?}"), Some(&unchecked()));
        stock(&bench, &ROWS);
        cancel_scan(&mut bench);
        settle(&mut bench);
        assert_eq!(bench.nav.titles.outdated_homebrew(), None, "a cancelled scan tells nothing");
        bench.tap(Touch::Tab(tab));
        settle(&mut bench);
        assert_eq!(bench.nav.titles.outdated_homebrew(), Some(1));
        bench.tap(Touch::Tab(Tab::Homebrew));
        assert!(is_listed(&mut bench));
        assert_eq!(list(&mut bench).counts, [7, 3, 1, 1, 0]);
    }
}

#[test]
fn check_now_reads_again_what_a_cancelled_scan_left() {
    let mut bench = checked("store-cancelled-check");
    // A page cancels it while Homebrew is open.
    bench.nav.tab = Tab::Homebrew;
    cancel_scan(&mut bench);
    assert!(!is_listed(&mut bench));
    bench.app.tick_homebrew(true, Instant::now());
    option(&mut bench, "Check now");
    settle(&mut bench);
    assert!(is_listed(&mut bench), "the site's table is the kept one");
}

#[test]
fn a_table_of_an_older_version_is_no_error_and_a_damaged_one_is() {
    let cases: [(&str, &[u8], StoreCheck, usize); 2] = [
        ("older", b"checked\t5\nname\tversion\treleased\n", StoreCheck::Never, 0),
        ("damaged", b"name\tversion\treleased\n", StoreCheck::Unread, 1),
    ];
    for (test, kept, told, errors) in cases {
        let bench = Bench::new(&format!("store-kept-{test}"), Some(&unchecked()));
        bench.app.sd.write_all(RELEASES_FILE, kept).unwrap();
        let mut bench = opened(bench);
        assert!(!is_listed(&mut bench), "{test}");
        assert_eq!(list(&mut bench).check, told, "{test}");
        let logged = bench.app.state.with_log_since(0, |fresh| {
            fresh.lines.filter(|line| line.text(Language::DEFAULT.locale()).contains(RELEASES_FILE)).count()
        });
        assert_eq!(logged, errors, "{test}");
    }
}

#[test]
fn check_now_reads_again_a_table_that_read_as_empty() {
    let bench = checked("store-misread");
    let path = root("store-misread").join(&RELEASES_FILE[1..]);
    let (table, written) = (std::fs::read(&path).unwrap(), path.metadata().unwrap().modified().unwrap());
    let put = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        File::options().write(true).open(&path).unwrap().set_modified(written).unwrap();
    };
    put(&vec![b' '; table.len()]);
    let mut bench = opened(bench);
    assert!(!is_listed(&mut bench));
    put(&table);
    bench.app.tick_homebrew(true, Instant::now());
    option(&mut bench, "Check now");
    settle(&mut bench);
    assert!(is_listed(&mut bench));
}
