//! `Cirno-Labs/th07/src/sound.cpp` / `sound.h`: sound effects and wave music,
//! backed by pure-Rust `oxisound-pulse`, reading `thbgm.fmt` + `Thbgm.dat`
//! for lossless looping music and `se_*.wav` from `Th07.dat` for effects.

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::midi::MidiOutput;

pub use crate::dsutil::{ThBgmFormat, THBGM_FMT_RECORD_SIZE};
/// `BgmFormat` (`sound.h`): one `thbgm.fmt` record.
pub type BgmFormat = crate::dsutil::ThBgmFormat;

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

/// Official `g_SoundPaths[30]` (`sound.cpp:48-79`): archive paths with the
/// `data/wav/` prefix.
pub const SOUND_PATHS: [&str; 30] = [
    "data/wav/se_plst00.wav",
    "data/wav/se_enep00.wav",
    "data/wav/se_pldead00.wav",
    "data/wav/se_power0.wav",
    "data/wav/se_power1.wav",
    "data/wav/se_tan00.wav",
    "data/wav/se_tan01.wav",
    "data/wav/se_tan02.wav",
    "data/wav/se_ok00.wav",
    "data/wav/se_cancel00.wav",
    "data/wav/se_select00.wav",
    "data/wav/se_gun00.wav",
    "data/wav/se_cat00.wav",
    "data/wav/se_lazer00.wav",
    "data/wav/se_lazer01.wav",
    "data/wav/se_enep01.wav",
    "data/wav/se_nep00.wav",
    "data/wav/se_damage00.wav",
    "data/wav/se_item00.wav",
    "data/wav/se_kira00.wav",
    "data/wav/se_kira01.wav",
    "data/wav/se_kira02.wav",
    "data/wav/se_extend.wav",
    "data/wav/se_timeout.wav",
    "data/wav/se_graze.wav",
    "data/wav/se_powerup.wav",
    "data/wav/se_border.wav",
    "data/wav/se_bonus.wav",
    "data/wav/se_bonus2.wav",
    "data/wav/se_pause.wav",
];

/// `SoundInfo` (`sound.h`): one SFX buffer mapping/volume entry.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundInfo {
    pub buffer: i32,
    pub volume: i16,
    pub unk_6: i16,
}

/// `FindRiffChunk` (`sound.cpp`): walks RIFF chunks, returning the chunk
/// payload and setting `chunk_size` when the four-byte `name` matches.
pub fn find_riff_chunk<'a>(
    data: &'a [u8],
    name: &[u8; 4],
    chunk_size: &mut i32,
    mut size: usize,
) -> Option<&'a [u8]> {
    let mut offset = 0usize;
    while size > 0 {
        if offset + 8 > data.len() || size < 8 {
            return None;
        }
        let len = i32::from_le_bytes([
            data[offset + 4],
            data[offset + 5],
            data[offset + 6],
            data[offset + 7],
        ]);
        *chunk_size = len;
        if &data[offset..offset + 4] == name {
            return Some(&data[offset + 8..]);
        }
        let step = i64::from(len) + 8;
        if step <= 0 || step as usize > size {
            return None;
        }
        let step = step as usize;
        size -= step;
        offset += step;
    }
    None
}

/// Returns the `.wav` filename for a TH07 `SoundIdx` (`0..38`).
#[must_use]
pub fn sfx_filename(idx: usize) -> Option<&'static str> {
    let &(buf_idx, _, _) = SOUND_BUFFER_IDX_VOL.get(idx)?;
    SFX_LIST.get(buf_idx).copied()
}

/// `Supervisor::LoadAudio` / `PlayAudio` path conversion: keep only the file
/// name and force the `.wav` extension (`bgm/th07_02.mid` -> `th07_02.wav`).
#[must_use]
pub fn normalize_bgm_name(path: &str) -> Option<String> {
    let base = path.rsplit(['/', '\\']).next()?.trim();
    if base.is_empty() {
        return None;
    }
    let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
    if stem.is_empty() {
        return None;
    }
    Some(format!("{stem}.wav"))
}

/// Number of preloaded-audio slots (`SoundPlayer::bgmFileNames[16]`).
pub const AUDIO_SLOT_COUNT: usize = 16;

pub const SFX_QUEUE_CAPACITY: usize = 5;
/// `SoundPlayer::commands[0x20]` (`sound.h`), with 31 usable slots.
pub const SOUND_COMMAND_COUNT: usize = 0x20;
/// `SoundPlayer::QueueSoundCommand` scans `0..0x1f`.
pub const SOUND_COMMAND_USABLE: usize = 0x1f;

/// `struct SoundCommand` (`sound.h`): queued BGM command and its path.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundCommand {
    pub r#type: i32,
    pub arg: i32,
    pub stage: i32,
    pub path: [u8; 0x100],
}

impl Default for SoundCommand {
    fn default() -> Self {
        Self {
            r#type: 0,
            arg: 0,
            stage: 0,
            path: [0; 0x100],
        }
    }
}

pub struct SoundPlayer {
    pub tracks: Vec<ThBgmFormat>,
    pub current_track: Option<String>,
    /// `SoundPlayer::bgmNames[16]` populated by `PreloadBgm`.
    pub audio_slots: [Option<String>; AUDIO_SLOT_COUNT],
    /// `SoundPlayer::bgmPath[0x100]`.
    pub bgm_path: String,
    pub bgm_enabled: bool,
    pub sfx_enabled: bool,
    /// `g_Supervisor.cfg.musicMode`: 0 = OFF, 1 = WAV, 2 = MIDI.
    pub music_mode: u8,
    /// `g_Supervisor.midiOutput` (SMF parser/sequencer + software synth sink).
    midi_output: MidiOutput,
    midi_last_tick: Option<Instant>,
    /// `SoundPlayer::soundQueue[5]`: one deduplicated batch of SFX per frame.
    sfx_queue: std::cell::RefCell<[Option<usize>; SFX_QUEUE_CAPACITY]>,
    /// `SoundPlayer::commands[0x20]`: queued BGM/stream commands.
    pub commands: [SoundCommand; SOUND_COMMAND_COUNT],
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
            audio_slots: std::array::from_fn(|_| None),
            bgm_path: String::new(),
            bgm_enabled: true,
            sfx_enabled: true,
            music_mode: 1,
            midi_output: MidiOutput::new(),
            midi_last_tick: None,
            sfx_queue: std::cell::RefCell::new([None; SFX_QUEUE_CAPACITY]),
            commands: [SoundCommand::default(); SOUND_COMMAND_COUNT],
        }
    }

    /// Applies `cfg.musicMode` (`Supervisor::LoadConfig` / options changes).
    pub fn set_music_mode(&mut self, mode: u8) {
        let mode = mode.min(2);
        if self.music_mode != mode {
            let _ = self.midi_output.stop_playback();
        }
        self.music_mode = mode;
        self.bgm_enabled = mode != 0;
        if mode == 2 {
            self.midi_last_tick = Some(Instant::now());
        }
    }

    /// Advances the 1 ms MIDI timer callback by wall-clock elapsed time.
    pub fn tick_midi(&mut self) {
        let now = Instant::now();
        let elapsed_ms = self
            .midi_last_tick
            .map_or(0, |last| now.saturating_duration_since(last).as_millis() as u64);
        self.midi_last_tick = Some(now);
        if self.music_mode == 2 && elapsed_ms > 0 {
            self.midi_output.advance_ms(elapsed_ms);
        }
    }

    #[cfg(test)]
    fn normalize_for_test(&self, name: &str) -> Option<String> {
        normalize_bgm_name(name)
    }

    fn midi_path_for(name: &str) -> String {
        let trimmed = name.trim();
        if let Some((stem, _)) = trimmed.rsplit_once('.') {
            format!("{stem}.mid")
        } else {
            format!("{trimmed}.mid")
        }
    }

    /// Initializes the pure-Rust `oxisound-pulse` mixer, parses `thbgm.fmt`,
    /// and preloads sound effects from `Th07.dat`.
    pub fn init(&mut self) {
        crate::audio::output::audio_debug(format_args!(
            "SoundPlayer::init music_mode={} bgm_enabled={} sfx_enabled={}",
            self.music_mode, self.bgm_enabled, self.sfx_enabled
        ));
        crate::audio::output::init_mixer();
        self.midi_last_tick = Some(Instant::now());
        // `Supervisor::AddedCallback`: preload `bgm/init.mid` in slot 30.
        let _ = self.midi_output.read_file_data(30, "bgm/init.mid");

        match crate::assets::read_game_file("thbgm.fmt") {
            Ok(fmt_bytes) => {
                self.tracks = ThBgmFormat::parse_table(&fmt_bytes);
                crate::audio::output::audio_debug(format_args!(
                    "loaded thbgm.fmt: {} tracks",
                    self.tracks.len()
                ));
            }
            Err(err) => {
                crate::audio::output::audio_debug(format_args!(
                    "failed to read thbgm.fmt: {err}"
                ));
            }
        }

        let mut loaded_sfx = 0usize;
        for idx in 0..SOUND_BUFFER_IDX_VOL.len() {
            if let Some(filename) = sfx_filename(idx) {
                match crate::assets::read_game_file(filename) {
                    Ok(wav_bytes) => {
                        crate::audio::output::store_sfx_wav(idx, &wav_bytes);
                        loaded_sfx += 1;
                    }
                    Err(err) => {
                        crate::audio::output::audio_debug(format_args!(
                            "failed to read SFX {idx} ({filename}): {err}"
                        ));
                    }
                }
            }
        }
        crate::audio::output::audio_debug(format_args!(
            "loaded {loaded_sfx} SFX entries"
        ));
    }

    /// Plays (or restarts from the beginning) a BGM track by name.
    pub fn play_bgm_by_name(&mut self, name: &str) {
        crate::audio::output::audio_debug(format_args!(
            "play_bgm_by_name({name}) music_mode={} bgm_enabled={}",
            self.music_mode, self.bgm_enabled
        ));
        if !self.bgm_enabled {
            crate::audio::output::audio_debug(format_args!(
                "play_bgm_by_name: skipped because bgm_enabled=false"
            ));
            return;
        }
        if self.music_mode == 2 {
            let midi_path = Self::midi_path_for(name);
            let ok = self.midi_output.play_path(&midi_path).is_success();
            crate::audio::output::audio_debug(format_args!(
                "play_bgm_by_name: MIDI path {midi_path} started={ok}"
            ));
            if ok {
                self.current_track = Some(name.to_owned());
            }
            return;
        }
        let Some(track) = self
            .tracks
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
            .cloned()
        else {
            crate::audio::output::audio_debug(format_args!(
                "play_bgm_by_name: track {name} not found in {} loaded tracks",
                self.tracks.len()
            ));
            return;
        };
        // `PlayLoadedAudio`/`PlayAudio` reopen and restart the track even when
        // it is already the current one; reusing the staged PCM avoids a
        // redundant disk read while still seeking back to frame 0.
        if self.current_track.as_deref() == Some(track.name.as_str()) {
            crate::audio::output::audio_debug(format_args!(
                "play_bgm_by_name: restarting current track {}",
                track.name
            ));
            crate::audio::output::play_bgm(true);
            return;
        }
        let Some(thbgm_path) = crate::assets::bgm_archive_path() else {
            crate::audio::output::audio_debug(format_args!(
                "play_bgm_by_name: Thbgm.dat path is unavailable"
            ));
            return;
        };
        match track.read_pcm(&thbgm_path) {
            Ok(pcm) => {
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
                } else {
                    crate::audio::output::audio_debug(format_args!(
                        "play_bgm_by_name: failed to stage {}",
                        track.name
                    ));
                }
            }
            Err(err) => {
                crate::audio::output::audio_debug(format_args!(
                    "play_bgm_by_name: read_pcm failed for {} from {}: {err}",
                    track.name,
                    thbgm_path.display()
                ));
            }
        }
    }

    /// `SoundPlayer::LoadBgmFormat` (`sound.cpp`): parses `thbgm.fmt`.
    pub fn load_bgm_format(&mut self, path: &str) -> i32 {
        let Ok(bytes) = crate::assets::read_game_file(path) else {
            return -1;
        };
        self.tracks = ThBgmFormat::parse_table(&bytes);
        0
    }

    /// `SoundPlayer::PreloadBgm` (`sound.cpp`): records the track path in slot
    /// `slot`; returns 0 on success or -1 when the slot/file is invalid.
    pub fn preload_bgm(&mut self, slot: usize, path: &str) -> i32 {
        if slot >= AUDIO_SLOT_COUNT {
            return -1;
        }
        if self.music_mode == 2 {
            return if self
                .midi_output
                .read_file_data(slot as i32, &Self::midi_path_for(path))
                .is_success()
            {
                0
            } else {
                -1
            };
        }
        let Some(name) = normalize_bgm_name(path) else {
            return -1;
        };
        self.audio_slots[slot] = Some(name);
        0
    }

    /// `SoundPlayer::PlayPreloadedBgm` (`sound.cpp`): plays the track in
    /// preload slot `slot`; returns 0 on success or -1 when unavailable.
    pub fn play_preloaded_bgm(&mut self, slot: usize) -> i32 {
        if self.music_mode == 2 {
            if slot >= AUDIO_SLOT_COUNT {
                return -1;
            }
            return if self.midi_output.play_loaded(slot as i32).is_success() {
                0
            } else {
                -1
            };
        }
        let Some(name) = self
            .audio_slots
            .get(slot)
            .and_then(|entry| entry.as_deref())
            .map(str::to_owned)
        else {
            return -1;
        };
        self.play_bgm_by_name(&name);
        0
    }

    /// `SoundPlayer::SwitchBgmTrack` (`sound.cpp`): switches to the track
    /// named by `path`'s basename.
    pub fn switch_bgm_track(&mut self, path: &str) -> i32 {
        if self.tracks.is_empty() {
            return -1;
        }
        let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let Some(idx) = self.tracks.iter().position(|track| track.name == base) else {
            return -1;
        };
        let name = self.tracks[idx].name.clone();
        self.play_bgm_by_name(&name);
        0
    }

    /// `SoundPlayer::LoadBgm` (`sound.cpp`): stores the stream path and starts
    /// the named track (Linux backend uses the preloaded PCM cache).
    pub fn load_bgm(&mut self, path: &str) -> i32 {
        self.bgm_path = path.to_owned();
        if self.music_mode == 2 {
            return if self
                .midi_output
                .play_path(&Self::midi_path_for(path))
                .is_success()
            {
                0
            } else {
                -1
            };
        }
        let Some(name) = normalize_bgm_name(path) else {
            return -1;
        };
        if self
            .tracks
            .iter()
            .any(|track| track.name.eq_ignore_ascii_case(&name))
        {
            self.play_bgm_by_name(&name);
            0
        } else {
            -1
        }
    }

    pub fn stop_bgm(&mut self) {
        crate::audio::output::stop_bgm();
        let _ = self.midi_output.stop_playback();
        self.current_track = None;
    }

    /// `SoundPlayer` `AUDIO_PAUSE`: pauses BGM (used by the pause/retry menus).
    pub fn pause_bgm(&self) {
        crate::audio::output::pause_bgm();
    }

    /// `SoundPlayer` `AUDIO_UNPAUSE`: resumes BGM.
    pub fn unpause_bgm(&self) {
        crate::audio::output::unpause_bgm();
    }

    pub fn fade_out_bgm(&mut self, seconds: f32) {
        if self.music_mode == 2 {
            let interval = (1000.0 * seconds.max(0.0)) as i32;
            let _ = self.midi_output.set_fade_out(interval);
            return;
        }
        crate::audio::output::fade_out_bgm(seconds);
        self.current_track = None;
    }

    /// `SoundPlayer::FindTrackIndex`: matches the path's basename against
    /// `bgmFormat[].name`, falling back to entry 0.
    #[must_use]
    pub fn find_track_index(&self, path: &str) -> usize {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        self.tracks
            .iter()
            .position(|track| track.name == name)
            .unwrap_or(0)
    }

    /// `SoundPlayer::QueueSound`: queues `idx` for the next frame.
    pub fn queue_sound(&self, idx: usize, _unused: i32) {
        self.play_sfx(idx);
    }

    /// `SoundPlayer::QueueSoundCommand` (`sound.cpp`): stores a command in
    /// the first empty slot among the first 31 entries.
    pub fn queue_sound_command(&mut self, command_type: i32, arg: i32, path: &str) {
        for command in self.commands.iter_mut().take(SOUND_COMMAND_USABLE) {
            if command.r#type != 0 {
                continue;
            }
            command.r#type = command_type;
            command.arg = arg;
            command.stage = 0;
            command.path.fill(0);
            let bytes = path.as_bytes();
            let len = bytes.len().min(command.path.len() - 1);
            command.path[..len].copy_from_slice(&bytes[..len]);
            break;
        }
    }

    fn consume_first_command(&mut self) {
        for i in 0..SOUND_COMMAND_COUNT - 1 {
            self.commands[i] = self.commands[i + 1];
        }
        self.commands[SOUND_COMMAND_COUNT - 1] = SoundCommand::default();
    }

    /// `SoundPlayer::PlayQueuedSounds`: flushes the sound-effect queue,
    /// advances queued BGM commands in the first slot, and returns the command
    /// type handled this frame (0 when idle).
    pub fn play_queued_sounds(&mut self) -> i32 {
        self.process_sfx_queue();
        let first_type = self.commands[0].r#type;
        let arg = self.commands[0].arg;
        let path = {
            let bytes = &self.commands[0].path;
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).into_owned()
        };
        match first_type {
            0 => 0,
            1 => {
                // PreLoad Stage: preload the named BGM into the requested slot.
                let _ = self.preload_bgm(arg.max(0) as usize, &path);
                self.consume_first_command();
                1
            }
            2 => {
                // Load Stage: play a preloaded slot, or switch to the named path.
                if arg >= 0 {
                    let _ = self.play_preloaded_bgm(arg as usize);
                } else if !path.is_empty() {
                    let _ = self.switch_bgm_track(&path);
                }
                self.consume_first_command();
                2
            }
            3 | 4 => {
                // Stop/close stages: the host backend stops immediately.
                self.stop_bgm();
                self.consume_first_command();
                first_type
            }
            5 => {
                self.fade_out_bgm(arg as f32);
                self.consume_first_command();
                5
            }
            6 => {
                if self.music_mode == 1 {
                    self.pause_bgm();
                }
                self.consume_first_command();
                6
            }
            7 => {
                if self.music_mode == 1 {
                    self.unpause_bgm();
                }
                self.consume_first_command();
                7
            }
            other => {
                self.commands[0].stage += 1;
                other
            }
        }
    }

    /// `SoundPlayer::PlaySoundByIdx` (`SoundPlayer.cpp:602-627`): queues one
    /// copy of an SFX index per frame, dropping duplicates and any request
    /// once the five-entry queue is full. `process_sfx_queue` plays the batch.
    pub fn play_sfx(&self, idx: usize) {
        if !self.sfx_enabled || idx >= SOUND_BUFFER_IDX_VOL.len() {
            return;
        }
        let mut queue = self.sfx_queue.borrow_mut();
        let mut free = None;
        for (i, slot) in queue.iter().enumerate() {
            if *slot == Some(idx) {
                return;
            }
            if slot.is_none() && free.is_none() {
                free = Some(i);
            }
        }
        if let Some(i) = free {
            queue[i] = Some(idx);
        }
    }

    /// `SoundPlayer::ProcessQueues` SFX tail (`SoundPlayer.cpp:906-923`):
    /// starts every queued sound once and clears the queue.
    pub fn process_sfx_queue(&self) {
        let batch = self.sfx_queue.replace([None; SFX_QUEUE_CAPACITY]);
        if !self.sfx_enabled {
            return;
        }
        for idx in batch.into_iter().flatten() {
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

    #[test]
    fn sfx_queue_deduplicates_and_caps_at_five_per_frame() {
        let snd = SoundPlayer::new();
        snd.play_sfx(1);
        snd.play_sfx(1); // duplicate ignored
        snd.play_sfx(2);
        snd.play_sfx(3);
        snd.play_sfx(4);
        snd.play_sfx(5);
        snd.play_sfx(6); // sixth distinct sound dropped
        let queued = *snd.sfx_queue.borrow();
        assert_eq!(
            queued,
            [Some(1), Some(2), Some(3), Some(4), Some(5)]
        );
        snd.process_sfx_queue();
        assert_eq!(*snd.sfx_queue.borrow(), [None; SFX_QUEUE_CAPACITY]);
        // Next frame accepts the same index again.
        snd.play_sfx(1);
        assert_eq!(snd.sfx_queue.borrow()[0], Some(1));
    }

    #[test]
    fn preload_bgm_normalizes_midi_paths_into_slots() {
        assert_eq!(normalize_bgm_name("bgm/th07_02.mid").as_deref(), Some("th07_02.wav"));
        assert_eq!(normalize_bgm_name("bgm\\th07_13b.mid").as_deref(), Some("th07_13b.wav"));
        assert_eq!(normalize_bgm_name("th07_03.wav").as_deref(), Some("th07_03.wav"));
        assert_eq!(normalize_bgm_name(" "), None);

        let mut snd = SoundPlayer::new();
        assert_eq!(snd.preload_bgm(0, "bgm/th07_02.mid"), 0);
        assert_eq!(snd.preload_bgm(1, "bgm/th07_03.mid"), 0);
        assert_eq!(snd.preload_bgm(2, "bgm/th07_13b.mid"), 0);
        assert_eq!(snd.audio_slots[0].as_deref(), Some("th07_02.wav"));
        assert_eq!(snd.audio_slots[1].as_deref(), Some("th07_03.wav"));
        assert_eq!(snd.audio_slots[2].as_deref(), Some("th07_13b.wav"));
        assert_eq!(snd.preload_bgm(AUDIO_SLOT_COUNT, "bgm/th07_01.mid"), -1);
        assert_eq!(snd.play_preloaded_bgm(AUDIO_SLOT_COUNT), -1);
    }

    #[test]
    fn music_mode_routes_midi_paths_and_toggles_bgm() {
        let mut snd = SoundPlayer::new();
        snd.set_music_mode(2);
        assert_eq!(snd.music_mode, 2);
        assert!(snd.bgm_enabled);
        assert_eq!(SoundPlayer::midi_path_for("bgm/th07_02.wav"), "bgm/th07_02.mid");
        assert_eq!(SoundPlayer::midi_path_for("th07_13b.mid"), "th07_13b.mid");
        snd.set_music_mode(0);
        assert_eq!(snd.music_mode, 0);
        assert!(!snd.bgm_enabled);
        snd.set_music_mode(1);
        assert_eq!(snd.normalize_for_test("bgm/th07_01.mid").as_deref(), Some("th07_01.wav"));
    }

    #[test]
    fn find_track_index_and_queue_aliases_match_sound_cpp() {
        let mut snd = SoundPlayer::new();
        snd.tracks = vec![
            ThBgmFormat {
                name: "th07_01.wav".to_owned(),
                start_offset: 0,
                preload_alloc_size: 0,
                intro_length: 0,
                total_length: 0,
                format_tag: 1,
                channels: 2,
                sample_rate: 44_100,
                avg_bytes_per_sec: 0,
                block_align: 4,
                bits_per_sample: 16,
            },
            ThBgmFormat {
                name: "th07_02.wav".to_owned(),
                start_offset: 0,
                preload_alloc_size: 0,
                intro_length: 0,
                total_length: 0,
                format_tag: 1,
                channels: 2,
                sample_rate: 44_100,
                avg_bytes_per_sec: 0,
                block_align: 4,
                bits_per_sample: 16,
            },
        ];
        assert_eq!(snd.find_track_index("bgm/th07_02.wav"), 1);
        assert_eq!(snd.find_track_index("bgm/th07_02.mid"), 0);
        assert_eq!(snd.find_track_index("th07_01.wav"), 0);
        assert_eq!(snd.find_track_index("bgm/missing.wav"), 0);
        snd.queue_sound(1, 0);
        assert_eq!(snd.sfx_queue.borrow()[0], Some(1));
        assert_eq!(snd.play_queued_sounds(), 0);
        assert_eq!(*snd.sfx_queue.borrow(), [None; SFX_QUEUE_CAPACITY]);
    }

    #[test]
    fn riff_chunk_and_sound_paths_match_sound_cpp() {
        let mut chunk = Vec::new();
        chunk.extend_from_slice(b"fmt ");
        chunk.extend_from_slice(&4i32.to_le_bytes());
        chunk.extend_from_slice(b"abcd");
        chunk.extend_from_slice(b"data");
        chunk.extend_from_slice(&3i32.to_le_bytes());
        chunk.extend_from_slice(b"xyz");
        let mut size = 0;
        assert_eq!(
            find_riff_chunk(&chunk, b"fmt ", &mut size, chunk.len()),
            Some(chunk[8..].as_ref())
        );
        assert_eq!(size, 4);
        let mut size = 0;
        assert_eq!(
            find_riff_chunk(&chunk, b"data", &mut size, chunk.len()),
            Some(&b"xyz"[..])
        );
        assert_eq!(size, 3);
        assert_eq!(find_riff_chunk(&chunk, b"junk", &mut size, chunk.len()), None);
        assert_eq!(SOUND_PATHS[0], "data/wav/se_plst00.wav");
        assert_eq!(SOUND_PATHS.len(), SFX_LIST.len());
        let info = SoundInfo {
            buffer: 0,
            volume: -2000,
            unk_6: 0,
        };
        assert_eq!((info.buffer, info.volume), (0, -2000));
    }

    #[test]
    fn sound_command_queue_matches_sound_cpp() {
        let mut snd = SoundPlayer::new();
        snd.queue_sound_command(5, 2, "data/test");
        assert_eq!(snd.commands[0].r#type, 5);
        assert_eq!(snd.commands[0].arg, 2);
        assert_eq!(snd.commands[0].stage, 0);
        assert_eq!(&snd.commands[0].path[..9], b"data/test");
        assert_eq!(snd.play_queued_sounds(), 5);
        assert_eq!(snd.commands[0].r#type, 0);
        // Other command types are consumed after their action.
        snd.queue_sound_command(1, 2, "bgm/th07_02.wav");
        snd.queue_sound_command(6, 0, "");
        assert_eq!(snd.play_queued_sounds(), 1);
        assert_eq!(snd.commands[0].r#type, 6);
        assert_eq!(snd.play_queued_sounds(), 6);
        assert_eq!(snd.commands[0].r#type, 0);
        // Fill the 31 usable slots; the 32nd is never written.
        for i in 0..SOUND_COMMAND_USABLE as i32 {
            snd.queue_sound_command(1, i, "");
        }
        snd.queue_sound_command(2, 99, "");
        assert_eq!(snd.commands[SOUND_COMMAND_USABLE].r#type, 0);
        assert_eq!(snd.commands[SOUND_COMMAND_USABLE - 1].arg, 30);
    }
}
