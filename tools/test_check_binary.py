"""Unit tests for `tools/check_binary.py`."""

import os
import shutil
import struct
import unittest
import zipfile

import check_binary
import cia_read
import elf_read

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SCRATCH = os.path.join(ROOT, "target", "check-binary-unit")


def build_arm_attributes(fp_arch_val=2):
    """Builds a minimal `.ARM.attributes` aeabi section with Tag_FP_arch."""
    body = bytes([10, fp_arch_val])
    sub = bytes([1]) + struct.pack("<I", 5 + len(body)) + body
    sec = struct.pack("<I", 4 + len(b"aeabi\x00") + len(sub)) + b"aeabi\x00" + sub
    return b"A" + sec


def build_synthetic_elf(
    rodata=b"",
    rodata_vaddr=0x200000,
    text_size=0x1000,
    pt_load_memsz=None,
    e_flags=elf_read.EF_ARM_ABI_FLOAT_HARD,
    fp_arch_val=2,
    extra_sections=(),
    rodata_name=".rodata",
):
    """Builds a valid 32-bit LE ARM ELF with `.text`, `.rodata`, `.ARM.attributes` and more.

    Each of `extra_sections` has a name, and its bytes or only their number."""
    shstr = bytearray(b"\x00")

    def add_name(name):
        pos = len(shstr)
        shstr.extend(name.encode("ascii") + b"\x00")
        return pos

    # Layout: ELF header (52) + 2 PHDRs (64) + padding to 0x100.
    ph_off = 52
    text_off = 0x100
    ro_off = text_off + 0x100
    ro_padded = rodata + b"\x00" * ((4 - len(rodata) % 4) % 4)
    attr_bytes = build_arm_attributes(fp_arch_val)
    attr_off = ro_off + max(len(ro_padded), 4)

    sec_specs = [
        ("", 0, 0, 0, 0),
        (".text", 1, 0x100000, text_off, text_size),
        (rodata_name, 1, rodata_vaddr, ro_off, len(rodata)),
        (".ARM.attributes", 0x70000003, 0, attr_off, len(attr_bytes)),
    ]
    extra_off = attr_off + len(attr_bytes)
    extra_bytes = b"".join(held for _, held in extra_sections if isinstance(held, bytes))
    for sec_name, held in extra_sections:
        is_held = isinstance(held, bytes)
        sec_specs.append((sec_name, 1, 0, extra_off if is_held else 0, len(held) if is_held else held))
        extra_off += len(held) if is_held else 0
    shstr_index = len(sec_specs)
    sec_specs.append((".shstrtab", 3, 0, 0, 0))

    name_offs = [add_name(spec[0]) if spec[0] else 0 for spec in sec_specs]
    shstr_off = attr_off + len(attr_bytes) + len(extra_bytes)
    shstr_off = (shstr_off + 3) & ~3
    sh_off = shstr_off + len(shstr)
    sh_off = (sh_off + 3) & ~3

    buf = bytearray(sh_off + len(sec_specs) * 40)
    # ELF header.
    struct.pack_into(
        "<4s5B7xHHIIIIIHHHHHH",
        buf,
        0,
        elf_read.ELF_MAGIC,
        elf_read.ELF_CLASS_32,
        elf_read.ELF_DATA_LSB,
        1,
        0,
        0,
        2,
        elf_read.EM_ARM,
        1,
        0x100000,
        ph_off,
        sh_off,
        e_flags,
        52,
        32,
        2,
        40,
        len(sec_specs),
        shstr_index,
    )
    # Program headers: .text PT_LOAD and .rodata PT_LOAD.
    text_memsz = pt_load_memsz if pt_load_memsz is not None else text_size
    struct.pack_into("<8I", buf, ph_off, 1, text_off, 0x100000, 0x100000, 0x100, text_memsz, 5, 0x1000)
    struct.pack_into("<8I", buf, ph_off + 32, 1, ro_off, rodata_vaddr, rodata_vaddr, len(rodata), len(rodata), 4, 0x1000)
    buf[ro_off : ro_off + len(rodata)] = rodata
    held = attr_bytes + extra_bytes
    buf[attr_off : attr_off + len(held)] = held
    buf[shstr_off : shstr_off + len(shstr)] = shstr

    for i, ((_name, kind, addr, off, size), name_off) in enumerate(zip(sec_specs, name_offs)):
        if i == shstr_index:
            off, size = shstr_off, len(shstr)
        struct.pack_into("<10I", buf, sh_off + i * 40, name_off, kind, 0, addr, off, size, 0, 0, 4, 0)
    return bytes(buf)


def make_blz_code(secret):
    """Builds a valid backward-LZ77 payload that decompresses to `b'A'*48 + secret`."""
    tokens = [(0, bytes([b])) for b in reversed(secret)]
    tokens.extend([(0, b"A"), (0, b"A"), (0, b"A")])
    tokens.extend([(1, bytes([0x00, 0xC0]))] * 3)  # 3 x (len=15, disp=3) = 45 'A's
    chunks = []
    for pos in range(0, len(tokens), 8):
        group = tokens[pos : pos + 8]
        flags = 0
        body = bytearray()
        for bit, (is_ref, payload) in enumerate(group):
            if is_ref:
                flags |= 1 << (7 - bit)
            body[:0] = payload
        body.append(flags)
        chunks.append(bytes(body))
    stream = b"".join(reversed(chunks))
    hdr_len = 8
    buf_top = len(stream) + hdr_len
    inc_size = (48 + len(secret)) - buf_top
    return stream + struct.pack("<II", (hdr_len << 24) | buf_top, inc_size)


def make_cia_info(services=("ndm:u", "ptm:play", "APT:U"), svcs=(1, 3, 0x3C), stack_size=0x40000, code=b"CODE", compressed=False):
    return cia_read.CiaInfo(
        tmd_title_id=0x000400000F3D5E00,
        tmd_version=559,
        ticket_id=0x6875623364,
        ticket_title_id=0x000400000F3D5E00,
        ticket_version=559,
        product_code="CTR-H-KGB",
        app_title="kgb",
        is_code_compressed=compressed,
        stack_size=stack_size,
        services=list(services),
        svcs=set(svcs),
        exefs={".code": code},
        exefs_hashes_ok={".code": True},
        meta_icon=None,
    )


def base_rsf(services=("ndm:u", "ptm:play", "APT:U"), svcs=None, stack_size=0x40000):
    return cia_read.RsfInfo(
        product_code="CTR-H-KGB",
        unique_id=0xF3D5E,
        stack_size=stack_size,
        services=list(services),
        svcs=dict(svcs or {"ControlMemory": 1, "ExitProcess": 3, "Break": 0x3C}),
    )


# The heap is mapped at the start; the app's exit leaves it mapped.
EXIT_DISASM = """
00100200 <__system_allocateHeaps>:
  100200: ebffff9a bl 100070 <svcControlMemory>
00100210 <svcExitProcess>:
  100210: ef000003 svc 0x00000003
00100220 <__libctru_exit>:
  100220: ebfffffa bl 100210 <svcExitProcess>
00100230 <__ctru_exit>:
  100230: eafffffa b 100220 <__libctru_exit>
00100300 <svcBreak>:
  100300: ef00003c svc 0x0000003c
00100310 <userAppExit>:
  100310: 0afffffa beq 100300 <svcBreak>
00100320 <__appExit>:
  100320: ebfffffa bl 100310 <userAppExit>
"""
EXIT_NAMES = {
    0x100200: "__system_allocateHeaps",
    0x100210: "svcExitProcess",
    0x100220: "__libctru_exit",
    0x100230: "__ctru_exit",
    0x100300: "svcBreak",
    0x100310: "userAppExit",
    0x100320: "__appExit",
}


class ServiceSvcAndRamChecks(unittest.TestCase):
    def _make_rodata(self):
        # 0x200000: __stacksize__ (4), 0x200004: __ctru_linear_heap_size (4)
        # 0x200008: "ndm:u\0" (padded), 0x200010: "ptm:plays\0" (padded)
        # 0x200020: "APT:S\0", 0x200028: "APT:U\0", 0x200030: table [0x200020, 0x200028, 0]
        ro = bytearray(0x40)
        struct.pack_into("<II", ro, 0x00, 0x40000, 0x400000)
        ro[0x08 : 0x08 + 6] = b"ndm:u\x00"
        ro[0x10 : 0x10 + 10] = b"ptm:plays\x00"
        ro[0x20 : 0x20 + 6] = b"APT:S\x00"
        ro[0x28 : 0x28 + 6] = b"APT:U\x00"
        struct.pack_into("<3I", ro, 0x30, 0x200020, 0x200028, 0)
        return bytes(ro)

    def _base_disasm(self):
        return """
00100000 <srvGetServiceHandle>:
  100000: e12fff1e bx lr
00100010 <ndmuInit>:
  100010: e59f1008 ldr r1, [pc, #8] @ 100020 <ndmuInit+0x10>
  100014: ebfffff9 bl 100000 <srvGetServiceHandle>
  100020: 00200008 .word 0x00200008
00100030 <ptmPlaysInit>:
  100030: e59f1008 ldr r1, [pc, #8] @ 100040 <ptmPlaysInit+0x10>
  100034: ebfffff1 bl 100000 <srvGetServiceHandle>
  100040: 00200010 .word 0x00200010
00100050 <aptSendCommand>:
  100050: e59f4008 ldr r4, [pc, #8] @ 100060 <aptSendCommand+0x10>
  100054: ebffffe9 bl 100000 <srvGetServiceHandle>
  100060: 00200030 .word 0x00200030
00100070 <svcControlMemory>:
  100070: ef000001 svc 0x00000001
00100080 <kgb_control_service>:
  100080: ef0000b0 svc 0x000000b0
""" + EXIT_DISASM

    def _base_symbols(self):
        names = {
            0x100000: "srvGetServiceHandle",
            0x100010: "ndmuInit",
            0x100030: "ptmPlaysInit",
            0x100050: "aptSendCommand",
            0x100070: "svcControlMemory",
            0x100080: "kgb_control_service",
        } | EXIT_NAMES
        all_syms = {
            "__stacksize__": [(0x200000, "R")],
            "__ctru_linear_heap_size": [(0x200004, "R")],
            "__libctru_exit": [(0x100220, "T")],
            "userAppExit": [(0x100310, "T")],
        }
        return names, all_syms

    def test_clean_elf_passes_all_checks(self):
        elf = elf_read.Elf32(build_synthetic_elf(rodata=self._make_rodata()))
        funcs = elf_read.parse_disasm(self._base_disasm())
        names, all_syms = self._base_symbols()
        errors = check_binary.check_elf_and_rsf(elf, funcs, names, all_syms, base_rsf())
        self.assertEqual(errors, [])

    def test_catches_missing_and_unused_services_and_svc_gap(self):
        elf = elf_read.Elf32(build_synthetic_elf(rodata=self._make_rodata()))
        funcs = elf_read.parse_disasm(self._base_disasm() + "\n00100090 <bad_svc>:\n  100090: ef000020 svc 0x20\n")
        names, all_syms = self._base_symbols()
        names[0x100090] = "bad_svc"
        rsf = base_rsf(services=("ptm:play", "APT:U", "http:C", "ssl:C"))
        errors = check_binary.check_elf_and_rsf(elf, funcs, names, all_syms, rsf)
        joined = "\n".join(errors)
        self.assertIn("missing service in app.rsf for ndmuInit", joined)
        self.assertIn("unused service in app.rsf ServiceAccessControl: http:C", joined)
        self.assertIn("unused service in app.rsf ServiceAccessControl: ssl:C", joined)
        self.assertIn("SVC 0x20 in bad_svc missing from app.rsf", joined)

    def test_catches_ram_debug_isa_v7_and_forbidden_symbols(self):
        ro = bytearray(self._make_rodata())
        struct.pack_into("<I", ro, 0x04, 0x200000)  # Wrong linear heap size (2 MiB).
        raw = build_synthetic_elf(
            rodata=bytes(ro),
            text_size=check_binary.MAX_TEXT_BYTES + 4,
            pt_load_memsz=check_binary.MAX_PT_LOAD_BYTES + 4,
            e_flags=0x5000200,  # soft-float ABI
            fp_arch_val=3,  # VFPv3 instead of VFPv2
            extra_sections=[(".debug_info", 64)],
        )
        elf = elf_read.Elf32(raw)
        disasm = (
            self._base_disasm()
            + "\n001000a0 <v7_fn>:\n"
            + "  1000a0: e3000000 movw r0, #1\n"
            + "  1000a4: f57ff05f dmb sy\n"
            + "  1000a8:\te7c7001f \tbfc\tr0, #0, #8\n"
        )
        funcs = elf_read.parse_disasm(disasm)
        names, all_syms = self._base_symbols()
        names[0x1000A0] = "v7_fn"
        all_syms["getaddrinfo"] = [(0x1000B0, "T")]
        all_syms["httpcInit"] = [(0x1000C0, "T")]
        all_syms["socExit"] = [(0x1000D0, "T")]
        errors = check_binary.check_elf_and_rsf(elf, funcs, names, all_syms, base_rsf())
        joined = "\n".join(errors)
        self.assertIn(".text size", joined)
        self.assertIn("PT_LOAD total", joined)
        self.assertIn("__ctru_linear_heap_size", joined)
        self.assertIn("debug sections present", joined)
        self.assertIn("EF_ARM_ABI_FLOAT_HARD", joined)
        self.assertIn("Tag_FP_arch", joined)
        self.assertIn("ARMv7-only instruction", joined)
        self.assertIn("bfc", joined)
        self.assertIn("forbidden symbol linked into ELF: getaddrinfo", joined)
        self.assertIn("forbidden symbol linked into ELF: httpcInit", joined)
        self.assertIn("forbidden symbol linked into ELF: socExit", joined)

    def test_catches_each_part_of_libctrus_condition_variable(self):
        funcs = elf_read.parse_disasm(self._base_disasm())
        elf = elf_read.Elf32(build_synthetic_elf(rodata=self._make_rodata()))
        for name in ("CondVar_Wait", "CondVar_WaitTimeout", "CondVar_WakeUp"):
            names, all_syms = self._base_symbols()
            all_syms[name] = [(0x1000B0, "T")]
            errors = check_binary.check_elf_and_rsf(elf, funcs, names, all_syms, base_rsf())
            self.assertEqual(errors, [f"forbidden symbol linked into ELF: {name}"])

    def test_catches_cia_exheader_service_svc_and_stacksize_drift(self):
        elf = elf_read.Elf32(build_synthetic_elf(rodata=self._make_rodata()))
        funcs = elf_read.parse_disasm(self._base_disasm())
        names, all_syms = self._base_symbols()
        self.assertEqual(check_binary.check_elf_and_rsf(elf, funcs, names, all_syms, base_rsf(), cia=make_cia_info()), [])

        bad_cia = make_cia_info(services=("ptm:play", "APT:U", "http:C"), svcs=(3,), stack_size=0x20000)
        errors = check_binary.check_elf_and_rsf(elf, funcs, names, all_syms, base_rsf(), cia=bad_cia)
        joined = "\n".join(errors)
        self.assertIn("missing service in CIA ExHeader ACI for ndmuInit", joined)
        self.assertIn("extra service in CIA ExHeader ACI not in app.rsf: http:C", joined)
        self.assertIn("service in app.rsf missing from CIA ExHeader ACI: ndm:u", joined)
        self.assertIn("SVC 0x1 in svcControlMemory missing from CIA ExHeader", joined)
        self.assertIn("!= CIA ExHeader StackSize", joined)

    def test_llvm_objdump_extracts_services_svcs_and_elf_pool_fallback(self):
        # Put a pool pointer at 0x20003c (in .rodata, no .word in disasm) to exercise elf.read_u32 fallback.
        ro = bytearray(self._make_rodata())
        struct.pack_into("<I", ro, 0x3C, 0x200010)
        elf = elf_read.Elf32(build_synthetic_elf(rodata=bytes(ro)))
        disasm = """
00100000 <srvGetServiceHandle>:
  100000: e12fff1e     \tbx\tlr
00100010 <ndmuInit>:
  100010: e59f1008     \tldr\tr1, [pc, #0x8]          @ 0x100020 <ndmuInit+0x10>
  100014: ebfffff9     \tbl\t0x100000 <srvGetServiceHandle>
  100020: 08 00 20 00  \t.word\t0x00200008
00100030 <ptmPlaysInit>:
  100030: e59f1000     \tldr\tr1, [pc]                @ 0x20003c <shared_pool>
  100034: ebfffff1     \tbl\t0x100000 <srvGetServiceHandle>
00100050 <aptSendCommand>:
  100050: e59f4008     \tldr\tr4, [pc, #0x8]          @ 0x100060 <aptSendCommand+0x10>
  100054: ea000000     \tb\t0x100000 <srvGetServiceHandle>
  100060: 30 00 20 00  \t.word\t0x00200030
00100070 <svcControlMemory>:
  100070: ef000001     \tsvc\t#0x1
00100080 <kgb_control_service>:
  100080: ef0000b0     \tsvc\t#0xb0
""" + EXIT_DISASM
        funcs = elf_read.parse_disasm(disasm)
        names, all_syms = self._base_symbols()
        self.assertEqual(check_binary.check_elf_and_rsf(elf, funcs, names, all_syms, base_rsf()), [])


class ExitChecks(unittest.TestCase):
    MEMORY = "\n00100070 <svcControlMemory>:\n  100070: ef000001 svc 0x00000001\n"

    def _errors(self, disasm, kinds=("T",), renamed=None, data=b""):
        elf = elf_read.Elf32(build_synthetic_elf(rodata=data))
        names = {0x100070: "svcControlMemory"} | EXIT_NAMES | (renamed or {})
        symbols = {"__libctru_exit": [(0x100220, kind) for kind in kinds], "userAppExit": [(0x100310, "T")]}
        return "\n".join(check_binary.check_exit(elf, elf_read.parse_disasm(disasm), names, symbols))

    def test_passes_the_apps_own_exit(self):
        self.assertEqual(self._errors(self.MEMORY + EXIT_DISASM), "")

    def test_catches_libctrus_weak_exit_that_unmaps_the_heap(self):
        call = "  100220: ebfffffa bl 100210"
        libctrus = EXIT_DISASM.replace(call, "  10021c: ebffff93 bl 100070 <svcControlMemory>\n" + call)
        self.assertNotEqual(libctrus, EXIT_DISASM)
        errors = self._errors(self.MEMORY + libctrus, kinds=("W",))
        self.assertIn("must be the app's own", errors)
        self.assertIn("svcControlMemory is used by ['__libctru_exit', '__system_allocateHeaps']", errors)

    def test_catches_the_heap_unmapped_by_anything_else(self):
        called = "\n00100240 <closing>:\n  100240: ebffff8a bl 100070 <svcControlMemory>\n"
        self.assertIn("used by ['__system_allocateHeaps', 'closing']", self._errors(self.MEMORY + EXIT_DISASM + called))
        held = "\n00100240 <closing>:\n  100240: 00100070 .word 0x00100070\n"
        self.assertIn("used by ['__system_allocateHeaps', 'closing']", self._errors(self.MEMORY + EXIT_DISASM + held))
        raw = "\n00100240 <closing>:\n  100240: ef000001 svc 0x00000001\n"
        self.assertIn("SVC 0x1 in closing", self._errors(self.MEMORY + EXIT_DISASM + raw))

    def test_catches_the_unmapping_calls_address_in_data(self):
        full = self.MEMORY + EXIT_DISASM
        address = struct.pack("<I", 0x100070)
        self.assertIn("kept in data at 0x200004", self._errors(full, data=bytes(4) + address))
        # The same bytes across two words name nothing.
        self.assertEqual(self._errors(full, data=bytes(2) + address + bytes(2)), "")

    def test_fails_when_a_function_it_looks_for_is_gone(self):
        full = self.MEMORY + EXIT_DISASM
        self.assertIn("found []", self._errors(full, kinds=()))
        self.assertIn("__ctru_exit does not call", self._errors(full, renamed={0x100230: "other"}))
        self.assertIn("userAppExit does not call svcBreak", self._errors(full, renamed={0x100300: "other"}))
        self.assertIn("__appExit does not call userAppExit", self._errors(full, renamed={0x100320: "other"}))
        self.assertIn("does not call svcExitProcess", self._errors(full, renamed={0x100210: "other"}))
        self.assertIn("svcControlMemory is used by []", self._errors(full, renamed={0x100070: "other"}))


class PrivacyScanChecks(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH, exist_ok=True)
        self.addCleanup(shutil.rmtree, SCRATCH, True)

    def test_catches_leaks_and_allows_sample_ip_and_root_emails(self):
        root_emails = check_binary.load_root_ca_emails(ROOT)
        self.assertTrue(root_emails)
        sample = b"sample host 192.168.1.20 mail user@example.com " + next(iter(root_emails)).encode("ascii")
        self.assertEqual(check_binary.scan_blob("clean.elf", sample, root_emails), [])

        def dotted(*octets):
            return ".".join(str(octet) for octet in octets)

        leaked = " ".join(
            [
                "/Us" + "ers/" + "alice/proj",
                "/ho" + "me/" + "bob/src",
                "C:" + "\\Us" + "ers\\" + "carol",
                dotted(10, 0, 0, 9),
                dotted(192, 168, 2, 10),
                "person" + "@" + "private.test",
                "TASK" + "-99",
            ]
        ).encode("ascii")
        hits = check_binary.scan_blob("bad.elf", leaked, root_emails)
        joined = "\n".join(hits)
        self.assertEqual(len(hits), 7, hits)
        self.assertIn("leaked host path", joined)
        self.assertIn("leaked private IP", joined)
        self.assertIn("leaked email", joined)
        self.assertIn("leaked ledger ID", joined)

    def test_scans_zip_text_members_and_skips_third_party_emails(self):
        zip_path = os.path.join(SCRATCH, "pkg.zip")
        with zipfile.ZipFile(zip_path, "w") as zf:
            zf.writestr("THIRD-PARTY.md", "Copyright someone" + "@" + "upstream.test\n")
            zf.writestr("build-info.txt", "KGB\t0.1.0\n")
            zf.writestr("README.md", "Use 192.168.1.5\n")
            zf.writestr("LICENSE", "GPL\n")
        self.assertEqual(check_binary.check_privacy(b"clean", set(), zip_path=zip_path), [])

        bad_zip = os.path.join(SCRATCH, "bad.zip")
        with zipfile.ZipFile(bad_zip, "w") as zf:
            zf.writestr("THIRD-PARTY.md", "path " + "/Us" + "ers/" + "dev/crate\n")
            zf.writestr("build-info.txt", "mail dev" + "@" + "private.test\n")
        hits = check_binary.check_privacy(b"clean", set(), zip_path=bad_zip)
        self.assertEqual(len(hits), 2, hits)

    def test_catches_3dsx_and_blz_compressed_cia_code_privacy_leaks(self):
        clean_cia = make_cia_info(code=make_blz_code(b"clean payload"), compressed=True)
        self.assertEqual(check_binary.check_privacy(b"clean", set(), dsx_bytes=b"clean", cia=clean_cia), [])

        leaked_path = ("/Us" + "ers/" + "alice/proj").encode("ascii")
        blz_code = make_blz_code(b" " + leaked_path + b" ")
        self.assertNotIn(leaked_path, blz_code)  # Proves BLZ decompression is required.
        bad_cia = make_cia_info(code=blz_code, compressed=True)
        bad_dsx = ("host " + ".".join(str(n) for n in (10, 0, 0, 9))).encode("ascii")
        hits = check_binary.check_privacy(b"clean", set(), dsx_bytes=bad_dsx, cia=bad_cia)
        joined = "\n".join(hits)
        self.assertIn("kgb.3dsx: leaked private IP", joined)
        self.assertIn("kgb.cia:.code: leaked host path", joined)

    def test_catches_a_program_of_another_version_in_any_package(self):
        def errors(elf, dsx, code):
            cia = make_cia_info(code=make_blz_code(code), compressed=True)
            return check_binary.check_version(check_binary.read_programs(elf, dsx, cia), "1.2.3")

        # What lies beside the text in a program may end in a digit.
        new, old = b"0001.2.3-url", b"0001.2.2-url"
        self.assertEqual(errors(new, new, new), [])
        for at, label in enumerate(("app.elf", "kgb.3dsx", "kgb.cia:.code")):
            programs = [old if place == at else new for place in range(3)]
            self.assertEqual(errors(*programs), [f"{label}: does not name version 1.2.3"])

    def test_allows_upstream_devkitarm_path_in_binaries_only(self):
        toolchain = "/ho" + "me/davem/projects/devkitpro/buildscripts/newlib/file.c"
        private = "/ho" + "me/davem/private/secret.rs"
        self.assertEqual(check_binary.scan_blob("clean.elf", toolchain.encode("ascii"), set()), [])
        self.assertEqual(len(check_binary.scan_blob("bad.elf", private.encode("ascii"), set())), 1)

        zip_path = os.path.join(SCRATCH, "toolchain.zip")
        with zipfile.ZipFile(zip_path, "w") as zf:
            zf.writestr("README.md", toolchain + "\n")
        hits = check_binary.check_privacy(b"clean", set(), zip_path=zip_path)
        self.assertEqual(len(hits), 1, hits)


if __name__ == "__main__":
    unittest.main()
