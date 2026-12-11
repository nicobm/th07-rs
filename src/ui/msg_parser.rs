//! Touhou 07 `.msg` dialogue binary parser, matching
//! `some100/th07/src/th07/Gui.hpp` (`MsgRawHeader`, `MsgRawInstr`).

#[derive(Clone, Debug)]
pub struct MsgInstr {
    pub time: u16,
    pub opcode: u8,
    pub args: Vec<u8>,
}

impl MsgInstr {
    #[must_use]
    pub fn arg_i16(&self, off: usize) -> i16 {
        if off + 2 <= self.args.len() {
            i16::from_le_bytes([self.args[off], self.args[off + 1]])
        } else {
            0
        }
    }

    #[must_use]
    pub fn arg_i32(&self, off: usize) -> i32 {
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

    /// Decodes the Shift-JIS dialogue string starting at byte offset 4 (for
    /// `MSG_DIALOGUE` / `MSG_TEXT_INTRODUCE`).
    #[must_use]
    pub fn dialogue_text(&self) -> String {
        if self.args.len() <= 4 {
            return String::new();
        }
        let slice = &self.args[4..];
        let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
        crate::compat::shift_jis::decode_shift_jis(&slice[..end])
    }
}

#[derive(Clone, Debug)]
pub struct MsgFile {
    pub scripts: Vec<Vec<MsgInstr>>,
}

impl MsgFile {
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() < 4 {
            return Err("MSG file too small".to_owned());
        }
        let count = i32::from_le_bytes([data[0], data[1], data[2], data[3]]).max(0) as usize;
        let mut scripts = Vec::with_capacity(count);
        for i in 0..count {
            let off_pos = 4 + i * 4;
            if off_pos + 4 > data.len() {
                break;
            }
            let off = u32::from_le_bytes([
                data[off_pos],
                data[off_pos + 1],
                data[off_pos + 2],
                data[off_pos + 3],
            ]) as usize;
            let mut instrs = Vec::new();
            let mut pc = off;
            let mut guard = 0usize;
            while pc + 4 <= data.len() && guard < 4096 {
                guard += 1;
                let time = u16::from_le_bytes([data[pc], data[pc + 1]]);
                let opcode = data[pc + 2];
                let argsize = data[pc + 3] as usize;
                let end = (pc + 4 + argsize).min(data.len());
                let args = data[pc + 4..end].to_vec();
                instrs.push(MsgInstr { time, opcode, args });
                pc = end;
                if opcode == 0 && time == 0 {
                    break;
                }
            }
            scripts.push(instrs);
        }
        Ok(Self { scripts })
    }
}
