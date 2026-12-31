//! In-game `T7RP` replay recording, saving, and deterministic playback controller.
//!
//! Bridges the byte-exact `T7RP` container in [`super::file_format`] with
//! `Supervisor` so every live run is recorded per-stage, can be saved as a
//! standard `replay/th7_XX.rpy` file, and can be loaded and played back
//! deterministically from the Replay menu.

use std::path::{Path, PathBuf};

use crate::gamemanager::{Difficulty, GameState, ShotType};
use crate::replay::file_format::{
    parse_replay, serialize_replay, ReplayBundle, ReplayDataInput, ReplayStage, Th07Config,
    MAX_REPLAY_INPUTS, REPLAY_MAGIC, REPLAY_STAGE_COUNT, REPLAY_VERSION,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayMode {
    Idle,
    Recording,
    Playing,
}

/// Manages live recording or playback of a `T7RP` replay across stages.
#[derive(Clone, Debug)]
pub struct ReplayController {
    pub mode: ReplayMode,
    bundle: ReplayBundle,
    active_stage_idx: Option<usize>,
    recording_stage: Option<ReplayStage>,
    playback_cursor: usize,
    pub last_saved_file: Option<String>,
}

impl Default for ReplayController {
    fn default() -> Self {
        Self::new()
    }
}

impl ReplayController {
    #[must_use]
    pub fn new() -> Self {
        Self {
            mode: ReplayMode::Idle,
            bundle: ReplayBundle::default(),
            active_stage_idx: None,
            recording_stage: None,
            playback_cursor: 0,
            last_saved_file: None,
        }
    }

    /// Maps a 1-based stage number (`1..=6`, `7` Extra, `8` Phantasm) to a
    /// `ReplayBundle::stages` slot (`0..=6`).
    #[must_use]
    pub fn stage_slot(stage_num: i32) -> usize {
        if stage_num <= 1 {
            0
        } else if stage_num <= 6 {
            (stage_num - 1) as usize
        } else {
            6
        }
    }

    /// Maps a `ReplayBundle::stages` slot (`0..=6`) + difficulty back to a
    /// 1-based stage number (`1..=6`, `7` Extra, `8` Phantasm).
    #[must_use]
    pub fn stage_num_from_slot(slot: usize, difficulty: Difficulty) -> i32 {
        if slot < 6 {
            (slot + 1) as i32
        } else if difficulty == Difficulty::Phantasm {
            8
        } else {
            7
        }
    }

    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.mode == ReplayMode::Playing
    }

    /// `g_ReplayManager->data->stages[4] != NULL` (`gui.cpp:1151`): whether
    /// the active replay includes Stage 5 (full-run replay vs Stage 6 single).
    #[must_use]
    pub fn has_stage5_recording(&self) -> bool {
        self.bundle.stages.get(4).is_some_and(Option::is_some)
    }

    #[must_use]
    pub fn is_recording(&self) -> bool {
        self.mode == ReplayMode::Recording
    }

    /// Resets the controller to `Idle`.
    pub fn stop(&mut self) {
        self.mode = ReplayMode::Idle;
        self.active_stage_idx = None;
        self.recording_stage = None;
        self.playback_cursor = 0;
    }

    /// Starts recording a fresh run.
    pub fn begin_recording(
        &mut self,
        difficulty: Difficulty,
        shot_type: ShotType,
        cfg: Th07Config,
    ) {
        let mut bundle = ReplayBundle::default();
        bundle.header.magic = REPLAY_MAGIC;
        bundle.header.version = REPLAY_VERSION;
        bundle.header.key = 0x50;
        bundle.data.shot_type = shot_type as u8;
        bundle.data.difficulty = difficulty as u8;
        bundle.data.cfg = cfg;
        bundle.data.magic30 = 30;
        bundle.data.replay_str = *b"REPY";
        bundle.data.name[..6].copy_from_slice(b"PLAYER");
        bundle.data.date[..5].copy_from_slice(b"00/00");

        self.bundle = bundle;
        self.mode = ReplayMode::Recording;
        self.active_stage_idx = None;
        self.recording_stage = None;
        self.playback_cursor = 0;
        self.last_saved_file = None;
    }

    /// Starts recording a specific stage with the exact initial `GameState` and
    /// RNG seed so playback can reproduce it deterministically.
    pub fn begin_stage_recording(&mut self, stage_num: i32, state: &GameState, rng_seed: u16) {
        if self.mode != ReplayMode::Recording {
            return;
        }
        self.commit_active_recording(state.score);
        let slot = Self::stage_slot(stage_num);
        self.active_stage_idx = Some(slot);
        self.recording_stage = Some(ReplayStage {
            score: state.score.min(u64::from(u32::MAX)) as u32,
            point_items_collected_for_extend: state.point_items,
            cherry: state.cherry,
            cherry_max: state.cherry_max,
            cherry_plus: state.cherry_plus,
            graze_in_total: state.graze,
            extends_from_point_items: state.extends_from_points,
            next_needed_point_items_for_extend: state.next_extend_points,
            stage_rng_seed: rng_seed as i16,
            current_power: state.power.clamp(0, 255) as u8,
            lives_remaining: state.lives.clamp(0, 255) as u8,
            bombs_remaining: state.bombs.clamp(0, 255) as u8,
            rank: state.rank.clamp(0, 255) as u8,
            power_item_count_for_score: state.power_item_count_for_score.clamp(0, 255) as u8,
            spell_cards_captured: state.spell_cards_captured.clamp(0, 255) as u8,
            unused_28: 0,
            // `ReplayManager::RecordAddedCallback` (`replay.cpp:195`) opens
            // the stage with an empty input frame at `frames[0]`.
            inputs: vec![ReplayDataInput::default()],
            fps: Vec::with_capacity(256),
        });
    }

    /// `ReplayManager::OnUpdateRecord`: records the raw input in `frameNum`
    /// and the accumulated event flags in `inputKey` (the decompiled field
    /// names are swapped relative to their actual use), plus a periodic FPS
    /// sample every 30 recorded frames.
    pub fn record_frame(&mut self, input: u16, event_flags: u16, fps: f32) {
        self.record_frame_with_clock(input, event_flags, (fps + 0.5) as i16, false);
    }

    /// Same as [`Self::record_frame`], storing the rounded FPS sample with the
    /// `0x80` fast-clock warning bit from `App::fastClockStreak` used by
    /// `ReplayManager::RecordOnUpdate`.
    pub fn record_frame_with_clock(
        &mut self,
        input: u16,
        event_flags: u16,
        rounded_fps: i16,
        fast_clock: bool,
    ) {
        if self.mode != ReplayMode::Recording {
            return;
        }
        let Some(stage) = &mut self.recording_stage else {
            return;
        };
        let frame_id = stage.inputs.len().saturating_sub(1);
        if stage.inputs.len() < MAX_REPLAY_INPUTS {
            stage.inputs.push(ReplayDataInput {
                frame_num: input,
                input_key: event_flags,
            });
        }
        if frame_id.is_multiple_of(30) {
            let low = (rounded_fps.clamp(0, 0x7f) as u8) | if fast_clock { 0x80 } else { 0 };
            stage.fps.push(low);
        }
    }

    /// Commits the currently recorded stage into the `ReplayBundle`.
    pub fn commit_active_recording(&mut self, current_score: u64) {
        if self.mode != ReplayMode::Recording {
            return;
        }
        if let (Some(slot), Some(mut stage)) =
            (self.active_stage_idx.take(), self.recording_stage.take())
            && slot < REPLAY_STAGE_COUNT
            && !stage.inputs.is_empty()
        {
            // `ReplayStage::score` stores `stats->score` (1/10 of displayed
            // score); it is written when the next stage starts / on save
            // (`ReplayManager::RecordAddedCallback`).
            stage.score = (current_score / 10).min(u64::from(u32::MAX)) as u32;
            // `ReplayManager::EndStage` (`replay.cpp:449-465`) closes every
            // finished stage with an empty input frame.
            stage.inputs.push(ReplayDataInput::default());
            self.bundle.stages[slot] = Some(Box::new(stage));
        }
        self.bundle.data.score = (current_score / 10).min(i32::MAX as u64) as i32;
    }

    /// `ReplayManager::SaveReplay` calls `EndStage` once more before packing
    /// (`replay.cpp:506`), leaving a second empty frame on the current/final
    /// stage.
    fn append_save_end_marker(&mut self) {
        if let Some(stage) = self.bundle.stages.iter_mut().rev().flatten().next() {
            stage.inputs.push(ReplayDataInput::default());
        }
    }

    /// Serializes the recorded replay to `T7RP` bytes (committing any in-progress stage).
    #[must_use]
    pub fn export_recorded_bytes(&mut self, current_score: u64) -> Option<Vec<u8>> {
        if self.mode != ReplayMode::Recording {
            return None;
        }
        self.commit_active_recording(current_score);
        if self.bundle.stages.iter().all(Option::is_none) {
            return None;
        }
        self.append_save_end_marker();
        Some(serialize_replay(&self.bundle))
    }

    /// Saves the recorded replay to the next free `th7_01.rpy..th7_25.rpy` slot
    /// inside `replay_dir` (wrapping to `th7_25.rpy` if all 25 slots are full).
    pub fn save_to_dir(&mut self, replay_dir: &Path, current_score: u64) -> Result<PathBuf, String> {
        let bytes = self
            .export_recorded_bytes(current_score)
            .ok_or_else(|| "no recorded replay frames to save".to_owned())?;
        std::fs::create_dir_all(replay_dir)
            .map_err(|e| format!("create {}: {e}", replay_dir.display()))?;
        let mut chosen = replay_dir.join("th7_25.rpy");
        for slot in 1..=25u32 {
            let candidate = replay_dir.join(format!("th7_{slot:02}.rpy"));
            if !candidate.exists() {
                chosen = candidate;
                break;
            }
        }
        std::fs::write(&chosen, &bytes)
            .map_err(|e| format!("write {}: {e}", chosen.display()))?;
        if let Some(name) = chosen.file_name().and_then(|n| n.to_str()) {
            self.last_saved_file = Some(name.to_owned());
        }
        Ok(chosen)
    }

    /// `ReplayManager::SaveReplay(filename, replayName)` + `ResultScreen`
    /// 15-slot replay save prompt: writes slot `slot_idx` (`0..14` →
    /// `replay/th7_01.rpy..th7_15.rpy`), embedding the entered name/date and
    /// the current score, then stops the recording chain.
    pub fn save_to_slot(
        &mut self,
        replay_dir: &Path,
        slot_idx: usize,
        name: &str,
        current_score: u64,
        date: &str,
    ) -> Result<PathBuf, String> {
        if self.mode != ReplayMode::Recording {
            return Err("replay is not recording".to_owned());
        }
        self.commit_active_recording(current_score);
        if self.bundle.stages.iter().all(Option::is_none) {
            return Err("no recorded replay frames to save".to_owned());
        }
        self.append_save_end_marker();
        std::fs::create_dir_all(replay_dir)
            .map_err(|e| format!("create {}: {e}", replay_dir.display()))?;
        let slot = slot_idx.min(14) + 1;
        let path = replay_dir.join(format!("th7_{slot:02}.rpy"));

        let mut name_bytes = [0u8; 12];
        let nb = name.as_bytes();
        let nlen = nb.len().min(11);
        name_bytes[..nlen].copy_from_slice(&nb[..nlen]);
        self.bundle.data.name = name_bytes;

        let mut date_bytes = [0u8; 6];
        let db = date.as_bytes();
        let dlen = db.len().min(5);
        date_bytes[..dlen].copy_from_slice(&db[..dlen]);
        self.bundle.data.date = date_bytes;

        self.bundle.data.score = (current_score / 10).min(i32::MAX as u64) as i32;
        self.bundle.data.magic30 = 30;
        if self.bundle.data.slowdown_rate <= 0.0 && self.bundle.data.slowdown_rate2 <= 0.0 {
            self.bundle.data.slowdown_rate = 100.0;
        }
        self.bundle.data.slowdown_rate2 = self.bundle.data.slowdown_rate + 1.12;
        self.bundle.data.slowdown_rate3 = self.bundle.data.slowdown_rate + 2.34;
        let seed = current_score ^ u64::from(nb.first().copied().unwrap_or(0));
        self.bundle.header.key = 64 + (seed % 128) as u8;
        self.bundle.data.rng_value3 = (seed >> 8) as u8;
        self.bundle.header.rng_value1 = (seed >> 16) as u8;

        let bytes = serialize_replay(&self.bundle);
        std::fs::write(&path, &bytes)
            .map_err(|e| format!("write {}: {e}", path.display()))?;
        if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
            self.last_saved_file = Some(file_name.to_owned());
        }
        self.stop();
        Ok(path)
    }

    /// Parses a `T7RP` replay byte buffer and positions playback on its first
    /// recorded stage, returning `(difficulty, shot_type, stage_num)`.
    pub fn load_for_playback(&mut self, bytes: &[u8]) -> Result<(Difficulty, ShotType, i32), String> {
        let bundle = parse_replay(bytes)?;
        let difficulty = Difficulty::ALL
            .get(bundle.data.difficulty as usize)
            .copied()
            .unwrap_or(Difficulty::Normal);
        let shot_type = ShotType::ALL
            .get(bundle.data.shot_type as usize)
            .copied()
            .unwrap_or(ShotType::ReimuA);
        let first_slot = bundle
            .stages
            .iter()
            .position(Option::is_some)
            .ok_or_else(|| "replay contains no recorded stages".to_owned())?;
        let stage_num = Self::stage_num_from_slot(first_slot, difficulty);
        self.bundle = bundle;
        self.mode = ReplayMode::Playing;
        self.active_stage_idx = Some(first_slot);
        self.recording_stage = None;
        self.playback_cursor = 0;
        Ok((difficulty, shot_type, stage_num))
    }

    /// Applies the active playback stage's initial snapshot to `state` and
    /// returns the deterministic RNG seed for `CombatWorld`.
    #[must_use]
    pub fn apply_stage_playback_snapshot(&mut self, stage_num: i32, state: &mut GameState) -> Option<u16> {
        if self.mode != ReplayMode::Playing {
            return None;
        }
        let slot = Self::stage_slot(stage_num);
        let stage = self.bundle.stages.get(slot)?.as_deref()?;
        self.active_stage_idx = Some(slot);
        self.playback_cursor = 0;
        // `ReplayStage::score` is the score at the end of that stage. A new
        // stage restores the previous stage's score (stages 2..=6), while the
        // first stage / Extra / Phantasm starts from zero
        // (`ReplayManager::PlayAddedCallback`, `replay.cpp:329-335`).
        let previous_score = if (2..=6).contains(&stage_num) && slot > 0 {
            self.bundle.stages.get(slot - 1)
                .and_then(|prev| prev.as_deref())
                .map_or(0, |prev| u64::from(prev.score))
        } else {
            0
        };
        state.score = previous_score.saturating_mul(10);
        state.gui_score = previous_score.min(999_999_999) as u32;
        state.gui_score_difference = 0;
        state.point_items = stage.point_items_collected_for_extend;
        state.cherry = stage.cherry;
        state.cherry_max = stage.cherry_max.max(50_000);
        state.cherry_plus = stage.cherry_plus;
        state.graze = stage.graze_in_total;
        state.extends_from_points = stage.extends_from_point_items;
        state.next_extend_points = stage.next_needed_point_items_for_extend.max(50);
        state.power = i32::from(stage.current_power);
        state.lives = i32::from(stage.lives_remaining);
        state.bombs = i32::from(stage.bombs_remaining);
        state.rank = i32::from(stage.rank);
        state.power_item_count_for_score = i32::from(stage.power_item_count_for_score);
        state.spell_cards_captured = i32::from(stage.spell_cards_captured);
        Some(stage.stage_rng_seed as u16)
    }

    /// Returns the next recorded frame's input bits, or `None` once the active
    /// stage's input stream has been exhausted.
    pub fn next_playback_input(&mut self) -> Option<u16> {
        self.next_playback_frame().map(|(input, _)| input)
    }

    /// Returns the next recorded input plus, every 30th playback frame, the
    /// recorded `(rounded_fps, fps_warning)` sample from `ReplayManager::
    /// PlayOnUpdate` (`replay.cpp:114-120`).
    pub fn next_playback_frame(&mut self) -> Option<(u16, Option<(i16, bool)>)> {
        if self.mode != ReplayMode::Playing {
            return None;
        }
        let slot = self.active_stage_idx?;
        let stage = self.bundle.stages.get(slot)?.as_deref()?;
        let cursor = self.playback_cursor;
        let entry = stage.inputs.get(cursor)?;
        let sample = if cursor.is_multiple_of(30) {
            stage
                .fps
                .get(cursor / 30)
                .map(|byte| (i16::from(byte & 0x7f), (byte & 0x80) != 0))
        } else {
            None
        };
        self.playback_cursor += 1;
        // `ReplayManager.cpp:112`: `g_CurFrameGameInput = replayInputs->frameNum`.
        Some((entry.frame_num, sample))
    }

    /// `SaveReplay` slowdown field (`replay.cpp:532-547`): converts the
    /// achieved/expected frame counts into the 0..100 slowdown percentage.
    pub fn set_slowdown_from_frame_counts(&mut self, achieved_frames: f32, expected_frames: f32) {
        if expected_frames <= 0.0 {
            return;
        }
        let slowdown2 = ((achieved_frames / expected_frames - 0.5) * 2.0).clamp(0.0, 1.0);
        let slowdown = (1.0 - slowdown2) * 100.0;
        self.bundle.data.slowdown_rate = slowdown;
        self.bundle.data.slowdown_rate2 = slowdown + 1.12;
        self.bundle.data.slowdown_rate3 = slowdown + 2.34;
    }

    /// Returns the next recorded stage number after `current_stage`, if any.
    #[must_use]
    pub fn next_recorded_stage(&self, current_stage: i32, difficulty: Difficulty) -> Option<i32> {
        if self.mode != ReplayMode::Playing {
            return None;
        }
        let next_slot = Self::stage_slot(current_stage) + 1;
        for (slot, stage) in self
            .bundle
            .stages
            .iter()
            .enumerate()
            .take(REPLAY_STAGE_COUNT)
            .skip(next_slot)
        {
            if stage.is_some() {
                return Some(Self::stage_num_from_slot(slot, difficulty));
            }
        }
        None
    }

    /// Summarizes a `.rpy` file on disk for display in the Replay browser.
    #[must_use]
    pub fn summarize_file(path: &Path) -> Option<String> {
        let bytes = std::fs::read(path).ok()?;
        let bundle = parse_replay(&bytes).ok()?;
        let diff = Difficulty::ALL
            .get(bundle.data.difficulty as usize)
            .map_or("Normal", |d| d.name());
        let shot = ShotType::ALL
            .get(bundle.data.shot_type as usize)
            .map_or("Reimu A", |s| s.label());
        Some(format!("{diff:<8} {shot:<18} {:09}", bundle.data.score))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_export_load_and_playback_reproduce_inputs_and_state() {
        let mut rec = ReplayController::new();
        rec.begin_recording(Difficulty::Hard, ShotType::MarisaB, Th07Config::default());

        let mut st = GameState::new(Difficulty::Hard, ShotType::MarisaB, 1, false);
        st.score = 42_000;
        st.cherry = 12_340;
        st.lives = 4;
        st.bombs = 3;
        rec.begin_stage_recording(1, &st, 0x4321);

        let inputs = [0x0001u16, 0x0011, 0x0021, 0x0004, 0x0000];
        let flags = [0x0001u16, 0x0002, 0x0004, 0x0008, 0x0040];
        for (&inp, &ev) in inputs.iter().zip(flags.iter()) {
            rec.record_frame(inp, ev, 60.0);
        }
        let bytes = rec.export_recorded_bytes(99_500).expect("replay bytes");

        let mut play = ReplayController::new();
        let (diff, shot, stage_num) = play.load_for_playback(&bytes).expect("parse replay");
        assert_eq!(diff, Difficulty::Hard);
        assert_eq!(shot, ShotType::MarisaB);
        assert_eq!(stage_num, 1);

        let mut restored = GameState::default();
        let seed = play
            .apply_stage_playback_snapshot(1, &mut restored)
            .expect("stage snapshot");
        assert_eq!(seed, 0x4321);
        assert_eq!(
            restored.score, 0,
            "playback starts the first stage from zero; stage snapshot score is the ending score"
        );
        assert_eq!(restored.cherry, 12_340);
        assert_eq!(restored.lives, 4);

        let bundle = parse_replay(&bytes).expect("parse replay for field check");
        let stage = bundle.stages[0].as_ref().expect("stage 0");
        assert_eq!(stage.inputs[0], ReplayDataInput::default());
        assert_eq!(stage.inputs[1].frame_num, inputs[0]);
        assert_eq!(stage.inputs[1].input_key, flags[0]);
        assert_eq!(stage.inputs[5].frame_num, inputs[4]);
        assert_eq!(stage.inputs[5].input_key, flags[4]);
        // DeletedCallback/stage-end marker plus SaveReplay's extra marker.
        assert_eq!(stage.inputs[6], ReplayDataInput::default());
        assert_eq!(stage.inputs[7], ReplayDataInput::default());

        let mut replayed = Vec::new();
        while let Some(inp) = play.next_playback_input() {
            replayed.push(inp);
        }
        let mut expected = vec![0];
        expected.extend_from_slice(&inputs);
        expected.extend_from_slice(&[0, 0]);
        assert_eq!(replayed, expected);
    }

    #[test]
    fn replay_fps_samples_and_slowdown_round_trip() {
        let mut rec = ReplayController::new();
        rec.begin_recording(Difficulty::Normal, ShotType::ReimuA, Th07Config::default());
        rec.begin_stage_recording(1, &GameState::default(), 7);
        rec.record_frame_with_clock(0, 0, 59, false);
        for _ in 1..30 {
            rec.record_frame_with_clock(0, 0, 59, false);
        }
        rec.record_frame_with_clock(1, 0, 40, true);
        rec.set_slowdown_from_frame_counts(30.0, 60.0); // ratio 0.5 -> 100%
        let bytes = rec.export_recorded_bytes(0).expect("replay bytes");

        let bundle = parse_replay(&bytes).expect("parse replay");
        assert_eq!(bundle.data.slowdown_rate, 100.0);
        assert!((bundle.data.slowdown_rate2 - 101.12).abs() < 0.001);
        assert_eq!(bundle.stages[0].as_ref().expect("stage").fps, [59, 0x80 | 40]);

        let mut play = ReplayController::new();
        play.load_for_playback(&bytes).expect("load");
        let mut samples = Vec::new();
        while let Some((_, sample)) = play.next_playback_frame() {
            if let Some(sample) = sample {
                samples.push(sample);
            }
        }
        assert_eq!(samples, [(59, false), (40, true)]);
    }

    #[test]
    fn playback_restores_previous_stage_score_for_later_stages() {
        let mut rec = ReplayController::new();
        rec.begin_recording(Difficulty::Normal, ShotType::ReimuA, Th07Config::default());
        let mut stage1 = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        stage1.score = 12_340;
        rec.begin_stage_recording(1, &stage1, 1);
        rec.record_frame(0, 0, 60.0);
        rec.commit_active_recording(19_880_050);

        let stage2 = GameState::new(Difficulty::Normal, ShotType::ReimuA, 2, false);
        rec.begin_stage_recording(2, &stage2, 2);
        rec.record_frame(0, 0, 60.0);
        let bytes = rec.export_recorded_bytes(73_327_850).expect("replay bytes");

        let mut play = ReplayController::new();
        play.load_for_playback(&bytes).expect("load replay");
        let mut state = GameState::default();
        play.apply_stage_playback_snapshot(2, &mut state)
            .expect("stage 2 snapshot");
        assert_eq!(state.score, 19_880_050);
        assert_eq!(state.gui_score, 1_988_005);
    }
}
