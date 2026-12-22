"""Builds the HOME Menu banner as a model: a card with its parts standing off both faces.

Usage:
  python3 -I -B tools/banner.py model PARTS MODEL.cgfx
  python3 -I -B tools/banner.py check BANNER.bnr MODEL.cgfx
  python3 -I -B tools/banner.py flat PARTS PICTURE.png

PARTS holds one picture per part, each the banner's size and clear outside the part. The card
is a slab: the backdrop on its front and, turned half round, on its back, so each face reads
the right way, and an edge round its outline. The other parts stand off both faces at heights
of their own, thick parts as slices. Nothing is turned: the HOME Menu turns the model. `check`
fails unless BANNER.bnr holds MODEL.cgfx and a sound, and the model is one the HOME Menu draws
at every angle of a turn. `flat` saves the card seen straight on, enlarged, for the README.
"""

import math
import os
import sys
from typing import NamedTuple

# Run with -I, Python leaves the tool's own folder off the path.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import banner_art
import banner_cgfx
import banner_read
from banner_art import ATLAS_HEIGHT, ATLAS_WIDTH, CELL_MARGIN, EDGE_SIDE, Stand
from banner_cgfx import Vertex

PLATE = "backdrop"


class Part(NamedTuple):
    name: str
    # Units in front of the card's face, and back toward it.
    height: float
    thickness: float


PARTS = (
    Part(PLATE, 0.0, 0.0),
    Part("wifi", 0.8, 0.2),
    Part("laptop", 1.2, 0.2),
    Part("phone", 1.6, 0.2),
    Part("handheld", 1.4, 0.2),
    Part("music", 1.0, 0.2),
    Part("letters", 1.8, 1.1),
    Part("emblem", 0.7, 0.2),
)

# The parts' pictures are bannertool's picture: 256 texels over 26 units.
BANNER_WIDTH, BANNER_HEIGHT = 256, 128
UNITS_PER_TEXEL = 26 / BANNER_WIDTH
CARD_THICKNESS = 0.8
# The HOME Menu's banner camera and its near plane, in units.
CAMERA_HEIGHT, CAMERA_DISTANCE, NEAR_PLANE = 1.0, 44.786, 26.5
FOCAL_PIXELS = 120 / math.tan(math.radians(15))
SCREEN = (400, 240)
# Clear texels a quad keeps around its part.
QUAD_MARGIN = 1
# Most units between two slices of a thick part.
SLICE_STEP = 0.1
# How many times the banner's size the README's picture is.
FLAT_SCALE = 4
# Where the edge's texture is read across the card's thickness.
EDGE_BACK_U, EDGE_FRONT_U = 0.25, 0.75
MOST_VERTICES = 256
MOST_MODEL_BYTES = 0x80000
TEXEL_ALIGN = 128
QUAD_CORNERS = 4
QUAD_INDICES = (0, 1, 2, 1, 3, 2)

PLATE_PART = ("mt_faces", "COMMON1")
EDGE_PART = ("mt_rim", "COMMON2")
PARTS_PART = ("mt_parts", "COMMON3")

CBMD_MAGIC, CWAV_MAGIC = b"CBMD", b"CWAV"
CBMD_COMMON, CBMD_SOUND, CBMD_HEADER = 0x08, 0x84, 0x88
CBMD_LANGUAGES = range(0x0C, 0x40, 4)
SOUND_ALIGN = 0x10
SOUND_SIZE = 0x0C
LZ11 = 0x11

require = banner_read.require
word = banner_read.word


class Quad(NamedTuple):
    box: banner_art.Box
    cell: banner_art.Cell
    height: float


def unpack_lz11(data):
    require(data[0] == LZ11, "not LZ11")
    size, out, at = int.from_bytes(data[1:4], "little"), bytearray(), 4
    while len(out) < size:
        flags, at = data[at], at + 1
        for bit in range(7, -1, -1):
            if len(out) >= size:
                break
            if not flags >> bit & 1:
                out.append(data[at])
                at += 1
                continue
            kind = data[at] >> 4
            if kind == 0:
                length, distance, at = (data[at] & 0xF) << 4 | data[at + 1] >> 4, data[at + 1 : at + 3], at + 3
                length += 0x11
            elif kind == 1:
                length = ((data[at] & 0xF) << 12 | data[at + 1] << 4 | data[at + 2] >> 4) + 0x111
                distance, at = data[at + 2 : at + 4], at + 4
            else:
                length, distance, at = kind + 1, data[at : at + 2], at + 2
            back = ((distance[0] & 0xF) << 8 | distance[1]) + 1
            for _ in range(length):
                out.append(out[-back])
    return bytes(out)


def common_model(banner):
    """The model a banner shows in every language."""
    require(banner[:4] == CBMD_MAGIC, "not a banner")
    require(word(banner, CBMD_COMMON) == CBMD_HEADER, "a banner whose model does not follow its header")
    require(all(word(banner, at) == 0 for at in CBMD_LANGUAGES), "a banner with a model per language")
    return unpack_lz11(banner[CBMD_HEADER : word(banner, CBMD_SOUND) or len(banner)])


def reach(vertices):
    """How near the camera a vertex comes as the model turns about its upright axis."""
    return max(math.hypot(vertex.x, vertex.z) for vertex in vertices)


def check_model(model):
    """Fails unless the HOME Menu can draw `model` and turn it."""
    require(len(model) <= MOST_MODEL_BYTES, f"a model of {len(model)} bytes")
    found = banner_read.read(model)
    require((found.imag + banner_cgfx.IMAG_HEADER_BYTES) % TEXEL_ALIGN == 0, "an image block off 128 bytes")
    for name, image in found.textures.items():
        bits = banner_cgfx.TEXTURE_KINDS[image.kind][2]
        require(image.at % TEXEL_ALIGN == 0, f"texture {name} off 128 bytes")
        require(image.size * 8 == image.width * image.height * bits, f"texture {name} of another size")
    for shape in found.shapes:
        require(len(shape.vertices) <= MOST_VERTICES, f"{len(shape.vertices)} vertices for byte indices")
        require(shape.indices and len(shape.indices) % 3 == 0 and max(shape.indices) < len(shape.vertices), "an index past the vertices")
    require(all(material.texture in found.textures for material in found.materials), "a material without its texture")
    order = [material.is_translucent for material in found.materials]
    require(order == sorted(order), "translucent material before opaque")
    bone = found.bone
    require(bone.billboard == banner_cgfx.BILLBOARD_OFF, "a bone that billboards, which undoes the turn")
    require(bone.flags == banner_cgfx.BONE_FLAGS and not any(bone.translation), "a bone that moves the model")
    nearest = reach([vertex for shape in found.shapes for vertex in shape.vertices])
    require(nearest < CAMERA_DISTANCE - NEAR_PLANE, f"a vertex {nearest:.2f} units out reaches the near plane")
    return found


def check(banner, model):
    """Fails unless `banner` holds `model` and a whole sound after it, and the model is drawable."""
    require(common_model(banner) == model, "the banner holds another model")
    sound = word(banner, CBMD_SOUND)
    require(sound % SOUND_ALIGN == 0 and banner[sound : sound + 4] == CWAV_MAGIC, "no sound after the model")
    require(word(banner, sound + SOUND_SIZE) == len(banner) - sound, "a sound that does not end the banner")
    return check_model(model)


def slice_count(stand):
    """Slices enough that no two lie more than SLICE_STEP apart."""
    return max(1, math.ceil(round((stand.near - stand.far) / SLICE_STEP, 6)))


def quads(art, stands):
    """A face's standing quads, nearest the card first: the parts and their slices."""
    inset = CELL_MARGIN - QUAD_MARGIN
    found = []
    for name, cell in art.fronts.items():
        stand = stands[name]
        if name in art.sides:
            slices = slice_count(stand)
            found += [
                Quad(cell.box.grown(-inset), art.sides[name], stand.far + (stand.near - stand.far) * i / slices)
                for i in range(slices)
            ]
        found.append(Quad(cell.box.grown(-inset), cell, stand.near))
    return sorted(found, key=lambda quad: quad.height)


def at_texel(column, row, height):
    """Where a texel corner of the banner sits on the front face, `height` off it."""
    x = (column - BANNER_WIDTH / 2) * UNITS_PER_TEXEL
    y = (BANNER_HEIGHT / 2 - row) * UNITS_PER_TEXEL + CAMERA_HEIGHT
    return x, y, CARD_THICKNESS / 2 + height


def corners(quad):
    """The quad's corners: lower left, lower right, upper left, upper right."""
    inset = CELL_MARGIN - QUAD_MARGIN
    left, top = quad.cell.x + inset, quad.cell.y + inset
    right, bottom = left + quad.box.right - quad.box.left, top + quad.box.bottom - quad.box.top
    for row, texture_row in ((quad.box.bottom, bottom), (quad.box.top, top)):
        for column, texture_column in ((quad.box.left, left), (quad.box.right, right)):
            yield Vertex(*at_texel(column, row, quad.height), texture_column / ATLAS_WIDTH, 1 - texture_row / ATLAS_HEIGHT)


def turned_half(vertex):
    """The vertex turned half round the upright axis: the front made the back."""
    return vertex._replace(x=-vertex.x, z=-vertex.z)


def hull(points):
    """The convex hull of `points`, counter-clockwise, with no point on a straight run."""
    points = sorted(set(points))

    def chain(run):
        found = []
        for point in run:
            while len(found) > 1 and cross(found[-2], found[-1], point) <= 0:
                found.pop()
            found.append(point)
        return found[:-1]

    return chain(points) + chain(reversed(points))


def cross(origin, a, b):
    """Positive when `origin`, `a`, `b` turn counter-clockwise."""
    return (a[0] - origin[0]) * (b[1] - origin[1]) - (a[1] - origin[1]) * (b[0] - origin[0])


def outline(plate):
    """The card's outline on its front, counter-clockwise: its opaque texels' convex hull."""
    points = {
        at_texel(x + dx, y + dy, 0.0)[:2]
        for y in range(plate.height)
        for x in range(plate.width)
        if plate.is_opaque(x, y)
        for dx in (0, 1)
        for dy in (0, 1)
    }
    return hull(points)


def plate_uv(x, y):
    """Texture coordinates on the plate for a world point on its front."""
    return 0.5 + x / (BANNER_WIDTH * UNITS_PER_TEXEL), 0.5 + (y - CAMERA_HEIGHT) / (BANNER_HEIGHT * UNITS_PER_TEXEL)


def plate_mesh(points):
    """Front and back card faces over `points`, meeting the edge, facing outward."""
    half = CARD_THICKNESS / 2
    front = [Vertex(0.0, CAMERA_HEIGHT, half, 0.5, 0.5)]
    front += [Vertex(x, y, half, *plate_uv(x, y)) for x, y in points]
    ring = len(points)
    vertices = front + [turned_half(vertex) for vertex in front]
    indices = [
        base + corner
        for base in (0, len(front))
        for i in range(ring)
        for corner in (0, 1 + i, 1 + (i + 1) % ring)
    ]
    return vertices, indices


def edge(points):
    """A quad per side of the outline, from the back face to the front, facing out."""
    found = []
    half = CARD_THICKNESS / 2
    for a, b in zip(points, points[1:] + points[:1]):
        rise = -(b[0] - a[0]) / math.dist(a, b)
        v = 1 - (banner_art.edge_row(rise) + 0.5) / EDGE_SIDE
        for z, u in ((-half, EDGE_BACK_U), (half, EDGE_FRONT_U)):
            found += [Vertex(*a, z, u, v), Vertex(*b, z, u, v)]
    return found


def quad_indices(count):
    return [base + i for base in range(0, count, QUAD_CORNERS) for i in QUAD_INDICES]


def stands():
    found = {part.name: Stand(part.height, part.height - part.thickness) for part in PARTS}
    require(all(stand.far >= 0 for stand in found.values()), "a part that reaches into the card")
    return found


def read_parts(folder):
    """Each part's picture, by its name."""
    pictures = {part.name: banner_art.read_png(os.path.join(folder, f"{part.name}.png")) for part in PARTS}
    sizes = {(picture.width, picture.height) for picture in pictures.values()}
    require(sizes == {(BANNER_WIDTH, BANNER_HEIGHT)}, f"parts of other sizes: {sizes}")
    return pictures


def flat(folder):
    """The card seen straight on: its parts laid on it, the nearest last."""
    pictures = read_parts(folder)
    seen = banner_art.Picture(BANNER_WIDTH, BANNER_HEIGHT, bytearray(pictures[PLATE].pixels))
    whole = banner_art.Cell(banner_art.Box(0, 0, BANNER_WIDTH, BANNER_HEIGHT), 0, 0)
    for part in sorted(PARTS, key=lambda part: part.height):
        banner_art.copy(pictures[part.name], whole, seen)
    return banner_art.enlarged(seen, FLAT_SCALE)


def model_parts(folder):
    """The model's three parts: opaque card faces, opaque edge, and translucent standing parts."""
    pictures = read_parts(folder)
    placed = stands()
    points = outline(pictures[PLATE])
    plate_vertices, plate_indices = plate_mesh(points)
    plate_texels = banner_art.rgb8(banner_art.plate_picture(pictures, PLATE))
    rim = edge(points)
    rim_texels = banner_art.rgb8(banner_art.edge_picture(banner_art.rim_colour(pictures[PLATE])))
    art = banner_art.atlas(pictures, placed, PLATE)
    front = [vertex for quad in quads(art, placed) for vertex in corners(quad)]
    standing = front + [turned_half(vertex) for vertex in front]
    parts_texels = banner_art.rgba4444(art.picture)
    return [
        banner_cgfx.Part(
            plate_vertices, plate_indices, PLATE_PART[0],
            banner_cgfx.Texture(PLATE_PART[1], BANNER_WIDTH, BANNER_HEIGHT, banner_cgfx.RGB8, plate_texels), False,
        ),
        banner_cgfx.Part(
            rim, quad_indices(len(rim)), EDGE_PART[0],
            banner_cgfx.Texture(EDGE_PART[1], EDGE_SIDE, EDGE_SIDE, banner_cgfx.RGB8, rim_texels), False,
        ),
        banner_cgfx.Part(
            standing, quad_indices(len(standing)), PARTS_PART[0],
            banner_cgfx.Texture(PARTS_PART[1], ATLAS_WIDTH, ATLAS_HEIGHT, banner_cgfx.RGBA4, parts_texels), True,
        ),
    ]


def build(folder):
    """The model file, from the parts' pictures in `folder`."""
    return banner_cgfx.model_file(model_parts(folder))


def main(args):
    if len(args) == 3 and args[0] == "model":
        model = build(args[1])
        check_model(model)
        with open(args[2], "wb") as file:
            file.write(model)
    elif len(args) == 3 and args[0] == "check":
        with open(args[1], "rb") as file, open(args[2], "rb") as other:
            check(file.read(), other.read())
    elif len(args) == 3 and args[0] == "flat":
        banner_art.write_png(args[2], flat(args[1]))
    else:
        print(__doc__, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
