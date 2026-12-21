//! The certificate chain for converted CIAs, from CTR NAND.

use std::io;

use server::cci::certs;
use server::paths;
use server::platform::Fs;
use server::storage::Storage;

use super::fs::Archive;

/// The certificate store, read-only.
const CERTS_DB: &str = "dbs/certs.db";

/// The chain from this console's own certificate store.
pub fn chain() -> io::Result<Vec<u8>> {
    let nand = Archive::open_on(Storage::CtrNand)?;
    certs::chain(nand.open(&paths::join(Storage::CtrNand.root(), CERTS_DB))?)
}
