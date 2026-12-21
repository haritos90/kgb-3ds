//! Spellings of this console, and which check stops each.

use super::*;
use crate::lock::LockExt;

const BONJOUR: &str = "kgb.local";
const CONSOLE: Option<Failure> = Some(Failure::LinkToConsole);
const CREDENTIALS: Option<Failure> = Some(Failure::LinkCredentials);
const INVALID: Option<Failure> = Some(Failure::LinkInvalid);

/// Each form, and what the check before queueing says.
const SPELLINGS: [(&str, Option<Failure>); 48] = [
    ("http://127.0.0.1/a", CONSOLE),
    ("HTTP://127.0.0.1/a", CONSOLE),
    ("http://127.8.9.10/a", CONSOLE),
    ("http://LOCALHOST/a", CONSOLE),
    ("http://a.localhost/a", CONSOLE),
    ("http://0.0.0.0/a", CONSOLE),
    ("http://192.168.1.30/a", CONSOLE),
    ("http://127.0.0.1:+80/a", CONSOLE),
    ("http://127.0.0.1#@files.example.com/a", CONSOLE),
    ("127.0.0.1/a", CONSOLE),
    ("http://127.0.0.1./a", CONSOLE),
    ("http://localhost./a", CONSOLE),
    ("http://LocalHost.:8080/a", CONSOLE),
    ("http://0.0.0.0./a", CONSOLE),
    ("http://0.1.2.3/a", CONSOLE),
    ("http://255.255.255.255/a", CONSOLE),
    ("http://192.168.1.30./a", CONSOLE),
    ("http://kgb.local/a", CONSOLE),
    ("http://KGB.local./a", CONSOLE),
    ("http://[::1]/a", INVALID),
    ("http://[::ffff:127.0.0.1]/a", INVALID),
    ("http://[::ffff:7f00:1]/a", INVALID),
    ("http://127.0.0.1:0/a", INVALID),
    ("http://127.0.0.1:65536/a", INVALID),
    ("http://user:pin@127.0.0.1/a", CREDENTIALS),
    ("http://%31%32%37.0.0.1/a", INVALID),
    ("http://127.0.0.1%2F/a", INVALID),
    ("http://127.0.0.1\u{0}/a", INVALID),
    ("//127.0.0.1/a", INVALID),
    ("http://127.1/a", INVALID),
    ("http://2130706433/a", INVALID),
    ("http://0x7f000001/a", INVALID),
    ("http://0x7f.0.0.1/a", INVALID),
    ("http://127.0.0.0x1/a", INVALID),
    ("http://0177.0.0.1/a", INVALID),
    ("http://127.000.000.001/a", INVALID),
    ("http://0/a", INVALID),
    ("http://3232235806/a", INVALID),
    ("http://1.2.3.4.5/a", INVALID),
    ("http://./a", INVALID),
    ("http://example.com../a", INVALID),
    // Left to the client's check after the lookup.
    ("http://kgb/a", None),
    ("http://127.0.0.1.nip.io/a", None),
    ("http://kgb-2.local/a", None),
    ("http://files.example.com./a", None),
    ("http://192.168.1.31/a", None),
    ("http://1.2.3.4/a", None),
    ("http://files.example.com/a%0D%0AHost:%20x", None),
];

#[test]
fn every_spelling_of_this_console_meets_its_check() {
    let own = Own { ip: OWN.parse().ok(), name: Some(BONJOUR.into()) };
    for (link, wanted) in SPELLINGS {
        let verdicts = check(link, &own).unwrap();
        assert_eq!(verdicts.len(), 1, "{link:?}");
        assert_eq!(verdicts[0].refused.as_ref().map(|fault| fault.failure), wanted, "{link:?}");
    }
    let split = check("http://files.example.com/a\r\nHost: 127.0.0.1", &own).unwrap();
    let refused: Vec<Option<Failure>> =
        split.iter().map(|verdict| verdict.refused.as_ref().map(|fault| fault.failure)).collect();
    assert_eq!(refused, [None, INVALID], "a line break ends a link");
    let encoded = Address::parse("http://files.example.com/a%0D%0AHost:%20x").unwrap();
    assert!(
        encoded.request("agent", None).starts_with("GET /a%0D%0AHost:%20x HTTP/1.1\r\nHost: files.example.com\r\n")
    );
}

#[test]
fn a_redirect_to_this_console_ends_its_link_by_any_spelling() {
    let rig = rig("spellings");
    *rig.installer.bonjour().locked() = Some(BONJOUR.into());
    let hops = [
        ("short", "http://127.1:8080/x.cia", INVALID),
        ("bonjour", "http://kgb.local/x.cia", CONSOLE),
        ("zero", "http://0.1.2.3/x.cia", CONSOLE),
        ("broadcast", "http://255.255.255.255/x.cia", CONSOLE),
        ("dotted", "http://localhost./x.cia", CONSOLE),
    ];
    for (name, location, _) in hops {
        rig.serve(&format!("{SITE}/{name}"), Site::Moved(location.into()));
    }
    let links: Vec<String> = hops.iter().map(|(name, ..)| format!("{SITE}/{name}")).collect();
    rig.send(&links.join("\n"));
    for (name, location, wanted) in hops {
        let ended = rig.ended(name).failure;
        assert_eq!(ended.as_ref().map(|fault| fault.failure), wanted, "{name}");
        assert_eq!(ended.and_then(|fault| fault.detail).as_deref(), Some(location), "{name}");
    }
    assert_eq!(rig.system.sites.asked(), links, "no hop to the console is asked");
}
