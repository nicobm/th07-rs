//! Byte-exact Touhou 07 on-disk binary formats:
//! - `.rpy` (`T7RP`, `ReplayHeader` `0x54`, `ReplayData` `0x94`, `ReplayFile` `0xe8`,
//!   `StageReplayData` `0x70800`)
//! - `Th07.cfg` (`GameConfiguration`, `0x38` bytes)
//! - `score.dat` (`TH7K` header + obfuscation)

use crate::pbg4::lzss;

pub const REPLAY_MAGIC: [u8; 4] = *b"T7RP";
pub const REPLAY_VERSION: u16 = 0x1100;
pub const REPLAY_STAGE_COUNT: usize = 7;

pub const CFG_SIZE: usize = 0x38;
pub const REPLAY_HEADER_SIZE: usize = 0x54;
pub const REPLAY_DATA_SIZE: usize = 0x94;
pub const REPLAY_FILE_HEADER_SIZE: usize = REPLAY_HEADER_SIZE + REPLAY_DATA_SIZE; // 0xe8
pub const STAGE_REPLAY_DATA_SIZE: usize = 0x70800;

/// Byte-exact `Th07.cfg` (`GameConfiguration`, `0x38` = 56 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Th07Config {
    pub controller_mapping: [i16; 9],
    pub _pad_12: u16,
    pub version: i32,
    pub pad_axis_x: i16,
    pub pad_axis_y: i16,
    pub life_count: u8,
    pub bomb_count: u8,
    pub color_mode_16bit: u8,
    pub music_mode: u8,
    pub play_sounds: u8,
    pub default_difficulty: u8,
    pub windowed: u8,
    pub frameskip_config: u8,
    pub effect_quality: u8,
    pub slow_mode: u8,
    pub shot_slow: u8,
    pub unused_27: [u8; 13],
    pub opts: u32,
}

const _: () = assert!(std::mem::size_of::<Th07Config>() == CFG_SIZE);

impl Default for Th07Config {
    fn default() -> Self {
        Self {
            // Official `g_ControllerMapping` (`Supervisor.cpp:23`).
            controller_mapping: [0, 1, 2, 4, -1, -1, -1, -1, 3],
            _pad_12: 0,
            version: 0x0001_000b,
            pad_axis_x: 600,
            pad_axis_y: 600,
            life_count: 2,
            bomb_count: 3,
            color_mode_16bit: 0,
            music_mode: 1, // WAV
            play_sounds: 1,
            default_difficulty: 1, // Normal
            windowed: 1,
            frameskip_config: 0,
            effect_quality: 2, // Beautiful
            slow_mode: 0,
            shot_slow: 0,
            unused_27: [0; 13],
            opts: 0,
        }
    }
}

fn le_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn le_i16(b: &[u8], off: usize) -> i16 {
    i16::from_le_bytes([b[off], b[off + 1]])
}

fn le_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn le_i32(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn le_f32(b: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

impl Th07Config {
    #[must_use]
    pub fn to_bytes(&self) -> [u8; CFG_SIZE] {
        let mut out = [0u8; CFG_SIZE];
        for (i, v) in self.controller_mapping.iter().enumerate() {
            out[i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
        }
        out[0x12..0x14].copy_from_slice(&self._pad_12.to_le_bytes());
        out[0x14..0x18].copy_from_slice(&self.version.to_le_bytes());
        out[0x18..0x1a].copy_from_slice(&self.pad_axis_x.to_le_bytes());
        out[0x1a..0x1c].copy_from_slice(&self.pad_axis_y.to_le_bytes());
        out[0x1c] = self.life_count;
        out[0x1d] = self.bomb_count;
        out[0x1e] = self.color_mode_16bit;
        out[0x1f] = self.music_mode;
        out[0x20] = self.play_sounds;
        out[0x21] = self.default_difficulty;
        out[0x22] = self.windowed;
        out[0x23] = self.frameskip_config;
        out[0x24] = self.effect_quality;
        out[0x25] = self.slow_mode;
        out[0x26] = self.shot_slow;
        out[0x27..0x34].copy_from_slice(&self.unused_27);
        out[0x34..0x38].copy_from_slice(&self.opts.to_le_bytes());
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < CFG_SIZE {
            return Err(format!(
                "Th07.cfg too short: {} < {CFG_SIZE}",
                bytes.len()
            ));
        }
        let mut controller_mapping = [0i16; 9];
        for (i, slot) in controller_mapping.iter_mut().enumerate() {
            *slot = le_i16(bytes, i * 2);
        }
        let mut unused_27 = [0u8; 13];
        unused_27.copy_from_slice(&bytes[0x27..0x34]);
        Ok(Self {
            controller_mapping,
            _pad_12: le_u16(bytes, 0x12),
            version: le_i32(bytes, 0x14),
            pad_axis_x: le_i16(bytes, 0x18),
            pad_axis_y: le_i16(bytes, 0x1a),
            life_count: bytes[0x1c],
            bomb_count: bytes[0x1d],
            color_mode_16bit: bytes[0x1e],
            music_mode: bytes[0x1f],
            play_sounds: bytes[0x20],
            default_difficulty: bytes[0x21],
            windowed: bytes[0x22],
            frameskip_config: bytes[0x23],
            effect_quality: bytes[0x24],
            slow_mode: bytes[0x25],
            shot_slow: bytes[0x26],
            unused_27,
            opts: le_u32(bytes, 0x34),
        })
    }
}

/// Byte-exact `ReplayHeader` (`0x54` = 84 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplayHeader {
    pub magic: [u8; 4],
    pub version: u16,
    pub _pad_06: u16,
    pub checksum: u32,
    pub rng_value1: u8,
    pub key: u8,
    pub _pad_0e: u16,
    pub replay_size: i32,
    pub compressed_size: i32,
    pub size_without_header: i32,
    pub stage_replay_offsets: [i32; REPLAY_STAGE_COUNT],
    pub stage_fps_offsets: [i32; REPLAY_STAGE_COUNT],
}

const _: () = assert!(std::mem::size_of::<ReplayHeader>() == REPLAY_HEADER_SIZE);

impl ReplayHeader {
    #[must_use]
    pub fn to_bytes(&self) -> [u8; REPLAY_HEADER_SIZE] {
        let mut out = [0u8; REPLAY_HEADER_SIZE];
        out[0x00..0x04].copy_from_slice(&self.magic);
        out[0x04..0x06].copy_from_slice(&self.version.to_le_bytes());
        out[0x06..0x08].copy_from_slice(&self._pad_06.to_le_bytes());
        out[0x08..0x0c].copy_from_slice(&self.checksum.to_le_bytes());
        out[0x0c] = self.rng_value1;
        out[0x0d] = self.key;
        out[0x0e..0x10].copy_from_slice(&self._pad_0e.to_le_bytes());
        out[0x10..0x14].copy_from_slice(&self.replay_size.to_le_bytes());
        out[0x14..0x18].copy_from_slice(&self.compressed_size.to_le_bytes());
        out[0x18..0x1c].copy_from_slice(&self.size_without_header.to_le_bytes());
        for (i, v) in self.stage_replay_offsets.iter().enumerate() {
            let off = 0x1c + i * 4;
            out[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (i, v) in self.stage_fps_offsets.iter().enumerate() {
            let off = 0x38 + i * 4;
            out[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < REPLAY_HEADER_SIZE {
            return Err(format!(
                "ReplayHeader too short: {} < {REPLAY_HEADER_SIZE}",
                bytes.len()
            ));
        }
        let mut stage_replay_offsets = [0i32; REPLAY_STAGE_COUNT];
        for (i, slot) in stage_replay_offsets.iter_mut().enumerate() {
            *slot = le_i32(bytes, 0x1c + i * 4);
        }
        let mut stage_fps_offsets = [0i32; REPLAY_STAGE_COUNT];
        for (i, slot) in stage_fps_offsets.iter_mut().enumerate() {
            *slot = le_i32(bytes, 0x38 + i * 4);
        }
        Ok(Self {
            magic: [bytes[0], bytes[1], bytes[2], bytes[3]],
            version: le_u16(bytes, 0x04),
            _pad_06: le_u16(bytes, 0x06),
            checksum: le_u32(bytes, 0x08),
            rng_value1: bytes[0x0c],
            key: bytes[0x0d],
            _pad_0e: le_u16(bytes, 0x0e),
            replay_size: le_i32(bytes, 0x10),
            compressed_size: le_i32(bytes, 0x14),
            size_without_header: le_i32(bytes, 0x18),
            stage_replay_offsets,
            stage_fps_offsets,
        })
    }
}

/// Computes the TH07 replay checksum base for a header+payload pair
/// (`ReplayManager::SaveReplay`: `0x3f000318` + header bytes from `key`'s
/// successor through `0x54` + the *unencrypted* compressed payload).
#[must_use]
pub fn replay_checksum(
    supposed_header: &[u8; REPLAY_HEADER_SIZE],
    compressed_plain: &[u8],
) -> u32 {
    let mut csum = REPLAY_CHECKSUM_INITIAL;
    for &b in &supposed_header[0x0d..REPLAY_HEADER_SIZE] {
        csum = csum.wrapping_add(u32::from(b));
    }
    for &b in compressed_plain {
        csum = csum.wrapping_add(u32::from(b));
    }
    csum
}

/// Applies/reverses TH07's rolling-key replay obfuscation on `payload` (starting at byte `0x10`).
pub fn decrypt_replay_payload(payload: &mut [u8], initial_key: u8) {
    let mut key = initial_key;
    for b in payload.iter_mut() {
        *b = b.wrapping_sub(key);
        key = key.wrapping_add(7);
    }
}

/// Encrypts TH07's replay payload using the rolling key.
pub fn encrypt_replay_payload(payload: &mut [u8], initial_key: u8) {
    let mut key = initial_key;
    for b in payload.iter_mut() {
        *b = b.wrapping_add(key);
        key = key.wrapping_add(7);
    }
}

/// Decompresses a TH07 replay's LZSS body (after `0x10` header + rolling-key decryption).
pub fn decompress_replay_body(compressed: &[u8], decompressed_size: usize) -> Vec<u8> {
    lzss::decompress(compressed, decompressed_size)
}

/// `StageReplayData.replayInputs` capacity (`0x70800` bytes per stage block).
pub const MAX_REPLAY_INPUTS: usize = 115_189;
/// Base of the TH07 replay checksum (`ReplayManager::SaveReplay`).
pub const REPLAY_CHECKSUM_INITIAL: u32 = 0x3f00_0318;
/// Size of the fixed `StageReplayData` header (the inputs follow it).
pub const STAGE_REPLAY_HEADER_SIZE: usize = 44;

/// `ReplayDataInput`: one recorded frame's raw input.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplayDataInput {
    pub frame_num: u16,
    pub input_key: u16,
}

/// Byte-exact `ReplayData` (`0x94` = 148 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReplayData {
    pub rng_value3: u8,
    pub minor_version: i8,
    pub shot_type: u8,
    pub difficulty: u8,
    pub date: [u8; 6],
    pub name: [u8; 12],
    pub major_version: u16,
    pub score: i32,
    pub cfg: Th07Config,
    pub unused_a8: [i32; 8],
    pub slowdown_rate2: f32,
    pub slowdown_rate: f32,
    pub slowdown_rate3: f32,
    pub magic30: i32,
    pub exe_size: i32,
    pub exe_checksum: i32,
    pub replay_str: [u8; 4],
    pub unk_90: i16,
    pub _pad_92: [u8; 2],
}

const _: () = assert!(std::mem::size_of::<ReplayData>() == REPLAY_DATA_SIZE);

impl ReplayData {
    #[must_use]
    pub fn to_bytes(&self) -> [u8; REPLAY_DATA_SIZE] {
        let mut out = [0u8; REPLAY_DATA_SIZE];
        out[0x00] = self.rng_value3;
        out[0x01] = self.minor_version as u8;
        out[0x02] = self.shot_type;
        out[0x03] = self.difficulty;
        out[0x04..0x0a].copy_from_slice(&self.date);
        out[0x0a..0x16].copy_from_slice(&self.name);
        out[0x16..0x18].copy_from_slice(&self.major_version.to_le_bytes());
        out[0x18..0x1c].copy_from_slice(&self.score.to_le_bytes());
        out[0x1c..0x54].copy_from_slice(&self.cfg.to_bytes());
        for (i, v) in self.unused_a8.iter().enumerate() {
            let off = 0x54 + i * 4;
            out[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
        out[0x74..0x78].copy_from_slice(&self.slowdown_rate2.to_le_bytes());
        out[0x78..0x7c].copy_from_slice(&self.slowdown_rate.to_le_bytes());
        out[0x7c..0x80].copy_from_slice(&self.slowdown_rate3.to_le_bytes());
        out[0x80..0x84].copy_from_slice(&self.magic30.to_le_bytes());
        out[0x84..0x88].copy_from_slice(&self.exe_size.to_le_bytes());
        out[0x88..0x8c].copy_from_slice(&self.exe_checksum.to_le_bytes());
        out[0x8c..0x90].copy_from_slice(&self.replay_str);
        out[0x90..0x92].copy_from_slice(&self.unk_90.to_le_bytes());
        out[0x92..0x94].copy_from_slice(&self._pad_92);
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < REPLAY_DATA_SIZE {
            return Err(format!(
                "ReplayData too short: {} < {REPLAY_DATA_SIZE}",
                bytes.len()
            ));
        }
        let mut date = [0u8; 6];
        date.copy_from_slice(&bytes[0x04..0x0a]);
        let mut name = [0u8; 12];
        name.copy_from_slice(&bytes[0x0a..0x16]);
        let cfg = Th07Config::from_bytes(&bytes[0x1c..0x54])?;
        let mut unused_a8 = [0i32; 8];
        for (i, slot) in unused_a8.iter_mut().enumerate() {
            *slot = le_i32(bytes, 0x54 + i * 4);
        }
        Ok(Self {
            rng_value3: bytes[0x00],
            minor_version: bytes[0x01] as i8,
            shot_type: bytes[0x02],
            difficulty: bytes[0x03],
            date,
            name,
            major_version: le_u16(bytes, 0x16),
            score: le_i32(bytes, 0x18),
            cfg,
            unused_a8,
            slowdown_rate2: le_f32(bytes, 0x74),
            slowdown_rate: le_f32(bytes, 0x78),
            slowdown_rate3: le_f32(bytes, 0x7c),
            magic30: le_i32(bytes, 0x80),
            exe_size: le_i32(bytes, 0x84),
            exe_checksum: le_i32(bytes, 0x88),
            replay_str: [bytes[0x8c], bytes[0x8d], bytes[0x8e], bytes[0x8f]],
            unk_90: le_i16(bytes, 0x90),
            _pad_92: [bytes[0x92], bytes[0x93]],
        })
    }
}

/// One stage of a replay: the `StageReplayData` header plus the inputs that were
/// actually recorded (`SaveReplay` writes `44 + inputs*4` bytes, not the full
/// 0x70800 capacity) and the per-30-frames FPS trace.
#[derive(Clone, Debug, Default)]
pub struct ReplayStage {
    pub score: u32,
    pub point_items_collected_for_extend: i32,
    pub cherry: i32,
    pub cherry_max: i32,
    pub cherry_plus: i32,
    pub graze_in_total: i32,
    pub extends_from_point_items: i32,
    pub next_needed_point_items_for_extend: i32,
    pub stage_rng_seed: i16,
    pub current_power: u8,
    pub lives_remaining: u8,
    pub bombs_remaining: u8,
    pub rank: u8,
    pub power_item_count_for_score: u8,
    pub spell_cards_captured: u8,
    pub unused_28: i32,
    pub inputs: Vec<ReplayDataInput>,
    pub fps: Vec<u8>,
}

impl ReplayStage {
    fn to_block(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(STAGE_REPLAY_HEADER_SIZE + self.inputs.len() * 4);
        out.extend_from_slice(&self.score.to_le_bytes());
        out.extend_from_slice(&self.point_items_collected_for_extend.to_le_bytes());
        out.extend_from_slice(&self.cherry.to_le_bytes());
        out.extend_from_slice(&self.cherry_max.to_le_bytes());
        out.extend_from_slice(&self.cherry_plus.to_le_bytes());
        out.extend_from_slice(&self.graze_in_total.to_le_bytes());
        out.extend_from_slice(&self.extends_from_point_items.to_le_bytes());
        out.extend_from_slice(&self.next_needed_point_items_for_extend.to_le_bytes());
        out.extend_from_slice(&self.stage_rng_seed.to_le_bytes());
        out.push(self.current_power);
        out.push(self.lives_remaining);
        out.push(self.bombs_remaining);
        out.push(self.rank);
        out.push(self.power_item_count_for_score);
        out.push(self.spell_cards_captured);
        out.extend_from_slice(&self.unused_28.to_le_bytes());
        debug_assert_eq!(out.len(), STAGE_REPLAY_HEADER_SIZE);
        for input in &self.inputs {
            out.extend_from_slice(&input.frame_num.to_le_bytes());
            out.extend_from_slice(&input.input_key.to_le_bytes());
        }
        out
    }

    fn from_block(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < STAGE_REPLAY_HEADER_SIZE {
            return Err(format!("stage replay block too short: {}", bytes.len()));
        }
        let mut stage = Self {
            score: le_u32(bytes, 0),
            point_items_collected_for_extend: le_i32(bytes, 4),
            cherry: le_i32(bytes, 8),
            cherry_max: le_i32(bytes, 12),
            cherry_plus: le_i32(bytes, 16),
            graze_in_total: le_i32(bytes, 20),
            extends_from_point_items: le_i32(bytes, 24),
            next_needed_point_items_for_extend: le_i32(bytes, 28),
            stage_rng_seed: le_i16(bytes, 32),
            current_power: bytes[34],
            lives_remaining: bytes[35],
            bombs_remaining: bytes[36],
            rank: bytes[37],
            power_item_count_for_score: bytes[38],
            spell_cards_captured: bytes[39],
            unused_28: le_i32(bytes, 40),
            inputs: Vec::new(),
            fps: Vec::new(),
        };
        let mut off = STAGE_REPLAY_HEADER_SIZE;
        while off + 4 <= bytes.len() {
            stage.inputs.push(ReplayDataInput {
                frame_num: le_u16(bytes, off),
                input_key: le_u16(bytes, off + 2),
            });
            off += 4;
        }
        Ok(stage)
    }
}


/// A fully decoded replay: the `ReplayFile` header/data plus every stage that
/// was recorded. Byte layout follows `ReplayManager::SaveReplay` /
/// `ValidateReplayData`.
#[derive(Clone, Debug, Default)]
pub struct ReplayBundle {
    pub header: ReplayHeader,
    pub data: ReplayData,
    pub stages: [Option<Box<ReplayStage>>; REPLAY_STAGE_COUNT],
}

/// `ReplayManager::ValidateReplayData`: validates the magic/version, removes the
/// rolling-key obfuscation, checks the additive checksum, decompresses the body
/// and slices out every stage block.
pub fn parse_replay(bytes: &[u8]) -> Result<ReplayBundle, String> {
    if bytes.len() < REPLAY_HEADER_SIZE {
        return Err(format!(
            "replay too short: {} < {REPLAY_HEADER_SIZE}",
            bytes.len()
        ));
    }
    if bytes[..4] != REPLAY_MAGIC {
        return Err("replay magic is not T7RP".into());
    }
    let version = le_u16(bytes, 4);
    if version != REPLAY_VERSION {
        return Err(format!("unsupported replay version {version:#06x}"));
    }

    let mut buf = bytes.to_vec();
    let key = buf[0x0d];
    decrypt_replay_payload(&mut buf[0x10..], key);
    let header = ReplayHeader::from_bytes(&buf)?;
    let compressed_size = header.compressed_size;
    let size_without_header = header.size_without_header;
    if compressed_size < 0 || size_without_header < 0 {
        return Err("negative replay sizes".into());
    }
    let compressed_size = compressed_size as usize;
    let size_without_header = size_without_header as usize;
    if REPLAY_HEADER_SIZE + compressed_size > buf.len() {
        return Err("compressed replay body is truncated".into());
    }

    // Checksum covers header[0x0d..0x54] (starting at `key`, ReplayManager.cpp:266)
    // + the decrypted (plain) compressed body.
    let mut header_bytes = [0u8; REPLAY_HEADER_SIZE];
    header_bytes.copy_from_slice(&buf[..REPLAY_HEADER_SIZE]);
    let expected = replay_checksum(
        &header_bytes,
        &buf[REPLAY_HEADER_SIZE..REPLAY_HEADER_SIZE + compressed_size],
    );
    if expected != header.checksum {
        return Err("replay checksum mismatch".into());
    }

    let payload = decompress_replay_body(
        &buf[REPLAY_HEADER_SIZE..REPLAY_HEADER_SIZE + compressed_size],
        size_without_header,
    );
    if payload.len() < REPLAY_DATA_SIZE {
        return Err("decompressed replay body is too short".into());
    }
    let data = ReplayData::from_bytes(&payload)?;
    if data.cfg.slow_mode != 0 {
        return Err("slow-mode replays are not accepted".into());
    }

    let total = REPLAY_HEADER_SIZE + size_without_header;
    let mut bundle = ReplayBundle {
        header,
        data,
        stages: std::array::from_fn(|_| None),
    };
    for i in 0..REPLAY_STAGE_COUNT {
        let off = header.stage_replay_offsets[i];
        if off == 0 {
            continue;
        }
        let next_stage = header.stage_replay_offsets.get(i + 1).copied().unwrap_or(0);
        let size = if next_stage != 0 {
            next_stage - off
        } else {
            header.stage_fps_offsets[i] - off
        };
        if off < REPLAY_FILE_HEADER_SIZE as i32
            || size < STAGE_REPLAY_HEADER_SIZE as i32
            || (off as usize + size as usize) > total
        {
            return Err(format!("stage {i} replay block is out of range"));
        }
        let block = &payload
            [off as usize - REPLAY_HEADER_SIZE..off as usize + size as usize - REPLAY_HEADER_SIZE];
        let mut stage = ReplayStage::from_block(block)?;

        let fps_off = header.stage_fps_offsets[i];
        if fps_off != 0 {
            let next_fps = header.stage_fps_offsets.get(i + 1).copied().unwrap_or(0);
            let fps_size = if next_fps != 0 {
                next_fps - fps_off
            } else {
                total as i32 - fps_off
            };
            if fps_off >= REPLAY_FILE_HEADER_SIZE as i32
                && fps_size >= 0
                && fps_off as usize + fps_size as usize <= total
            {
                stage.fps = payload[fps_off as usize
                    - REPLAY_HEADER_SIZE..fps_off as usize + fps_size as usize - REPLAY_HEADER_SIZE]
                    .to_vec();
            }
        }
        bundle.stages[i] = Some(Box::new(stage));
    }
    Ok(bundle)
}

/// `ReplayManager::SaveReplay`: lays out header + data + stage blocks + FPS
/// blocks, compresses and obfuscates the body, and fills the checksum.
pub fn serialize_replay(bundle: &ReplayBundle) -> Vec<u8> {
    let mut header = bundle.header;
    header.magic = REPLAY_MAGIC;
    header.version = REPLAY_VERSION;
    if header.key < 64 {
        header.key = 64;
    }

    let mut payload = Vec::new();
    payload.extend_from_slice(&bundle.data.to_bytes());

    let mut stage_offsets = [0i32; REPLAY_STAGE_COUNT];
    for (i, stage) in bundle.stages.iter().enumerate() {
        if let Some(stage) = stage {
            stage_offsets[i] = (REPLAY_HEADER_SIZE + payload.len()) as i32;
            payload.extend_from_slice(&stage.to_block());
        }
    }
    let mut fps_offsets = [0i32; REPLAY_STAGE_COUNT];
    for (i, stage) in bundle.stages.iter().enumerate() {
        if let Some(stage) = stage {
            fps_offsets[i] = (REPLAY_HEADER_SIZE + payload.len()) as i32;
            payload.extend_from_slice(&stage.fps);
        }
    }

    header.stage_replay_offsets = stage_offsets;
    header.stage_fps_offsets = fps_offsets;
    header.replay_size = (REPLAY_FILE_HEADER_SIZE + payload.len()) as i32;
    header.size_without_header = payload.len() as i32;

    let compressed = lzss::compress(&payload);
    header.compressed_size = compressed.len() as i32;

    let mut header_bytes = header.to_bytes();
    header.checksum = replay_checksum(&header_bytes, &compressed);
    header_bytes = header.to_bytes();
    debug_assert_eq!(
        replay_checksum(&header_bytes, &compressed),
        header.checksum,
        "the checksum field is outside the checksummed range"
    );

    let mut file = Vec::with_capacity(REPLAY_HEADER_SIZE + compressed.len());
    file.extend_from_slice(&header_bytes);
    file.extend_from_slice(&compressed);
    let key = header.key;
    encrypt_replay_payload(&mut file[0x10..], key);
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_56_bytes() {
        let cfg = Th07Config::default();
        let raw = cfg.to_bytes();
        assert_eq!(raw.len(), 0x38);
        let parsed = Th07Config::from_bytes(&raw).expect("valid 56-byte cfg");
        assert_eq!(parsed, cfg);
    }

    #[test]
    fn replay_obfuscation_roundtrip() {
        let orig = b"T7RP replay payload test 1234567890".to_vec();
        let mut buf = orig.clone();
        encrypt_replay_payload(&mut buf, 0x5a);
        assert_ne!(buf, orig);
        decrypt_replay_payload(&mut buf, 0x5a);
        assert_eq!(buf, orig);
    }

    fn sample_bundle() -> ReplayBundle {
        let mut bundle = ReplayBundle::default();
        bundle.header.magic = REPLAY_MAGIC;
        bundle.header.version = REPLAY_VERSION;
        bundle.header.key = 100;
        bundle.header.rng_value1 = 7;
        bundle.data.rng_value3 = 9;
        bundle.data.shot_type = 1;
        bundle.data.difficulty = 2;
        bundle.data.score = 123_456;
        bundle.data.cfg = Th07Config::default();
        bundle.data.magic30 = 30;
        bundle.data.slowdown_rate = 1.5;
        let mut stage = ReplayStage {
            score: 4567,
            point_items_collected_for_extend: 12,
            cherry: 300,
            cherry_max: 400,
            cherry_plus: 500,
            graze_in_total: 900,
            extends_from_point_items: 2,
            next_needed_point_items_for_extend: 300,
            stage_rng_seed: 0x1234,
            current_power: 128,
            lives_remaining: 3,
            bombs_remaining: 2,
            rank: 4,
            power_item_count_for_score: 5,
            spell_cards_captured: 6,
            unused_28: -1,
            inputs: Vec::new(),
            fps: vec![1, 60, 2, 60, 3, 59],
        };
        for f in 0..4u16 {
            stage.inputs.push(ReplayDataInput {
                frame_num: 0x0100 + f,
                input_key: 0x000f,
            });
        }
        bundle.stages[0] = Some(Box::new(stage));
        bundle
    }

    #[test]
    fn replay_roundtrip_keeps_header_data_and_stages() {
        let bundle = sample_bundle();
        let file = serialize_replay(&bundle);
        assert_eq!(&file[..4], &REPLAY_MAGIC);
        let parsed = parse_replay(&file).expect("our own replay parses");

        assert_eq!(parsed.data.score, 123_456);
        assert_eq!(parsed.data.shot_type, 1);
        assert_eq!(parsed.data.magic30, 30);
        assert_eq!(parsed.header.key, 100);
        assert_eq!(parsed.header.rng_value1, 7);

        let stage = parsed.stages[0].as_ref().expect("stage 0 present");
        assert_eq!(stage.score, 4567);
        assert_eq!(stage.stage_rng_seed, 0x1234);
        assert_eq!(stage.inputs.len(), 4, "input count derives from block size");
        assert_eq!(stage.inputs[3].frame_num, 0x0103);
        assert_eq!(stage.inputs[3].input_key, 0x000f);
        assert_eq!(stage.fps, vec![1, 60, 2, 60, 3, 59]);
        assert!(parsed.stages[1..].iter().all(Option::is_none));
    }

    #[test]
    fn corrupted_replay_fails_the_checksum() {
        let bundle = sample_bundle();
        let mut file = serialize_replay(&bundle);
        // Flip a byte in the encrypted payload: decryption/checksum must reject it.
        let last = file.len() - 1;
        file[last] ^= 0xff;
        let err = parse_replay(&file).expect_err("corrupted replay must be rejected");
        assert!(
            err.contains("checksum") || err.contains("decompress"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn stage_block_size_is_header_plus_inputs() {
        let stage = ReplayStage {
            inputs: vec![ReplayDataInput::default(); 3],
            ..Default::default()
        };
        assert_eq!(stage.to_block().len(), STAGE_REPLAY_HEADER_SIZE + 3 * 4);
    }
}
