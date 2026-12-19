//! Touhou 07 screens: Title / MainMenu, Difficulty Select, Character/Shot Select,
//! Practice Select, Replay Browser, Result Screen (`score.dat`), Music Room (20 tracks),
//! Options (persisted to `Th07.cfg`), and Ending / Staff Roll.

pub mod end_script;
pub mod ending;
pub mod music_room;
pub mod score_file;

use crate::anm::{draw_solid_rect, global_anm};
use crate::core::button;
use crate::game::{Difficulty, ShotType, MUSIC_ROOM_TRACKS};
use crate::sound::{global_sound, sfx};
use crate::ui::ascii_manager::{draw_text_centered, draw_text_shadow};
pub use ending::EndingScreen;
pub use music_room::TrackComment;
pub use score_file::ScoreData;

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
    SaveConfig,
    Quit,
}

pub struct MainMenu {
    pub page: MenuPage,
    pub cursor: usize,
    pub selected_difficulty: Difficulty,
    pub selected_shot: ShotType,
    pub practice_mode: bool,
    pub result_diff_idx: usize,
    pub music_cursor: usize,
    pub music_comments: Vec<TrackComment>,
    music_cmt_uploaded: Option<usize>,
    music_cmt_dims: Vec<(u32, u32)>,
    pub replay_files: Vec<(String, String)>,
    pub frame: i32,
    pub anm_loaded: bool,
}

const TITLE_ITEMS: &[&str] = &[
    "Start",
    "Extra Start",
    "Phantasm Start",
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

impl MainMenu {
    #[must_use]
    pub fn new() -> Self {
        Self {
            page: MenuPage::Title,
            cursor: 0,
            selected_difficulty: Difficulty::Normal,
            selected_shot: ShotType::ReimuA,
            practice_mode: false,
            result_diff_idx: 1,
            music_cursor: 0,
            music_comments: Vec::new(),
            music_cmt_uploaded: None,
            music_cmt_dims: Vec::new(),
            replay_files: Vec::new(),
            frame: 0,
            anm_loaded: false,
        }
    }

    pub fn enter(&mut self) {
        self.page = MenuPage::Title;
        self.frame = 0;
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
                self.music_comments = music_room::parse_music_comments(&raw);
                self.music_cmt_uploaded = None;
            }
            self.anm_loaded = true;
        }
        self.scan_replays();
        if let Ok(mut snd) = global_sound().lock() {
            snd.play_bgm_by_name("th07_01.wav");
        }
    }

    fn scan_replays(&mut self) {
        self.replay_files.clear();
        if let Some(dir) = crate::assets::resolve_path("replay") {
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for entry in rd.flatten() {
                    let path = entry.path();
                    if let Some(name) = entry.file_name().to_str() {
                        if name.to_ascii_lowercase().ends_with(".rpy") {
                            let info = crate::replay::ReplayController::summarize_file(&path)
                                .unwrap_or_else(|| "T7RP replay".to_owned());
                            self.replay_files.push((name.to_owned(), info));
                        }
                    }
                }
            }
        }
        self.replay_files.sort_by(|a, b| a.0.cmp(&b.0));
    }

    pub fn update(&mut self, input: u16, prev_input: u16) -> MenuAction {
        self.frame += 1;
        let pressed = |bit: u16| (input & bit) != 0 && (prev_input & bit) == 0;
        let confirm = pressed(button::TH_BUTTON_SHOOT) || pressed(button::TH_BUTTON_ENTER);
        let cancel = pressed(button::TH_BUTTON_BOMB) || pressed(button::TH_BUTTON_MENU);
        let up = pressed(button::TH_BUTTON_UP);
        let down = pressed(button::TH_BUTTON_DOWN);
        let left = pressed(button::TH_BUTTON_LEFT);
        let right = pressed(button::TH_BUTTON_RIGHT);

        match self.page {
            MenuPage::Title => {
                if up {
                    self.cursor = (self.cursor + TITLE_ITEMS.len() - 1) % TITLE_ITEMS.len();
                    self.play_sfx(sfx::MOVE_MENU);
                } else if down {
                    self.cursor = (self.cursor + 1) % TITLE_ITEMS.len();
                    self.play_sfx(sfx::MOVE_MENU);
                } else if confirm {
                    self.play_sfx(sfx::SELECT);
                    match self.cursor {
                        0 => {
                            self.practice_mode = false;
                            self.page = MenuPage::DifficultySelect;
                            self.cursor = 1;
                        }
                        1 => {
                            self.practice_mode = false;
                            self.selected_difficulty = Difficulty::Extra;
                            self.page = MenuPage::ShotSelect;
                            self.cursor = 0;
                        }
                        2 => {
                            self.practice_mode = false;
                            self.selected_difficulty = Difficulty::Phantasm;
                            self.page = MenuPage::ShotSelect;
                            self.cursor = 0;
                        }
                        3 => {
                            self.practice_mode = true;
                            self.page = MenuPage::DifficultySelect;
                            self.cursor = 1;
                        }
                        4 => {
                            self.scan_replays();
                            self.page = MenuPage::Replay;
                            self.cursor = 0;
                        }
                        5 => {
                            self.page = MenuPage::Result;
                        }
                        6 => {
                            self.page = MenuPage::MusicRoom;
                            self.sync_music_comment_textures();
                        }
                        7 => {
                            self.page = MenuPage::Options;
                            self.cursor = 0;
                        }
                        8 => return MenuAction::Quit,
                        _ => {}
                    }
                }
            }
            MenuPage::DifficultySelect => {
                if up {
                    self.cursor = (self.cursor + 3) % 4;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if down {
                    self.cursor = (self.cursor + 1) % 4;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if cancel {
                    self.play_sfx(sfx::BACK);
                    self.page = MenuPage::Title;
                    self.cursor = 0;
                } else if confirm {
                    self.play_sfx(sfx::SELECT);
                    self.selected_difficulty = Difficulty::ALL[self.cursor];
                    self.page = MenuPage::ShotSelect;
                    self.cursor = 0;
                }
            }
            MenuPage::ShotSelect => {
                if left {
                    // Switch character (Reimu / Marisa / Sakuya), keeping A/B slot
                    let char_idx = (self.cursor / 2 + 2) % 3;
                    self.cursor = char_idx * 2 + (self.cursor % 2);
                    self.play_sfx(sfx::MOVE_MENU);
                } else if right {
                    let char_idx = (self.cursor / 2 + 1) % 3;
                    self.cursor = char_idx * 2 + (self.cursor % 2);
                    self.play_sfx(sfx::MOVE_MENU);
                } else if up {
                    self.cursor = (self.cursor + 5) % 6;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if down {
                    self.cursor = (self.cursor + 1) % 6;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if cancel {
                    self.play_sfx(sfx::BACK);
                    self.page = if matches!(
                        self.selected_difficulty,
                        Difficulty::Extra | Difficulty::Phantasm
                    ) {
                        MenuPage::Title
                    } else {
                        MenuPage::DifficultySelect
                    };
                    self.cursor = 0;
                } else if confirm {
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
                if up {
                    self.cursor = (self.cursor + 5) % 6;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if down {
                    self.cursor = (self.cursor + 1) % 6;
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
                    } else if confirm {
                        if let Some((file, _)) = self.replay_files.get(self.cursor) {
                            self.play_sfx(sfx::SELECT);
                            return MenuAction::PlayReplay(file.clone());
                        }
                    }
                }
                if cancel {
                    self.play_sfx(sfx::BACK);
                    self.page = MenuPage::Title;
                    self.cursor = 4;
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
                    self.cursor = 5;
                }
            }
            MenuPage::MusicRoom => {
                let len = MUSIC_ROOM_TRACKS.len();
                if up {
                    self.music_cursor = (self.music_cursor + len - 1) % len;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if down {
                    self.music_cursor = (self.music_cursor + 1) % len;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if confirm {
                    self.play_sfx(sfx::SELECT);
                    let (file, _) = MUSIC_ROOM_TRACKS[self.music_cursor];
                    if let Ok(mut snd) = global_sound().lock() {
                        snd.play_bgm_by_name(file);
                    }
                } else if cancel {
                    self.play_sfx(sfx::BACK);
                    self.page = MenuPage::Title;
                    self.cursor = 6;
                }
                self.sync_music_comment_textures();
            }
            MenuPage::Options => {
                if up {
                    self.cursor = (self.cursor + 3) % 4;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if down {
                    self.cursor = (self.cursor + 1) % 4;
                    self.play_sfx(sfx::MOVE_MENU);
                } else if confirm {
                    self.play_sfx(sfx::SELECT);
                    match self.cursor {
                        0 => {
                            #[cfg(feature = "vulkan")]
                            crate::platform::set_fullscreen(!crate::platform::is_fullscreen());
                            return MenuAction::SaveConfig;
                        }
                        1 => {
                            if let Ok(mut snd) = global_sound().lock() {
                                snd.bgm_enabled = !snd.bgm_enabled;
                                if !snd.bgm_enabled {
                                    snd.stop_bgm();
                                } else {
                                    snd.play_bgm_by_name("th07_01.wav");
                                }
                            }
                            return MenuAction::SaveConfig;
                        }
                        2 => {
                            if let Ok(mut snd) = global_sound().lock() {
                                snd.sfx_enabled = !snd.sfx_enabled;
                            }
                            return MenuAction::SaveConfig;
                        }
                        _ => {
                            self.page = MenuPage::Title;
                            self.cursor = 7;
                        }
                    }
                } else if cancel {
                    self.play_sfx(sfx::BACK);
                    self.page = MenuPage::Title;
                    self.cursor = 7;
                }
            }
        }
        MenuAction::None
    }

    fn play_sfx(&self, idx: usize) {
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(idx);
        }
    }

    fn sync_music_comment_textures(&mut self) {
        if self.music_cmt_uploaded == Some(self.music_cursor) {
            return;
        }
        self.music_cmt_uploaded = Some(self.music_cursor);
        self.music_cmt_dims.clear();
        let Some(cmt) = self.music_comments.get(self.music_cursor) else {
            return;
        };
        let mut all_lines = Vec::with_capacity(cmt.lines.len() + 1);
        all_lines.push((cmt.title.as_str(), 0xffff_ee88u32));
        for line in &cmt.lines {
            all_lines.push((line.as_str(), 0xffee_e6ffu32));
        }
        for (i, (text, color)) in all_lines.into_iter().enumerate() {
            if let Some((w, h, rgba)) =
                crate::ui::dialogue::rasterize_line_rgba(text, 13.0, color, 496)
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

    pub fn draw(&self, scores: &ScoreData) {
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
            if self.page == MenuPage::Title {
                drew_logo = anm.draw_entry_sprite(
                    "title01.anm",
                    0,
                    0,
                    320.0,
                    82.0,
                    0.92,
                    0.92,
                    0.0,
                    0xffff_ffff,
                    false,
                );
            }
        }

        for i in 0..28 {
            let fi = i as f32;
            let x = (fi * 47.0 + self.frame as f32 * (0.7 + (i % 3) as f32 * 0.25)) % 640.0;
            let y = (fi * 31.0 + self.frame as f32 * (1.0 + (i % 4) as f32 * 0.3)) % 480.0;
            draw_solid_rect(x, y, 4.0, 4.0, 0xbbff_bbee, true);
        }

        if self.page == MenuPage::Title {
            draw_solid_rect(200.0, 156.0, 240.0, 270.0, 0x5512_0820, false);
        } else if !matches!(self.page, MenuPage::DifficultySelect | MenuPage::ShotSelect) {
            draw_solid_rect(60.0, 24.0, 520.0, 432.0, 0xaa16_0a24, false);
        }

        match self.page {
            MenuPage::Title => {
                if !drew_logo {
                    draw_text_centered("TOUHOU 07", 320.0, 48.0, 3.0, 0xffff_ccff);
                    draw_text_centered("PERFECT CHERRY BLOSSOM", 320.0, 84.0, 2.0, 0xffff_99cc);
                }
                // `title01.anm` entry 1 (`title01.png`) has selected/unselected pairs
                // (even = selected/bright, odd = unselected/dim) for the 8 main items plus
                // Phantasm Start at index 2 (rendered cleanly with fallback text).
                const TITLE_SPRITE_PAIRS: &[Option<(i32, i32)>] = &[
                    Some((0, 1)),   // Start
                    Some((2, 3)),   // Extra Start
                    None,           // Phantasm Start (fallback text)
                    Some((4, 5)),   // Practice Start
                    Some((6, 7)),   // Replay
                    Some((8, 9)),   // Result
                    Some((10, 11)), // Music Room
                    Some((12, 13)), // Option
                    Some((14, 15)), // Quit
                ];
                for (i, label) in TITLE_ITEMS.iter().enumerate() {
                    let y = 172.0 + i as f32 * 28.0;
                    let selected = i == self.cursor;
                    let mut drew_item = false;
                    if let Some((sel_sp, unsel_sp)) =
                        TITLE_SPRITE_PAIRS.get(i).copied().flatten()
                    {
                        let sp_id = if selected { sel_sp } else { unsel_sp };
                        let col = if selected { 0xffff_ffff } else { 0xccdd_ddee };
                        if let Ok(anm) = global_anm().lock() {
                            drew_item = anm.draw_entry_sprite(
                                "title01.anm",
                                1,
                                sp_id,
                                320.0,
                                y,
                                0.85,
                                0.85,
                                0.0,
                                col,
                                false,
                            );
                        }
                    }
                    if !drew_item {
                        let col = if selected { 0xffff_ee66 } else { 0xff99_88aa };
                        let text = if selected {
                            format!("> {label} <")
                        } else {
                            (*label).to_owned()
                        };
                        draw_text_centered(&text, 320.0, y - 6.0, 1.8, col);
                    }
                }
                draw_text_centered(
                    "WASD/ARROWS: MOVE   J/Z: CONFIRM   K/X/ESC: BACK   F11: FULLSCREEN",
                    320.0,
                    430.0,
                    1.0,
                    0xffcc_bbdd,
                );
            }
            MenuPage::DifficultySelect => {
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
                    // Difficulty banners (`select01.png` sprites 0, 2, 4, 6)
                    for i in 0..4usize {
                        let y = 122.0 + i as f32 * 86.0;
                        let selected = i == self.cursor;
                        let col = if selected { 0xffff_ffff } else { 0x9988_8899 };
                        let sc = if selected { 1.0 } else { 0.88 };
                        let ok = anm.draw_entry_sprite(
                            "title01.anm",
                            2,
                            (i * 2) as i32,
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
                    for (i, diff) in Difficulty::ALL[..4].iter().enumerate() {
                        let y = 156.0 + i as f32 * 48.0;
                        let col = if i == self.cursor { 0xffff_ee66 } else { 0xffdd_ccee };
                        draw_text_centered(diff.name(), 320.0, y, 2.2, col);
                    }
                }
            }
            MenuPage::ShotSelect => {
                let char_idx = self.cursor / 2; // 0=Reimu, 1=Marisa, 2=Sakuya
                let shot_sub = self.cursor % 2; // 0=A, 1=B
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
                        let col = if selected { 0xffff_ee66 } else { 0xff99_99aa };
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
                draw_text_centered("SELECT PRACTICE STAGE", 320.0, 64.0, 2.2, 0xffff_ccff);
                for i in 0..6 {
                    let y = 140.0 + i as f32 * 42.0;
                    let col = if i == self.cursor { 0xffff_ee66 } else { 0xffdd_ccee };
                    draw_text_centered(&format!("STAGE {}", i + 1), 320.0, y, 2.0, col);
                }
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
                        hs.score,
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
                let start = self.music_cursor.saturating_sub(3);
                let end = (start + 8).min(MUSIC_ROOM_TRACKS.len());
                for (row, idx) in (start..end).enumerate() {
                    let (_, title) = MUSIC_ROOM_TRACKS[idx];
                    let y = 86.0 + row as f32 * 20.0;
                    let col = if idx == self.music_cursor { 0xffff_ee66 } else { 0xffdd_ccee };
                    draw_text_shadow(title, 76.0, y, 1.1, col);
                }
                if !self.music_cmt_dims.is_empty() {
                    draw_solid_rect(68.0, 250.0, 504.0, 166.0, 0x880c_0614, false);
                    draw_solid_rect(68.0, 250.0, 504.0, 1.5, 0xaa99_77cc, false);
                    if let Ok(anm) = global_anm().lock() {
                        for (i, &(w, h)) in self.music_cmt_dims.iter().take(9).enumerate() {
                            if w > 0 && h > 0 {
                                let _ = anm.draw_texture_rect(
                                    &format!("__music_cmt_{i}"),
                                    0,
                                    72.0,
                                    254.0 + i as f32 * 17.5,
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
                draw_text_centered("OPTIONS", 320.0, 64.0, 2.4, 0xffff_ccff);
                #[cfg(feature = "vulkan")]
                let fs = crate::platform::is_fullscreen();
                #[cfg(not(feature = "vulkan"))]
                let fs = false;
                let (bgm, sfx_on) = global_sound()
                    .lock()
                    .map(|s| (s.bgm_enabled, s.sfx_enabled))
                    .unwrap_or((true, true));
                let rows = [
                    format!("Fullscreen: {}", if fs { "ON" } else { "OFF" }),
                    format!("BGM Audio:  {}", if bgm { "ON" } else { "OFF" }),
                    format!("SFX Audio:  {}", if sfx_on { "ON" } else { "OFF" }),
                    "Return to Title".to_owned(),
                ];
                for (i, label) in rows.iter().enumerate() {
                    let y = 152.0 + i as f32 * 44.0;
                    let col = if i == self.cursor { 0xffff_ee66 } else { 0xffdd_ccee };
                    draw_text_centered(label, 320.0, y, 2.0, col);
                }
            }
        }
    }
}
