"""The banner's textures: the card's plate, its edge, and the standing parts' atlas.

The plate is opaque RGB8 carrying, under each standing part, the shade that part casts
straight onto it, with its outer rim colour bled into the corners. The edge is the plate's
rim colour, lit from above. The standing parts and their shaded copies sit on shelves in a
separate RGBA4 atlas. tools/banner.py builds the model around them.
"""

import struct
import zlib
from collections import Counter
from typing import NamedTuple

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
PNG_RGBA = 6
PNG_DEPTH = 8
BYTES_PER_PIXEL = 4
OPAQUE = 255
ATLAS_WIDTH, ATLAS_HEIGHT = 256, 128
# Clear texels around each part in the atlas.
CELL_MARGIN = 2
# How far clear texels take a neighbour's colour, so filtering keeps edges.
BLEED_STEPS = 3
# Sides before corners.
NEIGHBOURS = ((-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1))
TILE = 8
# A part's shaded side, and its shadow on the plate.
SIDE_SHADE = 0.72
SHADOW_SHADE = 0.66
EDGE_SIDE = 32
# The edge's shade facing sideways, and how much up or down changes it.
EDGE_LEVEL_SHADE, EDGE_TILT_SHADE = 0.78, 0.22
SIDES = ((-1, 0), (1, 0), (0, -1), (0, 1))


class Picture(NamedTuple):
    width: int
    height: int
    pixels: bytearray

    def at(self, x, y):
        return (y * self.width + x) * BYTES_PER_PIXEL

    def is_opaque(self, x, y):
        return self.pixels[self.at(x, y) + 3] == OPAQUE


class Box(NamedTuple):
    """Texels from left and top up to, not including, right and bottom."""

    left: int
    top: int
    right: int
    bottom: int

    def grown(self, margin):
        return Box(self.left - margin, self.top - margin, self.right + margin, self.bottom + margin)


class Cell(NamedTuple):
    """A part's texels on the banner, `box`, and where its corner sits in the atlas."""

    box: Box
    x: int
    y: int


class Stand(NamedTuple):
    """How far a part's front and back stand off the plate, in units."""

    near: float
    far: float


class Art(NamedTuple):
    picture: Picture
    fronts: dict
    sides: dict


def paeth(left, up, corner):
    guess = left + up - corner
    near = min((abs(guess - left), 0, left), (abs(guess - up), 1, up), (abs(guess - corner), 2, corner))
    return near[2]


def unfilter(kind, line, above):
    for i, value in enumerate(line):
        left = line[i - BYTES_PER_PIXEL] if i >= BYTES_PER_PIXEL else 0
        if kind == 1:
            value += left
        elif kind == 2:
            value += above[i]
        elif kind == 3:
            value += (left + above[i]) // 2
        elif kind == 4:
            value += paeth(left, above[i], above[i - BYTES_PER_PIXEL] if i >= BYTES_PER_PIXEL else 0)
        line[i] = value & 0xFF


def read_png(path):
    """An 8-bit RGBA picture without interlacing, as the parts are saved."""
    with open(path, "rb") as file:
        data = file.read()
    if data[: len(PNG_SIGNATURE)] != PNG_SIGNATURE:
        raise ValueError(f"{path}: not a PNG")
    at, packed, header = len(PNG_SIGNATURE), bytearray(), None
    while at < len(data):
        length, kind = struct.unpack_from(">I4s", data, at)
        body = data[at + 8 : at + 8 + length]
        header = struct.unpack(">IIBBBBB", body) if kind == b"IHDR" else header
        packed += body if kind == b"IDAT" else b""
        at += length + 12
    width, height, depth, colour, _, _, interlace = header
    if (depth, colour, interlace) != (PNG_DEPTH, PNG_RGBA, 0):
        raise ValueError(f"{path}: not 8-bit RGBA without interlacing")
    raw, stride = zlib.decompress(packed), width * BYTES_PER_PIXEL
    pixels, above = bytearray(), bytearray(stride)
    for y in range(height):
        start = y * (stride + 1)
        line = bytearray(raw[start + 1 : start + 1 + stride])
        unfilter(raw[start], line, above)
        pixels += line
        above = line
    return Picture(width, height, pixels)


def write_png(path, picture):
    """Saves `picture` as `read_png` reads one."""

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    stride = picture.width * BYTES_PER_PIXEL
    lines = b"".join(b"\0" + picture.pixels[at : at + stride] for at in range(0, len(picture.pixels), stride))
    header = struct.pack(">IIBBBBB", picture.width, picture.height, PNG_DEPTH, PNG_RGBA, 0, 0, 0)
    with open(path, "wb") as file:
        file.write(PNG_SIGNATURE + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(lines)) + chunk(b"IEND", b""))


def enlarged(picture, times):
    """`picture` with each texel `times` wide and high."""
    pixels = bytearray()
    for y in range(picture.height):
        line = bytearray()
        for x in range(picture.width):
            at = picture.at(x, y)
            line += picture.pixels[at : at + BYTES_PER_PIXEL] * times
        pixels += line * times
    return Picture(picture.width * times, picture.height * times, pixels)


def extent(picture):
    """The box around a picture's opaque texels."""
    opaque = [(x, y) for y in range(picture.height) for x in range(picture.width) if picture.is_opaque(x, y)]
    if not opaque:
        raise ValueError("a part with no opaque texel")
    xs, ys = [x for x, _ in opaque], [y for _, y in opaque]
    return Box(min(xs), min(ys), max(xs) + 1, max(ys) + 1)


def copy(source, cell, target, shade=1.0):
    """Puts the cell's texels of `source` into `target`, colours times `shade`."""
    for row in range(cell.box.top, cell.box.bottom):
        for column in range(cell.box.left, cell.box.right):
            at = source.at(column, row)
            if source.pixels[at + 3]:
                rgb = [round(value * shade) for value in source.pixels[at : at + 3]]
                to = target.at(cell.x + column - cell.box.left, cell.y + row - cell.box.top)
                target.pixels[to : to + BYTES_PER_PIXEL] = bytes([*rgb, source.pixels[at + 3]])


def shelves(pictures, width=ATLAS_WIDTH, height=ATLAS_HEIGHT):
    """Atlas cells for `pictures`, left to right on rows from the top."""
    cells, x, y, row = [], 0, 0, 0
    for picture in pictures:
        box = extent(picture).grown(CELL_MARGIN)
        cell_width, cell_height = box.right - box.left, box.bottom - box.top
        if x + cell_width > width:
            x, y, row = 0, y + row, 0
        if y + cell_height > height:
            raise ValueError("the parts do not fit in the atlas")
        cells.append(Cell(box, x, y))
        x, row = x + cell_width, max(row, cell_height)
    return cells


def footprint(plate, part):
    """Texels of the plate under the part: its shadow in a light along the card."""
    box = extent(part)
    under = ((x, y) for y in range(box.top, box.bottom) for x in range(box.left, box.right))
    return {(x, y) for x, y in under if part.is_opaque(x, y) and plate.is_opaque(x, y)}


def bleed(picture):
    """Gives clear texels the colour of an opaque neighbour, a few texels out."""
    coloured = {(x, y) for y in range(picture.height) for x in range(picture.width) if picture.is_opaque(x, y)}
    for _ in range(BLEED_STEPS):
        reached = {}
        for y in range(picture.height):
            for x in range(picture.width):
                if (x, y) in coloured:
                    continue
                near = next(((x + dx, y + dy) for dx, dy in NEIGHBOURS if (x + dx, y + dy) in coloured), None)
                if near:
                    reached[x, y] = picture.at(*near)
        for (x, y), source in reached.items():
            picture.pixels[picture.at(x, y) : picture.at(x, y) + 3] = picture.pixels[source : source + 3]
        coloured |= reached.keys()


def plate_picture(parts, plate):
    """The plate with the other parts' straight-on shadows and its rim colour bled outward."""
    ground = parts[plate]
    picture = Picture(ground.width, ground.height, bytearray(ground.pixels))
    others = [name for name in parts if name != plate]
    for x, y in set().union(*(footprint(ground, parts[name]) for name in others)):
        at = picture.at(x, y)
        picture.pixels[at : at + 3] = bytes(round(value * SHADOW_SHADE) for value in picture.pixels[at : at + 3])
    bleed(picture)
    return picture


def atlas(parts, stands, plate):
    """The standing parts' atlas: each non-plate part and its shaded side on shelves."""
    picture = Picture(ATLAS_WIDTH, ATLAS_HEIGHT, bytearray(ATLAS_WIDTH * ATLAS_HEIGHT * BYTES_PER_PIXEL))
    others = [name for name in parts if name != plate]
    thick = [name for name in others if stands[name].near > stands[name].far]
    cells = shelves([parts[name] for name in [*others, *thick]])
    fronts = dict(zip(others, cells))
    sides = dict(zip(thick, cells[len(others) :]))
    for name in others:
        copy(parts[name], fronts[name], picture)
    for name, cell in sides.items():
        copy(parts[name], cell, picture, SIDE_SHADE)
    bleed(picture)
    return Art(picture, fronts, sides)


def rim_colour(plate):
    """The colour most of the plate's outermost texels have."""
    colours = Counter(
        bytes(plate.pixels[plate.at(x, y) : plate.at(x, y) + 3])
        for y in range(plate.height)
        for x in range(plate.width)
        if plate.is_opaque(x, y) and not all(is_inside(plate, x + dx, y + dy) for dx, dy in SIDES)
    )
    return colours.most_common(1)[0][0]


def is_inside(picture, x, y):
    return 0 <= x < picture.width and 0 <= y < picture.height and picture.is_opaque(x, y)


def edge_shade(rise):
    """The edge's shade where its outward side rises by `rise`, minus one to one."""
    return EDGE_LEVEL_SHADE + EDGE_TILT_SHADE * rise


def edge_row(rise):
    """The edge picture's row whose shade is `edge_shade(rise)`; rows run from rising to sinking."""
    return round((1 - rise) / 2 * (EDGE_SIDE - 1))


def edge_picture(colour):
    """The edge's texture: `colour` lit from above, one shade per row."""
    picture = Picture(EDGE_SIDE, EDGE_SIDE, bytearray(EDGE_SIDE * EDGE_SIDE * BYTES_PER_PIXEL))
    for row in range(EDGE_SIDE):
        shade = edge_shade(1 - 2 * row / (EDGE_SIDE - 1))
        texel = bytes([*(round(value * shade) for value in colour), OPAQUE])
        picture.pixels[picture.at(0, row) : picture.at(EDGE_SIDE, row)] = texel * EDGE_SIDE
    return picture


def nibble(value):
    return (value * 15 + 127) // 255


def morton(x, y):
    """A texel's place in its 8x8 tile: bits x0 y0 x1 y1 x2 y2."""
    return sum(((x >> bit & 1) << (2 * bit)) | ((y >> bit & 1) << (2 * bit + 1)) for bit in range(3))


def tiled(picture):
    """Each texel's place as the console reads it: 8x8 tiles in rows, Morton order inside."""
    for y in range(picture.height):
        for x in range(picture.width):
            tile = (y // TILE) * (picture.width // TILE) + x // TILE
            yield tile * TILE * TILE + morton(x % TILE, y % TILE), picture.pixels[picture.at(x, y) : picture.at(x + 1, y)]


def rgba4444(picture):
    """Four bits a channel, red highest."""
    texels = [0] * (picture.width * picture.height)
    for place, texel in tiled(picture):
        r, g, b, a = (nibble(value) for value in texel)
        texels[place] = r << 12 | g << 8 | b << 4 | a
    return struct.pack(f"<{len(texels)}H", *texels)


def rgb8(picture):
    """A byte a channel, blue first, alpha dropped."""
    texels = bytearray(picture.width * picture.height * 3)
    for place, texel in tiled(picture):
        texels[3 * place : 3 * place + 3] = bytes(reversed(texel[:3]))
    return bytes(texels)
