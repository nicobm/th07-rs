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
    pub const ENEMY_DAMAGED: usize = 20;
    pub const ITEM_GET: usize = 21;
    pub const EXTEND: usize = 28;
    pub const LOW_SPELL_TIME: usize = 29;
    pub const GRAZE: usize = 30;
    pub const POWERUP: usize = 31;
    pub const BORDER_ACTIVATE: usize = 32;
    pub const BORDER_BREAK: usize = 33;
    pub const PAUSED: usize = 37;
}

const SFX_FILES: &[(usize, &str)] = &[
    (0, "se_plst00.wav"),
    (4, "se_pldead00.wav"),
    (5, "se_slash.wav"),
    (6, "se_nep00.wav"),
    (7, "se_lazer00.wav"),
    (10, "se_ok00.wav"),
    (11, "se_cancel00.wav"),
    (12, "se_select00.wav"),
    (13, "se_cat00.wav"),
    (14, "se_gun00.wav"),
    (15, "se_enep01.wav"),
    (20, "se_damage00.wav"),
    (21, "se_item00.wav"),
    (28, "se_extend.wav"),
    (29, "se_timeout.wav"),
    (30, "se_graze.wav"),
    (31, "se_powerup.wav"),
    (32, "se_bonus.wav"),
    (33, "se_cardget.wav"),
    (37, "se_pause.wav"),
];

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

        for &(idx, filename) in SFX_FILES {
            if let Ok(wav_bytes) = crate::assets::read_game_file(filename) {
                crate::audio::output::store_sfx_wav(idx, &wav_bytes);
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
            crate::audio::output::play_sfx(idx, 0);
        }
    }
}

pub fn global_sound() -> &'static Mutex<SoundPlayer> {
    static SND: OnceLock<Mutex<SoundPlayer>> = OnceLock::new();
    SND.get_or_init(|| Mutex::new(SoundPlayer::new()))
}
