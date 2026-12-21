"""Reads a banner model file back, refusing any layout tools/banner_cgfx.py does not write."""

import struct
from typing import NamedTuple

import banner_cgfx as cgfx

HEADER_SIZE_AT = 0x06
DICT_COUNT_AT = 0x08
OBJECT_FIELDS = 0x18
MODEL_ANIMATION_GROUPS, MODEL_MESHES, MODEL_MATERIALS, MODEL_SHAPES, MODEL_SKELETON = 0x28, 0xB4, 0xBC, 0xC4, 0xE0
MESH_SHAPE, MESH_MATERIAL = 0x18, 0x1C
MATERIAL_TRANSLUCENCY, MATERIAL_DEPTH, MATERIAL_BLEND, MATERIAL_MAPPER = 0x20, 0x118, 0x12C, 0x274
MAPPER_REFERENCE, REFERENCE_LINK = 0x08, 0x18
SHAPE_BOX, SHAPE_SETS, SHAPE_ATTRIBUTES = 0x1C, 0x2C, 0x38
BOX_CENTRE, BOX_SIZE = 0x04, 0x34
SET_PRIMITIVES = 0x0C
INDEX_FORMAT, INDEX_MODE, INDEX_DATA = 0x00, 0x04, 0x08
STREAM_DATA, STREAM_STRIDE, STREAM_PARTS = 0x14, 0x24, 0x28
PART_USAGE, PART_FORMAT, PART_COUNT, PART_OFFSET = 0x04, 0x24, 0x28, 0x30
SKELETON_BONES = 0x18
BONE_FLAGS_AT, BONE_TRANSLATION, BONE_BILLBOARD = 0x04, 0x38, 0xD4
TEXTURE_HEIGHT, TEXTURE_KIND, TEXTURE_IMAGE = 0x18, 0x34, 0x38
IMAGE_DATA = 0x08
COMPONENTS = ((cgfx.POSITION, cgfx.FLOAT, 3, cgfx.POSITION_AT), (cgfx.TEXCOORD0, cgfx.FLOAT, 2, cgfx.TEXCOORD_AT))


class Shape(NamedTuple):
    vertices: list
    indices: list
    box_centre: tuple
    box_size: tuple


class Material(NamedTuple):
    name: str
    texture: str
    is_translucent: bool
    depth_flags: int


class Bone(NamedTuple):
    flags: int
    translation: tuple
    billboard: int


class Image(NamedTuple):
    width: int
    height: int
    kind: int
    at: int
    size: int


class Model(NamedTuple):
    shapes: list
    materials: list
    bone: Bone
    textures: dict
    imag: int


def require(condition, what):
    if not condition:
        raise ValueError(what)


def word(data, at):
    return struct.unpack_from("<I", data, at)[0]


def target(data, at):
    offset = struct.unpack_from("<i", data, at)[0]
    return at + offset if offset else None


def items(data, at):
    """A count and the place of an array of pointers, followed."""
    array = target(data, at + 4)
    return [target(data, array + 4 * i) for i in range(word(data, at))]


def text(data, at):
    return data[at : data.index(b"\0", at)].decode("ascii")


def entries(data, at):
    """(name, object) for each entry of the dictionary a count and pointer at `at` name."""
    found = target(data, at + 4)
    if not word(data, at):
        return []
    require(data[found : found + 4] == b"DICT", "a dictionary without its magic")
    count = word(data, found + DICT_COUNT_AT)
    nodes, out = [], []
    for i in range(count + 1):
        node = found + cgfx.DICT_HEADER_BYTES + cgfx.DICT_NODE_BYTES * i
        bit, left, right = struct.unpack_from("<iHH", data, node)
        name = None if i == 0 else text(data, target(data, node + 8))
        nodes.append((bit, left, right, name))
        if i:
            out.append((name, target(data, node + 12)))
    for i, (name, _) in enumerate(out, 1):
        require(cgfx.lookup(nodes, name) == i, f"dictionary lookup misses {name}")
    return out


def only(found, what):
    require(len(found) == 1, f"{len(found)} {what}, not one")
    return found[0]


def shape(data, at):
    primitive = only(items(data, only(items(data, at + SHAPE_SETS), "primitive sets") + SET_PRIMITIVES), "primitives")
    indices = only(items(data, primitive), "index streams")
    require(word(data, indices + INDEX_FORMAT) == cgfx.UNSIGNED_BYTE, "indices that are not bytes")
    require(data[indices + INDEX_MODE] == cgfx.TRIANGLES, "a primitive that is not triangles")
    stream = only(items(data, at + SHAPE_ATTRIBUTES), "vertex streams")
    require(word(data, stream) == cgfx.INTERLEAVED, "a vertex stream that is not interleaved")
    require(word(data, stream + STREAM_STRIDE) == cgfx.VERTEX_BYTES, "another vertex size")
    layout = tuple(
        tuple(word(data, part + field) for field in (PART_USAGE, PART_FORMAT, PART_COUNT, PART_OFFSET))
        for part in items(data, stream + STREAM_PARTS)
    )
    require(layout == COMPONENTS, f"another vertex layout: {layout}")
    count, start = word(data, indices + INDEX_DATA), target(data, indices + INDEX_DATA + 4)
    size, first = word(data, stream + STREAM_DATA), target(data, stream + STREAM_DATA + 4)
    require(size % cgfx.VERTEX_BYTES == 0, "truncated vertex data")
    vertices = [cgfx.Vertex(*struct.unpack_from(cgfx.VERTEX_LAYOUT, data, first + at)) for at in range(0, size, cgfx.VERTEX_BYTES)]
    box = target(data, at + SHAPE_BOX)
    return Shape(
        vertices,
        list(data[start : start + count]),
        struct.unpack_from("<3f", data, box + BOX_CENTRE),
        struct.unpack_from("<3f", data, box + BOX_SIZE),
    )


def material(data, at):
    reference = target(data, target(data, at + MATERIAL_MAPPER) + MAPPER_REFERENCE)
    return Material(
        text(data, target(data, at + 0x0C)),
        text(data, target(data, reference + REFERENCE_LINK)),
        bool(word(data, at + MATERIAL_TRANSLUCENCY)) and word(data, at + MATERIAL_BLEND) == 1,
        word(data, at + MATERIAL_DEPTH),
    )


def read(data):
    """The model in `data`: its shapes and materials in mesh order, its bone and textures."""
    require(data[:4] == b"CGFX" and word(data, cgfx.FILE_SIZE_AT) == len(data), "not a whole model")
    block = struct.unpack_from("<H", data, HEADER_SIZE_AT)[0]
    imag = block + word(data, block + 4)
    require(data[imag : imag + 4] == b"IMAG" and imag + word(data, imag + 4) == len(data), "no image block at the end")
    require(all(word(data, block + 8 + 8 * i) == 0 for i in range(2, cgfx.DATA_DICTS)), "extra sections in DATA")
    model = only(entries(data, block + 8), "models")[1]
    require(word(data, model + MODEL_ANIMATION_GROUPS) == 0, "animation groups in model")
    shapes = items(data, model + MODEL_SHAPES)
    materials = [found for _, found in entries(data, model + MODEL_MATERIALS)]
    meshes = [(word(data, at + MESH_SHAPE), word(data, at + MESH_MATERIAL)) for at in items(data, model + MODEL_MESHES)]
    require(meshes == [(i, i) for i in range(len(shapes))] and len(materials) == len(shapes), "meshes out of order")
    bone = only(entries(data, target(data, model + MODEL_SKELETON) + SKELETON_BONES), "bones")[1]
    images = {}
    for name, at in entries(data, block + 0x10):
        image = target(data, at + TEXTURE_IMAGE)
        height, width = struct.unpack_from("<2I", data, at + TEXTURE_HEIGHT)
        place = target(data, image + IMAGE_DATA + 4)
        images[name] = Image(width, height, word(data, at + TEXTURE_KIND), place, word(data, image + IMAGE_DATA))
    return Model(
        [shape(data, at) for at in shapes],
        [material(data, at) for at in materials],
        Bone(
            word(data, bone + BONE_FLAGS_AT),
            struct.unpack_from("<3f", data, bone + BONE_TRANSLATION),
            word(data, bone + BONE_BILLBOARD),
        ),
        images,
        imag,
    )
