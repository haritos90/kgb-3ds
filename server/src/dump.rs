//! Luma3DS crash dumps: what crashed, how, and its registers.

use std::io;

use crate::bytes::{c_str, u16_le, u32_le, u64_le};
use crate::card::read_capped;
use crate::failure::Failure;
use crate::platform::Fs;

/// Luma3DS writes these two words first.
const MAGIC: [u32; 2] = [0xDEAD_C0DE, 0xDEAD_CAFE];
/// The fixed header before the dumped parts.
const HEADER_BYTES: usize = 40;
/// The largest crash dump read.
pub const DUMP_CAP_BYTES: u64 = 16 << 10;
/// The registers a dump holds, in their order.
const REGISTER_NAMES: [&str; 23] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "sp", "lr", "pc", "cpsr", "dfsr",
    "ifsr", "far", "fpexc", "fpinst", "fpinst2",
];
const WORD_BYTES: usize = 4;
/// An Arm11 dump's process name, before its title ID.
const PROCESS_NAME_BYTES: usize = 8;
/// Stack words kept from its top.
pub const STACK_WORDS: usize = 8;
/// The CPSR bit set while running Thumb code.
const THUMB_STATE: u32 = 1 << 5;
const CPSR_INDEX: usize = 16;
/// `bkpt 0xFFFE`, which the kernel runs when it panics.
const KERNEL_PANIC_ARM: u32 = 0xE12F_FF7E;
/// `svc 0x3C`, svcBreak, in Arm and in Thumb.
const SVC_BREAK_ARM: u32 = 0xEF00_003C;
const SVC_BREAK_THUMB: u16 = 0xDF3C;

/// The processor that crashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Processor {
    Arm9,
    Arm11 { core: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exception {
    Fiq,
    UndefinedInstruction,
    PrefetchAbort,
    DataAbort,
    /// A prefetch abort the kernel raised on purpose.
    KernelPanic,
    /// A prefetch abort a program raised with svcBreak.
    SvcBreak,
    /// A type Luma3DS does not name.
    Other(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Register {
    pub name: &'static str,
    pub value: u32,
}

/// The process running on the Arm11 at the crash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub name: String,
    pub title: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    pub processor: Processor,
    pub exception: Exception,
    pub registers: Vec<Register>,
    pub code_bytes: u32,
    pub stack_bytes: u32,
    /// The first words of the stack dump.
    pub stack: Vec<u32>,
    pub process: Option<Process>,
}

/// The parts after the header, as the header sizes them.
struct Sizes {
    registers: usize,
    code: usize,
    stack: usize,
    additional: usize,
}

impl Sizes {
    /// Refused unless the parts add up to the header's total.
    fn of(bytes: &[u8]) -> Option<Sizes> {
        let size = |at: usize| u32_le(bytes, at).and_then(|n| usize::try_from(n).ok());
        let (total, registers, code) = (size(0x14)?, size(0x18)?, size(0x1C)?);
        let (stack, additional) = (size(0x20)?, size(0x24)?);
        let parts = [registers, code, stack, additional].into_iter().try_fold(HEADER_BYTES, usize::checked_add)?;
        let is_whole = parts == total && total <= bytes.len() && registers.is_multiple_of(WORD_BYTES);
        is_whole.then_some(Sizes { registers, code, stack, additional })
    }
}

fn words(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes.as_chunks::<WORD_BYTES>().0.iter().map(|word| u32::from_le_bytes(*word))
}

/// A prefetch abort named by the instruction that raised it.
fn prefetch_abort(code: &[u8], cpsr: u32) -> Exception {
    let last = |width: usize| code.len().checked_sub(width);
    let is_thumb = cpsr & THUMB_STATE != 0;
    let arm = last(WORD_BYTES).filter(|_| !is_thumb).and_then(|at| u32_le(code, at));
    let thumb = last(2).filter(|_| is_thumb).and_then(|at| u16_le(code, at));
    match (arm, thumb) {
        (Some(KERNEL_PANIC_ARM), _) => Exception::KernelPanic,
        (Some(SVC_BREAK_ARM), _) | (_, Some(SVC_BREAK_THUMB)) => Exception::SvcBreak,
        _ => Exception::PrefetchAbort,
    }
}

fn exception(kind: u32, code: &[u8], cpsr: u32) -> Exception {
    match kind {
        0 => Exception::Fiq,
        1 => Exception::UndefinedInstruction,
        2 => prefetch_abort(code, cpsr),
        3 => Exception::DataAbort,
        other => Exception::Other(other),
    }
}

fn process(additional: &[u8]) -> Option<Process> {
    let raw = additional.get(..PROCESS_NAME_BYTES)?;
    let name = c_str(raw);
    let name = String::from_utf8_lossy(name).chars().filter(|character| !character.is_control()).collect();
    Some(Process { name, title: u64_le(additional, PROCESS_NAME_BYTES)? })
}

/// The dump in `bytes`; none when it is not one.
pub fn parse(bytes: &[u8]) -> Option<Dump> {
    let is_dump = [0, WORD_BYTES].iter().zip(MAGIC).all(|(at, word)| u32_le(bytes, *at) == Some(word));
    if !is_dump {
        return None;
    }
    let processor = match (u16_le(bytes, 0x0C)?, u16_le(bytes, 0x0E)?) {
        (9, _) => Processor::Arm9,
        (11, core) => Processor::Arm11 { core },
        _ => return None,
    };
    let sizes = Sizes::of(bytes)?;
    let (registers, rest) = bytes[HEADER_BYTES..].split_at(sizes.registers);
    let (code, rest) = rest.split_at(sizes.code);
    let (stack, rest) = rest.split_at(sizes.stack);
    let additional = &rest[..sizes.additional];
    let values: Vec<u32> = words(registers).collect();
    let cpsr = values.get(CPSR_INDEX).copied().unwrap_or_default();
    let named = REGISTER_NAMES.iter().zip(&values).map(|(name, value)| Register { name, value: *value });
    Some(Dump {
        processor,
        exception: exception(u32_le(bytes, 0x10)?, code, cpsr),
        registers: named.collect(),
        code_bytes: sizes.code as u32,
        stack_bytes: sizes.stack as u32,
        stack: words(stack).take(STACK_WORDS).collect(),
        process: matches!(processor, Processor::Arm11 { .. }).then(|| process(additional)).flatten(),
    })
}

/// Reads the dump at `path`, at most `DUMP_CAP_BYTES` of it.
pub fn read(fs: &dyn Fs, path: &str) -> io::Result<Dump> {
    let bytes = read_capped(fs, path, DUMP_CAP_BYTES)?;
    parse(&bytes).ok_or_else(|| Failure::InvalidData.invalid())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::host::HostFs;

    /// A dump as Luma3DS lays it out.
    fn dump(processor: u16, kind: u32, registers: &[u32], code: &[u8], additional: &[u8]) -> Vec<u8> {
        let stack: Vec<u8> = (1..=12u32).flat_map(u32::to_le_bytes).collect();
        let parts = [registers.len() * WORD_BYTES, code.len(), stack.len(), additional.len()];
        let total = HEADER_BYTES + parts.iter().sum::<usize>();
        let mut bytes: Vec<u8> = MAGIC.iter().flat_map(|word| word.to_le_bytes()).collect();
        [3u16, 1, processor, 2].iter().for_each(|half| bytes.extend(half.to_le_bytes()));
        let sizes = [kind, total as u32].into_iter().chain(parts.map(|n| n as u32));
        sizes.for_each(|word| bytes.extend(word.to_le_bytes()));
        registers.iter().for_each(|word| bytes.extend(word.to_le_bytes()));
        bytes.extend(code);
        bytes.extend(stack);
        bytes.extend(additional);
        bytes
    }

    fn arm11(kind: u32, cpsr: u32, code: &[u8]) -> Vec<u8> {
        let mut registers: Vec<u32> = (0..23).collect();
        registers[CPSR_INDEX] = cpsr;
        let mut additional = b"3dserver".to_vec();
        additional.extend(0x0004_0000_0F3D_5E00u64.to_le_bytes());
        dump(11, kind, &registers, code, &additional)
    }

    #[test]
    fn an_arm11_dump_names_its_process_and_registers() {
        let found = parse(&arm11(3, 0x2007_0010, &0xE592_0000u32.to_le_bytes())).unwrap();
        assert_eq!((found.processor, found.exception), (Processor::Arm11 { core: 2 }, Exception::DataAbort));
        assert_eq!(found.process, Some(Process { name: "3dserver".into(), title: 0x0004_0000_0F3D_5E00 }));
        assert_eq!(found.registers.len(), 23);
        assert_eq!(found.registers[13], Register { name: "sp", value: 13 });
        assert_eq!(found.registers[22], Register { name: "fpinst2", value: 22 });
        assert_eq!((found.code_bytes, found.stack_bytes), (4, 48));
        assert_eq!(found.stack, (1..=8).collect::<Vec<u32>>());
    }

    #[test]
    fn an_arm9_dump_has_no_process() {
        let found = parse(&dump(9, 1, &[7; 17], &[], &[])).unwrap();
        assert_eq!((found.processor, found.exception), (Processor::Arm9, Exception::UndefinedInstruction));
        assert_eq!((found.registers.len(), found.registers[16].name, found.process), (17, "cpsr", None));
    }

    #[test]
    fn a_prefetch_abort_names_its_instruction() {
        let named = |cpsr: u32, code: &[u8]| parse(&arm11(2, cpsr, code)).unwrap().exception;
        assert_eq!(named(0x10, &KERNEL_PANIC_ARM.to_le_bytes()), Exception::KernelPanic);
        assert_eq!(named(0x10, &SVC_BREAK_ARM.to_le_bytes()), Exception::SvcBreak);
        assert_eq!(named(0x30, &[0, 0, 0x3C, 0xDF]), Exception::SvcBreak);
        assert_eq!(named(0x30, &SVC_BREAK_ARM.to_le_bytes()), Exception::PrefetchAbort);
        assert_eq!(named(0x10, &[]), Exception::PrefetchAbort);
        assert_eq!(parse(&arm11(4, 0, &[])).unwrap().exception, Exception::Other(4));
        assert_eq!(parse(&arm11(0, 0, &[])).unwrap().exception, Exception::Fiq);
    }

    #[test]
    fn bad_magic_processors_and_sizes_are_refused() {
        let good = arm11(3, 0, &[1, 2, 3, 4]);
        let changed = |edits: &[(usize, u8)]| {
            let mut bytes = good.clone();
            edits.iter().for_each(|(at, value)| bytes[*at] = *value);
            parse(&bytes)
        };
        let broken = |at: usize, value: u8| changed(&[(at, value)]);
        assert!(parse(&good).is_some());
        assert!(broken(0, 0).is_none(), "magic");
        assert!(broken(0x0C, 10).is_none(), "processor");
        assert!(broken(0x14, 0xFF).is_none(), "total size");
        assert!(changed(&[(0x18, 0x5D), (0x1C, 3)]).is_none(), "registers not whole words");
        assert!(broken(0x27, 0xFF).is_none(), "additional data past the end");
        assert!(parse(&good[..good.len() - 1]).is_none(), "cut short");
        assert!(parse(&good[..HEADER_BYTES - 1]).is_none() && parse(&[]).is_none());
        let huge = [0x14, 0x18, 0x1C].map(|at| broken(at + 3, 0xFF));
        assert!(huge.iter().all(Option::is_none), "sizes that overflow");
    }

    #[test]
    fn reads_a_dump_file_within_its_cap() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/dump-unit");
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("crash.dmp"), arm11(3, 0, &[])).unwrap();
        std::fs::write(root.join("notes.dmp"), b"plain words").unwrap();
        std::fs::write(root.join("large.dmp"), vec![0; DUMP_CAP_BYTES as usize + 1]).unwrap();
        let fs = HostFs::new(&root).unwrap();
        assert_eq!(read(&fs, "/crash.dmp").unwrap().exception, Exception::DataAbort);
        assert_eq!(read(&fs, "/notes.dmp").unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(read(&fs, "/large.dmp").unwrap_err().kind(), io::ErrorKind::FileTooLarge);
    }
}
