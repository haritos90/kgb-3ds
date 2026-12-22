//! Work that only waits for a person.

use server::config::Settings;

use super::{Bench, NO_INPUT, Work};

#[test]
fn an_install_that_only_waits_for_an_answer_may_sleep() {
    let mut bench = Bench::new(&Settings::default());
    for (is_asking, may_sleep) in [(false, false), (true, true), (false, false)] {
        bench.work = Work { is_writing: true, is_asking, ..bench.work };
        bench.frame(NO_INPUT, None);
        assert_eq!((bench.console.allowed.home, bench.console.allowed.sleep), (false, may_sleep));
    }
}
