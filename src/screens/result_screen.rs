//! `ResultScreen` from-game / practice flow translated from
//! `some100/th07/src/th07/ResultScreen.cpp`:
//! name entry alphabet grid, final stats confirmation, replay save prompt,
//! 15-slot replay selection/overwrite/name entry, and the 60-frame exit.
//! The full title-menu score browser (`Init`/`DifficultySelect`/score/spellcard
//! pages) remains in the `MainMenu` Result page for now.

use crate::anm::draw_solid_rect;
use crate::core::button;
use crate::game::{Difficulty, GameState, ShotType};
use crate::replay::parse_replay;
use crate::screens::score_file::{current_mmdd, RESULT_ALPHABET, ScoreData};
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
        scores: &ScoreData,
    ) {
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
        if let Ok(mut anm) = crate::anm::global_anm().lock() {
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
            RESULT_STATE_ENTER_NAME => {
                if self.frame_timer == 0 && !self.score_entry_inserted {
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
                }
                if self.frame_timer >= 30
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
        if let Ok(anm) = crate::anm::global_anm().lock() {
            drew = anm.draw_full_texture("result.jpg", 0, 0xffff_ffff);
        }
        if !drew {
            draw_solid_rect(0.0, 0.0, 640.0, 480.0, 0xff18_0d24, false);
        }
    }

    fn draw_score_table(&self, scores: &ScoreData) {
        use crate::ui::ascii_manager::{draw_text, draw_text_shadow};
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
        if let Ok(anm) = crate::anm::global_anm().lock() {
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
                entry.score,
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
        use crate::ui::ascii_manager::draw_text;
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
        use crate::screens::score_file::DIFFICULTY_NAME_TABLE;
        use crate::ui::ascii_manager::draw_text;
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
            format!("Score        {:9}", game.score),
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
        use crate::ui::ascii_manager::draw_text;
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

    pub fn draw(&self, game: &GameState, scores: &ScoreData) {
        Self::draw_background();
        if matches!(
            self.state,
            RESULT_STATE_ENTER_NAME
                | RESULT_STATE_FINAL_STATS_SHOW
                | RESULT_STATE_FINAL_STATS_WAIT
        ) {
            self.draw_score_table(scores);
        }
        if self.state == RESULT_STATE_ENTER_NAME {
            use crate::ui::ascii_manager::draw_text;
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
    use crate::game::{Difficulty, GameState, ShotType};

    fn no_input(rs: &mut ResultScreen, game: &mut GameState, scores: &mut ScoreData) -> ResultScreenAction {
        rs.update(0, 0, game, scores, false)
    }

    #[test]
    fn result_screen_name_entry_and_replay_save_flow_match_result_screen_cpp() {
        let mut rs = ResultScreen::new();
        let mut scores = ScoreData::default();
        let mut game = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        game.score = 1_500_000;
        rs.begin_from_game(false, &game, &scores);
        assert_eq!(rs.state, RESULT_STATE_ENTER_NAME);

        // Frame 0 inserts the HSCR entry and prepares the alphabet cursor.
        assert_eq!(no_input(&mut rs, &mut game, &mut scores), ResultScreenAction::None);
        assert_eq!(rs.frame_timer, 1);
        assert_eq!(rs.cursor, 0);
        assert_eq!(rs.selected_char, 0);
        assert_eq!(scores.total_runs, 1);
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
        rs.begin_from_game(true, &practice, &scores);
        assert_eq!(rs.state, RESULT_STATE_REPLAY_SAVE_PROMPT);
        assert_eq!(rs.replay_name, rs.cur_name);
    }
}
