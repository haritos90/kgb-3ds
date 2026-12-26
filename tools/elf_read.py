"""Reads 32-bit ARM ELF headers, attributes, symbols and disassembly."""

import functools
import os
import re
import shutil
import struct
import subprocess
import sys
from dataclasses import dataclass, field

ELF_MAGIC = b"\x7fELF"
ELF_CLASS_32 = 1
ELF_DATA_LSB = 1
EM_ARM = 40
PT_LOAD = 1
STT_OBJECT = 1
R_ARM_ABS32 = 2
EF_ARM_ABI_FLOAT_HARD = 0x00000400

FP_ARCH_NAMES = {
    0: "None",
    1: "VFPv1",
    2: "VFPv2",
    3: "VFPv3",
    4: "VFPv3-D16",
    5: "VFPv4",
    6: "VFPv4-D16",
    7: "FP for ARMv8",
    8: "FPv5/FP-D16 for ARMv8",
}

TAG_FILE = 1
TAG_CPU_RAW_NAME = 4
TAG_CPU_NAME = 5
TAG_FP_ARCH = 10
TAG_COMPATIBILITY = 32
TAG_ALSO_COMPATIBLE_WITH = 65
TAG_CONFORMANCE = 67
STRING_TAGS = {TAG_CPU_RAW_NAME, TAG_CPU_NAME, TAG_CONFORMANCE}

FN_RE = re.compile(r"^([0-9a-f]+)\s+<([^>]+)>:")
RAW_BYTES_RE = r"(?:[0-9a-f]{8}|[0-9a-f]{4}(?: [0-9a-f]{4})?|(?:[0-9a-f]{2} ){1,3}[0-9a-f]{2})"
INS_RE = re.compile(rf"^\s+([0-9a-f]+):[ \t]+({RAW_BYTES_RE})[ \t]+(\S+)(?:[ \t]+(.*))?$")
WORD_RE = re.compile(r"^0x([0-9a-f]+)$")
BRANCH_ADDR_RE = re.compile(r"^(?:0x)?([0-9a-f]+)\s+<")
NM_LINE_RE = re.compile(r"^([0-9a-fA-F]+)\s+(?:[0-9a-fA-F]{2,}\s+)?([A-Za-z?])\s+(.+)$")
COND_RE = r"(?:eq|ne|cs|hs|cc|lo|mi|pl|vs|vc|hi|ls|ge|lt|gt|le|al)?"
BL_OP_RE = re.compile(rf"^bl(?:x)?{COND_RE}$")
B_OP_RE = re.compile(rf"^b{COND_RE}$")
DYN_SP_RE = re.compile(r"^sp,\s*sp,\s*(?:r\d+|sl|fp|ip|lr)\b")
PRE_DEC_SP_RE = re.compile(r"\[sp,\s*#-([^\]]+)\]!")
LDR_PC_RE = re.compile(r"^(r\d+|sl|fp|ip|lr),\s*\[pc(?:,\s*#(-?[^]]+))?\]")
COMMENT_ADDR_RE = re.compile(r"[@;]\s*(?:0x)?([0-9a-f]+)")

ARMV7_BASE_OPS = {
    "movw", "movt", "udiv", "sdiv", "bfi", "bfc", "ubfx", "sbfx", "rbit",
}
ARMV7_COND_RE = re.compile(rf"^({'|'.join(sorted(ARMV7_BASE_OPS))}){COND_RE}$")
ARMV7_FIXED_OPS = {"dmb", "dsb", "isb", "cbz", "cbnz"}
ARMV7_IT_RE = re.compile(r"^it[te]{0,3}$")


@dataclass
class Segment:
    vaddr: int
    offset: int
    filesz: int
    memsz: int
    flags: int


@dataclass
class Section:
    name: str
    kind: int
    addr: int
    offset: int
    size: int


@dataclass
class FunctionDisasm:
    addr: int
    raw_name: str
    frame_bytes: int = 0
    direct_calls: set[int] = field(default_factory=set)
    tail_branches: set[int] = field(default_factory=set)
    code: list[tuple[int, str, str]] = field(default_factory=list)
    has_pointer_call: bool = False
    pointer_calls: list | None = None
    dynamic_sp: list[str] = field(default_factory=list)
    svcs: list[int] = field(default_factory=list)
    v7_ops: list[str] = field(default_factory=list)
    words: dict[int, int] = field(default_factory=dict)
    pc_loads: list[tuple[int, str, int]] = field(default_factory=list)
    call_sites: list[tuple[int, int]] = field(default_factory=list)
    numbers: set[int] = field(default_factory=set)

    def held(self):
        """The words that can be addresses: all but those at `numbers`."""
        return {word for at, word in self.words.items() if at not in self.numbers}


def find_tool(name):
    """Finds a tool of the console toolchain by DEVKITARM, DEVKITPRO or PATH."""
    devkitarm = os.environ.get("DEVKITARM", "")
    devkitpro = os.environ.get("DEVKITPRO", "")
    candidates = []
    if devkitarm:
        candidates.append(os.path.join(devkitarm, "bin", name))
    if devkitpro:
        candidates.append(os.path.join(devkitpro, "devkitARM", "bin", name))
    candidates.append(name)
    for candidate in candidates:
        found = shutil.which(candidate)
        if found:
            return found
    # Another binutils names functions differently, which changes figures.
    raise SystemExit(f"FAIL: {name} is missing (tried {', '.join(candidates)}): set DEVKITARM or DEVKITPRO")


def read_uleb128(data, pos):
    """Decodes an unsigned LEB128 integer at `pos`."""
    value = 0
    shift = 0
    while pos < len(data):
        byte = data[pos]
        pos += 1
        value |= (byte & 0x7F) << shift
        if (byte & 0x80) == 0:
            return value, pos
        shift += 7
    raise ValueError("truncated ULEB128")


def parse_arm_attributes(raw):
    """Parses `.ARM.attributes` File-scope tags from an ARM ELF section."""
    if not raw or raw[0:1] != b"A":
        return {}
    pos = 1
    tags = {}
    while pos + 4 <= len(raw):
        sec_len = struct.unpack_from("<I", raw, pos)[0]
        sec_end = pos + sec_len
        if sec_len < 5 or sec_end > len(raw):
            break
        nul = raw.find(b"\x00", pos + 4, sec_end)
        if nul < 0:
            break
        vendor = raw[pos + 4 : nul].decode("ascii", errors="replace")
        sub = nul + 1
        if vendor == "aeabi":
            while sub + 5 <= sec_end:
                scope = raw[sub]
                sub_len = struct.unpack_from("<I", raw, sub + 1)[0]
                sub_end = sub + sub_len
                if sub_len < 5 or sub_end > sec_end:
                    break
                if scope == TAG_FILE:
                    cursor = sub + 5
                    while cursor < sub_end:
                        tag, cursor = read_uleb128(raw, cursor)
                        if tag in STRING_TAGS or (tag >= 32 and tag % 2 == 1 and tag != TAG_ALSO_COMPATIBLE_WITH):
                            end = raw.find(b"\x00", cursor, sub_end)
                            if end < 0:
                                break
                            tags[tag] = raw[cursor:end].decode("ascii", errors="replace")
                            cursor = end + 1
                        elif tag == TAG_COMPATIBILITY:
                            flag, cursor = read_uleb128(raw, cursor)
                            end = raw.find(b"\x00", cursor, sub_end)
                            if end < 0:
                                break
                            tags[tag] = (flag, raw[cursor:end].decode("ascii", errors="replace"))
                            cursor = end + 1
                        elif tag == TAG_ALSO_COMPATIBLE_WITH:
                            sub_tag, cursor = read_uleb128(raw, cursor)
                            sub_val, cursor = read_uleb128(raw, cursor)
                            if cursor < sub_end and raw[cursor] == 0:
                                cursor += 1
                            tags[tag] = (sub_tag, sub_val)
                        else:
                            val, cursor = read_uleb128(raw, cursor)
                            tags[tag] = val
                sub = sub_end
        pos = sec_end
    return tags


def parse_stack_sizes_section(raw):
    """Parses LLVM `.stack_sizes` (32-bit LE address + ULEB128 frame bytes)."""
    result = {}
    pos = 0
    while pos + 4 < len(raw):
        addr = struct.unpack_from("<I", raw, pos)[0] & ~1
        size, pos = read_uleb128(raw, pos + 4)
        if addr not in result or size > result[addr]:
            result[addr] = size
    return result


class Elf32:
    """Minimal 32-bit little-endian ELF reader for 3DS binaries."""

    def __init__(self, data):
        if len(data) < 52 or data[:4] != ELF_MAGIC:
            raise ValueError("not an ELF file")
        if data[4] != ELF_CLASS_32 or data[5] != ELF_DATA_LSB:
            raise ValueError("expected 32-bit little-endian ELF")
        self.data = data
        self.e_machine = struct.unpack_from("<H", data, 18)[0]
        self.e_phoff = struct.unpack_from("<I", data, 28)[0]
        self.e_shoff = struct.unpack_from("<I", data, 32)[0]
        self.e_flags = struct.unpack_from("<I", data, 36)[0]
        self.e_phentsize, self.e_phnum = struct.unpack_from("<HH", data, 42)
        self.e_shentsize, self.e_shnum, self.e_shstrndx = struct.unpack_from("<HHH", data, 46)
        self.segments = self._read_segments()
        self.sections = self._read_sections()

    def _read_segments(self):
        out = []
        for i in range(self.e_phnum):
            off = self.e_phoff + i * self.e_phentsize
            p_type, p_off, p_vaddr, _p_paddr, p_filesz, p_memsz, p_flags, _p_align = struct.unpack_from(
                "<8I", self.data, off
            )
            if p_type == PT_LOAD:
                out.append(Segment(p_vaddr, p_off, p_filesz, p_memsz, p_flags))
        return out

    def _read_sections(self):
        if not self.e_shnum or self.e_shstrndx >= self.e_shnum:
            return {}
        str_hdr = self.e_shoff + self.e_shstrndx * self.e_shentsize
        shstr_off = struct.unpack_from("<I", self.data, str_hdr + 16)[0]
        out = {}
        for i in range(self.e_shnum):
            off = self.e_shoff + i * self.e_shentsize
            sh_name, sh_type, _flags, sh_addr, sh_off, sh_size = struct.unpack_from("<6I", self.data, off)
            end = self.data.find(b"\x00", shstr_off + sh_name)
            name = self.data[shstr_off + sh_name : end].decode("ascii", errors="replace") if end >= 0 else ""
            out[name] = Section(name, sh_type, sh_addr, sh_off, sh_size)
        return out

    def section_bytes(self, name):
        sec = self.sections.get(name)
        if not sec:
            return None
        return self.data[sec.offset : sec.offset + sec.size]

    @functools.cached_property
    def symbols(self):
        """The address, size, type and name of each symbol."""
        raw, names = (self.section_bytes(name) or b"" for name in (".symtab", ".strtab"))
        found = struct.iter_unpack("<IIIBBH", raw)
        return [(addr, size, info & 15, names[at : names.index(b"\0", at)].decode()) for at, addr, size, info, _, _ in found]

    @functools.cached_property
    def starts(self):
        """Where an object of data starts: the compiler marks each one."""
        return {addr for addr, _, _, name in self.symbols if name == "$d" or name.startswith("$d.")}

    @functools.cached_property
    def pointers(self):
        """The address at each place where the linker wrote one."""
        relocations = b"".join(self.section_bytes(name) for name in self.sections if name.startswith(".rel."))
        return {at: self.read_u32(at) for at, info in struct.iter_unpack("<II", relocations) if info & 0xFF == R_ARM_ABS32}

    def vaddr_to_offset(self, vaddr):
        for seg in self.segments:
            if seg.vaddr <= vaddr < seg.vaddr + seg.filesz:
                return seg.offset + (vaddr - seg.vaddr)
        return None

    def read_bytes(self, vaddr, length):
        for seg in self.segments:
            if seg.vaddr <= vaddr and vaddr + length <= seg.vaddr + seg.filesz:
                start = seg.offset + (vaddr - seg.vaddr)
                return self.data[start : start + length]
        return None

    def read_u32(self, vaddr):
        raw = self.read_bytes(vaddr, 4)
        return struct.unpack("<I", raw)[0] if raw is not None else None

    def read_cstr(self, vaddr, limit=256):
        off = self.vaddr_to_offset(vaddr)
        if off is None:
            return None
        end = self.data.find(b"\x00", off, min(len(self.data), off + limit))
        if end < 0:
            return None
        raw = self.data[off:end]
        if not raw or any(byte < 0x20 or byte >= 0x7F for byte in raw):
            return None
        return raw.decode("ascii")

    def text_size(self):
        sec = self.sections.get(".text")
        return sec.size if sec else 0

    def pt_load_memsz(self):
        return sum(seg.memsz for seg in self.segments)

    def debug_sections(self):
        return sorted(name for name in self.sections if name.startswith(".debug_"))

    def arm_attributes(self):
        raw = self.section_bytes(".ARM.attributes")
        return parse_arm_attributes(raw) if raw else {}

    def fp_arch(self):
        val = self.arm_attributes().get(TAG_FP_ARCH)
        return FP_ARCH_NAMES.get(val, f"unknown({val})") if val is not None else None

    def stack_sizes(self):
        raw = self.section_bytes(".stack_sizes")
        return parse_stack_sizes_section(raw) if raw else {}


def parse_nm(text):
    """Parses `nm -n --print-size -C` output into code and data symbol tables."""
    code_by_addr = {}
    all_by_name = {}
    for line in text.splitlines():
        match = NM_LINE_RE.match(line.strip())
        if not match:
            continue
        addr = int(match.group(1), 16)
        kind = match.group(2)
        name = match.group(3)
        all_by_name.setdefault(name, []).append((addr, kind))
        if kind in ("T", "t", "W", "w"):
            code_by_addr.setdefault(addr, []).append(name)
    # Names of one address come in an order that the locale sets.
    return {addr: max(names, key=lambda name: (len(name.lstrip("_")) - len(name), name)) for addr, names in code_by_addr.items()}, all_by_name


def read_nm(elf_path):
    """Runs `arm-none-eabi-nm -n --print-size -C` on `elf_path`."""
    tool = find_tool("arm-none-eabi-nm")
    out = subprocess.check_output([tool, "-n", "--print-size", "-C", elf_path], text=True)
    return parse_nm(out)


def read_objdump(elf_path):
    """Runs `arm-none-eabi-objdump -d` WITHOUT `-C` on `elf_path`."""
    tool = find_tool("arm-none-eabi-objdump")
    return subprocess.check_output([tool, "-d", elf_path], text=True)


REG_NUMS = {f"r{i}": i for i in range(16)} | {"sl": 10, "fp": 11, "ip": 12, "sp": 13, "lr": 14, "pc": 15}


def _count_reg_list(body):
    total = 0
    for item in body.split(","):
        item = item.strip()
        if not item:
            continue
        if "-" in item:
            lo, hi = item.split("-", 1)
            total += REG_NUMS[hi.strip()] - REG_NUMS[lo.strip()] + 1
        else:
            total += 1
    return total


def _vpush_bytes(body):
    total = 0
    for item in body.split(","):
        item = item.strip()
        if not item:
            continue
        unit = 8 if item.startswith("d") else 4
        if "-" in item:
            lo, hi = item.split("-", 1)
            total += (int(hi[1:]) - int(lo[1:]) + 1) * unit
        else:
            total += unit
    return total


def is_armv7_only(op):
    """True when ARM/Thumb mnemonic `op` is unavailable on ARMv6K."""
    base = op.split(".")[0].lower()
    if base in ARMV7_FIXED_OPS:
        return True
    if ARMV7_IT_RE.match(base):
        return True
    return bool(ARMV7_COND_RE.match(base))


def parse_disasm(text):
    """Parses `objdump -d` output (without `-C`) into per-function facts."""
    funcs = {}
    cur = None
    code = []
    has_pointer_call = False

    def finish():
        if cur is not None:
            cur.code, cur.has_pointer_call = code, has_pointer_call

    for line in text.splitlines():
        fm = FN_RE.match(line)
        if fm:
            finish()
            addr = int(fm.group(1), 16)
            cur = FunctionDisasm(addr=addr, raw_name=fm.group(2))
            funcs[addr] = cur
            code, has_pointer_call = [], False
            continue
        if cur is None:
            continue
        im = INS_RE.match(line)
        if not im:
            continue
        ins_addr = int(im.group(1), 16)
        op = im.group(3)
        raw_rest = im.group(4) or ""
        args = raw_rest.split(";", 1)[0].split("@", 1)[0].strip()

        if op == ".word":
            wm = WORD_RE.match(args)
            if wm:
                cur.words[ins_addr] = int(wm.group(1), 16)
            continue

        if is_armv7_only(op):
            cur.v7_ops.append(line.strip())

        op_low = op.split(".")[0].lower()
        code.append((ins_addr, sys.intern(op_low), sys.intern(args)))
        has_pointer_call |= args in REG_NUMS and (op_low.startswith("blx") or op_low.startswith("bx") and args != "lr")
        if op_low == "svc":
            try:
                cur.svcs.append(int(args.lstrip("#"), 0))
            except ValueError:
                pass
        elif op_low == "push" or (op_low in ("stmfd", "stmdb") and args.startswith("sp!,")):
            start, end = args.find("{"), args.find("}")
            if 0 <= start < end:
                cur.frame_bytes += _count_reg_list(args[start + 1 : end]) * 4
        elif op_low == "vpush":
            start, end = args.find("{"), args.find("}")
            if 0 <= start < end:
                cur.frame_bytes += _vpush_bytes(args[start + 1 : end])
        elif op_low in ("sub", "subs"):
            if args.startswith("sp, sp, #"):
                cur.frame_bytes += int(args[len("sp, sp, #") :].split(",", 1)[0].strip(), 0)
            elif DYN_SP_RE.match(args):
                cur.dynamic_sp.append(line.strip())
        elif op_low in ("bic", "bics") and args.startswith("sp, sp, #"):
            # What aligning the stack can skip, in whole words.
            cur.frame_bytes += int(args[len("sp, sp, #") :], 0) & ~3
        elif op_low in ("str", "strd") and "[sp, #-" in args and "]!" in args:
            pm = PRE_DEC_SP_RE.search(args)
            if pm:
                cur.frame_bytes += int(pm.group(1), 0)
        elif op_low == "ldr":
            lm = LDR_PC_RE.match(args)
            if lm:
                cm = COMMENT_ADDR_RE.search(raw_rest)
                if cm:
                    pool_addr = int(cm.group(1), 16)
                else:
                    imm = int(lm.group(2), 0) if lm.group(2) else 0
                    pool_addr = ((ins_addr + 8) & ~3) + imm
                cur.pc_loads.append((ins_addr, lm.group(1), pool_addr))

        if BL_OP_RE.match(op_low):
            bm = BRANCH_ADDR_RE.match(args)
            if bm:
                tgt = int(bm.group(1), 16)
                cur.direct_calls.add(tgt)
                cur.call_sites.append((ins_addr, tgt))
        elif B_OP_RE.match(op_low):
            bm = BRANCH_ADDR_RE.match(args)
            if bm:
                tgt = int(bm.group(1), 16)
                if tgt != cur.addr:
                    cur.tail_branches.add(tgt)
                    cur.call_sites.append((ins_addr, tgt))

    finish()
    return funcs
