//! The status read: what the status bar and System show.

use server::config::{Check, Settings};
use server::failure::Fault;
use server::host::HostSystem;
use server::platform::{CoreLoad, Live, Media, Space, Title};
use server::state::{Job, JobEnd, Kind, Leave, Reach, Subject, Unfinished};

use crate::fixture::{Fixture, NAND_PIN};
use crate::nand::{NAND_BASIC, console, open};
use crate::waiting::wait_some;

fn info(fixture: &Fixture, query: &str, headers: &[(&str, &str)]) -> String {
    let response = fixture.call("GET", &format!("/:api/info{query}"), headers, b"");
    assert_eq!(response.status, 200, "{}", response.text());
    response.text().to_string()
}

#[test]
fn the_status_read_carries_the_clock_the_titles_and_the_newest_key_line() {
    let fixture = Fixture::new();
    fixture.call("PUT", "/a.txt", &[], b"x");
    let card =
        Title { id: 0x0004_0000_0012_3400, media: Some(Media::GameCard), name: "Card".into(), ..Title::default() };
    fixture.system.add_title(Title { id: 0x0004_0000_0055_5500, media: Some(Media::Sd), ..Title::default() });
    fixture.system.add_title(card);
    let text = info(&fixture, "", &[]);
    for key in ["clock", "date", "nand_access", "nand_locked"] {
        assert!(text.contains(&format!("\"{key}\":")), "{key}: {text}");
    }
    assert!(text.contains("\"nand_access\":false,\"nand_locked\":false"), "{text}");
    assert!(text.contains("\"titles\":2,\"gamecard\":{\"id\":\"0004000000123400\",\"name\":\"Card\"}"), "{text}");
    assert!(text.contains("\"log\":{\"time\":") && text.contains("\"text\":\"PUT /a.txt"), "{text}");
    assert!(text.contains("\"load\":null"), "{text}");
}

#[test]
fn the_status_read_says_how_the_battery_is_used() {
    let fixture = Fixture::new();
    let text = info(&fixture, "", &[]);
    assert!(text.contains("\"battery_rate_state\":\"unread\",\"battery_rate\":null"), "{text}");
    fixture.state.note_battery(80, false);
    assert!(info(&fixture, "", &[]).contains("\"battery_rate_state\":\"measuring\""));
    fixture.state.note_battery(80, true);
    assert!(info(&fixture, "", &[]).contains("\"battery_rate_state\":\"charging\""));
}

#[test]
fn the_status_read_says_whether_this_browser_needs_the_nand_pin() {
    let fixture = console(&open());
    assert!(info(&fixture, "", &[]).contains("\"nand_access\":true,\"nand_locked\":true"));
    // Its NAND session alone tells, never a password beside it.
    assert!(info(&fixture, "", &[NAND_BASIC]).contains("\"nand_locked\":true"));
    let form = ("Content-Type", "application/x-www-form-urlencoded");
    let signed = fixture.call("POST", "/", &[form], format!("nand_pin={NAND_PIN}").as_bytes());
    let cookie = signed.headers["set-cookie"].split(';').next().unwrap_or_default().to_string();
    assert!(info(&fixture, "", &[("Cookie", &cookie)]).contains("\"nand_access\":true,\"nand_locked\":false"));
}

#[test]
fn load_comes_only_when_asked_and_leaves_the_system_core_unmeasured() {
    let cores = vec![CoreLoad { core: 0, percent: Some(62) }, CoreLoad { core: 1, percent: None }];
    let ram = Space { free: 4 << 20, total: 32 << 20 };
    let live = Live { cores, ram, mhz: 804, network: Some("Net".into()), heat: Some(31) };
    let mut system = HostSystem::default();
    system.live = Some(live);
    let fixture = Fixture::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, system, None);
    assert!(info(&fixture, "", &[]).contains("\"load\":null"));
    let expected = "\"load\":{\"cores\":[{\"core\":0,\"load\":62},{\"core\":1,\"load\":null}],\
        \"ram\":{\"free\":4194304,\"total\":33554432},\"mhz\":804,\"network\":\"Net\",\"heat\":31}";
    assert!(info(&fixture, "?load=1", &[]).contains(expected), "{}", info(&fixture, "?load=1", &[]));
    assert!(info(&Fixture::new(), "?load=1", &[]).contains("\"load\":null"));
    let other = [("Sec-Fetch-Site", "cross-site"), ("Sec-Fetch-Mode", "cors")];
    assert_eq!(fixture.call("GET", "/:api/info?load=1", &other, b"").status, 403);
    assert_eq!(fixture.call("POST", "/:api/info?load=1", &[], b"").status, 405);
    let guarded = Settings::default();
    let locked = Fixture::configured(&guarded, HostSystem::default(), None);
    assert_eq!(locked.call("GET", "/:api/info?load=1", &[], b"").status, 401);
}

/// What another site or a missing PIN gets from `path`.
fn refused(path: &str) {
    let fixture = Fixture::new();
    let other = [("Origin", "https://some.example")];
    assert_eq!(fixture.call("POST", path, &other, b"").status, 403, "{path}");
    assert_eq!(fixture.call("GET", path, &[], b"").status, 405, "{path}");
    let guarded = Settings::default();
    let locked = Fixture::configured(&guarded, HostSystem::default(), None);
    assert_eq!(locked.call("POST", path, &[], b"").status, 401, "{path}");
}

#[test]
fn the_page_asks_the_app_to_light_or_darken_the_screens() {
    let fixture = Fixture::new();
    assert!(!info(&fixture, "", &[]).contains("\"screens\""));
    fixture.state.show_screens(true);
    assert!(info(&fixture, "", &[]).contains("\"screens\":true"));
    assert_eq!(fixture.call("POST", "/:api/screens?on=0", &[], b"").status, 204);
    assert_eq!(fixture.state.take_screens_asked(), Some(false));
    assert_eq!(fixture.state.take_screens_asked(), None);
    assert_eq!(fixture.call("POST", "/:api/screens?on=1", &[], b"").status, 204);
    assert_eq!(fixture.state.take_screens_asked(), Some(true));
    for wrong in ["", "?on=2", "?on=yes"] {
        assert_eq!(fixture.call("POST", &format!("/:api/screens{wrong}"), &[], b"").status, 400, "{wrong}");
    }
    refused("/:api/screens?on=0");
}

#[test]
fn a_plan_for_when_done_needs_a_running_job() {
    let fixture = Fixture::new();
    assert!(info(&fixture, "", &[]).contains("\"when_done\":\"nothing\""));
    let idle = fixture.call("POST", "/:api/when_done?value=power_off", &[], b"");
    assert_eq!((idle.status, idle.text().contains("\"code\":\"no_activity\"")), (409, true), "{}", idle.text());
    let running = fixture.state.begin(Job::new(Kind::Copy, Subject::None), 0, Reach::Anywhere);
    for (word, leave) in
        [("exit", Some(Leave::Exit)), ("restart", Some(Leave::Restart)), ("power_off", Some(Leave::PowerOff))]
    {
        assert_eq!(fixture.call("POST", &format!("/:api/when_done?value={word}"), &[], b"").status, 204, "{word}");
        assert_eq!(fixture.state.when_done(), leave);
        assert!(info(&fixture, "", &[]).contains(&format!("\"when_done\":\"{word}\"")), "{word}");
    }
    assert_eq!(fixture.call("POST", "/:api/when_done?value=nothing", &[], b"").status, 204);
    assert_eq!(fixture.state.when_done(), None);
    drop(running);
    assert_eq!(fixture.call("POST", "/:api/when_done?value=nothing", &[], b"").status, 204);
    for wrong in ["", "?value=sleep"] {
        assert_eq!(fixture.call("POST", &format!("/:api/when_done{wrong}"), &[], b"").status, 400, "{wrong}");
    }
    refused("/:api/when_done?value=nothing");
}

#[test]
fn cancel_every_stops_each_transfer_at_once() {
    let fixture = Fixture::new();
    let copy = fixture.state.begin(Job::new(Kind::Copy, Subject::None), 0, Reach::Anywhere);
    let upload = fixture.state.begin(Job::new(Kind::Upload, Subject::None), 0, Reach::Anywhere);
    assert_eq!(fixture.call("POST", "/:api/cancel?every=1", &[], b"").text(), "{\"cancelled\":2,\"skipped\":0}");
    assert!(copy.transfer.is_cancelled() && upload.transfer.is_cancelled());
    let other = [("Origin", "https://some.example")];
    assert_eq!(fixture.call("POST", "/:api/cancel?every=1", &other, b"").status, 403);
}

#[test]
fn the_network_skips_a_job_only_the_console_cancels_and_says_so() {
    let fixture = Fixture::new();
    let nand = fixture.state.begin(Job::new(Kind::Copy, Subject::None), 0, Reach::Console);
    let guarded =
        fixture.state.begin_unless(Job::new(Kind::Move, Subject::None), 0, Reach::Console, |_| false).unwrap();
    let card = fixture.state.begin(Job::new(Kind::Delete, Subject::None), 0, Reach::Anywhere);
    let rows = fixture.call("GET", "/:api/transfers", &[], b"").text().to_string();
    let row_of = |id: u32| rows.split("},{").find(|row| row.contains(&format!("\"id\":{id},"))).unwrap_or_default();
    assert!(row_of(nand.transfer.id()).contains("\"console_only\":true"), "{rows}");
    assert!(row_of(guarded.transfer.id()).contains("\"console_only\":true"), "{rows}");
    assert!(row_of(card.transfer.id()).contains("\"console_only\":false"), "{rows}");
    for id in [nand.transfer.id(), guarded.transfer.id()] {
        let by_id = format!("/:api/cancel?id={id}");
        assert_eq!(fixture.call("POST", &by_id, &[], b"").text(), "{\"cancelled\":0,\"skipped\":1}");
    }
    assert_eq!(fixture.call("POST", "/:api/cancel?every=1", &[], b"").text(), "{\"cancelled\":1,\"skipped\":2}");
    assert!(!nand.transfer.is_cancelled() && !guarded.transfer.is_cancelled() && card.transfer.is_cancelled());
    assert_eq!(fixture.state.cancel_all(), 3, "the console's own cancel");
    assert!(nand.transfer.is_cancelled() && guarded.transfer.is_cancelled());
}

#[test]
fn the_system_read_lists_the_devices_heard_and_marks_the_asker() {
    let fixture = Fixture::new();
    fixture.state.seen("192.168.1.20".parse().unwrap());
    let text = info(&fixture, "?load=1", &[]);
    let phone = "{\"address\":\"192.168.1.20\",\"name\":null,\"received\":0,\"sent\":0,\"you\":false}";
    assert!(text.contains("\"peers\":[") && text.contains(phone), "{text}");
    assert!(text.contains("\"address\":\"127.0.0.1\"") && text.contains("\"you\":true"), "{text}");
    assert!(!info(&fixture, "", &[]).contains("\"peers\""));
}

#[test]
fn transfers_tell_running_waiting_and_stopping_work_apart() {
    let fixture = Fixture::new();
    let _slot = fixture.state.begin_queued("Harbor Lights 3D.cia", 1 << 20);
    let _behind = fixture.state.queue(Job::new(Kind::TitleScan, Subject::None), Reach::Anywhere);
    let _copy = fixture.state.begin(Job::new(Kind::Copy, Subject::None), 0, Reach::Anywhere);
    let gone = fixture.state.begin(Job::new(Kind::Delete, Subject::None), 0, Reach::Anywhere);
    gone.transfer.cancel();
    let listed = fixture.call("GET", "/:api/transfers", &[], b"");
    let text = listed.text();
    for row in [
        "\"kind\":\"queued\",\"job\":\"queued\",\"phase\":\"waiting\"",
        "\"job\":\"title_scan\",\"phase\":\"waiting\"",
        "\"job\":\"copy\",\"phase\":\"running\"",
        "\"job\":\"delete\",\"phase\":\"stopping\"",
    ] {
        assert!(text.contains(row), "{row} in {text}");
    }
}

#[test]
fn transfers_carry_the_shared_time_left_and_stall_state() {
    let fixture = Fixture::new();
    let copy = fixture.state.begin(Job::new(Kind::Copy, Subject::None), 1000, Reach::Anywhere);
    copy.transfer.add_done(250);
    // The estimate grows with time: asked until it stood still.
    let (left, text) = wait_some(
        || {
            copy.transfer.add_done(1);
            let left = copy.transfer.time_left();
            let text = fixture.call("GET", "/:api/transfers", &[], b"").text().to_string();
            (left.seconds.is_some() && copy.transfer.time_left() == left).then_some((left, text))
        },
        "an estimate",
    );
    let steps = format!("\"step\":null,\"share\":{},\"asking\":false", copy.transfer.share().unwrap());
    let told = format!("\"eta\":{},\"eta_stalled\":{},{steps}", left.seconds.unwrap(), left.is_stalled);
    assert!(text.contains(&told), "{told} in {text}");
}

#[test]
fn rows_say_whether_their_numbers_are_bytes() {
    let fixture = Fixture::new();
    let copy = fixture.state.begin(Job::new(Kind::Copy, Subject::None), 4096, Reach::Anywhere);
    let delete = fixture.state.begin(Job::new(Kind::Delete, Subject::None), 3, Reach::Anywhere);
    delete.transfer.set_counts_items(true);
    let text = fixture.call("GET", "/:api/transfers", &[], b"").text().to_string();
    assert!(text.contains("\"job\":\"copy\",\"phase\":\"running\"") && text.contains("\"bytes\":true"), "{text}");
    assert!(text.contains("\"bytes\":false"), "{text}");
    drop((copy, delete));
}

#[test]
fn a_finished_job_row_carries_its_size_only_when_it_moved_bytes() {
    let fixture = Fixture::new();
    let copy = fixture.state.begin(Job::new(Kind::Copy, Subject::Path("/a.bin".into())), 4096, Reach::Anywhere);
    copy.transfer.add_done(4096);
    copy.end(JobEnd::Done);
    let delete = fixture.state.begin(Job::new(Kind::Delete, Subject::Path("/b".into())), 3, Reach::Anywhere);
    delete.transfer.set_counts_items(true);
    delete.end(JobEnd::Done);
    let text = fixture.call("GET", "/:api/recent", &[], b"").text().to_string();
    assert!(text.contains("\"name\":\"/a.bin\",\"undo\":null,\"size\":4096"), "{text}");
    assert!(text.contains("\"name\":\"/b\",\"undo\":null,\"size\":null"), "{text}");
}

#[test]
fn a_failed_check_row_says_who_answered_with_which_status() {
    let recent = |status: u32| {
        let fixture = Fixture::new();
        let check = |which: Check, host: Option<&str>| {
            let job = fixture.state.begin(Job::new(Kind::Check, Subject::Check(which)), 0, Reach::Anywhere);
            job.end(JobEnd::Failed(Fault::answered(host, status)));
        };
        check(Check::List, Some("GitHub"));
        check(Check::App, None);
        fixture.call("GET", "/:api/recent", &[], b"").text().to_string()
    };
    // A gone page is not retried; others may be.
    for (status, code, fix) in
        [(404, "site_missing", "Report it if it lasts"), (503, "site_answered", "Try again later")]
    {
        let text = recent(status);
        for who in ["GitHub", "Site"] {
            let message = format!("{who} answered an error ({status})");
            let row = format!(
                "\"ok\":false,\"message\":\"{message}\",\"code\":\"{code}\",\"error\":\"{message}\",\"fix\":\"{fix}\""
            );
            assert!(text.contains(&row), "{row} in {text}");
        }
        assert!(!text.contains("\"detail\""), "{text}");
    }
}

#[test]
fn downloads_and_transfer_flags_follow_signed_in_access() {
    let locked = Fixture::configured(&Settings::default(), HostSystem::default(), None);
    assert_eq!(locked.call("GET", "/:api/downloads", &[], b"").status, 401);
    let fixture = Fixture::new();
    let kept = Unfinished {
        id: "A1B2C3D4E5F60718293A4B5C6D7E8F90".into(),
        link: "http://192.168.1.20/dl/Harbor%20Lights.cia".into(),
        name: "Harbor Lights.cia".into(),
        held: 4 << 20,
        total: 16 << 20,
        size: (4 << 20) + 144,
        full: Some("http://192.168.1.20/dl/Harbor%20Lights.cia".into()),
    };
    fixture.state.list_unfinished(kept);
    let listed = fixture.call("GET", "/:api/downloads", &[], b"");
    assert_eq!(listed.status, 200);
    let expected = "[{\"id\":\"A1B2C3D4E5F60718293A4B5C6D7E8F90\",\"name\":\"Harbor Lights.cia\",\
        \"link\":\"http://192.168.1.20/dl/Harbor%20Lights.cia\",\"held\":4194304,\"total\":16777216,\
        \"size\":4194448,\"resumable\":true}]";
    assert_eq!(listed.text(), expected);
    let active = fixture.state.begin_resumed("Harbor Lights.cia", 16 << 20, 4 << 20);
    active.transfer.set_reconnecting(true);
    let rows = fixture.call("GET", "/:api/transfers", &[], b"").text().to_string();
    assert!(rows.contains("\"reconnecting\":true,\"downloading\":true"), "{rows}");
    active.transfer.set_reconnecting(false);
    active.transfer.mark_part(false);
    let rows = fixture.call("GET", "/:api/transfers", &[], b"").text().to_string();
    assert!(rows.contains("\"reconnecting\":false,\"downloading\":false"), "{rows}");
}
