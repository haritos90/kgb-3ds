//! Luma3DS's homebrew loader and title files, in memory.

use std::io;

use server::firm::Luma;
use server::loader::Message;
use server::platform::FileRead;

/// Luma3DS's homebrew loader, absent unless it answers.
#[derive(Default)]
pub struct Loader {
    pub answers: bool,
    /// Refuses every message, though it answers.
    pub refuses: bool,
    /// Each message's header and bytes, in order.
    pub told: Vec<(u32, Vec<u8>)>,
    /// The running Luma3DS and where it keeps its settings.
    pub luma: Option<Luma>,
}

impl Loader {
    /// Takes `messages` as the loader would; none checks it answers.
    pub fn tell(&mut self, messages: &[Message]) -> io::Result<()> {
        if !self.answers {
            return Err(io::ErrorKind::NotFound.into());
        }
        if self.refuses && !messages.is_empty() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.told.extend(messages.iter().map(|message| (message.header, message.bytes.to_vec())));
        Ok(())
    }
}

/// A title's file in memory.
pub struct Held(pub Vec<u8>);

impl FileRead for Held {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let from = self.0.get(offset as usize..).unwrap_or_default();
        let count = from.len().min(buffer.len());
        buffer[..count].copy_from_slice(&from[..count]);
        Ok(count)
    }
}
