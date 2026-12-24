use super::*;
use crate::platform::Fs;
use crate::storage::SETTINGS_FILE;

mod checks;
mod marks;

/// Formats a console might have.
const CONSOLE: Formats = Formats { date: DateFormat::DayMonthYear, time: TimeFormat::TwentyFourHour };

fn parse(text: &str) -> Settings {
    Settings::parse(text, Formats::default())
}

fn serialize(settings: &Settings) -> String {
    settings.serialize(Formats::default())
}

#[test]
fn round_trip() {
    let settings = Settings {
        is_pin_enabled: false,
        link_life: LinkLife::ALL[5],
        has_app_password: true,
        app_password: AppPassword::parse("kmtp-rvxe-hwqa-bzcn"),
        has_autostart: false,
        has_web_page: false,
        port: 8080,
        serves_with_lid_closed: false,
        screens_off: ScreensOff::FifteenMinutes,
        touch_delay: TouchDelay::ALL[8],
        has_mdns: false,
        date: DateFormat::DayMonthYearDotted,
        time: TimeFormat::TwelveHour,
        number_format: NumberFormat::SpaceComma,
        is_debug: true,
        is_nand_on: true,
        retired_pin: Pin::parse("112233"),
        theme: Theme::Light,
        web_theme: WebTheme::Theme(Theme::Dark),
        language: Language::DEFAULT,
        has_tab_animation: false,
        has_status_marks: true,
        has_job_led: true,
        editor_keys: EditorKeys::Vim,
        files: Layout { order: Order::by(SortKey::Date), has_sizes: false, has_dates: true, has_hidden: true },
        titles: View { order: Order::by(SortKey::Date).reversed(), filter: Filter::Homebrew, ..View::default() },
        reader: ReaderSize::Large,
        store_region: RegionFirst::Jpn,
        app_check: AppUpdates::Install,
        has_list_check: false,
        has_games_check: false,
        undo_space: UndoSpace::ALL[5],
        system_log: Some(Level::Key),
        screenshot_keys: ScreenshotKeys::ZlAndZr,
        screenshots: Screenshots::Apart,
        screenshot_folder: Folder::parse("/pictures/3ds").unwrap(),
        music_folder: Folder::parse("/songs/road").unwrap(),
        music_lid_keys: false,
        music_shuffle: true,
        music_repeat: Repeat::Song,
        music_volume: 65,
        zone: Zone::parse("st_johns"),
        io: Io { read_max: 0x4000, read_pause_ms: 2, socket: 0xC000, send_buffer: 0xFFFF, ..MEASURED_IO },
        socket_service_bytes: 0x10_0000,
        answered: Answered::default(),
    };
    assert_eq!(Settings::parse(&settings.serialize(CONSOLE), CONSOLE), settings);
    assert_eq!(parse(&serialize(&Settings::default())), Settings::default());
    assert_eq!(parse("date=DD-MM\ntime=25h"), Settings::default());
}

#[test]
fn formats_at_the_consoles_stay_unset() {
    let unset = Settings::parse("pin=on", CONSOLE);
    assert_eq!((unset.date, unset.time), (CONSOLE.date, CONSOLE.time));
    let saved = unset.serialize(CONSOLE);
    assert!(!saved.contains("date=") && !saved.contains("time="));
    let own = Settings { date: DateFormat::YearMonthDay, time: TimeFormat::TwelveHourSeconds, ..unset };
    assert!(own.serialize(CONSOLE).contains("\nmdns=on\ndate=YYYY-MM-DD\ntime=h:MM:SS AM\ntheme=dark\n"));
    let set = Settings::parse("date=DD/MM/YYYY\ntime=h:MM AM", Formats::default());
    assert_eq!((set.date, set.time), (DateFormat::DayMonthYear, TimeFormat::TwelveHour));
}

#[test]
fn the_web_theme_is_saved_only_once_chosen() {
    assert!(!serialize(&Settings::default()).contains("web_theme"));
    let dark = Settings { web_theme: WebTheme::Theme(Theme::Dark), ..Settings::default() };
    assert!(serialize(&dark).contains("\ntheme=dark\nweb_theme=dark\nlanguage=en\n"), "{}", serialize(&dark));
    assert_eq!(parse("web_theme=Dark\nweb_theme=sepia").web_theme, WebTheme::Browser);
    assert_eq!(parse("web_theme=light\nweb_theme=sepia").web_theme, WebTheme::Theme(Theme::Light));
}

#[test]
fn every_theme_reads_back_on_the_console_and_the_pages() {
    for (theme, web) in Theme::ALL.into_iter().zip(WebTheme::ALL.into_iter().rev()) {
        let read = parse(&serialize(&Settings { theme, web_theme: web, ..Settings::default() }));
        assert_eq!((read.theme, read.web_theme), (theme, web), "{} {}", theme.key(), web.key());
    }
}

#[test]
fn a_theme_word_of_an_earlier_release_reads_as_its_theme_now() {
    let kept = parse("theme=hacker\nweb_theme=hacker");
    let winamp = Theme::from_key("winamp").unwrap();
    assert_eq!((kept.theme, kept.web_theme), (winamp, WebTheme::Theme(winamp)));
    let saved = serialize(&kept);
    assert!(saved.contains("\ntheme=winamp\nweb_theme=winamp\n") && !saved.contains("hacker"), "{saved}");
}

#[test]
fn defaults_on_garbage() {
    let settings = parse("pin=maybe\npin_code=12\nport=x\nnoise");
    assert_eq!(settings, Settings::default());
    let views = "theme=blue\nlanguage=klingon\nfiles_sort=colour\nfiles_order=up\nfiles_sizes=2\nfiles_hidden=\ntitles_sort=age\ntitles_filter=apps";
    assert_eq!(parse(views), Settings::default());
    let some = parse("files_sort=size\nfiles_order=descending\ntitles_sort=size");
    assert_eq!((some.files.order, some.titles.order), (Order::by(SortKey::Size), Order::by(SortKey::Size)));
    let turned = parse("titles_order=ascending\ntitles_sort=date\ntitles_filter=system");
    assert_eq!(
        turned.titles,
        View { order: Order::by(SortKey::Date).reversed(), filter: Filter::System, ..View::default() }
    );
    assert!(serialize(&Settings::default()).starts_with("pin=on\nautostart=on\n"));
    assert!(serialize(&Settings::default()).contains("\nlanguage=en\n"));
}

#[test]
fn title_columns_are_saved_only_when_hidden() {
    let hidden = parse("titles_parts=off\ntitles_sizes=no\ntitles_regions=maybe");
    let columns = Columns { has_parts: false, has_sizes: false, ..Columns::default() };
    assert_eq!(hidden.titles.columns, columns);
    let file = serialize(&hidden);
    assert!(
        file.contains(
            "\ntitles_parts=off\ntitles_sizes=off\napp_check=download\nhomebrew_at_start=on\ngames_at_start=on\n"
        ),
        "{file}"
    );
    assert_eq!(parse(&file).titles.columns, columns);
    assert!(!serialize(&Settings::default()).contains("titles_parts"));
}

#[test]
fn reader_sizes_of_an_earlier_release_read_and_save_in_pixels() {
    let read = |text: &str| parse(text).reader;
    assert_eq!(read("reader_size=small"), ReaderSize::Smaller);
    assert_eq!(read("reader_size=large"), ReaderSize::Large);
    assert_eq!(read("reader_size=21"), ReaderSize::Largest);
    assert!(serialize(&parse("reader_size=small")).contains("\nreader_size=11\n"));
    // The middle size is the default and is not written.
    assert!(!serialize(&parse("reader_size=medium")).contains("reader_size"));
}

#[test]
fn the_region_whose_copy_leads_is_kept_once_chosen() {
    let chosen = Settings { store_region: RegionFirst::Eur, ..Settings::default() };
    let file = serialize(&chosen);
    assert!(file.contains("\nstore_region=EUR\n"), "{file}");
    assert_eq!(parse(&file).store_region, RegionFirst::Eur);
    assert!(!serialize(&Settings::default()).contains("store_region"));
    assert_eq!(parse("store_region=moon").store_region, RegionFirst::Console);
}

#[test]
fn nand_access_needs_the_debug_options() {
    let both = parse("debug=on\nnand=on");
    assert!(both.has_nand_access() && serialize(&both).contains("nand=on"));
    for text in ["nand=on", "debug=off\nnand=on", "nand=on\ndebug=no", "debug=on\nnand=maybe", "debug=on"] {
        let settings = parse(text);
        assert!(
            !settings.is_nand_on && !settings.has_nand_access() && !serialize(&settings).contains("nand"),
            "{text:?}"
        );
    }
    let hand_set = Settings { is_nand_on: true, ..Settings::default() };
    assert!(!hand_set.has_nand_access() && !serialize(&hand_set).contains("nand"));
    assert!(!Settings::default().is_nand_on);
}

#[test]
fn pin_is_six_digits() {
    assert!(Pin::parse(Pin::from_random(&[255, 255, 255, 255]).as_str()).is_some());
    assert_eq!(Pin::from_random(&[0, 0, 0, 7]).as_str(), "000007");
    assert_eq!(Pin::from_random(&[0xFF, 0xFF, 0xFF, 0xFF]).to_string(), "967295");
    assert!(["12345", "1234567", "12345a", "", "１２３４５６"].iter().all(|text| Pin::parse(text).is_none()));
}

#[test]
fn a_set_page_pin_is_read_no_more_and_dropped_at_the_next_save() {
    let read = parse("pin=on\npin_code=654321");
    assert_eq!(read, Settings::default());
    assert!(!serialize(&read).contains("pin_code") && !serialize(&read).contains("654321"));
}

#[test]
fn a_set_pin_is_noted_at_load_only_while_pin_is_on() {
    let noted = |text: &str| Settings::load(&card("set-pin", &[(SETTINGS_FILE, text.as_bytes())]), CONSOLE).set_pin;
    let pin = Pin::parse("654321");
    assert_eq!((noted("pin=on\npin_code=654321\n"), noted("pin_code=654321\n")), (pin, pin));
    assert_eq!([noted("pin=off\npin_code=654321\n"), noted("pin=on\npin_code=\n"), noted("pin=on\n")], [None; 3]);
}

/// Random bytes spelling `digits` in turn, then 1.
fn spelling<const N: usize>(digits: [u32; N]) -> impl FnMut(&mut [u8]) -> io::Result<()> {
    let mut queue = digits.into_iter();
    move |bytes: &mut [u8]| {
        bytes.copy_from_slice(&queue.next().unwrap_or(1).to_be_bytes());
        Ok(())
    }
}

#[test]
fn a_fixed_nand_pin_of_an_older_version_opens_nothing_and_is_retired_once() {
    let read = parse("debug=on\nnand=on\nnand_pin=222222");
    assert_eq!(read, Settings { is_debug: true, is_nand_on: true, ..Settings::default() });
    assert!(read.has_nand_access() && !serialize(&read).contains("222222"), "{}", serialize(&read));
    let text = b"port=8080\nretired_nand_pins=135791 000005\nnand_pin=222222\n";
    let fs = card("retired", &[(SETTINGS_FILE, text)]);
    let stored = Settings::load(&fs, CONSOLE);
    stored.settings.save_beside(stored.retired_nand_pins, &fs, CONSOLE).unwrap();
    let saved = crate::card::read_capped(&fs, SETTINGS_FILE, 0x1000).unwrap();
    let saved = String::from_utf8(saved).unwrap();
    assert!(saved.ends_with("\nretired_nand_pins=222222 135791 000005\n") && !saved.contains("\nnand_pin="), "{saved}");
    let again = Settings::load(&fs, CONSOLE);
    assert_eq!((again.settings, again.retired_nand_pins), (stored.settings, stored.retired_nand_pins));
}

#[test]
fn of_a_damaged_line_of_retired_pins_what_is_a_pin_stays() {
    let pins = |text: &str| registry::retired_line(registry::retired_nand_pins(text));
    let read = "retired_nand_pins=12 135791,  000005 246802:192.168.1.33 x";
    assert_eq!(pins(read), "retired_nand_pins=000005 246802:192.168.1.33\n");
    assert_eq!([pins("retired_nand_pins="), pins("nand_pin=x"), pins("pin=on")], [""; 3]);
}

#[test]
fn a_new_pin_is_none_taken_and_none_without_random() {
    let taken = [Pin::parse("000005").unwrap()];
    assert_eq!(Pin::new_besides(&taken, spelling([5, 6])).unwrap().as_str(), "000006");
    assert!(Pin::new_besides(&taken, |_| Err(io::ErrorKind::Unsupported.into())).is_err());
    assert!(Pin::parse("333333").is_some_and(|pin| pin.matches("333333") && !pin.matches("33333")));
    for text in ["", "12345", "abcdef", "1234567"] {
        assert_eq!(Pin::parse(text), None, "{text:?}");
    }
}

/// The settings file at the defaults.
const DEFAULT_FILE: &str = "pin=on\nautostart=on\nweb=on\nport=80\nlid=serve\nmdns=on\ntheme=dark\nlanguage=en\n\
    files_sort=name\nfiles_order=ascending\nfiles_sizes=on\nfiles_dates=off\nfiles_hidden=off\ntitles_sort=name\n\
    titles_order=ascending\ntitles_filter=all\napp_check=download\nhomebrew_at_start=on\ngames_at_start=on\n";

/// Hand-written files and how each is saved.
const HAND_WRITTEN: [(&str, &str); 6] = [
    (
        "pin=off\npin_code=012345\nautostart=no\nweb=0\nport=8080\nlid=sleep\nmdns=false\ndate=DD.MM.YYYY\n\
        time=h:MM AM\ndebug=yes\nnand=true\nnand_pin=987654\ntheme=light\nlanguage=en\nfiles_sort=date\n\
        files_order=descending\nfiles_sizes=off\nfiles_dates=on\nfiles_hidden=on\ntitles_sort=date\n\
        titles_order=ascending\ntitles_filter=homebrew\nupdate_check=daily\nutc_offset=-210\n",
        "pin=off\nautostart=off\nweb=off\nport=8080\nlid=sleep\nmdns=off\ndate=DD.MM.YYYY\n\
        time=h:MM AM\ndebug=on\nnand=on\ntheme=light\nlanguage=en\nfiles_sort=date\n\
        files_order=descending\nfiles_sizes=off\nfiles_dates=on\nfiles_hidden=on\ntitles_sort=date\n\
        titles_order=ascending\ntitles_filter=homebrew\napp_check=download\nhomebrew_at_start=on\ngames_at_start=on\nzone=utc-03:30\n",
    ),
    (
        "# KGB\n\n  pin = off \nPIN=on\npin\nnoise=1\nport=0\nport=65536\nport=+81\nlid=Sleep\ntheme=Light\n",
        "pin=off\nautostart=on\nweb=on\nport=81\nlid=serve\nmdns=on\ntheme=dark\nlanguage=en\n\
        files_sort=name\nfiles_order=ascending\nfiles_sizes=on\nfiles_dates=off\nfiles_hidden=off\n\
        titles_sort=name\ntitles_order=ascending\ntitles_filter=all\napp_check=download\nhomebrew_at_start=on\ngames_at_start=on\n",
    ),
    (
        "lid=sleep\nlid=nap\nutc_offset=60\nutc_offset=61\nport=8000\nport=x\npin_code=111111\npin_code=12\n",
        "pin=on\nautostart=on\nweb=on\nport=8000\nlid=serve\nmdns=on\ntheme=dark\nlanguage=en\n\
        files_sort=name\nfiles_order=ascending\nfiles_sizes=on\nfiles_dates=off\nfiles_hidden=off\n\
        titles_sort=name\ntitles_order=ascending\ntitles_filter=all\napp_check=download\nhomebrew_at_start=on\ngames_at_start=on\n",
    ),
    (
        "nand=on\ndebug=on\nnand_pin=222222\npin_code=222222\ntitles_order=descending\ntitles_sort=name\n",
        "pin=on\nautostart=on\nweb=on\nport=80\nlid=serve\nmdns=on\ndebug=on\nnand=on\n\
        theme=dark\nlanguage=en\nfiles_sort=name\nfiles_order=ascending\nfiles_sizes=on\nfiles_dates=off\n\
        files_hidden=off\ntitles_sort=name\ntitles_order=descending\ntitles_filter=all\napp_check=download\nhomebrew_at_start=on\ngames_at_start=on\n",
    ),
    (
        "homebrew_check=weekly\nhomebrew_check=start\nfiles_order=up\nfiles_sort=size\ntime=HH:MM\ndate=DD/MM/YYYY\n",
        "pin=on\nautostart=on\nweb=on\nport=80\nlid=serve\nmdns=on\ntheme=dark\nlanguage=en\n\
        files_sort=size\nfiles_order=ascending\nfiles_sizes=on\nfiles_dates=off\nfiles_hidden=off\n\
        titles_sort=name\ntitles_order=ascending\ntitles_filter=all\napp_check=download\nhomebrew_at_start=on\ngames_at_start=on\n",
    ),
    (
        "update_check=hourly\nhomebrew_check=daily\nlanguage=klingon\na=b=c\n=on\n",
        "pin=on\nautostart=on\nweb=on\nport=80\nlid=serve\nmdns=on\ntheme=dark\nlanguage=en\n\
        files_sort=name\nfiles_order=ascending\nfiles_sizes=on\nfiles_dates=off\nfiles_hidden=off\n\
        titles_sort=name\ntitles_order=ascending\ntitles_filter=all\napp_check=download\nhomebrew_at_start=on\ngames_at_start=on\n",
    ),
];

#[test]
fn the_file_is_written_byte_for_byte_as_before() {
    assert_eq!(serialize(&Settings::default()), DEFAULT_FILE);
    assert_eq!(Settings::defaults(CONSOLE).serialize(CONSOLE), DEFAULT_FILE);
    assert_eq!(serialize(&parse(DEFAULT_FILE)), DEFAULT_FILE);
    let (_, full) = HAND_WRITTEN[0];
    assert_eq!(Settings::parse(full, CONSOLE).serialize(CONSOLE), full);
}

#[test]
fn hand_written_files_read_as_before() {
    for (file, saved) in HAND_WRITTEN {
        let settings = Settings::parse(file, CONSOLE);
        assert_eq!(settings.serialize(CONSOLE), saved, "{file:?}");
        assert_eq!(Settings::parse(saved, CONSOLE), settings, "{file:?}");
        assert_eq!(Settings::parse(&file.replace('\n', "\r\n"), CONSOLE), settings, "{file:?}");
    }
}

#[test]
fn screenshots_read_back_and_stay_merged_on_garbage() {
    assert!(!serialize(&Settings::default()).contains("screenshots"));
    assert!(
        serialize(&Settings { screenshots: Screenshots::Apart, ..Settings::default() })
            .ends_with("screenshots=apart\n")
    );
    assert_eq!(parse("screenshots=apart").screenshots, Screenshots::Apart);
    for text in ["screenshots=both", "screenshots=", ""] {
        assert_eq!(parse(text).screenshots, Screenshots::Merged, "{text:?}");
    }
}

#[test]
fn screens_off_reads_minutes_and_keeps_five_unless_changed() {
    assert!(!serialize(&Settings::default()).contains("screens_off"));
    let never = Settings { screens_off: ScreensOff::Never, ..Settings::default() };
    assert!(serialize(&never).contains("\nscreens_off=never\n"));
    assert_eq!(parse("screens_off=15").screens_off, ScreensOff::FifteenMinutes);
    assert_eq!(parse("screens_off=1").screens_off.after(), Some(SCREENS_OFF_AFTER[0]));
    assert_eq!(parse("screens_off=never").screens_off.after(), None);
    for text in ["screens_off=2", "screens_off=", ""] {
        assert_eq!(parse(text).screens_off, ScreensOff::FiveMinutes, "{text:?}");
    }
}

#[test]
fn screenshot_keys_default_to_x_and_y_and_read_back() {
    assert_eq!(Settings::default().screenshot_keys, ScreenshotKeys::XAndY);
    assert!(!serialize(&Settings::default()).contains("screenshot_keys"));
    let shoulders = Settings { screenshot_keys: ScreenshotKeys::ZlAndZr, ..Settings::default() };
    assert!(serialize(&shoulders).ends_with("screenshot_keys=zlzr\n"), "{}", serialize(&shoulders));
    assert_eq!(parse("screenshot_keys=zlzr").screenshot_keys, ScreenshotKeys::ZlAndZr);
    for text in ["screenshot_keys=xy", "screenshot_keys=zl", "screenshot_keys=", ""] {
        assert_eq!(parse(text).screenshot_keys, ScreenshotKeys::XAndY, "{text:?}");
    }
    // Without ZL and ZR, X and Y take the screenshot.
    assert_eq!(ScreenshotKeys::ZlAndZr.on(false), ScreenshotKeys::XAndY);
    assert_eq!(ScreenshotKeys::ZlAndZr.on(true), ScreenshotKeys::ZlAndZr);
}

#[test]
fn the_screenshot_folder_is_kept_only_when_changed_and_bad_paths_are_skipped() {
    assert!(!serialize(&Settings::default()).contains("screenshot_folder"));
    let own = parse("screenshot_folder=/pics//shots/");
    assert_eq!(own.screenshot_folder.as_str(), "/pics/shots");
    assert!(serialize(&own).ends_with(
        "screenshot_folder=/pics/shots
"
    ));
    for text in
        ["screenshot_folder=shots", "screenshot_folder=/a/../b", "screenshot_folder=", "screenshot_folder=/:ctrnand/x"]
    {
        assert_eq!(parse(text).screenshot_folder, Folder::default(), "{text:?}");
    }
}

#[test]
fn kept_pacing_reads_back_and_skips_what_the_console_refuses() {
    assert!(!serialize(&Settings::default()).contains("read_size"));
    assert_eq!((Settings::default().io, Settings::default().socket_service_bytes), (MEASURED_IO, 0x40_0000));
    let io = Io { read_max: 0x4000, write_max: 0x8000, read_pause_ms: 0, write_pause_ms: 8, socket: 0, ..MEASURED_IO };
    let kept = Io { receive_buffer: 0x8000, send_buffer: 0xC000, ..io };
    let saved = serialize(&Settings { io: kept, socket_service_bytes: 0x10_0000, ..Settings::default() });
    let lines =
        "read_size=16384\nwrite_size=32768\nread_pause=0\nwrite_pause=8\nsocket_buffer=0\nreceive_buffer=32768\n";
    assert!(saved.ends_with(&format!("{lines}send_buffer=49152\nsocket_service=1048576\n")), "{saved}");
    assert_eq!((parse(&saved).io, parse(&saved).socket_service_bytes), (kept, 0x10_0000));
    let only = parse("write_pause=1");
    assert_eq!(only.io, Io { write_pause_ms: 1, ..MEASURED_IO });
    assert_eq!(serialize(&only).lines().filter(|line| line.contains("pause")).collect::<Vec<_>>(), ["write_pause=1"]);
    let refused = ["read_size=0", "read_size=2097152", "read_pause=101", "socket_buffer=4096", "send_buffer=65536"];
    for text in refused.into_iter().chain(["socket_service=65536", "socket_service=1048577", "socket_service=8388608"])
    {
        let read = parse(text);
        assert_eq!((read.io, read.socket_service_bytes), (MEASURED_IO, 0x40_0000), "{text:?}");
    }
}

/// A card holding the app's folder and `files`.
fn card(name: &str, files: &[(&str, &[u8])]) -> crate::host::HostFs {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/config-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
    for (path, bytes) in files {
        std::fs::write(root.join(path.trim_start_matches('/')), bytes).unwrap();
    }
    crate::host::HostFs::new(&root).unwrap()
}

/// What a cut save leaves, then an earlier build's.
const SPARES: [&str; 2] = ["/3ds/kgb/settings.ini.kgb-part", "/3ds/kgb/settings.ini.part"];

#[test]
fn a_save_replaces_the_file_and_leaves_no_spare() {
    let fs = card("save", &[(SETTINGS_FILE, b"port=8000\n"), (SPARES[1], b"port=8001\n")]);
    let settings = Settings { port: 8080, ..Settings::default() };
    settings.save(&fs, Formats::default()).unwrap();
    let stored = Settings::load(&fs, Formats::default());
    assert!(matches!(stored.found, Found::File), "{:?}", stored.found);
    assert_eq!(stored.settings, settings);
    assert!(SPARES.iter().all(|spare| fs.stat(spare).is_err()));
}

#[test]
fn a_spare_stands_in_for_a_lost_file_and_a_whole_file_wins() {
    for spare in SPARES {
        let lost = Settings::load(&card("lost", &[(spare, b"port=8000\n")]), Formats::default());
        assert!(matches!(lost.found, Found::Spare), "{:?}", lost.found);
        assert_eq!(lost.settings.port, 8000);
        let both = card("both", &[(SETTINGS_FILE, b"port=8080\n"), (spare, b"port=80")]);
        let kept = Settings::load(&both, Formats::default());
        assert!(matches!(kept.found, Found::Spare), "{:?}", kept.found);
        assert_eq!(kept.settings.port, 8080);
    }
    // An earlier build's spare is the older of the two.
    let two = card("two", &[(SPARES[0], b"port=8000\n"), (SPARES[1], b"port=8001\n")]);
    assert_eq!(Settings::load(&two, Formats::default()).settings.port, 8000);
}

#[test]
fn only_a_missing_file_is_a_first_start() {
    let first = Settings::load(&card("first", &[]), CONSOLE);
    assert!(matches!(first.found, Found::Nothing), "{:?}", first.found);
    assert_eq!(first.settings, Settings::defaults(CONSOLE));
    let huge = vec![b'#'; 0x2_0000];
    let unread = Settings::load(&card("unread", &[(SETTINGS_FILE, &huge)]), CONSOLE);
    assert!(matches!(unread.found, Found::Unreadable(_)), "{:?}", unread.found);
    assert_eq!(unread.settings, Settings::defaults(CONSOLE));
}

#[test]
fn editor_keys_default_to_standard_and_read_back() {
    assert_eq!(Settings::default().editor_keys, EditorKeys::Standard);
    assert!(!serialize(&Settings::default()).contains("editor_keys"));
    let vim = Settings { editor_keys: EditorKeys::Vim, ..Settings::default() };
    assert!(serialize(&vim).contains("\neditor_keys=vim\n"), "{}", serialize(&vim));
    assert_eq!(parse("editor_keys=vim").editor_keys, EditorKeys::Vim);
    for text in ["editor_keys=standard", "editor_keys=emacs", "editor_keys=", ""] {
        assert_eq!(parse(text).editor_keys, EditorKeys::Standard, "{text:?}");
    }
}

#[test]
fn status_marks_default_off_and_round_trip_when_on() {
    assert!(!Settings::default().has_status_marks);
    assert!(parse("status_marks=on").has_status_marks);
    for text in ["status_marks=off", "status_marks=maybe", "status_marks=", ""] {
        assert!(!parse(text).has_status_marks, "{text:?}");
    }
    let on = Settings { has_status_marks: true, ..Settings::default() };
    assert!(parse(&serialize(&on)).has_status_marks);
}

#[test]
fn status_marks_are_saved_only_when_chosen() {
    assert!(!serialize(&Settings::default()).contains("status_marks"));
    let on = Settings { has_status_marks: true, ..Settings::default() };
    let saved = serialize(&on);
    assert_eq!(saved.lines().filter(|line| *line == "status_marks=on").count(), 1, "{saved}");
}

#[test]
fn music_preferences_default_and_round_trip() {
    let defaults = serialize(&Settings::default());
    assert!(
        !defaults.contains("music_shuffle") && !defaults.contains("music_repeat") && !defaults.contains("music_volume")
    );
    let custom =
        Settings { music_shuffle: true, music_repeat: Repeat::Folder, music_volume: 35, ..Settings::default() };
    let saved = serialize(&custom);
    assert!(
        saved.contains("music_shuffle=on\n")
            && saved.contains("music_repeat=folder\n")
            && saved.contains("music_volume=35\n")
    );
    assert_eq!(parse(&saved), custom);
    // Out-of-range volume or garbage keeps default.
    let bad = parse("music_shuffle=maybe\nmusic_repeat=album\nmusic_volume=101");
    assert_eq!((bad.music_shuffle, bad.music_repeat, bad.music_volume), (false, Repeat::Off, DEFAULT_MUSIC_VOLUME));
}
