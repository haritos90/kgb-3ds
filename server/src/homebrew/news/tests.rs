use super::*;
use crate::homebrew::Releases;
use crate::homebrew::tests::{app, published};

const DAY: u64 = 86_400;
const START: u64 = 1_795_000_000;

/// Three tables published in a row, oldest first.
fn tables() -> [Vec<Release>; 3] {
    let paddle = |version, day| app("Paddle", version, day);
    let steady = app("Steady", "v1", "2026-01-01");
    let relay = |day| app("Relay", "v4", day);
    let tables = [
        vec![paddle("v1", "2026-10-01"), relay("2026-10-01"), steady.clone(), app("Leaver", "v1", "")],
        vec![paddle("v2", "2026-11-01"), relay("2026-10-01"), steady.clone()],
        vec![app("Arrival", "v1", ""), paddle("v2", "2026-11-01"), relay("2026-11-02"), steady],
    ];
    tables.map(|table| Releases::parse(&published(&table)).unwrap().releases)
}

fn marks(news: &News) -> Vec<(&str, Mark)> {
    news.0.iter().map(|entry| (entry.name.as_str(), entry.mark)).collect()
}

fn seen(news: &News, name: &str) -> Option<u64> {
    news.0.iter().find(|entry| entry.name == name).map(|entry| entry.seen)
}

fn delta(added: &[&str], changed: &[&str], gone: &[&str]) -> Delta {
    let names = |names: &[&str]| names.iter().map(ToString::to_string).collect();
    Delta { added: names(added), changed: names(changed), gone: names(gone) }
}

#[test]
fn tables_differ_by_name_version_and_day() {
    let [first, second, third] = tables();
    assert_eq!(Delta::between(&first, &second), delta(&[], &["Paddle"], &["Leaver"]));
    assert_eq!(Delta::between(&second, &third), delta(&["Arrival"], &["Relay"], &[]), "a new day alone counts");
    assert_eq!(Delta::between(&third, &third), Delta::default());
    assert_eq!(Delta::between(&[], &second), delta(&["Paddle", "Relay", "Steady"], &[], &[]));
}

#[test]
fn marks_follow_each_table_and_fade() {
    let [zero, one, two] = tables();
    let first = News::default().after(&Delta::between(&[], &zero), START, true);
    assert_eq!(first, News::default(), "a first table marks nothing");
    let second = first.after(&Delta::between(&zero, &one), START + DAY, false);
    assert_eq!(marks(&second), [("Paddle", Mark::Updated)]);
    let third = News::parse(&second.text()).after(&Delta::between(&one, &two), START + 2 * DAY, false);
    assert_eq!(marks(&third), [("Arrival", Mark::New), ("Paddle", Mark::Updated), ("Relay", Mark::Updated)]);
    assert_eq!((third.mark("Arrival"), third.mark("Steady")), (Some(Mark::New), None));
    // The first day's mark fades, a day before the others.
    let faded = third.after(&Delta::default(), START + DAY + NEWS_KEPT.as_secs(), false);
    assert_eq!(marks(&faded), [("Arrival", Mark::New), ("Relay", Mark::Updated)]);
}

#[test]
fn new_stays_new_and_a_gone_app_loses_its_mark() {
    let marked = News::default().after(&delta(&["Arrival"], &["Paddle"], &[]), START, false);
    let later = marked.clone().after(&delta(&[], &["Arrival", "Paddle"], &[]), START + DAY, false);
    assert_eq!((later.mark("Arrival"), seen(&later, "Arrival")), (Some(Mark::New), Some(START)));
    assert_eq!((later.mark("Paddle"), seen(&later, "Paddle")), (Some(Mark::Updated), Some(START + DAY)));
    assert_eq!(marks(&marked.after(&delta(&[], &[], &["Arrival"]), START + DAY, false)), [("Paddle", Mark::Updated)]);
}

#[test]
fn the_file_reads_back_and_skips_broken_lines() {
    let news = News(vec![
        Entry { name: "Sample".into(), seen: START, mark: Mark::New },
        Entry { name: "Other app".into(), seen: START + 1, mark: Mark::Updated },
    ]);
    assert_eq!(News::parse(&news.text()), news);
    let broken = format!("{}Bad\tsoon\tnew\nOdd\t5\tgone\n\t5\tnew\nShort\t5\n", news.text());
    assert_eq!(News::parse(&broken), news);
    assert_eq!(News::parse("name\tmark\nSample\tnew\n"), News::default());
    assert_eq!(News::parse(""), News::default());
}
