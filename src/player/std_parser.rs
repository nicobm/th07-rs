//! Touhou 07 `.std` 3D stage background binary parser, matching
//! `some100/th07/src/th07/Stage.hpp` (`StdRawHeader`, `StdRawObject`,
//! `StdRawInstance`, `StdRawInstr`).

#[derive(Clone, Debug)]
pub struct StdQuad {
    pub quad_type: i16,
    pub anm_script: i16,
    pub vm_index: i16,
    pub pos: [f32; 3],
    pub size: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct StdObject {
    pub id: u16,
    pub z_level: i8,
    pub flags: i8,
    pub pos: [f32; 3],
    pub size: [f32; 3],
    pub quads: Vec<StdQuad>,
}

#[derive(Clone, Debug)]
pub struct StdInstance {
    pub id: i16,
    pub pos: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct StdInstr {
    pub frame: i32,
    pub opcode: i16,
    pub size: i16,
    pub args: [u32; 3],
}

impl StdInstr {
    #[must_use]
    pub fn arg_i32(&self, i: usize) -> i32 {
        self.args[i] as i32
    }

    #[must_use]
    pub fn arg_f32(&self, i: usize) -> f32 {
        f32::from_bits(self.args[i])
    }
}

#[derive(Clone, Debug)]
pub struct StdFile {
    pub stage_name: String,
    pub bgm_names: [String; 4],
    pub bgm_paths: [String; 4],
    pub quad_count: usize,
    pub objects: Vec<StdObject>,
    pub instances: Vec<StdInstance>,
    pub script: Vec<StdInstr>,
}

fn r_u16(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}
fn r_i16(d: &[u8], o: usize) -> i16 {
    r_u16(d, o) as i16
}
fn r_u32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}
fn r_i32(d: &[u8], o: usize) -> i32 {
    r_u32(d, o) as i32
}
fn r_f32(d: &[u8], o: usize) -> f32 {
    f32::from_bits(r_u32(d, o))
}
fn r_fixed_str(d: &[u8], o: usize, len: usize) -> String {
    let slice = &d[o..o + len];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(len);
    crate::compat::shift_jis::decode_shift_jis(&slice[..end])
}

impl StdFile {
    /// Parses a TH07 `.std` file.
    ///
    /// Header layout (`0x490` = 1168 bytes):
    /// - `0x00`: `objects_count: i16`, `quad_count: i16`
    /// - `0x04`: `faces_offset: u32` (instances offset)
    /// - `0x08`: `script_offset: u32`
    /// - `0x0c`: `unused: u32`
    /// - `0x10`: `stage_name[128]`
    /// - `0x90`: `bgm_names[4][128]`
    /// - `0x290`: `bgm_paths[4][128]`
    /// - `0x490`: `object_offsets[objects_count]` (`u32` each)
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() < 0x490 {
            return Err("STD file too small for header".to_owned());
        }
        let objects_count = r_i16(data, 0x00).max(0) as usize;
        let quad_count = r_i16(data, 0x02).max(0) as usize;
        let instances_offset = r_u32(data, 0x04) as usize;
        let script_offset = r_u32(data, 0x08) as usize;

        let stage_name = r_fixed_str(data, 0x10, 128);
        let bgm_names = [
            r_fixed_str(data, 0x90, 128),
            r_fixed_str(data, 0x110, 128),
            r_fixed_str(data, 0x190, 128),
            r_fixed_str(data, 0x210, 128),
        ];
        let bgm_paths = [
            r_fixed_str(data, 0x290, 128),
            r_fixed_str(data, 0x310, 128),
            r_fixed_str(data, 0x390, 128),
            r_fixed_str(data, 0x410, 128),
        ];

        let mut objects = Vec::with_capacity(objects_count);
        for i in 0..objects_count {
            let off_pos = 0x490 + i * 4;
            if off_pos + 4 > data.len() {
                break;
            }
            let obj_off = r_u32(data, off_pos) as usize;
            if obj_off + 28 > data.len() {
                continue;
            }
            let id = r_u16(data, obj_off);
            let z_level = data[obj_off + 2] as i8;
            let flags = data[obj_off + 3] as i8;
            let pos = [
                r_f32(data, obj_off + 4),
                r_f32(data, obj_off + 8),
                r_f32(data, obj_off + 12),
            ];
            let size = [
                r_f32(data, obj_off + 16),
                r_f32(data, obj_off + 20),
                r_f32(data, obj_off + 24),
            ];

            let mut quads = Vec::new();
            let mut qpos = obj_off + 28;
            while qpos + 4 <= data.len() {
                let qtype = r_i16(data, qpos);
                let qsize = r_i16(data, qpos + 2);
                if qtype == -1 || qsize <= 0 {
                    break;
                }
                if qpos + 28 <= data.len() {
                    quads.push(StdQuad {
                        quad_type: qtype,
                        anm_script: r_i16(data, qpos + 4),
                        vm_index: r_i16(data, qpos + 6),
                        pos: [
                            r_f32(data, qpos + 8),
                            r_f32(data, qpos + 12),
                            r_f32(data, qpos + 16),
                        ],
                        size: [r_f32(data, qpos + 20), r_f32(data, qpos + 24)],
                    });
                }
                qpos += qsize as usize;
            }

            objects.push(StdObject {
                id,
                z_level,
                flags,
                pos,
                size,
                quads,
            });
        }

        let mut instances = Vec::new();
        if instances_offset > 0 && instances_offset < data.len() {
            let mut ipos = instances_offset;
            while ipos + 16 <= data.len() {
                let id = r_i16(data, ipos);
                if id == -1 {
                    break;
                }
                instances.push(StdInstance {
                    id,
                    pos: [
                        r_f32(data, ipos + 4),
                        r_f32(data, ipos + 8),
                        r_f32(data, ipos + 12),
                    ],
                });
                ipos += 16;
            }
        }

        let mut script = Vec::new();
        if script_offset > 0 && script_offset < data.len() {
            let mut spos = script_offset;
            while spos + 20 <= data.len() {
                let frame = r_i32(data, spos);
                let opcode = r_i16(data, spos + 4);
                let size = r_i16(data, spos + 6);
                if frame == -1 && opcode == -1 {
                    break;
                }
                script.push(StdInstr {
                    frame,
                    opcode,
                    size,
                    args: [
                        r_u32(data, spos + 8),
                        r_u32(data, spos + 12),
                        r_u32(data, spos + 16),
                    ],
                });
                spos += 20;
            }
        }

        Ok(Self {
            stage_name,
            bgm_names,
            bgm_paths,
            quad_count,
            objects,
            instances,
            script,
        })
    }
}
