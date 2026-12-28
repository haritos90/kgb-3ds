//! A store's code, scanned from the Store's chooser.

use server::failure::Failure;

use super::*;
use crate::nav::store::adding::Adding;

const STORE: &str = "https://apps.example.com/shelf.unistore";

/// The chooser of Add a store, past its guard.
fn store_chooser(name: &str) -> Bench {
    let mut bench = Bench::new(name, Some(&answered()));
    bench.tap(Touch::Tab(Tab::Homebrew));
    bench.nav.open(Ask::AddStore(Adding::From));
    unguarded(&mut bench);
    bench
}

fn is_store_chooser(bench: &Bench) -> bool {
    matches!(bench.nav.ask, Some(Ask::AddStore(Adding::From)))
}

#[test]
fn a_stores_code_is_asked_about_as_a_typed_link() {
    let mut bench = store_chooser("scan-store");
    bench.tap(Touch::Key(Key::A));
    assert!(is_scan_screen(&mut bench));
    bench.fake.lens.show(code_picture(STORE));
    assert_eq!(until_asked(&mut bench), "Add this store?");
    assert!(matches!(&bench.nav.ask, Some(Ask::AddStore(Adding::This(link))) if link == STORE));
    assert!(!bench.fake.lens.is_open());
    unguarded(&mut bench);
    bench.press(Key::Y);
    assert_eq!(bench.app.stores.list().len(), 1);
}

#[test]
fn a_code_no_store_can_have_is_refused_with_its_cause() {
    let mut bench = store_chooser("scan-store-refused");
    bench.press(Key::A);
    bench.fake.lens.show(code_picture("http://apps.example.com/shelf.unistore"));
    assert_eq!(until_asked(&mut bench), "Cannot add this store");
    assert!(bench.app.stores.list().is_empty());
}

#[test]
fn a_cancelled_or_refused_scan_goes_back_to_the_stores_chooser() {
    let mut bench = store_chooser("scan-store-back");
    bench.press(Key::A);
    bench.press(Key::B);
    assert!(!bench.fake.lens.is_open() && is_store_chooser(&bench));
    bench.fake.lens.refuse(Failure::CameraBusy);
    unguarded(&mut bench);
    bench.press(Key::A);
    assert_eq!(asked(&mut bench), Some(language::string(Label::PromptCannotScan)));
    crate::nav::tests::answer(&mut bench, Key::B);
    assert!(is_store_chooser(&bench));
}
