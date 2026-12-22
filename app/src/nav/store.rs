//! The Store tab before any look at the store.

use ui::model::controls::store::{DETAILS, OPTIONS, VIEW};
use ui::model::{Action, Bottom, Focus, List, StoreCheck, StoreFilter, StoreList, StorePanel, StoreSection, Top};

const SECTION: StoreSection = StoreSection::Homebrew;

/// An empty list that says nothing was checked.
pub fn top() -> Top {
    Top::Store(StoreList {
        section: SECTION,
        summary: String::new(),
        search: String::new(),
        check: StoreCheck::Never,
        is_narrowed: false,
        has_table: false,
        filter: StoreFilter::All,
        shift: 0,
        focus: Focus::None,
        counts: vec![0; StoreFilter::of(SECTION).len()],
        rows: List { rows: Vec::new(), cursor: None, first: 0, total: 0 },
    })
}

/// No row, and controls that wait for one.
pub fn bottom() -> Bottom {
    let resting = |binding| Action { binding, is_primary: binding == DETAILS, is_enabled: false };
    Bottom::StorePanel(StorePanel {
        section: SECTION,
        item: None,
        position: String::new(),
        filter: StoreFilter::All,
        shift: 0,
        is_searched: false,
        actions: [DETAILS, OPTIONS, VIEW].map(resting).into(),
    })
}

#[cfg(test)]
mod tests {
    use ui::model::{Bottom, Key, StoreCheck, Tab, Top, Touch};

    use crate::nav::tests::on;
    use crate::tests::Bench;

    /// Whether both screens are the unchecked Store.
    fn is_unchecked(bench: &mut Bench) -> bool {
        let (top, bottom) = bench.screens();
        let Top::Store(list) = &top.body else { return false };
        let Bottom::StorePanel(panel) = &bottom.body else { return false };
        bottom.tab == Tab::Store && top.has_tabs && list.check == StoreCheck::Never && panel.item.is_none()
    }

    #[test]
    fn the_store_opens_between_music_and_system_by_key_and_touch() {
        for (from, key) in [(Tab::Music, Key::R), (Tab::System, Key::L)] {
            let mut bench = on(&format!("store-from-{key:?}"), from);
            bench.press(key);
            assert!(is_unchecked(&mut bench), "{from:?}");
            bench.press(key);
            assert_eq!(bench.nav.tab, if key == Key::R { Tab::System } else { Tab::Music });
        }
        let mut bench = on("store-touched", Tab::Store);
        assert!(is_unchecked(&mut bench));
        bench.tap(Touch::Tab(Tab::Home));
        assert_eq!(bench.nav.tab, Tab::Home);
    }

    #[test]
    fn its_controls_rest_until_a_list_comes() {
        let mut bench = on("store-rests", Tab::Store);
        let shown = bench.screens();
        assert!(shown.0.hints.is_empty(), "the key line promises nothing");
        let Bottom::StorePanel(panel) = &shown.1.body else { panic!("not the Store") };
        assert!(panel.actions.iter().all(|action| !action.is_enabled));
        for key in [Key::A, Key::B, Key::X, Key::Y, Key::Up, Key::Down, Key::Left, Key::Right, Key::Select] {
            bench.press(key);
            assert!(is_unchecked(&mut bench), "{key:?}");
        }
    }
}
