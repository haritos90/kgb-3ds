//! Signed-in clients get every worker and every waiting place.

use server::config::{AppPassword, Settings};
use server::host::HostSystem;

use crate::fixture::{Client, Fixture, base64, wait_until};

const LETTERS: &str = "kmtprvxehwqabzcn";
const WORKERS: usize = 6;
const MAX_WAITING: usize = 8;

fn console() -> Fixture {
    let settings =
        Settings { has_app_password: true, app_password: AppPassword::parse(LETTERS), ..Settings::default() };
    Fixture::configured(&settings, HostSystem::default(), None)
}

/// Uploads on every worker at once, then a full queue.
fn fills_the_server(fixture: &Fixture, signed: &str) {
    let send = |request: String| {
        let mut client = fixture.connect();
        client.send(request.as_bytes());
        client
    };
    let upload = |n: usize| {
        send(format!("PUT /f{n} HTTP/1.1\r\nHost: x\r\n{signed}\r\nConnection: close\r\nContent-Length: 2\r\n\r\nx"))
    };
    let mut uploads: Vec<Client> = (0..WORKERS).map(upload).collect();
    wait_until(|| fixture.state.transfers().len() == WORKERS);
    let ask = |_| send(format!("GET /:api/info HTTP/1.1\r\nHost: x\r\n{signed}\r\nConnection: close\r\n\r\n"));
    let mut waiting: Vec<Client> = (0..MAX_WAITING).map(ask).collect();
    wait_until(|| fixture.state.connections() as usize == WORKERS + MAX_WAITING);
    for client in &mut uploads {
        client.send(b"y");
        assert_eq!(client.response(false).status, 201);
    }
    waiting.iter_mut().for_each(|client| assert_eq!(client.response(false).status, 200));
}

#[test]
fn a_signed_in_browser_gets_every_worker() {
    let fixture = console();
    let form = [("Content-Type", "application/x-www-form-urlencoded")];
    let signed = fixture.call("POST", "/", &form, b"pin=123456");
    let cookie = signed.headers["set-cookie"].split(';').next().unwrap();
    fills_the_server(&fixture, &format!("Cookie: {cookie}\r\nX-Requested-With: x"));
}

#[test]
fn a_mounted_webdav_folder_gets_every_worker() {
    let fixture = console();
    let password = format!("Basic {}", base64(format!("x:{LETTERS}").as_bytes()));
    assert_eq!(fixture.call("PROPFIND", "/", &[("Depth", "0")], b"").status, 401);
    let listed = fixture.call("PROPFIND", "/", &[("Depth", "0"), ("Authorization", &password)], b"");
    assert_eq!(listed.status, 207);
    fills_the_server(&fixture, &format!("Authorization: {password}"));
}

#[test]
fn an_upload_with_several_connections_gets_every_worker_from_its_first_request() {
    let fixture = console();
    fills_the_server(&fixture, &format!("Authorization: Basic {}", base64(format!("x:{LETTERS}").as_bytes())));
    // A PIN typed into a program does as well.
    let fixture = console();
    fills_the_server(&fixture, "Authorization: Basic dXNlcjoxMjM0NTY=");
}
