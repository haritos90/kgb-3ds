"""Verifies built 3DS release packages: CIA, 3DSX, SMDH, QR PNGs, version.txt and ZIP.

Usage: python3 -I -B tools/check_package.py --out out [--rsf app/meta/app.rsf] [--version VER]
"""

import argparse
import hashlib
import os
import re
import struct
import subprocess
import sys
import zipfile
import zlib

# Run with -I, Python leaves the tool's own folder off the path.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import banner
import cia_read

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)

REQUIRED_EXEFS = {".code", "banner", "icon", "logo"}
ZIPPED_FILES = ("kgb.3dsx", "kgb.cia", "LICENSE", "README.md", "THIRD-PARTY.md", "build-info.txt")
QR_PNG_FILES = ("kgb-cia-qr.png", "kgb-3dsx-qr.png")
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
PNG_GRAYSCALE = 0
PNG_BIT_DEPTH = 8
PNG_MAX_CHUNK_LEN = 0x7FFFFFFF
PNG_MAX_FILTER = 4
MAX_QR_PNG_BYTES = 2 * 1024 * 1024
QR_MIN_PX = 200
QR_MAX_PX = 1024
ED25519_SIG_BYTES = 64


def parse_makefile_smdh_titles(makefile_path):
    """Reads `(short, long, publisher)` from `smdhtool --create` in `Makefile`."""
    with open(makefile_path, encoding="utf-8") as handle:
        text = handle.read()
    match = re.search(r'smdhtool\s+--create\s+"([^"]+)"\s+"([^"]+)"\s+"([^"]+)"', text)
    if not match:
        raise ValueError(f"smdhtool --create line not found in {makefile_path}")
    return match.group(1), match.group(2), match.group(3)


def verify_signature(version_path, sig_path, pub_key_path):
    """Verifies a 64-byte Ed25519 signature over `version.txt` via openssl."""
    with open(sig_path, "rb") as handle:
        sig = handle.read()
    if len(sig) != ED25519_SIG_BYTES:
        return [f"{sig_path}: signature is {len(sig)} B, expected {ED25519_SIG_BYTES} B"]
    result = subprocess.run(
        [
            "openssl",
            "pkeyutl",
            "-verify",
            "-pubin",
            "-inkey",
            pub_key_path,
            "-rawin",
            "-in",
            version_path,
            "-sigfile",
            sig_path,
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        detail = (result.stderr or result.stdout).strip()
        return [f"{sig_path}: Ed25519 verification failed: {detail}"]
    return []


def verify_qr_png(path, label=None):
    """Validates a square 8-bit grayscale release QR PNG with strict chunk and zlib checks."""
    name = label or os.path.basename(path)
    size = os.path.getsize(path)
    if size > MAX_QR_PNG_BYTES:
        return [f"{name}: PNG size {size} B exceeds {MAX_QR_PNG_BYTES} B limit"]
    with open(path, "rb") as handle:
        data = handle.read(MAX_QR_PNG_BYTES + 1)
    if len(data) > MAX_QR_PNG_BYTES:
        return [f"{name}: PNG size exceeds {MAX_QR_PNG_BYTES} B limit"]
    if len(data) < len(PNG_SIGNATURE) or data[: len(PNG_SIGNATURE)] != PNG_SIGNATURE:
        return [f"{name}: missing PNG signature"]

    offset = len(PNG_SIGNATURE)
    ihdr = None
    idat = bytearray()
    idat_state = 0
    saw_iend = False
    while offset < len(data):
        if offset + 12 > len(data):
            return [f"{name}: truncated PNG chunk header at offset {offset}"]
        length, kind = struct.unpack_from(">I4s", data, offset)
        if length > PNG_MAX_CHUNK_LEN:
            return [f"{name}: PNG {kind!r} chunk length {length} exceeds {PNG_MAX_CHUNK_LEN}"]
        if not all((65 <= byte <= 90) or (97 <= byte <= 122) for byte in kind):
            return [f"{name}: invalid PNG chunk type {kind!r}"]
        body_start = offset + 8
        body_end = body_start + length
        if body_end + 4 > len(data):
            return [f"{name}: truncated PNG {kind!r} chunk at offset {offset}"]
        body = data[body_start:body_end]
        expected_crc = struct.unpack_from(">I", data, body_end)[0]
        actual_crc = zlib.crc32(kind + body) & 0xFFFFFFFF
        if actual_crc != expected_crc:
            return [f"{name}: corrupt CRC in {kind!r} chunk"]
        if ihdr is None:
            if kind != b"IHDR" or length != 13:
                return [f"{name}: first chunk must be 13-byte IHDR, got {kind!r} ({length} B)"]
            ihdr = struct.unpack(">IIBBBBB", body)
        elif kind == b"IHDR":
            return [f"{name}: duplicate IHDR chunk"]
        elif kind == b"IDAT":
            if idat_state == 2:
                return [f"{name}: non-consecutive IDAT chunk"]
            idat_state = 1
            idat.extend(body)
        elif kind == b"IEND":
            if length != 0:
                return [f"{name}: IEND chunk has non-zero length {length}"]
            saw_iend = True
            offset = body_end + 4
            break
        else:
            if (kind[0] & 0x20) == 0:
                return [f"{name}: unsupported critical PNG chunk {kind!r}"]
            if idat_state == 1:
                idat_state = 2
        offset = body_end + 4

    if ihdr is None:
        return [f"{name}: missing IHDR chunk"]
    if not saw_iend:
        return [f"{name}: missing IEND chunk"]
    if offset != len(data):
        return [f"{name}: unexpected trailing data after IEND ({len(data) - offset} B)"]

    width, height, bit_depth, color_type, compression, filter_method, interlace = ihdr
    errors = []
    if width != height:
        errors.append(f"{name}: PNG is not square ({width}x{height})")
    if not (QR_MIN_PX <= width <= QR_MAX_PX and QR_MIN_PX <= height <= QR_MAX_PX):
        errors.append(f"{name}: PNG dimensions {width}x{height} outside {QR_MIN_PX}..={QR_MAX_PX} px")
    if bit_depth != PNG_BIT_DEPTH or color_type != PNG_GRAYSCALE:
        errors.append(
            f"{name}: PNG format is {bit_depth}-bit color_type={color_type}, expected 8-bit grayscale (color_type=0)"
        )
    if (compression, filter_method, interlace) != (0, 0, 0):
        errors.append(f"{name}: unsupported PNG IHDR flags ({compression}, {filter_method}, {interlace})")
    if not idat:
        errors.append(f"{name}: empty IDAT payload")
    elif not errors:
        expected_raw = height * (1 + width)
        decompressor = zlib.decompressobj()
        try:
            raw = decompressor.decompress(bytes(idat), expected_raw + 1)
        except zlib.error as err:
            errors.append(f"{name}: corrupt IDAT zlib stream: {err}")
        else:
            if decompressor.unconsumed_tail or len(raw) > expected_raw:
                errors.append(f"{name}: decompressed IDAT exceeds expected {expected_raw} B")
            elif not decompressor.eof:
                errors.append(f"{name}: truncated IDAT zlib stream")
            elif decompressor.unused_data:
                errors.append(f"{name}: trailing garbage after IDAT zlib stream ({len(decompressor.unused_data)} B)")
            elif len(raw) != expected_raw:
                errors.append(f"{name}: decompressed IDAT is {len(raw)} B, expected {expected_raw} B")
            else:
                stride = 1 + width
                for row in range(height):
                    filter_byte = raw[row * stride]
                    if filter_byte > PNG_MAX_FILTER:
                        errors.append(f"{name}: invalid PNG filter byte {filter_byte:#x} on row {row}")
                        break
    return errors


def check_package(
    out_dir,
    rsf,
    version,
    title_version,
    ticket_id,
    smdh_titles=None,
    zip_name=None,
    pub_key_path=None,
    require_sig=False,
):
    """Validates `kgb.smdh`, `kgb.3dsx`, `kgb.cia`, QR PNGs, `version.txt` (+`.sig`) and release ZIP."""
    errors = []

    smdh_path = os.path.join(out_dir, "kgb.smdh")
    bnr_path = os.path.join(out_dir, "kgb.bnr")
    dsx_path = os.path.join(out_dir, "kgb.3dsx")
    cia_path = os.path.join(out_dir, "kgb.cia")
    ver_path = os.path.join(out_dir, "version.txt")
    sig_path = os.path.join(out_dir, "version.txt.sig")
    zip_path = os.path.join(out_dir, zip_name or f"kgb-{version}.zip")
    qr_paths = [os.path.join(out_dir, name) for name in QR_PNG_FILES]

    for required in (smdh_path, bnr_path, dsx_path, cia_path, ver_path, zip_path, *qr_paths):
        if not os.path.isfile(required):
            errors.append(f"missing package artifact: {required}")
    if errors:
        return errors

    with open(smdh_path, "rb") as handle:
        smdh_bytes = handle.read()
    with open(bnr_path, "rb") as handle:
        bnr_bytes = handle.read()
    with open(dsx_path, "rb") as handle:
        dsx_bytes = handle.read()
    with open(cia_path, "rb") as handle:
        cia_bytes = handle.read()

    # 1. SMDH icon checks.
    try:
        smdh = cia_read.parse_smdh(smdh_bytes)
        if smdh.region_lockout != cia_read.SMDH_REGION_FREE:
            errors.append(f"kgb.smdh region lockout is {smdh.region_lockout:#x}, expected region-free 0xffffffff")
        if smdh_titles is not None:
            want_short, want_long, want_pub = smdh_titles
            if (smdh.short_title, smdh.long_title, smdh.publisher) != (want_short, want_long, want_pub):
                errors.append(
                    f"kgb.smdh English titles {(smdh.short_title, smdh.long_title, smdh.publisher)!r} "
                    f"!= expected {(want_short, want_long, want_pub)!r}"
                )
        elif not (smdh.short_title and smdh.long_title and smdh.publisher):
            errors.append("kgb.smdh has empty English title fields")
    except ValueError as err:
        errors.append(f"kgb.smdh: {err}")

    # 2. 3DSX header & embedded SMDH checks.
    try:
        dsx = cia_read.parse_3dsx(dsx_bytes)
        if dsx.smdh != smdh_bytes:
            errors.append("kgb.3dsx embedded SMDH differs from out/kgb.smdh")
    except ValueError as err:
        errors.append(f"kgb.3dsx: {err}")

    # 3. CIA header, TMD, Ticket, NCCH, ExHeader and ExeFS checks.
    try:
        cia = cia_read.parse_cia(cia_bytes)
        want_tid = rsf.title_id
        if cia.tmd_title_id != want_tid:
            errors.append(f"kgb.cia TMD TitleID {cia.tmd_title_id:016x} != expected {want_tid:016x}")
        if cia.ticket_title_id != want_tid:
            errors.append(f"kgb.cia Ticket TitleID {cia.ticket_title_id:016x} != expected {want_tid:016x}")
        if cia.product_code != rsf.product_code:
            errors.append(f"kgb.cia ProductCode {cia.product_code!r} != app.rsf {rsf.product_code!r}")
        if cia.tmd_version != title_version:
            errors.append(f"kgb.cia TMD version {cia.tmd_version} != TITLE_VERSION {title_version}")
        if cia.ticket_version != title_version:
            errors.append(f"kgb.cia Ticket version {cia.ticket_version} != TITLE_VERSION {title_version}")
        if cia.ticket_id != ticket_id:
            errors.append(f"kgb.cia Ticket ID {cia.ticket_id:#x} != expected {ticket_id:#x}")

        missing_ef = sorted(REQUIRED_EXEFS - set(cia.exefs))
        if missing_ef:
            errors.append(f"kgb.cia ExeFS missing entries: {', '.join(missing_ef)}")
        for name, ok in sorted(cia.exefs_hashes_ok.items()):
            if not ok:
                errors.append(f"kgb.cia ExeFS SHA-256 mismatch for {name}")
        if cia.exefs.get("icon") != smdh_bytes:
            errors.append("kgb.cia ExeFS icon differs from out/kgb.smdh")
        if cia.meta_icon != smdh_bytes:
            errors.append("kgb.cia Meta icon differs from out/kgb.smdh")
        cia_banner = cia.exefs.get("banner")
        if cia_banner != bnr_bytes:
            errors.append("kgb.cia ExeFS banner differs from out/kgb.bnr")
        if cia_banner is not None:
            try:
                banner.check_sound(cia_banner)
            except ValueError as err:
                errors.append(f"kgb.cia ExeFS banner CWAV invalid: {err}")

        rsf_services = {svc[:8] for svc in rsf.services}
        cia_services = {svc[:8] for svc in cia.services}
        if cia_services != rsf_services:
            missing = sorted(rsf_services - cia_services)
            extra = sorted(cia_services - rsf_services)
            errors.append(f"kgb.cia ExHeader ServiceAccessControl mismatch (missing={missing}, extra={extra})")
        if cia.stack_size != rsf.stack_size:
            errors.append(f"kgb.cia ExHeader StackSize {cia.stack_size:#x} != app.rsf {rsf.stack_size:#x}")
        rsf_svc_set = set(rsf.svcs.values())
        missing_svcs = sorted(rsf_svc_set - cia.svcs)
        if missing_svcs:
            errors.append(f"kgb.cia ExHeader missing SVCs declared in app.rsf: {missing_svcs}")
        extra_svcs = sorted(cia.svcs - rsf_svc_set)
        if extra_svcs:
            errors.append(f"kgb.cia ExHeader grants extra SVCs not in app.rsf: {extra_svcs}")
    except ValueError as err:
        errors.append(f"kgb.cia: {err}")

    # 4. version.txt and optional Ed25519 signature checks.
    cia_sha = hashlib.sha256(cia_bytes).hexdigest()
    with open(ver_path, encoding="utf-8") as handle:
        ver_text = handle.read()
    expected_ver_line = f"{version}\t{cia_sha}\n"
    if ver_text != expected_ver_line:
        errors.append(f"version.txt content {ver_text!r} != expected {expected_ver_line!r}")

    has_sig = os.path.isfile(sig_path)
    if require_sig and not has_sig:
        errors.append(f"missing required signature: {sig_path}")
    elif has_sig:
        key_path = pub_key_path or os.path.join(HERE, "release.pub")
        errors.extend(verify_signature(ver_path, sig_path, key_path))

    # 5. Release ZIP checks: exact file set, mode 0644, uniform timestamp, byte-equal payloads.
    try:
        with zipfile.ZipFile(zip_path) as zf:
            infos = zf.infolist()
            names = [info.filename for info in infos]
            if set(names) != set(ZIPPED_FILES) or len(names) != len(ZIPPED_FILES):
                errors.append(f"{zip_path}: entries {sorted(names)} != expected {sorted(ZIPPED_FILES)}")
            timestamps = {info.date_time for info in infos}
            if len(timestamps) > 1:
                errors.append(f"{zip_path}: non-uniform entry timestamps: {sorted(timestamps)}")
            for info in infos:
                mode = (info.external_attr >> 16) & 0o777
                if mode != 0o644:
                    errors.append(f"{zip_path}: {info.filename} mode is {oct(mode)}, expected 0o644")
                if info.filename not in ZIPPED_FILES:
                    continue
                disk_path = os.path.join(out_dir, info.filename)
                if os.path.isfile(disk_path):
                    with open(disk_path, "rb") as handle:
                        if zf.read(info.filename) != handle.read():
                            errors.append(f"{zip_path}: {info.filename} payload differs from {disk_path}")
                else:
                    errors.append(f"{zip_path}: cannot compare {info.filename}, missing {disk_path}")
    except zipfile.BadZipFile as err:
        errors.append(f"{zip_path}: bad zip: {err}")

    # 6. Release QR PNG checks.
    for name in QR_PNG_FILES:
        errors.extend(verify_qr_png(os.path.join(out_dir, name), name))

    return errors


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default=os.path.join(ROOT, "out"), help="Output directory")
    parser.add_argument("--rsf", default=os.path.join(ROOT, "app/meta/app.rsf"), help="Path to app.rsf")
    parser.add_argument("--root", default=ROOT, help="Repository root")
    parser.add_argument("--version", help="Expected version string (default: from Cargo.toml)")
    parser.add_argument("--title-version", type=int, help="Expected 16-bit TITLE_VERSION")
    parser.add_argument("--zip", dest="zip_name", help="ZIP filename inside --out")
    parser.add_argument("--pub-key", default=os.path.join(HERE, "release.pub"), help="Ed25519 public key PEM")
    parser.add_argument("--require-sig", action="store_true", help="Fail if version.txt.sig is absent")
    args = parser.parse_args(argv)

    version = args.version or cia_read.read_workspace_version(os.path.join(args.root, "Cargo.toml"))
    title_version = args.title_version if args.title_version is not None else cia_read.pack_title_version(version)
    ticket_id = cia_read.read_app_ticket_id(os.path.join(args.root, "server/src/titles/tickets.rs"))
    smdh_titles = parse_makefile_smdh_titles(os.path.join(args.root, "Makefile"))
    with open(args.rsf, encoding="utf-8") as handle:
        rsf = cia_read.parse_rsf(handle.read())

    errors = check_package(
        out_dir=args.out,
        rsf=rsf,
        version=version,
        title_version=title_version,
        ticket_id=ticket_id,
        smdh_titles=smdh_titles,
        zip_name=args.zip_name,
        pub_key_path=args.pub_key,
        require_sig=args.require_sig,
    )
    if errors:
        for err in errors:
            print(f"check_package: FAIL: {err}", file=sys.stderr)
        return 1
    print(f"check_package: OK (v{version}, TITLE_VERSION={title_version})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
