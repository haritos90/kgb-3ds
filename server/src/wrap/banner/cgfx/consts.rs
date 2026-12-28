//! NintendoWare CGFX constants and static card geometry tables.

pub(super) const MODEL: &str = "COMMON";
pub(super) const BONE: &str = "banner";
pub(super) const MATERIAL_NAME: &str = "mt_card";
pub(super) const TEXTURE_NAME: &str = "COMMON1";
pub(super) const SHADER: &str = "DefaultShader";

pub(super) const CGFX_VERSION: u32 = 0x0500_0000;
pub(super) const MODEL_REVISION: u32 = 0x0700_0000;
pub(super) const OBJECT_REVISION: u32 = 0x0500_0000;
pub(super) const MATERIAL_REVISION: u32 = 0x0600_0100;
pub(super) const DATA_DICTS: usize = 15;
pub(super) const FILE_SIZE_AT: usize = 0x0C;
pub(super) const DATA_AT: usize = 0x14;
pub(super) const DATA_SIZE_AT: usize = 0x18;
pub(super) const DICT_HEADER_BYTES: u32 = 12;
pub(super) const DICT_NODE_BYTES: u32 = 16;
pub(super) const IMAG_HEADER_BYTES: usize = 8;
pub(super) const IMAG_ALIGN: usize = 128;
pub(super) const BLOB_ALIGN: usize = 16;
pub(super) const END_ALIGN: usize = 16;

pub(super) const MODEL_WITH_SKELETON: u32 = 0x4000_0092;
pub(super) const MESH: u32 = 0x0100_0000;
pub(super) const SHAPE: u32 = 0x1000_0001;
pub(super) const SKELETON: u32 = 0x0200_0000;
pub(super) const MATERIAL: u32 = 0x0800_0000;
pub(super) const TEXTURE_INFO: u32 = 0x8000_0000;
pub(super) const REFERENCE_TEXTURE: u32 = 0x2000_0004;
pub(super) const SAMPLER: u32 = 0x8000_0000;
pub(super) const LINKED_SHADER: u32 = 0x8000_0001;
pub(super) const IMAGE_TEXTURE: u32 = 0x2000_0011;
pub(super) const BOX_TYPE: u32 = 0x8000_0000;
pub(super) const VERTEX_STREAM: u32 = 0x4000_0001;
pub(super) const INTERLEAVED: u32 = 0x4000_0002;
pub(super) const INTERLEAVE_USAGE: u32 = 21;
pub(super) const INTERLEAVE_FLAGS: u32 = 2;
pub(super) const POSITION: u32 = 0;
pub(super) const TEXCOORD0: u32 = 4;
pub(super) const UNSIGNED_BYTE: u32 = 0x1401;
pub(super) const FLOAT: u32 = 0x1406;
pub(super) const RGB8_KIND: u32 = 1;
pub(super) const RGB8_GL_FORMAT: u32 = 0x6754;
pub(super) const RGB8_BITS: u32 = 24;
pub(super) const BONE_FLAGS: u32 = 0x19F;
pub(super) const TRANSLATE_ANIMATION: u32 = 2;
pub(super) const VERTEX_BYTES: u32 = 20;

pub(super) const IDENTITY: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
pub(super) const UNIT_ORIENTATION: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
pub(super) const DEPTH_COMMANDS: [u32; 4] = [0x0000_0041, 0x0001_0107, 0x0300_0000, 0x0008_0126];
pub(super) const BLEND_NONE: [u32; 6] = [0x00E4_0100, 0x803F_0100, 0x0101_0000, 0, 0xFF00_0000, 0];
pub(super) const STENCIL_OPAQUE: [u32; 4] = [0xFF00_0000, 0x000D_0105, 0, 0x000F_0106];
pub(super) const SAMPLER_COMMANDS: [u32; 15] =
    [0, 0x0001_008E, 0xFF00_0000, 0x809F_0081, 0, 0x0000_2206, 0, 0, 0, 0, 0, 0, 0, 0, 0x0000_0038];
pub(super) const FIRST_STAGE: [u32; 7] = [0, 0x0E30_0E30, 0x804F_00C0, 0, 0x0001_0001, 0xFF00_0000, 0];
pub(super) const PASSING_SOURCES: u32 = 0x0E1F_0E1F;
pub(super) const STAGE_COLOUR: u32 = 0xFF00_0000;
pub(super) const PASSING_STAGES: [u32; 5] = [0x804F_00C8, 0x804F_00D0, 0x804F_00D8, 0x804F_00F0, 0x804F_00F8];
pub(super) const FRAGMENT_TAIL: [u32; 8] =
    [0x0000_0010, 0x000F_0104, 0xFF00_0000, 0x000F_00FD, 0, 0x0002_00E0, 0x0000_0400, 0x0002_01C3];
pub(super) const MATERIAL_HASHES: [Option<&str>; 13] = [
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
pub(super) const CARD_INDICES: [u8; 12] = [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];

pub(super) const TEXTS: [&str; 6] = [MODEL, TEXTURE_NAME, MATERIAL_NAME, "", SHADER, BONE];
pub(super) const TXT_MODEL: u8 = 0;
pub(super) const TXT_TEXTURE: u8 = 1;
pub(super) const TXT_MATERIAL: u8 = 2;
pub(super) const TXT_EMPTY: u8 = 3;
pub(super) const TXT_SHADER: u8 = 4;
pub(super) const TXT_BONE: u8 = 5;

pub(super) const BLOB_INDICES: u8 = 0;
pub(super) const BLOB_VERTICES: u8 = 1;
pub(super) const BLOB_TEXELS: u8 = 2;

pub(super) const LOC_MODELS: u8 = 0;
pub(super) const LOC_TEXTURES: u8 = 1;
pub(super) const LOC_MODEL: u8 = 2;
pub(super) const LOC_MESHES: u8 = 3;
pub(super) const LOC_MATERIALS: u8 = 4;
pub(super) const LOC_SHAPES: u8 = 5;
pub(super) const LOC_SKELETON: u8 = 6;
pub(super) const LOC_MESH0: u8 = 7;
pub(super) const LOC_MATERIAL0: u8 = 8;
pub(super) const LOC_MAT_MAPPER: u8 = 9;
pub(super) const LOC_MAT_REF: u8 = 10;
pub(super) const LOC_MAT_SAMPLER: u8 = 11;
pub(super) const LOC_MAT_SHADER: u8 = 12;
pub(super) const LOC_MAT_FRAGMENT: u8 = 13;
pub(super) const LOC_MAT_LIGHTING: u8 = 14;
pub(super) const LOC_SHAPE0: u8 = 15;
pub(super) const LOC_SHAPE0_SETS: u8 = 16;
pub(super) const LOC_SHAPE0_ATTRS: u8 = 17;
pub(super) const LOC_SHAPE0_BOX: u8 = 18;
pub(super) const LOC_SHAPE0_SET: u8 = 19;
pub(super) const LOC_SHAPE0_BONES: u8 = 20;
pub(super) const LOC_SHAPE0_PRIMS: u8 = 21;
pub(super) const LOC_SHAPE0_PRIM: u8 = 22;
pub(super) const LOC_SHAPE0_STREAMS: u8 = 23;
pub(super) const LOC_SHAPE0_OBJS: u8 = 24;
pub(super) const LOC_SHAPE0_INDICES: u8 = 25;
pub(super) const LOC_SHAPE0_INTER: u8 = 26;
pub(super) const LOC_SHAPE0_COMPS: u8 = 27;
pub(super) const LOC_SHAPE0_POS: u8 = 28;
pub(super) const LOC_SHAPE0_UV: u8 = 29;
pub(super) const LOC_SKEL_BONES: u8 = 30;
pub(super) const LOC_SKEL_BONE: u8 = 31;
pub(super) const LOC_TEXTURE0: u8 = 32;
pub(super) const LOC_COUNT: usize = 33;

const fn card_vertex_bytes() -> [u8; 8 * VERTEX_BYTES as usize] {
    let mut out = [0u8; 8 * VERTEX_BYTES as usize];
    let mut at = 0;
    let mut vertex = 0;
    while vertex < CARD_VERTICES.len() {
        let mut coord = 0;
        while coord < 5 {
            let raw = CARD_VERTICES[vertex][coord].to_le_bytes();
            let mut byte = 0;
            while byte < 4 {
                out[at] = raw[byte];
                at += 1;
                byte += 1;
            }
            coord += 1;
        }
        vertex += 1;
    }
    out
}

pub(super) const CARD_VERTEX_BYTES: [u8; 8 * VERTEX_BYTES as usize] = card_vertex_bytes();
