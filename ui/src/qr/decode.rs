//! A square of modules to text, both ways round.

use super::codewords::{correct, mark_functions, read};
use super::format::{Format, formats};
use super::modules::Modules;
use super::segments::text;
use super::tables::{Blocks, MAX_CODEWORDS};
use super::{Fault, Level};

/// The most text a code holds: 7089 digits.
pub const MAX_TEXT_BYTES: usize = 7089;

/// Buffers for one decode, sized for version 40.
pub struct Work {
    functions: Modules,
    stream: Vec<u8>,
    data: Vec<u8>,
    pub text: Vec<u8>,
}

/// What a successful decode found.
#[derive(Clone, Copy, Debug)]
pub struct Decoded {
    pub length: usize,
    pub level: Level,
    pub mirrored: bool,
}

impl Work {
    pub fn new() -> Work {
        Work {
            functions: Modules::new(),
            stream: vec![0; MAX_CODEWORDS],
            data: vec![0; MAX_CODEWORDS],
            text: vec![0; MAX_TEXT_BYTES],
        }
    }

    pub fn bytes(&self) -> usize {
        self.functions.bytes() + self.stream.len() + self.data.len() + self.text.len()
    }

    /// Reads `modules` as `version`, then mirrored if that fails.
    pub fn decode(&mut self, modules: &mut Modules, version: u8) -> Result<Decoded, Fault> {
        mark_functions(version, &mut self.functions);
        for mirrored in [false, true] {
            if mirrored {
                modules.transpose();
            }
            for format in formats(modules).into_iter().flatten() {
                match self.decode_as(modules, version, format) {
                    Ok(length) => return Ok(Decoded { length, level: format.level, mirrored }),
                    Err(Fault::Refused(why)) => return Err(Fault::Refused(why)),
                    Err(Fault::Unreadable) => {}
                }
            }
        }
        Err(Fault::Unreadable)
    }

    fn decode_as(&mut self, modules: &Modules, version: u8, format: Format) -> Result<usize, Fault> {
        let count = read(modules, &self.functions, format.mask, &mut self.stream);
        let blocks = Blocks::of(version, format.level);
        let length = correct(&self.stream[..count], blocks, &mut self.data).ok_or(Fault::Unreadable)?;
        text(&self.data[..length], version, &mut self.text)
    }
}
