//! What an opened app's scripts would touch of another's.

use super::clash::Clashing;
use super::standing::{Clash, Console};
use super::standings::{release, run};
use super::*;
use crate::homebrew::Release;
use crate::storage::STORE_FILE;
use crate::store::note::{Noted, Placed};
use crate::store::unistore::tests::download;

/// An app called `Copy` with a script of `steps` each.
fn scripted(scripts: &[&str]) -> String {
    let scripts: Vec<String> = scripts.iter().enumerate().map(|(at, steps)| format!(r#""{at}":[{steps}]"#)).collect();
    format!(r#"{{"info":{{"title":"Copy"}},{}}}"#, scripts.join(","))
}

pub(super) fn fill(to: &str) -> String {
    format!(r#"{{"type":"extractFile","file":"/a.zip","input":"x","output":"{to}"}}"#)
}

pub(super) fn delete(path: &str) -> String {
    format!(r#"{{"type":"deleteFile","file":"{path}"}}"#)
}

pub(super) fn shift(from: &str, to: &str) -> String {
    format!(r#"{{"type":"move","old":"{from}","new":"{to}"}}"#)
}

fn remove(folder: &str) -> String {
    format!(r#"{{"type":"rmdir","directory":"{folder}"}}"#)
}

fn opened(shop: &Shop, entry: &str) -> Opened {
    shop.serve(LINK, &store(5, &[entry]));
    let id = StoreId::of(LINK);
    if shop.added(LINK).is_err() {
        shop.remove(id).unwrap();
        shop.added(LINK).unwrap();
    }
    shop.sources.open(id, &shop.sources.catalogue(id).unwrap(), 0).unwrap()
}

fn console<'a>(shop: &'a Shop, notes: &'a Noted, signed: &'a [Release]) -> Console<'a> {
    Console { fs: shop.rig.fs.as_ref(), here: &shop.here, notes, signed }
}

fn signed() -> [Release; 4] {
    [
        release("Paddle", &[0xF_A001], &["%3DSX%/Paddle/Paddle.3dsx"]),
        release("Relay", &[], &["/relay.nds"]),
        release("Folder", &[], &["/Folder/"]),
        release("Plugin", &[], &["/luma/plugins/0004000000FA0100/a.3gx"]),
    ]
}

#[test]
fn a_script_that_touches_a_signed_app_is_marked_whatever_the_entry_says() {
    let (shop, noted, signed) = (shop("clash-signed"), Noted::default(), signed());
    let found = |steps: &str| {
        let opened = opened(&shop, &scripted(&[steps]));
        assert!(opened.app.details.scripts[0].plan.is_ok(), "{steps}: {:?}", opened.app.details.scripts[0].plan);
        opened.clash(&console(&shop, &noted, &signed)).map(|clash| (clash.app, clash.by, clash.origin))
    };
    let by = |app: &str, by: Clash| Some((app.to_string(), by, Origin::Table));
    let cases = [
        (download("/RELAY.nds"), by("Relay", Clash::File)),
        (delete("/relay.nds"), by("Relay", Clash::File)),
        (shift("/relay.nds", "/x"), by("Relay", Clash::File)),
        (shift("/x", "/relay.nds"), by("Relay", Clash::File)),
        (fill("%3DSX%/Paddle/Paddle.3dsx"), by("Paddle", Clash::File)),
        (fill("/3ds/paddle/"), by("Paddle", Clash::File)),
        (remove("/3ds/Paddle"), by("Paddle", Clash::File)),
        (shift("/3ds/Paddle", "/3ds/x"), by("Paddle", Clash::File)),
        (download("/Folder/deep/a.bin"), by("Folder", Clash::File)),
        (download("/luma/titles/000400000FA00100/code.ips"), by("Paddle", Clash::Title)),
        (remove("/luma/plugins/0004000000FA0100"), by("Plugin", Clash::File)),
        // Folders that everyone fills are nobody's.
        (fill("/3ds"), None),
        (fill("/"), None),
        (fill("/luma/plugins/"), None),
        (download("/Folder2/a.bin"), None),
        (download("/luma/titles/000400000FA00200/code.ips"), None),
        (download("/skins/titles/000400000FA00100/code.ips"), None),
        // What a script fetches and deletes was never there.
        ([download("/relay.nds"), delete("/relay.nds")].join(","), None),
    ];
    for (steps, wanted) in cases {
        assert_eq!(found(&steps), wanted, "{steps}");
    }
}

#[test]
fn a_script_that_touches_what_another_store_placed_is_marked() {
    let (shop, other) = (shop("clash-noted"), StoreId::of("https://store.example.org/b").origin());
    let mut placed = Placed::default();
    placed.add_title(0x0004_0000_0FA0_0100);
    placed.add_file("/skins/leaf.png", false, crate::store::tests::look(shop.rig.fs.as_ref(), "/skins/leaf.png"));
    let by = |by: Clash, origin: &Origin| {
        let path = if by == Clash::File { "/skins/leaf.png" } else { "" };
        Some(Clashing { by, origin: origin.clone(), app: "Lamp".into(), path: path.into() })
    };
    let own = StoreId::of(LINK).origin();
    let file = opened(&shop, &scripted(&[&download("/Skins/leaf.png")]));
    let patch = opened(&shop, &scripted(&[&download("/luma/titles/000400000FA00100/code.ips")]));
    let titled = opened(&shop, r#"{"info":{"title":"Copy","title_ids":[1024001]}}"#);
    for (origin, is_unfinished) in [(&other, false), (&other, true), (&Origin::Table, false), (&own, false)] {
        let run = Installed { is_unfinished, ..run(origin.clone(), "Lamp", "v1", "2026-05-01", placed.clone()) };
        let (unfinished, installed) = vec![run].into_iter().partition(|run| run.is_unfinished);
        let noted = Noted { installed, unfinished };
        let console = console(&shop, &noted, &[]);
        let is_other = *origin != own;
        assert_eq!(file.clash(&console), by(Clash::File, origin).filter(|_| is_other));
        assert_eq!(patch.clash(&console), by(Clash::Title, origin).filter(|_| is_other));
        assert_eq!(titled.clash(&console), by(Clash::Title, origin).filter(|_| is_other));
    }
}

#[test]
fn each_script_is_marked_by_itself_and_a_name_marks_all() {
    let (shop, noted, signed) = (shop("clash-each"), Noted::default(), signed());
    let text = scripted(&[&download("/x"), &download("/relay.nds"), &download("/3ds/paddle/paddle.3dsx")]);
    let app = opened(&shop, &text);
    let console = console(&shop, &noted, &signed);
    let names = |app: &Opened| {
        (0..4).map(|at| app.script_clash(at, &console).map(|clash| (clash.app, clash.by))).collect::<Vec<_>>()
    };
    let by = |app: &str, by: Clash| Some((app.to_string(), by));
    assert_eq!(names(&app), [None, by("Relay", Clash::File), by("Paddle", Clash::File), None]);
    assert_eq!(app.clash(&console).unwrap().app, "Paddle", "the first of the signed table");
    let named = opened(&shop, &text.replace("Copy", "RE\u{200d}LAY"));
    let relay = by("Relay", Clash::Name);
    assert_eq!(names(&named), [relay.clone(), relay, by("Paddle", Clash::File), None]);
    assert_eq!(named.clash(&console).unwrap().by, Clash::Name, "the whole app by its name first");
}

#[test]
fn what_an_app_shares_with_its_twin_hides_no_other_app() {
    let (shop, signed) = (shop("clash-twin"), signed());
    let other = StoreId::of("https://store.example.org/b").origin();
    let steps = |paths: &[&str]| paths.iter().map(|path| download(path)).collect::<Vec<_>>().join(",");
    let placed = |path: &str| {
        let mut placed = Placed::default();
        placed.add_file(path, false, crate::store::tests::look(shop.rig.fs.as_ref(), path));
        placed
    };
    let installed = vec![
        run(Origin::Table, "Paddle", "v1", "2026-05-01", placed("/skins/leaf.png")),
        run(other, "Lamp", "v1", "2026-05-01", placed("/skins/lamp.png")),
    ];
    let noted = Noted { installed, unfinished: Vec::new() };
    let console = console(&shop, &noted, &signed);
    let paddles = "/3ds/Paddle/Paddle.3dsx";
    let scripts = [steps(&[paddles, "/relay.nds"]), steps(&["/skins/leaf.png", "/skins/lamp.png"]), steps(&[paddles])];
    let text = scripted(&scripts.each_ref().map(String::as_str));
    // One copies Paddle's name, the other its title ID.
    for (info, by) in [(r#""title":"Paddle""#, Clash::Name), (r#""title":"Oar","title_ids":[1024001]"#, Clash::Title)] {
        let app = opened(&shop, &text.replace(r#""title":"Copy""#, info));
        let found: Vec<_> =
            (0..3).map(|at| app.script_clash(at, &console).map(|clash| (clash.app, clash.by))).collect();
        let wanted = [("Relay", Clash::File), ("Lamp", Clash::File), ("Paddle", by)];
        assert_eq!(found, wanted.map(|(app, by)| Some((app.to_string(), by))), "{info}");
    }
}

#[test]
fn files_too_many_to_note_are_marked_by_their_folder() {
    let shop = shop("clash-unlisted");
    let app = opened(&shop, &scripted(&[&download("/Lamp/deep/a.bin")]));
    for (unlisted, by) in [(0, None), (3, Some(Clash::File))] {
        let text = format!("run\t@b\tLamp\ta\tv1\t2026-05-01\t1\n/\t/lamp\n#\t{unlisted}\n");
        shop.rig.put(&STORE_FILE[1..], &text);
        let noted = shop.rig.store.noted().unwrap();
        assert_eq!(noted.installed.len(), 1);
        assert_eq!(app.clash(&console(&shop, &noted, &[])).map(|clash| clash.by), by, "{unlisted}");
    }
}

#[test]
fn a_folder_named_like_a_package_hides_no_app_inside() {
    let (shop, inside) = (shop("clash-package"), "/3ds/lamp.cia/lamp.3dsx");
    let package = |kind: &str| format!(r#"{{"type":"{kind}","file":"/3ds/lamp.cia"}}"#);
    let steps = [fill("/3ds/lamp.cia"), package("installCia"), delete("/3ds/lamp.cia")].join(",");
    let app = opened(&shop, &scripted(&[&steps]));
    let signed = [release("Lamp", &[], &[inside])];
    let noted = Noted::default();
    let found = || app.script_clash(0, &console(&shop, &noted, &signed)).map(|clash| (clash.app, clash.by));
    assert_eq!(found(), None);
    shop.rig.put(&inside[1..], "mine");
    assert_eq!(found(), Some(("Lamp".into(), Clash::File)));
}
