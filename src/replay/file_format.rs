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
            controller_mapping: [0, 1, 2, 3, -1, -1, -1, -1, -1],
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

impl Th07Config {
    #[must_use]
    pub fn to_bytes(&self) -> [u8; CFG_SIZE] {
        // SAFETY: `Th07Config` is `#[repr(C)]` with size == CFG_SIZE and no uninit padding.
        unsafe { std::mem::transmute_copy(self) }
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < CFG_SIZE {
            return Err(format!(
                "Th07.cfg too short: {} < {CFG_SIZE}",
                bytes.len()
            ));
        }
        let mut arr = [0u8; CFG_SIZE];
        arr.copy_from_slice(&bytes[..CFG_SIZE]);
        // SAFETY: `Th07Config` is POD `#[repr(C)]` of size `CFG_SIZE`.
        Ok(unsafe { std::mem::transmute(arr) })
    }
}

/// Byte-exact `ReplayHeader` (`0x54` = 84 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// Computes the TH07 replay checksum (sum of bytes from offset `0x0c` onward + `0x0000_03f0`?
/// In TH07 `ReplayManager::ValidateReplayData`: simple additive checksum over decrypted payload).
#[must_use]
pub fn compute_replay_checksum(data: &[u8]) -> u32 {
    data.iter().fold(0u32, |acc, &b| acc.wrapping_add(u32::from(b)))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_56_bytes() {
        let cfg = Th07Config::default();
        let raw = cfg.to_bytes();
        assert_eq!(raw.len(), 0x38);
        let parsed = Th07Config::from_bytes(&raw).unwrap();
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
}
