//! `Cirno-Labs/th07/src/enemyscript.cpp` / `enemyscript.h`: `.ecl` enemy
//! script binary parser and timeline/instruction structures (`EclRawHeader`,
//! `EclTimelineInstr`, `EclRawInstr`).

#[derive(Clone, Debug)]
pub struct EclTimelineInstr {
    pub time: i16,
    pub arg0: i16,
    pub opcode: i16,
    pub size: i16,
    pub args: Vec<u8>,
}

impl EclTimelineInstr {
    #[must_use]
    pub fn arg_i32(&self, idx: usize) -> i32 {
        let off = idx * 4;
        if off + 4 <= self.args.len() {
            i32::from_le_bytes([
                self.args[off],
                self.args[off + 1],
                self.args[off + 2],
                self.args[off + 3],
            ])
        } else {
            0
        }
    }

    #[must_use]
    pub fn arg_f32(&self, idx: usize) -> f32 {
        f32::from_bits(self.arg_i32(idx) as u32)
    }
}

#[derive(Clone, Debug)]
pub struct EclInstr {
    pub byte_offset: usize,
    pub time: u32,
    pub id: i16,
    pub size: i16,
    pub difficulty_mask: u8,
    pub param_mask: u16,
    pub args: Vec<u8>,
}

impl EclInstr {
    #[must_use]
    pub fn arg_i32(&self, idx: usize) -> i32 {
        let off = idx * 4;
        if off + 4 <= self.args.len() {
            i32::from_le_bytes([
                self.args[off],
                self.args[off + 1],
                self.args[off + 2],
                self.args[off + 3],
            ])
        } else {
            0
        }
    }

    #[must_use]
    pub fn arg_f32(&self, idx: usize) -> f32 {
        f32::from_bits(self.arg_i32(idx) as u32)
    }
}

#[derive(Clone, Debug)]
pub struct EclFile {
    pub sub_count: usize,
    pub timeline_count: usize,
    pub timelines: Vec<Vec<EclTimelineInstr>>,
    pub subs: Vec<Vec<EclInstr>>,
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

impl EclFile {
    /// Parses a TH07 `.ecl` file.
    ///
    /// Header layout:
    /// - `0x00`: `sub_count: i16`
    /// - `0x02`: `timeline_count: i16`
    /// - `0x04..0x44`: `timeline_offsets[16]` (`u32` each)
    /// - `0x44..`: `sub_offsets[sub_count]` (`u32` each)
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() < 0x44 {
            return Err("ECL file too small for header".to_owned());
        }
        let sub_count = r_i16(data, 0x00).max(0) as usize;
        let timeline_count = r_i16(data, 0x02).max(0) as usize;

        let mut timelines = Vec::new();
        for i in 0..16 {
            let off = r_u32(data, 4 + i * 4) as usize;
            if off == 0 || off >= data.len() {
                continue;
            }
            let mut instrs = Vec::new();
            let mut pc = off;
            let mut guard = 0usize;
            while pc + 8 <= data.len() && guard < 16384 {
                guard += 1;
                let time = r_i16(data, pc);
                let arg0 = r_i16(data, pc + 2);
                let opcode = r_i16(data, pc + 4);
                let size = r_i16(data, pc + 6);
                if time < 0 {
                    break;
                }
                let step = (size as usize).max(8);
                let end = (pc + step).min(data.len());
                instrs.push(EclTimelineInstr {
                    time,
                    arg0,
                    opcode,
                    size,
                    args: data[pc + 8..end].to_vec(),
                });
                if size <= 0 {
                    break;
                }
                pc += step;
            }
            timelines.push(instrs);
        }

        let mut subs = Vec::with_capacity(sub_count);
        for i in 0..sub_count {
            let tbl_pos = 0x44 + i * 4;
            if tbl_pos + 4 > data.len() {
                break;
            }
            let off = r_u32(data, tbl_pos) as usize;
            if off == 0 || off >= data.len() {
                subs.push(Vec::new());
                continue;
            }
            let mut instrs = Vec::new();
            let mut pc = off;
            let mut guard = 0usize;
            while pc + 12 <= data.len() && guard < 16384 {
                guard += 1;
                let time = r_u32(data, pc);
                let id = r_i16(data, pc + 4);
                let size = r_i16(data, pc + 6);
                let difficulty_mask = data[pc + 9];
                let param_mask = r_u16(data, pc + 10);
                if time == 0xffff_ffff || id == -1 {
                    break;
                }
                let step = (size as usize).max(12);
                let end = (pc + step).min(data.len());
                instrs.push(EclInstr {
                    byte_offset: pc - off,
                    time,
                    id,
                    size,
                    difficulty_mask,
                    param_mask,
                    args: data[pc + 12..end].to_vec(),
                });
                if size <= 0 {
                    break;
                }
                pc += step;
            }
            subs.push(instrs);
        }

        Ok(Self {
            sub_count,
            timeline_count,
            timelines,
            subs,
        })
    }
}
