//! `Cirno-Labs/th07/src/gamemanager.cpp` / `gamemanager.h`: core Touhou 07
//! game state (`GameManager`), Cherry & Supernatural Border mechanics, items,
//! sakura petal effects and the 20-track Music Room.

use crate::spriteengine::AnmVm;
use crate::unsorted::Rng;

/// `GameManager::IsInPlayArea` arena bounds (`gamemanager.cpp`).
pub const PLAY_AREA_WIDTH: f32 = 384.0;
pub const PLAY_AREA_HEIGHT: f32 = 448.0;
/// `IncrementStatCounter` hard ceiling (`gamemanager.cpp`).
pub const MAX_STAT_COUNTER: u32 = 999_999;

pub const CHERRY_PLUS_MAX: i32 = 50_000;
/// Supernatural Border duration (`Player.cpp:2103`: `540` frames = 9 seconds).
pub const BORDER_DURATION_FRAMES: i32 = 540;
/// Maximum display score (`GameManager.cpp:227-230`: internal cap `999_999_999` × 10).
pub const MAX_SCORE: u64 = 9_999_999_990;

/// Official `g_RankArray[6][3]` (`GameManager.cpp:20-27`): `[default, min, max]`.
pub const RANK_ARRAY: [[i32; 3]; 6] = [
    [16, 12, 20], // Easy
    [16, 10, 32], // Normal
    [16, 10, 32], // Hard
    [16, 10, 32], // Lunatic
    [16, 15, 16], // Extra
    [16, 15, 16], // Phantasm
];

/// Exact port of `GameManager::IsInBounds` (`GameManager.cpp:40-63`) in
/// playfield-local coordinates (`0..=384` × `0..=448`).
#[must_use]
pub fn is_in_bounds(x: f32, y: f32, width_px: f32, height_px: f32) -> bool {
    let hw = width_px / 2.0;
    let hh = height_px / 2.0;
    x + hw >= 0.0
        && x - hw <= PLAY_AREA_WIDTH
        && y + hh >= 0.0
        && y - hh <= PLAY_AREA_HEIGHT
}

/// `GameManager::IsInPlayArea` (`gamemanager.cpp`): same box test under the
/// Cirno-Labs name.
#[must_use]
pub fn is_in_play_area(x: f32, y: f32, width: f32, height: f32) -> bool {
    is_in_bounds(x, y, width, height)
}

/// `ChecksumBytes` (`gamemanager.cpp`): sums bytes and advances the running
/// `checksum` by `checksum_key_e2` once per byte.
pub fn checksum_bytes(data: &[u8], checksum: &mut i32, checksum_key_e2: u32) -> i32 {
    let mut sum = 0i32;
    for &byte in data {
        sum = sum.wrapping_add(i32::from(byte));
        *checksum = checksum.wrapping_add(checksum_key_e2 as i32);
    }
    sum
}

/// `IncrementStatCounter` (`gamemanager.cpp`): increments under 999,999,
/// ignoring `max`.
pub fn increment_stat_counter(count: &mut u32, _max: u32) {
    if *count < MAX_STAT_COUNTER {
        *count += 1;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Difficulty {
    Easy = 0,
    Normal = 1,
    Hard = 2,
    Lunatic = 3,
    Extra = 4,
    Phantasm = 5,
}

impl Difficulty {
    pub const ALL: [Self; 6] = [
        Self::Easy,
        Self::Normal,
        Self::Hard,
        Self::Lunatic,
        Self::Extra,
        Self::Phantasm,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Easy => "Easy",
            Self::Normal => "Normal",
            Self::Hard => "Hard",
            Self::Lunatic => "Lunatic",
            Self::Extra => "Extra",
            Self::Phantasm => "Phantasm",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotType {
    ReimuA = 0,
    ReimuB = 1,
    MarisaA = 2,
    MarisaB = 3,
    SakuyaA = 4,
    SakuyaB = 5,
}

impl ShotType {
    pub const ALL: [Self; 6] = [
        Self::ReimuA,
        Self::ReimuB,
        Self::MarisaA,
        Self::MarisaB,
        Self::SakuyaA,
        Self::SakuyaB,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ReimuA => "Reimu A (Spirit)",
            Self::ReimuB => "Reimu B (Dream)",
            Self::MarisaA => "Marisa A (Magic)",
            Self::MarisaB => "Marisa B (Love)",
            Self::SakuyaA => "Sakuya A (Illusion)",
            Self::SakuyaB => "Sakuya B (Time)",
        }
    }

    #[must_use]
    pub const fn move_speeds(self) -> (f32, f32) {
        // (unfocused, focused) px/frame matching TH07 Player.cpp
        match self {
            Self::ReimuA | Self::ReimuB => (4.0, 2.0),
            Self::MarisaA | Self::MarisaB => (5.0, 2.5),
            Self::SakuyaA | Self::SakuyaB => (4.5, 2.25),
        }
    }

    #[must_use]
    pub const fn initial_bombs(self) -> i32 {
        match self {
            Self::ReimuA | Self::ReimuB => 3,
            Self::MarisaA | Self::MarisaB => 2,
            Self::SakuyaA | Self::SakuyaB => 4,
        }
    }
}

/// All 20 Touhou 07 soundtrack tracks from `thbgm.fmt` / `MusicRoom.cpp`.
pub const MUSIC_ROOM_TRACKS: &[(&str, &str)] = &[
    ("th07_01.wav", "01. Mystic Dream ~ Snow or Cherry Petal"),
    ("th07_02.wav", "02. Paradise ~ Deep Mountain"),
    ("th07_03.wav", "03. Crystallized Silver"),
    ("th07_04.wav", "04. The Fantastic Tales from Tono"),
    ("th07_05.wav", "05. Diao Ye Zong (withered leaf)"),
    ("th07_06.wav", "06. The Doll Maker of Bucuresti"),
    ("th07_07.wav", "07. Doll Judgment ~ The Girl Who Played with People's Shapes"),
    ("th07_08.wav", "08. The Capital City of Flowers in the Sky"),
    ("th07_09.wav", "09. Phantom Ensemble"),
    ("th07_10.wav", "10. Eastern Ghostly Dream ~ Ancient Temple"),
    ("th07_11.wav", "11. Hiroari Shoots a Strange Bird ~ Till When?"),
    ("th07_12.wav", "12. Ultimate Truth"),
    ("th07_13.wav", "13. Bloom Nobly, Ink-Black Cherry Blossom ~ Border of Life"),
    ("th07_14.wav", "14. Border of Life"),
    ("th07_15.wav", "15. Spiritual Domination"),
    ("th07_16.wav", "16. A Maiden's Illusionary Funeral ~ Necro-Fantasy"),
    ("th07_17.wav", "17. Spiritual Domination ~ Who done it!"),
    ("th07_18.wav", "18. Necrofantasia"),
    ("th07_19.wav", "19. Dream of a Spring Breeze"),
    ("th07_20.wav", "20. Sakura, Sakura ~ Japanize Dream..."),
];

#[derive(Clone, Debug)]
pub struct GameState {
    pub difficulty: Difficulty,
    pub shot_type: ShotType,
    pub stage: i32,
    pub score: u64,
    /// Extended score shown in the HUD (includes the retry/continue digit).
    pub hi_score: u64,
    /// Number of continues belonging to `hi_score`
    /// (`GameManager.globals->highScoreNumContinues`).
    pub high_score_num_continues: u32,
    /// `GameManager.globals->guiScore` / `guiScoreDifference` in C++ internal
    /// score units (`state.score / 10`), used for the rolling HUD counter.
    pub gui_score: u32,
    pub gui_score_difference: u32,
    /// `g_GameManager.globals->numRetries` (u8 in the original).
    pub num_retries: u32,
    pub lives: i32,
    pub bombs: i32,
    pub power: i32,
    pub graze: i32,
    /// `g_GameManager.globals->deaths` (`CheckGameIntegrityOnDeath`).
    pub deaths: i32,
    /// `g_GameManager.globals->bombsUsed` (`AddBombsUsed`).
    pub bombs_used: i32,
    /// `g_ReplayManager->replayEventFlags` accumulated during the current
    /// gameplay frame and stored in `ReplayDataInput.inputKey`.
    pub replay_event_flags: u16,
    /// Snapshot of `replay_event_flags` from the most recently completed frame.
    pub last_replay_event_flags: u16,
    /// `g_GameManager.globals->grazeInStage` (capped 9999, reset per stage).
    pub graze_in_stage: i32,
    pub point_items: i32,
    /// `pointItemsCollectedThisStage` (reset per stage).
    pub point_items_stage: i32,
    pub extends_from_points: i32,
    pub next_extend_points: i32,
    pub cherry: i32,
    pub cherry_max: i32,
    pub cherry_plus: i32,
    pub border_timer: i32,
    pub rank: i32,
    pub subrank: i32,
    pub practice: bool,
    /// `g_GameManager.finished`: set when the final stage is cleared.
    pub finished: bool,
    /// `g_GameManager.totalPlayTime` (used by ResultScreen clear percent).
    pub total_play_time: i32,
    pub stage_frame: i32,
    /// `g_Gui.bossLifeMarkers` (`ECL_SET_NUM_BOSS_LIFE_MARKERS`, 126).
    pub boss_life_markers: i32,
    /// `GameManager::powerItemCountForScore` (index into
    /// `g_FullPowerScoreBonus` for power items collected at max power).
    pub power_item_count_for_score: i32,
    /// `g_GameManager.globals->spellCardsCaptured` (adds +100 per captured
    /// card to the cherry value of `ITEM_CHERRY` items).
    pub spell_cards_captured: i32,
    /// Deferred `Gui::ShowStatusPopup(fmtArg, popupType)` call.
    pub pending_status_popup: Option<(i32, i32)>,
}

impl Default for GameState {
    fn default() -> Self {
        Self::new(Difficulty::Normal, ShotType::ReimuA, 1, false)
    }
}

impl GameState {
    /// Exact initial Cherry / CherryMax setup from `GameManager::AddedCallback`
    /// (`GameManager.cpp:568-633`), normalized so `globals->cherryStart == 0`.
    #[must_use]
    pub const fn initial_cherry_for_stage(
        difficulty: Difficulty,
        stage: i32,
        practice: bool,
    ) -> (i32, i32) {
        let mut cherry_max = match difficulty {
            Difficulty::Easy | Difficulty::Normal => 200_000,
            Difficulty::Hard => 250_000,
            Difficulty::Lunatic => 300_000,
            Difficulty::Extra | Difficulty::Phantasm => 400_000,
        };
        let mut cherry = 0;
        if practice {
            match stage {
                2 => cherry = cherry_max,
                3 => {
                    cherry_max += 50_000;
                    cherry = cherry_max;
                }
                4 => {
                    cherry_max += 100_000;
                    cherry = cherry_max;
                }
                5 => {
                    cherry_max += 150_000;
                    cherry = cherry_max;
                }
                6 => {
                    cherry_max += 200_000;
                    cherry = cherry_max;
                }
                _ => {}
            }
        } else {
            match difficulty {
                Difficulty::Extra => cherry = 200_000,
                Difficulty::Phantasm => cherry = 300_000,
                _ => {}
            }
        }
        (cherry, cherry_max)
    }

    #[must_use]
    pub fn new(difficulty: Difficulty, shot_type: ShotType, stage: i32, practice: bool) -> Self {
        let initial_rank = RANK_ARRAY[difficulty as usize][0];
        let (cherry, cherry_max) = Self::initial_cherry_for_stage(difficulty, stage, practice);
        Self {
            difficulty,
            shot_type,
            stage,
            score: 0,
            hi_score: 1_000_000,
            high_score_num_continues: 0,
            gui_score: 0,
            gui_score_difference: 0,
            num_retries: 0,
            lives: 2,
            bombs: shot_type.initial_bombs(),
            // `GameManager::AddedCallback`: only practice stages 2-6 start
            // powered to 128; Extra/Phantasm normal runs start at 0.
            power: if practice && stage >= 2 {
                128
            } else {
                0
            },
            graze: 0,
            deaths: 0,
            bombs_used: 0,
            replay_event_flags: 0,
            last_replay_event_flags: 0,
            graze_in_stage: 0,
            point_items: 0,
            point_items_stage: 0,
            extends_from_points: 0,
            next_extend_points: Self::next_extend_threshold(difficulty, 0),
            cherry,
            cherry_max,
            cherry_plus: 0,
            border_timer: 0,
            rank: initial_rank,
            subrank: 0,
            practice,
            finished: false,
            total_play_time: 0,
            stage_frame: 0,
            boss_life_markers: 0,
            power_item_count_for_score: 0,
            spell_cards_captured: 0,
            pending_status_popup: None,
        }
    }

    #[must_use]
    pub fn stage_label(&self) -> String {
        match self.stage {
            7 => "EXTRA".to_owned(),
            8 => "PHANTASM".to_owned(),
            n => format!("{n}"),
        }
    }

    pub fn add_score(&mut self, pts: u64) {
        // `GameManager::AddScore(int points)` (`gamemanager.h:137`):
        // `this->stats->score += points / 10;` (`stats->score` counts in tens).
        let quantized = (pts / 10) * 10;
        self.score = self.score.saturating_add(quantized).min(MAX_SCORE);
    }

    pub fn add_score_tag(&mut self, pts: u64, tag: &str) {
        if std::env::var_os("TH07_TRACE_SCORE").is_some() {
            eprintln!("SCORE\t{tag}\t{pts}");
        }
        self.add_score(pts);
    }

    /// Consumes the exact 2 `g_Rng.GetRandomU32InRange(100000)` draws performed
    /// by `GameManager::RerollChecksumKeys()` (`ascii.cpp:52-59`).
    pub fn reroll_checksum_keys_rng(rng: &mut Rng) {
        let _ = rng.get_random_u32_in_range(100_000);
        let _ = rng.get_random_u32_in_range(100_000);
    }

    /// Consumes the exact 5 `GetRandomU32InRange(100000)` + 3 `GetRandomF32ZeroToOne()`
    /// draws performed by `GameManager::RerollLifeChecksumKeys()` (`player.cpp:55-65`).
    pub fn reroll_life_checksum_keys_rng(rng: &mut Rng) {
        for _ in 0..5 {
            let _ = rng.get_random_u32_in_range(100_000);
        }
        for _ in 0..3 {
            let _ = rng.get_random_f32();
        }
    }

    /// `GameManager::OnUpdate` score roll (`GameManager.cpp:227-267`).
    pub fn update_gui_score(&mut self) {
        let mut target = (self.score / 10).min(999_999_999) as u32;
        if target < self.gui_score {
            self.score = u64::from(self.gui_score) * 10;
            target = self.gui_score;
        }
        if self.gui_score != target {
            let increment = ((target - self.gui_score) >> 5).clamp(1, 578_910);
            if self.gui_score_difference < increment {
                self.gui_score_difference = increment;
            }
            if self.gui_score.saturating_add(self.gui_score_difference) > target {
                self.gui_score_difference = target - self.gui_score;
            }
            self.gui_score = self.gui_score.saturating_add(self.gui_score_difference);
            if self.gui_score >= target {
                self.gui_score_difference = 0;
                self.gui_score = target;
            }
            if self.hi_score / 10 < u64::from(self.gui_score) {
                self.hi_score = u64::from(self.gui_score) * 10;
                self.high_score_num_continues = self.num_retries;
            }
        }
    }

    /// `ContinueMenu::OnUpdate` continue path (`AsciiManager.cpp:969-1007`):
    /// increments `numRetries`, resets the score to the retry count, restores
    /// lives/bombs/power/graze/point-item counters and resets cherry to
    /// `cherryStart` (normalized to 0 in this port).
    pub fn apply_retry_continue(&mut self, life_count: u8, initial_bombs: i32) {
        self.num_retries = self.num_retries.wrapping_add(1);
        // Rust `GameState::score` uses 10x internal `globals->score` units.
        self.score = u64::from(self.num_retries).saturating_mul(10);
        self.gui_score = self.num_retries;
        self.gui_score_difference = 0;
        self.lives = i32::from(life_count);
        self.bombs = initial_bombs;
        self.graze_in_stage = 0;
        self.point_items_stage = 0;
        self.point_items = 0;
        self.power = 0;
        self.extends_from_points = 0;
        self.next_extend_points = 50;
        self.cherry = 0;
    }

    /// Exact port of `GameManager::AddCherry` (`GameManager.cpp:933-945`),
    /// including the `ShowStatusPopup(cherry, 3)` call when it first reaches
    /// `cherryMax`.
    pub fn add_cherry(&mut self, amount: i32) {
        let old_cherry = self.cherry;
        self.cherry += amount;
        if self.cherry > self.cherry_max {
            self.cherry = self.cherry_max;
        }
        if self.cherry >= self.cherry_max && old_cherry != self.cherry {
            self.pending_status_popup = Some((self.cherry, 3));
        }
    }

    /// Exact port of `GameManager::IncreaseCherry` (`GameManager.cpp:948-958`):
    /// no status popup is shown.
    pub fn increase_cherry(&mut self, amount: i32) {
        self.cherry += amount;
        if self.cherry > self.cherry_max {
            self.cherry = self.cherry_max;
        }
    }

    /// Exact port of `GameManager::IncreaseCherryMax` (`GameManager.cpp:959-966`).
    pub fn increase_cherry_max(&mut self, amount: i32) {
        self.cherry_max = self.cherry_max.saturating_add(amount).clamp(0, 9_999_990);
    }

    /// Exact port of `GameManager::AddCherryPlus` (`GameManager.cpp:909-930`).
    /// Returns `true` if Supernatural Border just activated on this call.
    pub fn add_cherry_plus(&mut self, amount: i32) -> bool {
        let old_cherry = self.cherry;
        self.cherry += amount;
        if self.cherry > self.cherry_max {
            self.cherry = self.cherry_max;
        }
        let mut activated = false;
        if amount > 0 && self.border_timer == 0 {
            self.cherry_plus += amount;
            if self.cherry_plus >= CHERRY_PLUS_MAX {
                // `GameManager.cpp:920-924`: clamp to cherryStart + 50000 and
                // call `g_Player.ActivateBorder()`.
                self.cherry_plus = CHERRY_PLUS_MAX;
                self.border_timer = BORDER_DURATION_FRAMES;
                activated = true;
            }
        }
        if self.cherry >= self.cherry_max && old_cherry != self.cherry {
            self.pending_status_popup = Some((self.cherry, 3));
        }
        activated
    }

    /// `GameManager::AddSubRank` (`gamemanager.cpp`): adds hundredths to the
    /// rank, clamping at the difficulty's max.
    pub fn add_sub_rank(&mut self, amount: i32) {
        let max_rank = RANK_ARRAY[self.difficulty as usize][2];
        self.subrank = self.subrank.saturating_add(amount);
        while self.subrank >= 100 {
            self.rank += 1;
            self.subrank -= 100;
        }
        if self.rank > max_rank {
            self.rank = max_rank;
        }
    }

    /// `GameManager::SubSubRank` (`gamemanager.cpp`): subtracts hundredths
    /// from the rank, clamping at the difficulty's min.
    pub fn sub_sub_rank(&mut self, amount: i32) {
        let min_rank = RANK_ARRAY[self.difficulty as usize][1];
        self.subrank = self.subrank.saturating_sub(amount);
        while self.subrank < 0 {
            self.rank -= 1;
            self.subrank += 100;
        }
        if self.rank < min_rank {
            self.rank = min_rank;
        }
    }


    /// Exact point-item extend thresholds from `ItemManager.cpp:288-314`.
    #[must_use]
    pub const fn next_extend_threshold(difficulty: Difficulty, extends: i32) -> i32 {
        if matches!(difficulty, Difficulty::Extra | Difficulty::Phantasm) {
            match extends {
                0 => 200,
                1 => 500,
                n => (n - 2) * 500 + 800,
            }
        } else if extends < 3 {
            extends * 75 + 50
        } else if extends < 5 {
            (extends - 3) * 150 + 300
        } else {
            (extends - 5) * 200 + 800
        }
    }

    /// Called when collecting a blue Point item with a precomputed score
    /// (`ItemManager.cpp:251-324`), triggering TH07 point extends.
    pub fn collect_point_item_with_score(&mut self, pts: u64) -> bool {
        self.point_items += 1;
        self.point_items_stage += 1;
        self.add_score(pts);

        let mut extended = false;
        // `ItemManager.cpp:284`: once `MSG_STAGERESULTS` on stage 6/Extra/
        // Phantasm sets `extendsFromPointItems = -1`, point extends are disabled.
        if self.extends_from_points >= 0 {
            while self.point_items >= self.next_extend_points {
                if self.extend_from_points() {
                    extended = true;
                }
                self.extends_from_points += 1;
                self.next_extend_points =
                    Self::next_extend_threshold(self.difficulty, self.extends_from_points);
            }
        }
        extended
    }

    /// Called when collecting a blue Point item; triggers TH07 point extends
    /// matching `ItemManager.cpp:288-314`.
    pub fn collect_point_item(&mut self, at_poc: bool) -> bool {
        let pts = if at_poc {
            (self.cherry_max as u64).max(10_000)
        } else {
            ((self.cherry_max as u64) / 2).max(5_000)
        };
        self.collect_point_item_with_score(pts)
    }

    /// Exact port of `GameManager::ExtendFromPoints` (`GameManager.cpp:96-115`).
    pub fn extend_from_points(&mut self) -> bool {
        if self.lives < 8 {
            self.lives += 1;
            self.add_sub_rank(200);
            true
        } else if self.bombs < 8 {
            self.bombs += 1;
            self.add_sub_rank(200);
            true
        } else {
            false
        }
    }

    /// Ticks Supernatural Border timer; returns `true` if the border finished
    /// naturally (`Player::BreakBorderNaturally`, `Player.cpp:1994-2005`).
    pub fn tick_border(&mut self) -> bool {
        if self.border_timer > 0 {
            self.border_timer -= 1;
            if self.border_timer == 0 {
                self.increase_cherry_max(10_000);
                self.increase_cherry(10_000);
                let bonus = (self.cherry as u64).saturating_mul(10);
                self.add_score(bonus);
                self.cherry_plus = 0;
                return true;
            }
        }
        false
    }
}

/// `enum ItemType` (`ItemManager.hpp:7-20`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Power,
    Point,
    BigPower,
    Bomb,
    FullPower,
    Life,
    PointBullet,
    Cherry,
    CherrySmall,
    Star,
}

impl ItemKind {
    /// Maps an ECL / drop-table item type id (`0..=9`) to an item kind.
    #[must_use]
    pub const fn from_id(id: i32) -> Self {
        match id {
            0 => Self::Power,
            1 => Self::Point,
            2 => Self::BigPower,
            3 => Self::Bomb,
            4 => Self::FullPower,
            5 => Self::Life,
            6 => Self::PointBullet,
            7 => Self::Cherry,
            8 => Self::CherrySmall,
            _ => Self::Star,
        }
    }

    /// Numeric item type used by item scripts (`ANM_SCRIPT_BULLETS_ITEM_*`).
    #[must_use]
    pub const fn id(self) -> i32 {
        match self {
            Self::Power => 0,
            Self::Point => 1,
            Self::BigPower => 2,
            Self::Bomb => 3,
            Self::FullPower => 4,
            Self::Life => 5,
            Self::PointBullet => 6,
            Self::Cherry => 7,
            Self::CherrySmall => 8,
            Self::Star => 9,
        }
    }
}

/// `enum ItemState` (`ItemManager.hpp:22-29`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemState {
    Default,
    AutoCollect,
    MoveRandom,
}

/// `ANM_SCRIPT_BULLETS_ITEM_SPAWN_ARRAY` (`ANM_OFFSET_BULLETS_1 + 28`)
/// relative to the `etama.anm` load base `ANM_OFFSET_BULLETS`.
pub const ITEM_ETAMA_SCRIPT_BASE: u32 = 0x2c4 - 0x200;

/// Port of `struct Item` (`ItemManager.hpp:31-58`), using screen-space `(x, y)`.
#[derive(Clone, Debug)]
pub struct Item {
    pub kind: ItemKind,
    pub x: f32,
    pub y: f32,
    /// Playfield-local item coordinates matching C++ `Item::pos`.
    pub(crate) local_x: f32,
    pub(crate) local_y: f32,
    pub vx: f32,
    pub vy: f32,
    pub target_x: f32,
    pub target_y: f32,
    pub(crate) local_target_x: f32,
    pub(crate) local_target_y: f32,
    pub(crate) local_start_x: f32,
    pub(crate) local_start_y: f32,
    pub timer: i32,
    pub timer_sub: f32,
    pub state: ItemState,
    /// `Item::autoCollect` (set while the Supernatural Border drains items).
    pub auto_collect: bool,
    pub is_onscreen: bool,
    pub active: bool,
    /// `Item::sprite`: `etama.anm` item spawn script `28 + itemType`.
    pub sprite: AnmVm,
    /// Set once the spawn script has been executed immediately.
    pub sprite_started: bool,
    /// Slot in the fixed `ItemManager::items[0..0x44c]` ring pool.
    pub slot: u16,
}

impl Item {
    /// Fresh item slot with `ItemManager::SpawnItem`'s initial velocity.
    #[must_use]
    pub fn new(kind: ItemKind, x: f32, y: f32) -> Self {
        let mut sprite = AnmVm::with_script(
            "etama.anm",
            ITEM_ETAMA_SCRIPT_BASE + kind.id() as u32,
        );
        sprite.z_write_disable = true;
        Self {
            kind,
            x,
            y,
            local_x: x - crate::gui::PLAYFIELD_X,
            local_y: y - crate::gui::PLAYFIELD_Y,
            vx: 0.0,
            vy: -2.2,
            target_x: 0.0,
            target_y: 0.0,
            local_target_x: 0.0,
            local_target_y: 0.0,
            local_start_x: 0.0,
            local_start_y: 0.0,
            timer: 0,
            timer_sub: 0.0,
            state: ItemState::Default,
            auto_collect: false,
            is_onscreen: true,
            active: true,
            sprite,
            sprite_started: false,
            slot: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PetalParticle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub size: f32,
    pub life: i32,
    pub max_life: i32,
    pub color: u32,
}

/// Safe subset of `GameStats` (`gamemanager.h`) holding the checksum keys and
/// values used by `GameManager::RerollLifeChecksumKeys`,
/// `GameManager::RerollChecksumKeys` (`ascii.cpp`) and
/// `RerollStatsChecksumKeys` (`gamemanager.cpp`).
#[derive(Clone, Debug, PartialEq)]
pub struct GameStatsChecksum {
    pub graze_count: i32,
    pub life_checksum_keys: [u32; 7],
    pub deaths: f32,
    pub checksum_keys_d: [i32; 8],
    pub stats_checksum_keys_a: [f32; 2],
    pub stats_checksum_keys_b: [f32; 2],
    pub lives: f32,
    pub bombs: f32,
    pub bombs_used: f32,
    pub life_checksum_keys_f: [f32; 3],
    pub power: f32,
    pub stats_checksum_keys_c: [f32; 2],
    pub checksum_keys_e: [u32; 5],
    pub checksum: i32,
    pub computed_checksum: i32,
    pub checksum_value: f32,
}

impl Default for GameStatsChecksum {
    fn default() -> Self {
        Self {
            graze_count: 0,
            life_checksum_keys: [0; 7],
            deaths: 0.0,
            checksum_keys_d: [0; 8],
            stats_checksum_keys_a: [0.0; 2],
            stats_checksum_keys_b: [0.0; 2],
            lives: 0.0,
            bombs: 0.0,
            bombs_used: 0.0,
            life_checksum_keys_f: [0.0; 3],
            power: 0.0,
            stats_checksum_keys_c: [0.0; 2],
            checksum_keys_e: [0; 5],
            checksum: 0,
            computed_checksum: 0,
            checksum_value: 0.0,
        }
    }
}

impl GameStatsChecksum {
    fn next_key_u32(rng: &mut Rng) -> u32 {
        rng.get_random_u32_in_range(100_000) + 6543
    }

    fn next_key_f32(rng: &mut Rng) -> f32 {
        rng.get_random_f32() * 100_000.0 + 6543.0
    }

    /// `GameManager::RerollLifeChecksumKeys` (`player.cpp`): rerolls
    /// `lifeChecksumKeys[0..5]` and all three `lifeChecksumKeysF` values.
    pub fn reroll_life_checksum_keys(&mut self, rng: &mut Rng) {
        for key in &mut self.life_checksum_keys[..5] {
            *key = Self::next_key_u32(rng);
        }
        for key in &mut self.life_checksum_keys_f {
            *key = Self::next_key_f32(rng);
        }
    }

    /// `GameManager::RerollChecksumKeys` (`ascii.cpp`): rerolls the two
    /// active keys, sets `checksum`, then fills computed checksum/value.
    pub fn reroll_checksum_keys(
        &mut self,
        rng: &mut Rng,
        compute_checksum: impl FnOnce(&Self) -> i32,
    ) {
        self.life_checksum_keys[2] = Self::next_key_u32(rng);
        self.checksum_keys_d[3] = Self::next_key_u32(rng) as i32;
        self.checksum = self.life_checksum_keys[2] as i32;
        let sum = compute_checksum(self);
        self.computed_checksum = sum;
        self.checksum_value = sum as f32 + self.checksum_keys_d[3] as f32;
    }

    /// `GameManager::SetBombs` (`ascii.cpp`): keeps the keys but refreshes
    /// checksum fields.
    pub fn set_bombs_checksum(&mut self, compute_checksum: impl FnOnce(&Self) -> i32) {
        self.checksum = self.life_checksum_keys[2] as i32;
        let sum = compute_checksum(self);
        self.computed_checksum = sum;
        self.checksum_value = sum as f32 + self.checksum_keys_d[3] as f32;
    }

    fn checksum_stats_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(120);
        for key in self.life_checksum_keys {
            bytes.extend_from_slice(&key.to_le_bytes());
        }
        bytes.extend_from_slice(&self.deaths.to_le_bytes());
        for key in self.stats_checksum_keys_a {
            bytes.extend_from_slice(&key.to_le_bytes());
        }
        bytes.extend_from_slice(&self.lives.to_le_bytes());
        for key in self.stats_checksum_keys_b {
            bytes.extend_from_slice(&key.to_le_bytes());
        }
        bytes.extend_from_slice(&self.bombs.to_le_bytes());
        bytes.extend_from_slice(&self.bombs_used.to_le_bytes());
        for key in self.life_checksum_keys_f {
            bytes.extend_from_slice(&key.to_le_bytes());
        }
        bytes.extend_from_slice(&self.power.to_le_bytes());
        for key in self.stats_checksum_keys_c {
            bytes.extend_from_slice(&key.to_le_bytes());
        }
        bytes.extend_from_slice(&self.graze_count.to_le_bytes());
        for key in self.checksum_keys_d {
            bytes.extend_from_slice(&key.to_le_bytes());
        }
        bytes
    }

    /// `GameManager::ComputeChecksum` (`gamemanager.cpp`): sums the stats
    /// range from `lifeChecksumKeys` through `checksum`, then the 5
    /// `checksumKeysE` dwords, saved config and app controller config.
    pub fn compute_checksum(
        &mut self,
        saved_config: &[u8; 0x38],
        controller_mapping: &[u8; 0x38],
    ) -> i32 {
        let mut sum = checksum_bytes(
            &self.checksum_stats_bytes(),
            &mut self.checksum,
            self.checksum_keys_e[2],
        );
        let mut e_bytes = Vec::with_capacity(20);
        for key in self.checksum_keys_e {
            e_bytes.extend_from_slice(&key.to_le_bytes());
        }
        sum = sum.wrapping_add(checksum_bytes(
            &e_bytes,
            &mut self.checksum,
            self.checksum_keys_e[2],
        ));
        sum = sum.wrapping_add(checksum_bytes(
            saved_config,
            &mut self.checksum,
            self.checksum_keys_e[2],
        ));
        sum = sum.wrapping_add(checksum_bytes(
            controller_mapping,
            &mut self.checksum,
            self.checksum_keys_e[2],
        ));
        sum
    }

    /// `GameManager::ChecksumMismatch` (`stage.cpp`): the checksum must equal
    /// the active key plus keyE[2] for every summed byte, and `checksumValue`
    /// must equal `computedChecksum + checksumKeysD[3]`.
    #[must_use]
    pub fn checksum_mismatch(&self) -> bool {
        let total_bytes = 120 + 20 + 0x38 + 0x38;
        let expected = self.life_checksum_keys[2]
            .wrapping_add(self.checksum_keys_e[2].wrapping_mul(total_bytes as u32))
            as i32;
        self.checksum != expected
            || self
                .computed_checksum
                .wrapping_add(self.checksum_keys_d[3])
                != self.checksum_value as i32
    }

    /// `RerollStatsChecksumKeys` (`gamemanager.cpp`): rerolls every checksum
    /// key in the exact C++ order and recomputes the checksum value.
    pub fn reroll_stats_checksum_keys(
        &mut self,
        rng: &mut Rng,
        compute_checksum: impl FnOnce(&Self) -> i32,
    ) {
        self.graze_count = Self::next_key_u32(rng) as i32;
        for key in &mut self.life_checksum_keys {
            *key = Self::next_key_u32(rng);
        }
        for key in &mut self.checksum_keys_d {
            *key = Self::next_key_u32(rng) as i32;
        }
        for key in &mut self.stats_checksum_keys_a {
            *key = Self::next_key_f32(rng);
        }
        for key in &mut self.stats_checksum_keys_b {
            *key = Self::next_key_f32(rng);
        }
        for key in &mut self.life_checksum_keys_f {
            *key = Self::next_key_f32(rng);
        }
        for key in &mut self.stats_checksum_keys_c {
            *key = Self::next_key_f32(rng);
        }
        for key in &mut self.checksum_keys_e {
            *key = Self::next_key_u32(rng);
        }
        self.checksum = self.life_checksum_keys[2] as i32;
        let sum = compute_checksum(self);
        self.computed_checksum = sum;
        self.checksum_value = sum as f32 + self.checksum_keys_d[3] as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_continue_resets_game_state_matching_continue_menu_cpp() {
        let mut st = GameState {
            score: 12_345_670,
            lives: 0,
            bombs: 0,
            power: 64,
            graze: 500,
            graze_in_stage: 120,
            point_items: 80,
            point_items_stage: 7,
            extends_from_points: 2,
            next_extend_points: 200,
            cherry: 30_000,
            cherry_plus: 12_000,
            ..GameState::default()
        };
        st.apply_retry_continue(2, 3);
        assert_eq!(st.num_retries, 1);
        assert_eq!(st.score, 10);
        assert_eq!(st.lives, 2);
        assert_eq!(st.bombs, 3);
        assert_eq!(st.power, 0);
        assert_eq!(st.graze, 500);
        assert_eq!(st.graze_in_stage, 0);
        assert_eq!(st.point_items, 0);
        assert_eq!(st.point_items_stage, 0);
        assert_eq!(st.extends_from_points, 0);
        assert_eq!(st.next_extend_points, 50);
        assert_eq!(st.cherry, 0);
        assert_eq!(st.cherry_plus, 12_000);
        st.apply_retry_continue(2, 3);
        assert_eq!(st.num_retries, 2);
        assert_eq!(st.score, 20);
    }

    #[test]
    fn supernatural_border_activates_at_50000_cherry_plus() {
        let mut st = GameState::default();
        assert!(!st.add_cherry_plus(49_999));
        assert_eq!(st.border_timer, 0);
        assert!(st.add_cherry_plus(1));
        assert_eq!(st.border_timer, 540);
        assert_eq!(st.cherry_plus, 50_000);
        for _ in 0..539 {
            assert!(!st.tick_border());
        }
        assert!(st.tick_border());
        assert_eq!(st.cherry_max, 210_000);
        assert_eq!(st.cherry, 60_000);
        assert_eq!(st.score, 600_000);
        assert_eq!(st.cherry_plus, 0);
    }

    #[test]
    fn initial_cherry_and_power_match_game_manager_added_callback() {
        for (difficulty, max) in [
            (Difficulty::Easy, 200_000),
            (Difficulty::Normal, 200_000),
            (Difficulty::Hard, 250_000),
            (Difficulty::Lunatic, 300_000),
        ] {
            let st = GameState::new(difficulty, ShotType::ReimuA, 1, false);
            assert_eq!((st.cherry, st.cherry_max), (0, max));
            assert_eq!(st.power, 0);
        }
        let extra = GameState::new(Difficulty::Extra, ShotType::ReimuA, 7, false);
        assert_eq!((extra.cherry, extra.cherry_max), (200_000, 400_000));
        assert_eq!(extra.power, 0, "Extra normal runs start at 0 power");
        let phantasm = GameState::new(Difficulty::Phantasm, ShotType::ReimuA, 8, false);
        assert_eq!((phantasm.cherry, phantasm.cherry_max), (300_000, 400_000));
        assert_eq!(phantasm.power, 0, "Phantasm normal runs start at 0 power");

        let practice1 = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, true);
        assert_eq!(practice1.power, 0, "practice stage 1 keeps 0 power");
        assert_eq!((practice1.cherry, practice1.cherry_max), (0, 200_000));
        let practice2 = GameState::new(Difficulty::Normal, ShotType::ReimuA, 2, true);
        assert_eq!(practice2.power, 128);
        assert_eq!((practice2.cherry, practice2.cherry_max), (200_000, 200_000));
        let practice3 = GameState::new(Difficulty::Hard, ShotType::ReimuA, 3, true);
        assert_eq!((practice3.cherry, practice3.cherry_max), (300_000, 300_000));
        let practice4 = GameState::new(Difficulty::Hard, ShotType::ReimuA, 4, true);
        assert_eq!((practice4.cherry, practice4.cherry_max), (350_000, 350_000));
        let practice5 = GameState::new(Difficulty::Lunatic, ShotType::ReimuA, 5, true);
        assert_eq!((practice5.cherry, practice5.cherry_max), (450_000, 450_000));
        let practice6 = GameState::new(Difficulty::Lunatic, ShotType::ReimuA, 6, true);
        assert_eq!((practice6.cherry, practice6.cherry_max), (500_000, 500_000));
    }

    #[test]
    fn point_item_extend_thresholds() {
        let mut st = GameState::default();
        let start_lives = st.lives;
        let start_rank = st.rank;
        for _ in 0..49 {
            assert!(!st.collect_point_item(true));
        }
        assert!(st.collect_point_item(true));
        assert_eq!(st.lives, start_lives + 1);
        assert_eq!(st.rank, start_rank + 2);
        assert_eq!(st.subrank, 0);
        assert_eq!(st.next_extend_points, 125);
        assert_eq!(GameState::next_extend_threshold(Difficulty::Normal, 6), 1000);
        assert_eq!(GameState::next_extend_threshold(Difficulty::Extra, 0), 200);
        assert_eq!(GameState::next_extend_threshold(Difficulty::Extra, 1), 500);
        assert_eq!(GameState::next_extend_threshold(Difficulty::Phantasm, 2), 800);
        assert_eq!(GameState::next_extend_threshold(Difficulty::Phantasm, 3), 1300);
    }

    #[test]
    fn extend_from_points_awards_bomb_when_lives_full() {
        let mut st = GameState {
            lives: 8,
            bombs: 3,
            ..Default::default()
        };
        let start_rank = st.rank;
        assert!(st.extend_from_points());
        assert_eq!(st.lives, 8);
        assert_eq!(st.bombs, 4);
        assert_eq!(st.rank, start_rank + 2);
        assert_eq!(st.subrank, 0);
        st.bombs = 8;
        assert!(!st.extend_from_points());
    }

    #[test]
    fn subrank_and_cherry_match_game_manager_cpp() {
        let mut st = GameState {
            rank: 31,
            ..Default::default()
        };
        st.add_sub_rank(250);
        assert_eq!(st.rank, 32);
        assert_eq!(st.subrank, 50);

        st.rank = 10;
        st.subrank = 10;
        st.sub_sub_rank(50);
        assert_eq!(st.rank, 10);
        assert_eq!(st.subrank, 60);

        // AddCherryPlus raises cherry as well, clamped to cherry_max.
        assert!(!st.add_cherry_plus(12_000));
        assert_eq!(st.cherry, 12_000);
        assert_eq!(st.cherry_plus, 12_000);
        st.add_cherry(1_000_000);
        assert_eq!(st.cherry, st.cherry_max);
        st.increase_cherry_max(99_999_999);
        assert_eq!(st.cherry_max, 9_999_990);
    }

    #[test]
    fn is_in_bounds_matches_game_manager_cpp() {
        assert!(is_in_bounds(192.0, 224.0, 16.0, 16.0));
        assert!(is_in_bounds(-8.0, 0.0, 16.0, 16.0));
        assert!(!is_in_bounds(-8.1, 0.0, 16.0, 16.0));
        assert!(is_in_bounds(392.0, 456.0, 16.0, 16.0));
        assert!(!is_in_bounds(392.1, 448.0, 16.0, 16.0));
        assert_eq!(RANK_ARRAY[Difficulty::Normal as usize], [16, 10, 32]);
    }

    #[test]
    fn gui_score_roll_and_high_score_continues_match_game_manager_cpp() {
        let mut st = GameState {
            num_retries: 2,
            ..GameState::default()
        };
        st.add_score(3_200_000);
        assert_eq!(st.score, 3_200_000);
        st.update_gui_score();
        // target internal = 320000; increment = 320000 >> 5 = 10000.
        assert_eq!(st.gui_score, 10_000);
        assert_eq!(st.gui_score_difference, 10_000);
        let mut guard = 0;
        while st.gui_score < 320_000 && guard < 100 {
            st.update_gui_score();
            guard += 1;
        }
        assert_eq!(st.gui_score, 320_000);
        assert_eq!(st.hi_score, 3_200_000);
        assert_eq!(st.high_score_num_continues, 2);

        // Retry continue resets guiScore to numRetries internal.
        st.apply_retry_continue(2, 2);
        assert_eq!(st.num_retries, 3);
        assert_eq!(st.score, 30);
        assert_eq!(st.gui_score, 3);
        assert_eq!(st.gui_score_difference, 0);
    }

    #[test]
    fn negative_extends_from_points_disables_point_item_extends() {
        let mut st = GameState {
            point_items: 500,
            next_extend_points: 50,
            extends_from_points: -1,
            lives: 2,
            ..GameState::default()
        };
        assert!(!st.collect_point_item_with_score(50_000));
        assert_eq!(st.lives, 2);
        assert_eq!(st.extends_from_points, -1);
        assert_eq!(st.point_items, 501);
    }

    #[test]
    fn checksum_bytes_play_area_counter_and_subrank_names_match_cirno() {
        let mut checksum = 5;
        let sum = checksum_bytes(&[1, 2, 3], &mut checksum, 10);
        assert_eq!(sum, 6);
        assert_eq!(checksum, 35);
        assert!(is_in_play_area(0.0, 0.0, 16.0, 16.0));
        assert!(is_in_play_area(392.0, 0.0, 16.0, 16.0));
        assert!(!is_in_play_area(392.1, 0.0, 16.0, 16.0));
        let mut count = MAX_STAT_COUNTER - 1;
        increment_stat_counter(&mut count, 5);
        assert_eq!(count, MAX_STAT_COUNTER);
        increment_stat_counter(&mut count, 5);
        assert_eq!(count, MAX_STAT_COUNTER);

        let mut st = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        let rank = st.rank;
        st.add_sub_rank(150);
        assert_eq!(st.rank, rank + 1);
        assert_eq!(st.subrank, 50);
        st.sub_sub_rank(150);
        assert_eq!(st.rank, rank);
        assert_eq!(st.subrank, 0);
    }

    #[test]
    fn checksum_key_rerolls_follow_cirno_order() {
        let mut keys = GameStatsChecksum::default();
        let mut rng = Rng::new(0x1234);
        let mut seen_checksum = 0;
        keys.reroll_stats_checksum_keys(&mut rng, |s| {
            seen_checksum = s.checksum;
            777
        });
        assert_eq!(seen_checksum, keys.life_checksum_keys[2] as i32);
        assert_eq!(keys.computed_checksum, 777);
        assert_eq!(keys.checksum_value, 777.0 + keys.checksum_keys_d[3] as f32);

        let mut check = Rng::new(0x1234);
        assert_eq!(
            keys.graze_count,
            (check.get_random_u32_in_range(100_000) + 6543) as i32
        );
        for &actual in &keys.life_checksum_keys {
            assert_eq!(actual, check.get_random_u32_in_range(100_000) + 6543);
        }
        for &actual in &keys.checksum_keys_d {
            assert_eq!(
                actual,
                (check.get_random_u32_in_range(100_000) + 6543) as i32
            );
        }
        for &actual in &keys.stats_checksum_keys_a {
            assert_eq!(actual, check.get_random_f32() * 100_000.0 + 6543.0);
        }
        let mut life = GameStatsChecksum::default();
        let mut life_rng = Rng::new(7);
        life.reroll_life_checksum_keys(&mut life_rng);
        let mut life_check = Rng::new(7);
        for &actual in &life.life_checksum_keys[..5] {
            assert_eq!(actual, life_check.get_random_u32_in_range(100_000) + 6543);
        }
        assert_eq!(life.life_checksum_keys[5], 0);
        for &actual in &life.life_checksum_keys_f {
            assert_eq!(actual, life_check.get_random_f32() * 100_000.0 + 6543.0);
        }
        let mut reroll_rng = Rng::new(9);
        let before = keys.life_checksum_keys[0];
        keys.reroll_checksum_keys(&mut reroll_rng, |s| s.life_checksum_keys[2] as i32);
        assert_eq!(keys.life_checksum_keys[0], before);
        assert_eq!(keys.computed_checksum, keys.life_checksum_keys[2] as i32);
        assert_eq!(
            keys.checksum_value,
            keys.computed_checksum as f32 + keys.checksum_keys_d[3] as f32
        );

        let saved = [3u8; 0x38];
        let mapping = [5u8; 0x38];
        let sum = keys.compute_checksum(&saved, &mapping);
        keys.computed_checksum = sum;
        keys.checksum_value = sum as f32 + keys.checksum_keys_d[3] as f32;
        assert!(!keys.checksum_mismatch());
        keys.checksum ^= 1;
        assert!(keys.checksum_mismatch());
    }
}
