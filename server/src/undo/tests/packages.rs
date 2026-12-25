//! A package's room, whichever way its files are made.

use super::room::{bring, failure, free, left, small};
use super::*;
use crate::host::Making;
use crate::platform::{INSTALL_BLOCK, InstallSink};
use crate::state::{Transfer, Versions};

/// A stand-in for the title manager on `card`.
struct Contents {
    card: Arc<Card>,
    name: String,
    sizes: Vec<u64>,
    making: Making,
    at: u64,
}

impl InstallSink for Contents {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        let end = self.at + buffer.len() as u64;
        let mut begin = 0;
        for (at, size) in self.sizes.iter().enumerate() {
            let held = match self.making {
                Making::AllAtOnce => *size,
                _ if end <= begin => 0,
                Making::Whole => *size,
                Making::Grows => (end - begin).min(*size),
            };
            let path = format!("{}-{at}", self.name);
            let before = self.card.stat(&path).map_or(0, |found| found.size);
            if held > before {
                if self.card.whole(held) - self.card.whole(before) > free(&self.card) {
                    return Err(io::ErrorKind::StorageFull.into());
                }
                self.card.sized(&path, held);
            }
            begin += size;
        }
        self.at = end;
        Ok(())
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        Ok(())
    }

    fn cancel(self: Box<Self>) {}
}

/// A running install of files with these sizes.
pub(super) struct Package {
    pub sink: Box<dyn InstallSink>,
    pub transfer: Arc<Transfer>,
}

impl Package {
    /// One that replaces a title.
    pub fn begin(
        card: &Arc<Card>,
        state: &Arc<State>,
        name: &str,
        sizes: &[u64],
        making: Making,
    ) -> io::Result<Package> {
        Package::begin_as((card, state), name, sizes, making, (Takes::Now, true))
    }

    fn begin_as(
        (card, state): (&Arc<Card>, &Arc<State>),
        name: &str,
        sizes: &[u64],
        making: Making,
        (takes, is_replacing): (Takes, bool),
    ) -> io::Result<Package> {
        let total = sizes.iter().sum();
        let transfer = state.begin_install(None, "a.cia", total, Versions::default()).transfer.clone();
        let shared = card.clone() as Arc<dyn Fs>;
        let needed = sizes.iter().map(|size| card.whole(*size)).sum();
        let room = Room::package(&shared, state, needed, takes, &transfer)?;
        let contents = Contents { card: card.clone(), name: name.into(), sizes: sizes.into(), making, at: 0 };
        Ok(Package { sink: room.installing(Box::new(contents), is_replacing), transfer })
    }

    /// Writes `bytes` more, as the pump does.
    pub fn bring(&mut self, bytes: u64) -> io::Result<()> {
        let block = vec![0; INSTALL_BLOCK];
        let mut left = usize::try_from(bytes).unwrap();
        while left > 0 {
            let now = left.min(block.len());
            self.sink.write(&block[..now])?;
            self.transfer.add(now);
            left -= now;
        }
        Ok(())
    }
}

#[test]
fn a_package_has_all_its_room_before_it_begins() {
    for making in Making::ALL {
        let (card, state) = small(&format!("package-{making:?}"), 60 * MB, 4, 10 * MB);
        let card = Arc::new(card);
        let mut package = Package::begin(&card, &state, "/new", &[15 * MB, 20 * MB, 10 * MB], making).unwrap();
        // 20 MB were free: three entries go, and none later.
        assert_eq!(left(&card, &state), 1, "{making:?}");
        package.bring(45 * MB).unwrap();
        package.sink.finish().unwrap();
        assert_eq!((left(&card, &state), free(&card) < 6 * MB), (1, true), "{making:?}");
    }
}

#[test]
fn a_package_too_big_for_the_card_costs_nothing() {
    let (card, state) = small("package-big", 60 * MB, 3, 10 * MB);
    let card = Arc::new(card);
    assert_eq!(failure(Package::begin(&card, &state, "/new", &[61 * MB], Making::Whole)), Failure::StorageFull);
    assert_eq!(left(&card, &state), 3);
    assert_eq!(spare(&*card, &state).unwrap(), free(&card), "it counts on nothing");
}

#[test]
fn a_package_still_asking_stops_no_running_job() {
    let (card, state) = small("package-asking", 40 * MB, 3, 10 * MB);
    let upload = Room::plan(&card, &state, 29 * MB, 0).unwrap();
    let mut file = upload.open(&card, "/upload", 0, 0).unwrap();
    let asking = state.begin_install(None, "a.cia", 95 * MB, Versions::default()).transfer.clone();
    let id = state.rooms().join(95 * MB, 0, Some(&asking));
    bring(file.as_mut(), 29 * MB, MB).unwrap();
    state.rooms().leave(id);
    assert_eq!(left(&card, &state), 1);
}

#[test]
fn a_package_never_starts_on_what_clusters_might_free() {
    let (mut card, state) = Card::new("certain");
    let small: Vec<_> = (0..40).map(|at| format!("/tiny-{at}")).collect();
    small.iter().for_each(|path| card.sized(path, 1));
    deleted(&card, &state, LIMIT, &small.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
    // Their folder's table might free more; nobody knows.
    card.cluster = Some(1 << 20);
    card.capacity = Some(card.used() + 10 * MB);
    let card = Arc::new(card);
    assert!(Room::plan(&*card, &state, 51 * MB + MB / 2, 0).is_ok());
    let refused = Package::begin(&card, &state, "/new", &[51 * MB + MB / 2], Making::Whole);
    assert_eq!((failure(refused), left(&card, &state)), (Failure::StorageFull, 1));
}

#[test]
fn a_package_keeps_its_room_beside_jobs_that_come_later() {
    for making in Making::ALL {
        let (card, state) = small(&format!("package-beside-{making:?}"), 200 * MB, 3, 20 * MB);
        let card = Arc::new(card);
        let mut package = Package::begin(&card, &state, "/new", &[40 * MB, 40 * MB], making).unwrap();
        package.bring(MB).unwrap();
        // 56 MB are surely free; doubtful ones cost nothing.
        for size in [150 * MB, 57 * MB] {
            assert_eq!(failure(Room::plan(&*card, &state, size, 0)), Failure::StorageFull, "{making:?}");
        }
        assert_eq!(left(&card, &state), 3, "{making:?}");
        package.bring(79 * MB).unwrap();
        // Written, its bytes are no more in doubt.
        let room = Room::plan(&*card, &state, 55 * MB, 0).unwrap();
        bring(room.open(&*card, "/upload", 0, 0).unwrap().as_mut(), 55 * MB, MB).unwrap();
        assert_eq!(left(&card, &state), 3, "{making:?}");
    }
}

#[test]
fn a_package_and_the_jobs_before_it_all_come_to_their_end() {
    for making in Making::ALL {
        let (card, state) = small(&format!("package-after-{making:?}"), 200 * MB, 4, 30 * MB);
        let card = Arc::new(card);
        let upload = Room::plan(&*card, &state, 90 * MB, 0).unwrap();
        let mut file = upload.open(&*card, "/upload", 0, 0).unwrap();
        bring(file.as_mut(), 20 * MB, MB).unwrap();
        let mut package = Package::begin(&card, &state, "/new", &[50 * MB, 10 * MB], making).unwrap();
        assert_eq!(left(&card, &state), 1, "{making:?}");
        bring(file.as_mut(), 70 * MB, MB).unwrap();
        package.bring(60 * MB).unwrap();
        assert_eq!(left(&card, &state), 1, "{making:?}");
    }
}

#[test]
fn a_package_beside_a_writer_nobody_counted_gives_up_entries_and_ends_well() {
    for making in Making::ALL {
        let (card, state) = small(&format!("package-uncounted-{making:?}"), 100 * MB, 3, 20 * MB);
        let card = Arc::new(card);
        let mut package = Package::begin(&card, &state, "/new", &[20 * MB, 15 * MB], making).unwrap();
        assert_eq!(left(&card, &state), 3);
        // The console takes all that is free.
        card.sized("/console", free(&card));
        package.bring(35 * MB).unwrap();
        assert_eq!(left(&card, &state), 1, "{making:?}");
    }
}

#[test]
fn a_package_may_use_an_entry_made_while_it_runs() {
    let (card, state) = small("package-newer", 100 * MB, 0, 0);
    card.sized("/deleted", 30 * MB);
    let card = Arc::new(card);
    let mut package = Package::begin(&card, &state, "/new", &[20 * MB, 20 * MB], Making::Grows).unwrap();
    package.bring(MB).unwrap();
    // A file deleted meanwhile waits in undo.
    deleted(&card, &state, u64::MAX, &["/deleted"]).unwrap();
    card.sized("/outside", free(&card) - 10 * MB);
    package.bring(39 * MB).unwrap();
    assert_eq!(left(&card, &state), 0);
}

#[test]
fn a_package_for_free_room_takes_entries_once_a_title_went() {
    for (is_replacing, stay) in [(false, 3), (true, 1)] {
        let (card, state) = small(&format!("package-link-{is_replacing}"), 100 * MB, 3, 20 * MB);
        let card = Arc::new(card);
        let begin =
            |size| Package::begin_as((&card, &state), "/new", &[size], Making::Grows, (Takes::Nothing, is_replacing));
        assert_eq!(failure(begin(45 * MB)), Failure::StorageFull, "entries are no free room");
        let mut package = begin(35 * MB).unwrap();
        // The console takes all that is free.
        card.sized("/console", free(&card));
        assert_eq!(package.bring(35 * MB).is_ok(), is_replacing);
        assert_eq!(left(&card, &state), stay, "{is_replacing}");
    }
}
