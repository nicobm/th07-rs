//! `Cirno-Labs/th07/src/resultscreen.cpp` / `resultscreen.h`:
//! name entry alphabet grid, final stats confirmation, replay save prompt,
//! 15-slot replay selection/overwrite/name entry, the 60-frame exit,
//! title-menu score browser states, and the byte-exact `score.dat` (`TH7K`)
//! reader/writer (`HSCR`/`CATK`/`CLRD`/`PSCR`/`PLST`).

use std::path::Path;

use crate::spriteengine::draw_solid_rect;
use crate::core::button;
use crate::gamemanager::{Difficulty, GameState, ShotType};
use crate::lzss;
use crate::replay::parse_replay;
use crate::sound::{global_sound, sfx};

pub const RESULT_STATE_INIT: i32 = 0;
pub const RESULT_STATE_DIFFICULTY_SELECT: i32 = 1;
pub const RESULT_STATE_EXITING: i32 = 2;
pub const RESULT_STATE_SCORE_EASY: i32 = 3;
pub const RESULT_STATE_SCORE_NORMAL: i32 = 4;
pub const RESULT_STATE_SCORE_HARD: i32 = 5;
pub const RESULT_STATE_SCORE_LUNATIC: i32 = 6;
pub const RESULT_STATE_SCORE_EXTRA: i32 = 7;
pub const RESULT_STATE_SCORE_PHANTASM: i32 = 8;
pub const RESULT_STATE_SPELLCARD_LIST: i32 = 9;
pub const RESULT_STATE_ENTER_NAME: i32 = 10;
pub const RESULT_STATE_REPLAY_SAVE_PROMPT: i32 = 11;
pub const RESULT_STATE_REPLAY_CANNOT_SAVE: i32 = 12;
pub const RESULT_STATE_REPLAY_SELECT_SAVE_SLOT: i32 = 13;
pub const RESULT_STATE_REPLAY_SAVING: i32 = 14;
pub const RESULT_STATE_REPLAY_OVERWRITE: i32 = 15;
pub const RESULT_STATE_FINAL_STATS_SHOW: i32 = 16;
pub const RESULT_STATE_FINAL_STATS_WAIT: i32 = 17;
pub const RESULT_STATE_PRACTICE_END: i32 = 18;
pub const RESULT_STATE_INIT_PARSE_ONLY: i32 = 19;
pub const RESULT_STATE_OVERALL_STATS_INIT: i32 = 20;
pub const RESULT_STATE_OVERALL_STATS_INPUT: i32 = 21;
pub const RESULT_STATE_OVERALL_STATS_EXIT: i32 = 22;

pub const REPLAY_SLOT_COUNT: usize = 15;
const CHARACTER_SHOT_LABELS: [&str; 6] = [
    "ReimuA ", "ReimuB ", "MarisaA", "MarisaB", "SakuyaA", "SakuyaB",
];

#[derive(Clone, Debug)]
pub struct ReplaySlotInfo {
    pub name: String,
    pub date: String,
    pub shot_type: u8,
    pub score: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResultScreenAction {
    None,
    ExitToMainMenu,
    SaveReplay { slot: usize, name: String, date: String },
}

pub struct ResultScreen {
    pub state: i32,
    pub frame_timer: i32,
    pub state_step: i32,
    pub cursor: i32,
    pub prev_cursor: i32,
    pub saved_cursor: i32,
    pub chosen_replay_idx: i32,
    pub selected_char: i32,
    pub spellcard_list_page: i32,
    pub prev_spellcard_list_page: i32,
    pub list_scroll_anim_state: i32,
    pub char_used: i32,
    pub last_spellcard_selected: i32,
    pub diff_played: i32,
    pub cheat_code_step: i32,
    pub is_clearing_replay_name: bool,
    pub replay_name: [u8; 8],
    pub cur_name: [u8; 8],
    pub spells_captured_per_shot: [i32; 7],
    pub replays: [Option<ReplaySlotInfo>; REPLAY_SLOT_COUNT],
    pub default_date: String,
    pub default_score: u64,
    pub slow_rate_percent: f32,
    pub score_entry_inserted: bool,
}

impl Default for ResultScreen {
    fn default() -> Self {
        Self::new()
    }
}

fn name_from_bytes(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end])
        .trim_end_matches(' ')
        .to_owned()
}

fn name_to_bytes(name: &str) -> [u8; 8] {
    let mut out = [b' '; 8];
    for (slot, b) in out.iter_mut().zip(name.as_bytes().iter().take(8)) {
        *slot = *b;
    }
    out
}

impl ResultScreen {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: RESULT_STATE_INIT,
            frame_timer: 0,
            state_step: 0,
            cursor: 1,
            prev_cursor: 0,
            saved_cursor: 0,
            chosen_replay_idx: 0,
            selected_char: 0,
            spellcard_list_page: 6,
            prev_spellcard_list_page: 6,
            list_scroll_anim_state: 0,
            char_used: 0,
            last_spellcard_selected: -1,
            diff_played: 0,
            cheat_code_step: 0,
            is_clearing_replay_name: false,
            replay_name: [b' '; 8],
            cur_name: [b' '; 8],
            spells_captured_per_shot: [0; 7],
            replays: std::array::from_fn(|_| None),
            default_date: String::new(),
            default_score: 0,
            slow_rate_percent: 100.0,
            score_entry_inserted: false,
        }
    }

    /// `ResultScreen::RegisterChain(1)` + `AddedCallback`: entry from gameplay
    /// (`ENTER_NAME` for a normal run, `REPLAY_SAVE_PROMPT` for practice).
    pub fn begin_from_game(
        &mut self,
        practice: bool,
        game: &GameState,
        scores: &mut ScoreData,
    ) {
        if practice {
            let stage_zero = (game.stage.max(1) - 1) as usize;
            // `ResultScreen::AddedCallback` only updates the best score here;
            // Pscr.playCount is incremented once by `GameManager::ParseScores`
            // when the practice run starts (`GameManager.cpp:456-467`).
            scores.record_practice_score(
                game.shot_type,
                stage_zero,
                game.difficulty,
                game.score,
            );
        }
        self.state = if practice {
            RESULT_STATE_REPLAY_SAVE_PROMPT
        } else {
            RESULT_STATE_ENTER_NAME
        };
        self.frame_timer = 0;
        self.state_step = 0;
        self.cursor = 1;
        self.prev_cursor = 0;
        self.saved_cursor = 0;
        self.chosen_replay_idx = 0;
        self.selected_char = 0;
        self.char_used = game.shot_type as i32;
        self.diff_played = game.difficulty as i32;
        self.is_clearing_replay_name = scores.has_player_name;
        self.cur_name = name_to_bytes(&scores.player_name);
        self.replay_name = if practice {
            self.cur_name
        } else {
            [b' '; 8]
        };
        self.default_date = current_mmdd();
        self.default_score = game.score;
        self.slow_rate_percent = 100.0;
        self.score_entry_inserted = false;
        self.replays = std::array::from_fn(|_| None);
        if let Ok(mut anm) = crate::spriteengine::global_anm().lock() {
            let _ = anm.load_image("result.jpg");
            let _ = anm.load_anm("result00.anm");
        }
    }

    /// `ResultScreen::RegisterChain(0)` from the title menu: fresh ResultScreen
    /// with the default cursor on Normal (`ResultScreen()` constructor cursor=1).
    pub fn begin_from_menu(&mut self, scores: &ScoreData) {
        self.state = RESULT_STATE_INIT;
        self.frame_timer = 0;
        self.state_step = 0;
        self.cursor = 1;
        self.prev_cursor = 0;
        self.saved_cursor = 0;
        self.chosen_replay_idx = 0;
        self.selected_char = 0;
        self.spellcard_list_page = 6;
        self.prev_spellcard_list_page = 6;
        self.list_scroll_anim_state = 0;
        self.char_used = -1;
        self.last_spellcard_selected = -1;
        self.diff_played = 0;
        self.cheat_code_step = 0;
        self.is_clearing_replay_name = scores.has_player_name;
        self.cur_name = name_to_bytes(&scores.player_name);
        self.replay_name = self.cur_name;
        let mut spells_captured_per_shot = [0i32; 7];
        for (i, slot) in spells_captured_per_shot.iter_mut().enumerate() {
            *slot = scores
                .spellcards
                .iter()
                .filter(|s| s.num_successes_per_shot[i] != 0)
                .count() as i32;
        }
        self.spells_captured_per_shot = spells_captured_per_shot;
        self.replays = std::array::from_fn(|_| None);
        self.default_date = current_mmdd();
        self.default_score = 0;
        self.slow_rate_percent = 100.0;
        self.score_entry_inserted = false;
        if let Ok(mut anm) = crate::spriteengine::global_anm().lock() {
            let _ = anm.load_image("result.jpg");
            let _ = anm.load_anm("result00.anm");
        }
    }

    fn play_sfx(idx: usize) {
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(idx);
        }
    }

    fn pressed(input: u16, prev_input: u16, mask: u16) -> bool {
        (input & mask) != 0 && (input & mask) != (prev_input & mask)
    }

    fn move_cursor(&mut self, max: i32, input: u16, prev_input: u16) -> i32 {
        if Self::pressed(input, prev_input, button::TH_BUTTON_UP) {
            self.cursor -= 1;
            if self.cursor < 0 {
                self.cursor += max;
            }
            Self::play_sfx(sfx::MOVE_MENU);
            return -1;
        }
        if Self::pressed(input, prev_input, button::TH_BUTTON_DOWN) {
            self.cursor += 1;
            if self.cursor >= max {
                self.cursor -= max;
            }
            Self::play_sfx(sfx::MOVE_MENU);
            return 1;
        }
        0
    }

    fn move_cursor2(&mut self, max: i32, input: u16, prev_input: u16) -> i32 {
        if Self::pressed(input, prev_input, button::TH_BUTTON_UP) {
            self.spellcard_list_page -= 1;
            if self.spellcard_list_page < 0 {
                self.spellcard_list_page += max;
            }
            Self::play_sfx(sfx::MOVE_MENU);
            return -1;
        }
        if Self::pressed(input, prev_input, button::TH_BUTTON_DOWN) {
            self.spellcard_list_page += 1;
            if self.spellcard_list_page >= max {
                self.spellcard_list_page -= max;
            }
            Self::play_sfx(sfx::MOVE_MENU);
            return 1;
        }
        0
    }

    fn handle_difficulty_select(
        &mut self,
        input: u16,
        prev_input: u16,
        scores: &ScoreData,
    ) {
        let delta = self.move_cursor(9, input, prev_input);
        if self.cursor == 5 && !scores.phantasm_unlocked {
            self.cursor += delta;
        }
        if self.cursor == 5 && !scores.phantasm_unlocked {
            // Defensive wrap if the cursor started at 5 while locked.
            self.cursor += if delta != 0 { delta } else { 1 };
        }
        if Self::pressed(input, prev_input, button::TH_BUTTON_RETURNMENU) {
            if self.cursor == 8 {
                self.finish_to_exit();
                return;
            }
            self.cursor = 8;
            Self::play_sfx(sfx::BACK);
        }
        if Self::pressed(input, prev_input, button::TH_BUTTON_SELECTMENU) {
            match self.cursor {
                0..=5 => {
                    self.diff_played = self.cursor;
                    self.state = self.cursor + 3;
                    self.state_step = self.state;
                    self.frame_timer = 0;
                    self.cursor = self.prev_cursor;
                    self.char_used = -1;
                    self.last_spellcard_selected = -1;
                }
                6 => {
                    self.diff_played = self.cursor;
                    self.state = RESULT_STATE_SPELLCARD_LIST;
                    self.state_step = self.state;
                    self.frame_timer = 0;
                    self.char_used = -1;
                    self.cursor = self.saved_cursor;
                    self.last_spellcard_selected = -1;
                }
                7 => {
                    self.diff_played = self.cursor;
                    self.state = RESULT_STATE_OVERALL_STATS_INIT;
                    self.state_step = self.state;
                    self.frame_timer = 0;
                    self.char_used = -1;
                }
                8 => {
                    self.finish_to_exit();
                }
                _ => {}
            }
        }
    }

    fn move_cursor_horizontally(
        &mut self,
        max: i32,
        input: u16,
        prev_input: u16,
    ) -> i32 {
        if Self::pressed(input, prev_input, button::TH_BUTTON_LEFT) {
            self.cursor -= 1;
            if self.cursor < 0 {
                self.cursor += max;
            }
            Self::play_sfx(sfx::MOVE_MENU);
            return -1;
        }
        if Self::pressed(input, prev_input, button::TH_BUTTON_RIGHT) {
            self.cursor += 1;
            if self.cursor >= max {
                self.cursor -= max;
            }
            Self::play_sfx(sfx::MOVE_MENU);
            return 1;
        }
        0
    }

    fn alphabet_char(index: i32) -> u8 {
        let idx = usize::try_from(index).unwrap_or(0);
        RESULT_ALPHABET.as_bytes().get(idx).copied().unwrap_or(b' ')
    }

    /// Shared alphabet-grid keyboard logic for `RESULT_STATE_ENTER_NAME` and
    /// `RESULT_STATE_REPLAY_SAVING` (`ResultScreen.cpp:1201-1297, 1531-1636`).
    /// Returns `Confirm` when char 95 is selected and submitted.
    fn handle_alphabet_input(
        &mut self,
        input: u16,
        prev_input: u16,
        target: AlphabetTarget,
    ) -> bool {
        let up = Self::pressed(input, prev_input, button::TH_BUTTON_UP);
        let down = Self::pressed(input, prev_input, button::TH_BUTTON_DOWN);
        let left = Self::pressed(input, prev_input, button::TH_BUTTON_LEFT);
        let right = Self::pressed(input, prev_input, button::TH_BUTTON_RIGHT);
        let select = Self::pressed(input, prev_input, button::TH_BUTTON_SELECTMENU);
        let return_menu = Self::pressed(input, prev_input, button::TH_BUTTON_RETURNMENU);
        let raw_menu = Self::pressed(input, prev_input, button::TH_BUTTON_MENU);

        if up {
            let mut guard = 0;
            loop {
                self.selected_char -= 16;
                if self.selected_char < 0 {
                    self.selected_char += 96;
                }
                guard += 1;
                if Self::alphabet_char(self.selected_char) != b' ' || guard > 96 {
                    break;
                }
            }
            Self::play_sfx(sfx::MOVE_MENU);
        }
        if down {
            let mut guard = 0;
            loop {
                self.selected_char += 16;
                if self.selected_char >= 96 {
                    self.selected_char -= 96;
                }
                guard += 1;
                if Self::alphabet_char(self.selected_char) != b' ' || guard > 96 {
                    break;
                }
            }
            Self::play_sfx(sfx::MOVE_MENU);
        }
        if left {
            let mut guard = 0;
            loop {
                self.selected_char -= 1;
                if self.selected_char.rem_euclid(16) == 15 {
                    self.selected_char += 16;
                }
                if self.selected_char < 0 {
                    self.selected_char = 15;
                }
                guard += 1;
                if Self::alphabet_char(self.selected_char) != b' ' || guard > 96 {
                    break;
                }
            }
            Self::play_sfx(sfx::MOVE_MENU);
        }
        if right {
            let mut guard = 0;
            loop {
                self.selected_char += 1;
                if self.selected_char.rem_euclid(16) == 0 {
                    self.selected_char -= 16;
                }
                guard += 1;
                if Self::alphabet_char(self.selected_char) != b' ' || guard > 96 {
                    break;
                }
            }
            Self::play_sfx(sfx::MOVE_MENU);
        }

        let mut confirmed = false;
        if select {
            let cursor = if self.cursor >= 8 { 7 } else { self.cursor.max(0) } as usize;
            if self.selected_char < 94 {
                let ch = Self::alphabet_char(self.selected_char);
                match target {
                    AlphabetTarget::ResultName => self.cur_name[cursor] = ch,
                    AlphabetTarget::ReplayName => self.replay_name[cursor] = ch,
                }
            } else if self.selected_char == 94 {
                match target {
                    AlphabetTarget::ResultName => self.cur_name[cursor] = b' ',
                    AlphabetTarget::ReplayName => self.replay_name[cursor] = b' ',
                }
            } else {
                confirmed = true;
            }
            if !confirmed {
                if self.cursor < 8 {
                    self.cursor += 1;
                    if self.cursor == 8 {
                        self.selected_char = 95;
                    }
                }
                Self::play_sfx(sfx::SELECT);
            }
        }
        if return_menu {
            let cursor2 = if self.cursor >= 8 { 7 } else { self.cursor.max(0) } as usize;
            if self.cursor > 0 {
                self.cursor -= 1;
                let cur = self.cursor.max(0) as usize;
                match target {
                    AlphabetTarget::ResultName => {
                        self.cur_name[cursor2] = b' ';
                        self.cur_name[cur.min(7)] = b' ';
                    }
                    AlphabetTarget::ReplayName => {
                        self.replay_name[cursor2] = b' ';
                        self.replay_name[cur.min(7)] = b' ';
                    }
                }
            }
            Self::play_sfx(sfx::BACK);
        }
        if raw_menu && matches!(target, AlphabetTarget::ResultName) {
            confirmed = true;
        }
        confirmed
    }

    fn finish_name_entry(&mut self, scores: &mut ScoreData) {
        Self::play_sfx(sfx::BACK);
        self.state = RESULT_STATE_FINAL_STATS_SHOW;
        self.frame_timer = 0;
        self.replay_name = self.cur_name;
        let name = name_from_bytes(&self.cur_name);
        scores.set_player_name(&name);
        scores.rename_player_score(&name);
    }

    fn scan_replay_slots(&mut self) {
        self.replays = std::array::from_fn(|_| None);
        let Some(dir) = crate::assets::resolve_path("replay") else {
            return;
        };
        for (i, slot) in self.replays.iter_mut().enumerate() {
            let path = dir.join(format!("th7_{:02}.rpy", i + 1));
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let Ok(bundle) = parse_replay(&bytes) else {
                continue;
            };
            let name_end = bundle
                .data
                .name
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(bundle.data.name.len());
            let name = String::from_utf8_lossy(&bundle.data.name[..name_end]).into_owned();
            let date_end = bundle
                .data
                .date
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(bundle.data.date.len());
            let date = String::from_utf8_lossy(&bundle.data.date[..date_end]).into_owned();
            *slot = Some(ReplaySlotInfo {
                name,
                date,
                shot_type: bundle.data.shot_type,
                score: bundle.data.score,
            });
        }
    }

    fn return_to_slot_select(&mut self) {
        Self::play_sfx(sfx::SELECT);
        self.state = RESULT_STATE_REPLAY_SELECT_SAVE_SLOT;
        self.frame_timer = 0;
        self.scan_replay_slots();
    }

    fn finish_to_exit(&mut self) {
        Self::play_sfx(sfx::BACK);
        self.frame_timer = 0;
        self.state = RESULT_STATE_EXITING;
    }

    fn replay_name_string(&self) -> String {
        name_from_bytes(&self.replay_name)
    }

    /// `ResultScreen::OnUpdate` for the from-game states. `slow_mode` maps the
    /// `IsSlowMode() || timingBad` replay-save suppression check.
    #[allow(clippy::too_many_arguments, clippy::collapsible_match)]
    pub fn update(
        &mut self,
        input: u16,
        prev_input: u16,
        game: &mut GameState,
        scores: &mut ScoreData,
        slow_mode: bool,
    ) -> ResultScreenAction {
        match self.state {
            RESULT_STATE_PRACTICE_END => {
                return ResultScreenAction::ExitToMainMenu;
            }
            RESULT_STATE_INIT_PARSE_ONLY => return ResultScreenAction::None,
            RESULT_STATE_INIT => {
                if self.frame_timer >= 20 {
                    self.state = RESULT_STATE_DIFFICULTY_SELECT;
                    self.frame_timer = 0;
                    // C++ falls through from INIT into DIFFICULTY_SELECT.
                    self.handle_difficulty_select(input, prev_input, scores);
                }
            }
            RESULT_STATE_DIFFICULTY_SELECT => {
                self.handle_difficulty_select(input, prev_input, scores);
            }
            state if (RESULT_STATE_SCORE_EASY..=RESULT_STATE_SCORE_PHANTASM)
                .contains(&state) =>
            {
                if self.char_used != self.cursor && self.frame_timer == 20 {
                    self.char_used = self.cursor;
                }
                if self.frame_timer >= 30 {
                    if self.move_cursor_horizontally(6, input, prev_input) != 0 {
                        self.frame_timer = 0;
                    }
                    if Self::pressed(input, prev_input, button::TH_BUTTON_RETURNMENU) {
                        Self::play_sfx(sfx::BACK);
                        self.state = RESULT_STATE_INIT;
                        self.frame_timer = 0;
                        self.prev_cursor = self.cursor;
                        self.cursor = self.diff_played;
                    }
                }
            }
            RESULT_STATE_SPELLCARD_LIST => {
                if (self.last_spellcard_selected != self.cursor
                    || self.prev_spellcard_list_page != self.spellcard_list_page)
                    && self.frame_timer == 20
                {
                    self.last_spellcard_selected = self.cursor;
                    self.prev_spellcard_list_page = self.spellcard_list_page;
                }
                if self.frame_timer >= 30 {
                    if self.move_cursor_horizontally(15, input, prev_input) != 0 {
                        self.frame_timer = 0;
                    } else if self.move_cursor2(7, input, prev_input) != 0 {
                        self.frame_timer = 0;
                        self.list_scroll_anim_state = 1;
                    }
                    if Self::pressed(input, prev_input, button::TH_BUTTON_RETURNMENU) {
                        Self::play_sfx(sfx::BACK);
                        self.state = RESULT_STATE_INIT;
                        self.frame_timer = 0;
                        self.saved_cursor = self.cursor;
                        self.cursor = self.diff_played;
                    }
                }
            }
            RESULT_STATE_OVERALL_STATS_INIT => {
                if self.frame_timer >= 40 {
                    self.state = RESULT_STATE_OVERALL_STATS_INPUT;
                }
            }
            RESULT_STATE_OVERALL_STATS_INPUT => {
                let any = button::TH_BUTTON_SHOOT
                    | button::TH_BUTTON_BOMB
                    | button::TH_BUTTON_MENU
                    | button::TH_BUTTON_ENTER;
                if Self::pressed(input, prev_input, any) {
                    self.state = RESULT_STATE_OVERALL_STATS_EXIT;
                    self.frame_timer = 0;
                }
            }
            RESULT_STATE_OVERALL_STATS_EXIT => {
                if self.frame_timer >= 20 {
                    self.state = RESULT_STATE_INIT;
                    self.frame_timer = 0;
                }
            }
            RESULT_STATE_ENTER_NAME => {
                // `ResultScreen::HandleResultKeyboard` (`ResultScreen.cpp:1138-1144`):
                // Slow Mode skips score entry/name input entirely.
                if slow_mode {
                    self.state = RESULT_STATE_FINAL_STATS_SHOW;
                    self.frame_timer = 0;
                } else if self.frame_timer == 0 && !self.score_entry_inserted {
                    self.score_entry_inserted = true;
                    self.char_used = game.shot_type as i32;
                    self.diff_played = game.difficulty as i32;
                    let name = name_from_bytes(&self.cur_name);
                    let rank = scores.insert_result_score(
                        game.score,
                        game.shot_type,
                        game.difficulty,
                        game.stage,
                        game.finished,
                        &name,
                        self.slow_rate_percent,
                        game.num_retries.min(127) as i8,
                    );
                    if rank >= 10 {
                        self.replay_name = self.cur_name;
                        let finished_name = name_from_bytes(&self.cur_name);
                        scores.set_player_name(&finished_name);
                        self.state = RESULT_STATE_FINAL_STATS_SHOW;
                        self.frame_timer = 0;
                        self.frame_timer += 1;
                        return ResultScreenAction::None;
                    }
                    self.cursor = 0;
                    if self.is_clearing_replay_name {
                        self.selected_char = 95;
                    } else {
                        self.selected_char = 0;
                        self.replay_name = [b' '; 8];
                    }
                } else if self.frame_timer >= 30
                    && self.handle_alphabet_input(input, prev_input, AlphabetTarget::ResultName)
                {
                    self.finish_name_entry(scores);
                }
            }
            RESULT_STATE_FINAL_STATS_SHOW => {
                if self.frame_timer >= 90
                    && Self::pressed(input, prev_input, button::TH_BUTTON_SELECTMENU)
                {
                    self.frame_timer = 0;
                    self.state = RESULT_STATE_FINAL_STATS_WAIT;
                }
            }
            RESULT_STATE_FINAL_STATS_WAIT => {
                if self.frame_timer >= 30 {
                    self.frame_timer = 59;
                    self.state = RESULT_STATE_REPLAY_SAVE_PROMPT;
                }
            }
            RESULT_STATE_REPLAY_SAVE_PROMPT => {
                if self.frame_timer == 60 {
                    let cannot_save = slow_mode || game.num_retries != 0;
                    if cannot_save {
                        self.state = RESULT_STATE_REPLAY_CANNOT_SAVE;
                    }
                    self.cursor = 0;
                }
                if self.frame_timer < 80 {
                    self.frame_timer += 1;
                    return ResultScreenAction::None;
                }
                self.move_cursor_horizontally(2, input, prev_input);
                let return_menu =
                    Self::pressed(input, prev_input, button::TH_BUTTON_RETURNMENU);
                let raw_menu = Self::pressed(input, prev_input, button::TH_BUTTON_MENU);
                let select = Self::pressed(input, prev_input, button::TH_BUTTON_SELECTMENU);
                if return_menu || raw_menu {
                    self.finish_to_exit();
                } else if select {
                    if self.cursor == 0 {
                        Self::play_sfx(sfx::SELECT);
                        self.state = RESULT_STATE_REPLAY_SELECT_SAVE_SLOT;
                        self.frame_timer = 0;
                        self.scan_replay_slots();
                        // Fallthrough into SELECT_SAVE_SLOT body (frame 0 < 20).
                        self.frame_timer += 1;
                        return ResultScreenAction::None;
                    }
                    self.finish_to_exit();
                }
            }
            RESULT_STATE_REPLAY_CANNOT_SAVE => {
                if self.frame_timer < 20 {
                    self.frame_timer += 1;
                    return ResultScreenAction::None;
                }
                if Self::pressed(input, prev_input, button::TH_BUTTON_SELECTMENU)
                    || Self::pressed(input, prev_input, button::TH_BUTTON_RETURNMENU)
                {
                    self.finish_to_exit();
                }
            }
            RESULT_STATE_REPLAY_SELECT_SAVE_SLOT => {
                if self.frame_timer < 20 {
                    self.frame_timer += 1;
                    return ResultScreenAction::None;
                }
                self.move_cursor(15, input, prev_input);
                self.chosen_replay_idx = self.cursor;
                if Self::pressed(input, prev_input, button::TH_BUTTON_SELECTMENU) {
                    Self::play_sfx(sfx::SELECT);
                    self.chosen_replay_idx = self.cursor;
                    self.frame_timer = 0;
                    self.default_date = current_mmdd();
                    self.default_score = game.score;
                    let exists = self
                        .replays
                        .get(self.cursor.max(0) as usize)
                        .is_some_and(Option::is_some);
                    self.state = if exists {
                        RESULT_STATE_REPLAY_OVERWRITE
                    } else {
                        RESULT_STATE_REPLAY_SAVING
                    };
                    self.cursor = 0;
                    self.selected_char = if self.is_clearing_replay_name {
                        95
                    } else {
                        0
                    };
                }
                if Self::pressed(input, prev_input, button::TH_BUTTON_RETURNMENU) {
                    Self::play_sfx(sfx::BACK);
                    self.state = RESULT_STATE_REPLAY_SAVE_PROMPT;
                    self.frame_timer = 0;
                }
            }
            RESULT_STATE_REPLAY_OVERWRITE => {
                if self.frame_timer < 20 {
                    self.frame_timer += 1;
                    return ResultScreenAction::None;
                }
                self.move_cursor_horizontally(2, input, prev_input);
                if Self::pressed(input, prev_input, button::TH_BUTTON_RETURNMENU)
                    || Self::pressed(input, prev_input, button::TH_BUTTON_MENU)
                {
                    self.return_to_slot_select();
                } else if Self::pressed(input, prev_input, button::TH_BUTTON_SELECTMENU) {
                    self.frame_timer = 0;
                    if self.cursor == 0 {
                        self.state = RESULT_STATE_REPLAY_SAVING;
                    } else {
                        self.return_to_slot_select();
                    }
                }
            }
            RESULT_STATE_REPLAY_SAVING => {
                if self.frame_timer < 30 {
                    self.frame_timer += 1;
                    return ResultScreenAction::None;
                }
                let confirmed =
                    self.handle_alphabet_input(input, prev_input, AlphabetTarget::ReplayName);
                if confirmed {
                    Self::play_sfx(sfx::SELECT);
                    let name = self.replay_name_string();
                    scores.set_player_name(&name);
                    self.state = RESULT_STATE_EXITING;
                    self.frame_timer = 0;
                    let action = ResultScreenAction::SaveReplay {
                        slot: self.chosen_replay_idx.max(0) as usize,
                        name,
                        date: self.default_date.clone(),
                    };
                    self.frame_timer += 1;
                    return action;
                }
                if Self::pressed(input, prev_input, button::TH_BUTTON_MENU) {
                    self.return_to_slot_select();
                }
            }
            RESULT_STATE_EXITING => {
                if self.frame_timer >= 60 {
                    return ResultScreenAction::ExitToMainMenu;
                }
            }
            _ => {}
        }
        self.frame_timer += 1;
        ResultScreenAction::None
    }

    fn draw_background() {
        let mut drew = false;
        if let Ok(anm) = crate::spriteengine::global_anm().lock() {
            drew = anm.draw_full_texture("result.jpg", 0, 0xffff_ffff);
        }
        if !drew {
            draw_solid_rect(0.0, 0.0, 640.0, 480.0, 0xff18_0d24, false);
        }
    }

    fn draw_score_table(&self, scores: &ScoreData) {
        use crate::ascii::{draw_text, draw_text_shadow};
        let diff = Difficulty::ALL
            .get(self.diff_played.max(0) as usize)
            .copied()
            .unwrap_or(Difficulty::Normal);
        let shot = ShotType::ALL
            .get(self.char_used.max(0) as usize)
            .copied()
            .unwrap_or(ShotType::ReimuA);
        let entries = scores.top_for(diff, shot);
        let mut drew_header = false;
        if let Ok(anm) = crate::spriteengine::global_anm().lock() {
            drew_header = anm.draw_entry_sprite(
                "result00.anm",
                0,
                self.diff_played.clamp(0, 5),
                320.0,
                34.0,
                1.0,
                1.0,
                0.0,
                0xffff_ffff,
                false,
            );
        }
        if !drew_header {
            draw_text_shadow(
                &format!(
                    "RESULT  {}  {}",
                    diff.name().to_ascii_uppercase(),
                    shot.label()
                ),
                190.0,
                24.0,
                2.0,
                0xffff_ccff,
            );
        }
        draw_text(
            " No  Name      Score(Stage)  Date   Retries",
            64.0,
            76.0,
            1.15,
            0xffe0_e0ef,
        );
        for (i, entry) in entries.iter().take(10).enumerate() {
            let y = 96.0 + i as f32 * 18.0;
            let editing = self.state == RESULT_STATE_ENTER_NAME && entry.is_player_score;
            let display_name = if editing {
                let mut chars: Vec<u8> = b"        ".to_vec();
                let cursor = self.cursor.clamp(0, 7) as usize;
                chars[cursor] = b'_';
                String::from_utf8_lossy(&chars).into_owned()
            } else {
                format!("{:<8}", entry.name)
            };
            let stage_label = if entry.stage <= 6 {
                format!("{}", entry.stage)
            } else if entry.stage == 7 || entry.stage == 8 {
                "1".to_owned()
            } else {
                "C".to_owned()
            };
            let line = format!(
                "{:2} {} {:9} {}  {:5}  {}",
                i + 1,
                display_name,
                entry.score / 10,
                stage_label,
                entry.date,
                entry.num_retries
            );
            let color = if entry.is_player_score {
                0xfff0_f0ff
            } else {
                0xffc0_c0ff
            };
            draw_text(&line, 64.0, y, 1.1, color);
        }
    }

    fn draw_alphabet_grid(&self) {
        use crate::ascii::draw_text;
        let selected = self.selected_char.clamp(0, 95) as usize;
        let mut py = 356.0f32;
        for row in 0..6usize {
            let mut px = 160.0f32;
            for col in 0..16usize {
                let idx = row * 16 + col;
                let (color, scale, offset_x, offset_y) = if selected == idx {
                    let anim = if self.frame_timer.rem_euclid(64) < 32 {
                        self.frame_timer.rem_euclid(32) as f32 * 0.8 / 32.0 + 1.2
                    } else {
                        2.0 - self.frame_timer.rem_euclid(32) as f32 * 0.8 / 32.0
                    };
                    (0xffff_ffc0, anim, -(anim - 1.0) * 8.0, -(anim - 1.0) * 8.0)
                } else {
                    (0xc0c0_c0c0, 1.0, 0.0, 0.0)
                };
                let glyph = if idx == 95 {
                    "OK".to_owned()
                } else if idx == 94 {
                    " ".to_owned()
                } else {
                    (RESULT_ALPHABET.as_bytes().get(idx).copied().unwrap_or(b' ') as char).to_string()
                };
                if glyph != " " {
                    let s = 1.55 * scale;
                    draw_text(&glyph, px + offset_x, py + offset_y, s, color);
                }
                px += 20.0;
            }
            py += 18.0;
        }
    }

    fn draw_final_stats(&self, game: &GameState) {
        use crate::ascii::draw_text;
        draw_solid_rect(64.0, 92.0, 512.0, 314.0, 0xdd14_0a22, false);
        draw_solid_rect(64.0, 92.0, 512.0, 2.0, 0xffff_ccff, false);
        let total_time = game.total_play_time.max(0) as f32;
        let clear_percent = if game.finished {
            1.0
        } else {
            let denom = if game.difficulty == Difficulty::Extra {
                80_000.0
            } else if game.difficulty == Difficulty::Phantasm {
                85_000.0
            } else {
                180_621.0
            };
            (total_time / denom).min(0.99)
        };
        let slow_percent = 100.0 - self.slow_rate_percent;
        let lines = [
            format!("Score        {:9}", game.score / 10),
            format!("Difficulty   {}", DIFFICULTY_NAME_TABLE[game.difficulty as usize]),
            format!("Clear         {:5.2}%", clear_percent * 100.0),
            format!("Retries      {:9}", game.num_retries),
            format!("Deaths       {:9}", game.deaths),
            format!("Bombs Used   {:9}", game.bombs_used),
            format!("Spellcards   {:9}", game.spell_cards_captured),
            format!("Slowdown     {:5.2}%", slow_percent),
            format!("Character    {}", CHARACTER_SHOT_LABELS.get(game.shot_type as usize).copied().unwrap_or("ReimuA ").trim()),
            format!("Stage        {}", game.stage_label()),
        ];
        for (i, line) in lines.iter().enumerate() {
            draw_text(line, 96.0, 118.0 + i as f32 * 24.0, 1.7, 0xfff0_f0ff);
        }
        if self.state == RESULT_STATE_FINAL_STATS_WAIT || self.frame_timer >= 90 {
            draw_text("Press Z / Enter", 96.0, 376.0, 1.5, 0xffff_ccff);
        }
    }

    fn draw_replay_overlay(&self, game: &GameState) {
        use crate::ascii::draw_text;
        if !(RESULT_STATE_REPLAY_SAVE_PROMPT..=RESULT_STATE_REPLAY_OVERWRITE)
            .contains(&self.state)
        {
            return;
        }
        draw_solid_rect(64.0, 20.0, 512.0, 430.0, 0xdd14_0a22, false);
        draw_solid_rect(64.0, 20.0, 512.0, 2.0, 0xffff_ccff, false);
        match self.state {
            RESULT_STATE_REPLAY_SAVE_PROMPT => {
                draw_text("SAVE REPLAY?", 250.0, 180.0, 2.2, 0xffff_ccff);
                let yes_color = if self.cursor == 0 {
                    0xffff_8080
                } else {
                    0xff80_8080
                };
                let no_color = if self.cursor == 0 {
                    0xff80_8080
                } else {
                    0xffff_8080
                };
                draw_text("YES", 250.0, 232.0, 2.0, yes_color);
                draw_text("NO", 360.0, 232.0, 2.0, no_color);
            }
            RESULT_STATE_REPLAY_CANNOT_SAVE => {
                draw_text("CANNOT SAVE REPLAY", 190.0, 200.0, 2.0, 0xffff_ccff);
                draw_text("Press Z / Enter", 240.0, 250.0, 1.6, 0xffdd_ccee);
            }
            RESULT_STATE_REPLAY_SELECT_SAVE_SLOT
            | RESULT_STATE_REPLAY_SAVING
            | RESULT_STATE_REPLAY_OVERWRITE => {
                draw_text("No. Name     Date    Player Score", 72.0, 36.0, 1.2, 0xffe0_e0ef);
                for i in 0..REPLAY_SLOT_COUNT {
                    let y = 58.0 + i as f32 * 20.0;
                    let color = if i as i32 == self.chosen_replay_idx {
                        0xffff_8080
                    } else {
                        0xff80_8080
                    };
                    let (name, date, shot, score) =
                        if self.state == RESULT_STATE_REPLAY_SAVING {
                            (
                                format!("{:8}", self.replay_name_string()),
                                self.default_date.clone(),
                                CHARACTER_SHOT_LABELS
                                    .get(self.char_used.max(0) as usize)
                                    .copied()
                                    .unwrap_or("ReimuA "),
                                self.default_score,
                            )
                        } else if let Some(Some(info)) = self.replays.get(i) {
                            (
                                format!("{:8}", info.name),
                                info.date.clone(),
                                CHARACTER_SHOT_LABELS
                                    .get(info.shot_type as usize)
                                    .copied()
                                    .unwrap_or("ReimuA "),
                                info.score.max(0) as u64,
                            )
                        } else {
                            (
                                "--------".to_owned(),
                                "--/--".to_owned(),
                                "-------",
                                0,
                            )
                        };
                    let line = format!(
                        "No.{:02} {} {} {} {:9}",
                        i + 1,
                        name,
                        date,
                        shot,
                        score
                    );
                    draw_text(&line, 72.0, y, 1.05, color);
                }
                if self.state == RESULT_STATE_REPLAY_SAVING {
                    draw_text(
                        &format!("NAME: {:8}", self.replay_name_string()),
                        72.0,
                        380.0,
                        1.5,
                        0xfff0_f0ff,
                    );
                    self.draw_alphabet_grid();
                } else if self.state == RESULT_STATE_REPLAY_OVERWRITE {
                    draw_text("OVERWRITE?", 250.0, 352.0, 2.0, 0xffff_ccff);
                    let yes_color = if self.cursor == 0 {
                        0xffff_8080
                    } else {
                        0xff80_8080
                    };
                    let no_color = if self.cursor == 0 {
                        0xff80_8080
                    } else {
                        0xffff_8080
                    };
                    draw_text("YES", 250.0, 392.0, 1.8, yes_color);
                    draw_text("NO", 360.0, 392.0, 1.8, no_color);
                }
                let _ = game;
            }
            _ => {}
        }
    }

    fn draw_difficulty_select(&self, scores: &ScoreData) {
        use crate::ascii::draw_text;
        let mut drew_header = false;
        if let Ok(anm) = crate::spriteengine::global_anm().lock() {
            drew_header = anm.draw_entry_sprite(
                "result00.anm",
                0,
                self.cursor.clamp(0, 5),
                320.0,
                42.0,
                1.0,
                1.0,
                0.0,
                0xffff_ffff,
                false,
            );
        }
        if !drew_header {
            draw_text("RESULT", 270.0, 30.0, 2.4, 0xffff_ccff);
        }
        let items = [
            "Easy",
            "Normal",
            "Hard",
            "Lunatic",
            "Extra",
            "Phantasm",
            "Spell Card List",
            "Overall Statistics",
            "Return",
        ];
        let mut visible_row = 0usize;
        for (idx, label) in items.iter().enumerate() {
            if idx == 5 && !scores.phantasm_unlocked {
                continue;
            }
            let selected = self.cursor == idx as i32;
            let color = if selected {
                0xffff_ffff
            } else {
                0xb0ff_ffff
            };
            let y = 112.0 + visible_row as f32 * 32.0;
            draw_text(label, 232.0, y, 2.0, color);
            if selected {
                draw_text(">", 208.0, y, 2.0, 0xffff_8080);
            }
            visible_row += 1;
        }
    }

    fn draw_spellcard_list(&self, scores: &ScoreData) {
        use crate::ascii::draw_text;
        let page = self.prev_spellcard_list_page.clamp(0, 6) as usize;
        let group = self.last_spellcard_selected.max(0) as usize;
        let page_label = CHARACTER_SHOT_LABELS
            .get(page)
            .copied()
            .unwrap_or("Total   ");
        draw_text("SPELL CARD LIST", 220.0, 26.0, 2.2, 0xffff_ccff);
        draw_text(
            &format!(
                "{}  {}/{}",
                page_label,
                self.spells_captured_per_shot
                    .get(page)
                    .copied()
                    .unwrap_or(0),
                141
            ),
            250.0,
            60.0,
            1.5,
            0xffe0_e0ef,
        );
        for i in 0..10usize {
            let spell_idx = group * 10 + i;
            if spell_idx >= 141 {
                break;
            }
            let y = 92.0 + i as f32 * 28.0;
            let stat = scores
                .spellcards
                .iter()
                .find(|s| s.id as usize == spell_idx);
            let (name, ratio, color) = if let Some(stat) = stat {
                let attempts = stat.num_attempts_per_shot[page];
                let successes = stat.num_successes_per_shot[page];
                let color = if attempts == 0 {
                    0xc0c0_c0ff
                } else if successes == 0 {
                    0xffc0_a0a0
                } else {
                    0xfff0_f0ff
                };
                (
                    if stat.name.is_empty() {
                        "---".to_owned()
                    } else {
                        stat.name.clone()
                    },
                    if attempts == 0 {
                        "---/---".to_owned()
                    } else {
                        format!("{successes:3}/{attempts:3}")
                    },
                    color,
                )
            } else {
                (
                    "---".to_owned(),
                    "---/---".to_owned(),
                    0xc0c0_c0ff,
                )
            };
            draw_text(
                &format!("No.{:02}  {:28} {}", spell_idx + 1, name, ratio),
                70.0,
                y,
                1.25,
                color,
            );
        }
        draw_text(
            "LEFT/RIGHT: GROUP   UP/DOWN: SHOT TYPE   K/X/ESC: BACK",
            74.0,
            430.0,
            1.1,
            0xffdd_ccee,
        );
    }

    fn draw_overall_stats(&self, scores: &ScoreData) {
        use crate::ascii::draw_text;
        draw_text("OVERALL STATISTICS", 190.0, 22.0, 2.2, 0xffff_ccff);
        let lines = [
            format!(
                "Total startup time  {:3}h {:02}m {:02}s",
                scores.total_hours, scores.total_minutes, scores.total_seconds
            ),
            format!(
                "Total play time     {:3}h {:02}m {:02}s",
                scores.game_hours, scores.game_minutes, scores.game_seconds
            ),
            "Play count          Easy  Normal  Hard  Lunatic Extra Phantasm Total".to_owned(),
        ];
        let mut y = 68.0f32;
        for line in &lines {
            draw_text(line, 64.0, y, 1.35, 0xfff0_f0ff);
            y += 22.0;
        }
        for (shot_idx, label) in CHARACTER_SHOT_LABELS.iter().enumerate() {
            let mut line = format!("{:8}", label.trim());
            for counts in scores.play_data.iter().take(6) {
                line.push_str(&format!(
                    " {:6}",
                    counts.play_count_per_shot_type[shot_idx]
                ));
            }
            line.push_str(&format!(
                " {:6}",
                scores.play_data[6].play_count_per_shot_type[shot_idx]
            ));
            draw_text(&line, 64.0, y, 1.15, 0xffe0_e0ef);
            y += 20.0;
        }
        let mut totals = "Total   ".to_owned();
        for counts in scores.play_data.iter().take(6) {
            totals.push_str(&format!(" {:6}", counts.play_count));
        }
        totals.push_str(&format!(" {:6}", scores.play_data[6].play_count));
        draw_text(&totals, 64.0, y, 1.15, 0xfff0_f0ff);
        y += 28.0;
        let total = &scores.play_data[6];
        for (label, value) in [
            ("No-continue clears", total.no_continue_clear_count),
            ("Continues", total.continue_count),
            ("Practice runs", total.practice_count),
            ("Retries", total.retry_count),
        ] {
            draw_text(
                &format!("{:20} {:9}", label, value),
                64.0,
                y,
                1.25,
                0xffe8_e0ff,
            );
            y += 20.0;
        }
        draw_text("Press Z / Enter to return", 190.0, 430.0, 1.4, 0xffff_ccff);
    }

    pub fn draw(&self, game: &GameState, scores: &ScoreData) {
        Self::draw_background();
        if self.state == RESULT_STATE_INIT || self.state == RESULT_STATE_DIFFICULTY_SELECT {
            self.draw_difficulty_select(scores);
        }
        if self.state == RESULT_STATE_SPELLCARD_LIST {
            self.draw_spellcard_list(scores);
        }
        if (RESULT_STATE_OVERALL_STATS_INIT..=RESULT_STATE_OVERALL_STATS_EXIT)
            .contains(&self.state)
        {
            self.draw_overall_stats(scores);
        }
        if matches!(
            self.state,
            RESULT_STATE_ENTER_NAME
                | RESULT_STATE_FINAL_STATS_SHOW
                | RESULT_STATE_FINAL_STATS_WAIT
        ) || (RESULT_STATE_SCORE_EASY..=RESULT_STATE_SCORE_PHANTASM).contains(&self.state)
        {
            self.draw_score_table(scores);
            if (RESULT_STATE_SCORE_EASY..=RESULT_STATE_SCORE_PHANTASM).contains(&self.state) {
                use crate::ascii::draw_text;
                let shot = ShotType::ALL
                    .get(self.char_used.max(0) as usize)
                    .copied()
                    .unwrap_or(ShotType::ReimuA);
                draw_text(
                    &format!("LEFT/RIGHT: {}    K/X/ESC: BACK", shot.label()),
                    130.0,
                    438.0,
                    1.35,
                    0xffdd_ccee,
                );
            }
        }
        if self.state == RESULT_STATE_ENTER_NAME {
            use crate::ascii::draw_text;
            let mut chars: Vec<u8> = b"        ".to_vec();
            let cursor = self.cursor.clamp(0, 7) as usize;
            for (slot, b) in chars.iter_mut().zip(self.cur_name.iter()) {
                *slot = *b;
            }
            chars[cursor] = b'_';
            let name = String::from_utf8_lossy(&chars).into_owned();
            draw_text(
                &format!("NAME: {}", name),
                160.0,
                326.0,
                1.6,
                0xfff0_f0ff,
            );
            self.draw_alphabet_grid();
        }
        if matches!(
            self.state,
            RESULT_STATE_FINAL_STATS_SHOW | RESULT_STATE_FINAL_STATS_WAIT
        ) {
            self.draw_final_stats(game);
        }
        self.draw_replay_overlay(game);
    }
}

enum AlphabetTarget {
    ResultName,
    ReplayName,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamemanager::{Difficulty, GameState, ShotType};

    fn no_input(rs: &mut ResultScreen, game: &mut GameState, scores: &mut ScoreData) -> ResultScreenAction {
        rs.update(0, 0, game, scores, false)
    }

    #[test]
    fn result_screen_name_entry_and_replay_save_flow_match_result_screen_cpp() {
        let mut rs = ResultScreen::new();
        let mut scores = ScoreData::default();
        let mut game = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        game.score = 1_500_000;
        rs.begin_from_game(false, &game, &mut scores);
        assert_eq!(rs.state, RESULT_STATE_ENTER_NAME);

        // Frame 0 inserts the HSCR entry and prepares the alphabet cursor.
        assert_eq!(no_input(&mut rs, &mut game, &mut scores), ResultScreenAction::None);
        assert_eq!(rs.frame_timer, 1);
        assert_eq!(rs.cursor, 0);
        assert_eq!(rs.selected_char, 0);
        let top = scores.top_for(Difficulty::Normal, ShotType::ReimuA);
        assert_eq!(top[0].score, 1_500_000);
        assert!(top[0].is_player_score);
        assert_eq!(top[0].stage, 1);

        // Input is ignored for the first 30 frames.
        for _ in 0..29 {
            no_input(&mut rs, &mut game, &mut scores);
        }
        assert_eq!(rs.frame_timer, 30);
        rs.update(
            button::TH_BUTTON_SHOOT,
            0,
            &mut game,
            &mut scores,
            false,
        );
        assert_eq!(&rs.cur_name, b"A       ");
        assert_eq!(rs.cursor, 1);
        no_input(&mut rs, &mut game, &mut scores);

        // Selecting char 95 (OK) submits the name and advances to final stats.
        rs.selected_char = 95;
        rs.update(
            button::TH_BUTTON_SHOOT,
            0,
            &mut game,
            &mut scores,
            false,
        );
        assert_eq!(rs.state, RESULT_STATE_FINAL_STATS_SHOW);
        assert_eq!(rs.frame_timer, 1);
        assert_eq!(scores.player_name, "A");
        assert!(scores.has_player_name);
        assert_eq!(
            scores.top_for(Difficulty::Normal, ShotType::ReimuA)[0].name,
            "A       ",
            "entered name is applied to the inserted high-score entry"
        );
        assert_eq!(&rs.replay_name, b"A       ");

        for _ in 0..89 {
            no_input(&mut rs, &mut game, &mut scores);
        }
        assert_eq!(rs.frame_timer, 90);
        rs.update(
            button::TH_BUTTON_SHOOT,
            0,
            &mut game,
            &mut scores,
            false,
        );
        assert_eq!(rs.state, RESULT_STATE_FINAL_STATS_WAIT);
        no_input(&mut rs, &mut game, &mut scores);
        for _ in 0..29 {
            no_input(&mut rs, &mut game, &mut scores);
        }
        assert_eq!(rs.state, RESULT_STATE_REPLAY_SAVE_PROMPT);
        assert_eq!(rs.frame_timer, 60);
        for _ in 0..20 {
            no_input(&mut rs, &mut game, &mut scores);
        }
        assert_eq!(rs.frame_timer, 80);
        assert_eq!(rs.cursor, 0);
        rs.update(
            button::TH_BUTTON_SHOOT,
            0,
            &mut game,
            &mut scores,
            false,
        );
        assert_eq!(rs.state, RESULT_STATE_REPLAY_SELECT_SAVE_SLOT);
        assert_eq!(rs.frame_timer, 1);

        for _ in 0..19 {
            no_input(&mut rs, &mut game, &mut scores);
        }
        assert_eq!(rs.frame_timer, 20);
        rs.update(
            button::TH_BUTTON_SHOOT,
            0,
            &mut game,
            &mut scores,
            false,
        );
        assert_eq!(rs.state, RESULT_STATE_REPLAY_SAVING);
        assert_eq!(rs.frame_timer, 1);
        assert_eq!(rs.cursor, 0);
        assert_eq!(rs.selected_char, 0);

        for _ in 0..29 {
            no_input(&mut rs, &mut game, &mut scores);
        }
        assert_eq!(rs.frame_timer, 30);
        rs.selected_char = 95;
        let action = rs.update(
            button::TH_BUTTON_SHOOT,
            0,
            &mut game,
            &mut scores,
            false,
        );
        assert_eq!(
            action,
            ResultScreenAction::SaveReplay {
                slot: 0,
                name: "A".to_owned(),
                date: rs.default_date.clone(),
            }
        );
        assert_eq!(rs.state, RESULT_STATE_EXITING);
        assert_eq!(rs.frame_timer, 1);
        for _ in 0..59 {
            assert_eq!(
                no_input(&mut rs, &mut game, &mut scores),
                ResultScreenAction::None
            );
        }
        assert_eq!(
            no_input(&mut rs, &mut game, &mut scores),
            ResultScreenAction::ExitToMainMenu
        );
    }

    #[test]
    fn result_screen_cannot_save_when_continues_or_slow_mode_used() {
        let mut rs = ResultScreen::new();
        let mut scores = ScoreData::default();
        let mut game = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        game.num_retries = 1;
        rs.state = RESULT_STATE_REPLAY_SAVE_PROMPT;
        rs.frame_timer = 60;
        rs.cursor = 1;
        assert_eq!(
            rs.update(0, 0, &mut game, &mut scores, false),
            ResultScreenAction::None
        );
        assert_eq!(rs.state, RESULT_STATE_REPLAY_CANNOT_SAVE);
        assert_eq!(rs.cursor, 0);
        assert_eq!(rs.frame_timer, 61);
        for _ in 0..19 {
            no_input(&mut rs, &mut game, &mut scores);
        }
        assert_eq!(rs.frame_timer, 80);
        rs.frame_timer = 20; // already past the 20-frame guard
        rs.update(
            button::TH_BUTTON_SHOOT,
            0,
            &mut game,
            &mut scores,
            false,
        );
        assert_eq!(rs.state, RESULT_STATE_EXITING);
        assert_eq!(rs.frame_timer, 1);

        // Practice starts directly on REPLAY_SAVE_PROMPT.
        let mut rs = ResultScreen::new();
        let practice = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, true);
        let mut practice_scores = scores.clone();
        let pidx = ScoreData::practice_index(ShotType::ReimuA, 0, Difficulty::Normal)
            .expect("practice index");
        practice_scores.increment_practice_play_count(
            ShotType::ReimuA,
            0,
            Difficulty::Normal,
        );
        rs.begin_from_game(true, &practice, &mut practice_scores);
        assert_eq!(
            practice_scores.practice_scores[pidx].play_count, 1,
            "result screen must not add a second practice play count"
        );
        assert_eq!(rs.state, RESULT_STATE_REPLAY_SAVE_PROMPT);
        assert_eq!(rs.replay_name, rs.cur_name);
    }

    #[test]
    fn slow_mode_skips_result_name_entry_and_score_insertion() {
        let mut rs = ResultScreen::new();
        let mut scores = ScoreData::default();
        let mut game = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        game.score = 50_000_000;
        rs.begin_from_game(false, &game, &mut scores);
        assert_eq!(rs.state, RESULT_STATE_ENTER_NAME);
        assert_eq!(
            no_input_slow(&mut rs, &mut game, &mut scores),
            ResultScreenAction::None
        );
        assert_eq!(rs.state, RESULT_STATE_FINAL_STATS_SHOW);
        assert_eq!(rs.frame_timer, 1);
        assert!(
            !scores
                .top_for(Difficulty::Normal, ShotType::ReimuA)
                .iter()
                .any(|e| e.is_player_score),
            "Slow Mode must not insert the run's score"
        );
    }

    fn no_input_slow(
        rs: &mut ResultScreen,
        game: &mut GameState,
        scores: &mut ScoreData,
    ) -> ResultScreenAction {
        rs.update(0, 0, game, scores, true)
    }

    #[test]
    fn result_menu_difficulty_select_score_page_and_exit_flow() {
        let mut rs = ResultScreen::new();
        let scores = ScoreData::default();
        let mut game = GameState::default();
        rs.begin_from_menu(&scores);
        assert_eq!(rs.state, RESULT_STATE_INIT);
        assert_eq!(rs.cursor, 1);
        assert_eq!(rs.char_used, -1);

        for _ in 0..21 {
            no_input(&mut rs, &mut game, &mut ScoreData::default());
        }
        assert_eq!(rs.state, RESULT_STATE_DIFFICULTY_SELECT);
        assert_eq!(rs.frame_timer, 1);

        // Move Normal -> Hard -> Normal and enter the Normal score page.
        let mut scores_mut = scores.clone();
        rs.update(button::TH_BUTTON_DOWN, 0, &mut game, &mut scores_mut, false);
        assert_eq!(rs.cursor, 2);
        rs.update(button::TH_BUTTON_UP, 0, &mut game, &mut scores_mut, false);
        assert_eq!(rs.cursor, 1);
        rs.update(button::TH_BUTTON_SHOOT, 0, &mut game, &mut scores_mut, false);
        assert_eq!(rs.state, RESULT_STATE_SCORE_NORMAL);
        assert_eq!(rs.diff_played, 1);
        assert_eq!(rs.cursor, 0);
        assert_eq!(rs.char_used, -1);

        // Character/shot selection updates at frame 20, then horizontal wrap.
        for _ in 0..20 {
            no_input(&mut rs, &mut game, &mut scores_mut);
        }
        assert_eq!(rs.char_used, 0);
        rs.frame_timer = 30;
        rs.update(button::TH_BUTTON_LEFT, 0, &mut game, &mut scores_mut, false);
        assert_eq!(rs.cursor, 5);
        assert_eq!(rs.frame_timer, 1);
        rs.frame_timer = 30;
        rs.update(button::TH_BUTTON_RIGHT, 0, &mut game, &mut scores_mut, false);
        assert_eq!(rs.cursor, 0);

        // Return to difficulty select remembering the char cursor.
        rs.frame_timer = 30;
        rs.cursor = 3;
        rs.update(button::TH_BUTTON_MENU, 0, &mut game, &mut scores_mut, false);
        assert_eq!(rs.state, RESULT_STATE_INIT);
        assert_eq!(rs.frame_timer, 1);
        assert_eq!(rs.prev_cursor, 3);
        assert_eq!(rs.cursor, 1);
    }

    #[test]
    fn result_menu_phantasm_lock_spellcard_list_and_overall_stats() {
        let mut rs = ResultScreen::new();
        let mut game = GameState::default();
        let mut scores = ScoreData {
            phantasm_unlocked: false,
            ..ScoreData::default()
        };
        rs.begin_from_menu(&scores);
        for _ in 0..21 {
            no_input(&mut rs, &mut game, &mut scores);
        }
        assert_eq!(rs.state, RESULT_STATE_DIFFICULTY_SELECT);
        // Down from Extra (4) skips locked Phantasm (5) to Spell Card List (6).
        rs.cursor = 4;
        rs.update(button::TH_BUTTON_DOWN, 0, &mut game, &mut scores, false);
        assert_eq!(rs.cursor, 6);

        // Spellcard list: horizontal group moves, vertical page wraps at 7.
        rs.state = RESULT_STATE_SPELLCARD_LIST;
        rs.frame_timer = 30;
        rs.cursor = 0;
        rs.spellcard_list_page = 6;
        rs.prev_spellcard_list_page = 6;
        rs.last_spellcard_selected = 0;
        rs.update(button::TH_BUTTON_RIGHT, 0, &mut game, &mut scores, false);
        assert_eq!(rs.cursor, 1);
        assert_eq!(rs.frame_timer, 1);
        rs.frame_timer = 30;
        rs.update(button::TH_BUTTON_DOWN, 0, &mut game, &mut scores, false);
        assert_eq!(rs.spellcard_list_page, 0);
        assert_eq!(rs.list_scroll_anim_state, 1);

        // Overall statistics init -> input -> exit -> init.
        rs.state = RESULT_STATE_OVERALL_STATS_INIT;
        rs.frame_timer = 40;
        no_input(&mut rs, &mut game, &mut scores);
        assert_eq!(rs.state, RESULT_STATE_OVERALL_STATS_INPUT);
        rs.update(button::TH_BUTTON_SHOOT, 0, &mut game, &mut scores, false);
        assert_eq!(rs.state, RESULT_STATE_OVERALL_STATS_EXIT);
        assert_eq!(rs.frame_timer, 1);
        for _ in 0..19 {
            no_input(&mut rs, &mut game, &mut scores);
        }
        no_input(&mut rs, &mut game, &mut scores);
        assert_eq!(rs.state, RESULT_STATE_INIT);
        assert_eq!(rs.frame_timer, 1);
    }

    #[test]
    fn result_menu_return_item_exits_after_60_frames() {
        let mut rs = ResultScreen::new();
        let mut game = GameState::default();
        let mut scores = ScoreData::default();
        rs.begin_from_menu(&scores);
        for _ in 0..21 {
            no_input(&mut rs, &mut game, &mut scores);
        }
        rs.cursor = 1;
        rs.update(button::TH_BUTTON_MENU, 0, &mut game, &mut scores, false);
        assert_eq!(rs.cursor, 8);
        rs.update(button::TH_BUTTON_SHOOT, 0, &mut game, &mut scores, false);
        assert_eq!(rs.state, RESULT_STATE_EXITING);
        assert_eq!(rs.frame_timer, 1);
        for _ in 0..59 {
            assert_eq!(
                no_input(&mut rs, &mut game, &mut scores),
                ResultScreenAction::None
            );
        }
        assert_eq!(
            no_input(&mut rs, &mut game, &mut scores),
            ResultScreenAction::ExitToMainMenu
        );
    }
}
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

    /// `GameManager::HasExtraOpen` (`gamemanager.cpp`): shot type cleared one
    /// of Easy..Lunatic with no continues.
    #[must_use]
    pub fn has_extra_open(&self, shot_type: usize) -> bool {
        self.has_reached_max_clears_any_difficulty(shot_type)
    }

    /// `GameManager::HasPhantasmOpen` (`gamemanager.cpp`): unlocks Phantasm
    /// for `shot_type` once 60 spell cards and Extra are cleared, then
    /// reports whether it is open.
    pub fn has_phantasm_open(&mut self, shot_type: usize) -> bool {
        let captured = self
            .spellcards
            .iter()
            .filter(|s| s.num_successes_per_shot[6] > 0)
            .count();
        if captured >= 60
            && let Some(clear) = self.clear_data.get_mut(shot_type)
            && clear.difficulty_cleared_with_retries[4] == 99
        {
            clear.difficulty_cleared_with_retries[5] = 99;
        }
        self.has_unlocked_phantasm(shot_type)
    }

    /// `GameManager::AnyShotHasExtraOpen` (`gamemanager.cpp`).
    #[must_use]
    pub fn any_shot_has_extra_open(&self) -> bool {
        (0..6).any(|shot| self.has_extra_open(shot))
    }

    /// `GameManager::IsPhantasmOpen` (`gamemanager.cpp`): unlocks Phantasm
    /// for every Extra-cleared shot when 60 cards are captured.
    pub fn is_phantasm_open(&mut self) -> bool {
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
        self.clear_data
            .iter()
            .any(|c| c.difficulty_cleared_with_retries[5] == 99)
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

    /// `ContinueMenu::OnUpdate` continue path (`AsciiManager.cpp:988-1005`):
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
mod score_file_tests {
    use super::*;

    #[test]
    fn phantasm_open_helpers_match_cirno_game_manager() {
        let mut sc = ScoreData::default();
        sc.clear_data[0].difficulty_cleared_with_retries[1] = 99;
        assert!(sc.has_extra_open(0));
        assert!(sc.any_shot_has_extra_open());
        assert!(!sc.is_phantasm_open());
        sc.clear_data[0].difficulty_cleared_with_retries[4] = 99;
        assert!(!sc.has_phantasm_open(0));
        for card in sc.spellcards.iter_mut().take(60) {
            card.num_successes_per_shot[6] = 1;
        }
        assert!(sc.has_phantasm_open(0));
        assert!(sc.is_phantasm_open());
    }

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
