//! Sample dates follow the date format set.
#![expect(clippy::unwrap_used, reason = "a failure here stops the test")]

mod support;

use server::time::DateFormat;
use support::samples::{self, dates};
use ui::Canvas;
use ui::canvas::record;
use ui::palette::{Theme, ThemePalette};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_note, draw_top};

/// Every sample's texts and shown days in `format`.
fn drawn(format: DateFormat) -> (Vec<String>, Vec<String>) {
    dates::set(format);
    dates::take_shown();
    let (mut top, mut bottom) = (Canvas::new(TOP.0, TOP.1), Canvas::new(BOTTOM.0, BOTTOM.1));
    [&mut top, &mut bottom].iter_mut().for_each(|canvas| canvas.set_palette(Theme::Dark.palette()));
    record::start();
    samples::tops().iter().for_each(|(_, model)| draw_top(&mut top, model));
    samples::bottoms().iter().for_each(|(_, model)| draw_bottom(&mut bottom, model));
    for (_, noted) in samples::picture::noted() {
        draw_top(&mut top, &noted.top);
        draw_note(&mut top, &noted.text, noted.tone);
        draw_bottom(&mut bottom, &noted.bottom);
        draw_note(&mut bottom, &noted.text, noted.tone);
    }
    let texts = record::finish_with_texts().1.into_iter().map(|drawn| drawn.text).collect();
    (texts, dates::take_shown())
}

/// A day whole in `format`.
fn written(day: &str, format: DateFormat) -> String {
    dates::set(format);
    dates::full(day)
}

#[test]
fn every_sample_date_follows_the_format() {
    for format in DateFormat::ALL {
        let (texts, days) = drawn(format);
        let seen = days.iter().filter(|day| texts.iter().any(|text| text.contains(&written(day, format)))).count();
        assert!(seen > 20, "{}: only {seen} days drawn", format.pattern());
        for sample in &days {
            let own = written(sample, format);
            let others = DateFormat::ALL.into_iter().filter(|other| *other != format);
            for other in others.map(|other| written(sample, other)).filter(|date| *date != own) {
                let stray = texts.iter().find(|text| text.contains(&other) && !text.contains(&own));
                assert!(stray.is_none(), "{}: {sample} written as {other} in {stray:?}", format.pattern());
            }
        }
    }
}

#[test]
fn every_title_card_draws_its_days_whole() {
    for format in DateFormat::ALL {
        dates::set(format);
        dates::take_shown();
        let cards: Vec<_> =
            samples::bottoms().into_iter().filter(|(name, _)| name.starts_with("titles-panel")).collect();
        let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
        record::start();
        cards.iter().for_each(|(_, model)| draw_bottom(&mut canvas, model));
        let (lost, texts) = record::finish_with_texts();
        let wholes: Vec<String> = dates::take_shown().iter().map(|day| written(day, format)).collect();
        let on_cards: Vec<&String> =
            wholes.iter().filter(|whole| texts.iter().any(|text| text.text == **whole)).collect();
        assert!(on_cards.len() >= 8, "{}: only {on_cards:?} on cards", format.pattern());
        let cut = lost.iter().find(|clip| wholes.iter().any(|whole| clip.whole.contains(whole.as_str())));
        assert!(cut.is_none(), "{}: a card lost part of {cut:?}", format.pattern());
    }
}
