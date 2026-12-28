//! Minimal single-card NintendoWare CGFX model writer.

use std::collections::HashMap;

const MODEL: &str = "COMMON";
const BONE: &str = "banner";
const MATERIAL_NAME: &str = "mt_card";
const TEXTURE_NAME: &str = "COMMON1";
const SHADER: &str = "DefaultShader";

const CGFX_VERSION: u32 = 0x0500_0000;
const MODEL_REVISION: u32 = 0x0700_0000;
const OBJECT_REVISION: u32 = 0x0500_0000;
const MATERIAL_REVISION: u32 = 0x0600_0100;
const DATA_DICTS: usize = 15;
const FILE_SIZE_AT: usize = 0x0C;
const DATA_AT: usize = 0x14;
const DATA_SIZE_AT: usize = 0x18;
const DICT_HEADER_BYTES: u32 = 12;
const DICT_NODE_BYTES: u32 = 16;
const IMAG_HEADER_BYTES: usize = 8;
const IMAG_ALIGN: usize = 128;
const BLOB_ALIGN: usize = 16;
const END_ALIGN: usize = 16;

const MODEL_WITH_SKELETON: u32 = 0x4000_0092;
const MESH: u32 = 0x0100_0000;
const SHAPE: u32 = 0x1000_0001;
const SKELETON: u32 = 0x0200_0000;
const MATERIAL: u32 = 0x0800_0000;
const TEXTURE_INFO: u32 = 0x8000_0000;
const REFERENCE_TEXTURE: u32 = 0x2000_0004;
const SAMPLER: u32 = 0x8000_0000;
const LINKED_SHADER: u32 = 0x8000_0001;
const IMAGE_TEXTURE: u32 = 0x2000_0011;
const BOX_TYPE: u32 = 0x8000_0000;
const VERTEX_STREAM: u32 = 0x4000_0001;
const INTERLEAVED: u32 = 0x4000_0002;
const INTERLEAVE_USAGE: u32 = 21;
const INTERLEAVE_FLAGS: u32 = 2;
const POSITION: u32 = 0;
const TEXCOORD0: u32 = 4;
const UNSIGNED_BYTE: u32 = 0x1401;
const FLOAT: u32 = 0x1406;
const RGB8_KIND: u32 = 1;
const RGB8_GL_FORMAT: u32 = 0x6754;
const RGB8_BITS: u32 = 24;
const BONE_FLAGS: u32 = 0x19F;
const TRANSLATE_ANIMATION: u32 = 2;
const VERTEX_BYTES: u32 = 20;

const IDENTITY: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
const UNIT_ORIENTATION: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
const DEPTH_COMMANDS: [u32; 4] = [0x0000_0041, 0x0001_0107, 0x0300_0000, 0x0008_0126];
const BLEND_NONE: [u32; 6] = [0x00E4_0100, 0x803F_0100, 0x0101_0000, 0, 0xFF00_0000, 0];
const STENCIL_OPAQUE: [u32; 4] = [0xFF00_0000, 0x000D_0105, 0, 0x000F_0106];
const SAMPLER_COMMANDS: [u32; 15] =
    [0, 0x0001_008E, 0xFF00_0000, 0x809F_0081, 0, 0x0000_2206, 0, 0, 0, 0, 0, 0, 0, 0, 0x0000_0038];
const FIRST_STAGE: [u32; 7] = [0, 0x0E30_0E30, 0x804F_00C0, 0, 0x0001_0001, 0xFF00_0000, 0];
const PASSING_SOURCES: u32 = 0x0E1F_0E1F;
const STAGE_COLOUR: u32 = 0xFF00_0000;
const PASSING_STAGES: [u32; 5] = [0x804F_00C8, 0x804F_00D0, 0x804F_00D8, 0x804F_00F0, 0x804F_00F8];
const FRAGMENT_TAIL: [u32; 8] =
    [0x0000_0010, 0x000F_0104, 0xFF00_0000, 0x000F_00FD, 0, 0x0002_00E0, 0x0000_0400, 0x0002_01C3];
const MATERIAL_HASHES: [Option<&str>; 13] = [
    Some("shading"),
    Some("shparam"),
    Some("texcoord"),
    Some("sampler"),
    None,
    Some("matcol"),
    Some("rast"),
    Some("fraglight"),
    None,
    Some("lutparam"),
    Some("combiner"),
    Some("alphatest"),
    Some("fragop"),
];

/// Double-sided 26x13 card centered at HOME Menu camera height.
const CARD_VERTICES: [[f32; 5]; 8] = [
    [-13.0, -5.5, 0.4, 0.0, 0.0],
    [13.0, -5.5, 0.4, 1.0, 0.0],
    [13.0, 7.5, 0.4, 1.0, 1.0],
    [-13.0, 7.5, 0.4, 0.0, 1.0],
    [13.0, -5.5, -0.4, 0.0, 0.0],
    [-13.0, -5.5, -0.4, 1.0, 0.0],
    [-13.0, 7.5, -0.4, 1.0, 1.0],
    [13.0, 7.5, -0.4, 0.0, 1.0],
];
const CARD_INDICES: [u8; 12] = [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];

#[derive(Clone, Copy)]
enum Target {
    Label(&'static str),
    Text(&'static str),
    Blob(&'static str),
}

struct Writer<'a> {
    data: Vec<u8>,
    labels: HashMap<&'static str, usize>,
    pointers: Vec<(usize, Target)>,
    blobs: Vec<(&'static str, usize, &'a [u8])>,
}

impl<'a> Writer<'a> {
    fn new(capacity: usize) -> Writer<'a> {
        Writer { data: Vec::with_capacity(capacity), labels: HashMap::new(), pointers: Vec::new(), blobs: Vec::new() }
    }

    fn mark(&mut self, label: &'static str) {
        self.labels.insert(label, self.data.len());
    }

    fn bytes(&mut self, raw: &[u8]) {
        self.data.extend_from_slice(raw);
    }

    fn u16(&mut self, value: u16) {
        self.data.extend_from_slice(&value.to_le_bytes());
    }

    fn u32(&mut self, value: u32) {
        self.data.extend_from_slice(&value.to_le_bytes());
    }

    fn i32(&mut self, value: i32) {
        self.data.extend_from_slice(&value.to_le_bytes());
    }

    fn u32s(&mut self, values: &[u32]) {
        values.iter().for_each(|value| self.u32(*value));
    }

    fn zeros(&mut self, count: usize) {
        self.data.resize(self.data.len() + count * 4, 0);
    }

    fn f32(&mut self, value: f32) {
        self.data.extend_from_slice(&value.to_le_bytes());
    }

    fn f32s(&mut self, values: &[f32]) {
        values.iter().for_each(|value| self.f32(*value));
    }

    fn to(&mut self, label: &'static str) {
        self.pointers.push((self.data.len(), Target::Label(label)));
        self.u32(0);
    }

    fn text(&mut self, value: &'static str) {
        self.pointers.push((self.data.len(), Target::Text(value)));
        self.u32(0);
    }

    fn blob(&mut self, key: &'static str, align: usize, payload: &'a [u8]) {
        self.blobs.push((key, align, payload));
        self.pointers.push((self.data.len(), Target::Blob(key)));
        self.u32(0);
    }

    /// Single-entry Patricia lookup dictionary matching NintendoWare DICT.
    fn single_dict(&mut self, label: &'static str, name: &'static str, target: &'static str) {
        self.mark(label);
        self.bytes(b"DICT");
        self.u32(DICT_HEADER_BYTES + DICT_NODE_BYTES * 2);
        self.u32(1);
        // Root node.
        self.i32(-1);
        self.u16(1);
        self.u16(0);
        self.u32s(&[0, 0]);
        // Single leaf node.
        self.i32(highest_bit(name.as_bytes()));
        self.u16(0);
        self.u16(1);
        self.text(name);
        self.to(target);
    }

    fn head(&mut self, kind: u32, magic: [u8; 4], revision: u32, name: &'static str) {
        self.u32(kind);
        self.bytes(&magic);
        self.u32(revision);
        self.text(name);
        self.zeros(2);
    }

    fn finish(mut self) -> Vec<u8> {
        let mut texts: HashMap<&'static str, usize> = HashMap::new();
        for &(_, target) in &self.pointers {
            if let Target::Text(value) = target
                && !texts.contains_key(value)
            {
                texts.insert(value, self.data.len());
                self.data.extend_from_slice(value.as_bytes());
                self.data.push(0);
            }
        }
        let pad = (IMAG_ALIGN - ((self.data.len() + IMAG_HEADER_BYTES) % IMAG_ALIGN)) % IMAG_ALIGN;
        self.data.resize(self.data.len() + pad, 0);
        let imag_at = self.data.len();
        self.bytes(b"IMAG");
        self.u32(0);

        let mut places: HashMap<&'static str, usize> = HashMap::new();
        for &(key, align, payload) in &self.blobs {
            let align_pad = (align - (self.data.len() % align)) % align;
            self.data.resize(self.data.len() + align_pad, 0);
            places.insert(key, self.data.len());
            self.data.extend_from_slice(payload);
        }
        let tail_pad = (END_ALIGN - (self.data.len() % END_ALIGN)) % END_ALIGN;
        self.data.resize(self.data.len() + tail_pad, 0);

        let total = self.data.len() as u32;
        let imag_size = (self.data.len() - imag_at) as u32;
        self.data[FILE_SIZE_AT..FILE_SIZE_AT + 4].copy_from_slice(&total.to_le_bytes());
        self.data[DATA_SIZE_AT..DATA_SIZE_AT + 4].copy_from_slice(&((imag_at - DATA_AT) as u32).to_le_bytes());
        self.data[imag_at + 4..imag_at + 8].copy_from_slice(&imag_size.to_le_bytes());

        for (at, target) in self.pointers {
            let dest = match target {
                Target::Label(key) => self.labels.get(key).copied().unwrap_or(at),
                Target::Text(key) => texts.get(key).copied().unwrap_or(at),
                Target::Blob(key) => places.get(key).copied().unwrap_or(at),
            };
            let rel = (dest as isize - at as isize) as i32;
            self.data[at..at + 4].copy_from_slice(&rel.to_le_bytes());
        }
        self.data
    }
}

fn highest_bit(key: &[u8]) -> i32 {
    for (at, &byte) in key.iter().enumerate().rev() {
        if byte != 0 {
            return ((at << 3) | (7 - byte.leading_zeros() as usize)) as i32;
        }
    }
    0
}

fn write_material(writer: &mut Writer<'_>) {
    writer.mark("material0");
    writer.head(MATERIAL, *b"MTOB", MATERIAL_REVISION, MATERIAL_NAME);
    writer.zeros(3);
    // Eleven float RGBA colours.
    writer.f32s(&[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0]);
    writer.f32s(&[0.0, 0.0, 0.0, 0.0]);
    for _ in 0..6 {
        writer.f32s(&[0.0, 0.0, 0.0, 1.0]);
    }
    // Eleven byte RGBA colours.
    writer.bytes(&[0, 0, 0, 0, 255, 255, 255, 0, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 0, 0]);
    for _ in 0..6 {
        writer.bytes(&[0, 0, 0, 255]);
    }
    // Rasterization, depth, blend, stencil.
    writer.u32s(&[0, 0, 1]);
    writer.f32(0.0);
    writer.u32s(&[2, 0x0001_0040, 3]);
    writer.u32s(&DEPTH_COMMANDS);
    writer.u32(0);
    writer.f32s(&[0.0, 0.0, 0.0, 1.0]);
    writer.u32s(&BLEND_NONE);
    writer.u32s(&STENCIL_OPAQUE);
    writer.u32(1);
    for coord in 0..3 {
        let scale = if coord == 0 { 1.0 } else { 0.0 };
        writer.zeros(4);
        writer.f32s(&[scale, scale, 0.0, 0.0, 0.0]);
        writer.u32(0);
        writer.f32s(&IDENTITY);
    }
    writer.to("mat.mapper");
    writer.zeros(3);
    writer.to("mat.shader");
    writer.to("mat.fragment");
    writer.zeros(5);
    for kind in MATERIAL_HASHES {
        let hash =
            kind.map_or(0, |name| crc32fast::hash(format!("{MATERIAL_NAME}:{TEXTURE_NAME}:o:{name}").as_bytes()));
        writer.u32(hash);
    }
    writer.u32(0);

    writer.mark("mat.mapper");
    writer.u32s(&[TEXTURE_INFO, 0]);
    writer.to("mat.ref");
    writer.to("mat.sampler");
    writer.u32s(&SAMPLER_COMMANDS);
    writer.mark("mat.ref");
    writer.head(REFERENCE_TEXTURE, *b"TXOB", OBJECT_REVISION, TEXTURE_NAME);
    writer.text(TEXTURE_NAME);
    writer.u32(0);
    writer.mark("mat.sampler");
    writer.u32(SAMPLER);
    writer.to("mat.mapper");
    writer.u32s(&[1, 0, 0, 0]);
    writer.f32(1.0);
    writer.u32(0);
    writer.mark("mat.shader");
    writer.head(LINKED_SHADER, *b"SHDR", OBJECT_REVISION, SHADER);
    writer.text(SHADER);
    writer.u32(0);
    writer.mark("mat.fragment");
    writer.f32s(&[0.0, 0.0, 0.0, 1.0]);
    writer.zeros(6);
    writer.to("mat.lighting");
    writer.u32s(&FIRST_STAGE);
    for command in PASSING_STAGES {
        writer.u32s(&[0, PASSING_SOURCES, command, 0, 0, STAGE_COLOUR, 0]);
    }
    writer.u32s(&FRAGMENT_TAIL);
    writer.mark("mat.lighting");
    writer.zeros(6);
}

fn write_shape<'a>(writer: &mut Writer<'a>, vertices: &'a [u8]) {
    writer.mark("shape0");
    writer.head(SHAPE, *b"SOBJ", 0, "");
    writer.u32(0);
    writer.to("shape0.box");
    writer.f32s(&[0.0, 0.0, 0.0]);
    writer.u32(1);
    writer.to("shape0.sets");
    writer.u32s(&[0, 1]);
    writer.to("shape0.attrs");
    writer.u32(0);
    writer.mark("shape0.sets");
    writer.to("shape0.set");
    writer.mark("shape0.attrs");
    writer.to("shape0.inter");
    writer.mark("shape0.box");
    writer.u32(BOX_TYPE);
    writer.f32s(&[0.0, 1.0, 0.0]);
    writer.f32s(&UNIT_ORIENTATION);
    writer.f32s(&[26.0, 13.0, 0.8]);
    writer.mark("shape0.set");
    writer.u32(1);
    writer.to("shape0.bones");
    writer.u32s(&[0, 1]);
    writer.to("shape0.prims");
    writer.mark("shape0.bones");
    writer.u32(0);
    writer.mark("shape0.prims");
    writer.to("shape0.prim");
    writer.mark("shape0.prim");
    writer.u32(1);
    writer.to("shape0.streams");
    writer.u32(1);
    writer.to("shape0.objs");
    writer.mark("shape0.streams");
    writer.to("shape0.indices");
    writer.mark("shape0.objs");
    writer.u32(0);
    writer.mark("shape0.indices");
    writer.u32(UNSIGNED_BYTE);
    writer.bytes(&[0, 1]);
    writer.u16(0);
    writer.u32(CARD_INDICES.len() as u32);
    writer.blob("indices", BLOB_ALIGN, &CARD_INDICES);
    writer.zeros(7);
    writer.mark("shape0.inter");
    writer.u32s(&[INTERLEAVED, INTERLEAVE_USAGE, INTERLEAVE_FLAGS, 0, 0, vertices.len() as u32]);
    writer.blob("vertices", BLOB_ALIGN, vertices);
    writer.u32s(&[0, 0, VERTEX_BYTES, 2]);
    writer.to("shape0.comps");
    writer.mark("shape0.comps");
    writer.to("shape0.pos");
    writer.to("shape0.uv");
    for (label, usage, count, at) in [("shape0.pos", POSITION, 3, 0), ("shape0.uv", TEXCOORD0, 2, 12)] {
        writer.mark(label);
        writer.u32s(&[VERTEX_STREAM, usage, 0, 0, 0, 0, 0, 0, 0, FLOAT, count]);
        writer.f32(1.0);
        writer.u32(at);
    }
}

fn write_skeleton(writer: &mut Writer<'_>) {
    writer.mark("skeleton");
    writer.head(SKELETON, *b"SOBJ", 0, "");
    writer.u32(1);
    writer.to("skel.bones");
    writer.to("skel.bone");
    writer.u32s(&[0, TRANSLATE_ANIMATION]);
    writer.single_dict("skel.bones", BONE, "skel.bone");
    writer.mark("skel.bone");
    writer.text(BONE);
    writer.u32(BONE_FLAGS);
    writer.i32(0);
    writer.i32(-1);
    writer.zeros(4);
    writer.f32s(&[1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    for _ in 0..3 {
        writer.f32s(&IDENTITY);
    }
    writer.zeros(3);
}

/// Builds a CGFX model with one RGB8 texture.
#[inline(never)]
pub(super) fn build_card_model(width: u32, height: u32, texels: &[u8]) -> Vec<u8> {
    let mut vertices = Vec::with_capacity(CARD_VERTICES.len() * VERTEX_BYTES as usize);
    for vertex in CARD_VERTICES {
        vertex.iter().for_each(|coord| vertices.extend_from_slice(&coord.to_le_bytes()));
    }
    let mut writer = Writer::new(texels.len() + 3072);
    writer.bytes(b"CGFX");
    writer.u16(0xFEFF);
    writer.u16(DATA_AT as u16);
    writer.u32s(&[CGFX_VERSION, 0, 2]);
    writer.bytes(b"DATA");
    writer.u32(0);
    writer.u32(1);
    writer.to("models");
    writer.u32(1);
    writer.to("textures");
    writer.zeros(2 * (DATA_DICTS - 2));
    writer.single_dict("models", MODEL, MODEL);
    writer.single_dict("textures", TEXTURE_NAME, "texture0");

    writer.mark(MODEL);
    writer.head(MODEL_WITH_SKELETON, *b"CMDL", MODEL_REVISION, MODEL);
    writer.u32s(&[1, 1, 0, 0, 0, 0]);
    writer.f32s(&[1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    writer.f32s(&IDENTITY);
    writer.f32s(&IDENTITY);
    for target in ["meshes", "materials", "shapes"] {
        writer.u32(1);
        writer.to(target);
    }
    writer.u32s(&[0, 0, 1, 0, 0]);
    writer.to("skeleton");
    writer.mark("meshes");
    writer.to("mesh0");
    writer.mark("shapes");
    writer.to("shape0");
    writer.single_dict("materials", MATERIAL_NAME, "material0");

    writer.mark("mesh0");
    writer.head(MESH, *b"SOBJ", 0, "");
    writer.zeros(2);
    writer.to(MODEL);
    writer.bytes(&[1, 0]);
    writer.u16(0xFFFF);
    writer.zeros(18);
    writer.text("");
    writer.zeros(3);

    write_material(&mut writer);
    write_shape(&mut writer, &vertices);
    write_skeleton(&mut writer);

    writer.mark("texture0");
    writer.head(IMAGE_TEXTURE, *b"TXOB", OBJECT_REVISION, TEXTURE_NAME);
    writer.u32s(&[height, width, RGB8_GL_FORMAT, UNSIGNED_BYTE, 1, 0, 0, RGB8_KIND, 4]);
    writer.u32s(&[height, width, texels.len() as u32]);
    writer.blob("texels", IMAG_ALIGN, texels);
    writer.u32s(&[0, RGB8_BITS, 0, 0]);

    writer.finish()
}
