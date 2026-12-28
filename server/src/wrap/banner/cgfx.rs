//! Minimal single-card NintendoWare CGFX model writer.

mod consts;

use consts::{
    BLEND_NONE, BLOB_ALIGN, BLOB_INDICES, BLOB_TEXELS, BLOB_VERTICES, BONE_FLAGS, BOX_TYPE, CARD_INDICES,
    CARD_VERTEX_BYTES, CGFX_VERSION, DATA_AT, DATA_DICTS, DATA_SIZE_AT, DEPTH_COMMANDS, DICT_HEADER_BYTES,
    DICT_NODE_BYTES, END_ALIGN, FILE_SIZE_AT, FIRST_STAGE, FLOAT, FRAGMENT_TAIL, IDENTITY, IMAG_ALIGN,
    IMAG_HEADER_BYTES, IMAGE_TEXTURE, INTERLEAVE_FLAGS, INTERLEAVE_USAGE, INTERLEAVED, LINKED_SHADER, LOC_COUNT,
    LOC_MAT_FRAGMENT, LOC_MAT_LIGHTING, LOC_MAT_MAPPER, LOC_MAT_REF, LOC_MAT_SAMPLER, LOC_MAT_SHADER, LOC_MATERIAL0,
    LOC_MATERIALS, LOC_MESH0, LOC_MESHES, LOC_MODEL, LOC_MODELS, LOC_SHAPE0, LOC_SHAPE0_ATTRS, LOC_SHAPE0_BONES,
    LOC_SHAPE0_BOX, LOC_SHAPE0_COMPS, LOC_SHAPE0_INDICES, LOC_SHAPE0_INTER, LOC_SHAPE0_OBJS, LOC_SHAPE0_POS,
    LOC_SHAPE0_PRIM, LOC_SHAPE0_PRIMS, LOC_SHAPE0_SET, LOC_SHAPE0_SETS, LOC_SHAPE0_STREAMS, LOC_SHAPE0_UV, LOC_SHAPES,
    LOC_SKEL_BONE, LOC_SKEL_BONES, LOC_SKELETON, LOC_TEXTURE0, LOC_TEXTURES, MATERIAL, MATERIAL_HASHES, MATERIAL_NAME,
    MATERIAL_REVISION, MESH, MODEL_REVISION, MODEL_WITH_SKELETON, OBJECT_REVISION, PASSING_SOURCES, PASSING_STAGES,
    POSITION, REFERENCE_TEXTURE, RGB8_BITS, RGB8_GL_FORMAT, RGB8_KIND, SAMPLER, SAMPLER_COMMANDS, SHAPE, SKELETON,
    STAGE_COLOUR, STENCIL_OPAQUE, TEXCOORD0, TEXTS, TEXTURE_INFO, TEXTURE_NAME, TRANSLATE_ANIMATION, TXT_BONE,
    TXT_EMPTY, TXT_MATERIAL, TXT_MODEL, TXT_SHADER, TXT_TEXTURE, UNIT_ORIENTATION, UNSIGNED_BYTE, VERTEX_BYTES,
    VERTEX_STREAM,
};

const MAX_PREFIX_BYTES: usize = 3072;
const MAX_POINTERS: usize = 64;
const PTR_LABEL: u8 = 0;
const PTR_TEXT: u8 = 1;
const PTR_BLOB: u8 = 2;

struct ConstWriter {
    data: [u8; MAX_PREFIX_BYTES],
    len: usize,
    labels: [u16; LOC_COUNT],
    pointers: [(u16, u8, u8); MAX_POINTERS],
    pointer_len: usize,
    imag_at: usize,
    tex_dims_a: usize,
    tex_dims_b: usize,
}

const fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    let mut i = 0;
    while i < bytes.len() {
        crc ^= bytes[i] as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            bit += 1;
        }
        i += 1;
    }
    crc
}

pub(super) const fn material_hash(kind: &str) -> u32 {
    let mut crc = !0u32;
    crc = crc32_update(crc, MATERIAL_NAME.as_bytes());
    crc = crc32_update(crc, b":");
    crc = crc32_update(crc, TEXTURE_NAME.as_bytes());
    crc = crc32_update(crc, b":o:");
    crc = crc32_update(crc, kind.as_bytes());
    !crc
}

const fn highest_bit(key: &[u8]) -> i32 {
    let mut at = key.len();
    while at > 0 {
        at -= 1;
        if key[at] != 0 {
            return ((at << 3) | (7 - key[at].leading_zeros() as usize)) as i32;
        }
    }
    0
}

impl ConstWriter {
    const fn new() -> ConstWriter {
        ConstWriter {
            data: [0u8; MAX_PREFIX_BYTES],
            len: 0,
            labels: [0; LOC_COUNT],
            pointers: [(0, 0, 0); MAX_POINTERS],
            pointer_len: 0,
            imag_at: 0,
            tex_dims_a: 0,
            tex_dims_b: 0,
        }
    }

    const fn mark(&mut self, loc: u8) {
        self.labels[loc as usize] = self.len as u16;
    }

    const fn bytes(&mut self, raw: &[u8]) {
        let mut i = 0;
        while i < raw.len() {
            self.data[self.len] = raw[i];
            self.len += 1;
            i += 1;
        }
    }

    const fn u16(&mut self, value: u16) {
        self.bytes(&value.to_le_bytes());
    }

    const fn u32(&mut self, value: u32) {
        self.bytes(&value.to_le_bytes());
    }

    const fn i32(&mut self, value: i32) {
        self.bytes(&value.to_le_bytes());
    }

    const fn u32s(&mut self, values: &[u32]) {
        let mut i = 0;
        while i < values.len() {
            self.u32(values[i]);
            i += 1;
        }
    }

    const fn zeros(&mut self, count: usize) {
        self.len += count * 4;
    }

    const fn f32s(&mut self, values: &[f32]) {
        let mut i = 0;
        while i < values.len() {
            self.bytes(&values[i].to_le_bytes());
            i += 1;
        }
    }

    const fn push_ptr(&mut self, kind: u8, id: u8) {
        self.pointers[self.pointer_len] = (self.len as u16, kind, id);
        self.pointer_len += 1;
        self.u32(0);
    }

    const fn to(&mut self, loc: u8) {
        self.push_ptr(PTR_LABEL, loc);
    }

    const fn text(&mut self, id: u8) {
        self.push_ptr(PTR_TEXT, id);
    }

    const fn blob(&mut self, id: u8) {
        self.push_ptr(PTR_BLOB, id);
    }

    const fn single_dict(&mut self, loc: u8, name: u8, target: u8) {
        self.mark(loc);
        self.bytes(b"DICT");
        self.u32s(&[DICT_HEADER_BYTES + DICT_NODE_BYTES * 2, 1]);
        self.i32(-1);
        self.u16(1);
        self.u16(0);
        self.zeros(2);
        self.i32(highest_bit(TEXTS[name as usize].as_bytes()));
        self.u16(0);
        self.u16(1);
        self.text(name);
        self.to(target);
    }

    const fn head(&mut self, kind: u32, magic: [u8; 4], revision: u32, name: u8) {
        self.u32(kind);
        self.bytes(&magic);
        self.u32(revision);
        self.text(name);
        self.zeros(2);
    }

    const fn write_u32_at(&mut self, at: usize, value: u32) {
        let raw = value.to_le_bytes();
        self.data[at] = raw[0];
        self.data[at + 1] = raw[1];
        self.data[at + 2] = raw[2];
        self.data[at + 3] = raw[3];
    }

    const fn pad_to(&mut self, align: usize) {
        self.len += (align - (self.len % align)) % align;
    }

    const fn finish_prefix(&mut self) {
        let mut texts = [0usize; TEXTS.len()];
        let mut i = 0;
        while i < TEXTS.len() {
            texts[i] = self.len;
            self.bytes(TEXTS[i].as_bytes());
            self.len += 1;
            i += 1;
        }
        self.len += (IMAG_ALIGN - ((self.len + IMAG_HEADER_BYTES) % IMAG_ALIGN)) % IMAG_ALIGN;
        self.imag_at = self.len;
        self.bytes(b"IMAG");
        self.u32(0);

        let mut places = [0usize; 3];
        self.pad_to(BLOB_ALIGN);
        places[BLOB_INDICES as usize] = self.len;
        self.bytes(&CARD_INDICES);
        self.pad_to(BLOB_ALIGN);
        places[BLOB_VERTICES as usize] = self.len;
        self.bytes(&CARD_VERTEX_BYTES);
        self.pad_to(IMAG_ALIGN);
        places[BLOB_TEXELS as usize] = self.len;

        self.write_u32_at(DATA_SIZE_AT, (self.imag_at - DATA_AT) as u32);
        let mut ptr = 0;
        while ptr < self.pointer_len {
            let (at_u16, kind, id) = self.pointers[ptr];
            let at = at_u16 as usize;
            let dest = match kind {
                PTR_LABEL => self.labels[id as usize] as usize,
                PTR_TEXT => texts[id as usize],
                _ => places[id as usize],
            };
            self.write_u32_at(at, ((dest as isize - at as isize) as i32) as u32);
            ptr += 1;
        }
    }
}

const fn write_material(writer: &mut ConstWriter) {
    writer.mark(LOC_MATERIAL0);
    writer.head(MATERIAL, *b"MTOB", MATERIAL_REVISION, TXT_MATERIAL);
    writer.zeros(3);
    writer.f32s(&[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    let mut i = 0;
    while i < 6 {
        writer.f32s(&[0.0, 0.0, 0.0, 1.0]);
        i += 1;
    }
    writer.bytes(&[0, 0, 0, 0, 255, 255, 255, 0, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 0, 0]);
    let mut color_idx = 0;
    while color_idx < 6 {
        writer.bytes(&[0, 0, 0, 255]);
        color_idx += 1;
    }
    writer.u32s(&[0, 0, 1, 0, 2, 0x0001_0040, 3]);
    writer.u32s(&DEPTH_COMMANDS);
    writer.u32(0);
    writer.f32s(&[0.0, 0.0, 0.0, 1.0]);
    writer.u32s(&BLEND_NONE);
    writer.u32s(&STENCIL_OPAQUE);
    writer.u32(1);
    let mut coord = 0;
    while coord < 3 {
        let scale = if coord == 0 { 1.0 } else { 0.0 };
        writer.zeros(4);
        writer.f32s(&[scale, scale, 0.0, 0.0, 0.0]);
        writer.u32(0);
        writer.f32s(&IDENTITY);
        coord += 1;
    }
    writer.to(LOC_MAT_MAPPER);
    writer.zeros(3);
    writer.to(LOC_MAT_SHADER);
    writer.to(LOC_MAT_FRAGMENT);
    writer.zeros(5);
    let mut hash_idx = 0;
    while hash_idx < MATERIAL_HASHES.len() {
        let hash = match MATERIAL_HASHES[hash_idx] {
            Some(name) => material_hash(name),
            None => 0,
        };
        writer.u32(hash);
        hash_idx += 1;
    }
    writer.u32(0);

    writer.mark(LOC_MAT_MAPPER);
    writer.u32s(&[TEXTURE_INFO, 0]);
    writer.to(LOC_MAT_REF);
    writer.to(LOC_MAT_SAMPLER);
    writer.u32s(&SAMPLER_COMMANDS);
    writer.mark(LOC_MAT_REF);
    writer.head(REFERENCE_TEXTURE, *b"TXOB", OBJECT_REVISION, TXT_TEXTURE);
    writer.text(TXT_TEXTURE);
    writer.u32(0);
    writer.mark(LOC_MAT_SAMPLER);
    writer.u32(SAMPLER);
    writer.to(LOC_MAT_MAPPER);
    writer.u32s(&[1, 0, 0, 0]);
    writer.f32s(&[1.0]);
    writer.u32(0);
    writer.mark(LOC_MAT_SHADER);
    writer.head(LINKED_SHADER, *b"SHDR", OBJECT_REVISION, TXT_SHADER);
    writer.text(TXT_SHADER);
    writer.u32(0);
    writer.mark(LOC_MAT_FRAGMENT);
    writer.f32s(&[0.0, 0.0, 0.0, 1.0]);
    writer.zeros(6);
    writer.to(LOC_MAT_LIGHTING);
    writer.u32s(&FIRST_STAGE);
    let mut stage = 0;
    while stage < PASSING_STAGES.len() {
        writer.u32s(&[0, PASSING_SOURCES, PASSING_STAGES[stage], 0, 0, STAGE_COLOUR, 0]);
        stage += 1;
    }
    writer.u32s(&FRAGMENT_TAIL);
    writer.mark(LOC_MAT_LIGHTING);
    writer.zeros(6);
}

const fn write_shape(writer: &mut ConstWriter) {
    writer.mark(LOC_SHAPE0);
    writer.head(SHAPE, *b"SOBJ", 0, TXT_EMPTY);
    writer.u32(0);
    writer.to(LOC_SHAPE0_BOX);
    writer.u32s(&[0, 0, 0, 1]);
    writer.to(LOC_SHAPE0_SETS);
    writer.u32s(&[0, 1]);
    writer.to(LOC_SHAPE0_ATTRS);
    writer.u32(0);
    writer.mark(LOC_SHAPE0_SETS);
    writer.to(LOC_SHAPE0_SET);
    writer.mark(LOC_SHAPE0_ATTRS);
    writer.to(LOC_SHAPE0_INTER);
    writer.mark(LOC_SHAPE0_BOX);
    writer.u32(BOX_TYPE);
    writer.f32s(&[0.0, 1.0, 0.0]);
    writer.f32s(&UNIT_ORIENTATION);
    writer.f32s(&[26.0, 13.0, 0.8]);
    writer.mark(LOC_SHAPE0_SET);
    writer.u32(1);
    writer.to(LOC_SHAPE0_BONES);
    writer.u32s(&[0, 1]);
    writer.to(LOC_SHAPE0_PRIMS);
    writer.mark(LOC_SHAPE0_BONES);
    writer.u32(0);
    writer.mark(LOC_SHAPE0_PRIMS);
    writer.to(LOC_SHAPE0_PRIM);
    writer.mark(LOC_SHAPE0_PRIM);
    writer.u32(1);
    writer.to(LOC_SHAPE0_STREAMS);
    writer.u32(1);
    writer.to(LOC_SHAPE0_OBJS);
    writer.mark(LOC_SHAPE0_STREAMS);
    writer.to(LOC_SHAPE0_INDICES);
    writer.mark(LOC_SHAPE0_OBJS);
    writer.u32(0);
    writer.mark(LOC_SHAPE0_INDICES);
    writer.u32(UNSIGNED_BYTE);
    writer.bytes(&[0, 1, 0, 0]);
    writer.u32(CARD_INDICES.len() as u32);
    writer.blob(BLOB_INDICES);
    writer.zeros(7);
    writer.mark(LOC_SHAPE0_INTER);
    writer.u32s(&[INTERLEAVED, INTERLEAVE_USAGE, INTERLEAVE_FLAGS, 0, 0, CARD_VERTEX_BYTES.len() as u32]);
    writer.blob(BLOB_VERTICES);
    writer.u32s(&[0, 0, VERTEX_BYTES, 2]);
    writer.to(LOC_SHAPE0_COMPS);
    writer.mark(LOC_SHAPE0_COMPS);
    writer.to(LOC_SHAPE0_POS);
    writer.to(LOC_SHAPE0_UV);
    let streams = [(LOC_SHAPE0_POS, POSITION, 3, 0), (LOC_SHAPE0_UV, TEXCOORD0, 2, 12)];
    let mut stream = 0;
    while stream < streams.len() {
        let (loc, usage, count, at) = streams[stream];
        writer.mark(loc);
        writer.u32s(&[VERTEX_STREAM, usage, 0, 0, 0, 0, 0, 0, 0, FLOAT, count]);
        writer.f32s(&[1.0]);
        writer.u32(at);
        stream += 1;
    }
}

const fn write_skeleton(writer: &mut ConstWriter) {
    writer.mark(LOC_SKELETON);
    writer.head(SKELETON, *b"SOBJ", 0, TXT_EMPTY);
    writer.u32(1);
    writer.to(LOC_SKEL_BONES);
    writer.to(LOC_SKEL_BONE);
    writer.u32s(&[0, TRANSLATE_ANIMATION]);
    writer.single_dict(LOC_SKEL_BONES, TXT_BONE, LOC_SKEL_BONE);
    writer.mark(LOC_SKEL_BONE);
    writer.text(TXT_BONE);
    writer.u32s(&[BONE_FLAGS, 0]);
    writer.i32(-1);
    writer.zeros(4);
    writer.f32s(&[1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    let mut i = 0;
    while i < 3 {
        writer.f32s(&IDENTITY);
        i += 1;
    }
    writer.zeros(3);
}

const fn build_template() -> ConstWriter {
    let mut writer = ConstWriter::new();
    writer.bytes(b"CGFX");
    writer.u16(0xFEFF);
    writer.u16(DATA_AT as u16);
    writer.u32s(&[CGFX_VERSION, 0, 2]);
    writer.bytes(b"DATA");
    writer.u32s(&[0, 1]);
    writer.to(LOC_MODELS);
    writer.u32(1);
    writer.to(LOC_TEXTURES);
    writer.zeros(2 * (DATA_DICTS - 2));
    writer.single_dict(LOC_MODELS, TXT_MODEL, LOC_MODEL);
    writer.single_dict(LOC_TEXTURES, TXT_TEXTURE, LOC_TEXTURE0);

    writer.mark(LOC_MODEL);
    writer.head(MODEL_WITH_SKELETON, *b"CMDL", MODEL_REVISION, TXT_MODEL);
    writer.u32s(&[1, 1, 0, 0, 0, 0]);
    writer.f32s(&[1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    writer.f32s(&IDENTITY);
    writer.f32s(&IDENTITY);
    let groups = [LOC_MESHES, LOC_MATERIALS, LOC_SHAPES];
    let mut group = 0;
    while group < groups.len() {
        writer.u32(1);
        writer.to(groups[group]);
        group += 1;
    }
    writer.u32s(&[0, 0, 1, 0, 0]);
    writer.to(LOC_SKELETON);
    writer.mark(LOC_MESHES);
    writer.to(LOC_MESH0);
    writer.mark(LOC_SHAPES);
    writer.to(LOC_SHAPE0);
    writer.single_dict(LOC_MATERIALS, TXT_MATERIAL, LOC_MATERIAL0);

    writer.mark(LOC_MESH0);
    writer.head(MESH, *b"SOBJ", 0, TXT_EMPTY);
    writer.zeros(2);
    writer.to(LOC_MODEL);
    writer.bytes(&[1, 0, 0xFF, 0xFF]);
    writer.zeros(18);
    writer.text(TXT_EMPTY);
    writer.zeros(3);

    write_material(&mut writer);
    write_shape(&mut writer);
    write_skeleton(&mut writer);

    writer.mark(LOC_TEXTURE0);
    writer.head(IMAGE_TEXTURE, *b"TXOB", OBJECT_REVISION, TXT_TEXTURE);
    writer.tex_dims_a = writer.len;
    writer.u32s(&[0, 0, RGB8_GL_FORMAT, UNSIGNED_BYTE, 1, 0, 0, RGB8_KIND, 4]);
    writer.tex_dims_b = writer.len;
    writer.zeros(3);
    writer.blob(BLOB_TEXELS);
    writer.u32s(&[0, RGB8_BITS, 0, 0]);

    writer.finish_prefix();
    writer
}

const TEMPLATE: ConstWriter = build_template();
const PREFIX_LEN: usize = TEMPLATE.len;
const IMAG_AT: usize = TEMPLATE.imag_at;
const TEX_DIMS_A: usize = TEMPLATE.tex_dims_a;
const TEX_DIMS_B: usize = TEMPLATE.tex_dims_b;
const CARD_PREFIX: [u8; PREFIX_LEN] = {
    let mut out = [0u8; PREFIX_LEN];
    let mut i = 0;
    while i < PREFIX_LEN {
        out[i] = TEMPLATE.data[i];
        i += 1;
    }
    out
};

fn put_u32(buf: &mut [u8], at: usize, value: u32) {
    buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// Builds a CGFX model with one RGB8 texture.
#[inline(never)]
#[optimize(size)]
pub(super) fn build_card_model(width: u32, height: u32, texels: &[u8]) -> Vec<u8> {
    let raw_len = PREFIX_LEN + texels.len();
    let tail_pad = (END_ALIGN - (raw_len % END_ALIGN)) % END_ALIGN;
    let total = raw_len + tail_pad;
    let mut out = vec![0u8; total];
    out[..PREFIX_LEN].copy_from_slice(&CARD_PREFIX);
    out[PREFIX_LEN..raw_len].copy_from_slice(texels);
    put_u32(&mut out, FILE_SIZE_AT, total as u32);
    put_u32(&mut out, IMAG_AT + 4, (total - IMAG_AT) as u32);
    put_u32(&mut out, TEX_DIMS_A, height);
    put_u32(&mut out, TEX_DIMS_A + 4, width);
    put_u32(&mut out, TEX_DIMS_B, height);
    put_u32(&mut out, TEX_DIMS_B + 4, width);
    put_u32(&mut out, TEX_DIMS_B + 8, texels.len() as u32);
    out
}
