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

import itertools
import math
import os
import struct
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
CWAV_BOM = 0xFEFF
CWAV_HEADER_SIZE = 0x40
CWAV_INFO_MAGIC, CWAV_DATA_MAGIC = b"INFO", b"DATA"
CWAV_REF_INFO, CWAV_REF_DATA = 0x7000, 0x7001
CWAV_REF_CHANNEL, CWAV_REF_SAMPLES, CWAV_REF_DSP_ADPCM = 0x7100, 0x1F00, 0x0300
CWAV_CHANNEL_INFO_SIZE, CWAV_DSP_ADPCM_INFO_SIZE = 20, 46
CWAV_PCM16, CWAV_DSP_ADPCM = 1, 2
CWAV_CHANNELS = 2
CWAV_SAMPLE_ALIGN = 32
MAX_SOUND_SECONDS = 3
LZ11 = 0x11

require = banner_read.require
word = banner_read.word


class Quad(NamedTuple):
    box: banner_art.Box
    cell: banner_art.Cell
    height: float


class CwavInfo(NamedTuple):
    encoding: int
    loop: int
    sample_rate: int
    frames: int
    channels: int
    file_size: int
    offsets: tuple[int, ...]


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


def check_sound(banner):
    """Fails unless `banner` ends with a valid 2-channel stereo CWAV under 3 s."""
    require(len(banner) >= CBMD_HEADER and banner[:4] == CBMD_MAGIC, "not a banner")
    sound = word(banner, CBMD_SOUND)
    require(sound >= CBMD_HEADER and sound % SOUND_ALIGN == 0, "no sound after the model")
    cwav = banner[sound:]
    require(len(cwav) >= CWAV_HEADER_SIZE and cwav[:4] == CWAV_MAGIC, "no sound after the model")
    bom, header_size, _version, file_size, num_blocks, _reserved = struct.unpack_from("<HHIIHH", cwav, 4)
    require(bom == CWAV_BOM, f"unexpected CWAV BOM {bom:#x}")
    require(header_size == CWAV_HEADER_SIZE, f"unexpected CWAV header size {header_size:#x}")
    require(file_size == len(cwav), "a sound that does not end the banner")
    require(file_size % 4 == 0, f"unaligned CWAV size {file_size}")
    require(num_blocks == 2, f"expected 2 CWAV blocks, got {num_blocks}")
    info_type, _, info_off, info_size, data_type, _, data_off, data_size = struct.unpack_from("<HHIIHHII", cwav, 0x14)
    require(
        info_type == CWAV_REF_INFO and info_off >= header_size and info_size >= 0x20 and info_off + info_size <= file_size,
        "invalid CWAV INFO reference",
    )
    require(info_off % 4 == 0, f"unaligned CWAV INFO block at {info_off:#x}")
    require(
        data_type == CWAV_REF_DATA and data_off >= info_off + info_size and data_size >= 8 and data_off + data_size == file_size,
        "invalid CWAV DATA reference",
    )
    require(data_off % CWAV_SAMPLE_ALIGN == 0, f"unaligned CWAV DATA block at {data_off:#x}")
    require(cwav[info_off : info_off + 4] == CWAV_INFO_MAGIC and word(cwav, info_off + 4) == info_size, "invalid CWAV INFO header")
    require(cwav[data_off : data_off + 4] == CWAV_DATA_MAGIC and word(cwav, data_off + 4) == data_size, "invalid CWAV DATA header")
    encoding, loop, _, sample_rate, _loop_start, frames, _, channels = struct.unpack_from("<BBHIIIII", cwav, info_off + 8)
    require(encoding in (CWAV_PCM16, CWAV_DSP_ADPCM), f"unsupported CWAV encoding {encoding}")
    require(loop == 0, "HOME Menu banner sound must not loop")
    require(channels == CWAV_CHANNELS, f"HOME Menu banner sound must be stereo, got {channels} channel(s)")
    require(sample_rate > 0 and frames > 0, "empty CWAV audio")
    require(
        frames <= sample_rate * MAX_SOUND_SECONDS,
        f"CWAV duration {frames / sample_rate:.2f} s exceeds {MAX_SOUND_SECONDS:.1f} s",
    )
    table_at, table_end = info_off + 0x1C, 4 + channels * 8
    require(table_at + table_end <= info_off + info_size, "truncated CWAV channel table")
    refs, offsets = [], []
    for ch in range(channels):
        ref_type, _, ref_off = struct.unpack_from("<HHI", cwav, table_at + 4 + ch * 8)
        require(ref_type == CWAV_REF_CHANNEL, f"invalid CWAV channel ref type {ref_type:#x}")
        require(ref_off >= table_end, "CWAV channel info overlaps table")
        ch_at = table_at + ref_off
        require(ch_at + CWAV_CHANNEL_INFO_SIZE <= info_off + info_size, "CWAV channel info out of bounds")
        samp_type, _, samp_off = struct.unpack_from("<HHI", cwav, ch_at)
        require(samp_type == CWAV_REF_SAMPLES, f"invalid CWAV sample ref type {samp_type:#x}")
        if encoding == CWAV_DSP_ADPCM:
            adpcm_type, _, adpcm_off = struct.unpack_from("<HHI", cwav, ch_at + 8)
            require(adpcm_type == CWAV_REF_DSP_ADPCM, f"invalid CWAV ADPCM ref type {adpcm_type:#x}")
            require(
                adpcm_off >= CWAV_CHANNEL_INFO_SIZE and ch_at + adpcm_off + CWAV_DSP_ADPCM_INFO_SIZE <= info_off + info_size,
                "CWAV ADPCM info out of bounds",
            )
        rel = 8 + samp_off
        require(rel % CWAV_SAMPLE_ALIGN == 0, f"CWAV channel {ch} offset {rel:#x} off 32 bytes")
        require(rel < data_size, f"CWAV channel {ch} offset {rel:#x} past DATA")
        refs.append(ref_off)
        offsets.append(samp_off)
    require(
        all(a + CWAV_CHANNEL_INFO_SIZE <= b for a, b in itertools.pairwise(sorted(refs))),
        "overlapping CWAV channel info",
    )
    if encoding == CWAV_PCM16:
        ch_bytes = frames * 2
    else:
        rem = frames % 14
        ch_bytes = (frames // 14) * 8 + (0 if rem == 0 else 1 + (rem + 1) // 2)
    starts = sorted(8 + off for off in offsets)
    require(all(start + ch_bytes <= data_size for start in starts), "CWAV channel samples past DATA")
    require(all(a + ch_bytes <= b for a, b in itertools.pairwise(starts)), "overlapping CWAV channels")
    for ch, off in enumerate(offsets):
        abs_start = data_off + 8 + off
        require(bool(cwav[abs_start : abs_start + ch_bytes].lstrip(b"\x00")), f"silent CWAV channel {ch}")
    return CwavInfo(encoding, loop, sample_rate, frames, channels, file_size, tuple(offsets))


def check(banner, model):
    """Fails unless `banner` holds `model` and a valid stereo sound after it, and the model is drawable."""
    require(common_model(banner) == model, "the banner holds another model")
    check_sound(banner)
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
