"""Unit tests for `tools/check_package.py` and `tools/cia_read.py`."""

import hashlib
import os
import shutil
import struct
import tracemalloc
import unittest
import zipfile
import zlib

import check_package
import cia_read

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SCRATCH = os.path.join(ROOT, "target", "check-package-unit")


def make_smdh(short="KGB", long_title="Konsole Governance Bundle", pub="haritos90", region=cia_read.SMDH_REGION_FREE):
    buf = bytearray(cia_read.SMDH_SIZE)
    buf[0:4] = b"SMDH"
    base = 8 + 0x200
    s_bytes = short.encode("utf-16-le")
    l_bytes = long_title.encode("utf-16-le")
    p_bytes = pub.encode("utf-16-le")
    buf[base : base + len(s_bytes)] = s_bytes
    buf[base + 0x80 : base + 0x80 + len(l_bytes)] = l_bytes
    buf[base + 0x180 : base + 0x180 + len(p_bytes)] = p_bytes
    struct.pack_into("<I", buf, cia_read.SMDH_REGION_AT, region)
    return bytes(buf)


def make_3dsx(smdh_bytes):
    hdr = bytearray(44)
    hdr[0:4] = b"3DSX"
    struct.pack_into("<HHII", hdr, 4, 44, 0, 0, 0)
    struct.pack_into("<II", hdr, 32, 44, len(smdh_bytes))
    return bytes(hdr) + smdh_bytes


def make_banner(channels=2, frames=32, sample_rate=32000, loop=0, silent=False):
    """Builds a minimal CBMD banner ending with a PCM16 CWAV sound."""
    info_size = ((0x20 + channels * 28) + 0x1F) & ~0x1F
    data_size = 0x20 + channels * frames * 2
    file_size = 0x40 + info_size + data_size
    cwav = bytearray(file_size)
    cwav[0:4] = b"CWAV"
    struct.pack_into("<HHIIHH", cwav, 4, 0xFEFF, 0x40, 0x02010000, file_size, 2, 0)
    struct.pack_into("<HHIIHHII", cwav, 0x14, 0x7000, 0, 0x40, info_size, 0x7001, 0, 0x40 + info_size, data_size)
    cwav[0x40:0x44] = b"INFO"
    struct.pack_into("<IBBHIIIII", cwav, 0x44, info_size, 1, loop, 0, sample_rate, 0, frames, 0, channels)
    table_at = 0x40 + 0x1C
    for ch in range(channels):
        ref_off = 4 + channels * 8 + ch * 20
        struct.pack_into("<HHI", cwav, table_at + 4 + ch * 8, 0x7100, 0, ref_off)
        struct.pack_into("<HHIHHI", cwav, table_at + ref_off, 0x1F00, 0, 0x18 + ch * frames * 2, 0, 0, 0xFFFFFFFF)
    data_off = 0x40 + info_size
    cwav[data_off : data_off + 4] = b"DATA"
    struct.pack_into("<I", cwav, data_off + 4, data_size)
    if not silent:
        sample = struct.pack("<h", 8192)
        cwav[data_off + 0x20 :] = sample * (channels * frames)
    cbmd = bytearray(0x90)
    cbmd[0:4] = b"CBMD"
    struct.pack_into("<I", cbmd, 0x84, 0x90)
    return bytes(cbmd + cwav)


def make_cia(
    title_id=0x000400000F3D5E00,
    product_code="CTR-H-KGB",
    tmd_version=559,
    ticket_version=559,
    ticket_id=0x0000006875623364,
    stack_size=0x40000,
    services=("APT:U", "ndm:u"),
    svcs=(1, 3),
    smdh_bytes=None,
    banner_bytes=None,
    code_bytes=b"CODE",
    corrupt_exefs_hash=False,
):
    smdh_bytes = smdh_bytes if smdh_bytes is not None else make_smdh()
    banner_bytes = banner_bytes if banner_bytes is not None else make_banner()
    hdr_sz = cia_read.CIA_HEADER_SIZE
    cert_sz = 0x40
    tik_sz = 0x140 + 0x100
    tmd_sz = 0x140 + 0xC0

    # Build ExHeader (0x800).
    exhdr = bytearray(0x800)
    exhdr[0:3] = b"kgb"
    exhdr[cia_read.EXHDR_SCI_FLAGS_AT] = 0x00  # uncompressed .code for unit fixture
    struct.pack_into("<I", exhdr, cia_read.EXHDR_STACK_SIZE_AT, stack_size)
    for i, svc in enumerate(services):
        raw = svc.encode("ascii")[:8]
        exhdr[cia_read.EXHDR_SERVICES_AT + i * 8 : cia_read.EXHDR_SERVICES_AT + i * 8 + len(raw)] = raw
    # Encode SVC descriptors (24 bits per group).
    groups = {}
    for num in svcs:
        groups[num // 24] = groups.get(num // 24, 0) | (1 << (num % 24))
    for slot, (grp, mask) in enumerate(sorted(groups.items())):
        cap = 0xF0000000 | (grp << 24) | mask
        struct.pack_into("<I", exhdr, cia_read.EXHDR_KERNEL_CAPS_AT + slot * 4, cap)

    # Build ExeFS (0x200 header + aligned payloads).
    entries = [(".code", code_bytes), ("banner", banner_bytes), ("icon", smdh_bytes), ("logo", b"LOGO")]
    ef_hdr = bytearray(0x200)
    ef_body = bytearray()
    for i, (name, blob) in enumerate(entries):
        off = len(ef_body)
        ef_body.extend(blob)
        pad = (0x200 - len(blob) % 0x200) % 0x200
        ef_body.extend(b"\x00" * pad)
        raw_name = name.encode("ascii")[:8]
        ef_hdr[i * 16 : i * 16 + len(raw_name)] = raw_name
        struct.pack_into("<II", ef_hdr, i * 16 + 8, off, len(blob))
        digest = bytearray(hashlib.sha256(blob).digest())
        if corrupt_exefs_hash and name == ".code":
            digest[0] ^= 0xFF
        ef_hdr[0xC0 + (9 - i) * 32 : 0xC0 + (10 - i) * 32] = digest
    exefs = bytes(ef_hdr + ef_body)

    # Build NCCH header (0x200) + ExHeader (0x800) + ExeFS.
    ncch = bytearray(0x200)
    ncch[cia_read.NCCH_MAGIC_AT : cia_read.NCCH_MAGIC_AT + 4] = b"NCCH"
    p_bytes = product_code.encode("ascii")
    ncch[cia_read.NCCH_PRODUCT_AT : cia_read.NCCH_PRODUCT_AT + len(p_bytes)] = p_bytes
    struct.pack_into("<I", ncch, cia_read.NCCH_EXHDR_SIZE_AT, 0x400)
    exefs_off_units = (0x200 + len(exhdr)) // cia_read.MEDIA_UNIT
    exefs_sz_units = len(exefs) // cia_read.MEDIA_UNIT
    struct.pack_into("<II", ncch, cia_read.NCCH_EXEFS_OFFSET_AT, exefs_off_units, exefs_sz_units)
    content = bytes(ncch) + bytes(exhdr) + exefs

    meta = bytearray(cia_read.META_ICON_AT + len(smdh_bytes))
    meta[cia_read.META_ICON_AT : cia_read.META_ICON_AT + len(smdh_bytes)] = smdh_bytes

    tik = bytearray(tik_sz)
    struct.pack_into(">I", tik, 0, 0x10004)
    struct.pack_into(">Q", tik, 0x140 + cia_read.TICKET_ID_AT, ticket_id)
    struct.pack_into(">Q", tik, 0x140 + cia_read.TICKET_TITLE_AT, title_id)
    struct.pack_into(">H", tik, 0x140 + cia_read.TICKET_VERSION_AT, ticket_version)

    tmd = bytearray(tmd_sz)
    struct.pack_into(">I", tmd, 0, 0x10004)
    struct.pack_into(">Q", tmd, 0x140 + cia_read.TMD_TITLE_AT, title_id)
    struct.pack_into(">H", tmd, 0x140 + cia_read.TMD_VERSION_AT, tmd_version)

    tik_off = cia_read.align64(hdr_sz) + cia_read.align64(cert_sz)
    tmd_off = tik_off + cia_read.align64(tik_sz)
    cnt_off = tmd_off + cia_read.align64(tmd_sz)
    meta_off = cnt_off + cia_read.align64(len(content))

    out = bytearray(meta_off + len(meta))
    struct.pack_into("<IHHIIIIQ", out, 0, hdr_sz, 0, 0, cert_sz, tik_sz, tmd_sz, len(meta), len(content))
    out[tik_off : tik_off + tik_sz] = tik
    out[tmd_off : tmd_off + tmd_sz] = tmd
    out[cnt_off : cnt_off + len(content)] = content
    out[meta_off : meta_off + len(meta)] = meta
    return bytes(out)


def _png_chunk(kind, body, bad_crc=False):
    crc = zlib.crc32(kind + body) & 0xFFFFFFFF
    if bad_crc:
        crc ^= 0x1
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", crc)


def _png_from_chunks(*chunks):
    return check_package.PNG_SIGNATURE + b"".join(chunks)


def make_qr_png(width=360, height=360, bit_depth=8, color_type=0, idat=None, include_iend=True, bad_crc=False):
    ihdr = struct.pack(">IIBBBBB", width, height, bit_depth, color_type, 0, 0, 0)
    if idat is None:
        raw = (b"\x00" + b"\xff" * width) * height
        idat_body = zlib.compress(raw)
    else:
        idat_body = idat
    parts = [check_package.PNG_SIGNATURE, _png_chunk(b"IHDR", ihdr, bad_crc=bad_crc)]
    if idat_body is not False:
        parts.append(_png_chunk(b"IDAT", idat_body))
    if include_iend:
        parts.append(_png_chunk(b"IEND", b""))
    return b"".join(parts)


def write_package_dir(
    folder,
    version="0.34.15",
    cia_kwargs=None,
    smdh_kwargs=None,
    banner_bytes=None,
    zip_mode=0o644,
    zip_skew=False,
    qr_files=None,
):
    os.makedirs(folder, exist_ok=True)
    smdh = make_smdh(**(smdh_kwargs or {}))
    bnr = banner_bytes if banner_bytes is not None else make_banner()
    dsx = make_3dsx(smdh)
    cia = make_cia(smdh_bytes=smdh, banner_bytes=bnr, **(cia_kwargs or {}))
    files = {
        "kgb.smdh": smdh,
        "kgb.bnr": bnr,
        "kgb.3dsx": dsx,
        "kgb.cia": cia,
        "LICENSE": b"GPL-3.0\n",
        "README.md": b"# KGB\n",
        "THIRD-PARTY.md": b"# Credits\n",
        "build-info.txt": f"KGB\t{version}\n".encode("ascii"),
    }
    qr_blobs = {name: make_qr_png() for name in check_package.QR_PNG_FILES} if qr_files is None else qr_files
    for name, blob in {**files, **qr_blobs}.items():
        with open(os.path.join(folder, name), "wb") as handle:
            handle.write(blob)
    sha = hashlib.sha256(cia).hexdigest()
    with open(os.path.join(folder, "version.txt"), "w", encoding="utf-8") as handle:
        handle.write(f"{version}\t{sha}\n")
    zip_path = os.path.join(folder, f"kgb-{version}.zip")
    with zipfile.ZipFile(zip_path, "w") as zf:
        for i, name in enumerate(check_package.ZIPPED_FILES):
            stamp = (2026, 12, 20, 12, 0, 2 if (zip_skew and i == 1) else 0)
            info = zipfile.ZipInfo(name, date_time=stamp)
            info.external_attr = (0o100000 | zip_mode) << 16
            zf.writestr(info, files[name])


class BlzAndHelpers(unittest.TestCase):
    def test_decompress_blz_handles_literals_and_backrefs(self):
        # 16 copies of "ABC" (48 bytes) compressed backwards:
        # 3 literals ('C','B','A') + 3 backrefs of len=15, disp=3 (hi=0xC0, lo=0x00), flags=0b0001_1100.
        stream = bytes([0x00, 0xC0, 0x00, 0xC0, 0x00, 0xC0, ord("A"), ord("B"), ord("C"), 0x1C])
        hdr_len = 8
        buf_top = len(stream) + hdr_len
        inc_size = 48 - buf_top
        footer = struct.pack("<II", (hdr_len << 24) | buf_top, inc_size)
        self.assertEqual(cia_read.decompress_blz(stream + footer), b"ABC" * 16)

    def test_parses_repo_version_ticket_id_and_smdh_titles(self):
        version = cia_read.read_workspace_version(os.path.join(ROOT, "Cargo.toml"))
        self.assertGreater(cia_read.pack_title_version(version), 0)
        self.assertEqual(cia_read.read_app_ticket_id(os.path.join(ROOT, "server/src/titles/tickets.rs")), 0x6875623364)
        titles = check_package.parse_makefile_smdh_titles(os.path.join(ROOT, "Makefile"))
        self.assertEqual(titles, ("KGB", "Konsole Governance Bundle", "haritos90"))


class PackageIntegrity(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH, exist_ok=True)
        self.addCleanup(shutil.rmtree, SCRATCH, True)
        self.rsf = cia_read.RsfInfo(
            product_code="CTR-H-KGB",
            unique_id=0xF3D5E,
            stack_size=0x40000,
            services=["APT:U", "ndm:u"],
            svcs={"ControlMemory": 1, "ExitProcess": 3},
        )

    def test_valid_package_passes(self):
        out_dir = os.path.join(SCRATCH, "good")
        write_package_dir(out_dir)
        errors = check_package.check_package(
            out_dir,
            self.rsf,
            version="0.34.15",
            title_version=559,
            ticket_id=0x6875623364,
            smdh_titles=("KGB", "Konsole Governance Bundle", "haritos90"),
        )
        self.assertEqual(errors, [])

    def test_catches_cia_metadata_exefs_and_exheader_mismatches(self):
        out_dir = os.path.join(SCRATCH, "bad-cia")
        write_package_dir(
            out_dir,
            cia_kwargs={
                "tmd_version": 558,
                "ticket_version": 557,
                "ticket_id": 0x1234,
                "product_code": "CTR-H-BAD",
                "services": ("APT:U", "http:C"),
                "stack_size": 0x20000,
                "svcs": (1,),
                "corrupt_exefs_hash": True,
            },
        )
        errors = check_package.check_package(out_dir, self.rsf, "0.34.15", 559, 0x6875623364)
        joined = "\n".join(errors)
        self.assertIn("TMD version", joined)
        self.assertIn("Ticket version", joined)
        self.assertIn("Ticket ID", joined)
        self.assertIn("ProductCode", joined)
        self.assertIn("ServiceAccessControl mismatch", joined)
        self.assertIn("StackSize", joined)
        self.assertIn("missing SVCs", joined)
        self.assertIn("ExeFS SHA-256 mismatch", joined)

    def test_catches_zip_mode_timestamp_and_smdh_region_errors(self):
        out_dir = os.path.join(SCRATCH, "bad-zip")
        write_package_dir(out_dir, smdh_kwargs={"region": 0x00000002}, zip_mode=0o755, zip_skew=True)
        errors = check_package.check_package(out_dir, self.rsf, "0.34.15", 559, 0x6875623364, require_sig=True)
        joined = "\n".join(errors)
        self.assertIn("region lockout", joined)
        self.assertIn("non-uniform entry timestamps", joined)
        self.assertIn("mode is 0o755", joined)
        self.assertIn("missing required signature", joined)

    def test_catches_invalid_signatures_and_extra_cia_svcs(self):
        out_dir = os.path.join(SCRATCH, "bad-sig")
        write_package_dir(out_dir, cia_kwargs={"svcs": (1, 3, 9)})
        sig_path = os.path.join(out_dir, "version.txt.sig")
        with open(sig_path, "wb") as handle:
            handle.write(b"\x00" * 63)
        errors = check_package.check_package(out_dir, self.rsf, "0.34.15", 559, 0x6875623364, require_sig=True)
        joined = "\n".join(errors)
        self.assertIn("signature is 63 B, expected 64 B", joined)
        self.assertIn("grants extra SVCs not in app.rsf", joined)

        with open(sig_path, "wb") as handle:
            handle.write(b"\x00" * 64)
        errors = check_package.check_package(out_dir, self.rsf, "0.34.15", 559, 0x6875623364, require_sig=True)
        joined = "\n".join(errors)
        self.assertIn("Ed25519 verification failed", joined)

    def test_catches_mono_or_invalid_cia_banner_cwav(self):
        cases = [
            ("mono", make_banner(channels=1), "must be stereo"),
            ("looping", make_banner(loop=1), "must not loop"),
            ("too-long", make_banner(frames=32000 * 3 + 16), "exceeds 3.0 s"),
            ("silent", make_banner(silent=True), "silent CWAV channel"),
        ]
        for label, bad_bnr, expected in cases:
            out_dir = os.path.join(SCRATCH, f"banner-{label}")
            write_package_dir(out_dir, banner_bytes=bad_bnr)
            errors = check_package.check_package(out_dir, self.rsf, "0.34.15", 559, 0x6875623364)
            joined = "\n".join(errors)
            self.assertIn("kgb.cia ExeFS banner CWAV invalid", joined, label)
            self.assertIn(expected, joined, label)

    def test_catches_missing_qr_pngs(self):
        for missing in check_package.QR_PNG_FILES:
            out_dir = os.path.join(SCRATCH, f"missing-{missing}")
            write_package_dir(out_dir)
            os.remove(os.path.join(out_dir, missing))
            errors = check_package.check_package(out_dir, self.rsf, "0.34.15", 559, 0x6875623364)
            joined = "\n".join(errors)
            self.assertIn("missing package artifact", joined)
            self.assertIn(missing, joined)

    def test_catches_corrupt_qr_pngs(self):
        cases = [
            ("bad-sig", b"not-a-png", "missing PNG signature"),
            ("non-square", make_qr_png(width=360, height=320), "PNG is not square"),
            ("too-small", make_qr_png(width=128, height=128), "outside 200..=1024 px"),
            ("too-large", make_qr_png(width=1200, height=1200), "outside 200..=1024 px"),
            ("rgb", make_qr_png(color_type=2), "expected 8-bit grayscale"),
            ("depth-16", make_qr_png(bit_depth=16), "expected 8-bit grayscale"),
            ("empty-idat", make_qr_png(idat=b""), "empty IDAT payload"),
            ("bad-zlib", make_qr_png(idat=b"corrupt"), "corrupt IDAT zlib stream"),
            ("bad-crc", make_qr_png(bad_crc=True), "corrupt CRC"),
            ("no-iend", make_qr_png(include_iend=False), "missing IEND chunk"),
        ]
        for label, blob, expected in cases:
            out_dir = os.path.join(SCRATCH, f"qr-{label}")
            write_package_dir(out_dir, qr_files={"kgb-cia-qr.png": blob, "kgb-3dsx-qr.png": make_qr_png()})
            errors = check_package.check_package(out_dir, self.rsf, "0.34.15", 559, 0x6875623364)
            joined = "\n".join(errors)
            self.assertIn("kgb-cia-qr.png", joined, label)
            self.assertIn(expected, joined, label)

    def test_hardened_qr_png_checks(self):
        side = 360
        ihdr = _png_chunk(b"IHDR", struct.pack(">IIBBBBB", side, side, 8, 0, 0, 0, 0))
        valid_raw = (b"\x00" + b"\xff" * side) * side
        valid_z = zlib.compress(valid_raw)
        valid_idat = _png_chunk(b"IDAT", valid_z)
        iend = _png_chunk(b"IEND", b"")

        # Valid split consecutive IDATs and ancillary chunks still pass.
        mid = len(valid_z) // 2
        split_ok = _png_from_chunks(
            ihdr,
            _png_chunk(b"tEXt", b"k\x00v"),
            _png_chunk(b"IDAT", valid_z[:mid]),
            _png_chunk(b"IDAT", valid_z[mid:]),
            _png_chunk(b"tEXt", b"a\x00b"),
            iend,
        )
        ok_path = os.path.join(SCRATCH, "split-ok.png")
        with open(ok_path, "wb") as handle:
            handle.write(split_ok)
        self.assertEqual(check_package.verify_qr_png(ok_path), [])

        bad_filter_raw = (b"\x00" + b"\xff" * side) * (side - 1) + (b"\x63" + b"\xff" * side)
        huge_chunk_len = check_package.PNG_SIGNATURE + struct.pack(">I4s", 0x80000000, b"IHDR") + b"\x00" * 17
        oversized_file = check_package.PNG_SIGNATURE + b"\x00" * check_package.MAX_QR_PNG_BYTES

        cases = [
            ("dup-ihdr", _png_from_chunks(ihdr, ihdr, valid_idat, iend), "duplicate IHDR chunk"),
            (
                "non-consec-idat",
                _png_from_chunks(
                    ihdr,
                    _png_chunk(b"IDAT", valid_z[:mid]),
                    _png_chunk(b"tEXt", b"gap\x00here"),
                    _png_chunk(b"IDAT", valid_z[mid:]),
                    iend,
                ),
                "non-consecutive IDAT chunk",
            ),
            ("plte", _png_from_chunks(ihdr, _png_chunk(b"PLTE", b"\x00\x00\x00"), valid_idat, iend), "critical PNG chunk b'PLTE'"),
            ("unknown-critical", _png_from_chunks(ihdr, _png_chunk(b"ZZZZ", b"abc"), valid_idat, iend), "critical PNG chunk b'ZZZZ'"),
            ("trailing-after-iend", _png_from_chunks(ihdr, valid_idat, iend) + b"tail", "trailing data after IEND"),
            ("chunk-len-overflow", huge_chunk_len, "exceeds 2147483647"),
            ("trailing-zlib", _png_from_chunks(ihdr, _png_chunk(b"IDAT", valid_z + b"JUNK"), iend), "trailing garbage after IDAT zlib stream"),
            ("truncated-zlib", _png_from_chunks(ihdr, _png_chunk(b"IDAT", valid_z[:-2]), iend), "truncated IDAT zlib stream"),
            ("bad-filter", _png_from_chunks(ihdr, _png_chunk(b"IDAT", zlib.compress(bad_filter_raw)), iend), "invalid PNG filter byte 0x63 on row 359"),
            ("oversized-file", oversized_file, f"exceeds {check_package.MAX_QR_PNG_BYTES} B limit"),
        ]
        for label, blob, expected in cases:
            path = os.path.join(SCRATCH, f"{label}.png")
            with open(path, "wb") as handle:
                handle.write(blob)
            errors = check_package.verify_qr_png(path, label)
            self.assertIn(expected, "\n".join(errors), label)

        # Oversized zlib bomb must hit the decompression cap without allocating 50 MiB.
        bomb_z = zlib.compress(b"\x00" * (50 * 1024 * 1024), level=1)
        bomb_path = os.path.join(SCRATCH, "zlib-bomb.png")
        with open(bomb_path, "wb") as handle:
            handle.write(_png_from_chunks(ihdr, _png_chunk(b"IDAT", bomb_z), iend))
        tracemalloc.start()
        try:
            errors = check_package.verify_qr_png(bomb_path, "zlib-bomb.png")
            _, peak = tracemalloc.get_traced_memory()
        finally:
            tracemalloc.stop()
        self.assertIn("decompressed IDAT exceeds expected", "\n".join(errors))
        self.assertLess(peak, 10 * 1024 * 1024)


if __name__ == "__main__":
    unittest.main()
