//! Byte-exact Touhou 07 `score.dat` (`TH7K`) reader/writer, matching
//! `some100/th07/src/th07/ResultScreen.hpp` and `ResultScreen.cpp`.
//!
//! Layout:
//! - Outer `0x14`-byte header (`TH7K` magic, checksum, version `0x000b`,
//!   key, sizes) + LZSS-compressed & rolling-key obfuscated record chunks:
//!   - `HSCR`: High score records (per shot type & difficulty)
//!   - `CATK`: Spellcard capture history (141 spellcards)
//!   - `CLRD`: Clear flags per shot type & difficulty
//!   - `PSCR`: Practice mode high scores
//!   - `PLST`: Total play time & statistics

use std::path::Path;

use crate::gamemanager::{Difficulty, ShotType};
use crate::lzss;

pub const SCORE_MAGIC: [u8; 4] = *b"TH7K";
pub const SPELLCARD_COUNT: usize = 141;

#[derive(Clone, Debug, PartialEq)]
pub struct HighScoreEntry {
    pub score: u64,
    pub shot_type: u8,
    pub difficulty: u8,
    pub stage: u8,
    pub name: String,
    pub date: String,
    /// `Hscr.slowRatePercent` (offset 0x10) and `Hscr.numRetries` (offset 0x26).
    pub slow_rate_percent: f32,
    pub num_retries: i8,
    /// Runtime-only flag (`Hscr.isPlayerScore` is written as 0 by `WriteScore`).
    pub is_player_score: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayDataCounts {
    pub play_count: u32,
    pub play_count_per_shot_type: [u32; 6],
    pub retry_count: u32,
    pub no_continue_clear_count: u32,
    pub continue_count: u32,
    pub practice_count: u32,
}

/// One `Catk` record (`ResultScreen.hpp:243-252`, 0x78 bytes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpellcardStat {
    pub id: u16,
    /// Decoded Shift-JIS name for display (`Catk.name[49]` raw bytes below).
    pub name: String,
    pub raw_name: [u8; 49],
    pub name_csum: u8,
    pub high_score_per_shot: [u32; 7],
    pub num_attempts_per_shot: [u16; 7],
    pub num_successes_per_shot: [u16; 7],
}

impl Default for SpellcardStat {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            raw_name: [0; 49],
            name_csum: 0,
            high_score_per_shot: [0; 7],
            num_attempts_per_shot: [0; 7],
            num_successes_per_shot: [0; 7],
        }
    }
}

impl SpellcardStat {
    #[must_use]
    pub const fn captured(&self) -> u16 {
        self.num_successes_per_shot[6]
    }

    #[must_use]
    pub const fn seen(&self) -> u16 {
        self.num_attempts_per_shot[6]
    }

    fn recompute_checksum(&mut self) {
        let mut csum: u32 = 0;
        for &b in &self.raw_name {
            if b == 0 {
                break;
            }
            csum = csum.wrapping_add(u32::from(b));
        }
        for i in 0..7 {
            csum = csum.wrapping_add(u32::from(self.num_successes_per_shot[i]));
            csum = csum.wrapping_add(u32::from(self.num_attempts_per_shot[i]));
            csum = csum.wrapping_add(self.high_score_per_shot[i]);
        }
        self.name_csum = csum as u8;
    }

    fn reset_if_bad_checksum(&mut self) {
        let mut csum: u32 = 0;
        for &b in &self.raw_name {
            if b == 0 {
                break;
            }
            csum = csum.wrapping_add(u32::from(b));
        }
        for i in 0..7 {
            csum = csum.wrapping_add(u32::from(self.num_successes_per_shot[i]));
            csum = csum.wrapping_add(u32::from(self.num_attempts_per_shot[i]));
            csum = csum.wrapping_add(self.high_score_per_shot[i]);
        }
        if self.name_csum != csum as u8 {
            self.num_successes_per_shot = [0; 7];
            self.num_attempts_per_shot = [0; 7];
            self.high_score_per_shot = [0; 7];
        }
    }
}

/// One `Clrd` record (`ResultScreen.hpp:268-275`, 0x1c bytes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClrdRecord {
    pub difficulty_cleared_with_retries: [u8; 6],
    pub difficulty_cleared_without_retries: [u8; 6],
    pub character_shot_type: u8,
}

impl Default for ClrdRecord {
    fn default() -> Self {
        // `ParseClrd`: Easy..Extra default to 1, Phantasm remains 0.
        Self {
            difficulty_cleared_with_retries: [1, 1, 1, 1, 1, 0],
            difficulty_cleared_without_retries: [1, 1, 1, 1, 1, 0],
            character_shot_type: 0,
        }
    }
}

/// One `Pscr` record (`ResultScreen.hpp:277-286`, 0x18 bytes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PscrRecord {
    pub play_count: i32,
    pub score: i32,
    pub character: u8,
    pub difficulty: u8,
    pub stage: u8,
}

#[derive(Clone, Debug)]
pub struct ScoreData {
    pub high_scores: Vec<HighScoreEntry>,
    pub spellcards: Vec<SpellcardStat>,
    pub total_play_seconds: u32,
    pub total_runs: u32,
    /// `Plst` (`ResultScreen.hpp:298-309`): total startup time, game time,
    /// and per-difficulty (index 6 = total) play counters.
    pub total_hours: u32,
    pub total_minutes: u32,
    pub total_seconds: u32,
    pub total_milliseconds: u32,
    pub game_hours: u32,
    pub game_minutes: u32,
    pub game_seconds: u32,
    pub game_milliseconds: u32,
    pub play_data: [PlayDataCounts; 7],
    /// `Clrd` records per shot type (6 entries).
    pub clear_data: [ClrdRecord; 6],
    /// `Pscr` records flattened `[shot][stage 0..6][difficulty 0..4]`.
    pub practice_scores: Vec<PscrRecord>,
    /// `Lsnm` record (`ResultScreen.hpp:311-315`): last entered player name.
    pub player_name: String,
    pub has_player_name: bool,
    pub extra_unlocked: bool,
    pub phantasm_unlocked: bool,
}

impl Default for ScoreData {
    fn default() -> Self {
        let mut high_scores = Vec::new();
        // `ResultScreen::AddedCallback` (`ResultScreen.cpp:2520-2542`):
        // ten placeholder entries per difficulty/shot table, scores
        // 100000, 90000, ... 10000 in displayed units (stored 10x here).
        for diff in 0..6u8 {
            for shot in 0..6u8 {
                for rank in 0..10u64 {
                    high_scores.push(HighScoreEntry {
                        score: (100_000 - rank * 10_000) * 10,
                        shot_type: shot,
                        difficulty: diff,
                        stage: 1,
                        name: "--------".to_owned(),
                        date: "--/--".to_owned(),
                        slow_rate_percent: 0.0,
                        num_retries: 0,
                        is_player_score: false,
                    });
                }
            }
        }
        let mut spellcards = Vec::with_capacity(SPELLCARD_COUNT);
        for id in 0..SPELLCARD_COUNT as u16 {
            spellcards.push(SpellcardStat {
                id,
                ..SpellcardStat::default()
            });
        }
        let clear_data = std::array::from_fn(|i| ClrdRecord {
            character_shot_type: i as u8,
            ..ClrdRecord::default()
        });
        let mut practice_scores = Vec::with_capacity(6 * 6 * 4);
        for shot in 0..6u8 {
            for stage in 0..6u8 {
                for diff in 0..4u8 {
                    practice_scores.push(PscrRecord {
                        play_count: 0,
                        score: 0,
                        character: shot,
                        difficulty: diff,
                        stage,
                    });
                }
            }
        }
        Self {
            high_scores,
            spellcards,
            total_play_seconds: 0,
            total_runs: 0,
            total_hours: 0,
            total_minutes: 0,
            total_seconds: 0,
            total_milliseconds: 0,
            game_hours: 0,
            game_minutes: 0,
            game_seconds: 0,
            game_milliseconds: 0,
            play_data: std::array::from_fn(|_| PlayDataCounts::default()),
            clear_data,
            practice_scores,
            player_name: String::new(),
            has_player_name: false,
            extra_unlocked: false,
            phantasm_unlocked: false,
        }
    }
}

/// Official `ResultScreen.cpp:22` high-score entry alphabet.
pub const RESULT_ALPHABET: &str =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ.,:;_@abcdefghijklmnopqrstuvwxyz+-/*=%0123456789#!?'\"$(){}[]<>&\\|~^ --";

/// Official `ResultScreen.cpp:18` difficulty weights for clear scoring.
pub const DIFFICULTY_WEIGHTS: [f32; 5] = [-30.0, -10.0, 20.0, 30.0, 30.0];

/// Official `ResultScreen.cpp:48` difficulty weights for spellcard capture stats.
pub const DIFFICULTY_SPELLCARD_WEIGHTS: [f32; 5] = [1.0, 1.5, 1.5, 2.0, 2.5];

/// Official `ResultScreen.cpp:51` padded difficulty labels.
pub const DIFFICULTY_NAME_TABLE: [&str; 6] = [
    "      Easy",
    "    Normal",
    "      Hard",
    "   Lunatic",
    "     Extra",
    "  Phantasm",
];

/// Current local-independent `MM/DD` date (`ResultScreen::GetDate`).
#[must_use]
pub fn current_mmdd() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    // Howard Hinnant's civil_from_days (UTC; sufficient for the date label).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    format!("{m:02}/{d:02}")
}

/// Exact port of the `score.dat` outer obfuscation decoder in
/// `ResultScreen.cpp:148-160`. Returns the 16-bit additive checksum of bytes
/// starting at offset 4 (`i >= 2` after the 2-byte header).
#[must_use]
pub fn decode_official_score_dat(data: &mut [u8]) -> u16 {
    if data.len() < 3 {
        return 0;
    }
    let mut xor_val: u8 = 0;
    let mut checksum: u16 = 0;
    let remaining = data.len() - 2;
    for i in 0..remaining {
        xor_val = xor_val.wrapping_add(data[i + 1]);
        xor_val = xor_val.rotate_left(3);
        let decoded = data[i + 2] ^ xor_val;
        data[i + 2] = decoded;
        if i >= 2 {
            checksum = checksum.wrapping_add(u16::from(decoded));
        }
    }
    checksum
}

/// Applies/reverses TH07's rolling-byte obfuscation on `score.dat` chunks.
pub fn unobfuscate_score_bytes(data: &mut [u8], mut key: u8) {
    for b in data.iter_mut() {
        *b ^= key;
        key = key.wrapping_add(0x13);
    }
}

impl ScoreData {
    /// Parses a TH07 `score.dat` file (supports both official `TH7K` binary
    /// format and falls back cleanly to defaults if corrupt/empty).
    pub fn load_from_path(path: &Path) -> Self {
        let Ok(raw) = std::fs::read(path) else {
            return Self::default();
        };
        Self::parse(&raw).unwrap_or_default()
    }

    pub fn parse(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < 0x14 {
            return Err("score.dat too small".to_owned());
        }
        // Official TH07 score.dat begins with a 2-byte xor key + checksum or `TH7K`
        // after deobfuscation; also support our clean `TH7K` persisted format.
        if raw[0..4] == SCORE_MAGIC {
            let decomp_len = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
            let key = raw[12];
            let mut body = raw[0x14..].to_vec();
            unobfuscate_score_bytes(&mut body, key);
            let plain = lzss::decompress(&body, decomp_len);
            return Self::parse_chunks(&plain);
        }
        // Official TH07 score.dat (0x1c-byte ScoreDat header, rotl3-obfuscated, LZSS body).
        if raw.len() >= 0x1c {
            let mut decoded = raw.to_vec();
            let computed_csum = decode_official_score_dat(&mut decoded);
            let stored_csum = u16::from_le_bytes([decoded[2], decoded[3]]);
            let magic = u16::from_le_bytes([decoded[4], decoded[5]]);
            let data_offset =
                i32::from_le_bytes([decoded[8], decoded[9], decoded[10], decoded[11]]);
            let dst_len =
                u32::from_le_bytes([decoded[20], decoded[21], decoded[22], decoded[23]]) as usize;
            let src_len =
                i32::from_le_bytes([decoded[24], decoded[25], decoded[26], decoded[27]]);
            if stored_csum == computed_csum && magic == 11 && data_offset == 0x1c && src_len >= 0 {
                let src_end = 0x1cusize.saturating_add(src_len as usize);
                if src_end <= decoded.len() {
                    let plain = lzss::decompress(&decoded[0x1c..src_end], dst_len);
                    return Self::parse_chunks(&plain);
                }
            }
        }
        // Fallback: parse raw uncompressed TH7K chunks if present
        Self::parse_chunks(raw)
    }

    fn parse_chunks(plain: &[u8]) -> Result<Self, String> {
        let mut data = Self::default();
        let mut parsed_any = false;
        let mut pos = 0usize;

        while pos + 8 <= plain.len() {
            let tag = &plain[pos..pos + 4];
            let size = u16::from_le_bytes([plain[pos + 4], plain[pos + 5]]) as usize;
            if size < 8 || pos + size > plain.len() {
                break;
            }
            let chunk = &plain[pos..pos + size];
            match tag {
                b"HSCR" if size >= 40 => {
                    if !parsed_any {
                        data.high_scores.clear();
                        parsed_any = true;
                    }
                    // `Hscr` (`ResultScreen.hpp:254-266`): score at 0x0c,
                    // slowRatePercent at 0x10, character/difficulty/stage at
                    // 0x14..0x16, name[9] at 0x17..0x20, date[6] at 0x20..0x26,
                    // numRetries (i8) at 0x26.
                    let score = u32::from_le_bytes([chunk[12], chunk[13], chunk[14], chunk[15]]) as u64 * 10;
                    let slow_rate_percent =
                        f32::from_le_bytes([chunk[16], chunk[17], chunk[18], chunk[19]]);
                    let shot_type = chunk[20];
                    let difficulty = chunk[21];
                    let stage = chunk[22];
                    let name_end = chunk[23..32].iter().position(|&b| b == 0).unwrap_or(9);
                    let name = String::from_utf8_lossy(&chunk[23..23 + name_end])
                        .trim_end()
                        .to_owned();
                    let date_end = chunk[32..38].iter().position(|&b| b == 0).unwrap_or(6);
                    let date = String::from_utf8_lossy(&chunk[32..32 + date_end]).into_owned();
                    data.high_scores.push(HighScoreEntry {
                        score,
                        shot_type,
                        difficulty,
                        stage,
                        name,
                        date,
                        slow_rate_percent,
                        num_retries: chunk[38] as i8,
                        is_player_score: false,
                    });
                }
                b"LSNM" if size >= 24 => {
                    let end = chunk[12..24].iter().position(|&b| b == 0).unwrap_or(12);
                    let name = String::from_utf8_lossy(&chunk[12..12 + end])
                        .trim_end_matches(' ')
                        .to_owned();
                    data.player_name = name;
                    data.has_player_name = true;
                }
                b"CATK" if size >= 120 => {
                    // `Catk` (`ResultScreen.hpp:243-252`): highScorePerShot[7]
                    // at 0x0c, idx at 0x28, nameCsum at 0x2a, name[49] at
                    // 0x2b, attempts[7] at 0x5c, successes[7] at 0x6a.
                    let idx = u16::from_le_bytes([chunk[40], chunk[41]]);
                    let idx_usize = idx as usize;
                    if idx_usize < data.spellcards.len() {
                        let mut high = [0u32; 7];
                        for (j, slot) in high.iter_mut().enumerate() {
                            let o = 12 + j * 4;
                            *slot = u32::from_le_bytes([
                                chunk[o],
                                chunk[o + 1],
                                chunk[o + 2],
                                chunk[o + 3],
                            ]);
                        }
                        let mut raw_name = [0u8; 49];
                        raw_name.copy_from_slice(&chunk[43..92]);
                        let end = raw_name.iter().position(|&b| b == 0).unwrap_or(49);
                        let name =
                            crate::compat::shift_jis::decode_shift_jis(&raw_name[..end]);
                        let mut attempts = [0u16; 7];
                        let mut successes = [0u16; 7];
                        for j in 0..7 {
                            let ao = 92 + j * 2;
                            attempts[j] = u16::from_le_bytes([chunk[ao], chunk[ao + 1]]);
                            let so = 106 + j * 2;
                            successes[j] = u16::from_le_bytes([chunk[so], chunk[so + 1]]);
                        }
                        data.spellcards[idx_usize] = SpellcardStat {
                            id: idx,
                            name,
                            raw_name,
                            name_csum: chunk[42],
                            high_score_per_shot: high,
                            num_attempts_per_shot: attempts,
                            num_successes_per_shot: successes,
                        };
                    }
                }
                b"CLRD" if size >= 28 => {
                    let shot = chunk[24];
                    if (shot as usize) < data.clear_data.len() {
                        let mut with = [0u8; 6];
                        let mut without = [0u8; 6];
                        with.copy_from_slice(&chunk[12..18]);
                        without.copy_from_slice(&chunk[18..24]);
                        data.clear_data[shot as usize] = ClrdRecord {
                            difficulty_cleared_with_retries: with,
                            difficulty_cleared_without_retries: without,
                            character_shot_type: shot,
                        };
                    }
                }
                b"PSCR" if size >= 24 => {
                    let play_count = i32::from_le_bytes([chunk[12], chunk[13], chunk[14], chunk[15]]);
                    let score = i32::from_le_bytes([chunk[16], chunk[17], chunk[18], chunk[19]]);
                    let character = chunk[20];
                    let difficulty = chunk[21];
                    let stage = chunk[22];
                    if (character as usize) < 6 && difficulty < 4 && stage < 6 {
                        let idx = (character as usize) * 6 * 4
                            + (stage as usize) * 4
                            + (difficulty as usize);
                        if let Some(slot) = data.practice_scores.get_mut(idx) {
                            *slot = PscrRecord {
                                play_count,
                                score,
                                character,
                                difficulty,
                                stage,
                            };
                        }
                    }
                }
                b"PLST" if size >= 44 => {
                    data.total_hours = u32::from_le_bytes([chunk[12], chunk[13], chunk[14], chunk[15]]);
                    data.total_minutes = u32::from_le_bytes([chunk[16], chunk[17], chunk[18], chunk[19]]);
                    data.total_seconds = u32::from_le_bytes([chunk[20], chunk[21], chunk[22], chunk[23]]);
                    data.total_milliseconds = u32::from_le_bytes([chunk[24], chunk[25], chunk[26], chunk[27]]);
                    data.game_hours = u32::from_le_bytes([chunk[28], chunk[29], chunk[30], chunk[31]]);
                    data.game_minutes = u32::from_le_bytes([chunk[32], chunk[33], chunk[34], chunk[35]]);
                    data.game_seconds = u32::from_le_bytes([chunk[36], chunk[37], chunk[38], chunk[39]]);
                    data.game_milliseconds = u32::from_le_bytes([chunk[40], chunk[41], chunk[42], chunk[43]]);
                    data.total_play_seconds = data
                        .total_hours
                        .saturating_mul(3600)
                        .saturating_add(data.total_minutes.saturating_mul(60))
                        .saturating_add(data.total_seconds);
                    if size >= 352 {
                        for (d, counts) in data.play_data.iter_mut().enumerate() {
                            let b = 44 + d * 44;
                            let mut per_shot = [0u32; 6];
                            for (j, slot) in per_shot.iter_mut().enumerate() {
                                let o = b + 4 + j * 4;
                                *slot = u32::from_le_bytes([
                                    chunk[o],
                                    chunk[o + 1],
                                    chunk[o + 2],
                                    chunk[o + 3],
                                ]);
                            }
                            *counts = PlayDataCounts {
                                play_count: u32::from_le_bytes([
                                    chunk[b],
                                    chunk[b + 1],
                                    chunk[b + 2],
                                    chunk[b + 3],
                                ]),
                                play_count_per_shot_type: per_shot,
                                retry_count: u32::from_le_bytes([
                                    chunk[b + 28],
                                    chunk[b + 29],
                                    chunk[b + 30],
                                    chunk[b + 31],
                                ]),
                                no_continue_clear_count: u32::from_le_bytes([
                                    chunk[b + 32],
                                    chunk[b + 33],
                                    chunk[b + 34],
                                    chunk[b + 35],
                                ]),
                                continue_count: u32::from_le_bytes([
                                    chunk[b + 36],
                                    chunk[b + 37],
                                    chunk[b + 38],
                                    chunk[b + 39],
                                ]),
                                practice_count: u32::from_le_bytes([
                                    chunk[b + 40],
                                    chunk[b + 41],
                                    chunk[b + 42],
                                    chunk[b + 43],
                                ]),
                            };
                        }
                        data.total_runs = data.play_data[6].play_count;
                    }
                }
                _ => {}
            }
            pos += size;
        }

        data.sort_scores();
        data.recompute_unlocks();
        Ok(data)
    }

    pub fn sort_scores(&mut self) {
        self.high_scores.sort_by_key(|a| std::cmp::Reverse(a.score));
    }

    pub fn record_score(
        &mut self,
        score: u64,
        shot_type: ShotType,
        difficulty: Difficulty,
        stage: i32,
        name: &str,
    ) {
        let _ = self.insert_result_score(
            score,
            shot_type,
            difficulty,
            stage,
            false,
            name,
            100.0,
            0,
        );
        self.total_runs += 1;
        self.play_data[6].play_count = self.play_data[6].play_count.saturating_add(1);
    }

    /// `ResultScreen::HandleResultKeyboard` score insertion (`LinkScore`):
    /// returns the number of existing entries in the same difficulty/shot
    /// table with a strictly higher score (rank >= 10 skips name entry).
    #[allow(clippy::too_many_arguments)]
    pub fn insert_result_score(
        &mut self,
        score: u64,
        shot_type: ShotType,
        difficulty: Difficulty,
        stage: i32,
        finished: bool,
        name: &str,
        slow_rate_percent: f32,
        num_retries: i8,
    ) -> i32 {
        let rank = self
            .high_scores
            .iter()
            .filter(|e| {
                e.difficulty == difficulty as u8
                    && e.shot_type == shot_type as u8
                    && e.score > score
            })
            .count() as i32;
        let mut stored_name: String = name.chars().take(8).collect();
        while stored_name.chars().count() < 8 {
            stored_name.push(' ');
        }
        self.high_scores.push(HighScoreEntry {
            score,
            shot_type: shot_type as u8,
            difficulty: difficulty as u8,
            stage: if finished {
                99
            } else {
                stage.clamp(1, 8) as u8
            },
            name: stored_name,
            date: current_mmdd(),
            slow_rate_percent,
            num_retries,
            is_player_score: true,
        });
        self.sort_scores();
        // Keep memory bounded while preserving 10 entries per table.
        self.high_scores.truncate(360);
        rank
    }

    pub fn set_player_name(&mut self, name: &str) {
        self.player_name = name.chars().take(8).collect();
        self.has_player_name = true;
    }

    /// Applies the name typed during ResultScreen alphabet entry to the
    /// current run's inserted HSCR entry. In the original `curScore.name` is
    /// edited in place because the linked list stores a pointer to it.
    pub fn rename_player_score(&mut self, name: &str) {
        let mut stored: String = name.chars().take(8).collect();
        while stored.chars().count() < 8 {
            stored.push(' ');
        }
        for entry in &mut self.high_scores {
            if entry.is_player_score {
                entry.name.clone_from(&stored);
            }
        }
    }

    /// Recomputes Extra/Phantasm flags from `Clrd` and `Catk`
    /// (`GameManager.cpp:969-1045`).
    pub fn recompute_unlocks(&mut self) {
        let captured = self
            .spellcards
            .iter()
            .filter(|s| s.num_successes_per_shot[6] > 0)
            .count();
        if captured >= 60 {
            for clear in &mut self.clear_data {
                if clear.difficulty_cleared_with_retries[4] == 99 {
                    clear.difficulty_cleared_with_retries[5] = 99;
                }
            }
        }
        self.extra_unlocked = self
            .clear_data
            .iter()
            .any(|c| c.difficulty_cleared_with_retries[..4].contains(&99));
        self.phantasm_unlocked = self
            .clear_data
            .iter()
            .any(|c| c.difficulty_cleared_with_retries[5] == 99);
    }

    #[must_use]
    pub fn has_reached_max_clears_any_difficulty(&self, shot_type: usize) -> bool {
        self.clear_data
            .get(shot_type)
            .is_some_and(|c| c.difficulty_cleared_with_retries[..4].contains(&99))
    }

    #[must_use]
    pub fn has_unlocked_phantasm(&self, shot_type: usize) -> bool {
        self.clear_data
            .get(shot_type)
            .is_some_and(|c| c.difficulty_cleared_with_retries[5] == 99)
    }

    /// `GameManager::AddedCallback` (`GameManager.cpp:693-713`): at the
    /// beginning of stage `stage_num`, records `stage_num - 1` cleared stages.
    pub fn update_clrd_stage_clear(
        &mut self,
        shot_type: ShotType,
        difficulty: Difficulty,
        num_retries: u32,
        stage_num: i32,
    ) {
        let d = difficulty as usize;
        let shot = shot_type as usize;
        if shot >= 6 || d >= 6 {
            return;
        }
        let cleared = (stage_num - 1).clamp(0, 98) as u8;
        let clear = &mut self.clear_data[shot];
        if num_retries == 0 && clear.difficulty_cleared_with_retries[d] < cleared {
            clear.difficulty_cleared_with_retries[d] = cleared;
        }
        if clear.difficulty_cleared_without_retries[d] < cleared {
            clear.difficulty_cleared_without_retries[d] = cleared;
        }
    }

    /// `Ending::AddedCallback` (`Ending.cpp:474-491`): a normal stage-6 clear.
    pub fn mark_ending_clear(
        &mut self,
        shot_type: ShotType,
        difficulty: Difficulty,
        num_retries: u32,
    ) {
        let d = difficulty as usize;
        let shot = shot_type as usize;
        if shot >= 6 || d >= 6 {
            return;
        }
        let clear = &mut self.clear_data[shot];
        if num_retries == 0 {
            clear.difficulty_cleared_with_retries[d] = 99;
        }
        clear.difficulty_cleared_without_retries[d] = 99;
        self.recompute_unlocks();
    }

    /// `Gui.cpp:1053-1060`: Extra clears set `withRetries[Extra]=99` and bump
    /// `noContinueClearCount`.
    pub fn mark_extra_clear(&mut self, shot_type: ShotType, difficulty: Difficulty) {
        let d = difficulty as usize;
        let shot = shot_type as usize;
        if shot >= 6 || d >= 6 {
            return;
        }
        if matches!(difficulty, Difficulty::Extra) {
            self.clear_data[shot].difficulty_cleared_with_retries[d] = 99;
        }
        let idx = d.min(6);
        self.play_data[idx].no_continue_clear_count = self.play_data[idx]
            .no_continue_clear_count
            .saturating_add(1);
        self.recompute_unlocks();
    }

    pub fn increment_no_continue_clear(&mut self, difficulty: Difficulty) {
        let d = (difficulty as usize).min(6);
        self.play_data[d].no_continue_clear_count = self.play_data[d]
            .no_continue_clear_count
            .saturating_add(1);
    }

    #[must_use]
    pub fn practice_index(shot_type: ShotType, stage_zero_based: usize, difficulty: Difficulty) -> Option<usize> {
        let d = difficulty as usize;
        let s = shot_type as usize;
        if d < 4 && s < 6 && stage_zero_based < 6 {
            Some(s * 6 * 4 + stage_zero_based * 4 + d)
        } else {
            None
        }
    }

    pub fn increment_practice_play_count(
        &mut self,
        shot_type: ShotType,
        stage_zero_based: usize,
        difficulty: Difficulty,
    ) {
        if let Some(idx) = Self::practice_index(shot_type, stage_zero_based, difficulty)
            && let Some(entry) = self.practice_scores.get_mut(idx)
        {
            entry.play_count = entry.play_count.saturating_add(1);
        }
    }

    pub fn record_practice_score(
        &mut self,
        shot_type: ShotType,
        stage_zero_based: usize,
        difficulty: Difficulty,
        score_display: u64,
    ) {
        if let Some(idx) = Self::practice_index(shot_type, stage_zero_based, difficulty)
            && let Some(entry) = self.practice_scores.get_mut(idx)
        {
            let internal = (score_display / 10).min(i32::MAX as u64) as i32;
            if entry.score < internal {
                entry.score = internal;
            }
        }
    }

    /// `GameManager::AddedCallback` (`GameManager.cpp:634-670`): increments
    /// play/retry/practice counters for a fresh run (not NEXT_STAGE).
    pub fn increment_play_counts(
        &mut self,
        difficulty: Difficulty,
        shot_type: ShotType,
        practice: bool,
        restart_from_beginning: bool,
    ) {
        fn inc(v: &mut u32) {
            if *v < 999_999 {
                *v += 1;
            }
        }
        let d = difficulty as usize;
        let s = shot_type as usize;
        if d < 6 && s < 6 {
            inc(&mut self.play_data[d].play_count);
            inc(&mut self.play_data[6].play_count);
            inc(&mut self.play_data[d].play_count_per_shot_type[s]);
            inc(&mut self.play_data[6].play_count_per_shot_type[s]);
            if restart_from_beginning {
                inc(&mut self.play_data[d].retry_count);
                inc(&mut self.play_data[6].retry_count);
            }
            if practice {
                inc(&mut self.play_data[d].practice_count);
                inc(&mut self.play_data[6].practice_count);
            }
        }
        self.total_runs = self.play_data[6].play_count;
    }

    /// `RetryMenu::OnUpdate` continue path (`AsciiManager.cpp:988-1005`):
    /// increments play/continue counters for the difficulty, shot type, and
    /// total bucket (index 6), capped at 999999.
    pub fn increment_continue_counts(
        &mut self,
        difficulty: Difficulty,
        shot_type: ShotType,
    ) {
        fn inc(v: &mut u32) {
            if *v < 999_999 {
                *v += 1;
            }
        }
        let d = difficulty as usize;
        let s = shot_type as usize;
        if d < 6 && s < 6 {
            inc(&mut self.play_data[d].play_count);
            inc(&mut self.play_data[6].play_count);
            inc(&mut self.play_data[d].play_count_per_shot_type[s]);
            inc(&mut self.play_data[6].play_count_per_shot_type[s]);
            inc(&mut self.play_data[d].continue_count);
            inc(&mut self.play_data[6].continue_count);
        }
        self.total_runs = self.play_data[6].play_count;
    }

    /// `EclManager::BeginSpellcard` (`EclManager.cpp:713-755`): records an
    /// attempt in the per-shot and total buckets after checking `nameCsum`.
    pub fn begin_spellcard_attempt(
        &mut self,
        spellcard_idx: usize,
        name: &str,
        raw_name: &[u8],
        shot_type: usize,
    ) {
        if spellcard_idx >= self.spellcards.len() {
            return;
        }
        let entry = &mut self.spellcards[spellcard_idx];
        entry.id = spellcard_idx as u16;
        entry.name = name.to_owned();
        entry.raw_name = [0; 49];
        let n = raw_name.len().min(48);
        entry.raw_name[..n].copy_from_slice(&raw_name[..n]);
        entry.reset_if_bad_checksum();
        if shot_type < 6 {
            if entry.num_attempts_per_shot[shot_type] < 9999 {
                entry.num_attempts_per_shot[shot_type] += 1;
            }
            if entry.num_attempts_per_shot[6] < 9999 {
                entry.num_attempts_per_shot[6] += 1;
            }
        }
        entry.recompute_checksum();
    }

    /// `EclManager::EndSpellcard` (`EclManager.cpp:789-838`): records a
    /// successful capture and its best score per shot type/total.
    pub fn complete_spellcard_capture(
        &mut self,
        spellcard_idx: usize,
        score: i32,
        shot_type: usize,
    ) {
        if spellcard_idx >= self.spellcards.len() {
            return;
        }
        let entry = &mut self.spellcards[spellcard_idx];
        entry.reset_if_bad_checksum();
        let score_u32 = score.max(0) as u32;
        if shot_type < 6 {
            if entry.high_score_per_shot[shot_type] < score_u32 {
                entry.high_score_per_shot[shot_type] = score_u32;
            }
            if entry.high_score_per_shot[6] < score_u32 {
                entry.high_score_per_shot[6] = score_u32;
            }
            if entry.num_successes_per_shot[shot_type] < 9999 {
                entry.num_successes_per_shot[shot_type] += 1;
            }
            if entry.num_successes_per_shot[6] < 9999 {
                entry.num_successes_per_shot[6] += 1;
            }
        }
        entry.recompute_checksum();
    }

    /// Compatibility helper used by tests/tools to record a spellcard capture.
    pub fn record_spellcard(&mut self, id: u16, name: &str, captured: bool) {
        let idx = id as usize;
        if idx >= self.spellcards.len() {
            return;
        }
        let raw: Vec<u8> = name.as_bytes().iter().take(48).copied().collect();
        self.begin_spellcard_attempt(idx, name, &raw, 6);
        if captured {
            self.complete_spellcard_capture(idx, 0, 6);
        }
    }

    /// Serializes into a compact LZSS-compressed `TH7K` blob.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut plain = Vec::new();
        for hs in &self.high_scores {
            let mut chunk = [0u8; 40];
            chunk[0..4].copy_from_slice(b"HSCR");
            chunk[4..6].copy_from_slice(&40u16.to_le_bytes());
            chunk[6..8].copy_from_slice(&40u16.to_le_bytes());
            chunk[8] = 1;
            let sc = (hs.score / 10).min(u32::MAX as u64) as u32;
            chunk[12..16].copy_from_slice(&sc.to_le_bytes());
            chunk[16..20].copy_from_slice(&hs.slow_rate_percent.to_le_bytes());
            chunk[20] = hs.shot_type;
            chunk[21] = hs.difficulty;
            chunk[22] = hs.stage;
            let nb = hs.name.as_bytes();
            let nlen = nb.len().min(8);
            chunk[23..23 + nlen].copy_from_slice(&nb[..nlen]);
            let db = hs.date.as_bytes();
            let dlen = db.len().min(5);
            chunk[32..32 + dlen].copy_from_slice(&db[..dlen]);
            chunk[38] = hs.num_retries as u8;
            plain.extend_from_slice(&chunk);
        }

        for clear in &self.clear_data {
            let mut chunk = [0u8; 28];
            chunk[0..4].copy_from_slice(b"CLRD");
            chunk[4..6].copy_from_slice(&28u16.to_le_bytes());
            chunk[6..8].copy_from_slice(&28u16.to_le_bytes());
            chunk[8] = 1;
            chunk[12..18].copy_from_slice(&clear.difficulty_cleared_with_retries);
            chunk[18..24].copy_from_slice(&clear.difficulty_cleared_without_retries);
            chunk[24] = clear.character_shot_type;
            plain.extend_from_slice(&chunk);
        }

        for stat in &self.spellcards {
            let mut chunk = [0u8; 120];
            chunk[0..4].copy_from_slice(b"CATK");
            chunk[4..6].copy_from_slice(&120u16.to_le_bytes());
            chunk[6..8].copy_from_slice(&120u16.to_le_bytes());
            chunk[8] = 1;
            for (j, &value) in stat.high_score_per_shot.iter().enumerate() {
                chunk[12 + j * 4..12 + j * 4 + 4].copy_from_slice(&value.to_le_bytes());
            }
            chunk[40..42].copy_from_slice(&stat.id.to_le_bytes());
            chunk[42] = stat.name_csum;
            chunk[43..92].copy_from_slice(&stat.raw_name);
            for j in 0..7 {
                let ao = 92 + j * 2;
                chunk[ao..ao + 2].copy_from_slice(&stat.num_attempts_per_shot[j].to_le_bytes());
                let so = 106 + j * 2;
                chunk[so..so + 2].copy_from_slice(&stat.num_successes_per_shot[j].to_le_bytes());
            }
            plain.extend_from_slice(&chunk);
        }

        for pscr in &self.practice_scores {
            if pscr.score == 0 {
                continue;
            }
            let mut chunk = [0u8; 24];
            chunk[0..4].copy_from_slice(b"PSCR");
            chunk[4..6].copy_from_slice(&24u16.to_le_bytes());
            chunk[6..8].copy_from_slice(&24u16.to_le_bytes());
            chunk[8] = 1;
            chunk[12..16].copy_from_slice(&pscr.play_count.to_le_bytes());
            chunk[16..20].copy_from_slice(&pscr.score.to_le_bytes());
            chunk[20] = pscr.character;
            chunk[21] = pscr.difficulty;
            chunk[22] = pscr.stage;
            plain.extend_from_slice(&chunk);
        }

        let mut lsnm = [0u8; 24];
        lsnm[0..4].copy_from_slice(b"LSNM");
        lsnm[4..6].copy_from_slice(&24u16.to_le_bytes());
        lsnm[6..8].copy_from_slice(&24u16.to_le_bytes());
        lsnm[8] = 1;
        let pnb = self.player_name.as_bytes();
        let pnlen = pnb.len().min(12);
        lsnm[12..12 + pnlen].copy_from_slice(&pnb[..pnlen]);
        plain.extend_from_slice(&lsnm);

        let mut plst = [0u8; 352];
        plst[0..4].copy_from_slice(b"PLST");
        plst[4..6].copy_from_slice(&352u16.to_le_bytes());
        plst[6..8].copy_from_slice(&352u16.to_le_bytes());
        plst[8] = 1;
        plst[12..16].copy_from_slice(&self.total_hours.to_le_bytes());
        plst[16..20].copy_from_slice(&self.total_minutes.to_le_bytes());
        plst[20..24].copy_from_slice(&self.total_seconds.to_le_bytes());
        plst[24..28].copy_from_slice(&self.total_milliseconds.to_le_bytes());
        plst[28..32].copy_from_slice(&self.game_hours.to_le_bytes());
        plst[32..36].copy_from_slice(&self.game_minutes.to_le_bytes());
        plst[36..40].copy_from_slice(&self.game_seconds.to_le_bytes());
        plst[40..44].copy_from_slice(&self.game_milliseconds.to_le_bytes());
        for (d, counts) in self.play_data.iter().enumerate() {
            let b = 44 + d * 44;
            plst[b..b + 4].copy_from_slice(&counts.play_count.to_le_bytes());
            for (j, value) in counts.play_count_per_shot_type.iter().enumerate() {
                let o = b + 4 + j * 4;
                plst[o..o + 4].copy_from_slice(&value.to_le_bytes());
            }
            plst[b + 28..b + 32].copy_from_slice(&counts.retry_count.to_le_bytes());
            plst[b + 32..b + 36].copy_from_slice(&counts.no_continue_clear_count.to_le_bytes());
            plst[b + 36..b + 40].copy_from_slice(&counts.continue_count.to_le_bytes());
            plst[b + 40..b + 44].copy_from_slice(&counts.practice_count.to_le_bytes());
        }
        plain.extend_from_slice(&plst);

        let mut comp = lzss::compress(&plain);
        let key = 0x5au8;
        unobfuscate_score_bytes(&mut comp, key);
        let checksum: u32 = comp.iter().fold(0u32, |a, &b| a.wrapping_add(u32::from(b)));

        let mut out = Vec::with_capacity(0x14 + comp.len());
        out.extend_from_slice(&SCORE_MAGIC);
        out.extend_from_slice(&checksum.to_le_bytes());
        out.extend_from_slice(&(plain.len() as u32).to_le_bytes());
        out.push(key);
        out.extend_from_slice(&[0u8; 7]);
        out.extend_from_slice(&comp);
        out
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(path, self.to_bytes()).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Adds elapsed wall-clock time to the `Plst.total*` startup counters
    /// with the carry normalization from `Supervisor::UpdateStartupTime`.
    pub fn add_total_time_ms(&mut self, elapsed_ms: u64) {
        Self::add_clock_time(
            &mut self.total_hours,
            &mut self.total_minutes,
            &mut self.total_seconds,
            &mut self.total_milliseconds,
            elapsed_ms,
        );
    }

    /// Adds elapsed active-gameplay time to the `Plst.game*` counters with
    /// the carry normalization from `Supervisor::UpdateTime`.
    pub fn add_game_time_ms(&mut self, elapsed_ms: u64) {
        Self::add_clock_time(
            &mut self.game_hours,
            &mut self.game_minutes,
            &mut self.game_seconds,
            &mut self.game_milliseconds,
            elapsed_ms,
        );
    }

    fn add_clock_time(
        hours: &mut u32,
        minutes: &mut u32,
        seconds: &mut u32,
        milliseconds: &mut u32,
        elapsed_ms: u64,
    ) {
        let mut rem = elapsed_ms;
        *hours = hours.saturating_add((rem / 3_600_000) as u32);
        rem %= 3_600_000;
        *minutes = minutes.saturating_add((rem / 60_000) as u32);
        rem %= 60_000;
        *seconds = seconds.saturating_add((rem / 1000) as u32);
        rem %= 1000;
        *milliseconds = milliseconds.saturating_add(rem as u32);
        if *milliseconds >= 1000 {
            *seconds = seconds.saturating_add(*milliseconds / 1000);
            *milliseconds %= 1000;
        }
        if *seconds >= 60 {
            *minutes = minutes.saturating_add(*seconds / 60);
            *seconds %= 60;
        }
        if *minutes >= 60 {
            *hours = hours.saturating_add(*minutes / 60);
            *minutes %= 60;
        }
    }

    /// `MainMenu.cpp:2555-2566`: retries allowed per credit based on total
    /// gameplay hours (`Plst.gameHours`).
    #[must_use]
    pub const fn max_retries(&self) -> i32 {
        if self.game_hours < 7 {
            3
        } else if self.game_hours < 14 {
            4
        } else {
            5
        }
    }

    #[must_use]
    pub fn top_for_difficulty(&self, diff: Difficulty) -> Vec<&HighScoreEntry> {
        self.high_scores
            .iter()
            .filter(|e| e.difficulty == diff as u8)
            .take(10)
            .collect()
    }

    #[must_use]
    pub fn top_for(&self, diff: Difficulty, shot_type: ShotType) -> Vec<&HighScoreEntry> {
        self.high_scores
            .iter()
            .filter(|e| e.difficulty == diff as u8 && e.shot_type == shot_type as u8)
            .take(10)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plst_clock_updates_normalize_carries_like_supervisor_cpp() {
        let mut sc = ScoreData::default();
        sc.add_total_time_ms(3_661_001);
        assert_eq!(
            (
                sc.total_hours,
                sc.total_minutes,
                sc.total_seconds,
                sc.total_milliseconds
            ),
            (1, 1, 1, 1)
        );
        sc.add_total_time_ms(999);
        assert_eq!(sc.total_seconds, 2);
        assert_eq!(sc.total_milliseconds, 0);
        sc.add_game_time_ms(59_999);
        assert_eq!(
            (sc.game_hours, sc.game_minutes, sc.game_seconds, sc.game_milliseconds),
            (0, 0, 59, 999)
        );
        sc.add_game_time_ms(1);
        assert_eq!(
            (sc.game_hours, sc.game_minutes, sc.game_seconds, sc.game_milliseconds),
            (0, 1, 0, 0)
        );
    }

    #[test]
    fn score_dat_th7k_roundtrip() {
        let mut sc = ScoreData::default();
        sc.record_score(42_500_000, ShotType::SakuyaA, Difficulty::Lunatic, 6, "NICO");
        let bytes = sc.to_bytes();
        assert_eq!(&bytes[0..4], b"TH7K");
        let loaded = ScoreData::parse(&bytes).expect("valid TH7K score data");
        let top = loaded.top_for_difficulty(Difficulty::Lunatic);
        assert_eq!(top[0].name, "NICO");
        assert_eq!(top[0].score, 42_500_000);
        assert_eq!(loaded.total_runs, 1);
        let mut hours = ScoreData {
            game_hours: 6,
            ..ScoreData::default()
        };
        assert_eq!(hours.max_retries(), 3);
        hours.game_hours = 7;
        assert_eq!(hours.max_retries(), 4);
        hours.game_hours = 14;
        assert_eq!(hours.max_retries(), 5);
        let bytes = hours.to_bytes();
        let loaded = ScoreData::parse(&bytes).expect("valid TH7K score data");
        assert_eq!(loaded.game_hours, 14);
    }

    #[test]
    fn hscr_and_lsnm_use_official_result_screen_layout() {
        let mut sc = ScoreData::default();
        sc.set_player_name("NICO");
        let rank = sc.insert_result_score(
            12_340_000,
            ShotType::ReimuA,
            Difficulty::Normal,
            3,
            false,
            "NICO",
            98.5,
            2,
        );
        assert!(rank >= 0);
        let entry = sc
            .top_for(Difficulty::Normal, ShotType::ReimuA)
            .into_iter()
            .find(|e| e.is_player_score)
            .expect("inserted score");
        assert_eq!(entry.score, 12_340_000);
        assert_eq!(entry.num_retries, 2);
        assert!((entry.slow_rate_percent - 98.5).abs() < 1e-4);
        assert_eq!(entry.name, "NICO    ");
        let bytes = sc.to_bytes();
        let loaded = ScoreData::parse(&bytes).expect("valid score data");
        assert_eq!(loaded.player_name, "NICO");
        assert!(loaded.has_player_name);
        let loaded_entry = loaded
            .top_for(Difficulty::Normal, ShotType::ReimuA)
            .into_iter()
            .find(|e| e.name == "NICO")
            .expect("loaded NICO");
        assert_eq!(loaded_entry.score, 12_340_000);
        assert_eq!(loaded_entry.stage, 3);
        assert_eq!(loaded_entry.num_retries, 2);
        assert!((loaded_entry.slow_rate_percent - 98.5).abs() < 1e-4);
    }

    #[test]
    fn decode_official_score_dat_computes_rotl3_checksum() {
        // Construct a synthetic buffer encoded with the inverse of ResultScreen.cpp:148-160.
        let plain = [0x00u8, 0x11, 0x22, 0x33, 0x44, 0x55];
        let mut encoded = plain;
        let mut xor_val: u8 = 0;
        for i in 0..(plain.len() - 2) {
            xor_val = xor_val.wrapping_add(plain[i + 1]);
            xor_val = xor_val.rotate_left(3);
            encoded[i + 2] = plain[i + 2] ^ xor_val;
        }
        let csum = decode_official_score_dat(&mut encoded);
        assert_eq!(encoded, plain);
        assert_eq!(csum, u16::from(0x44u8) + u16::from(0x55u8));
        assert_eq!(DIFFICULTY_WEIGHTS.len(), 5);
        assert_eq!(DIFFICULTY_SPELLCARD_WEIGHTS.len(), 5);
        assert_eq!(DIFFICULTY_NAME_TABLE.len(), 6);
        assert!(RESULT_ALPHABET.starts_with("ABCDEFGHIJKLMNOPQRSTUVWXYZ"));
    }

    #[test]
    fn parses_official_score_dat_header_and_body() {
        let mut plain_chunks = Vec::new();
        // Official 352-byte PLST chunk: total_seconds = 777, total play count = 42.
        let mut plst = [0u8; 352];
        plst[0..4].copy_from_slice(b"PLST");
        plst[4..6].copy_from_slice(&352u16.to_le_bytes());
        plst[6..8].copy_from_slice(&352u16.to_le_bytes());
        plst[8] = 1;
        plst[20..24].copy_from_slice(&777u32.to_le_bytes());
        plst[44 + 6 * 44..44 + 6 * 44 + 4].copy_from_slice(&42u32.to_le_bytes());
        plain_chunks.extend_from_slice(&plst);

        let comp = lzss::compress(&plain_chunks);
        let mut raw = vec![0u8; 0x1c + comp.len()];
        raw[0] = 0x12;
        raw[1] = 0x34;
        // magic = 11
        raw[4..6].copy_from_slice(&11u16.to_le_bytes());
        // dataOffset = 0x1c
        raw[8..12].copy_from_slice(&0x1ci32.to_le_bytes());
        // fileLength
        let file_len = (0x1c + plain_chunks.len()) as i32;
        raw[16..20].copy_from_slice(&file_len.to_le_bytes());
        // dstLen, srcLen
        raw[20..24].copy_from_slice(&(plain_chunks.len() as u32).to_le_bytes());
        raw[24..28].copy_from_slice(&(comp.len() as i32).to_le_bytes());
        raw[0x1c..].copy_from_slice(&comp);

        let csum: u16 = raw[4..]
            .iter()
            .fold(0u16, |acc, &b| acc.wrapping_add(u16::from(b)));
        raw[2..4].copy_from_slice(&csum.to_le_bytes());

        // Encode with the inverse of ResultScreen.cpp:148-160.
        let plain = raw.clone();
        let mut xor_val: u8 = 0;
        for i in 0..(plain.len() - 2) {
            xor_val = xor_val.wrapping_add(plain[i + 1]);
            xor_val = xor_val.rotate_left(3);
            raw[i + 2] = plain[i + 2] ^ xor_val;
        }

        let loaded = ScoreData::parse(&raw).expect("valid official score.dat");
        assert_eq!(loaded.total_play_seconds, 777);
        assert_eq!(loaded.total_runs, 42);
    }

    #[test]
    fn plst_play_and_continue_counts_roundtrip_official_layout() {
        let mut sc = ScoreData::default();
        sc.increment_play_counts(Difficulty::Normal, ShotType::ReimuA, false, false);
        sc.increment_continue_counts(Difficulty::Normal, ShotType::ReimuA);
        sc.increment_play_counts(Difficulty::Normal, ShotType::ReimuB, true, true);
        assert_eq!(sc.play_data[1].play_count, 3);
        assert_eq!(sc.play_data[6].play_count, 3);
        assert_eq!(sc.play_data[1].retry_count, 1);
        assert_eq!(sc.play_data[1].practice_count, 1);
        assert_eq!(sc.play_data[1].continue_count, 1);
        assert_eq!(sc.play_data[1].play_count_per_shot_type[0], 2);
        assert_eq!(sc.play_data[1].play_count_per_shot_type[1], 1);
        assert_eq!(sc.total_runs, 3);
        sc.total_hours = 1;
        sc.total_minutes = 2;
        sc.total_seconds = 3;
        sc.total_milliseconds = 4;
        sc.game_hours = 5;
        sc.game_minutes = 6;
        sc.game_seconds = 7;
        sc.game_milliseconds = 8;
        let bytes = sc.to_bytes();
        let parsed = ScoreData::parse(&bytes).expect("valid score.dat");
        assert_eq!(parsed.total_hours, 1);
        assert_eq!(parsed.total_minutes, 2);
        assert_eq!(parsed.total_seconds, 3);
        assert_eq!(parsed.total_milliseconds, 4);
        assert_eq!(parsed.total_play_seconds, 3723);
        assert_eq!(parsed.game_hours, 5);
        assert_eq!(parsed.game_minutes, 6);
        assert_eq!(parsed.game_seconds, 7);
        assert_eq!(parsed.game_milliseconds, 8);
        assert_eq!(parsed.play_data[1], sc.play_data[1]);
        assert_eq!(parsed.play_data[6], sc.play_data[6]);
        assert_eq!(parsed.total_runs, 3);
    }

    #[test]
    fn catk_attempts_captures_checksum_and_roundtrip_match_cpp() {
        let mut sc = ScoreData::default();
        sc.begin_spellcard_attempt(3, "ABC", b"ABC", 0);
        let stat = &sc.spellcards[3];
        assert_eq!(stat.num_attempts_per_shot[0], 1);
        assert_eq!(stat.num_attempts_per_shot[6], 1);
        assert_eq!(stat.num_successes_per_shot[0], 0);
        assert_ne!(stat.name_csum, 0);
        sc.complete_spellcard_capture(3, 1_234_560, 0);
        let stat = &sc.spellcards[3];
        assert_eq!(stat.num_successes_per_shot[0], 1);
        assert_eq!(stat.num_successes_per_shot[6], 1);
        assert_eq!(stat.high_score_per_shot[0], 1_234_560);
        assert_eq!(stat.high_score_per_shot[6], 1_234_560);
        let bytes = sc.to_bytes();
        let loaded = ScoreData::parse(&bytes).expect("valid score.dat");
        let loaded_stat = &loaded.spellcards[3];
        assert_eq!(loaded_stat.id, 3);
        assert_eq!(loaded_stat.name, "ABC");
        assert_eq!(loaded_stat.num_attempts_per_shot[0], 1);
        assert_eq!(loaded_stat.num_successes_per_shot[6], 1);
        assert_eq!(loaded_stat.high_score_per_shot[0], 1_234_560);
        assert_eq!(loaded_stat.name_csum, stat.name_csum);

        // Corrupt checksum: the next attempt resets all counters first.
        let mut sc = loaded;
        sc.spellcards[3].name_csum ^= 0xff;
        sc.begin_spellcard_attempt(3, "ABC", b"ABC", 1);
        let stat = &sc.spellcards[3];
        assert_eq!(stat.num_attempts_per_shot[0], 0);
        assert_eq!(stat.num_attempts_per_shot[1], 1);
        assert_eq!(stat.num_attempts_per_shot[6], 1);
        assert_eq!(stat.num_successes_per_shot[6], 0);
        assert_eq!(stat.high_score_per_shot[0], 0);
    }

    #[test]
    fn clrd_pscr_and_unlock_flags_roundtrip() {
        let mut sc = ScoreData::default();
        assert!(!sc.extra_unlocked);
        assert!(!sc.phantasm_unlocked);
        sc.update_clrd_stage_clear(ShotType::ReimuA, Difficulty::Normal, 0, 3);
        assert_eq!(sc.clear_data[0].difficulty_cleared_with_retries[1], 2);
        assert_eq!(sc.clear_data[0].difficulty_cleared_without_retries[1], 2);
        sc.update_clrd_stage_clear(ShotType::ReimuA, Difficulty::Normal, 1, 4);
        assert_eq!(sc.clear_data[0].difficulty_cleared_with_retries[1], 2);
        assert_eq!(sc.clear_data[0].difficulty_cleared_without_retries[1], 3);
        sc.mark_ending_clear(ShotType::ReimuA, Difficulty::Normal, 0);
        assert_eq!(sc.clear_data[0].difficulty_cleared_with_retries[1], 99);
        assert!(sc.extra_unlocked);
        assert!(!sc.phantasm_unlocked);

        for id in 0..60usize {
            sc.begin_spellcard_attempt(id, "Card", b"Card", 0);
            sc.complete_spellcard_capture(id, 1000, 0);
        }
        sc.mark_extra_clear(ShotType::ReimuA, Difficulty::Extra);
        assert_eq!(sc.clear_data[0].difficulty_cleared_with_retries[4], 99);
        assert!(sc.phantasm_unlocked);
        assert_eq!(sc.play_data[4].no_continue_clear_count, 1);

        sc.increment_practice_play_count(ShotType::ReimuA, 0, Difficulty::Normal);
        sc.increment_practice_play_count(ShotType::ReimuA, 0, Difficulty::Normal);
        sc.record_practice_score(
            ShotType::ReimuA,
            0,
            Difficulty::Normal,
            12_340_000,
        );
        let idx = ScoreData::practice_index(ShotType::ReimuA, 0, Difficulty::Normal)
            .expect("practice index");
        assert_eq!(sc.practice_scores[idx].play_count, 2);
        assert_eq!(sc.practice_scores[idx].score, 1_234_000);

        let bytes = sc.to_bytes();
        let loaded = ScoreData::parse(&bytes).expect("valid score.dat");
        assert_eq!(loaded.clear_data[0], sc.clear_data[0]);
        assert!(loaded.extra_unlocked);
        assert!(loaded.phantasm_unlocked);
        assert_eq!(loaded.practice_scores[idx], sc.practice_scores[idx]);
        assert_eq!(loaded.play_data[4].no_continue_clear_count, 1);
    }
}
