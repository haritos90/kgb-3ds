"""Tests the banner's PNG reading and texture packing: tools/banner_art.py.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import os
import shutil
import struct
import unittest
import zlib

import banner
import banner_art

HERE = os.path.dirname(os.path.abspath(__file__))
PARTS = os.path.join(HERE, "..", "app", "meta", "banner")
PICTURES = os.path.join(HERE, "..", "target", "banner-art-unit")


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


if __name__ == "__main__":
    unittest.main()
