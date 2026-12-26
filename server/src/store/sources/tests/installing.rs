//! Apps of added stores, installed and removed by the engine.

use super::order::hosts;
use super::*;
use crate::archive::members::tests::zip;
use crate::store::Agreed;
use crate::store::removal::Removal;
use crate::store::script::Step;
use crate::store::tests::{answer, order, question};

const ARCHIVE: &str = "https://files.example.org/a.zip";

/// Puts `members` where `entry`'s script fetches them.
fn publish(shop: &Shop, members: &[(&str, &[u8])]) {
    let bytes = zip(members);
    let length = Some(bytes.len() as u64);
    shop.rig.system.sites.serve(ARCHIVE, Site::Body { bytes, length });
}

/// What installs the script of `opened` at `at`.
fn ordered(opened: &Opened, at: usize) -> Result<Order> {
    let (release, script) = (&opened.app.release, &opened.app.details.scripts[at]);
    Ok(Order {
        origin: opened.store.origin(),
        app: release.name.clone(),
        script: script.name.clone(),
        version: release.version.clone(),
        released: release.released.clone(),
        plan: script.plan.clone()?,
        named: Vec::new(),
        gone: Vec::new(),
        ids: Vec::new(),
        called: Vec::new(),
        titles: Vec::new(),
        installed: String::new(),
        agreed: Agreed::default(),
        is_step_back: false,
    })
}

/// Installs the first script of the app in `row`.
fn install(shop: &Shop, id: StoreId, row: usize) -> Result<()> {
    let catalogue = shop.sources.catalogue(id).unwrap();
    let opened = shop.sources.open(id, &catalogue, row).unwrap();
    let follow = shop.sources.install(&shop.rig.store, ordered(&opened, 0)?, None)?;
    shop.rig.end(&follow)
}

/// Removes `origin`'s app `app`, and names what went.
fn remove(shop: &Shop, origin: &Origin, app: &str) -> Vec<String> {
    let rig = &shop.rig;
    let removal =
        Removal::noted(rig.fs.as_ref(), rig.system.as_ref(), &rig.store.noted().unwrap(), origin, app).unwrap();
    rig.store.remove(&removal, Reach::Anywhere, false).unwrap();
    removal.files.into_iter().map(|file| file.path).collect()
}

#[test]
fn an_app_installs_is_noted_and_is_removed() {
    let (shop, id) = stocked("install", &[&entry("Paper")]);
    publish(&shop, &[("paper.png", b"1"), ("more/paper.txt", b"2")]);
    install(&shop, id, 0).unwrap();
    assert_eq!(shop.rig.card(), ["skins/more/paper.txt=2", "skins/paper.png=1"]);
    let [run] = &shop.noted()[..] else { panic!("{:?}", shop.noted()) };
    assert_eq!((&run.origin, run.app.as_str()), (&id.origin(), "Paper"));
    assert_eq!((run.script.as_str(), run.version.as_str(), run.released.as_str()), ("Paper.zip", "v1.0", "2026-05-01"));
    // The store goes, the note of its app stays.
    shop.remove(id).unwrap();
    assert_eq!(remove(&shop, &id.origin(), "Paper"), ["/skins/more/paper.txt", "/skins/paper.png"]);
    assert_eq!((shop.rig.card(), shop.noted()), (Vec::<String>::new(), Vec::new()));
}

#[test]
fn a_removed_stores_waiting_scripts_never_run() {
    let (shop, id) = stocked("removed-queue", &[&entry("Paper")]);
    let other = "https://store.example.org/other.unistore";
    shop.serve(other, &store(1, &[&entry("Paper").replace("/skins/", "/other/")]));
    let second = shop.added(other).unwrap();
    publish(&shop, &[("paper.png", b"1")]);
    let open = |id: StoreId| shop.sources.open(id, &shop.sources.catalogue(id).unwrap(), 0).unwrap();
    let (gone, stays) = (open(id), open(second));
    let install = |opened: &Opened| shop.sources.install(&shop.rig.store, ordered(opened, 0).unwrap(), None);
    let ask: [(&str, &[&str]); 1] = [("promptMessage", &["message", "Go on?", "count", "0"])];
    let first = shop.rig.start(order("First", "a", &ask));
    question(&first);
    let waiting = [install(&gone).unwrap(), install(&stays).unwrap()];
    shop.remove(id).unwrap();
    // A page left open orders nothing more, and queues nothing.
    assert_eq!(install(&gone).err().unwrap().failure, Failure::FileChanged);
    assert_eq!(shop.rig.store.runs().len(), 3);
    answer(&first, true);
    shop.rig.end(&first).unwrap();
    assert_eq!(shop.rig.end(&waiting[0]), Err(Fault::cancelled()));
    shop.rig.end(&waiting[1]).unwrap();
    assert_eq!(shop.rig.card(), ["other/paper.png=1"]);
}

#[test]
fn a_script_under_way_outlives_its_store() {
    let ask = r#"{"info":{"title":"Asks"},"a":[{"type":"promptMessage","message":"Go on?","count":0},
        {"type":"mkdir","directory":"/made"}]}"#;
    let (shop, id) = stocked("removed-running", &[ask]);
    let opened = shop.sources.open(id, &shop.sources.catalogue(id).unwrap(), 0).unwrap();
    let follow = shop.sources.install(&shop.rig.store, ordered(&opened, 0).unwrap(), None).unwrap();
    question(&follow);
    shop.remove(id).unwrap();
    answer(&follow, true);
    shop.rig.end(&follow).unwrap();
    assert_eq!(shop.rig.card(), ["made/"]);
}

#[test]
fn apps_of_one_name_keep_notes_of_their_own() {
    let (shop, id) = stocked("same-name", &[&entry("Paper")]);
    let other = "https://store.example.org/other.unistore";
    shop.serve(other, &store(1, &[&entry("Paper").replace("/skins/", "/other/")]));
    let second = shop.added(other).unwrap();
    publish(&shop, &[("paper.png", b"1")]);
    install(&shop, id, 0).unwrap();
    install(&shop, second, 0).unwrap();
    let steps: [(&str, &[&str]); 2] =
        [("downloadFile", &["file", ARCHIVE, "output", "/a.zip"]), ("move", &["old", "/a.zip", "new", "/signed.zip"])];
    shop.rig.end(&shop.rig.start(order("Paper", "Paper.zip", &steps))).unwrap();
    let noted = || shop.noted().into_iter().map(|run| (run.origin, run.app)).collect::<Vec<_>>();
    let paper = |origin: Origin| (origin, "Paper".to_string());
    assert_eq!(noted(), [paper(Origin::Table), paper(second.origin()), paper(id.origin())]);
    assert_eq!(remove(&shop, &Origin::Table, "Paper"), ["/signed.zip"]);
    assert_eq!(remove(&shop, &second.origin(), "Paper"), ["/other/paper.png"]);
    assert_eq!((shop.rig.card(), noted()), (vec!["skins/paper.png=1".into()], vec![paper(id.origin())]));
}

#[test]
fn a_step_names_the_hosts_it_loads_from() {
    let from = |link: &str| Step::Download { link: link.into(), to: "/a".into() };
    assert_eq!(hosts(&from("https://Files.example.org:8443/a")), ["files.example.org"]);
    let entry = r#"{"info":{"title":"Relay"},"a":[
        {"type":"downloadRelease","repo":"oakes/relay","file":"a","output":"/b"},{"type":"deleteFile","file":"/a"}]}"#;
    let (shop, id) = stocked("hosts", &[entry]);
    let opened = shop.sources.open(id, &shop.sources.catalogue(id).unwrap(), 0).unwrap();
    let plan = opened.app.details.scripts[0].plan.clone().unwrap();
    let named: Vec<_> = plan.steps.iter().map(hosts).collect();
    assert_eq!(named, [vec!["api.github.com".to_string(), "github.com".into()], Vec::new()]);
}

#[test]
fn a_start_up_path_is_refused_as_the_app_opens() {
    let step = r#"{"type":"downloadFile","file":"https://files.example.org/boot.firm","output":"/boot.firm"}"#;
    let (shop, id) = stocked("guarded", &[&format!(r#"{{"info":{{"title":"Boot"}},"a":[{step}]}}"#)]);
    let opened = shop.sources.open(id, &shop.sources.catalogue(id).unwrap(), 0).unwrap();
    let refused = Fault { failure: Failure::ScriptUnsigned, detail: Some("/boot.firm".into()) };
    assert_eq!(opened.app.details.scripts[0].plan, Err(refused));
}

#[test]
fn an_archive_with_a_start_up_file_lands_nothing() {
    let (shop, id) = stocked("guarded-member", &[&entry("Paper").replace("/skins/", "/")]);
    publish(&shop, &[("paper.png", b"1"), ("boot.firm", b"2")]);
    assert_eq!(install(&shop, id, 0).unwrap_err().failure, Failure::ScriptUnsigned);
    assert_eq!((shop.rig.card(), shop.noted()), (Vec::<String>::new(), Vec::new()));
}

#[test]
fn a_run_shows_the_name_its_store_gives() {
    let (shop, id) = stocked("shown-name", &[&entry("Paper")]);
    publish(&shop, &[("paper.png", b"1")]);
    let opened = shop.sources.open(id, &shop.sources.catalogue(id).unwrap(), 0).unwrap();
    let follow = shop.sources.install(&shop.rig.store, ordered(&opened, 0).unwrap(), None).unwrap();
    shop.rig.end(&follow).unwrap();
    assert_eq!((&follow.origin, follow.app.as_str()), (&id.origin(), "Paper"));
    let name = |row: Finished| if let Finished::Install(row) = row { Some(row.name) } else { None };
    let shown: Vec<String> = shop.rig.state.finished().into_iter().filter_map(name).collect();
    assert_eq!(shown, ["Paper"]);
}
