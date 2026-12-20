//! Touhou 07 sound & BGM playback backed by pure-Rust `oxisound-pulse`,
//! reading `thbgm.fmt` + `Thbgm.dat` for lossless looping music and `se_*.wav`
//! from `Th07.dat` for sound effects.

pub mod bgm;

use std::sync::{Mutex, OnceLock};

pub use bgm::{ThBgmFormat, THBGM_FMT_RECORD_SIZE};

/// Canonical TH07 sound effect indices (`SoundIdx` in `SoundPlayer.hpp`).
pub mod sfx {
    pub const SHOOTING: usize = 0;
    pub const PICHUN: usize = 4;
    pub const BOMB_SAKUYA_A: usize = 5;
    pub const BOMB_REIMARI: usize = 6;
    pub const BOMB_MARISA_A_FOCUS: usize = 7;
    pub const SELECT: usize = 10;
    pub const BACK: usize = 11;
    pub const MOVE_MENU: usize = 12;
    pub const BOMB_REIMU_A: usize = 13;
    pub const BOMB: usize = 14;
    pub const ENEMY_SPELLCARD_END: usize = 15;
    pub const BOMB_SAKUMARI: usize = 19;
    pub const ENEMY_DAMAGED: usize = 20;
    pub const ITEM_GET: usize = 21;
    pub const EXTEND: usize = 28;
    pub const LOW_SPELL_TIME: usize = 29;
    pub const GRAZE: usize = 30;
    pub const POWERUP: usize = 31;
    pub const BORDER_ACTIVATE: usize = 32;
    pub const BORDER_BREAK: usize = 33;
    pub const BORDER_ACTIVATE2: usize = 36;
    pub const PAUSED: usize = 37;
}

/// Official `g_SFXList[30]` (`SoundPlayer.cpp:15-76`).
pub const SFX_LIST: [&str; 30] = [
    "se_plst00.wav",    // 0
    "se_enep00.wav",    // 1
    "se_pldead00.wav",  // 2
    "se_power0.wav",    // 3
    "se_power1.wav",    // 4
    "se_tan00.wav",     // 5
    "se_tan01.wav",     // 6
    "se_tan02.wav",     // 7
    "se_ok00.wav",      // 8
    "se_cancel00.wav",  // 9
    "se_select00.wav",  // 10
    "se_gun00.wav",     // 11
    "se_cat00.wav",     // 12
    "se_lazer00.wav",   // 13
    "se_lazer01.wav",   // 14
    "se_enep01.wav",    // 15
    "se_nep00.wav",     // 16
    "se_damage00.wav",  // 17
    "se_item00.wav",    // 18
    "se_kira00.wav",    // 19
    "se_kira01.wav",    // 20
    "se_kira02.wav",    // 21
    "se_extend.wav",    // 22
    "se_timeout.wav",   // 23
    "se_graze.wav",     // 24
    "se_powerup.wav",   // 25
    "se_border.wav",    // 26
    "se_bonus.wav",     // 27
    "se_bonus2.wav",    // 28
    "se_pause.wav",     // 29
];

/// Official `SOUND_BUFFER_IDX_VOL[38]` (`SoundPlayer.cpp:11-12`):
/// `(buffer_idx into SFX_LIST, dsound_volume_mb, priority_flags)`.
pub const SOUND_BUFFER_IDX_VOL: [(usize, i32, i32); 38] = [
    (0, -2000, 0),
    (0, -2500, 0),
    (1, -1200, 5),
    (1, -1500, 5),
    (2, -1000, 100),
    (3, -400, 100),
    (4, -400, 100),
    (5, -1500, 50),
    (6, -1700, 50),
    (7, -1900, 50),
    (8, -1000, 100),
    (9, -1000, 100),
    (10, -1700, 10),
    (11, -1200, 10),
    (12, -900, 100),
    (5, -1500, 50),
    (13, -900, 50),
    (14, -900, 50),
    (15, -900, 100),
    (16, -200, 100),
    (17, -1400, 0),
    (18, -1300, 0),
    (5, -100, 20),
    (6, -1800, 20),
    (7, -1800, 20),
    (19, -800, 50),
    (20, -1000, 50),
    (21, -1300, 50),
    (22, -300, 140),
    (23, -900, 100),
    (24, -900, 20),
    (25, -500, 90),
    (26, -300, 100),
    (27, -300, 100),
    (24, -300, 20),
    (19, 0, 50),
    (28, -300, 100),
    (29, -300, 100),
];

/// Returns the `.wav` filename for a TH07 `SoundIdx` (`0..38`).
#[must_use]
pub fn sfx_filename(idx: usize) -> Option<&'static str> {
    let &(buf_idx, _, _) = SOUND_BUFFER_IDX_VOL.get(idx)?;
    SFX_LIST.get(buf_idx).copied()
}

pub struct SoundPlayer {
    pub tracks: Vec<ThBgmFormat>,
    pub current_track: Option<String>,
    pub bgm_enabled: bool,
    pub sfx_enabled: bool,
}

impl Default for SoundPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl SoundPlayer {
    #[must_use]
    pub fn new() -> Self {
        Self {
            tracks: Vec::new(),
            current_track: None,
            bgm_enabled: true,
            sfx_enabled: true,
        }
    }

    /// Initializes the pure-Rust `oxisound-pulse` mixer, parses `thbgm.fmt`,
    /// and preloads sound effects from `Th07.dat`.
    pub fn init(&mut self) {
        crate::audio::output::init_mixer();

        if let Ok(fmt_bytes) = crate::assets::read_game_file("thbgm.fmt") {
            self.tracks = ThBgmFormat::parse_table(&fmt_bytes);
        }

        for idx in 0..SOUND_BUFFER_IDX_VOL.len() {
            if let Some(filename) = sfx_filename(idx) {
                if let Ok(wav_bytes) = crate::assets::read_game_file(filename) {
                    crate::audio::output::store_sfx_wav(idx, &wav_bytes);
                }
            }
        }
    }

    /// Plays a BGM track by name (e.g. `"th07_01.wav"`) or index from `Thbgm.dat`.
    pub fn play_bgm_by_name(&mut self, name: &str) {
        if !self.bgm_enabled {
            return;
        }
        if self.current_track.as_deref() == Some(name) {
            return;
        }
        let Some(track) = self
            .tracks
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
            .cloned()
        else {
            return;
        };
        let Some(thbgm_path) = crate::assets::bgm_archive_path() else {
            return;
        };
        if let Ok(pcm) = track.read_pcm(&thbgm_path) {
            let loaded = crate::audio::output::load_bgm_pcm(
                &pcm,
                track.sample_rate,
                track.channels,
                track.loop_start_frame(),
                track.total_frames(),
            );
            if loaded {
                crate::audio::output::play_bgm(true);
                self.current_track = Some(track.name);
            }
        }
    }

    pub fn play_bgm_index(&mut self, idx: usize) {
        if let Some(track) = self.tracks.get(idx) {
            let name = track.name.clone();
            self.play_bgm_by_name(&name);
        }
    }

    pub fn stop_bgm(&mut self) {
        crate::audio::output::stop_bgm();
        self.current_track = None;
    }

    pub fn fade_out_bgm(&mut self, seconds: f32) {
        crate::audio::output::fade_out_bgm(seconds);
        self.current_track = None;
    }

    pub fn play_sfx(&self, idx: usize) {
        if self.sfx_enabled {
            let volume_mb = SOUND_BUFFER_IDX_VOL.get(idx).map_or(0, |&(_, vol, _)| vol);
            crate::audio::output::play_sfx(idx, volume_mb);
        }
    }
}

pub fn global_sound() -> &'static Mutex<SoundPlayer> {
    static SND: OnceLock<Mutex<SoundPlayer>> = OnceLock::new();
    SND.get_or_init(|| Mutex::new(SoundPlayer::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sfx_mapping_matches_sound_player_cpp() {
        assert_eq!(sfx_filename(sfx::SHOOTING), Some("se_plst00.wav"));
        assert_eq!(sfx_filename(sfx::PICHUN), Some("se_pldead00.wav"));
        assert_eq!(sfx_filename(sfx::BOMB_REIMU_A), Some("se_gun00.wav"));
        assert_eq!(sfx_filename(sfx::BOMB), Some("se_cat00.wav"));
        assert_eq!(sfx_filename(sfx::BORDER_ACTIVATE), Some("se_border.wav"));
        assert_eq!(sfx_filename(sfx::BORDER_BREAK), Some("se_bonus.wav"));
        assert_eq!(sfx_filename(sfx::PAUSED), Some("se_pause.wav"));
        assert_eq!(sfx_filename(38), None);
    }
}
