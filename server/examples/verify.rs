//! Checks a file's signature against the key the app trusts.

use std::io;

use server::signature::{RELEASE_KEY, signature_path};

fn main() -> io::Result<()> {
    let Some(path) = std::env::args().nth(1) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "usage: verify <file>, signed in <file>.sig"));
    };
    let (file, signature) = (std::fs::read(&path)?, std::fs::read(signature_path(&path))?);
    if RELEASE_KEY.has_signed(&file, &signature) {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidData, format!("{path}: not signed with the release key")))
    }
}
