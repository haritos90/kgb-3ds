"""Tests the banner's turning 3D model: tools/banner*.py.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import functools
import math
import os
import shutil
import struct
import subprocess
import unittest
import wave
import zlib

import banner
import banner_art
import banner_cgfx
import banner_read

HERE = os.path.dirname(os.path.abspath(__file__))

META = os.path.join(HERE, "..", "app", "meta")
PARTS = os.path.join(META, "banner")
SOUND = os.path.join(META, "banner.wav")
SCRATCH = os.path.join(HERE, "..", "target", "banner-tool-unit")
PICTURES = os.path.join(HERE, "..", "target", "banner-art-unit")
README_PICTURE = os.path.join(HERE, "..", "docs", "banner.png")
# What the HOME Menu draws over the top screen: status bar, hint bar, camera hint.
STATUS_BAR_END, HINT_BAR_START = 19, 218
CAMERA_HINT = (318, 194)
EYE_DISTANCE = 9.4
CLOSE = 1e-4


def png(width, height, rows, colour=banner_art.PNG_RGBA):
    """A PNG of `rows`, each a filter type and its unfiltered bytes."""

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    raw, above = b"", bytes(width * banner_art.BYTES_PER_PIXEL)
    for kind, line in rows:
        raw += bytes([kind]) + filtered(kind, line, above)
        above = line
    header = struct.pack(">IIBBBBB", width, height, banner_art.PNG_DEPTH, colour, 0, 0, 0)
    body = chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")
    return banner_art.PNG_SIGNATURE + body


def filtered(kind, line, above):
    """`line` filtered as the PNG standard writes it."""
    step, out = banner_art.BYTES_PER_PIXEL, bytearray()
    for i, value in enumerate(line):
        left = line[i - step] if i >= step else 0
        corner = above[i - step] if i >= step else 0
        guess = left + above[i] - corner
        nearest = sorted(((abs(guess - left), 0, left), (abs(guess - above[i]), 1, above[i]), (abs(guess - corner), 2, corner)))
        predictor = (0, left, above[i], (left + above[i]) // 2, nearest[0][2])[kind]
        out.append((value - predictor) & 0xFF)
    return bytes(out)


def layers():
    return {part.name: banner_art.read_png(os.path.join(PARTS, f"{part.name}.png")) for part in banner.PARTS}


@functools.cache
def built_model():
    data = banner.build(PARTS)
    return data, banner_read.read(data)


def triangle_normal(a, b, c):
    ux, uy, uz = b.x - a.x, b.y - a.y, b.z - a.z
    vx, vy, vz = c.x - a.x, c.y - a.y, c.z - a.z
    return uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx


def projected(vertex, degrees, eye):
    turn = math.radians(degrees)
    cos, sin = math.cos(turn), math.sin(turn)
    wx = vertex.x * cos + vertex.z * sin
    wz = -vertex.x * sin + vertex.z * cos
    depth = banner.CAMERA_DISTANCE - wz
    sx = banner.SCREEN[0] / 2 + banner.FOCAL_PIXELS * (wx - eye) / depth + banner.FOCAL_PIXELS * eye / banner.CAMERA_DISTANCE
    sy = banner.SCREEN[1] / 2 - banner.FOCAL_PIXELS * (vertex.y - banner.CAMERA_HEIGHT) / depth
    return sx, sy, depth


class Reading(unittest.TestCase):
    def test_every_filter_type_reads_back(self):
        width = 3
        lines = [bytes((row * 37 + i * 11) % 256 for i in range(width * banner_art.BYTES_PER_PIXEL)) for row in range(5)]
        path = os.path.join(PICTURES, "filters.png")
        os.makedirs(PICTURES, exist_ok=True)
        self.addCleanup(shutil.rmtree, PICTURES, True)
        with open(path, "wb") as file:
            file.write(png(width, len(lines), list(enumerate(lines))))
        picture = banner_art.read_png(path)
        self.assertEqual((picture.width, picture.height), (width, len(lines)))
        self.assertEqual(bytes(picture.pixels), b"".join(lines))

    def test_a_picture_without_alpha_is_refused(self):
        path = os.path.join(PICTURES, "rgb.png")
        os.makedirs(PICTURES, exist_ok=True)
        self.addCleanup(shutil.rmtree, PICTURES, True)
        with open(path, "wb") as file:
            file.write(png(1, 1, [(0, bytes(4))], colour=2))
        with self.assertRaises(ValueError):
            banner_art.read_png(path)

    def test_lz11_copies_back_references(self):
        packed = bytes([banner.LZ11, 9, 0, 0, 0b00010000]) + b"abc" + bytes([0x50, 0x02])
        self.assertEqual(banner.unpack_lz11(packed), b"abcabcabc")


class Texture(unittest.TestCase):
    def test_texels_go_in_tiles_in_morton_order(self):
        picture = banner_art.Picture(8, 8, bytearray(8 * 8 * 4))
        for x, y, value in ((1, 0, 255), (0, 1, 128), (2, 0, 17)):
            picture.pixels[picture.at(x, y)] = value
        texels = struct.unpack("<64H", banner_art.rgba4444(picture))
        self.assertEqual((texels[1] >> 12, texels[2] >> 12, texels[4] >> 12), (15, 8, 1))

    def test_rgb8_stores_bgr_in_morton_tiles(self):
        picture = banner_art.Picture(8, 8, bytearray(8 * 8 * 4))
        picture.pixels[picture.at(1, 0) : picture.at(1, 0) + 4] = bytes([10, 20, 30, 255])
        picture.pixels[picture.at(0, 1) : picture.at(0, 1) + 4] = bytes([40, 50, 60, 255])
        raw = banner_art.rgb8(picture)
        self.assertEqual(raw[3:6], bytes([30, 20, 10]))
        self.assertEqual(raw[6:9], bytes([60, 50, 40]))

    def test_an_enlarged_picture_saves_and_reads_back(self):
        picture = banner_art.Picture(2, 2, bytearray([200, 10, 20, 255, 0, 0, 0, 0, 1, 2, 3, 255, 9, 8, 7, 255]))
        path = os.path.join(PICTURES, "saved.png")
        os.makedirs(PICTURES, exist_ok=True)
        self.addCleanup(shutil.rmtree, PICTURES, True)
        banner_art.write_png(path, banner_art.enlarged(picture, 3))
        saved = banner_art.read_png(path)
        self.assertEqual((saved.width, saved.height), (6, 6))
        for y in range(6):
            for x in range(6):
                at, source = saved.at(x, y), picture.at(x // 3, y // 3)
                self.assertEqual(saved.pixels[at : at + 4], picture.pixels[source : source + 4], f"{x}, {y}")

    def test_clear_texels_take_a_colour_their_opaque_neighbours_have(self):
        picture = banner_art.Picture(4, 4, bytearray(4 * 4 * 4))
        picture.pixels[picture.at(1, 1) : picture.at(1, 1) + 4] = bytes([200, 10, 20, 255])
        picture.pixels[picture.at(2, 1) : picture.at(2, 1) + 4] = bytes([10, 200, 20, 255])
        banner_art.bleed(picture)
        for y in range(4):
            for x in range(4):
                near = [(x + dx, y + dy) for dx, dy in banner_art.NEIGHBOURS if 0 <= x + dx < 4 and 0 <= y + dy < 4]
                colours = {bytes(picture.pixels[picture.at(*n) : picture.at(*n) + 3]) for n in near if picture.is_opaque(*n)}
                if colours and not picture.is_opaque(x, y):
                    self.assertIn(bytes(picture.pixels[picture.at(x, y) : picture.at(x, y) + 3]), colours)

    def test_plate_shadows_under_parts_and_bleeds_rim_into_corners(self):
        pictures = layers()
        ground = pictures[banner.PLATE]
        plated = banner_art.plate_picture(pictures, banner.PLATE)
        rim = banner_art.rim_colour(ground)
        shadowed = set().union(*(banner_art.footprint(ground, pictures[p.name]) for p in banner.PARTS if p.name != banner.PLATE))
        self.assertGreater(len(shadowed), 0)
        for x, y in list(shadowed)[:32]:
            at = ground.at(x, y)
            before = bytes(ground.pixels[at : at + 3])
            after = bytes(plated.pixels[at : at + 3])
            self.assertLess(sum(after), sum(before))
            want = bytes(round(v * banner_art.SHADOW_SHADE) for v in before)
            self.assertEqual(after, want)
        bled = 0
        for y in range(ground.height):
            for x in range(ground.width):
                if not ground.is_opaque(x, y):
                    rgb = bytes(plated.pixels[plated.at(x, y) : plated.at(x, y) + 3])
                    self.assertIn(rgb, (b"\x00\x00\x00", rim))
                    bled += rgb == rim
        self.assertGreater(bled, 0)


class Parts(unittest.TestCase):
    def test_every_part_is_the_banner_size_and_on_the_plate(self):
        pictures = layers()
        plate = pictures[banner.PLATE]
        for name, picture in pictures.items():
            self.assertEqual((picture.width, picture.height), (banner.BANNER_WIDTH, banner.BANNER_HEIGHT), name)
            box = banner_art.extent(picture)
            for y in range(box.top, box.bottom):
                for x in range(box.left, box.right):
                    if picture.is_opaque(x, y):
                        self.assertTrue(plate.is_opaque(x, y), f"{name} at {x}, {y}")

    def test_seen_straight_on_each_texel_is_its_nearest_part(self):
        pictures, seen = layers(), banner.flat(PARTS)
        nearest_first = sorted(banner.PARTS, key=lambda part: part.height, reverse=True)
        self.assertEqual((seen.width, seen.height), (banner.BANNER_WIDTH * banner.FLAT_SCALE, banner.BANNER_HEIGHT * banner.FLAT_SCALE))
        covered = 0
        for y in range(banner.BANNER_HEIGHT):
            for x in range(banner.BANNER_WIDTH):
                over = [pictures[part.name] for part in nearest_first if pictures[part.name].is_opaque(x, y)]
                covered += len(over) > 1
                at = seen.at(x * banner.FLAT_SCALE, y * banner.FLAT_SCALE)
                want = over[0].pixels[over[0].at(x, y) :][:4] if over else bytes(4)
                self.assertEqual(seen.pixels[at : at + 4], want, f"{x}, {y}")
        self.assertGreater(covered, 0)

    def test_the_readme_picture_is_the_card_seen_straight_on(self):
        kept, seen = banner_art.read_png(README_PICTURE), banner.flat(PARTS)
        again = "python3 -I -B tools/banner.py flat app/meta/banner docs/banner.png"
        self.assertEqual((kept.width, kept.height), (seen.width, seen.height), again)
        self.assertEqual(kept.pixels, seen.pixels, again)

    def test_the_atlas_keeps_each_part_and_shades_its_side(self):
        pictures = layers()
        art = banner_art.atlas(pictures, banner.stands(), banner.PLATE)
        self.assertEqual((art.picture.width, art.picture.height), (banner_art.ATLAS_WIDTH, banner_art.ATLAS_HEIGHT))
        for name, cell in art.fronts.items():
            for shade, place in ((1.0, cell), (banner_art.SIDE_SHADE, art.sides.get(name))):
                if place is None:
                    continue
                source = pictures[name]
                for y in range(place.box.top, place.box.bottom):
                    for x in range(place.box.left, place.box.right):
                        at = source.at(x, y)
                        if source.is_opaque(x, y):
                            to = art.picture.at(place.x + x - place.box.left, place.y + y - place.box.top)
                            want = bytes(round(value * shade) for value in source.pixels[at : at + 3]) + b"\xff"
                            self.assertEqual(bytes(art.picture.pixels[to : to + 4]), want, f"{name} at {x}, {y}")


class Geometry(unittest.TestCase):
    def test_both_faces_are_present_unmirrored_and_face_outward(self):
        _, found = built_model()
        plate, _, standing = found.shapes
        half = banner.CARD_THICKNESS / 2
        for shape in (plate, standing):
            front_tris, back_tris = 0, 0
            for i in range(0, len(shape.indices), 3):
                a, b, c = (shape.vertices[k] for k in shape.indices[i : i + 3])
                _, _, nz = triangle_normal(a, b, c)
                if a.z > 0:
                    self.assertGreater(nz, 0.0)
                    front_tris += 1
                else:
                    self.assertLess(nz, 0.0)
                    back_tris += 1
            self.assertGreater(front_tris, 0)
            self.assertEqual(front_tris, back_tris)
        # Un-mirrored: front left (-x) has low u; back viewer-left (+x) also has low u.
        front_pts = [v for v in plate.vertices if v.z > 0]
        back_pts = [v for v in plate.vertices if v.z < 0]
        self.assertAlmostEqual(min(front_pts, key=lambda v: v.x).u, max(back_pts, key=lambda v: v.x).u, delta=CLOSE)
        self.assertAlmostEqual(max(front_pts, key=lambda v: v.x).u, min(back_pts, key=lambda v: v.x).u, delta=CLOSE)
        self.assertLess(min(front_pts, key=lambda v: v.x).u, max(front_pts, key=lambda v: v.x).u)
        # Standing parts reach their farthest height on both sides of the slab.
        top_height = max(part.height for part in banner.PARTS)
        self.assertAlmostEqual(max(v.z for v in standing.vertices), half + top_height, delta=CLOSE)
        self.assertAlmostEqual(min(v.z for v in standing.vertices), -(half + top_height), delta=CLOSE)

    def test_edge_is_closed_and_faces_outward(self):
        _, found = built_model()
        plate, rim, _ = found.shapes
        zs = [v.z for v in rim.vertices]
        self.assertAlmostEqual(max(zs) - min(zs), banner.CARD_THICKNESS, delta=CLOSE)
        # Every rim perimeter point matches a plate perimeter vertex.
        plate_ring = {(round(v.x, 4), round(v.y, 4)) for v in plate.vertices if (v.x, v.y) != (0.0, banner.CAMERA_HEIGHT)}
        rim_ring = {(round(v.x, 4), round(v.y, 4)) for v in rim.vertices}
        self.assertEqual(rim_ring, plate_ring)
        for i in range(0, len(rim.indices), 3):
            a, b, c = (rim.vertices[k] for k in rim.indices[i : i + 3])
            nx, ny, nz = triangle_normal(a, b, c)
            self.assertAlmostEqual(nz, 0.0, delta=CLOSE)
            cx = (a.x + b.x + c.x) / 3
            cy = (a.y + b.y + c.y) / 3 - banner.CAMERA_HEIGHT
            self.assertGreater(nx * cx + ny * cy, 0.0)

    def test_turn_stays_behind_near_plane_and_clear_of_home_menu(self):
        _, found = built_model()
        vertices = [v for shape in found.shapes for v in shape.vertices]
        self.assertLess(banner.reach(vertices), banner.CAMERA_DISTANCE - banner.NEAR_PLANE)
        for degrees in range(0, 360, 5):
            for eye in (0.0, -EYE_DISTANCE / 2, EYE_DISTANCE / 2):
                for vertex in vertices:
                    sx, sy, depth = projected(vertex, degrees, eye)
                    self.assertGreater(depth, banner.NEAR_PLANE)
                    self.assertTrue(0 <= sx < banner.SCREEN[0] and STATUS_BAR_END <= sy < HINT_BAR_START, (degrees, eye, sx, sy))
                    self.assertFalse(sx >= CAMERA_HINT[0] and sy >= CAMERA_HINT[1], (degrees, eye, sx, sy))


class Model(unittest.TestCase):
    def test_bone_disables_billboard_and_stays_at_origin(self):
        data, found = built_model()
        self.assertEqual(found.bone.billboard, 0)
        self.assertEqual(found.bone.flags, 0x19F)
        self.assertEqual(found.bone.translation, (0.0, 0.0, 0.0))
        # Turning on YAxial billboarding or shifting bone flags fails check_model.
        block = struct.unpack_from("<H", data, banner_read.HEADER_SIZE_AT)[0]
        model_at = banner_read.entries(data, block + 8)[0][1]
        bone_at = banner_read.entries(data, banner_read.target(data, model_at + banner_read.MODEL_SKELETON) + banner_read.SKELETON_BONES)[0][1]
        for offset, bad in ((banner_read.BONE_BILLBOARD, 5), (banner_read.BONE_FLAGS_AT, 0x1DC)):
            broken = bytearray(data)
            struct.pack_into("<I", broken, bone_at + offset, bad)
            with self.assertRaises(ValueError):
                banner.check_model(bytes(broken))
        shifted = bytearray(data)
        struct.pack_into("<f", shifted, bone_at + banner_read.BONE_TRANSLATION + 4, 1.0)
        with self.assertRaises(ValueError):
            banner.check_model(bytes(shifted))

    def test_counts_bounding_boxes_and_indices_stay_within_limits(self):
        data, found = built_model()
        self.assertEqual(len(found.shapes), 3)
        self.assertEqual([m.name for m in found.materials], ["mt_faces", "mt_rim", "mt_parts"])
        self.assertEqual([m.is_translucent for m in found.materials], [False, False, True])
        for shape in found.shapes:
            self.assertLessEqual(len(shape.vertices), 256)
            self.assertEqual(len(shape.indices) % 3, 0)
            self.assertLess(max(shape.indices), len(shape.vertices))
            for axis in range(3):
                low, high = min(v[axis] for v in shape.vertices), max(v[axis] for v in shape.vertices)
                self.assertAlmostEqual(shape.box_centre[axis], (low + high) / 2, places=4)
                self.assertAlmostEqual(shape.box_size[axis], high - low, places=4)
        # Non-byte indices fail the reader.
        block = struct.unpack_from("<H", data, banner_read.HEADER_SIZE_AT)[0]
        model_at = banner_read.entries(data, block + 8)[0][1]
        shape_at = banner_read.items(data, model_at + banner_read.MODEL_SHAPES)[0]
        prim_set = banner_read.items(data, shape_at + banner_read.SHAPE_SETS)[0]
        prim = banner_read.items(data, prim_set + banner_read.SET_PRIMITIVES)[0]
        idx_stream = banner_read.items(data, prim)[0]
        broken = bytearray(data)
        struct.pack_into("<I", broken, idx_stream + banner_read.INDEX_FORMAT, banner_cgfx.UNSIGNED_BYTE + 2)
        with self.assertRaises(ValueError):
            banner.check_model(bytes(broken))
        # Over 256 vertices in one shape fails check_model.
        too_many = [banner_cgfx.Vertex(0.0, banner.CAMERA_HEIGHT, 0.0, 0.0, 0.0)] * (banner.MOST_VERTICES + 1)
        bad_part = banner_cgfx.Part(
            too_many, [0, 1, 2], "mt_big",
            banner_cgfx.Texture("COMMON1", 8, 8, banner_cgfx.RGB8, bytes(8 * 8 * 3)), False,
        )
        with self.assertRaises(ValueError):
            banner.check_model(banner_cgfx.model_file([bad_part]))

    def test_imag_and_textures_are_128_byte_aligned_and_under_limit(self):
        data, found = built_model()
        self.assertLessEqual(len(data), 512 * 1024)
        self.assertEqual((found.imag + 8) % 128, 0)
        want = {
            "COMMON1": (banner.BANNER_WIDTH, banner.BANNER_HEIGHT, banner_cgfx.RGB8),
            "COMMON2": (banner_art.EDGE_SIDE, banner_art.EDGE_SIDE, banner_cgfx.RGB8),
            "COMMON3": (banner_art.ATLAS_WIDTH, banner_art.ATLAS_HEIGHT, banner_cgfx.RGBA4),
        }
        self.assertEqual(set(found.textures), set(want))
        for name, (width, height, kind) in want.items():
            image = found.textures[name]
            self.assertEqual((image.width, image.height, image.kind), (width, height, kind), name)
            self.assertEqual(image.at % 128, 0, name)
        # Moving a texture pointer off 128 bytes fails check_model.
        block = struct.unpack_from("<H", data, banner_read.HEADER_SIZE_AT)[0]
        txob_at = banner_read.entries(data, block + 0x10)[0][1]
        img_at = banner_read.target(data, txob_at + banner_read.TEXTURE_IMAGE)
        ptr_at = img_at + banner_read.IMAGE_DATA + 4
        broken = bytearray(data)
        struct.pack_into("<i", broken, ptr_at, struct.unpack_from("<i", data, ptr_at)[0] + 16)
        with self.assertRaises(ValueError):
            banner.check_model(bytes(broken))

    def test_patricia_dictionaries_and_empty_animations(self):
        names = ["COMMON1", "COMMON2", "COMMON3", "mt_faces", "mt_rim", "mt_parts"]
        nodes = banner_cgfx.tree(names)
        for index, name in enumerate(names, 1):
            self.assertEqual(banner_cgfx.lookup(nodes, name), index)
        self.assertEqual(banner_cgfx.lookup(nodes, "MISSING"), 0)
        data, _ = built_model()
        # Non-zero animation dictionary count in DATA fails the reader.
        block = struct.unpack_from("<H", data, banner_read.HEADER_SIZE_AT)[0]
        broken = bytearray(data)
        struct.pack_into("<I", broken, block + 8 + 8 * 9, 1)
        with self.assertRaises(ValueError):
            banner.check_model(bytes(broken))


@unittest.skipUnless(shutil.which("bannertool"), "no bannertool")
class Banner(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)
        flat, model, made = (os.path.join(SCRATCH, name) for name in ("flat.bnr", "banner.cgfx", "banner.bnr"))
        run = ["bannertool", "makebanner", "-a", SOUND, "-o"]
        subprocess.run([*run, flat, "-i", os.path.join(PARTS, f"{banner.PLATE}.png")], check=True, capture_output=True)
        with open(flat, "rb") as file:
            cls.flat = file.read()
        cls.model = banner.build(PARTS)
        with open(model, "wb") as file:
            file.write(cls.model)
        subprocess.run([*run, made, "-ci", model], check=True, capture_output=True)
        with open(made, "rb") as file:
            cls.banner = file.read()

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(SCRATCH, ignore_errors=True)

    def test_the_banner_holds_the_model_and_a_whole_sound(self):
        found = banner.check(self.banner, self.model)
        sound = banner.word(self.banner, banner.CBMD_SOUND)
        info = banner.check_sound(self.banner)
        self.assertEqual(self.banner[:4], banner.CBMD_MAGIC)
        self.assertEqual(sound % banner.SOUND_ALIGN, 0)
        self.assertEqual(self.banner[sound:], self.flat[banner.word(self.flat, banner.CBMD_SOUND) :])
        self.assertEqual((info.encoding, info.loop, info.channels, info.sample_rate), (1, 0, 2, 32000))
        self.assertEqual(info.file_size % 4, 0)
        self.assertEqual([((8 + off) % 32) for off in info.offsets], [0, 0])
        self.assertEqual(len(found.shapes), 3)

    def test_another_model_fails_the_check(self):
        with self.assertRaises(ValueError):
            banner.check(self.banner, banner.common_model(self.flat))

    def test_bad_cwav_headers_and_silence_fail_the_check(self):
        sound = banner.word(self.banner, banner.CBMD_SOUND)
        info_off, data_off, data_size = (banner.word(self.banner, sound + at) for at in (0x18, 0x24, 0x28))
        ch1_at = sound + info_off + 0x1C + banner.word(self.banner, sound + info_off + 0x2C) + 4

        def patched(edits, extra=b""):
            buf = bytearray(self.banner + extra)
            for at, fmt, val in edits:
                struct.pack_into(fmt, buf, at, val)
            return bytes(buf)

        silent = bytearray(self.banner)
        silent[sound + data_off + 0x20 :] = bytes(data_size - 0x20)
        cases = (
            ("mono", patched([(sound + info_off + 0x1C, "<I", 1)])),
            (
                "unaligned-size",
                patched(
                    [(sound + 0x0C, "<I", len(self.banner) - sound + 2), (sound + 0x28, "<I", data_size + 2), (sound + data_off + 4, "<I", data_size + 2)],
                    b"\x00\x00",
                ),
            ),
            ("too-long", patched([(sound + info_off + 0x14, "<I", 32000 * 3 + 16)])),
            ("looping", patched([(sound + info_off + 0x09, "<B", 1)])),
            ("unaligned-ch1", patched([(ch1_at, "<I", banner.word(self.banner, ch1_at) + 2)])),
            ("silent", bytes(silent)),
        )
        for label, broken in cases:
            with self.subTest(label), self.assertRaises(ValueError):
                banner.check(broken, self.model)


def decode_morse(samples, rate):
    """Decodes Morse KGB letters from signed 16-bit PCM samples."""
    code, unit = {"-.-": "K", "--.": "G", "-...": "B"}, 0.056
    win = int(rate * 0.006)
    thresh = (0.55 * 0.35 * 32767) ** 2 * win
    sq = [sample * sample for sample in samples]
    half, acc, loud = win // 2, sum(sq[:win]), [False] * len(samples)
    for i in range(half, len(samples) - (win - half)):
        loud[i] = acc > thresh
        acc += sq[i + (win - half)] - sq[i - half]
    edges = [i for i in range(len(loud) + 1) if (loud[i] if i < len(loud) else False) != (loud[i - 1] if i > 0 else False)]
    marks, text = "", ""
    for i in range(0, len(edges), 2):
        marks += "-" if (edges[i + 1] - edges[i]) / rate > 2 * unit else "."
        gap = (edges[i + 2] - edges[i + 1]) / rate if i + 2 < len(edges) else 1.0
        if gap > 2 * unit:
            text, marks = text + code.get(marks, "?"), ""
    return text


class Sound(unittest.TestCase):
    def test_the_sound_is_short_clean_stereo_morse_pcm(self):
        with wave.open(SOUND, "rb") as sound:
            self.assertEqual((sound.getnchannels(), sound.getsampwidth(), sound.getframerate()), (2, 2, 32000))
            frames, rate = sound.getnframes(), sound.getframerate()
            self.assertEqual(frames % 16, 0)
            duration = frames / rate
            self.assertGreaterEqual(duration, 1.5)
            self.assertLessEqual(duration, 3.0)
            samples = struct.unpack(f"<{frames * 2}h", sound.readframes(frames))
        left, right = samples[0::2], samples[1::2]
        self.assertEqual(left, right)
        peak = max(abs(sample) for sample in left)
        self.assertGreater(peak, 16000)
        self.assertLess(peak, 26000)
        self.assertEqual(max(abs(sample) for sample in left[:200]), 0)
        self.assertEqual(max(abs(sample) for sample in left[-200:]), 0)
        self.assertEqual((decode_morse(left, rate), decode_morse(right, rate)), ("KGB", "KGB"))


if __name__ == "__main__":
    unittest.main()
