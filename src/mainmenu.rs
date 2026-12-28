//! `Cirno-Labs/th07/src/mainmenu.cpp` / `mainmenu.h`: Title / MainMenu,
//! Difficulty Select, Character/Shot Select, Practice Select, Replay Browser,
//! Options and Key Config.

use crate::spriteengine::{draw_solid_rect, global_anm, AnmVm};
use crate::core::button;
use crate::gamemanager::{Difficulty, ShotType, MUSIC_ROOM_TRACKS};
use crate::replay::Th07Config;
use crate::musicscreen::TrackComment;
use crate::resultscreen::ScoreData;
use crate::sound::{global_sound, sfx};
use crate::ascii::{draw_text_centered, draw_text_shadow};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuPage {
    Title,
    DifficultySelect,
    ShotSelect,
    PracticeStageSelect,
    Replay,
    Result,
    MusicRoom,
    Options,
    KeyConfig,
}

#[derive(Clone, Debug)]
pub enum MenuAction {
    None,
    StartGame {
        difficulty: Difficulty,
        shot_type: ShotType,
        stage: i32,
        practice: bool,
    },
    PlayReplay(String),
    PlayDemo {
        index: u8,
        bytes: Vec<u8>,
    },
    OpenResult,
    SaveConfig,
    Quit,
}

pub struct MainMenu {
    pub page: MenuPage,
    pub cursor: usize,
    pub selected_difficulty: Difficulty,
    pub selected_shot: ShotType,
    pub practice_mode: bool,
    pub extra_mode: bool,
    pub default_difficulty: Difficulty,
    pub result_diff_idx: usize,
    pub music_cursor: usize,
    pub music_listing_offset: usize,
    pub music_selected_idx: usize,
    pub music_comments: Vec<TrackComment>,
    music_cmt_uploaded: Option<usize>,
    music_cmt_dims: Vec<(u32, u32)>,
    music_titles_uploaded: bool,
    music_title_dims: Vec<(u32, u32)>,
    pub replay_files: Vec<(String, String)>,
    /// Title screen ANM VMs (`MainMenu::vms`): `[0]` is the `title02.png`
    /// logo script (entry 0), `[1..=8]` are the `title01.anm` entry 1 scripts
    /// 0..7 for the eight menu items (`MainMenu.cpp:210-224, 2490-2507`).
    title_vms: Vec<AnmVm>,
    pub frame: i32,
    pub anm_loaded: bool,
    /// Idle frames on the title screen before the attract-mode demo starts
    /// (`MainMenu::demoFramesCount`, `MainMenu.cpp:278-306`).
    demo_frames_count: i32,
    /// Next `data/demo/demorpy{0,1,2}.rpy` index (`GameManager::demoIdx`
    /// starts at 2 and increments before loading, `GameManager.hpp:27`).
    demo_idx: u8,
    /// Pending primary-key action while waiting for the next key press in
    /// Options -> Key Config.
    key_capture_action: Option<usize>,
    /// `g_ButtonHeldFrames` / `g_RepeatButtons` from `unsorted437903.cpp`.
    button_held_frames: i32,
}

/// Key Config row order (`g_KeyConfigStrings`, `MainMenu.cpp:93-108`) mapped
/// to the platform primary-key action indices
/// (`DEFAULT_PRIMARY_KEYS`: shoot, bomb, focus, menu, up, down, left, right, skip).
const KEY_CONFIG_ACTION_ROWS: [usize; 9] = [0, 1, 2, 8, 3, 4, 5, 6, 7];
const KEY_CONFIG_LABELS: [&str; 12] = [
    "Shoot",
    "Bomb",
    "Focus",
    "Skip",
    "Menu",
    "Up",
    "Down",
    "Left",
    "Right",
    "Shot Slow",
    "Reset Defaults",
    "Exit",
];

fn primary_key_label(action: usize) -> String {
    #[cfg(feature = "platform")]
    {
        crate::platform::primary_key_label(action)
    }
    #[cfg(not(feature = "platform"))]
    {
        let _ = action;
        "N/A".to_owned()
    }
}

/// Exact `g_MainMenuStrings[8]` order (`MainMenu.cpp:131-140`).
const TITLE_ITEMS: &[&str] = &[
    "Start",
    "Extra Start",
    "Practice Start",
    "Replay",
    "Result",
    "Music Room",
    "Option",
    "Quit",
];

impl Default for MainMenu {
    fn default() -> Self {
        Self::new()
    }
}

/// `MainMenu::ShowButtonDigits` (`mainmenu.cpp`): the two sprite indices and
/// visibility for a two-digit pad button binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonDigits {
    pub visible: bool,
    pub first_sprite: i32,
    pub second_sprite: i32,
}

/// `MainMenu::ShowButtonDigits` (`mainmenu.cpp`): negative values hide both
/// digit sprites; otherwise sprite indices advance by `value / 10 * 2` and
/// `value % 10 * 2`.
#[must_use]
pub fn show_button_digits(first_base: i32, second_base: i32, value: i16) -> ButtonDigits {
    if value < 0 {
        ButtonDigits {
            visible: false,
            first_sprite: first_base,
            second_sprite: second_base,
        }
    } else {
        let v = i32::from(value);
        ButtonDigits {
            visible: true,
            first_sprite: first_base + (v / 10) * 2,
            second_sprite: second_base + (v % 10) * 2,
        }
    }
}

/// `MainMenu::ReassignButton` (`mainmenu.cpp`): replaces every controller
/// mapping entry equal to `button` with `replacement`.
pub fn reassign_button(mapping: &mut [i16; 9], button: i16, replacement: i16) {
    for entry in mapping {
        if *entry == button {
            *entry = replacement;
        }
    }
}

impl MainMenu {
    #[must_use]
    pub fn new() -> Self {
        Self {
            page: MenuPage::Title,
            cursor: 0,
            selected_difficulty: Difficulty::Normal,
            selected_shot: ShotType::ReimuA,
            practice_mode: false,
            extra_mode: false,
            default_difficulty: Difficulty::Normal,
            result_diff_idx: 1,
            music_cursor: 0,
            music_listing_offset: 0,
            music_selected_idx: 0,
            music_comments: Vec::new(),
            music_cmt_uploaded: None,
            music_cmt_dims: Vec::new(),
            music_titles_uploaded: false,
            music_title_dims: Vec::new(),
            replay_files: Vec::new(),
            title_vms: Vec::new(),
            frame: 0,
            anm_loaded: false,
            demo_frames_count: 0,
            demo_idx: 2,
            key_capture_action: None,
            button_held_frames: 0,
        }
    }

    fn key_capture_active(&self) -> bool {
        self.key_capture_action.is_some()
    }

    pub fn enter(&mut self) {
        self.page = MenuPage::Title;
        self.extra_mode = false;
        self.frame = 0;
        self.demo_frames_count = 0;
        if !self.anm_loaded {
            if let Ok(mut anm) = global_anm().lock() {
                let _ = anm.load_anm("ascii.anm");
                let _ = anm.load_image("title00.jpg");
                let _ = anm.load_image("select00.jpg");
                let _ = anm.load_image("music.jpg");
                let _ = anm.load_image("result.jpg");
                let _ = anm.load_anm("title01.anm");
                let _ = anm.load_anm("music00.anm");
                let _ = anm.load_anm("result00.anm");
            }
            if let Ok(raw) = crate::assets::read_game_file("musiccmt.txt") {
                self.music_comments = crate::musicscreen::parse_music_comments(&raw);
                self.music_cmt_uploaded = None;
                self.music_titles_uploaded = false;
                self.music_title_dims.clear();
            }
            self.anm_loaded = true;
        }
        self.init_title_vms();
        self.scan_replays();
        if let Ok(mut snd) = global_sound().lock() {
            snd.play_bgm_by_name("th07_01.wav");
        }
    }

    /// Enters the Result page directly after `SUPERVISOR_STATE_RESULTSCREEN_FROM_GAME`.
    pub fn enter_result_for(&mut self, difficulty: Difficulty) {
        self.enter();
        self.page = MenuPage::Result;
        self.result_diff_idx = (difficulty as usize).min(5);
        self.cursor = 0;
    }

    fn init_title_vms(&mut self) {
        let mut vms = Vec::with_capacity(1 + TITLE_ITEMS.len());
        if let Ok(anm) = global_anm().lock()
            && let Some(title_anm) = anm.get("title01.anm") {
                let logo_base = title_anm.entries.first().map_or(0, |e| e.script_offset);
                let item_base = title_anm.entries.get(1).map_or(0, |e| e.script_offset);
                // `ExecuteVmsAnms` + `ExecuteScripts` + `SetInterruptActiveVms`.
                vms.push(AnmVm::with_script("title01.anm", logo_base));
                if title_anm.entries.get(1).is_some() {
                    for i in 0..TITLE_ITEMS.len() as u32 {
                        vms.push(AnmVm::with_script("title01.anm", item_base + i));
                    }
                }
                anm.execute_scripts(&mut vms);
                anm.set_interrupt_active_vms(&mut vms, 2);
            }
        self.title_vms = vms;
    }

    fn scan_replays(&mut self) {
        self.replay_files.clear();
        if let Some(dir) = crate::assets::resolve_path("replay")
            && let Ok(rd) = std::fs::read_dir(&dir) {
                for entry in rd.flatten() {
                    let path = entry.path();
                    if let Some(name) = entry.file_name().to_str()
                        && name.to_ascii_lowercase().ends_with(".rpy") {
                            let info = crate::replay::ReplayController::summarize_file(&path)
                                .unwrap_or_else(|| "T7RP replay".to_owned());
                            self.replay_files.push((name.to_owned(), info));
                        }
                }
            }
        self.replay_files.sort_by(|a, b| a.0.cmp(&b.0));
    }

    pub fn update(
        &mut self,
        input: u16,
        prev_input: u16,
        scores: &ScoreData,
        default_difficulty: Difficulty,
        config: &mut Th07Config,
    ) -> MenuAction {
        self.frame += 1;
        self.default_difficulty = default_difficulty;
        let pressed = |bit: u16| (input & bit) != 0 && (prev_input & bit) == 0;
        // `App::OnUpdate`: `g_RepeatButtons` is set every 8 frames while a
        // button has been held for at least 30 frames.
        let repeat_frame = if input == prev_input {
            let mut repeat = false;
            if self.button_held_frames >= 30 {
                if self.button_held_frames % 8 == 0 {
                    repeat = true;
                }
                if self.button_held_frames >= 38 {
                    self.button_held_frames = 30;
                }
            }
            self.button_held_frames += 1;
            repeat
        } else {
            self.button_held_frames = 0;
            false
        };
        let pressed_or_held = |bit: u16| {
            pressed(bit) || ((input & bit) != 0 && repeat_frame)
        };
        let confirm = pressed(button::TH_BUTTON_SHOOT) || pressed(button::TH_BUTTON_ENTER);
        let cancel = pressed(button::TH_BUTTON_BOMB) || pressed(button::TH_BUTTON_MENU);
        let up = pressed_or_held(button::TH_BUTTON_UP);
        let down = pressed_or_held(button::TH_BUTTON_DOWN);
        let left = pressed_or_held(button::TH_BUTTON_LEFT);
        let right = pressed_or_held(button::TH_BUTTON_RIGHT);

        match self.page {
            MenuPage::Title => {
                if up {
                    self.cursor = (self.cursor + TITLE_ITEMS.len() - 1) % TITLE_ITEMS.len();
                    if self.cursor == 1 && !scores.extra_unlocked {
                        self.cursor = (self.cursor + TITLE_ITEMS.len() - 1) % TITLE_ITEMS.len();
                    }
                    self.play_sfx(sfx::MOVE_MENU);
                } else if down {
                    self.cursor = (self.cursor + 1) % TITLE_ITEMS.len();
                    if self.cursor == 1 && !scores.extra_unlocked {
                        self.cursor = (self.cursor + 1) % TITLE_ITEMS.len();
                    }
                    self.play_sfx(sfx::MOVE_MENU);
                } else if confirm {
                    self.play_sfx(sfx::SELECT);
                    match self.cursor {
                        0 => {
                            self.practice_mode = false;
                            self.extra_mode = false;
                            self.page = MenuPage::DifficultySelect;
                            let d = default_difficulty as usize;
                            self.cursor = if d >= 4 { 2 } else { d };
                        }
                        1 => {
                            if scores.extra_unlocked {
                                self.practice_mode = false;
                                self.extra_mode = true;
                                self.page = MenuPage::DifficultySelect;
                                self.cursor = if scores.phantasm_unlocked
                                    && default_difficulty == Difficulty::Phantasm
                                {
                                    1
                                } else {
                                    0
                                };
                            }
                        }
                        2 => {
                            self.practice_mode = true;
                            self.extra_mode = false;
                            self.page = MenuPage::DifficultySelect;
                            let d = default_difficulty as usize;
                            self.cursor = if d >= 4 { 2 } else { d };
                        }
                        3 => {
                            self.scan_replays();
                            self.page = MenuPage::Replay;
                            self.cursor = 0;
                        }
                        4 => {
                            return MenuAction::OpenResult;
                        }
                        5 => {
                            self.page = MenuPage::MusicRoom;
                            self.music_cursor = 0;
                            self.music_listing_offset = 0;
                            self.music_selected_idx = 0;
                            self.music_cmt_uploaded = None;
                            self.sync_music_comment_textures();
                        }
                        6 => {
                            self.page = MenuPage::Options;
                            self.cursor = 0;
                        }
                        7 => return MenuAction::Quit,
                        _ => {}
                    }
                }
                if self.page == MenuPage::Title {
                    // `MainMenu::OnUpdatePreInput` (`MainMenu.cpp:278-306`):
                    // after 900 idle frames, cycle through the three demo
                    // replays stored in `Th07.dat` and hand off to gameplay.
                    self.demo_frames_count += 1;
                    if input != 0 {
                        self.demo_frames_count = 0;
                    }
                    if self.demo_frames_count > 900 {
                        self.demo_idx = (self.demo_idx + 1) % 3;
                        let path = format!("data/demo/demorpy{}.rpy", self.demo_idx);
                        let demo = crate::assets::read_game_file(&path).ok().and_then(|bytes| {
                            let valid = crate::replay::parse_replay(&bytes)
                                .is_ok_and(|bundle| bundle.stages.iter().any(Option::is_some));
                            valid.then_some(bytes)
                        });
                        if let Some(bytes) = demo {
                            return MenuAction::PlayDemo {
                                index: self.demo_idx,
                                bytes,
                            };
                        }
                        self.demo_frames_count = 0;
                    }
                }
            }
            MenuPage::DifficultySelect => {
                let option_count = if self.extra_mode {
                    if scores.phantasm_unlocked { 2 } else { 1 }
                } else {
                    4
                };
                if up {
                    self.cursor = (self.cursor + option_count - 1) % option_count;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if down {
                    self.cursor = (self.cursor + 1) % option_count;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if cancel {
                    let default_idx = if self.extra_mode {
                        self.cursor.min(1) + 4
                    } else {
                        self.cursor.min(3)
                    };
                    config.default_difficulty = default_idx as u8;
                    self.default_difficulty = Difficulty::ALL[default_idx];
                    self.play_sfx(sfx::BACK);
                    self.page = MenuPage::Title;
                    self.demo_frames_count = 0;
                    self.cursor = if self.extra_mode { 1 } else { 0 };
                    self.extra_mode = false;
                } else if confirm {
                    self.play_sfx(sfx::SELECT);
                    self.selected_difficulty = if self.extra_mode {
                        if self.cursor == 0 {
                            Difficulty::Extra
                        } else {
                            Difficulty::Phantasm
                        }
                    } else {
                        Difficulty::ALL[self.cursor.min(3)]
                    };
                    config.default_difficulty = self.selected_difficulty as u8;
                    self.default_difficulty = self.selected_difficulty;
                    self.extra_mode = false;
                    self.page = MenuPage::ShotSelect;
                    self.cursor = 0;
                }
            }
            MenuPage::ShotSelect => {
                let shot_allowed = |idx: usize| -> bool {
                    if idx >= 6 {
                        return false;
                    }
                    match self.selected_difficulty {
                        Difficulty::Extra => scores.has_reached_max_clears_any_difficulty(idx),
                        Difficulty::Phantasm => scores.has_unlocked_phantasm(idx),
                        _ => true,
                    }
                };
                if !shot_allowed(self.cursor) {
                    let mut guard = 0;
                    while !shot_allowed(self.cursor) && guard < 6 {
                        self.cursor = (self.cursor + 1) % 6;
                        guard += 1;
                    }
                }
                if left || right {
                    let dir: isize = if right { 1 } else { -1 };
                    let sub = self.cursor % 2;
                    let mut char_idx = (self.cursor / 2) as isize;
                    let mut guard = 0;
                    loop {
                        char_idx = (char_idx + dir).rem_euclid(3);
                        let a = (char_idx as usize) * 2;
                        let b = a + 1;
                        let candidate = if shot_allowed(a + sub) {
                            a + sub
                        } else if shot_allowed(a + (1 - sub)) {
                            a + (1 - sub)
                        } else if shot_allowed(a) {
                            a
                        } else if shot_allowed(b) {
                            b
                        } else {
                            guard += 1;
                            if guard >= 3 {
                                break;
                            }
                            continue;
                        };
                        self.cursor = candidate;
                        break;
                    }
                    self.play_sfx(sfx::MOVE_MENU);
                } else if up || down {
                    let dir: isize = if down { 1 } else { -1 };
                    let mut guard = 0;
                    loop {
                        self.cursor = ((self.cursor as isize + dir).rem_euclid(6)) as usize;
                        guard += 1;
                        if shot_allowed(self.cursor) || guard >= 6 {
                            break;
                        }
                    }
                    self.play_sfx(sfx::MOVE_MENU);
                } else if cancel {
                    self.play_sfx(sfx::BACK);
                    self.page = if matches!(
                        self.selected_difficulty,
                        Difficulty::Extra | Difficulty::Phantasm
                    ) {
                        if scores.phantasm_unlocked && scores.extra_unlocked {
                            self.extra_mode = true;
                            MenuPage::DifficultySelect
                        } else {
                            MenuPage::Title
                        }
                    } else {
                        MenuPage::DifficultySelect
                    };
                    if self.page == MenuPage::Title {
                        self.demo_frames_count = 0;
                    }
                    self.cursor = 0;
                } else if confirm {
                    if !shot_allowed(self.cursor) {
                        return MenuAction::None;
                    }
                    self.play_sfx(sfx::SELECT);
                    self.selected_shot = ShotType::ALL[self.cursor];
                    if self.practice_mode {
                        self.page = MenuPage::PracticeStageSelect;
                        self.cursor = 0;
                    } else {
                        let stage = match self.selected_difficulty {
                            Difficulty::Extra => 7,
                            Difficulty::Phantasm => 8,
                            _ => 1,
                        };
                        return MenuAction::StartGame {
                            difficulty: self.selected_difficulty,
                            shot_type: self.selected_shot,
                            stage,
                            practice: false,
                        };
                    }
                }
            }
            MenuPage::PracticeStageSelect => {
                let diff_idx = (self.selected_difficulty as usize).min(3);
                let cleared = scores
                    .clear_data
                    .get(self.selected_shot as usize)
                    .map_or(1, |c| c.difficulty_cleared_without_retries[diff_idx]);
                let allowed_stages = if cleared < 1 {
                    1
                } else if cleared >= 99 {
                    6
                } else {
                    usize::from(cleared).min(6)
                };
                if self.cursor >= allowed_stages {
                    self.cursor = 0;
                }
                if up {
                    self.cursor = (self.cursor + allowed_stages - 1) % allowed_stages;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if down {
                    self.cursor = (self.cursor + 1) % allowed_stages;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if cancel {
                    self.play_sfx(sfx::BACK);
                    self.page = MenuPage::ShotSelect;
                    self.cursor = self.selected_shot as usize;
                } else if confirm {
                    self.play_sfx(sfx::SELECT);
                    return MenuAction::StartGame {
                        difficulty: self.selected_difficulty,
                        shot_type: self.selected_shot,
                        stage: (self.cursor + 1) as i32,
                        practice: true,
                    };
                }
            }
            MenuPage::Replay => {
                if !self.replay_files.is_empty() {
                    let len = self.replay_files.len();
                    if up {
                        self.cursor = (self.cursor + len - 1) % len;
                        self.play_sfx(sfx::MOVE_MENU);
                    } else if down {
                        self.cursor = (self.cursor + 1) % len;
                        self.play_sfx(sfx::MOVE_MENU);
                    } else if confirm
                        && let Some((file, _)) = self.replay_files.get(self.cursor) {
                            self.play_sfx(sfx::SELECT);
                            return MenuAction::PlayReplay(file.clone());
                        }
                }
                if cancel {
                    self.play_sfx(sfx::BACK);
                    self.page = MenuPage::Title;
                    self.demo_frames_count = 0;
                    self.cursor = 3;
                }
            }
            MenuPage::Result => {
                if left {
                    self.result_diff_idx = (self.result_diff_idx + 5) % 6;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if right {
                    self.result_diff_idx = (self.result_diff_idx + 1) % 6;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if cancel {
                    self.play_sfx(sfx::BACK);
                    self.page = MenuPage::Title;
                    self.demo_frames_count = 0;
                    self.cursor = 4;
                }
            }
            MenuPage::MusicRoom => {
                let len = if self.music_comments.is_empty() {
                    MUSIC_ROOM_TRACKS.len()
                } else {
                    self.music_comments.len()
                };
                let len = len.max(1);
                if up {
                    if self.music_cursor == 0 {
                        self.music_cursor = len - 1;
                        self.music_listing_offset = len.saturating_sub(10);
                    } else {
                        self.music_cursor -= 1;
                        if self.music_listing_offset > self.music_cursor {
                            self.music_listing_offset = self.music_cursor;
                        }
                    }
                    self.play_sfx(sfx::MOVE_MENU);
                } else if down {
                    self.music_cursor += 1;
                    if self.music_cursor >= len {
                        self.music_cursor = 0;
                        self.music_listing_offset = 0;
                    } else if self.music_cursor >= self.music_listing_offset + 10 {
                        self.music_listing_offset = self.music_cursor - 9;
                    }
                    self.play_sfx(sfx::MOVE_MENU);
                } else if confirm {
                    self.play_sfx(sfx::SELECT);
                    self.music_selected_idx = self.music_cursor.min(len - 1);
                    let file = self
                        .music_comments
                        .get(self.music_selected_idx)
                        .map(|c| c.path.clone())
                        .unwrap_or_else(|| {
                            MUSIC_ROOM_TRACKS[self.music_selected_idx % MUSIC_ROOM_TRACKS.len()]
                                .0
                                .to_owned()
                        });
                    if let Some(path) = file.strip_prefix("bgm/") {
                        if let Ok(mut snd) = global_sound().lock() {
                            let _ = snd.load_bgm(path);
                        }
                    } else if let Ok(mut snd) = global_sound().lock() {
                        snd.play_bgm_by_name(&file);
                    }
                    self.sync_music_comment_textures();
                } else if cancel {
                    self.play_sfx(sfx::BACK);
                    self.page = MenuPage::Title;
                    self.demo_frames_count = 0;
                    self.cursor = 5;
                }
            }
            MenuPage::Options => {
                const OPTION_COUNT: usize = 9;
                let mut changed = false;
                if up {
                    self.cursor = (self.cursor + OPTION_COUNT - 1) % OPTION_COUNT;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if down {
                    self.cursor = (self.cursor + 1) % OPTION_COUNT;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if left || right {
                    let step_right = right;
                    match self.cursor {
                        0 => {
                            let v = config.life_count.min(4);
                            config.life_count = if step_right {
                                if v >= 4 { 0 } else { v + 1 }
                            } else if v == 0 {
                                4
                            } else {
                                v - 1
                            };
                            changed = true;
                        }
                        1 => {
                            config.color_mode_16bit =
                                1 - config.color_mode_16bit.min(1);
                            changed = true;
                        }
                        2 => {
                            let mode = config.music_mode.min(2);
                            config.music_mode = if step_right {
                                if mode >= 2 { 0 } else { mode + 1 }
                            } else if mode == 0 {
                                2
                            } else {
                                mode - 1
                            };
                            Self::apply_music_mode(config);
                            changed = true;
                        }
                        3 => {
                            config.play_sounds = 1 - config.play_sounds.min(1);
                            if let Ok(mut snd) = global_sound().lock() {
                                snd.sfx_enabled = config.play_sounds != 0;
                            }
                            changed = true;
                        }
                        4 => {
                            Self::toggle_windowed(config);
                            changed = true;
                        }
                        5 => {
                            config.slow_mode = 1 - config.slow_mode.min(1);
                            changed = true;
                        }
                        _ => {}
                    }
                    if changed {
                        self.play_sfx(sfx::MOVE_MENU);
                    }
                } else if confirm {
                    match self.cursor {
                        6 => {
                            config.life_count = 2;
                            config.bomb_count = 3;
                            config.music_mode = 1;
                            config.play_sounds = 1;
                            config.slow_mode = 0;
                            Self::apply_music_mode(config);
                            if let Ok(mut snd) = global_sound().lock() {
                                snd.sfx_enabled = true;
                            }
                            self.play_sfx(sfx::SELECT);
                            changed = true;
                        }
                        7 => {
                            self.play_sfx(sfx::SELECT);
                            self.page = MenuPage::KeyConfig;
                            self.cursor = 0;
                            self.key_capture_action = None;
                        }
                        8 => {
                            self.play_sfx(sfx::BACK);
                            self.page = MenuPage::Title;
                            self.demo_frames_count = 0;
                            self.cursor = 6;
                            return MenuAction::SaveConfig;
                        }
                        _ => {}
                    }
                } else if cancel {
                    if self.cursor == 8 {
                        self.play_sfx(sfx::BACK);
                        self.page = MenuPage::Title;
                        self.demo_frames_count = 0;
                        self.cursor = 6;
                        return MenuAction::SaveConfig;
                    }
                    self.cursor = 8;
                    self.play_sfx(sfx::BACK);
                }
                if changed {
                    return MenuAction::SaveConfig;
                }
            }
            MenuPage::KeyConfig => {
                const KEY_CONFIG_COUNT: usize = 12;
                let mut changed = false;
                let capturing = self.key_capture_active();
                if capturing {
                    #[cfg(feature = "platform")]
                    if let Some(code) = crate::platform::poll_captured_key()
                        && let Some(action) = self.key_capture_action.take()
                    {
                        crate::platform::set_primary_key(action, code);
                        self.play_sfx(sfx::SELECT);
                    }
                } else if up {
                    self.cursor =
                        (self.cursor + KEY_CONFIG_COUNT - 1) % KEY_CONFIG_COUNT;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if down {
                    self.cursor = (self.cursor + 1) % KEY_CONFIG_COUNT;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if left || right {
                    if self.cursor == 9 {
                        config.shot_slow = 1 - config.shot_slow.min(1);
                        self.play_sfx(sfx::MOVE_MENU);
                        changed = true;
                    }
                } else if confirm {
                    match self.cursor {
                        0..=8 => {
                            #[cfg(feature = "platform")]
                            {
                                let action = KEY_CONFIG_ACTION_ROWS[self.cursor];
                                self.key_capture_action = Some(action);
                                crate::platform::begin_key_capture();
                            }
                            #[cfg(not(feature = "platform"))]
                            {
                                let _ = self.cursor;
                            }
                        }
                        10 => {
                            #[cfg(feature = "platform")]
                            crate::platform::reset_default_keys();
                            config.shot_slow = 1;
                            self.play_sfx(sfx::SELECT);
                            changed = true;
                        }
                        11 => {
                            self.exit_key_config();
                            return MenuAction::SaveConfig;
                        }
                        _ => {}
                    }
                } else if cancel {
                    self.exit_key_config();
                    return MenuAction::SaveConfig;
                }
                if changed {
                    return MenuAction::SaveConfig;
                }
            }
        }
        // `MainMenu::OnUpdate` runs `ExecuteScripts(vms, vmCount)` every frame
        // after the state logic (`MainMenu.cpp:179`).
        if self.page == MenuPage::Title
            && let Ok(anm) = global_anm().lock() {
                for vm in &mut self.title_vms {
                    vm.tick(&anm);
                }
            }
        MenuAction::None
    }

    fn play_sfx(&self, idx: usize) {
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(idx);
        }
    }

    /// Applies the `musicMode` / `playSounds` fields from `config` to the live
    /// sound player, restarting the title BGM when music is enabled
    /// (`MainMenu::OnUpdateOptionsMenu` `musicMode` handlers).
    fn apply_music_mode(config: &Th07Config) {
        if let Ok(mut snd) = global_sound().lock() {
            snd.set_music_mode(config.music_mode);
            snd.sfx_enabled = config.play_sounds != 0;
            if snd.bgm_enabled {
                snd.play_bgm_by_name("th07_01.wav");
            } else {
                snd.stop_bgm();
            }
        }
    }

    /// Toggles the Linux window between fullscreen and windowed mode and keeps
    /// `cfg.windowed` in sync (`Options` Window Mode row).
    fn toggle_windowed(config: &mut Th07Config) {
        #[cfg(feature = "platform")]
        {
            let next_fullscreen = !crate::platform::is_fullscreen();
            crate::platform::set_fullscreen(next_fullscreen);
            config.windowed = u8::from(!crate::platform::is_fullscreen());
        }
        #[cfg(not(feature = "platform"))]
        {
            config.windowed = 1 - config.windowed.min(1);
        }
    }

    /// Returns from Options -> Key Config to the Options menu, canceling any
    /// in-progress key capture (`MainMenu::OnUpdateKeyConfig` Exit row).
    fn exit_key_config(&mut self) {
        #[cfg(feature = "platform")]
        crate::platform::cancel_key_capture();
        self.key_capture_action = None;
        self.play_sfx(sfx::BACK);
        self.page = MenuPage::Options;
        self.cursor = 7;
    }

    /// English fallback title without the `NN. ` prefix baked into the list.
    fn music_track_fallback_title(idx: usize) -> String {
        let fallback = MUSIC_ROOM_TRACKS.get(idx).map_or("", |(_, title)| *title);
        fallback
            .split_once(". ")
            .filter(|(prefix, _)| prefix.chars().all(|c| c.is_ascii_digit()))
            .map_or(fallback, |(_, name)| name)
            .to_owned()
    }

    /// Track title without the `NN. ` prefix baked into the fallback list.
    fn music_track_title(&self, idx: usize) -> String {
        if let Some(cmt) = self.music_comments.get(idx)
            && !cmt.title.trim().is_empty()
        {
            return cmt.title.clone();
        }
        Self::music_track_fallback_title(idx)
    }

    /// Rasterizes the Japanese track titles with the CJK font, matching the
    /// original `DrawVmTextFmt` on `titleSprites` (the ASCII bitmap font used
    /// by `draw_text_shadow` cannot render `musiccmt.txt` titles).
    fn sync_music_title_textures(&mut self) {
        if self.music_titles_uploaded {
            return;
        }
        self.music_title_dims.clear();
        let track_count = if self.music_comments.is_empty() {
            MUSIC_ROOM_TRACKS.len()
        } else {
            self.music_comments.len()
        };
        let mut all_ok = true;
        for idx in 0..track_count {
            let display = format!("{:2}. {}", idx + 1, self.music_track_title(idx));
            if let Some((w, h, rgba)) =
                crate::gdisurface::rasterize_line_rgba(&display, 13.0, 0xffff_ffff, 496)
            {
                if let Ok(mut anm) = global_anm().lock() {
                    anm.upload_dynamic_rgba(&format!("__music_title_{idx}"), w, h, rgba);
                }
                self.music_title_dims.push((w, h));
            } else {
                all_ok = false;
                self.music_title_dims.push((0, 0));
            }
        }
        self.music_titles_uploaded = all_ok;
    }

    fn sync_music_comment_textures(&mut self) {
        self.sync_music_title_textures();
        if self.music_cmt_uploaded == Some(self.music_selected_idx) {
            return;
        }
        self.music_cmt_uploaded = Some(self.music_selected_idx);
        self.music_cmt_dims.clear();
        let Some(cmt) = self.music_comments.get(self.music_selected_idx) else {
            return;
        };
        // The original descriptionSprites show only the eight comment lines;
        // the title is a separate title sprite.
        for (i, line) in cmt.lines.iter().take(crate::musicscreen::COMMENT_SPRITE_COUNT).enumerate() {
            // `UpdateList`: empty rows clear the sprite's visible flag instead
            // of rendering text, keeping the row slot (comment[0] is empty).
            if line.is_empty() {
                self.music_cmt_dims.push((0, 0));
            } else if let Some((w, h, rgba)) =
                crate::gdisurface::rasterize_line_rgba(line, 13.0, 0xffee_e6ff, 496)
            {
                if let Ok(mut anm) = global_anm().lock() {
                    anm.upload_dynamic_rgba(&format!("__music_cmt_{i}"), w, h, rgba);
                }
                self.music_cmt_dims.push((w, h));
            } else {
                self.music_cmt_dims.push((0, 0));
            }
        }
    }

    pub fn draw(&self, scores: &ScoreData, config: &Th07Config) {
        draw_solid_rect(0.0, 0.0, 640.0, 480.0, 0xff1c_0e28, false);
        let use_select_bg = self.page != MenuPage::Title;
        let mut drew_logo = false;
        let mut drew_select_bg = false;
        if let Ok(anm) = global_anm().lock() {
            let page_bg = match self.page {
                MenuPage::MusicRoom => Some("music.jpg"),
                MenuPage::Result => Some("result.jpg"),
                _ => None,
            };
            if let Some(bg) = page_bg {
                drew_select_bg = anm.draw_full_texture(bg, 0, 0xffff_ffff);
            }
            if !drew_select_bg && use_select_bg {
                drew_select_bg = anm.draw_full_texture("select00.jpg", 0, 0xffff_ffff);
            }
            if !drew_select_bg {
                anm.draw_full_texture("title00.jpg", 0, 0xffff_ffff);
            }
        }

        // `MainMenu::OnDraw` (`MainMenu.cpp:2490-2507`): draw every VM in
        // order, adding `vm->offset` and honoring `anchor` via DrawNoRotation.
        if self.page == MenuPage::Title
            && let Ok(anm) = global_anm().lock() {
                for (idx, vm) in self.title_vms.iter().enumerate() {
                    if !vm.visible || vm.finished || vm.active_sprite_id < 0 {
                        continue;
                    }
                    // The cursor swap (`MainMenu.cpp:217-224`) selects the
                    // even sprite of each pair (`baseSpriteIdx`) for the active
                    // item and `baseSpriteIdx + 1` for the others.
                    let mut sprite_id = vm.active_sprite_id;
                    let is_item = idx >= 1;
                    if is_item && idx - 1 != self.cursor {
                        sprite_id += 1;
                    }
                    let Some(sp) = anm.get_sprite("title01.anm", sprite_id) else {
                        continue;
                    };
                    let mut px = vm.pos[0] + vm.offset[0];
                    let mut py = vm.pos[1] + vm.offset[1];
                    let w = sp.width * vm.scale[0];
                    let h = sp.height * vm.scale[1];
                    if vm.anchor & 1 != 0 {
                        px += w * 0.5;
                    }
                    if vm.anchor & 2 != 0 {
                        py += h * 0.5;
                    }
                    let _ = anm.draw_sprite(
                        "title01.anm",
                        sprite_id,
                        px,
                        py,
                        vm.scale[0],
                        vm.scale[1],
                        vm.rotation[2],
                        vm.color,
                        vm.additive,
                    );
                    if !is_item {
                        drew_logo = true;
                    }
                }
            }

        if self.page != MenuPage::Title
            && !matches!(self.page, MenuPage::DifficultySelect | MenuPage::ShotSelect)
        {
            draw_solid_rect(60.0, 24.0, 520.0, 432.0, 0xaa16_0a24, false);
        }

        match self.page {
            MenuPage::Title => {
                if !drew_logo {
                    draw_text_centered("TOUHOU 07", 320.0, 48.0, 3.0, 0xffff_ccff);
                    draw_text_centered("PERFECT CHERRY BLOSSOM", 320.0, 84.0, 2.0, 0xffff_99cc);
                }
                if self.title_vms.len() <= 1 {
                    for (i, label) in TITLE_ITEMS.iter().enumerate() {
                        let y = 200.0 + i as f32 * 28.0;
                        let selected = i == self.cursor;
                        let col = if selected { 0xffff_ee66 } else { 0xff99_88aa };
                        let text = if selected {
                            format!("> {label} <")
                        } else {
                            (*label).to_owned()
                        };
                        draw_text_shadow(&text, 432.0, y + 6.0, 1.6, col);
                    }
                }
            }
            MenuPage::DifficultySelect => {
                let diffs: Vec<Difficulty> = if self.extra_mode {
                    if scores.phantasm_unlocked {
                        vec![Difficulty::Extra, Difficulty::Phantasm]
                    } else {
                        vec![Difficulty::Extra]
                    }
                } else {
                    Difficulty::ALL[..4].to_vec()
                };
                let mut drew_sprites = false;
                if let Ok(anm) = global_anm().lock() {
                    // Header from `select01.png` (entry 2, sprite 10 = 256x32)
                    let _ = anm.draw_entry_sprite(
                        "title01.anm",
                        2,
                        10,
                        320.0,
                        42.0,
                        1.0,
                        1.0,
                        0.0,
                        0xffff_ffff,
                        false,
                    );
                    // Difficulty banners (`select01.png` sprites 0,2,4,6 for normal;
                    // Extra/Phantasm use the same banner sprites in extra mode).
                    for (i, _) in diffs.iter().enumerate() {
                        let y = if self.extra_mode {
                            180.0 + i as f32 * 86.0
                        } else {
                            122.0 + i as f32 * 86.0
                        };
                        let selected = i == self.cursor;
                        let col = if selected { 0xffff_ffff } else { 0x9988_8899 };
                        let sc = if selected { 1.0 } else { 0.88 };
                        let sprite_i = if self.extra_mode { i + 4 } else { i };
                        let ok = anm.draw_entry_sprite(
                            "title01.anm",
                            2,
                            (sprite_i * 2) as i32,
                            320.0,
                            y,
                            sc,
                            sc,
                            0.0,
                            col,
                            false,
                        );
                        if ok {
                            drew_sprites = true;
                        }
                    }
                }
                if !drew_sprites {
                    draw_solid_rect(60.0, 24.0, 520.0, 432.0, 0xaa16_0a24, false);
                    draw_text_centered("SELECT DIFFICULTY", 320.0, 64.0, 2.4, 0xffff_ccff);
                    for (i, diff) in diffs.iter().enumerate() {
                        let y = if self.extra_mode {
                            180.0 + i as f32 * 70.0
                        } else {
                            156.0 + i as f32 * 48.0
                        };
                        let col = if i == self.cursor { 0xffff_ee66 } else { 0xffdd_ccee };
                        draw_text_centered(diff.name(), 320.0, y, 2.2, col);
                    }
                }
            }
            MenuPage::ShotSelect => {
                let char_idx = self.cursor / 2; // 0=Reimu, 1=Marisa, 2=Sakuya
                let shot_sub = self.cursor % 2; // 0=A, 1=B
                let shot_allowed = |idx: usize| -> bool {
                    if idx >= 6 {
                        return false;
                    }
                    match self.selected_difficulty {
                        Difficulty::Extra => scores.has_reached_max_clears_any_difficulty(idx),
                        Difficulty::Phantasm => scores.has_unlocked_phantasm(idx),
                        _ => true,
                    }
                };
                let mut drew_portrait = false;
                if let Ok(anm) = global_anm().lock() {
                    // Header (`sl_text.png` entry 7, sprite 1 = Character Select)
                    let _ = anm.draw_entry_sprite(
                        "title01.anm",
                        7,
                        1,
                        320.0,
                        38.0,
                        1.0,
                        1.0,
                        0.0,
                        0xffff_ffff,
                        false,
                    );
                    // Selected character portrait (`sl_pl00/01/02.png`, entries 3/4/5, sprite 0)
                    drew_portrait = anm.draw_entry_sprite(
                        "title01.anm",
                        3 + char_idx,
                        0,
                        190.0,
                        252.0,
                        0.95,
                        0.95,
                        0.0,
                        0xffff_ffff,
                        false,
                    );
                    // Character name banner (`sl_pltx.png` entry 6, sprite = char_idx)
                    let _ = anm.draw_entry_sprite(
                        "title01.anm",
                        6,
                        char_idx as i32,
                        460.0,
                        185.0,
                        1.0,
                        1.0,
                        0.0,
                        0xffff_ffff,
                        false,
                    );
                }
                if drew_portrait {
                    draw_solid_rect(325.0, 238.0, 270.0, 118.0, 0x9912_0820, false);
                    for sub in 0..2usize {
                        let s = ShotType::ALL[char_idx * 2 + sub];
                        let selected = sub == shot_sub;
                        let col = if selected && shot_allowed(self.cursor) {
                            0xffff_ee66
                        } else if selected {
                            0xffff_4444
                        } else if shot_allowed(char_idx * 2 + sub) {
                            0xff99_99aa
                        } else {
                            0xff44_4455
                        };
                        let label = if selected {
                            format!("> {} <", s.label())
                        } else {
                            s.label().to_owned()
                        };
                        draw_text_centered(&label, 460.0, 260.0 + sub as f32 * 44.0, 1.65, col);
                    }
                    draw_solid_rect(0.0, 424.0, 640.0, 56.0, 0xaa12_0820, false);
                    draw_text_centered(
                        "LEFT/RIGHT: CHARACTER   UP/DOWN: SHOT TYPE   J/Z: CONFIRM",
                        320.0,
                        442.0,
                        1.1,
                        0xffdd_ccee,
                    );
                } else {
                    draw_solid_rect(60.0, 24.0, 520.0, 432.0, 0xaa16_0a24, false);
                    draw_text_centered("SELECT CHARACTER & SHOT", 320.0, 64.0, 2.2, 0xffff_ccff);
                    for (i, shot) in ShotType::ALL.iter().enumerate() {
                        let y = 140.0 + i as f32 * 42.0;
                        let col = if i == self.cursor { 0xffff_ee66 } else { 0xffdd_ccee };
                        draw_text_centered(shot.label(), 320.0, y, 1.9, col);
                    }
                }
            }
            MenuPage::PracticeStageSelect => {
                let diff_idx = (self.selected_difficulty as usize).min(3);
                let cleared = scores
                    .clear_data
                    .get(self.selected_shot as usize)
                    .map_or(1, |c| c.difficulty_cleared_without_retries[diff_idx]);
                draw_text_centered("SELECT PRACTICE STAGE", 320.0, 54.0, 2.2, 0xffff_ccff);
                draw_text_centered("Stage    HI-Score   (PLAYS)", 320.0, 88.0, 1.5, 0xffe0_e0ef);
                for i in 0..6usize {
                    let y = 122.0 + i as f32 * 42.0;
                    let col = if i == self.cursor {
                        0xffff_eeee
                    } else if (i as i32) < i32::from(cleared) {
                        0xffa0_a0a0
                    } else {
                        0xff40_4040
                    };
                    let score = ScoreData::practice_index(
                        self.selected_shot,
                        i,
                        self.selected_difficulty,
                    )
                    .and_then(|idx| scores.practice_scores.get(idx))
                    .copied()
                    .unwrap_or_default();
                    let line = format!(
                        "Stage {} {:9}0 ({:3})",
                        i + 1,
                        score.score,
                        score.play_count
                    );
                    draw_text_centered(&line, 320.0, y, 1.8, col);
                }
                draw_text_centered("J/Z: START    K/X/ESC: BACK", 320.0, 412.0, 1.2, 0xffcc_bbdd);
            }
            MenuPage::Replay => {
                let mut drew_header = false;
                if let Ok(anm) = global_anm().lock() {
                    drew_header = anm.draw_entry_sprite(
                        "title01.anm",
                        8,
                        0,
                        320.0,
                        56.0,
                        1.0,
                        1.0,
                        0.0,
                        0xffff_ffff,
                        false,
                    );
                }
                if !drew_header {
                    draw_text_centered("REPLAY (T7RP)", 320.0, 50.0, 2.2, 0xffff_ccff);
                }
                if self.replay_files.is_empty() {
                    draw_text_centered("NO .RPY FILES IN REPLAY/", 320.0, 210.0, 1.6, 0xffcc_bbdd);
                } else {
                    for (i, (f, info)) in self.replay_files.iter().take(12).enumerate() {
                        let col = if i == self.cursor { 0xffff_ee66 } else { 0xffdd_ccee };
                        let line = format!("{f:<14} {info}");
                        draw_text_shadow(&line, 76.0, 104.0 + i as f32 * 24.0, 1.15, col);
                    }
                }
                draw_text_centered("J/Z: PLAY REPLAY    K/X/ESC: RETURN", 320.0, 424.0, 1.2, 0xffcc_bbdd);
            }
            MenuPage::Result => {
                let diff = Difficulty::ALL[self.result_diff_idx];
                let diff_sp = self.result_diff_idx.min(5) as i32;
                let drew_hdr = global_anm().lock().ok().is_some_and(|anm| {
                    anm.draw_entry_sprite(
                        "result00.anm",
                        0,
                        diff_sp,
                        320.0,
                        48.0,
                        1.0,
                        1.0,
                        0.0,
                        0xffff_ffff,
                        false,
                    )
                });
                if !drew_hdr {
                    draw_text_centered(
                        &format!("SCORE RESULT < {} >", diff.name().to_ascii_uppercase()),
                        320.0,
                        48.0,
                        2.0,
                        0xffff_ccff,
                    );
                }
                let entries = scores.top_for_difficulty(diff);
                for (i, hs) in entries.iter().enumerate() {
                    let shot = ShotType::ALL
                        .get(hs.shot_type as usize)
                        .map(|s| s.label())
                        .unwrap_or("Reimu A");
                    let line = format!(
                        "{:2}. {:8} {:09}  ST{}  {}",
                        i + 1,
                        hs.name,
                        hs.score / 10,
                        hs.stage,
                        shot
                    );
                    draw_text_shadow(&line, 86.0, 96.0 + i as f32 * 26.0, 1.25, 0xffee_ddff);
                }
                draw_text_centered("LEFT/RIGHT: DIFFICULTY   K/X/ESC: RETURN", 320.0, 424.0, 1.15, 0xffcc_bbdd);
            }
            MenuPage::MusicRoom => {
                let drew_hdr = global_anm().lock().ok().is_some_and(|anm| {
                    anm.draw_entry_sprite(
                        "music00.anm",
                        0,
                        0,
                        320.0,
                        50.0,
                        0.9,
                        0.9,
                        0.0,
                        0xffff_ffff,
                        false,
                    )
                });
                if !drew_hdr {
                    draw_text_centered("MUSIC ROOM (THBGM.DAT)", 320.0, 44.0, 2.0, 0xffff_ccff);
                }
                let track_count = if self.music_comments.is_empty() {
                    MUSIC_ROOM_TRACKS.len()
                } else {
                    self.music_comments.len()
                };
                let start = self.music_listing_offset.min(track_count);
                let end = (start + 10).min(track_count);
                for (row, idx) in (start..end).enumerate() {
                    let y = 86.0 + row as f32 * 18.0;
                    let col = if idx == self.music_cursor { 0xffff_ee66 } else { 0xffdd_ccee };
                    if idx == self.music_cursor {
                        draw_text_shadow(">", 52.0, y, 1.1, col);
                    }
                    let dims = self.music_title_dims.get(idx).copied().unwrap_or((0, 0));
                    let drew_title = dims.0 > 0
                        && dims.1 > 0
                        && global_anm().lock().is_ok_and(|anm| {
                            anm.draw_texture_rect(
                                &format!("__music_title_{idx}"),
                                0,
                                72.0,
                                y - 2.0,
                                dims.0 as f32,
                                dims.1 as f32,
                                col,
                            )
                        });
                    if !drew_title {
                        let fallback = Self::music_track_fallback_title(idx);
                        draw_text_shadow(
                            &format!("{:2}. {}", idx + 1, fallback),
                            76.0,
                            y,
                            1.1,
                            col,
                        );
                    }
                }
                if !self.music_cmt_dims.is_empty() {
                    draw_solid_rect(68.0, 286.0, 504.0, 138.0, 0x880c_0614, false);
                    draw_solid_rect(68.0, 286.0, 504.0, 1.5, 0xaa99_77cc, false);
                    if let Ok(anm) = global_anm().lock() {
                        for (i, &(w, h)) in self.music_cmt_dims.iter().take(8).enumerate() {
                            if w > 0 && h > 0 {
                                let _ = anm.draw_texture_rect(
                                    &format!("__music_cmt_{i}"),
                                    0,
                                    72.0,
                                    290.0 + i as f32 * 16.0,
                                    w as f32,
                                    h as f32,
                                    0xffff_ffff,
                                );
                            }
                        }
                    }
                }
                draw_text_centered("J/Z: PLAY TRACK    K/X/ESC: RETURN", 320.0, 428.0, 1.2, 0xffcc_bbdd);
            }
            MenuPage::Options => {
                draw_text_centered("OPTIONS", 320.0, 52.0, 2.3, 0xffff_ccff);
                #[cfg(feature = "platform")]
                let fs = crate::platform::is_fullscreen();
                #[cfg(not(feature = "platform"))]
                let fs = config.windowed == 0;
                let bgm = match config.music_mode.min(2) {
                    0 => "OFF",
                    1 => "WAV",
                    _ => "MIDI",
                };
                let rows = [
                    format!("Initial Lives: {}", config.life_count.min(4)),
                    format!(
                        "Color Mode:    {}",
                        if config.color_mode_16bit != 0 {
                            "16-bit"
                        } else {
                            "32-bit"
                        }
                    ),
                    format!("BGM:           {bgm}"),
                    format!(
                        "SFX:           {}",
                        if config.play_sounds != 0 { "ON" } else { "OFF" }
                    ),
                    format!(
                        "Window:        {}",
                        if fs { "Fullscreen" } else { "Windowed" }
                    ),
                    format!(
                        "Slow Mode:     {}",
                        if config.slow_mode != 0 { "ON" } else { "OFF" }
                    ),
                    "Reset Settings".to_owned(),
                    "Key Config".to_owned(),
                    "Return to Title".to_owned(),
                ];
                for (i, label) in rows.iter().enumerate() {
                    let y = 108.0 + i as f32 * 30.0;
                    let col = if i == self.cursor { 0xffff_ee66 } else { 0xffdd_ccee };
                    let text = if i == self.cursor {
                        format!("> {label} <")
                    } else {
                        label.clone()
                    };
                    draw_text_centered(&text, 320.0, y, 1.65, col);
                }
                draw_text_centered(
                    "LEFT/RIGHT: CHANGE    J/Z: SELECT    K/X/ESC: BACK",
                    320.0,
                    446.0,
                    1.05,
                    0xffcc_bbdd,
                );
            }
            MenuPage::KeyConfig => {
                draw_text_centered("KEY CONFIG", 320.0, 50.0, 2.3, 0xffff_ccff);
                for row in 0..KEY_CONFIG_LABELS.len() {
                    let label = if row < 9 {
                        let action = KEY_CONFIG_ACTION_ROWS[row];
                        let binding = if self.key_capture_action == Some(action) {
                            "PRESS KEY...".to_owned()
                        } else {
                            primary_key_label(action)
                        };
                        format!("{:<10} {}", KEY_CONFIG_LABELS[row], binding)
                    } else if row == 9 {
                        format!(
                            "{:<10} {}",
                            KEY_CONFIG_LABELS[row],
                            if config.shot_slow != 0 { "ON" } else { "OFF" }
                        )
                    } else {
                        KEY_CONFIG_LABELS[row].to_owned()
                    };
                    let y = 78.0 + row as f32 * 27.0;
                    let col = if row == self.cursor { 0xffff_ee66 } else { 0xffdd_ccee };
                    draw_text_centered(&label, 320.0, y, 1.45, col);
                }
                draw_text_centered(
                    "UP/DOWN: SELECT    J/Z: REBIND/SELECT    K/X/ESC: BACK",
                    320.0,
                    450.0,
                    1.05,
                    0xffcc_bbdd,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn music_room_scrolls_ten_rows_and_updates_description_only_on_confirm() {
        let mut menu = MainMenu::new();
        let scores = ScoreData::default();
        let mut cfg = Th07Config::default();
        menu.music_comments = (0..12)
            .map(|i| TrackComment {
                path: format!("th07_{:02}.wav", i + 1),
                title: format!("Track {}", i + 1),
                lines: vec![format!("Comment {}", i + 1)],
            })
            .collect();
        menu.page = MenuPage::MusicRoom;
        menu.music_cursor = 0;
        menu.music_listing_offset = 0;
        menu.music_selected_idx = 0;
        menu.music_cmt_uploaded = None;
        menu.sync_music_comment_textures();
        let initial_selected = menu.music_cmt_uploaded;
        assert_eq!(initial_selected, Some(0));

        // Walking down past the 10 visible rows scrolls listingOffset.
        for _ in 0..10 {
            menu.update(button::TH_BUTTON_DOWN, 0, &scores, Difficulty::Normal, &mut cfg);
        }
        assert_eq!(menu.music_cursor, 10);
        assert_eq!(menu.music_listing_offset, 1);
        assert_eq!(
            menu.music_cmt_uploaded,
            Some(0),
            "cursor movement does not refresh the description"
        );
        menu.update(button::TH_BUTTON_SHOOT, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(menu.music_selected_idx, 10);
        assert_eq!(menu.music_cmt_uploaded, Some(10));
    }

    #[test]
    fn music_room_rasterizes_japanese_track_titles() {
        let mut menu = MainMenu::new();
        menu.music_comments = vec![
            TrackComment {
                path: "th07_01.wav".to_owned(),
                title: "妖々夢 ～ Snow or Cherry Petal".to_owned(),
                lines: vec!["comment".to_owned()],
            },
            TrackComment {
                path: "th07_02.wav".to_owned(),
                title: "無何有の郷 ～ Deep Mountain".to_owned(),
                lines: Vec::new(),
            },
        ];
        assert_eq!(menu.music_track_title(0), "妖々夢 ～ Snow or Cherry Petal");
        menu.sync_music_title_textures();
        assert_eq!(menu.music_title_dims.len(), 2);
        if menu.music_titles_uploaded {
            assert!(menu.music_title_dims.iter().all(|&(w, h)| w > 0 && h > 0));
        }

        // Without musiccmt.txt, fallback titles drop their baked-in number so
        // the per-row prefix is not duplicated.
        menu.music_comments.clear();
        menu.music_titles_uploaded = false;
        menu.music_title_dims.clear();
        assert_eq!(menu.music_track_title(0), "Mystic Dream ~ Snow or Cherry Petal");
        menu.sync_music_title_textures();
        assert_eq!(menu.music_title_dims.len(), MUSIC_ROOM_TRACKS.len());
    }

    #[test]
    fn difficulty_select_persists_default_and_practice_uses_selected_difficulty() {
        let mut menu = MainMenu::new();
        let scores = ScoreData::default();
        let mut cfg = Th07Config {
            default_difficulty: Difficulty::Normal as u8,
            ..Th07Config::default()
        };
        menu.enter();
        menu.cursor = 0;
        menu.update(button::TH_BUTTON_SHOOT, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(menu.page, MenuPage::DifficultySelect);
        menu.cursor = 2; // Hard
        menu.update(button::TH_BUTTON_SHOOT, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(cfg.default_difficulty, Difficulty::Hard as u8);
        assert_eq!(menu.selected_difficulty, Difficulty::Hard);
        // Practice stage list uses selected difficulty after the menu update.
        menu.page = MenuPage::PracticeStageSelect;
        menu.practice_mode = true;
        menu.selected_shot = ShotType::ReimuA;
        menu.update(0, 0, &scores, Difficulty::Hard, &mut cfg);
        assert_eq!(menu.default_difficulty, Difficulty::Hard);

        // Opening difficulty select with default Extra/Phantasm clamps to Hard (2).
        cfg.default_difficulty = Difficulty::Phantasm as u8;
        menu.page = MenuPage::Title;
        menu.cursor = 0;
        menu.update(button::TH_BUTTON_SHOOT, 0, &scores, Difficulty::Phantasm, &mut cfg);
        assert_eq!(menu.cursor, 2);
    }

    #[test]
    fn menu_navigation_repeats_after_thirty_held_frames() {
        let mut menu = MainMenu::new();
        let scores = ScoreData::default();
        let mut cfg = Th07Config::default();
        menu.page = MenuPage::Title;
        menu.cursor = 0;
        // Hold DOWN: repeat begins when heldFrames reaches 32 and repeats
        // every 8 frames after the 38-frame window reset.
        let mut moved = 0;
        for _ in 0..50 {
            let before = menu.cursor;
            menu.update(
                button::TH_BUTTON_DOWN,
                button::TH_BUTTON_DOWN,
                &scores,
                Difficulty::Normal,
                &mut cfg,
            );
            if menu.cursor != before {
                moved += 1;
            }
        }
        assert!(moved >= 2, "held navigation should repeat, moved={moved}");
    }

    #[test]
    fn key_config_helpers_match_mainmenu_cpp() {
        let digits = show_button_digits(10, 20, 37);
        assert_eq!(
            digits,
            ButtonDigits {
                visible: true,
                first_sprite: 16,
                second_sprite: 34,
            }
        );
        let hidden = show_button_digits(10, 20, -1);
        assert!(!hidden.visible);
        assert_eq!(hidden.first_sprite, 10);

        let mut mapping = [0, 1, 2, 4, -1, -1, -1, -1, 3];
        reassign_button(&mut mapping, 1, 99);
        assert_eq!(mapping, [0, 99, 2, 4, -1, -1, -1, -1, 3]);
        reassign_button(&mut mapping, 7, 0);
        assert_eq!(mapping, [0, 99, 2, 4, -1, -1, -1, -1, 3]);
    }

    #[test]
    fn extra_mode_selects_phantasm_only_when_unlocked() {
        let mut menu = MainMenu::new();
        let mut scores = ScoreData::default();
        let mut cfg = Th07Config::default();
        scores.clear_data[0].difficulty_cleared_with_retries[1] = 99;
        scores.recompute_unlocks();
        assert!(scores.extra_unlocked);
        assert!(!scores.phantasm_unlocked);
        menu.cursor = 1;
        assert!(matches!(
            menu.update(button::TH_BUTTON_SHOOT, 0, &scores, Difficulty::Normal, &mut cfg),
            MenuAction::None
        ));
        assert_eq!(menu.page, MenuPage::DifficultySelect);
        assert!(menu.extra_mode);
        assert_eq!(menu.cursor, 0);
        // Only Extra is selectable while Phantasm is locked.
        menu.update(button::TH_BUTTON_DOWN, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(menu.cursor, 0);

        // Unlock Phantasm: Extra Start now offers Phantasm and starts stage 8.
        scores.clear_data[0].difficulty_cleared_with_retries[5] = 99;
        scores.recompute_unlocks();
        assert!(scores.phantasm_unlocked);
        menu.cursor = 0;
        menu.update(button::TH_BUTTON_DOWN, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(menu.cursor, 1);
        menu.update(button::TH_BUTTON_SHOOT, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(menu.selected_difficulty, Difficulty::Phantasm);
        assert_eq!(menu.page, MenuPage::ShotSelect);
        let action = menu.update(
            button::TH_BUTTON_SHOOT,
            0,
            &scores,
            Difficulty::Normal,
            &mut cfg,
        );
        assert!(matches!(
            action,
            MenuAction::StartGame {
                difficulty: Difficulty::Phantasm,
                shot_type: ShotType::ReimuA,
                stage: 8,
                practice: false,
            }
        ));
    }

    #[test]
    fn practice_stage_select_clamps_to_clrd_clear_count() {
        let mut menu = MainMenu::new();
        let mut scores = ScoreData::default();
        let mut cfg = Th07Config::default();
        menu.selected_shot = ShotType::ReimuA;
        menu.page = MenuPage::PracticeStageSelect;
        menu.cursor = 0;
        scores.clear_data[0].difficulty_cleared_without_retries[Difficulty::Normal as usize] = 2;
        menu.update(button::TH_BUTTON_DOWN, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(menu.cursor, 1);
        menu.update(button::TH_BUTTON_DOWN, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(menu.cursor, 0, "only the first two stages are selectable");
    }

    #[test]
    fn options_cycle_and_reset_match_cpp_cfg_fields() {
        let mut menu = MainMenu::new();
        let scores = ScoreData::default();
        let mut cfg = Th07Config::default();
        menu.page = MenuPage::Options;
        menu.cursor = 0;

        // Left/right wrap lifeCount in 0..=4 and request a config save.
        assert!(matches!(
            menu.update(button::TH_BUTTON_RIGHT, 0, &scores, Difficulty::Normal, &mut cfg),
            MenuAction::SaveConfig
        ));
        assert_eq!(cfg.life_count, 3);
        menu.update(button::TH_BUTTON_LEFT, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(cfg.life_count, 2);

        // Music mode cycles OFF(0) <-> WAV(1) <-> MIDI(2).
        menu.cursor = 2;
        menu.update(button::TH_BUTTON_RIGHT, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(cfg.music_mode, 2);
        menu.update(button::TH_BUTTON_RIGHT, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(cfg.music_mode, 0);
        menu.update(button::TH_BUTTON_LEFT, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(cfg.music_mode, 2);

        // Slow mode toggles and Reset restores the official defaults.
        menu.cursor = 5;
        menu.update(button::TH_BUTTON_RIGHT, 0, &scores, Difficulty::Normal, &mut cfg);
        assert_eq!(cfg.slow_mode, 1);
        cfg.life_count = 4;
        cfg.play_sounds = 0;
        menu.cursor = 6;
        assert!(matches!(
            menu.update(button::TH_BUTTON_SHOOT, 0, &scores, Difficulty::Normal, &mut cfg),
            MenuAction::SaveConfig
        ));
        assert_eq!(cfg.life_count, 2);
        assert_eq!(cfg.bomb_count, 3);
        assert_eq!(cfg.music_mode, 1);
        assert_eq!(cfg.play_sounds, 1);
        assert_eq!(cfg.slow_mode, 0);
    }
}
