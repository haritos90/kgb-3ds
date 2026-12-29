mod hardening;
mod held;
mod offload;
mod plat;

use std::io;
use std::sync::Arc;

use server::platform::{CoreInfo, CoreMode, Fs, Media, Named, Probed, Runner, Stage, Starts, Title};
use server::titles::kept::Build;
use server::titles::listing::{Details, Found, Listing, TitleSource};
use ui::Label;
use ui::model::{Bottom, Key, Tab, Tone, Top};

use crate::language;
use crate::nav::tests::on;
use crate::platform::Platform;
use crate::tests::Bench;
use crate::whole::FsExt;

struct Source {
    titles: Vec<Title>,
    fail_nand: bool,
}

impl TitleSource for Source {
    fn builds(&self, media: Media) -> io::Result<Vec<Build>> {
        if self.fail_nand && media == Media::Nand {
            return Err(io::Error::other("nand unavailable"));
        }
        Ok(self
            .titles
            .iter()
            .filter(|title| title.media == Some(media))
            .map(|title| Build { id: title.id, media, version: 0, size: 0 })
            .collect())
    }

    fn build(&self, id: u64, media: Media) -> io::Result<Option<Build>> {
        Ok(self.titles.iter().find(|title| title.id == id && title.media == Some(media)).map(|title| Build {
            id: title.id,
            media,
            version: 0,
            size: 0,
        }))
    }

    fn named(&self, build: &Build) -> io::Result<Named> {
        let title = self
            .titles
            .iter()
            .find(|title| title.id == build.id && title.media == Some(build.media))
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        Ok(Named { name: title.name.clone(), ..Named::default() })
    }

    fn details(&self, _build: &Build) -> Details {
        Details::default()
    }
}

pub(super) fn game(id: u64, media: Media, name: &str) -> Title {
    Title { id, media: Some(media), name: name.into(), ..Title::default() }
}

pub(super) fn sd_id(index: u32) -> u64 {
    0x0004_0000_0020_0000 + (u64::from(index) << 8)
}

pub(super) fn dsiware_id(index: u32) -> u64 {
    0x0004_8004_0030_0000 + (u64::from(index) << 8)
}

pub(super) fn populate_listing(listing: &Listing, sd: &dyn Fs, titles: &[Title], fail_nand: bool) {
    let source = Source { titles: titles.to_vec(), fail_nand };
    let _ = listing.list(&source, None);
    while let Some(task) = listing.next() {
        let found = if task.stage == Stage::Named {
            Found::Named(source.named(&task.build).ok())
        } else {
            let starts = titles
                .iter()
                .find(|title| title.id == task.build.id && title.media == Some(task.build.media))
                .and_then(|title| title.starts.as_deref())
                .map(|starts| Probed { path: starts.path.clone(), runner: starts.runner.clone() });
            Found::Details { details: Details::default(), installed: None, starts }
        };
        let _ = listing.take(&task, found);
    }
    listing.check_games(Some(sd));
}

fn populate(bench: &Bench, titles: &[Title], fail_nand: bool) {
    for title in titles {
        if let Some(starts) = title.starts.as_deref()
            && starts.is_there == Some(true)
            && !starts.path.is_empty()
        {
            bench.app.sd.mkdirs(server::paths::parent(&starts.path)).unwrap();
            bench.app.sd.write_all(&starts.path, b"rom").unwrap();
        }
    }
    populate_listing(bench.fake.listing(), bench.app.sd.as_ref(), titles, fail_nand);
}

fn storage_panel(top: Top) -> ui::model::Panel {
    let Top::System(panels) = top else { panic!("expected Top::System") };
    panels
        .into_iter()
        .find(|panel| panel.title == language::text(Label::PanelStoragePower))
        .expect("storage and power panel")
}

pub(super) fn open_limits(bench: &mut Bench) {
    let target = language::text(Label::MenuHomeLimits);
    for _ in 0..20 {
        let (_, bottom) = bench.screens();
        let Bottom::Menu(menu) = bottom.body else { panic!("expected menu") };
        if menu.rows.cursor.and_then(|i| menu.rows.rows.get(i)).is_some_and(|row| row.name == target) {
            bench.press(Key::A);
            return;
        }
        bench.press(Key::Down);
    }
    panic!("HOME Menu limits row not found in System menu");
}

#[test]
fn unread_titles_show_dashes_without_scanning() {
    let mut bench = on("limits_unread", Tab::System);
    assert!(!bench.app.plat.knows_titles());
    let (top, bottom) = bench.screens();
    let storage = storage_panel(top.body);
    let home = storage.rows.iter().find(|row| row.label == language::text(Label::GaugeHomeTitles)).unwrap();
    let dsi = storage.rows.iter().find(|row| row.label == language::text(Label::GaugeDsiware)).unwrap();
    assert_eq!((home.value.as_str(), home.level, home.tone), (language::UNKNOWN, None, Tone::Muted));
    assert_eq!((dsi.value.as_str(), dsi.level, dsi.tone), (language::UNKNOWN, None, Tone::Muted));

    let Bottom::Menu(menu) = bottom.body else { panic!("expected menu") };
    assert!(menu.rows.total >= 10);
    open_limits(&mut bench);
    let (detail_top, detail_bottom) = bench.screens();
    let Top::Readings(readings) = detail_top.body else { panic!("expected Readings") };
    assert_eq!(readings.rows[0].value, language::text(Label::LimitsNotRead));
    assert_eq!(readings.rows[1].value, language::text(Label::LimitsNotRead));
    let Bottom::Menu(detail) = detail_bottom.body else { panic!("expected detail menu") };
    assert!(detail.rows.rows.iter().any(|row| row.name == language::text(Label::LimitsUnreadOpen)));
    // Viewing limits never triggers a console title scan.
    assert!(!bench.app.plat.knows_titles());
}

#[test]
fn sd_only_titles_show_home_count_and_dash_for_dsiware() {
    let mut bench = on("limits_sd_only", Tab::System);
    let titles = vec![game(sd_id(1), Media::Sd, "Alpha"), game(sd_id(2), Media::Sd, "Beta")];
    populate(&bench, &titles, true);
    let (top, _) = bench.screens();
    let storage = storage_panel(top.body);
    let home = storage.rows.iter().find(|row| row.label == language::text(Label::GaugeHomeTitles)).unwrap();
    let dsi = storage.rows.iter().find(|row| row.label == language::text(Label::GaugeDsiware)).unwrap();
    assert_eq!((home.value.as_str(), home.tone), ("2 of 300", Tone::Plain));
    assert_eq!((dsi.value.as_str(), dsi.level, dsi.tone), (language::UNKNOWN, None, Tone::Muted));

    open_limits(&mut bench);
    let (detail_top, _) = bench.screens();
    let Top::Readings(readings) = detail_top.body else { panic!("expected Readings") };
    assert_eq!(readings.rows[0].value, "2 of 300");
    assert_eq!(readings.rows[1].value, language::text(Label::LimitsNotRead));
}

#[test]
fn threshold_tones_switch_at_near_full_and_over() {
    let cases = [
        (125, 3, Tone::Plain, Tone::Plain, "125 of 300", "3 of 40"),
        (290, 36, Tone::Warn, Tone::Warn, "290 of 300 · Nearly full", "36 of 40 · Nearly full"),
        (300, 40, Tone::Bad, Tone::Bad, "300 of 300 · Full", "40 of 40 · Full"),
        (302, 41, Tone::Bad, Tone::Bad, "302 of 300 · Over limit", "41 of 40 · Over limit"),
    ];
    for (idx, (home_n, dsi_n, home_tone, dsi_tone, home_detail, dsi_detail)) in cases.into_iter().enumerate() {
        let mut bench = on(&format!("limits_case_{idx}"), Tab::System);
        let mut titles: Vec<Title> = (0..home_n).map(|i| game(sd_id(i), Media::Sd, "Demo")).collect();
        titles.extend((0..dsi_n).map(|i| game(dsiware_id(i), Media::Nand, "Dsi")));
        populate(&bench, &titles, false);

        let (top, _) = bench.screens();
        let storage = storage_panel(top.body);
        let home = storage.rows.iter().find(|row| row.label == language::text(Label::GaugeHomeTitles)).unwrap();
        let dsi = storage.rows.iter().find(|row| row.label == language::text(Label::GaugeDsiware)).unwrap();
        assert_eq!(home.tone, home_tone, "home gauge tone at {home_n}");
        assert_eq!(dsi.tone, dsi_tone, "dsi gauge tone at {dsi_n}");

        open_limits(&mut bench);
        let (detail_top, _) = bench.screens();
        let Top::Readings(readings) = detail_top.body else { panic!("expected Readings") };
        assert_eq!(readings.rows[0].value, home_detail);
        assert_eq!(readings.rows[1].value, dsi_detail);
    }
}

#[test]
fn detail_lists_only_verified_offload_candidates_and_returns_on_b() {
    let mut bench = on("limits_candidates", Tab::System);
    let retail = game(0x0004_0000_0012_3400, Media::Sd, "Retail Adventure");
    let red_viper = game(0x0004_0000_0ED9_9000, Media::Sd, "Red Viper");
    let retroarch = game(0x0004_0000_0BAC_0000, Media::Sd, "RetroArch");
    let mut rom_inside = game(sd_id(10), Media::Sd, "Packed Icon");
    rom_inside.starts =
        Some(Arc::new(Starts { path: String::new(), is_there: None, code: String::new(), runner: Runner::RedViper }));
    let mut rom_icon = game(sd_id(11), Media::Sd, "Pixel Quest");
    rom_icon.starts = Some(Arc::new(Starts {
        path: "/roms/snes/pixel_quest.sfc".into(),
        is_there: Some(true),
        code: String::new(),
        runner: Runner::Core(CoreInfo { key: "snes9x2010".into(), version: None, mode: CoreMode::Own }),
    }));
    let mut forwarder = game(sd_id(12), Media::Sd, "Orbit Runner");
    forwarder.starts = Some(Arc::new(Starts {
        path: "/roms/snes/orbit.sfc".into(),
        is_there: Some(true),
        code: String::new(),
        runner: Runner::Core(CoreInfo { key: "snes9x2010".into(), version: None, mode: CoreMode::Shared }),
    }));
    let mut dsi_fwd = game(dsiware_id(5), Media::Nand, "Sky Drift");
    dsi_fwd.starts = Some(Arc::new(Starts {
        path: "/roms/nds/sky_drift.nds".into(),
        is_there: Some(true),
        code: String::new(),
        runner: Runner::Card,
    }));

    populate(&bench, &[retail, red_viper, retroarch, rom_inside, rom_icon, forwarder, dsi_fwd], false);
    open_limits(&mut bench);

    let (detail_top, detail_bottom) = bench.screens();
    let Top::Readings(readings) = detail_top.body else { panic!("expected Readings") };
    assert_eq!(readings.rows[5].value, "3 games");

    let Bottom::Menu(detail) = detail_bottom.body else { panic!("expected detail menu") };
    let names: Vec<&str> = detail.rows.rows.iter().map(|row| row.name.as_str()).collect();
    assert!(names.contains(&"Orbit Runner"));
    assert!(names.contains(&"Pixel Quest"));
    assert!(names.contains(&"Sky Drift"));
    assert!(!names.contains(&"Retail Adventure"));
    assert!(!names.contains(&"Red Viper"));
    assert!(!names.contains(&"RetroArch"));
    assert!(!names.contains(&"Packed Icon"));

    let find = |name: &str| detail.rows.rows.iter().find(|row| row.name == name).unwrap();
    assert_eq!(find("Orbit Runner").value, language::text(Label::LimitsTagForwarder));
    assert_eq!(find("Pixel Quest").value, language::text(Label::LimitsTagRomIcon));
    assert_eq!(find("Sky Drift").value, language::text(Label::LimitsTagDsiware));

    bench.press(Key::B);
    let (back_top, _) = bench.screens();
    assert!(matches!(back_top.body, Top::System(_)));
}

#[test]
fn prepare_skips_candidates_until_limits_page_requests_them() {
    let bench = on("limits_lazy_candidates", Tab::System);
    let mut rom_icon = game(sd_id(20), Media::Sd, "Pixel Quest");
    rom_icon.starts = Some(Arc::new(Starts {
        path: "/roms/snes/pixel_quest.sfc".into(),
        is_there: Some(true),
        code: String::new(),
        runner: Runner::Core(CoreInfo { key: "snes9x2010".into(), version: None, mode: CoreMode::Own }),
    }));
    populate(&bench, &[rom_icon], false);

    let mut limits = super::Limits::default();
    limits.prepare(&bench.app, false);
    assert_eq!(limits.home.map(|count| count.now), Some(1));
    assert!(limits.candidates.is_empty(), "menu-only prepare must not build candidates");
    assert_eq!(limits.candidates_stamp, None);

    limits.prepare(&bench.app, true);
    assert_eq!(limits.candidates.len(), 1);
    assert_eq!(limits.candidates[0].name, "Pixel Quest");
    assert_eq!(limits.candidates_stamp, Some(bench.app.plat.titles_stamp()));
}
