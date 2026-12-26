"""Checks 3DS ELF & package invariants: services, SVCs, RAM, ISA, symbols and privacy.

Usage: python3 -I -B tools/check_binary.py --elf ELF [--rsf RSF] [--cia CIA] [--3dsx DSX] [--zip ZIP]
    [--version VERSION]
"""

import argparse
import os
import re
import struct
import sys
import zipfile

# Run with -I, Python leaves the tool's own folder off the path.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cia_read
import elf_read
import known_names

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)

MAX_TEXT_BYTES = 5 * 1024 * 1024
MAX_PT_LOAD_BYTES = int(6.5 * 1024 * 1024)
LINEAR_HEAP_BYTES = 4 * 1024 * 1024

SERVICE_HANDLE_FNS = {"srvGetServiceHandle", "srvGetServiceHandleDirect"}
SERVICE_NAME_RE = re.compile(r"^[A-Za-z0-9_]+::?[A-Za-z0-9_]+$")

# Luma3DS custom svcControlService is the only allowed SVC outside 0x01..0x7F.
ALLOWED_CUSTOM_SVCS = {("kgb_control_service", 0xB0)}

FORBIDDEN_SYMBOLS = {
    "getaddrinfo",
    "gethostbyname",
    "getnameinfo",
    "system",
    "popen",
    "fork",
    "execve",
    "select",
    "httpcInit",
    "sslcInit",
    "romfsInit",
    # Removes the device that threads with an open socket still use.
    "socExit",
    # These lose wakes; `pthread_cond_*` has a variable of its own.
    "CondVar_Wait",
    "CondVar_WaitTimeout",
    "CondVar_WakeUp",
}

# The app's own functions at the end of the process, weak or missing in libctru.
EXIT_FNS = ("userAppExit", "__libctru_exit")
# Callers and what they call there: an abort breaks, any other end exits.
EXIT_CALLS = (
    ("__appExit", "userAppExit"),
    ("userAppExit", "svcBreak"),
    ("__ctru_exit", "__libctru_exit"),
    ("__libctru_exit", "svcExitProcess"),
)
# Freeing the heap unmaps the stacks of threads still running.
MEMORY_FN = "svcControlMemory"
MEMORY_SVC = 0x01
MEMORY_CALLERS = {"__system_allocateHeaps"}
# Section types with contents: SHT_PROGBITS, SHT_INIT_ARRAY, SHT_FINI_ARRAY.
CONTENT_KINDS = {1, 14, 15}

ASCII_RUN_RE = re.compile(rb"[\x20-\x7e]{6,}")
HOME_PATH_RE = re.compile(r"(?:/Users/|/home/|C:\\Users\\)[A-Za-z0-9_.-]+")
# Upstream devkitARM archives embed a Linux build path.
ALLOWED_TOOLCHAIN_PATH_RE = re.compile(
    r"^/ho" r"me/davem/(?:[^/\s]+/)*(?:devkitpro|devkitarm|buildscripts|pacman-packages|newlib|gcc)\b",
    re.IGNORECASE,
)
IPV4_RE = re.compile(r"(?<![0-9.])(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})(?![0-9.])")
EMAIL_RE = re.compile(r"\b([A-Za-z0-9._%+-]+)@([A-Za-z0-9.-]+\.[A-Za-z]{2,})\b")
LEDGER_PREFIXES = ("task", "decision", "doc")
LEDGER_ID_RE = re.compile(r"(?<![A-Za-z0-9])(?:" + "|".join(LEDGER_PREFIXES) + r")-\d+", re.IGNORECASE)
ALLOWED_MAIL_DOMAINS = ("example.com", "example.org", "example.invalid", "users.noreply.github.com")
ALLOWED_MAIL_LOCAL = "noreply"

ZIP_TEXT_MEMBERS = ("THIRD-PARTY.md", "build-info.txt", "README.md", "LICENSE")


def normalize_service(name):
    """3DS service names are fixed 8-byte fields; longer strings truncate at 8."""
    return name[:8]


def _read_service_table(elf, table_addr):
    """Reads a null-terminated or fixed small `.rodata` pointer array of service names."""
    found = set()
    for index in range(8):
        ptr = elf.read_u32(table_addr + index * 4)
        if not ptr:
            break
        text = elf.read_cstr(ptr, limit=24)
        if not text or not SERVICE_NAME_RE.match(text):
            return set() if index == 0 else found
        found.add(normalize_service(text))
    return found


def extract_linked_services(elf, funcs, addr_to_name):
    """Extracts service-name candidate sets for every caller of `srvGetServiceHandle*`."""
    handle_addrs = {addr for addr, name in addr_to_name.items() if name in SERVICE_HANDLE_FNS}
    callers = {}
    for addr, fn in funcs.items():
        name = addr_to_name.get(addr, fn.raw_name)
        if name in SERVICE_HANDLE_FNS:
            continue
        if not ((fn.direct_calls | fn.tail_branches) & handle_addrs):
            continue
        candidates = set()
        for _ins_addr, reg, pool_addr in fn.pc_loads:
            ptr = fn.words.get(pool_addr)
            if ptr is None:
                ptr = elf.read_u32(pool_addr)
            if ptr is None:
                continue
            if reg == "r1":
                text = elf.read_cstr(ptr, limit=24)
                if text and SERVICE_NAME_RE.match(text):
                    candidates.add(normalize_service(text))
            else:
                candidates.update(_read_service_table(elf, ptr))
        if not candidates:
            for ptr in fn.words.values():
                text = elf.read_cstr(ptr, limit=24)
                if text and SERVICE_NAME_RE.match(text):
                    candidates.add(normalize_service(text))
        callers[name] = candidates
    return callers


def _callers_of(target, funcs, addr_to_name):
    """Names of the functions that call `target`, branch to it or hold its address."""
    addrs = {addr for addr, name in addr_to_name.items() if name == target}
    callers = set()
    for addr, fn in funcs.items():
        name = addr_to_name.get(addr, fn.raw_name)
        if name != target and (fn.direct_calls | fn.tail_branches | set(fn.words.values())) & addrs:
            callers.add(name)
    return callers


def _data_words_naming(target, elf, addr_to_name):
    """Addresses of the aligned words, outside the code, that hold the address of `target`."""
    found = []
    needles = [struct.pack("<I", addr) for addr, name in addr_to_name.items() if name == target]
    for section in elf.sections.values():
        if not section.addr or section.kind not in CONTENT_KINDS or section.name == ".text":
            continue
        raw = elf.section_bytes(section.name)
        for needle in needles:
            at = raw.find(needle)
            while at >= 0:
                if (section.addr + at) % 4 == 0:
                    found.append(section.addr + at)
                at = raw.find(needle, at + 1)
    return sorted(found)


def check_exit(elf, funcs, addr_to_name, all_by_name):
    """Checks that the app's own exit is linked and that nothing can unmap the heap."""
    errors = []
    for name in EXIT_FNS:
        kinds = [kind for _addr, kind in all_by_name.get(name, [])]
        if kinds != ["T"]:
            errors.append(f"{name} must be the app's own (one 'T' symbol), found {kinds}")
    for caller, called in EXIT_CALLS:
        if caller not in _callers_of(called, funcs, addr_to_name):
            errors.append(f"{caller} does not call {called}")
    callers = _callers_of(MEMORY_FN, funcs, addr_to_name)
    if callers != MEMORY_CALLERS:
        errors.append(f"{MEMORY_FN} is used by {sorted(callers)}, expected {sorted(MEMORY_CALLERS)}")
    for at in _data_words_naming(MEMORY_FN, elf, addr_to_name):
        errors.append(f"the address of {MEMORY_FN} is kept in data at {at:#x}, where any code can call it")
    for addr, fn in funcs.items():
        name = addr_to_name.get(addr, fn.raw_name)
        if MEMORY_SVC in fn.svcs and name != MEMORY_FN:
            errors.append(f"SVC {MEMORY_SVC:#x} in {name}, outside {MEMORY_FN}")
    return errors


def load_root_ca_emails(root=ROOT):
    """Extracts email addresses legitimately embedded in the bundled Mozilla root store."""
    path = os.path.join(root, "server/src/net/anchors/roots.bin")
    if not os.path.exists(path):
        return set()
    with open(path, "rb") as handle:
        blob = handle.read()
    emails = set()
    for match in ASCII_RUN_RE.finditer(blob):
        text = match.group(0).decode("ascii")
        for em in EMAIL_RE.finditer(text):
            emails.add(f"{em.group(1)}@{em.group(2)}".lower())
    return emails


def _is_private_ip(a, b, c, d):
    if max(a, b, c, d) > 255:
        return False
    if a == 10:
        return True
    if a == 172 and 16 <= b <= 31:
        return True
    return a == 192 and b == 168 and c != 1


def _is_allowed_email(local, domain, allowed_emails):
    full = f"{local}@{domain}".lower()
    if full in allowed_emails or local.lower() == ALLOWED_MAIL_LOCAL:
        return True
    low = domain.lower()
    return any(low == known or low.endswith(f".{known}") for known in ALLOWED_MAIL_DOMAINS)


def scan_strings(label, strings, allowed_emails, check_emails=True, allow_toolchain_paths=False):
    """Scans iterable of text lines/strings for host paths, private IPs, emails and ledger IDs."""
    hits = []
    for text in strings:
        for match in HOME_PATH_RE.finditer(text):
            if allow_toolchain_paths and ALLOWED_TOOLCHAIN_PATH_RE.match(text[match.start() :]):
                continue
            hits.append(f"{label}: leaked host path: {match.group(0)}")
        for match in IPV4_RE.finditer(text):
            octets = tuple(int(part) for part in match.groups())
            if _is_private_ip(*octets):
                hits.append(f"{label}: leaked private IP: {match.group(0)}")
        if check_emails:
            for match in EMAIL_RE.finditer(text):
                if not _is_allowed_email(match.group(1), match.group(2), allowed_emails):
                    hits.append(f"{label}: leaked email: {match.group(0)}")
        for match in LEDGER_ID_RE.finditer(text):
            hits.append(f"{label}: leaked ledger ID: {match.group(0)}")
    return hits


def scan_blob(label, blob, allowed_emails):
    """Scans ASCII string runs inside a binary artifact for private leaks."""
    strings = (match.group(0).decode("ascii") for match in ASCII_RUN_RE.finditer(blob))
    return scan_strings(label, strings, allowed_emails, check_emails=True, allow_toolchain_paths=True)


def check_elf_and_rsf(elf, funcs, addr_to_name, all_by_name, rsf, cia=None):
    """Runs service, SVC, stacksize, RAM, ISA and forbidden-symbol checks."""
    errors = []

    # 1. Service access control parity.
    linked_services = extract_linked_services(elf, funcs, addr_to_name)
    rsf_services = {normalize_service(svc) for svc in rsf.services}
    all_candidates = set()
    for caller, candidates in sorted(linked_services.items()):
        if not candidates:
            errors.append(f"could not extract service name(s) for {caller}")
            continue
        all_candidates.update(candidates)
        if not (candidates & rsf_services):
            errors.append(f"missing service in app.rsf for {caller}: need one of {sorted(candidates)}")
    for unused in sorted(rsf_services - all_candidates):
        errors.append(f"unused service in app.rsf ServiceAccessControl: {unused}")

    if cia is not None:
        cia_services = {normalize_service(svc) for svc in cia.services}
        for caller, candidates in sorted(linked_services.items()):
            if candidates and not (candidates & cia_services):
                errors.append(f"missing service in CIA ExHeader ACI for {caller}: need one of {sorted(candidates)}")
        for extra in sorted(cia_services - rsf_services):
            errors.append(f"extra service in CIA ExHeader ACI not in app.rsf: {extra}")
        for missing in sorted(rsf_services - cia_services):
            errors.append(f"service in app.rsf missing from CIA ExHeader ACI: {missing}")

    # 2. SVC access parity.
    rsf_svcs = set(rsf.svcs.values())
    for addr, fn in funcs.items():
        name = addr_to_name.get(addr, fn.raw_name)
        for num in fn.svcs:
            if 0x01 <= num <= 0x7F:
                if num not in rsf_svcs:
                    errors.append(f"SVC {num:#x} in {name} missing from app.rsf SystemCallAccess")
                if cia is not None and num not in cia.svcs:
                    errors.append(f"SVC {num:#x} in {name} missing from CIA ExHeader")
            elif (name, num) not in ALLOWED_CUSTOM_SVCS:
                errors.append(f"disallowed custom SVC {num:#x} in {name}")

    # 3. __stacksize__ parity.
    if "__stacksize__" not in all_by_name:
        errors.append("__stacksize__ symbol missing from ELF")
    else:
        elf_stack = elf.read_u32(all_by_name["__stacksize__"][0][0])
        if elf_stack != rsf.stack_size:
            errors.append(f"__stacksize__ in ELF ({elf_stack:#x}) != app.rsf StackSize ({rsf.stack_size:#x})")
        if cia is not None and elf_stack != cia.stack_size:
            errors.append(f"__stacksize__ in ELF ({elf_stack:#x}) != CIA ExHeader StackSize ({cia.stack_size:#x})")

    # 4. Old 3DS 64 MiB RAM footprint & zero .debug_*.
    text_sz = elf.text_size()
    if text_sz > MAX_TEXT_BYTES:
        errors.append(f".text size {text_sz} B exceeds 5.0 MiB ceiling ({MAX_TEXT_BYTES} B)")
    load_sz = elf.pt_load_memsz()
    if load_sz > MAX_PT_LOAD_BYTES:
        errors.append(f"PT_LOAD total {load_sz} B exceeds 6.5 MiB ceiling ({MAX_PT_LOAD_BYTES} B)")
    if "__ctru_linear_heap_size" not in all_by_name:
        errors.append("__ctru_linear_heap_size symbol missing from ELF")
    else:
        lin_sz = elf.read_u32(all_by_name["__ctru_linear_heap_size"][0][0])
        if lin_sz != LINEAR_HEAP_BYTES:
            errors.append(f"__ctru_linear_heap_size is {lin_sz:#x}, expected {LINEAR_HEAP_BYTES:#x}")
    debug_secs = elf.debug_sections()
    if debug_secs:
        errors.append(f"debug sections present in release ELF: {', '.join(debug_secs)}")

    # 5. ARMv6K / VFPv2 ISA & forbidden symbols.
    if elf.e_machine != elf_read.EM_ARM:
        errors.append(f"unexpected ELF machine {elf.e_machine}, expected EM_ARM ({elf_read.EM_ARM})")
    if (elf.e_flags & elf_read.EF_ARM_ABI_FLOAT_HARD) == 0:
        errors.append(f"ELF flags {elf.e_flags:#x} missing EF_ARM_ABI_FLOAT_HARD")
    fp_arch = elf.fp_arch()
    if fp_arch != "VFPv2":
        errors.append(f".ARM.attributes Tag_FP_arch is {fp_arch!r}, expected 'VFPv2'")
    v7_hits = [f"{addr_to_name.get(a, fn.raw_name)}: {ins}" for a, fn in funcs.items() for ins in fn.v7_ops]
    for hit in v7_hits[:10]:
        errors.append(f"ARMv7-only instruction in ARMv6K binary: {hit}")
    if len(v7_hits) > 10:
        errors.append(f"... plus {len(v7_hits) - 10} more ARMv7-only instructions")
    for sym in sorted(FORBIDDEN_SYMBOLS & set(all_by_name)):
        errors.append(f"forbidden symbol linked into ELF: {sym}")

    # 6. The process ends with its memory mapped.
    errors.extend(check_exit(elf, funcs, addr_to_name, all_by_name))

    return errors


def read_programs(elf_bytes, dsx_bytes=None, cia=None):
    """The program as built and as each package holds it, by label."""
    programs = {"app.elf": elf_bytes}
    if dsx_bytes is not None:
        programs["kgb.3dsx"] = dsx_bytes
    code = cia.exefs.get(".code") if cia is not None else None
    if code is not None:
        programs["kgb.cia:.code"] = cia_read.decompress_blz(code) if cia.is_code_compressed else code
    return programs


def check_version(programs, version):
    """Finds programs of another build: each names its own version once, for its User-Agent."""
    named = version.encode("ascii")
    return [f"{label}: does not name version {version}" for label, blob in programs.items() if named not in blob]


def check_privacy(elf_bytes, allowed_emails, dsx_bytes=None, cia=None, zip_path=None):
    """Scans ELF, 3DSX, decompressed CIA ExeFS `.code` and release ZIP text members."""
    errors = []
    for label, blob in read_programs(elf_bytes, dsx_bytes, cia).items():
        errors.extend(scan_blob(label, blob, allowed_emails))
    if cia is not None and ".code" not in cia.exefs:
        errors.append("CIA ExeFS missing .code entry")
    if zip_path is not None:
        with zipfile.ZipFile(zip_path) as zf:
            names = set(zf.namelist())
            for member in ZIP_TEXT_MEMBERS:
                if member not in names:
                    continue
                text = zf.read(member).decode("utf-8", errors="replace")
                check_mail = member != "THIRD-PARTY.md"
                errors.extend(scan_strings(f"zip:{member}", text.splitlines(), allowed_emails, check_emails=check_mail))
    return errors


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--elf", required=True, help="Path to app.elf")
    parser.add_argument("--rsf", default=os.path.join(ROOT, "app/meta/app.rsf"), help="Path to app.rsf")
    parser.add_argument("--cia", help="Optional path to kgb.cia")
    parser.add_argument("--3dsx", dest="dsx", help="Optional path to kgb.3dsx")
    parser.add_argument("--zip", dest="zip_path", help="Optional path to release zip")
    parser.add_argument("--version", help="Optional version each program must name")
    parser.add_argument("--root", default=ROOT, help="Repository root")
    args = parser.parse_args(argv)

    with open(args.elf, "rb") as handle:
        elf_bytes = handle.read()
    elf = elf_read.Elf32(elf_bytes)
    addr_to_name, all_by_name = elf_read.read_nm(args.elf)
    funcs = elf_read.parse_disasm(elf_read.read_objdump(args.elf))
    with open(args.rsf, encoding="utf-8") as handle:
        rsf = cia_read.parse_rsf(handle.read())

    cia = None
    if args.cia:
        with open(args.cia, "rb") as handle:
            cia = cia_read.parse_cia(handle.read())
    dsx_bytes = None
    if args.dsx:
        with open(args.dsx, "rb") as handle:
            dsx_bytes = handle.read()

    allowed_emails = load_root_ca_emails(args.root)
    errors = known_names.Rules(sys.modules[__name__]).settle(addr_to_name, all_by_name)
    errors.extend(check_elf_and_rsf(elf, funcs, addr_to_name, all_by_name, rsf, cia=cia))
    errors.extend(check_privacy(elf_bytes, allowed_emails, dsx_bytes=dsx_bytes, cia=cia, zip_path=args.zip_path))
    if args.version:
        errors.extend(check_version(read_programs(elf_bytes, dsx_bytes, cia), args.version))

    if errors:
        for err in errors:
            print(f"check_binary: FAIL: {err}", file=sys.stderr)
        return 1
    print(f"check_binary: OK (.text={elf.text_size() / 1048576:.2f} MiB, PT_LOAD={elf.pt_load_memsz() / 1048576:.2f} MiB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
