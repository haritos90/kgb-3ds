"""Reads 3DS RSF, CIA, NCCH, ExHeader, ExeFS, BLZ, 3DSX and SMDH files."""

import hashlib
import re
import struct
from dataclasses import dataclass, field

CIA_HEADER_SIZE = 0x2020
SIG_SIZES = {
    0x10000: 0x240,
    0x10001: 0x140,
    0x10002: 0x80,
    0x10003: 0x240,
    0x10004: 0x140,
    0x10005: 0x80,
}
TMD_TITLE_AT = 0x4C
TMD_VERSION_AT = 0x9C
TICKET_ID_AT = 0x90
TICKET_TITLE_AT = 0x9C
TICKET_VERSION_AT = 0xA6
NCCH_MAGIC_AT = 0x100
NCCH_PRODUCT_AT = 0x150
NCCH_EXHDR_SIZE_AT = 0x180
NCCH_EXEFS_OFFSET_AT = 0x1A0
EXHDR_SCI_FLAGS_AT = 0x0D
EXHDR_STACK_SIZE_AT = 0x1C
EXHDR_SERVICES_AT = 0x250
EXHDR_SERVICE_SLOTS = 34
EXHDR_KERNEL_CAPS_AT = 0x370
EXHDR_KERNEL_CAP_COUNT = 28
MEDIA_UNIT = 0x200
META_ICON_AT = 0x400
SMDH_SIZE = 14016
SMDH_REGION_AT = 0x2018
SMDH_REGION_FREE = 0xFFFFFFFF
APP_TITLE_PREFIX = 0x0004000000000000


@dataclass
class RsfInfo:
    product_code: str = ""
    unique_id: int = 0
    stack_size: int = 0
    services: list[str] = field(default_factory=list)
    svcs: dict[str, int] = field(default_factory=dict)

    @property
    def title_id(self):
        return APP_TITLE_PREFIX | (self.unique_id << 8)


@dataclass
class CiaInfo:
    tmd_title_id: int
    tmd_version: int
    ticket_id: int
    ticket_title_id: int
    ticket_version: int
    product_code: str
    app_title: str
    is_code_compressed: bool
    stack_size: int
    services: list[str]
    svcs: set[int]
    exefs: dict[str, bytes]
    exefs_hashes_ok: dict[str, bool]
    meta_icon: bytes | None


@dataclass
class ThreedsxInfo:
    header_size: int
    smdh_offset: int
    smdh_size: int
    smdh: bytes


@dataclass
class SmdhInfo:
    size: int
    version: int
    region_lockout: int
    short_title: str
    long_title: str
    publisher: str


def align64(value):
    return (value + 63) & ~63


def parse_rsf(text):
    """Parses the fields our checks need from `app/meta/app.rsf`."""
    info = RsfInfo()
    section = None
    for raw in text.splitlines():
        line = raw.split("#", 1)[0].rstrip()
        if not line.strip():
            continue
        indent = len(line) - len(line.lstrip(" "))
        stripped = line.strip()
        if indent <= 2 and stripped.endswith(":"):
            section = stripped[:-1]
            continue
        if section == "ServiceAccessControl" and stripped.startswith("-"):
            info.services.append(stripped[1:].strip())
            continue
        if section == "SystemCallAccess" and ":" in stripped and indent >= 4:
            name, num = stripped.split(":", 1)
            info.svcs[name.strip()] = int(num.strip(), 0)
            continue
        if ":" in stripped:
            key, val = (part.strip() for part in stripped.split(":", 1))
            if key == "ProductCode":
                info.product_code = val
            elif key == "UniqueId":
                info.unique_id = int(val, 0)
            elif key == "StackSize":
                info.stack_size = int(val, 0)
    return info


def _sig_size(blob, offset):
    if offset + 4 > len(blob):
        raise ValueError("truncated signature header")
    kind = struct.unpack_from(">I", blob, offset)[0]
    if kind not in SIG_SIZES:
        raise ValueError(f"unknown signature type {kind:#x}")
    return SIG_SIZES[kind]


def decompress_blz(blob):
    """Decompresses a 3DS backward-LZ77 (BLZ) `.code` payload."""
    if len(blob) < 8:
        raise ValueError("BLZ payload too short")
    top_and_hdr, inc_size = struct.unpack_from("<II", blob, len(blob) - 8)
    hdr_len = top_and_hdr >> 24
    buf_top = top_and_hdr & 0xFFFFFF
    if hdr_len < 8 or hdr_len > len(blob) or buf_top > len(blob):
        raise ValueError(f"invalid BLZ footer: hdr_len={hdr_len}, buf_top={buf_top}, len={len(blob)}")
    raw_len = len(blob) + inc_size
    prefix_len = len(blob) - buf_top
    out = bytearray(raw_len)
    out[:prefix_len] = blob[:prefix_len]
    src = len(blob) - hdr_len
    dst = raw_len
    while dst > prefix_len:
        if src <= 0:
            raise ValueError("BLZ stream underflow")
        src -= 1
        flags = blob[src]
        for _ in range(8):
            if dst <= prefix_len:
                break
            if flags & 0x80:
                if src < 2:
                    raise ValueError("BLZ backref underflow")
                src -= 2
                hi = blob[src + 1]
                lo = blob[src]
                length = (hi >> 4) + 3
                disp = (((hi & 0x0F) << 8) | lo) + 3
                for _ in range(length):
                    dst -= 1
                    if dst < 0 or dst + disp >= raw_len:
                        raise ValueError("BLZ backref out of bounds")
                    out[dst] = out[dst + disp]
            else:
                if src <= 0:
                    raise ValueError("BLZ literal underflow")
                src -= 1
                dst -= 1
                out[dst] = blob[src]
            flags = (flags << 1) & 0xFF
    return bytes(out)


def parse_cia(data):
    """Parses a CIA package including Ticket, TMD, NCCH, ExHeader, ExeFS and Meta."""
    if len(data) < 0x20:
        raise ValueError("CIA too short")
    hdr_sz, _kind, _ver, cert_sz, tik_sz, tmd_sz, meta_sz, content_sz = struct.unpack_from("<IHHIIIIQ", data, 0)
    if hdr_sz != CIA_HEADER_SIZE:
        raise ValueError(f"unexpected CIA header size {hdr_sz:#x}")
    tik_off = align64(hdr_sz) + align64(cert_sz)
    tmd_off = tik_off + align64(tik_sz)
    cnt_off = tmd_off + align64(tmd_sz)
    meta_off = cnt_off + align64(content_sz)
    if meta_off + meta_sz > len(data):
        raise ValueError("CIA truncated before end of meta section")

    tik_base = tik_off + _sig_size(data, tik_off)
    ticket_id = struct.unpack_from(">Q", data, tik_base + TICKET_ID_AT)[0]
    ticket_title_id = struct.unpack_from(">Q", data, tik_base + TICKET_TITLE_AT)[0]
    ticket_version = struct.unpack_from(">H", data, tik_base + TICKET_VERSION_AT)[0]

    tmd_base = tmd_off + _sig_size(data, tmd_off)
    tmd_title_id = struct.unpack_from(">Q", data, tmd_base + TMD_TITLE_AT)[0]
    tmd_version = struct.unpack_from(">H", data, tmd_base + TMD_VERSION_AT)[0]

    ncch = data[cnt_off : cnt_off + MEDIA_UNIT]
    if len(ncch) < MEDIA_UNIT or ncch[NCCH_MAGIC_AT : NCCH_MAGIC_AT + 4] != b"NCCH":
        raise ValueError("first CIA content does not start with plain NCCH")
    product_code = ncch[NCCH_PRODUCT_AT : NCCH_PRODUCT_AT + 16].split(b"\x00", 1)[0].decode("ascii", errors="replace")
    exhdr_sz = struct.unpack_from("<I", ncch, NCCH_EXHDR_SIZE_AT)[0]
    exefs_off, exefs_sz = struct.unpack_from("<II", ncch, NCCH_EXEFS_OFFSET_AT)
    if exhdr_sz < 0x400:
        raise ValueError(f"NCCH ExHeader size too small: {exhdr_sz:#x}")

    exhdr = data[cnt_off + MEDIA_UNIT : cnt_off + MEDIA_UNIT + 0x400]
    app_title = exhdr[0:8].split(b"\x00", 1)[0].decode("ascii", errors="replace")
    is_code_compressed = bool(exhdr[EXHDR_SCI_FLAGS_AT] & 0x01)
    stack_size = struct.unpack_from("<I", exhdr, EXHDR_STACK_SIZE_AT)[0]

    services = []
    for i in range(EXHDR_SERVICE_SLOTS):
        slot = exhdr[EXHDR_SERVICES_AT + i * 8 : EXHDR_SERVICES_AT + (i + 1) * 8]
        if any(slot):
            services.append(slot.split(b"\x00", 1)[0].decode("ascii", errors="replace"))

    svcs = set()
    caps = struct.unpack_from(f"<{EXHDR_KERNEL_CAP_COUNT}I", exhdr, EXHDR_KERNEL_CAPS_AT)
    for cap in caps:
        if (cap & 0xF8000000) == 0xF0000000:
            group = (cap >> 24) & 0x07
            mask = cap & 0xFFFFFF
            for bit in range(24):
                if mask & (1 << bit):
                    svcs.add(group * 24 + bit)

    ef_base = cnt_off + exefs_off * MEDIA_UNIT
    ef_end = ef_base + exefs_sz * MEDIA_UNIT
    if ef_end > len(data) or exefs_sz == 0:
        raise ValueError("NCCH ExeFS out of bounds")
    ef_data = ef_base + MEDIA_UNIT
    exefs = {}
    exefs_hashes_ok = {}
    for i in range(10):
        raw_name = data[ef_base + i * 16 : ef_base + i * 16 + 8]
        off, size = struct.unpack_from("<II", data, ef_base + i * 16 + 8)
        name = raw_name.split(b"\x00", 1)[0].decode("ascii", errors="replace")
        if not name:
            continue
        if ef_data + off + size > ef_end:
            raise ValueError(f"NCCH ExeFS entry {name!r} out of bounds")
        blob = data[ef_data + off : ef_data + off + size]
        expected = data[ef_base + 0xC0 + (9 - i) * 32 : ef_base + 0xC0 + (10 - i) * 32]
        exefs[name] = blob
        exefs_hashes_ok[name] = hashlib.sha256(blob).digest() == expected

    meta_icon = None
    if meta_sz >= META_ICON_AT + SMDH_SIZE:
        meta_icon = data[meta_off + META_ICON_AT : meta_off + META_ICON_AT + SMDH_SIZE]

    return CiaInfo(
        tmd_title_id=tmd_title_id,
        tmd_version=tmd_version,
        ticket_id=ticket_id,
        ticket_title_id=ticket_title_id,
        ticket_version=ticket_version,
        product_code=product_code,
        app_title=app_title,
        is_code_compressed=is_code_compressed,
        stack_size=stack_size,
        services=services,
        svcs=svcs,
        exefs=exefs,
        exefs_hashes_ok=exefs_hashes_ok,
        meta_icon=meta_icon,
    )


def parse_3dsx(data):
    """Parses a 3DSX executable header and its embedded SMDH icon."""
    if len(data) < 44 or data[:4] != b"3DSX":
        raise ValueError("not a 3DSX file")
    hdr_size = struct.unpack_from("<H", data, 4)[0]
    if hdr_size < 44:
        raise ValueError(f"3DSX header lacks extended SMDH fields ({hdr_size} bytes)")
    smdh_off, smdh_size = struct.unpack_from("<II", data, 32)
    if smdh_off + smdh_size > len(data):
        raise ValueError("3DSX embedded SMDH out of bounds")
    return ThreedsxInfo(
        header_size=hdr_size,
        smdh_offset=smdh_off,
        smdh_size=smdh_size,
        smdh=data[smdh_off : smdh_off + smdh_size],
    )


def parse_smdh(data):
    """Parses an SMDH icon file (English title slot and region lockout)."""
    if len(data) < 8 or data[:4] != b"SMDH":
        raise ValueError("not an SMDH file")
    version = struct.unpack_from("<H", data, 4)[0]
    if len(data) != SMDH_SIZE:
        raise ValueError(f"SMDH size is {len(data)}, expected {SMDH_SIZE}")
    # Application title slot 1 is English.
    base = 8 + 0x200
    short_title = data[base : base + 0x80].decode("utf-16-le").rstrip("\x00")
    long_title = data[base + 0x80 : base + 0x180].decode("utf-16-le").rstrip("\x00")
    publisher = data[base + 0x180 : base + 0x200].decode("utf-16-le").rstrip("\x00")
    region = struct.unpack_from("<I", data, SMDH_REGION_AT)[0]
    return SmdhInfo(
        size=len(data),
        version=version,
        region_lockout=region,
        short_title=short_title,
        long_title=long_title,
        publisher=publisher,
    )


def read_workspace_version(cargo_toml_path):
    """Reads the workspace package version from `Cargo.toml`."""
    with open(cargo_toml_path, encoding="utf-8") as handle:
        for line in handle:
            match = re.match(r'^version\s*=\s*"([^"]+)"', line.strip())
            if match:
                return match.group(1)
    raise ValueError(f"no version found in {cargo_toml_path}")


def pack_title_version(version):
    """Packs `MAJOR.MINOR.MICRO` into a 16-bit 3DS CIA title version."""
    parts = [int(piece) for piece in version.split(".")]
    if len(parts) != 3 or parts[0] > 63 or parts[1] > 63 or parts[2] > 15:
        raise ValueError(f"version {version!r} does not pack into 3DS title version")
    return parts[0] * 1024 + parts[1] * 16 + parts[2]


def read_app_ticket_id(tickets_rs_path):
    """Reads `APP_TICKET_ID` from `server/src/titles/tickets.rs`."""
    with open(tickets_rs_path, encoding="utf-8") as handle:
        text = handle.read()
    match = re.search(r"pub\s+const\s+APP_TICKET_ID\s*:\s*u64\s*=\s*(0x[0-9A-Fa-f_]+|\d+)\s*;", text)
    if not match:
        raise ValueError(f"APP_TICKET_ID not found in {tickets_rs_path}")
    return int(match.group(1).replace("_", ""), 0)
