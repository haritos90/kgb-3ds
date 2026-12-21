"""The banner's model file, NintendoWare's CGFX, written whole.

One model with one bone and a mesh per shape; each mesh draws its shape with a
material of its own, each material samples a texture of its own. The bone does not
billboard, so the HOME Menu turns the model as it turns any banner model. Words the
format fixes are kept as a working banner holds them. tools/banner_read.py reads a
file back.
"""

import struct
import zlib
from typing import NamedTuple

MODEL = "COMMON"
BONE = "banner"
SHADER = "DefaultShader"

CGFX_VERSION, MODEL_REVISION, OBJECT_REVISION = 0x05000000, 0x07000000, 0x05000000
MATERIAL_REVISION = 0x06000100
DATA_DICTS = 15
FILE_SIZE_AT, DATA_SIZE_AT, DATA_AT = 0x0C, 0x18, 0x14
DICT_HEADER_BYTES, DICT_NODE_BYTES = 12, 16
IMAG_HEADER_BYTES, IMAG_ALIGN, BLOB_ALIGN, END_ALIGN = 8, 128, 16, 16

MODEL_WITH_SKELETON, MESH, SHAPE, SKELETON = 0x40000092, 0x01000000, 0x10000001, 0x02000000
MATERIAL, TEXTURE_INFO, REFERENCE_TEXTURE, SAMPLER = 0x08000000, 0x80000000, 0x20000004, 0x80000000
LINKED_SHADER, IMAGE_TEXTURE, BOX = 0x80000001, 0x20000011, 0x80000000
VERTEX_STREAM, INTERLEAVED, INTERLEAVE_USAGE, INTERLEAVE_FLAGS = 0x40000001, 0x40000002, 21, 2
POSITION, TEXCOORD0 = 0, 4
UNSIGNED_BYTE, FLOAT = 0x1401, 0x1406
TRIANGLES, VISIBLE = 0, 1
NO_NODE = 0xFFFF
# Identity, no translation, rotation or scale, matrices worked out.
BONE_FLAGS = 0x19F
BILLBOARD_OFF = 0
NO_PARENT = -1
TRANSLATE_ANIMATION = 2

RGB8, RGBA4 = 1, 4
TEXTURE_KINDS = {RGB8: (0x6754, UNSIGNED_BYTE, 24), RGBA4: (0x6752, 0x8033, 16)}

VERTEX_LAYOUT = "<5f"
VERTEX_BYTES = struct.calcsize(VERTEX_LAYOUT)
POSITION_AT, TEXCOORD_AT = 0, 12
IDENTITY = (1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0)
UNIT_ORIENTATION = (1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0)

# Emission, ambient, diffuse, two speculars, six constants.
COLOURS = (
    (0.0, 0.0, 0.0, 0.0),
    (1.0, 1.0, 1.0, 1.0),
    (1.0, 1.0, 1.0, 1.0),
    (1.0, 1.0, 1.0, 0.0),
    (0.0, 0.0, 0.0, 0.0),
) + ((0.0, 0.0, 0.0, 1.0),) * 6
COLOUR_BYTES = ((0, 0, 0, 0), (255, 255, 255, 0), (255, 255, 255, 255), (255, 255, 255, 0), (0, 0, 0, 0))
COLOUR_BYTES += ((0, 0, 0, 255),) * 6
# Back faces culled.
RASTERIZATION = (0, 1, 0.0, 2, 0x00010040)
DEPTH_TEST, DEPTH_WRITE = 1, 2
DEPTH_COMMANDS = (0x00000041, 0x00010107, 0x03000000, 0x00080126)
BLEND_COLOUR = (0.0, 0.0, 0.0, 1.0)
# Source alpha over one minus source alpha; or one and zero.
BLEND_ALPHA, BLEND_NONE = 0x76760000, 0x01010000
BLEND_HEAD, BLEND_TAIL = (0x00E40100, 0x803F0100), (0x00000000, 0xFF000000, 0x00000000)
STENCIL_OPAQUE = 0xFF000000
STENCIL_TAIL = (0x000D0105, 0x00000000, 0x000F0106)
TEXTURE_COORDINATORS = 3
TEXTURE_MAPPERS = 4
# Linear filtering, repeat, sent as one command list.
SAMPLER_COMMANDS = (0, 0x0001008E, 0xFF000000, 0x809F0081, 0, 0x00002206) + (0,) * 8 + (0x00000038,)
SAMPLER_FILTER, SAMPLER_BORDER_ALPHA = 1, 1.0
# Combiner stages: constant, sources, command, operands, combine, colour, scale.
FIRST_STAGE = (0, 0x0E300E30, 0x804F00C0, 0, 0x00010001, 0xFF000000, 0)
PASSING_SOURCES, STAGE_COLOUR = 0x0E1F0E1F, 0xFF000000
PASSING_STAGES = (0x804F00C8, 0x804F00D0, 0x804F00D8, 0x804F00F0, 0x804F00F8)
# Alpha test off, then the colour buffer's three commands.
FRAGMENT_TAIL = (0x00000010, 0x000F0104, 0xFF000000, 0x000F00FD, 0, 0x000200E0, 0x00000400, 0x000201C3)
LIGHTING_SAMPLERS = 6
MATERIAL_HASHES = (
    "shading", "shparam", "texcoord", "sampler", None, "matcol", "rast", "fraglight", None, "lutparam",
    "combiner", "alphatest", "fragop",
)


class Vertex(NamedTuple):
    x: float
    y: float
    z: float
    u: float
    v: float


class Texture(NamedTuple):
    name: str
    width: int
    height: int
    kind: int
    texels: bytes


class Part(NamedTuple):
    """A shape and how it is drawn: its material's name and texture."""

    vertices: list
    indices: list
    material: str
    texture: Texture
    is_translucent: bool


class Writer:
    """Bytes whose self-relative pointers name labels, strings and IMAG blobs."""

    def __init__(self):
        self.data = bytearray()
        self.labels, self.pointers, self.blobs = {}, [], []

    def mark(self, label):
        self.labels[label] = len(self.data)

    def put(self, layout, *values):
        self.data += struct.pack("<" + layout, *values)

    def point(self, kind, key):
        self.pointers.append((len(self.data), kind, key))
        self.data += bytes(4)

    def to(self, label):
        self.point("label", label)

    def text(self, value):
        self.point("text", value)

    def blob(self, key, align, payload):
        self.blobs.append((key, align, payload))
        self.point("blob", key)

    def dictionary(self, label, entries):
        """A name lookup tree of (name, label) entries."""
        self.mark(label)
        self.put("4sII", b"DICT", DICT_HEADER_BYTES + DICT_NODE_BYTES * (len(entries) + 1), len(entries))
        targets = dict(entries)
        for bit, left, right, name in tree([name for name, _ in entries]):
            self.put("iHH", bit, left, right)
            if name is None:
                self.put("II", 0, 0)
            else:
                self.text(name)
                self.to(targets[name])

    def finish(self):
        """The whole file: strings, then the IMAG block, pointers filled in."""
        texts = {}
        for _, kind, value in self.pointers:
            if kind == "text" and value not in texts:
                texts[value] = len(self.data)
                self.data += value.encode("ascii") + b"\0"
        self.data += bytes(-(len(self.data) + IMAG_HEADER_BYTES) % IMAG_ALIGN)
        imag = len(self.data)
        self.put("4sI", b"IMAG", 0)
        places = {}
        for key, align, payload in self.blobs:
            self.data += bytes(-len(self.data) % align)
            places[key] = len(self.data)
            self.data += payload
        self.data += bytes(-len(self.data) % END_ALIGN)
        struct.pack_into("<I", self.data, FILE_SIZE_AT, len(self.data))
        struct.pack_into("<I", self.data, DATA_SIZE_AT, imag - DATA_AT)
        struct.pack_into("<I", self.data, imag + 4, len(self.data) - imag)
        found = {"label": self.labels, "text": texts, "blob": places}
        for at, kind, key in self.pointers:
            struct.pack_into("<i", self.data, at, found[kind][key] - at)
        return bytes(self.data)


def name_bit(name, bit):
    return name[bit >> 3] >> (bit & 7) & 1 if bit >> 3 < len(name) else 0


def highest_difference(a, b):
    for at in range(max(len(a), len(b)) - 1, -1, -1):
        difference = (a[at] if at < len(a) else 0) ^ (b[at] if at < len(b) else 0)
        if difference:
            return at << 3 | difference.bit_length() - 1
    raise ValueError("a name twice in one dictionary")


def tree(names):
    """The dictionary's nodes: reference bit, left, right, name; a root first."""
    nodes = [[-1, 0, 0, None]]
    for name in names:
        key, new = name.encode("ascii"), len(nodes)
        if new == 1:
            nodes[0][1] = 1
            nodes.append([highest_difference(key, b""), 0, 1, name])
            continue
        at, before = nodes[0][1], 0
        while True:
            before, at = at, nodes[at][2] if name_bit(key, nodes[at][0]) else nodes[at][1]
            if at == 0 or nodes[at][0] >= nodes[before][0]:
                break
        bit = highest_difference(key, b"" if at == 0 else nodes[at][3].encode("ascii"))
        parent, child = 0, nodes[0][1]
        while child != 0 and nodes[child][0] > bit:
            parent, after = child, nodes[child][2] if name_bit(key, nodes[child][0]) else nodes[child][1]
            child = after
            if after == 0 or nodes[after][0] >= nodes[parent][0]:
                break
        left, right = (child, new) if name_bit(key, bit) else (new, child)
        nodes.append([bit, left, right, name])
        side = 2 if parent and name_bit(key, nodes[parent][0]) else 1
        nodes[parent][side] = new
    return [tuple(node) for node in nodes]


def lookup(nodes, name):
    """The node `name` leads to in `nodes`, or 0."""
    key, at, bit = name.encode("ascii"), nodes[0][1] if len(nodes) > 1 else 0, 0x7FFFFFFF
    while at != 0 and nodes[at][0] < bit:
        bit = nodes[at][0]
        at = nodes[at][2] if name_bit(key, bit) else nodes[at][1]
    return at if at and nodes[at][3] == name else 0


def head(writer, kind, magic, revision, name):
    """What every object starts with: kind, magic, revision, name, no user data."""
    writer.put("I4sI", kind, magic, revision)
    writer.text(name)
    writer.put("II", 0, 0)


def material(writer, label, part):
    """A material that samples the part's texture, blending when it is translucent."""
    writer.mark(label)
    head(writer, MATERIAL, b"MTOB", MATERIAL_REVISION, part.material)
    writer.put("III", 0, 0, int(part.is_translucent))
    for colour in COLOURS:
        writer.put("4f", *colour)
    for colour in COLOUR_BYTES:
        writer.put("4B", *colour)
    writer.put("I", 0)
    writer.put("IIfII", *RASTERIZATION)
    writer.put("5I", DEPTH_TEST | (0 if part.is_translucent else DEPTH_WRITE), *DEPTH_COMMANDS)
    writer.put("I4f", int(part.is_translucent), *BLEND_COLOUR)
    writer.put("6I", *BLEND_HEAD, BLEND_ALPHA if part.is_translucent else BLEND_NONE, *BLEND_TAIL)
    writer.put("4I", 0 if part.is_translucent else STENCIL_OPAQUE, *STENCIL_TAIL)
    writer.put("I", 1)
    for coordinator in range(TEXTURE_COORDINATORS):
        scale = 1.0 if coordinator == 0 else 0.0
        writer.put("4I5fI12f", 0, 0, 0, 0, scale, scale, 0.0, 0.0, 0.0, 0, *IDENTITY)
    writer.to(f"{label}.mapper")
    writer.put(f"{TEXTURE_MAPPERS - 1}I", *(0,) * (TEXTURE_MAPPERS - 1))
    writer.to(f"{label}.shader")
    writer.to(f"{label}.fragment")
    writer.put("5I", 0, 0, 0, 0, 0)
    tag = f"{part.material}:{part.texture.name}:{'t' if part.is_translucent else 'o'}"
    hashes = (zlib.crc32(f"{tag}:{kind}".encode("ascii")) if kind else 0 for kind in MATERIAL_HASHES)
    writer.put("14I", *hashes, 0)
    mapper(writer, label, part.texture.name)
    writer.mark(f"{label}.shader")
    head(writer, LINKED_SHADER, b"SHDR", OBJECT_REVISION, SHADER)
    writer.text(SHADER)
    writer.put("I", 0)
    fragment(writer, f"{label}.fragment")


def mapper(writer, label, texture):
    """The material's texture by name, and its sampler."""
    writer.mark(f"{label}.mapper")
    writer.put("II", TEXTURE_INFO, 0)
    writer.to(f"{label}.reference")
    writer.to(f"{label}.sampler")
    writer.put("15I", *SAMPLER_COMMANDS)
    writer.mark(f"{label}.reference")
    head(writer, REFERENCE_TEXTURE, b"TXOB", OBJECT_REVISION, texture)
    writer.text(texture)
    writer.put("I", 0)
    writer.mark(f"{label}.sampler")
    writer.put("I", SAMPLER)
    writer.to(f"{label}.mapper")
    writer.put("4IfI", SAMPLER_FILTER, 0, 0, 0, SAMPLER_BORDER_ALPHA, 0)


def fragment(writer, label):
    """Unlit: the texture as it is, through six combiner stages."""
    writer.mark(label)
    writer.put("4f6I", 0.0, 0.0, 0.0, 1.0, 0, 0, 0, 0, 0, 0)
    writer.to(f"{label}.lighting")
    writer.put("7I", *FIRST_STAGE)
    for command in PASSING_STAGES:
        writer.put("7I", 0, PASSING_SOURCES, command, 0, 0, STAGE_COLOUR, 0)
    writer.put(f"{len(FRAGMENT_TAIL)}I", *FRAGMENT_TAIL)
    writer.mark(f"{label}.lighting")
    writer.put(f"{LIGHTING_SAMPLERS}I", *(0,) * LIGHTING_SAMPLERS)


def mesh(writer, label, index):
    """Draws shape `index` with material `index`."""
    writer.mark(label)
    head(writer, MESH, b"SOBJ", 0, "")
    writer.put("II", index, index)
    writer.to(MODEL)
    writer.put("BBH", VISIBLE, 0, NO_NODE)
    writer.put("18I", *(0,) * 18)
    writer.text("")
    writer.put("3I", 0, 0, 0)


def box(vertices):
    """Centre and size of the box around the vertices."""
    low = [min(vertex[axis] for vertex in vertices) for axis in range(3)]
    high = [max(vertex[axis] for vertex in vertices) for axis in range(3)]
    return [(a + b) / 2 for a, b in zip(low, high)], [b - a for a, b in zip(low, high)]


def shape(writer, label, part):
    """Triangles with byte indices over interleaved position and texture coordinates."""
    points = b"".join(struct.pack(VERTEX_LAYOUT, *vertex) for vertex in part.vertices)
    writer.mark(label)
    head(writer, SHAPE, b"SOBJ", 0, "")
    writer.put("I", 0)
    writer.to(f"{label}.box")
    writer.put("3fI", 0.0, 0.0, 0.0, 1)
    writer.to(f"{label}.sets")
    writer.put("II", 0, 1)
    writer.to(f"{label}.attributes")
    writer.put("I", 0)
    writer.mark(f"{label}.sets")
    writer.to(f"{label}.set")
    writer.mark(f"{label}.attributes")
    writer.to(f"{label}.interleaved")
    centre, size = box(part.vertices)
    writer.mark(f"{label}.box")
    writer.put("I3f9f3f", BOX, *centre, *UNIT_ORIENTATION, *size)
    writer.mark(f"{label}.set")
    writer.put("I", 1)
    writer.to(f"{label}.bones")
    writer.put("II", 0, 1)
    writer.to(f"{label}.primitives")
    writer.mark(f"{label}.bones")
    writer.put("I", 0)
    writer.mark(f"{label}.primitives")
    writer.to(f"{label}.primitive")
    writer.mark(f"{label}.primitive")
    writer.put("I", 1)
    writer.to(f"{label}.streams")
    writer.put("I", 1)
    writer.to(f"{label}.objects")
    writer.mark(f"{label}.streams")
    writer.to(f"{label}.indices")
    writer.mark(f"{label}.objects")
    writer.put("I", 0)
    writer.mark(f"{label}.indices")
    writer.put("IBBHI", UNSIGNED_BYTE, TRIANGLES, VISIBLE, 0, len(part.indices))
    writer.blob(f"{label}.index_data", BLOB_ALIGN, bytes(part.indices))
    writer.put("7I", *(0,) * 7)
    writer.mark(f"{label}.interleaved")
    writer.put("5II", INTERLEAVED, INTERLEAVE_USAGE, INTERLEAVE_FLAGS, 0, 0, len(points))
    writer.blob(f"{label}.vertex_data", BLOB_ALIGN, points)
    writer.put("4I", 0, 0, VERTEX_BYTES, 2)
    writer.to(f"{label}.components")
    writer.mark(f"{label}.components")
    writer.to(f"{label}.position")
    writer.to(f"{label}.texcoord")
    for name, usage, count, at in (("position", POSITION, 3, POSITION_AT), ("texcoord", TEXCOORD0, 2, TEXCOORD_AT)):
        writer.mark(f"{label}.{name}")
        writer.put("10IIfI", VERTEX_STREAM, usage, *(0,) * 7, FLOAT, count, 1.0, at)


def skeleton(writer, label):
    """One bone at the origin, unturned, that faces wherever the model faces."""
    writer.mark(label)
    head(writer, SKELETON, b"SOBJ", 0, "")
    writer.put("I", 1)
    writer.to(f"{label}.bones")
    writer.to(f"{label}.bone")
    writer.put("II", 0, TRANSLATE_ANIMATION)
    writer.dictionary(f"{label}.bones", [(BONE, f"{label}.bone")])
    writer.mark(f"{label}.bone")
    writer.text(BONE)
    writer.put("Iii4I", BONE_FLAGS, 0, NO_PARENT, 0, 0, 0, 0)
    writer.put("9f", 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
    writer.put("36f", *IDENTITY * 3)
    writer.put("3I", BILLBOARD_OFF, 0, 0)


def texture(writer, label, found):
    """A texture whose texels sit in the IMAG block, 128-byte aligned."""
    gl_format, gl_type, bits = TEXTURE_KINDS[found.kind]
    writer.mark(label)
    head(writer, IMAGE_TEXTURE, b"TXOB", OBJECT_REVISION, found.name)
    writer.put("8II", found.height, found.width, gl_format, gl_type, 1, 0, 0, found.kind, 4)
    writer.put("3I", found.height, found.width, len(found.texels))
    writer.blob(f"{label}.texels", IMAG_ALIGN, found.texels)
    writer.put("4I", 0, bits, 0, 0)


def model_file(parts):
    """The file: a model of `parts`, each part a mesh, and their textures."""
    writer = Writer()
    writer.put("4sHHIII", b"CGFX", 0xFEFF, DATA_AT, CGFX_VERSION, 0, 2)
    writer.put("4sI", b"DATA", 0)
    writer.put("I", 1)
    writer.to("models")
    writer.put("I", len(parts))
    writer.to("textures")
    writer.put(f"{2 * (DATA_DICTS - 2)}I", *(0,) * (2 * (DATA_DICTS - 2)))
    writer.dictionary("models", [(MODEL, MODEL)])
    writer.dictionary("textures", [(part.texture.name, f"texture{i}") for i, part in enumerate(parts)])
    writer.mark(MODEL)
    head(writer, MODEL_WITH_SKELETON, b"CMDL", MODEL_REVISION, MODEL)
    writer.put("6I", 1, 1, 0, 0, 0, 0)
    writer.put("9f", 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
    writer.put("24f", *IDENTITY * 2)
    for count, target in ((len(parts), "meshes"), (len(parts), "materials"), (len(parts), "shapes")):
        writer.put("I", count)
        writer.to(target)
    writer.put("5I", 0, 0, 1, 0, 0)
    writer.to("skeleton")
    writer.mark("meshes")
    for i in range(len(parts)):
        writer.to(f"mesh{i}")
    writer.mark("shapes")
    for i in range(len(parts)):
        writer.to(f"shape{i}")
    writer.dictionary("materials", [(part.material, f"material{i}") for i, part in enumerate(parts)])
    for i in range(len(parts)):
        mesh(writer, f"mesh{i}", i)
    for i, part in enumerate(parts):
        material(writer, f"material{i}", part)
    for i, part in enumerate(parts):
        shape(writer, f"shape{i}", part)
    skeleton(writer, "skeleton")
    for i, part in enumerate(parts):
        texture(writer, f"texture{i}", part.texture)
    return writer.finish()
