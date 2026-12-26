//! `Cirno-Labs/th07/src/gui.cpp` / `gui.h`: front-end HUD, spellcard/boss
//! gauges, popups, and the dialogue (`MSG`) VM and rendering.

pub mod dialogue;
pub mod msg_parser;

use crate::spriteengine::{draw_colored_quad, global_anm, AnmManager, AnmVm};
use crate::ascii::draw_ascii_string;
use crate::gamemanager::GameState;
use crate::player::BorderState;
use crate::sound::global_sound;

pub const PLAYFIELD_X: f32 = 32.0;
pub const PLAYFIELD_Y: f32 = 16.0;
pub const PLAYFIELD_W: f32 = 384.0;
pub const PLAYFIELD_H: f32 = 448.0;

/// Official `g_SpellcardTimeColors[4]` table (`Gui.cpp:22`).
pub const SPELLCARD_TIME_COLORS: [u32; 4] = [
    0xffa0_d0ff,
    0xffa0_80ff,
    0xffe0_80c0,
    0xffff_4040,
];

/// Returns the ARGB timer color for the remaining spellcard seconds (`Gui.cpp:22`).
#[must_use]
pub const fn spellcard_timer_color(secs: i32) -> u32 {
    if secs < 5 {
        SPELLCARD_TIME_COLORS[3]
    } else if secs < 10 {
        SPELLCARD_TIME_COLORS[2]
    } else if secs < 20 {
        SPELLCARD_TIME_COLORS[1]
    } else {
        SPELLCARD_TIME_COLORS[0]
    }
}

/// Maps a boss name to its exact sprite index inside `front.anm` entry 1
/// (`data/front/ename.png`), matching `some100/th07/src/th07/Gui.hpp`.
#[must_use]
pub fn boss_name_sprite_id(name: &str) -> Option<i32> {
    match name {
        "Cirno" => Some(0),
        "Letty Whiterock" => Some(1),
        "Chen" => Some(3),
        "Alice Margatroid" => Some(5),
        "Lily White" => Some(6),
        "Prismriver Sisters" => Some(7),
        "Youmu Konpaku" => Some(9),
        "Yuyuko Saigyouji" => Some(11),
        "Ran Yakumo" => Some(13),
        "Yukari Yakumo" => Some(15),
        _ => None,
    }
}

/// Live spellcard capture stats passed to the HUD capture-bonus digits.
#[derive(Clone, Copy, Debug, Default)]
pub struct SpellcardBannerStats {
    pub remaining_bonus: i32,
    pub successes: i32,
    pub attempts: i32,
}

/// `GuiFormattedText` (`Gui.hpp:111-117`): transient HUD message state.
#[derive(Clone, Copy, Debug, Default)]
pub struct GuiFormattedText {
    pub pos: [f32; 2],
    pub fmt_arg: i32,
    pub display_arg: i32,
    pub timer: i32,
}

/// Persistent `GuiImpl::vms0[14]` state for the in-game frame/bezel.
///
/// `front.anm` scripts 0..13 drive the two logo panels (0/1), the sidebar
/// labels (2..8), life/bomb icons (9/10), the boss name banner (11), the
/// tiled purple backdrop (12), and the 128x16 border strip (13).
pub struct GuiHud {
    pub vms0: Vec<AnmVm>,
    pub frame_counter: i32,
    pub boss_present: bool,
    pub boss_bar_state: i32,
    pub boss_bar_alpha: u32,
    pub boss_bar: f32,
    pub boss_bar_eased: f32,
    /// `Gui::bossLives`, `bossTimer`, `lastDrawnBossTimer`.
    pub boss_lives: i32,
    pub boss_timer: i32,
    pub last_drawn_boss_timer: i32,
    /// `Gui::sectionStarts[8]`, `sectionEnds[8]`, `sectionColors[8]`.
    pub section_starts: [f32; 8],
    pub section_ends: [f32; 8],
    pub section_colors: [i32; 8],
    /// `Gui::bossHealth[8]` (`ECL_SET_BOSS_HEALTH` segments).
    pub boss_health: [f32; 8],
    /// `Gui::bossHealthEased[8]`.
    pub boss_health_eased: [f32; 8],
    /// `Gui::bossColor[8]`.
    pub boss_color: [u32; 8],
    /// `Gui::spellcardSecondsRemaining` / `lastSpellcardSecondsRemaining`.
    pub spellcard_seconds_remaining: i32,
    pub last_spellcard_seconds_remaining: i32,
    /// `GuiImpl::bonusScore`.
    pub bonus_score: GuiFormattedText,
    /// `GuiImpl::statusPopup`.
    pub status_popup: GuiFormattedText,
    /// `GuiImpl::spellCardBonus`.
    pub spell_card_bonus: GuiFormattedText,
    /// `AsciiManager::cherryGauge` (script 4).
    pub cherry_gauge: AnmVm,
    /// `AsciiManager::cherryBorderActive` (script 5).
    pub cherry_border_active: AnmVm,
    /// `AsciiManager::bossMarkers[4]` (script 6).
    pub boss_markers: [AnmVm; 4],
    /// `AsciiManager::bossDamageTint[4]`.
    pub boss_damage_tint: [i32; 4],
    /// `AsciiManager::uiFadeState`.
    pub ui_fade_state: i32,
    /// `GuiImpl::finishedStage` (0 = none, 1 = pending bonus, 2 = shown).
    pub finished_stage: i32,
    pub stage_clear_bonus: i32,
    pub clear_power: i32,
    pub clear_point_items: i32,
    pub clear_cherry_max: i32,
    pub clear_graze: i32,
    /// `GuiImpl` spellcard banner VMs (`face_*.anm`, `text.anm`, `ascii.anm`).
    pub face_anm: String,
    pub enemy_face_anm: String,
    pub stage_text_anm: String,
    /// `GuiImpl::stageTextVm[5]` (`std{N}txt.anm` scripts 0..4).
    pub stage_text_vms: Vec<AnmVm>,
    pub bomb_spellcard_portrait: AnmVm,
    pub bomb_spellcard_decor_left: AnmVm,
    pub bomb_spellcard_decor_right: AnmVm,
    pub bomb_spellcard_name: AnmVm,
    pub bomb_spellcard_name_bg: AnmVm,
    pub enemy_spellcard_portrait: AnmVm,
    pub enemy_spellcard_decor_up: AnmVm,
    pub enemy_spellcard_decor_down: AnmVm,
    pub enemy_spellcard_name: AnmVm,
    pub enemy_spellcard_name_bg: AnmVm,
    pub spellcard_bonus_indicator: AnmVm,
    pub capture_bonus_vm: AnmVm,
    pub bomb_spellcard_name_text: String,
    pub enemy_spellcard_name_text: String,
    pub bomb_name_bar_length: f32,
    pub spellcard_bar_length: f32,
}

impl Default for GuiHud {
    fn default() -> Self {
        Self::new()
    }
}

impl GuiHud {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vms0: Vec::new(),
            frame_counter: 0,
            boss_present: false,
            boss_bar_state: 0,
            boss_bar_alpha: 0,
            boss_bar: 0.0,
            boss_bar_eased: 0.0,
            boss_lives: 0,
            boss_timer: 0,
            last_drawn_boss_timer: 0,
            section_starts: [0.0; 8],
            section_ends: [0.0; 8],
            section_colors: [0; 8],
            boss_health: [0.0; 8],
            boss_health_eased: [0.0; 8],
            boss_color: [0; 8],
            spellcard_seconds_remaining: 0,
            last_spellcard_seconds_remaining: 0,
            bonus_score: GuiFormattedText::default(),
            status_popup: GuiFormattedText::default(),
            spell_card_bonus: GuiFormattedText::default(),
            cherry_gauge: AnmVm::default(),
            cherry_border_active: AnmVm::default(),
            boss_markers: std::array::from_fn(|_| AnmVm::default()),
            boss_damage_tint: [0; 4],
            ui_fade_state: 0,
            finished_stage: 0,
            stage_clear_bonus: 0,
            clear_power: 0,
            clear_point_items: 0,
            clear_cherry_max: 0,
            clear_graze: 0,
            face_anm: "face_rm00.anm".to_owned(),
            enemy_face_anm: "face_01_00.anm".to_owned(),
            stage_text_anm: "std1txt.anm".to_owned(),
            stage_text_vms: Vec::new(),
            bomb_spellcard_portrait: AnmVm::default(),
            bomb_spellcard_decor_left: AnmVm::default(),
            bomb_spellcard_decor_right: AnmVm::default(),
            bomb_spellcard_name: AnmVm::default(),
            bomb_spellcard_name_bg: AnmVm::default(),
            enemy_spellcard_portrait: AnmVm::default(),
            enemy_spellcard_decor_up: AnmVm::default(),
            enemy_spellcard_decor_down: AnmVm::default(),
            enemy_spellcard_name: AnmVm::default(),
            enemy_spellcard_name_bg: AnmVm::default(),
            spellcard_bonus_indicator: AnmVm::default(),
            capture_bonus_vm: AnmVm::default(),
            bomb_spellcard_name_text: String::new(),
            enemy_spellcard_name_text: String::new(),
            bomb_name_bar_length: 0.0,
            spellcard_bar_length: 0.0,
        }
    }

    /// `Gui::ShowBonusPopup` (`gui.cpp`).
    pub fn show_bonus_popup(&mut self, score: i32) {
        self.bonus_score = GuiFormattedText {
            pos: [416.0, 48.0],
            fmt_arg: score,
            display_arg: 1,
            timer: 0,
        };
    }

    /// `Gui::ShowFullPowerPopup` (`gui.cpp`).
    pub fn show_full_power_popup(&mut self, fmt_arg: i32, popup_type: i32) {
        self.status_popup = GuiFormattedText {
            pos: [416.0, 168.0],
            fmt_arg,
            display_arg: popup_type,
            timer: 0,
        };
    }

    /// `Gui::ShowSpellCardBonus` (`gui.cpp`).
    pub fn show_spell_card_bonus(&mut self, fmt_arg: i32) {
        self.spell_card_bonus = GuiFormattedText {
            pos: [224.0, 16.0],
            fmt_arg,
            display_arg: 1,
            timer: 0,
        };
    }

    /// `Gui::SetBossHealth` (`Gui.hpp:219-223`) plus `bossColor[idx]`.
    pub fn set_boss_health(&mut self, idx: usize, eased: f32, health: f32, color: u32) {
        if idx < 8 {
            self.boss_health_eased[idx] = eased;
            self.boss_health[idx] = health;
            self.boss_color[idx] = color;
        }
    }

    /// `Gui::IsBossPresent` (`gui.h`).
    #[must_use]
    pub const fn is_boss_present(&self) -> bool {
        self.boss_present
    }

    /// `Gui::SetBossTimer` (`gui.h`).
    pub fn set_boss_timer(&mut self, seconds: i32) {
        self.boss_timer = seconds;
    }

    /// `Gui::SetBossSection` (`gui.h`).
    pub fn set_boss_section(&mut self, idx: usize, end: f32, start: f32) {
        if idx < 8 {
            self.section_ends[idx] = end;
            self.section_starts[idx] = start;
        }
    }

    /// `Gui::SetBossSectionColor` (`gui.h`).
    pub fn set_boss_section_color(&mut self, idx: usize, color: i32) {
        if idx < 8 {
            self.section_colors[idx] = color;
        }
    }

    /// `Gui::SetBossLives` (`gui.h`).
    pub fn set_boss_lives(&mut self, lives: i32) {
        self.boss_lives = lives;
    }

    /// `EclManager.cpp:1700-1704`: `ECL_SET_LIFE` on boss 0 clears all
    /// segmented health-bar entries.
    pub fn clear_boss_health(&mut self) {
        self.boss_health_eased = [0.0; 8];
        self.boss_health = [0.0; 8];
    }

    /// Selects the character face and stage-face ANM files used by
    /// `ShowBombName` / `ShowSpellCardName`.
    pub fn configure_stage(&mut self, shot_type: crate::gamemanager::ShotType, stage: i32) {
        use crate::gamemanager::ShotType;
        self.face_anm = match shot_type {
            ShotType::ReimuA | ShotType::ReimuB => "face_rm00.anm",
            ShotType::MarisaA | ShotType::MarisaB => "face_mr00.anm",
            ShotType::SakuyaA | ShotType::SakuyaB => "face_sk00.anm",
        }
        .to_owned();
        self.enemy_face_anm = format!("face_{stage:02}_00.anm");
        self.stage_text_anm = format!("std{stage}txt.anm");
    }

    /// `MSG_MUSIC` (`Gui.cpp:956-978`): show the loaded BGM track on
    /// `stageTextVm[0]` using script 4 (or 5 on Stage 6).
    pub fn show_stage_music_text(
        &mut self,
        music_idx: i32,
        is_stage6: bool,
        anm: Option<&AnmManager>,
    ) {
        let key = self.stage_text_anm.clone();
        let script = if is_stage6 { 5 } else { 4 };
        if let Some(vm) = self.stage_text_vms.get_mut(0) {
            init_script_vm(vm, &key, script, anm);
            let base = anm
                .and_then(|m| m.entry_sprite_offset(&key, 0))
                .unwrap_or(0);
            vm.active_sprite_id = base + 3 + music_idx;
            vm.visible = true;
        }
    }

    /// `Gui::ShowBombName` (`gui.cpp`).
    pub fn show_bomb_name(
        &mut self,
        sprite: i32,
        name: &str,
        anm: Option<&AnmManager>,
    ) {
        let face = self.face_anm.clone();
        init_script_vm(&mut self.bomb_spellcard_portrait, &face, 1, anm);
        let base = anm
            .and_then(|m| m.entry_sprite_offset(&face, 0))
            .unwrap_or(0);
        self.bomb_spellcard_portrait.active_sprite_id = base + sprite;
        self.bomb_spellcard_portrait.visible = true;

        let decor_base = anm
            .and_then(|m| m.entry_sprite_offset(&face, 1))
            .unwrap_or(8);
        init_script_vm(&mut self.bomb_spellcard_decor_left, &face, 4, anm);
        self.bomb_spellcard_decor_left.active_sprite_id = decor_base + 4;
        self.bomb_spellcard_decor_left.visible = true;
        init_script_vm(&mut self.bomb_spellcard_decor_right, &face, 6, anm);
        self.bomb_spellcard_decor_right.active_sprite_id = decor_base + 4;
        self.bomb_spellcard_decor_right.visible = true;

        init_script_vm(&mut self.bomb_spellcard_name, "text.anm", 4, anm);
        self.bomb_spellcard_name.visible = true;
        self.bomb_spellcard_name_text.clear();
        self.bomb_spellcard_name_text.push_str(name);
        self.bomb_name_bar_length = name.len() as f32 * 15.0 / 2.0 + 16.0;
        self.bomb_spellcard_name_bg.pending_interrupt = 1;
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(crate::sound::sfx::BOMB);
        }
    }

    /// `Gui::ShowSpellCardName` (`gui.cpp`).
    pub fn show_spell_card_name(&mut self, sprite: i32, name: &str, anm: Option<&AnmManager>) {
        let face = self.face_anm.clone();
        let enemy_face = self.enemy_face_anm.clone();
        if sprite >= 0 {
            init_script_vm(&mut self.enemy_spellcard_portrait, &face, 3, anm);
            self.enemy_spellcard_portrait.sprite_anm_key = Some(enemy_face.clone());
            let base = anm
                .and_then(|m| m.entry_sprite_offset(&enemy_face, 0))
                .unwrap_or(0);
            self.enemy_spellcard_portrait.active_sprite_id = base + sprite;
            let width = anm
                .and_then(|m| m.get_entry_sprite(&enemy_face, 0, sprite))
                .map_or(0.0, |sp| sp.width);
            self.enemy_spellcard_portrait.offset[0] = if width > 256.0 {
                -288.0
            } else if width > 128.0 {
                -112.0
            } else {
                0.0
            };
            self.enemy_spellcard_portrait.visible = true;
        }

        let decor_base = anm
            .and_then(|m| m.entry_sprite_offset(&face, 1))
            .unwrap_or(8);
        init_script_vm(&mut self.enemy_spellcard_decor_up, &face, 5, anm);
        self.enemy_spellcard_decor_up.active_sprite_id = decor_base + 4;
        self.enemy_spellcard_decor_up.visible = true;
        init_script_vm(&mut self.enemy_spellcard_decor_down, &face, 7, anm);
        self.enemy_spellcard_decor_down.active_sprite_id = decor_base + 4;
        self.enemy_spellcard_decor_down.visible = true;

        init_script_vm(&mut self.enemy_spellcard_name, "text.anm", 5, anm);
        self.enemy_spellcard_name.visible = true;
        self.enemy_spellcard_name_text.clear();
        self.enemy_spellcard_name_text.push_str(name);
        self.spellcard_bar_length = name.len() as f32 * 15.0 / 2.0 + 16.0;
        self.enemy_spellcard_name_bg.pending_interrupt = 1;
        self.spellcard_bonus_indicator.pending_interrupt = 1;
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(crate::sound::sfx::BOMB);
        }
    }

    /// `Gui::EndBombName` (`gui.cpp`).
    pub fn end_bomb_name(&mut self) {
        self.bomb_spellcard_name.pending_interrupt = 1;
        self.bomb_spellcard_name_bg.pending_interrupt = 2;
    }

    /// `Gui::EndSpellCardName` (`gui.cpp`).
    pub fn end_spell_card_name(&mut self) {
        self.enemy_spellcard_name.pending_interrupt = 1;
        self.enemy_spellcard_name_bg.pending_interrupt = 2;
        self.spellcard_bonus_indicator.pending_interrupt = 2;
    }

    /// `Gui::ActualAddedCallback`: initializes the 14 front UI VMs on a fresh
    /// stage load and always resets the boss-bar + frame-counter state.
    pub fn reset_for_stage(&mut self, reinit_vms: bool, anm: Option<&AnmManager>) {
        self.frame_counter = 0;
        self.boss_present = false;
        self.boss_bar_state = 0;
        self.boss_bar_alpha = 0;
        self.boss_bar = 0.0;
        self.boss_bar_eased = 0.0;
        self.boss_lives = 0;
        self.boss_timer = 0;
        self.last_drawn_boss_timer = 0;
        self.bonus_score.display_arg = 0;
        self.status_popup.display_arg = 0;
        self.spell_card_bonus.display_arg = 0;
        self.finished_stage = 0;
        self.stage_clear_bonus = 0;
        self.clear_power = 0;
        self.clear_point_items = 0;
        self.clear_cherry_max = 0;
        self.clear_graze = 0;
        if reinit_vms || self.vms0.len() != 14 {
            let mut vms: Vec<AnmVm> = (0..14)
                .map(|k| AnmVm::with_script("front.anm", k as u32))
                .collect();
            if let Some(mgr) = anm {
                for vm in &mut vms {
                    // `SetAndExecuteScript`: starts hidden, then executes the
                    // first frame's instructions immediately.
                    vm.visible = false;
                    vm.tick(mgr);
                }
            }
            self.vms0 = vms;
        }
        let init_ascii = reinit_vms || self.cherry_gauge.anm_key.is_empty();
        if init_ascii {
            let mut gauge = AnmVm::with_script("ascii.anm", 4);
            let mut border = AnmVm::with_script("ascii.anm", 5);
            let mut markers: [AnmVm; 4] =
                std::array::from_fn(|_| AnmVm::with_script("ascii.anm", 6));
            if let Some(mgr) = anm {
                gauge.visible = false;
                gauge.tick(mgr);
                border.visible = false;
                border.tick(mgr);
                for marker in &mut markers {
                    marker.visible = false;
                    marker.tick(mgr);
                }
            }
            self.cherry_gauge = gauge;
            self.cherry_border_active = border;
            self.boss_markers = markers;
            self.boss_damage_tint = [0; 4];
            self.ui_fade_state = 1;
            self.cherry_gauge.pending_interrupt = 1;
        }
        // `Player::AddedCallback` (`Player.cpp:2465-2467`): hide markers
        // 0..2 at every stage start.
        for marker in self.boss_markers.iter_mut().take(3) {
            marker.pending_interrupt = 2;
        }
        // `Gui::ActualAddedCallback` (`Gui.cpp:662-699`): initialise the
        // spellcard banner scripts and hide inactive portraits/names.
        let face = self.face_anm.clone();
        init_script_vm(&mut self.bomb_spellcard_portrait, &face, 1, anm);
        self.bomb_spellcard_portrait.visible = false;
        init_script_vm(&mut self.bomb_spellcard_decor_left, &face, 4, anm);
        self.bomb_spellcard_decor_left.visible = false;
        init_script_vm(&mut self.bomb_spellcard_decor_right, &face, 6, anm);
        self.bomb_spellcard_decor_right.visible = false;
        init_script_vm(&mut self.bomb_spellcard_name, "text.anm", 4, anm);
        self.bomb_spellcard_name.visible = false;
        init_script_vm(&mut self.bomb_spellcard_name_bg, "ascii.anm", 1, anm);
        init_script_vm(&mut self.enemy_spellcard_portrait, &face, 3, anm);
        self.enemy_spellcard_portrait.visible = false;
        init_script_vm(&mut self.enemy_spellcard_decor_up, &face, 5, anm);
        self.enemy_spellcard_decor_up.visible = false;
        init_script_vm(&mut self.enemy_spellcard_decor_down, &face, 7, anm);
        self.enemy_spellcard_decor_down.visible = false;
        init_script_vm(&mut self.enemy_spellcard_name, "text.anm", 5, anm);
        self.enemy_spellcard_name.visible = false;
        init_script_vm(&mut self.enemy_spellcard_name_bg, "ascii.anm", 0, anm);
        init_script_vm(&mut self.spellcard_bonus_indicator, "ascii.anm", 2, anm);
        init_script_vm(&mut self.capture_bonus_vm, "ascii.anm", 3, anm);
        self.bomb_spellcard_name_text.clear();
        self.enemy_spellcard_name_text.clear();
        self.bomb_name_bar_length = 0.0;
        self.spellcard_bar_length = 0.0;
        // `Gui::ActualAddedCallback` (`Gui.cpp:670-671`): ExecuteVmsAnms with
        // scripts 0..4 from the stage `std{N}txt.anm`.
        let text_key = self.stage_text_anm.clone();
        let mut text_vms = Vec::with_capacity(5);
        for script in 0..5u32 {
            let mut vm = AnmVm::with_script(&text_key, script);
            vm.visible = false;
            if let Some(mgr) = anm {
                vm.tick(mgr);
            }
            text_vms.push(vm);
        }
        self.stage_text_vms = text_vms;
    }

    /// `Gui::UpdateGui`: executes all `vms0` scripts once per frame.
    pub fn tick_vms(&mut self, anm: &AnmManager) {
        for vm in &mut self.vms0 {
            vm.tick(anm);
        }
        // `Gui::UpdateGui` (`Gui.cpp:1290-1302`): stage text and spellcard
        // banner scripts.
        for vm in &mut self.stage_text_vms {
            vm.tick(anm);
        }
        self.bomb_spellcard_portrait.tick(anm);
        self.bomb_spellcard_decor_left.tick(anm);
        self.bomb_spellcard_decor_right.tick(anm);
        self.bomb_spellcard_name.tick(anm);
        self.enemy_spellcard_portrait.tick(anm);
        self.enemy_spellcard_decor_up.tick(anm);
        self.enemy_spellcard_decor_down.tick(anm);
        self.enemy_spellcard_name.tick(anm);
        self.bomb_spellcard_name_bg.tick(anm);
        self.enemy_spellcard_name_bg.tick(anm);
        self.spellcard_bonus_indicator.tick(anm);
    }

    /// `AsciiManager::UpdateScripts`: advances cherry gauge and boss markers.
    pub fn tick_ascii_vms(&mut self, anm: &AnmManager) {
        if self.cherry_gauge.anm_key.is_empty() {
            return;
        }
        self.cherry_gauge.tick(anm);
        self.cherry_border_active.tick(anm);
        for marker in &mut self.boss_markers {
            marker.tick(anm);
        }
    }

    /// `Player::UpdateUI` (`Player.cpp:2187-2212`): fades the cherry gauge
    /// near the bottom-left playfield corner.
    pub fn update_ui_fade(&mut self, player_local_x: f32, player_local_y: f32) {
        if self.cherry_gauge.anm_key.is_empty() {
            return;
        }
        if player_local_y >= 400.0 {
            if self.ui_fade_state != 2 && player_local_x < 160.0 {
                self.cherry_gauge.pending_interrupt = 2;
                self.ui_fade_state = 2;
            } else if self.ui_fade_state == 2 && player_local_x > 160.0 {
                self.cherry_gauge.pending_interrupt = 3;
                self.ui_fade_state = 3;
            }
        } else if self.ui_fade_state == 2 {
            self.cherry_gauge.pending_interrupt = 3;
            self.ui_fade_state = 3;
        }
    }

    /// `AsciiManager::SetBossMarkerInterrupt`.
    pub fn set_boss_marker_interrupt(&mut self, idx: i32, interrupt: i32) {
        if let Some(marker) = usize::try_from(idx).ok().and_then(|i| self.boss_markers.get_mut(i)) {
            marker.pending_interrupt = interrupt;
        }
    }

    /// `AsciiManager::SetBossMarkerPos` + `SetBossDamageTint`.
    pub fn set_boss_marker(&mut self, idx: usize, x: f32, y: f32, damage_tint: i32) {
        if let Some(marker) = self.boss_markers.get_mut(idx) {
            marker.pos = [x, y, 0.0];
        }
        if let Some(tint) = self.boss_damage_tint.get_mut(idx) {
            *tint = damage_tint;
        }
    }

    /// `Gui::SetSpellcardSecondsRemaining` (`Gui.hpp:214-217`).
    pub fn set_spellcard_seconds_remaining(&mut self, seconds: i32) {
        self.spellcard_seconds_remaining = seconds;
    }

    /// `Gui::DrawStageElements` low-time warning (`Gui.cpp:1888-1913`):
    /// called while the boss bar is drawn outside dialogue. Plays
    /// `SOUND_LOW_SPELL_TIME_WARNING` whenever the displayed second changes
    /// below 10 and then records the raw timer value.
    pub fn check_low_spell_time_warning(&mut self) {
        let raw = self.spellcard_seconds_remaining;
        let seconds_remaining = if raw > 99 { 99 } else { raw };
        if seconds_remaining < 10 && self.last_spellcard_seconds_remaining != raw
            && let Ok(snd) = global_sound().lock()
        {
            snd.play_sfx(crate::sound::sfx::LOW_SPELL_TIME);
        }
        self.last_spellcard_seconds_remaining = raw;
    }

    /// `Gui.cpp:991-1015` (`MSG_STAGERESULTS`): snapshot the stage-clear
    /// counters and arm the bonus computation.
    pub fn begin_stage_results(&mut self, state: &GameState) {
        self.clear_power = state.power;
        self.clear_point_items = state.point_items_stage;
        self.clear_cherry_max = state.cherry_max;
        self.clear_graze = state.graze_in_stage;
        self.finished_stage = 1;
    }

    /// Per-frame GUI bookkeeping: stage-6 delayed theme, boss bar easing,
    /// and the `Gui::UpdateGui` stage-clear bonus calculation.
    #[allow(clippy::too_many_arguments)]
    pub fn advance(
        &mut self,
        state: &mut GameState,
        boss_present: bool,
        boss_hp: f32,
        life_count: u8,
        is_replay: bool,
        msg_active: bool,
    ) {
        let stage = state.stage;
        self.frame_counter += 1;
        if stage == 6 && self.frame_counter == 300 {
            // `Gui.cpp:138-141`: Stage 6 starts silent and starts its stage
            // theme (loaded slot 0) once the opening reaches frame 300.
            if let Ok(mut snd) = global_sound().lock() {
                let _ = snd.play_preloaded_bgm(0);
            }
        }
        if self.bonus_score.display_arg != 0 {
            if self.bonus_score.timer < 30 {
                self.bonus_score.pos[0] =
                    self.bonus_score.timer as f32 * -312.0 / 30.0 + 416.0;
            } else {
                self.bonus_score.pos[0] = 104.0;
            }
            if self.bonus_score.timer >= 250 {
                self.bonus_score.display_arg = 0;
            }
            self.bonus_score.timer += 1;
        }
        if self.status_popup.display_arg != 0 {
            if self.status_popup.timer < 30 {
                self.status_popup.pos[0] =
                    self.status_popup.timer as f32 * -312.0 / 30.0 + 416.0;
            } else {
                self.status_popup.pos[0] = 104.0;
            }
            if self.status_popup.timer >= 180 {
                self.status_popup.display_arg = 0;
            }
            self.status_popup.timer += 1;
        }
        if self.spell_card_bonus.display_arg != 0 {
            if self.spell_card_bonus.timer >= 280 {
                self.spell_card_bonus.display_arg = 0;
            }
            self.spell_card_bonus.timer += 1;
        }
        if self.finished_stage == 1 {
            let mut score_bonus = 0i32;
            score_bonus += state.stage * 100_000;
            score_bonus += self.clear_graze * 50;
            score_bonus += self.clear_point_items * 5000;
            score_bonus += self.clear_cherry_max;
            let clear_bonus_lives = state.stage >= 7
                || (state.stage == 6 && !state.practice && !is_replay);
            if clear_bonus_lives {
                score_bonus += state.lives * 2_000_000;
                score_bonus += state.bombs * 400_000;
            }
            use crate::gamemanager::Difficulty;
            match state.difficulty {
                Difficulty::Easy => score_bonus /= 2,
                Difficulty::Hard => score_bonus = score_bonus * 12 / 10,
                Difficulty::Lunatic => score_bonus = score_bonus * 15 / 10,
                Difficulty::Extra | Difficulty::Phantasm => score_bonus <<= 1,
                Difficulty::Normal => {}
            }
            match life_count {
                3 => score_bonus = score_bonus * 5 / 10,
                4 => score_bonus = (score_bonus << 1) / 10,
                _ => {}
            }
            self.stage_clear_bonus = score_bonus;
            // `Gui.cpp:1426-1435`: the original adds the bonus ten times.
            for _ in 0..10 {
                state.add_score_tag(score_bonus.max(0) as u64, "stage_clear_bonus");
            }
            self.finished_stage += 1;
        }
        // `Gui::UpdateGui` (`Gui.cpp:1221-1289`): boss-bar state/easing only
        // advances while no dialogue message is active.
        if !msg_active {
            self.update_boss_state(boss_present, boss_hp);
        }
    }

    fn update_boss_state(&mut self, present: bool, hp_ratio: f32) {
        self.boss_present = present;
        if present {
            if self.boss_bar_state == 0 {
                if let Some(vm) = self.vms0.get_mut(11) {
                    vm.pending_interrupt = 1;
                }
                self.boss_bar_state = 1;
                self.boss_bar_alpha = 0;
            } else {
                if self.vms0.get(11).is_some_and(|vm| vm.stopped) {
                    self.boss_bar_state = 2;
                }
                if self.boss_bar_alpha < 252 {
                    self.boss_bar_alpha += 4;
                } else {
                    self.boss_bar_alpha = 255;
                }
            }
        } else if self.boss_bar_state != 0 {
            if self.boss_bar_state <= 2 {
                if let Some(vm) = self.vms0.get_mut(11) {
                    vm.pending_interrupt = 2;
                }
                self.boss_bar_state = 3;
            }
            self.boss_bar_alpha = self.boss_bar_alpha.saturating_sub(4);
            if self.vms0.get(11).is_some_and(|vm| vm.stopped) {
                self.boss_bar_state = 0;
                self.boss_bar_eased = 0.0;
                self.boss_bar_alpha = 0;
            }
        }
        if self.boss_bar_state >= 2 {
            if hp_ratio > self.boss_bar_eased {
                self.boss_bar_eased = (self.boss_bar_eased + 0.01).min(hp_ratio);
            } else if hp_ratio < self.boss_bar_eased {
                self.boss_bar_eased = (self.boss_bar_eased - 0.02).max(hp_ratio);
            }
        }
        if present {
            self.boss_bar = hp_ratio;
        }
    }
}


/// `AnmManager::SetAnmIdxAndExecuteScript` equivalent for a specific VM.
fn init_script_vm(vm: &mut AnmVm, key: &str, script: u32, anm: Option<&AnmManager>) {
    *vm = AnmVm::with_script(key, script);
    vm.visible = false;
    if let Some(mgr) = anm {
        vm.tick(mgr);
    }
}

fn draw_banner_name_text(
    anm: &AnmManager,
    tex_key: &str,
    vm: &AnmVm,
    dims: Option<(u32, u32)>,
    rgb: u32,
) {
    let Some((w, h)) = dims else {
        return;
    };
    if w == 0 || h == 0 || !vm.visible {
        return;
    }
    let alpha = (vm.color >> 24) & 0xff;
    if alpha == 0 {
        return;
    }
    let tw = w as f32 * vm.scale[0].abs();
    let th = h as f32 * vm.scale[1].abs();
    if tw <= 0.0 || th <= 0.0 {
        return;
    }
    let x = if vm.anchor & 1 == 0 {
        vm.pos[0] - tw * 0.5
    } else {
        vm.pos[0]
    };
    let y = if vm.anchor & 2 == 0 {
        vm.pos[1] - th * 0.5
    } else {
        vm.pos[1]
    };
    let color = (alpha << 24) | (rgb & 0x00ff_ffff);
    let _ = anm.draw_texture_rect(tex_key, 0, x, y, tw, th, color);
}

/// `Gui::DrawStageElements` spellcard portrait/name/capture-bonus block
/// (`Gui.cpp:1724-1813`).
fn draw_stage_spellcard_banners(
    anm: &AnmManager,
    hud: &GuiHud,
    bomb_dims: Option<(u32, u32)>,
    enemy_dims: Option<(u32, u32)>,
    stats: Option<SpellcardBannerStats>,
) {
    if hud.bomb_spellcard_portrait.visible {
        let _ = anm.draw_vm(&hud.bomb_spellcard_portrait);
        let _ = anm.draw_vm(&hud.bomb_spellcard_decor_left);
        let _ = anm.draw_vm(&hud.bomb_spellcard_decor_right);
    }
    if hud.enemy_spellcard_portrait.visible {
        let p = &hud.enemy_spellcard_portrait;
        let _ = anm.draw_vm_screen_at(p, p.pos[0] + p.offset[0], p.pos[1] + p.offset[1]);
        let _ = anm.draw_vm(&hud.enemy_spellcard_decor_up);
        let _ = anm.draw_vm(&hud.enemy_spellcard_decor_down);
    }
    if hud.bomb_spellcard_name.visible {
        let _ = anm.draw_vm_screen_at(
            &hud.bomb_spellcard_name_bg,
            hud.bomb_spellcard_name.pos[0],
            hud.bomb_spellcard_name.pos[1],
        );
        draw_banner_name_text(
            anm,
            "__bomb_spellcard_name",
            &hud.bomb_spellcard_name,
            bomb_dims,
            0x00f0_f0ff,
        );
    }
    if hud.enemy_spellcard_name.visible {
        let _ = anm.draw_vm_screen_at(
            &hud.enemy_spellcard_name_bg,
            hud.enemy_spellcard_name.pos[0],
            hud.enemy_spellcard_name.pos[1],
        );
        draw_banner_name_text(
            anm,
            "__enemy_spellcard_name",
            &hud.enemy_spellcard_name,
            enemy_dims,
            0x00ff_f0f0,
        );
        let _ = anm.draw_vm(&hud.spellcard_bonus_indicator);

        let stats = stats.unwrap_or_default();
        let digit_base = anm.entry_sprite_offset("ascii.anm", 0).unwrap_or(0);
        let mut vm = hud.capture_bonus_vm.clone();
        vm.visible = true;
        vm.pos = hud.spellcard_bonus_indicator.pos;
        vm.pos[0] -= 40.0;
        let mut remaining = stats.remaining_bonus;
        let mut digit_divisor = 10_000_000i32;
        let mut leading_zero_skipped = false;
        for _ in 0..8 {
            let digit = (remaining / digit_divisor).clamp(0, 9);
            if digit != 0 {
                leading_zero_skipped = true;
            }
            if leading_zero_skipped || digit_divisor == 1 {
                vm.active_sprite_id = digit_base + 132 + digit;
                let _ = anm.draw_vm(&vm);
            }
            vm.pos[0] += 7.0;
            remaining %= digit_divisor;
            digit_divisor /= 10;
        }
        let mut digit = stats.successes.clamp(0, 99);
        vm.pos[0] += 36.0;
        if digit / 10 != 0 {
            vm.active_sprite_id = digit_base + 132 + digit / 10;
            let _ = anm.draw_vm(&vm);
        }
        vm.pos[0] += 7.0;
        vm.active_sprite_id = digit_base + 132 + digit % 10;
        let _ = anm.draw_vm(&vm);

        digit = stats.attempts.clamp(0, 99);
        vm.pos[0] += 14.0;
        if digit / 10 != 0 {
            vm.active_sprite_id = digit_base + 132 + digit / 10;
            let _ = anm.draw_vm(&vm);
        }
        vm.pos[0] += 7.0;
        vm.active_sprite_id = digit_base + 132 + digit % 10;
        let _ = anm.draw_vm(&vm);
    }
}

/// Draws one `ANM_SPRITE_ASCII_DIGITS` (8x12) digit with `AnmVm` anchor 0
/// (centered at `(x, y)`, matching `AsciiManager::cherryDigit`).
fn draw_cherry_digit(
    anm: &AnmManager,
    digit: i32,
    x: f32,
    y: f32,
    scale_x: f32,
    scale_y: f32,
    color: u32,
) {
    if !(0..=9).contains(&digit) {
        return;
    }
    let _ = anm.draw_entry_sprite(
        "ascii.anm",
        0,
        132 + digit,
        x,
        y,
        scale_x,
        scale_y,
        0.0,
        color,
        false,
    );
}

/// Draws the Touhou 07 in-game frame/bezel and HUD from `front.anm`,
/// matching `Gui::DrawGameScene` + `Gui::DrawStageElements` (`Gui.cpp`).
#[allow(clippy::too_many_arguments)]
pub fn draw_hud(
    hud: &GuiHud,
    state: &GameState,
    boss_present: bool,
    boss_name: Option<&str>,
    boss_hp_ratio: Option<f32>,
    _spellcard_name: Option<&str>,
    spellcard_secs: Option<i32>,
    player_x: f32,
    border_state: BorderState,
    life_count: u8,
    is_replay: bool,
    spellcard_stats: Option<SpellcardBannerStats>,
    msg_active: bool,
) {
    let bomb_dims = if hud.bomb_spellcard_name_text.is_empty() {
        None
    } else {
        prepare_banner_text(0, &hud.bomb_spellcard_name_text)
    };
    let enemy_dims = if hud.enemy_spellcard_name_text.is_empty() {
        None
    } else {
        prepare_banner_text(1, &hud.enemy_spellcard_name_text)
    };
    let Ok(anm) = global_anm().lock() else {
        return;
    };
    if hud.vms0.len() < 14 {
        return;
    }
    let vms = &hud.vms0;

    // `Gui::DrawStageElements` (`Gui.cpp:1720-1723`): stage intro/music text.
    for vm in &hud.stage_text_vms {
        let _ = anm.draw_vm(vm);
    }
    draw_stage_spellcard_banners(&anm, hud, bomb_dims, enemy_dims, spellcard_stats);

    // `Gui::DrawGameScene` (`Gui.cpp:1456-1490`): tiled 32x32 backdrop
    // (vms0[12], front.anm sprite 12) and 128x16 top/bottom border strips
    // (vms0[13], sprite 13).
    let vm12 = &vms[12];
    let mut y = 0.0f32;
    while y < 464.0 {
        let _ = anm.draw_vm_screen_at(vm12, 0.0, y);
        y += 32.0;
    }
    let mut x = 416.0f32;
    while x < 624.0 {
        let mut yy = 16.0f32;
        while yy < 464.0 {
            let _ = anm.draw_vm_screen_at(vm12, x, yy);
            yy += 32.0;
        }
        x += 32.0;
    }
    let vm13 = &vms[13];
    let mut x = 0.0f32;
    while x < 624.0 {
        let _ = anm.draw_vm_screen_at(vm13, x, 0.0);
        let _ = anm.draw_vm_screen_at(vm13, x, 464.0);
        x += 128.0;
    }
    let _ = anm.draw_vm(&vms[0]);
    let _ = anm.draw_vm(&vms[1]);
    for vm in &vms[2..=8] {
        let _ = anm.draw_vm(vm);
    }

    // Sidebar item-row backdrop strips and bottom panel accent.
    for row_y in [48.0f32, 64.0, 96.0, 112.0, 144.0, 160.0, 176.0] {
        let _ = anm.draw_vm_screen_at(vm13, 496.0, row_y);
    }
    let _ = anm.draw_vm_screen_at(vm13, 512.0, 464.0);

    // Life / bomb icons (vms0[9]/[10]).
    let lives = state.lives.max(0);
    for i in 0..lives {
        let _ = anm.draw_vm_screen_at(&vms[9], 496.0 + i as f32 * 16.0, 96.0);
    }
    let bombs = state.bombs.max(0);
    for i in 0..bombs {
        let _ = anm.draw_vm_screen_at(&vms[10], 496.0 + i as f32 * 16.0, 112.0);
    }
    for x in [32.0f32, 160.0, 288.0] {
        let _ = anm.draw_vm_screen_at(vm13, x, 464.0);
    }

    // Score / HiScore (`Gui.cpp:1561-1606`): 8/9 digits of internal
    // `guiScore`/`highScore`, followed by the separate retries/continues digit.
    const WHITE: u32 = 0xffff_ffff;
    let score = state.gui_score;
    let retries = format!("{}", state.num_retries);
    if score < 100_000_000 {
        draw_ascii_string(
            &anm,
            &format!("{score:08}"),
            496.0,
            64.0,
            1.0,
            1.0,
            14.0,
            WHITE,
        );
        draw_ascii_string(&anm, &retries, 608.0, 64.0, 1.0, 1.0, 14.0, WHITE);
    } else {
        draw_ascii_string(
            &anm,
            &format!("{:09}", score.min(999_999_999)),
            496.0,
            64.0,
            0.9,
            1.0,
            14.0,
            WHITE,
        );
        draw_ascii_string(&anm, &retries, 609.4, 64.0, 1.0, 1.0, 14.0, WHITE);
    }
    let hi = (state.hi_score / 10).min(999_999_999) as u32;
    let hi_continues = format!("{}", state.high_score_num_continues);
    if hi < 100_000_000 {
        draw_ascii_string(
            &anm,
            &format!("{hi:08}"),
            496.0,
            48.0,
            1.0,
            1.0,
            14.0,
            WHITE,
        );
        draw_ascii_string(&anm, &hi_continues, 608.0, 48.0, 1.0, 1.0, 14.0, WHITE);
    } else {
        draw_ascii_string(
            &anm,
            &format!("{:09}", hi.min(999_999_999)),
            496.0,
            48.0,
            0.9,
            1.0,
            14.0,
            WHITE,
        );
        draw_ascii_string(&anm, &hi_continues, 609.4, 48.0, 1.0, 1.0, 14.0, WHITE);
    }

    // Graze and point items (`Gui.cpp:1607-1622`).
    draw_ascii_string(
        &anm,
        &format!("{}", state.graze),
        496.0,
        160.0,
        1.0,
        1.0,
        14.0,
        WHITE,
    );
    draw_ascii_string(
        &anm,
        &format!("{}/{}", state.point_items, state.next_extend_points),
        496.0,
        176.0,
        1.0,
        1.0,
        14.0,
        WHITE,
    );

    // Power bar + label (`Gui.cpp:1624-1678`).
    if state.power > 0 {
        draw_colored_quad(
            496.0,
            144.0,
            496.0 + state.power as f32,
            160.0,
            0xe0e0_e0ff,
            0xe0e0_e0ff,
            0x80e0_e0ff,
            0x80e0_e0ff,
        );
    }
    if state.power < 128 {
        draw_ascii_string(
            &anm,
            &format!("{}", state.power),
            496.0,
            144.0,
            1.0,
            1.0,
            14.0,
            WHITE,
        );
    } else {
        draw_ascii_string(&anm, "MAX", 496.0, 144.0, 1.0, 1.0, 14.0, WHITE);
    }

    // Boss health bar, life markers, name strip and timer
    // (`Gui.cpp:1832-1914`).
    if !msg_active
        && (boss_present || hud.boss_bar_state > 0)
        && (boss_hp_ratio.is_some() || hud.boss_bar_state > 0)
    {
        let alpha = hud.boss_bar_alpha;
        let right = 64.0 + hud.boss_bar_eased * 320.0;
        if right > 64.0 {
            let c1 = (alpha << 24) | 0x00ff_ffff;
            let c2 = (alpha << 24) | 0x0020_2060;
            draw_colored_quad(64.0, 19.0, right, 23.0, c1, c1, c2, c2);
        }
        // `Gui.cpp:1845-1867`: per-phase health segments from
        // `ECL_SET_BOSS_HEALTH` (139), drawn over the base bar.
        for j in 0..8usize {
            if hud.boss_health[j] == 0.0 {
                continue;
            }
            if hud.boss_health_eased[j] >= hud.boss_bar_eased {
                continue;
            }
            let segment_end = hud.boss_health[j].min(hud.boss_bar_eased);
            let left = hud.boss_health_eased[j] * 320.0 + 64.0;
            let seg_right = segment_end * 320.0 + 64.0;
            let c1 = (alpha << 24) | (hud.boss_color[j] & 0x00ff_ffff);
            let c2 = (alpha << 24) | (((hud.boss_color[j] as i32) >> 2 & 0x3f3f3f) as u32);
            draw_colored_quad(left, 19.0, seg_right, 23.0, c1, c1, c2, c2);
        }
        let markers = state.boss_life_markers.max(0);
        if markers > 0 {
            let marker_gap = i32::from(markers <= 5) + 1;
            for j in 0..markers {
                let left = j as f32 * 26.0 / markers as f32 + 35.0;
                let right_m = (j + 1) as f32 * 26.0 / markers as f32 + 35.0
                    - marker_gap as f32;
                let shade = (0x00ff_ffffu32).saturating_sub((j as u32) * 255 / 9);
                let c1 = (alpha << 24) | shade;
                let c2 = (alpha << 24) | 0x0020_2020;
                draw_colored_quad(left, 19.0, right_m, 23.0, c1, c1, c2, c2);
            }
        }
        if let Some(vm11) = vms.get(11)
            && vm11.visible {
                let _ = anm.draw_vm(vm11);
                if let Some(name) = boss_name
                    && let Some(sp_id) = boss_name_sprite_id(name) {
                        let _ = anm.draw_entry_sprite(
                            "front.anm",
                            1,
                            sp_id,
                            vm11.pos[0] + 64.0,
                            vm11.pos[1] + 8.0,
                            1.0,
                            1.0,
                            0.0,
                            vm11.color,
                            false,
                        );
                    }
            }
        if let Some(secs) = spellcard_secs {
            let time_color = (alpha << 24) | (spellcard_timer_color(secs) & 0x00ff_ffff);
            draw_ascii_string(
                &anm,
                &format!("{:02}", secs.min(99)),
                384.0,
                16.0,
                1.0,
                1.0,
                14.0,
                time_color,
            );
        }
    }
    let _ = boss_hp_ratio;

    // `AsciiManager::DrawStrings` boss position markers (`AsciiManager.cpp:331-361`).
    for (i, marker) in hud.boss_markers.iter().enumerate() {
        if !marker.visible {
            continue;
        }
        let mx = marker.pos[0];
        if !(56.0..=392.0).contains(&mx) {
            continue;
        }
        let char_width = (mx - player_x).abs();
        let alpha = if char_width < 64.0 {
            (char_width * 128.0 / 64.0 + 48.0) as u32
        } else {
            176
        };
        let color = if hud.boss_damage_tint[i] != 0 {
            (128u32 << 24) | 0x0040_40ff
        } else {
            (alpha << 24) | 0x00ff_ffff
        };
        let _ = anm.draw_vm_colored(marker, color);
    }

    // `AsciiManager::DrawPopups` cherry gauge (`AsciiManager.cpp:1139-1293`).
    if hud.cherry_gauge.visible {
        let gauge = &hud.cherry_gauge;
        let _ = anm.draw_vm(gauge);
        let gauge_alpha = (gauge.color >> 24) & 0xff;
        let gx = gauge.pos[0];
        let gy = gauge.pos[1];

        let mut x = gx + 46.0;
        let mut y = gy + 11.0;
        let cherry_maxed = state.cherry >= state.cherry_max;
        let (r, g, b) = if cherry_maxed {
            (255u32, 208u32, 128u32)
        } else if state.cherry >= 50_000 {
            (255, 255, 128)
        } else {
            (255, 255, 255)
        };
        let color = (gauge_alpha << 24) | (r << 16) | (g << 8) | b;
        let mut cherry = state.cherry;
        let mut divisor = 100_000i32;
        let mut has_nonzero = false;
        for _ in 0..6 {
            let digit = cherry / divisor;
            cherry %= divisor;
            if digit != 0 {
                has_nonzero = true;
            }
            if has_nonzero || divisor == 1 {
                draw_cherry_digit(&anm, digit, x, y, 1.0, 1.0, color);
            }
            x += 7.0;
            divisor /= 10;
        }

        has_nonzero = false;
        cherry = state.cherry_max;
        let color = (gauge_alpha << 24) | (240u32 << 16) | (208u32 << 8) | 224u32;
        x += 9.0;
        let (mut max_divisor, max_digits) = if cherry < 1_000_000 {
            (100_000i32, 6)
        } else {
            (1_000_000i32, 7)
        };
        for _ in 0..max_digits {
            let digit = cherry / max_divisor;
            cherry %= max_divisor;
            if digit != 0 {
                has_nonzero = true;
            }
            if has_nonzero || max_divisor == 1 {
                draw_cherry_digit(&anm, digit, x, y, 1.0, 1.0, color);
            }
            x += 7.0;
            max_divisor /= 10;
        }

        has_nonzero = false;
        x = gx + 40.0 + 6.0 + 7.0;
        y = gy + 2.0;
        cherry = state.cherry_plus;
        let (color, scale, x_inc) = if border_state != BorderState::None {
            let mut d = cherry % 4000;
            if d >= 2000 {
                d = 4000 - d;
            }
            let gb = (cherry * 192 / 50_000 + d * 64 / 2000) as u8;
            (
                (gauge_alpha << 24) | (255u32 << 16) | (u32::from(gb) << 8) | u32::from(gb),
                1.41f32,
                10.0f32,
            )
        } else {
            ((gauge_alpha << 24) | (192u32 << 16) | (128u32 << 8) | 0xb0u32, 1.0, 7.0)
        };
        if border_state != BorderState::None {
            x += 2.0;
            y -= 2.0;
        }
        let mut plus_divisor = 10_000i32;
        for _ in 0..5 {
            let digit = cherry / plus_divisor;
            cherry %= plus_divisor;
            if digit != 0 {
                has_nonzero = true;
            }
            if has_nonzero || plus_divisor == 1 {
                draw_cherry_digit(&anm, digit, x, y, scale, scale, color);
            }
            x += x_inc;
            plus_divisor /= 10;
        }
        if border_state == BorderState::Active {
            let _ = anm.draw_vm_screen_at(
                &hud.cherry_border_active,
                gx + 24.0,
                gy + 8.0,
            );
        }
    }

    // `Gui::OnDraw` transient AsciiManager strings (`Gui.cpp:268-335`).
    if hud.bonus_score.display_arg != 0 {
        let text = format!("BONUS {:8}", hud.bonus_score.fmt_arg);
        draw_ascii_string(
            &anm,
            &text,
            hud.bonus_score.pos[0],
            hud.bonus_score.pos[1],
            1.0,
            1.0,
            14.0,
            0xffff_ff80,
        );
    }
    match hud.status_popup.display_arg {
        1 => {
            draw_ascii_string(
                &anm,
                "Full Power Mode!",
                hud.status_popup.pos[0],
                hud.status_popup.pos[1],
                1.0,
                1.0,
                14.0,
                0xffc0_b0ff,
            );
        }
        2 => {
            draw_ascii_string(
                &anm,
                "Supernatural Border!!",
                hud.status_popup.pos[0],
                hud.status_popup.pos[1],
                0.9,
                1.0,
                11.0,
                0xffe0_b0ff,
            );
        }
        3 => {
            draw_ascii_string(
                &anm,
                "CherryPoint Max!",
                hud.status_popup.pos[0],
                hud.status_popup.pos[1],
                1.0,
                1.0,
                14.0,
                0xffc0_b0ff,
            );
        }
        4 => {
            let text = format!("Border Bonus {:7}", hud.status_popup.fmt_arg);
            draw_ascii_string(
                &anm,
                &text,
                hud.status_popup.pos[0],
                hud.status_popup.pos[1],
                0.9,
                1.0,
                11.0,
                0xffe0_b0ff,
            );
        }
        _ => {}
    }
    if hud.spell_card_bonus.display_arg != 0 {
        let title = "Spell Card Bonus!";
        let title_x = (384.0 - title.len() as f32 * 16.0) / 2.0 + 32.0;
        draw_ascii_string(&anm, title, title_x, 80.0, 1.0, 1.0, 14.0, 0xffff_0000);
        let bonus = format!("+{}", hud.spell_card_bonus.fmt_arg);
        let bonus_x = (384.0 - bonus.len() as f32 * 32.0) / 2.0 + 32.0;
        draw_ascii_string(&anm, &bonus, bonus_x, 96.0, 2.0, 2.0, 14.0, 0xffff_8080);
    }

    // `Gui::OnDraw` stage-clear tally (`Gui.cpp:159-263`).
    if hud.finished_stage != 0 {
        let x = 144.0f32;
        let mut y = 128.0f32;
        let title = if state.stage < 6 {
            "Stage Clear"
        } else {
            "All Clear!"
        };
        draw_ascii_string(&anm, title, x, y, 1.0, 1.0, 14.0, 0xffff_ff40);
        y += 32.0;
        let line = format!("Clear  = {:8}", state.stage * 1_000_000);
        draw_ascii_string(&anm, &line, x, y, 1.0, 1.0, 14.0, 0xffff_ffff);
        y += 16.0;
        let line = format!("Point  = {:8}", hud.clear_point_items * 50_000);
        draw_ascii_string(&anm, &line, x, y, 1.0, 1.0, 14.0, 0xffe0_e0ff);
        y += 16.0;
        let line = format!("Graze  = {:8}", hud.clear_graze * 500);
        draw_ascii_string(&anm, &line, x, y, 1.0, 1.0, 14.0, 0xffd0_d0ff);
        y += 16.0;
        let line = format!("Cherry = {:8}", hud.clear_cherry_max * 10);
        draw_ascii_string(&anm, &line, x, y, 1.0, 1.0, 14.0, 0xffd0_d0ff);
        let show_lives = state.stage >= 7
            || (state.stage == 6 && !state.practice && !is_replay);
        if show_lives {
            y += 16.0;
            let line = format!("Player ={:9}", state.lives * 20_000_000);
            draw_ascii_string(&anm, &line, x, y, 1.0, 1.0, 14.0, 0xffff_ff80);
            y += 16.0;
            let line = format!("Bomb   = {:8}", state.bombs * 4_000_000);
            draw_ascii_string(&anm, &line, x, y, 1.0, 1.0, 14.0, 0xffff_ff80);
        }
        y += 32.0;
        use crate::gamemanager::Difficulty;
        let rank_line = match state.difficulty {
            Difficulty::Easy => "Easy Rank    *0.5",
            Difficulty::Normal => "Normal Rank  *1.0",
            Difficulty::Hard => "Hard Rank    *1.2",
            Difficulty::Lunatic => "Lunatic Rank *1.5",
            Difficulty::Extra => "Extra Rank   *2.0",
            Difficulty::Phantasm => "Phantasm Rank*2.0",
        };
        draw_ascii_string(&anm, rank_line, x, y, 1.0, 1.0, 14.0, 0xffff_8080);
        y += 16.0;
        if !matches!(state.difficulty, Difficulty::Extra | Difficulty::Phantasm)
            && !state.practice
        {
            let penalty = match life_count {
                3 => Some("Player Penalty*0.5"),
                4 => Some("Player Penalty*0.2"),
                _ => None,
            };
            if let Some(text) = penalty {
                draw_ascii_string(&anm, text, x, y, 1.0, 1.0, 14.0, 0xffff_8080);
                y += 16.0;
            }
        }
        let total = format!("Total = {:8}0", hud.stage_clear_bonus);
        draw_ascii_string(&anm, &total, x, y, 1.0, 1.0, 14.0, 0xffff_ffff);
    }
}

/// Rasterizes and caches UTF-8 spellcard names for the two Gui banner VMs
/// (`ShowBombName` / `ShowSpellCardName`). Must run before the
/// `global_anm()` lock in `draw_hud`.
fn prepare_banner_text(slot: usize, text: &str) -> Option<(u32, u32)> {
    use std::sync::{Mutex, OnceLock};

    #[derive(Default)]
    struct Cache {
        text: String,
        w: u32,
        h: u32,
    }
    static CACHE: OnceLock<Mutex<[Cache; 2]>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new([Cache::default(), Cache::default()]));
    let mut guard = cache.lock().ok()?;
    if slot >= 2 {
        return None;
    }
    if guard[slot].text != text {
        if text.is_empty() {
            guard[slot] = Cache::default();
        } else if let Some((w, h, rgba)) =
            crate::gdisurface::TextHelper::render_text_to_texture_bold(
                0,
                0,
                420,
                20,
                15,
                15,
                0xffff_ffff,
                0,
                text,
            )
        {
            let key = if slot == 0 {
                "__bomb_spellcard_name"
            } else {
                "__enemy_spellcard_name"
            };
            if let Ok(mut anm) = global_anm().lock() {
                anm.upload_dynamic_rgba(key, w, h, rgba);
            }
            guard[slot].text.clear();
            guard[slot].text.push_str(text);
            guard[slot].w = w;
            guard[slot].h = h;
        }
    }
    Some((guard[slot].w, guard[slot].h))
}

#[cfg(test)]
mod tests {
    use super::{
        boss_name_sprite_id, spellcard_timer_color, GuiHud, SPELLCARD_TIME_COLORS,
    };

    #[test]
    fn gui_hud_initializes_fourteen_front_vms_and_resets_boss_state() {
        let mut hud = GuiHud::new();
        hud.reset_for_stage(true, None);
        assert_eq!(hud.vms0.len(), 14);
        for (i, vm) in hud.vms0.iter().enumerate() {
            assert_eq!(vm.anm_key, "front.anm");
            assert_eq!(vm.script_id, i as u32);
        }
        hud.frame_counter = 42;
        hud.boss_bar_state = 2;
        hud.boss_bar_alpha = 200;
        hud.boss_bar_eased = 0.5;
        hud.reset_for_stage(false, None);
        assert_eq!(hud.vms0.len(), 14);
        assert_eq!(hud.frame_counter, 0);
        assert_eq!(hud.boss_bar_state, 0);
        assert_eq!(hud.boss_bar_alpha, 0);
        assert_eq!(hud.boss_bar_eased, 0.0);
        assert_eq!(hud.cherry_gauge.anm_key, "ascii.anm");
        assert_eq!(hud.cherry_gauge.script_id, 4);
        assert_eq!(hud.cherry_border_active.script_id, 5);
        assert_eq!(hud.boss_markers[0].script_id, 6);
        assert_eq!(hud.ui_fade_state, 1);
        assert_eq!(hud.cherry_gauge.pending_interrupt, 1);
        assert_eq!(hud.boss_markers[0].pending_interrupt, 2);
    }

    #[test]
    fn cherry_gauge_fade_and_boss_markers_follow_player_and_ecl_rules() {
        let mut hud = GuiHud::new();
        hud.reset_for_stage(true, None);
        hud.update_ui_fade(100.0, 450.0);
        assert_eq!(hud.ui_fade_state, 2);
        assert_eq!(hud.cherry_gauge.pending_interrupt, 2);
        hud.update_ui_fade(200.0, 450.0);
        assert_eq!(hud.ui_fade_state, 3);
        assert_eq!(hud.cherry_gauge.pending_interrupt, 3);
        hud.ui_fade_state = 2;
        hud.update_ui_fade(200.0, 300.0);
        assert_eq!(hud.ui_fade_state, 3);

        hud.set_boss_marker_interrupt(1, 1);
        assert_eq!(hud.boss_markers[1].pending_interrupt, 1);
        hud.set_boss_marker(2, 150.0, 472.0, 1);
        assert_eq!(hud.boss_markers[2].pos, [150.0, 472.0, 0.0]);
        assert_eq!(hud.boss_damage_tint[2], 1);
        hud.set_boss_marker_interrupt(-1, 2);
        hud.set_boss_marker_interrupt(9, 2);
    }


    #[test]
    fn spellcard_seconds_setter_and_last_tracking_match_gui_cpp() {
        let mut hud = GuiHud::new();
        assert_eq!(hud.spellcard_seconds_remaining, 0);
        hud.set_spellcard_seconds_remaining(12);
        hud.check_low_spell_time_warning();
        assert_eq!(hud.last_spellcard_seconds_remaining, 12);
        hud.set_spellcard_seconds_remaining(9);
        hud.check_low_spell_time_warning();
        assert_eq!(hud.last_spellcard_seconds_remaining, 9);
        hud.set_spellcard_seconds_remaining(99);
        hud.check_low_spell_time_warning();
        assert_eq!(hud.last_spellcard_seconds_remaining, 99);
    }
    #[test]
    fn stage_clear_bonus_and_results_match_gui_cpp() {
        let mut hud = GuiHud::new();
        let mut state = crate::gamemanager::GameState {
            stage: 1,
            difficulty: crate::gamemanager::Difficulty::Normal,
            power: 64,
            lives: 3,
            bombs: 2,
            point_items_stage: 12,
            graze_in_stage: 240,
            cherry_max: 50_000,
            ..crate::gamemanager::GameState::default()
        };
        hud.reset_for_stage(true, None);
        hud.begin_stage_results(&state);
        assert_eq!(hud.finished_stage, 1);
        assert_eq!(hud.clear_power, 64);
        assert_eq!(hud.clear_point_items, 12);
        assert_eq!(hud.clear_cherry_max, 50_000);
        assert_eq!(hud.clear_graze, 240);
        hud.advance(&mut state, false, 0.0, 2, false, false);
        assert_eq!(hud.finished_stage, 2);
        // 100000 + 240*50 + 12*5000 + 50000 = 222000; normal rank and
        // default lifeCount 2 apply no multiplier; added 10 times.
        assert_eq!(hud.stage_clear_bonus, 222_000);
        assert_eq!(state.score, 2_220_000);
        // The bonus is only added once.
        hud.advance(&mut state, false, 0.0, 2, false, false);
        assert_eq!(state.score, 2_220_000);

        // Extra stage doubles and includes lives/bombs bonus.
        let mut hud = GuiHud::new();
        let mut state = crate::gamemanager::GameState {
            stage: 7,
            difficulty: crate::gamemanager::Difficulty::Extra,
            practice: false,
            lives: 2,
            bombs: 3,
            point_items_stage: 0,
            graze_in_stage: 0,
            cherry_max: 0,
            ..crate::gamemanager::GameState::default()
        };
        hud.reset_for_stage(true, None);
        hud.begin_stage_results(&state);
        hud.advance(&mut state, false, 0.0, 2, false, false);
        let base = 7 * 100_000 + 2 * 2_000_000 + 3 * 400_000;
        assert_eq!(hud.stage_clear_bonus, base * 2);
        assert_eq!(state.score, (base * 2 * 10) as u64);
    }

    #[test]
    fn gui_formatted_text_slides_in_and_expires_like_gui_cpp() {
        let mut hud = GuiHud::new();
        let mut state = crate::gamemanager::GameState::default();
        hud.show_bonus_popup(123_400);
        assert_eq!(hud.bonus_score.pos, [416.0, 48.0]);
        assert_eq!(hud.bonus_score.display_arg, 1);
        hud.show_full_power_popup(0, 2);
        assert_eq!(hud.status_popup.pos, [416.0, 168.0]);
        hud.show_spell_card_bonus(2_000_000);
        assert_eq!(hud.spell_card_bonus.display_arg, 1);

        hud.advance(&mut state, false, 0.0, 2, false, false);
        assert_eq!(hud.bonus_score.timer, 1);
        assert_eq!(hud.bonus_score.pos[0], 416.0);
        hud.advance(&mut state, false, 0.0, 2, false, false);
        assert!((hud.bonus_score.pos[0] - (416.0 - 312.0 / 30.0)).abs() < 1e-4);
        for _ in 0..29 {
            hud.advance(&mut state, false, 0.0, 2, false, false);
        }
        assert_eq!(hud.bonus_score.pos[0], 104.0);
        assert_eq!(hud.status_popup.pos[0], 104.0);

        // 31 updates so far; 219 more reach timer 250 with the popup visible,
        // and the following update hides it.
        for _ in 0..219 {
            hud.advance(&mut state, false, 0.0, 2, false, false);
        }
        assert_eq!(hud.bonus_score.timer, 250);
        assert_eq!(hud.bonus_score.display_arg, 1);
        hud.advance(&mut state, false, 0.0, 2, false, false);
        assert_eq!(hud.bonus_score.display_arg, 0);
        assert_eq!(hud.status_popup.display_arg, 0);
        assert_eq!(hud.spell_card_bonus.display_arg, 1);
        for _ in 0..29 {
            hud.advance(&mut state, false, 0.0, 2, false, false);
        }
        assert_eq!(hud.spell_card_bonus.timer, 280);
        assert_eq!(hud.spell_card_bonus.display_arg, 1);
        hud.advance(&mut state, false, 0.0, 2, false, false);
        assert_eq!(hud.spell_card_bonus.display_arg, 0);
    }

    #[test]
    fn boss_timer_sections_and_lives_setters_match_gui_h() {
        let mut hud = GuiHud::new();
        hud.set_boss_timer(42);
        hud.set_boss_lives(3);
        hud.set_boss_section(2, 0.75, 0.5);
        hud.set_boss_section_color(2, 0x1122_3344);
        assert_eq!(hud.boss_timer, 42);
        assert_eq!(hud.boss_lives, 3);
        assert_eq!(hud.section_ends[2], 0.75);
        assert_eq!(hud.section_starts[2], 0.5);
        assert_eq!(hud.section_colors[2], 0x1122_3344);
        assert!(!hud.is_boss_present());
    }

    #[test]
    fn boss_bar_update_freezes_while_dialogue_is_active() {
        let mut hud = GuiHud::new();
        let mut state = crate::gamemanager::GameState::default();
        hud.reset_for_stage(false, None);
        hud.advance(&mut state, true, 0.5, 2, false, true);
        assert_eq!(hud.boss_bar_state, 0);
        assert!(!hud.boss_present);
        assert_eq!(hud.boss_bar, 0.0);
        hud.advance(&mut state, true, 0.5, 2, false, false);
        assert_eq!(hud.boss_bar_state, 1);
        assert!(hud.boss_present);
        assert_eq!(hud.boss_bar, 0.5);
    }

    #[test]
    fn spellcard_timer_uses_gui_cpp_palette() {
        assert_eq!(spellcard_timer_color(30), SPELLCARD_TIME_COLORS[0]);
        assert_eq!(spellcard_timer_color(15), SPELLCARD_TIME_COLORS[1]);
        assert_eq!(spellcard_timer_color(7), SPELLCARD_TIME_COLORS[2]);
        assert_eq!(spellcard_timer_color(3), SPELLCARD_TIME_COLORS[3]);
    }

    #[test]
    fn boss_name_maps_to_ename_anm_sprites() {
        assert_eq!(boss_name_sprite_id("Cirno"), Some(0));
        assert_eq!(boss_name_sprite_id("Letty Whiterock"), Some(1));
        assert_eq!(boss_name_sprite_id("Chen"), Some(3));
        assert_eq!(boss_name_sprite_id("Alice Margatroid"), Some(5));
        assert_eq!(boss_name_sprite_id("Lily White"), Some(6));
        assert_eq!(boss_name_sprite_id("Prismriver Sisters"), Some(7));
        assert_eq!(boss_name_sprite_id("Youmu Konpaku"), Some(9));
        assert_eq!(boss_name_sprite_id("Yuyuko Saigyouji"), Some(11));
        assert_eq!(boss_name_sprite_id("Ran Yakumo"), Some(13));
        assert_eq!(boss_name_sprite_id("Yukari Yakumo"), Some(15));
        assert_eq!(boss_name_sprite_id("Unknown"), None);
    }

    #[test]
    fn boss_health_segments_store_set_and_clear_like_gui_cpp() {
        let mut hud = GuiHud::new();
        hud.set_boss_health(0, 0.25, 0.5, 0x1122_3344);
        hud.set_boss_health(7, 0.6, 0.8, 0xaabb_ccdd);
        assert_eq!(hud.boss_health[0], 0.5);
        assert_eq!(hud.boss_health_eased[0], 0.25);
        assert_eq!(hud.boss_color[0], 0x1122_3344);
        assert_eq!(hud.boss_health[7], 0.8);
        // Out-of-range index is ignored instead of panicking.
        hud.set_boss_health(8, 1.0, 1.0, 0);
        hud.clear_boss_health();
        assert_eq!(hud.boss_health, [0.0; 8]);
        assert_eq!(hud.boss_health_eased, [0.0; 8]);
    }

    #[test]
    fn spellcard_banner_show_and_end_methods_match_gui_cpp() {
        use crate::gamemanager::ShotType;

        let mut hud = GuiHud::new();
        hud.configure_stage(ShotType::MarisaA, 4);
        assert_eq!(hud.face_anm, "face_mr00.anm");
        assert_eq!(hud.enemy_face_anm, "face_04_00.anm");
        hud.reset_for_stage(false, None);
        assert_eq!(hud.bomb_spellcard_portrait.script_id, 1);
        assert!(!hud.bomb_spellcard_portrait.visible);
        assert_eq!(hud.enemy_spellcard_name.anm_key, "text.anm");
        assert_eq!(hud.enemy_spellcard_name.script_id, 5);

        hud.show_bomb_name(3, "Test Bomb", None);
        assert_eq!(hud.bomb_spellcard_name.anm_key, "text.anm");
        assert_eq!(hud.bomb_spellcard_name.script_id, 4);
        assert!(hud.bomb_spellcard_name.visible);
        assert_eq!(hud.bomb_spellcard_name_text, "Test Bomb");
        assert!((hud.bomb_name_bar_length - (9.0 * 15.0 / 2.0 + 16.0)).abs() < 1e-4);
        assert_eq!(hud.bomb_spellcard_name_bg.pending_interrupt, 1);
        hud.end_bomb_name();
        assert_eq!(hud.bomb_spellcard_name.pending_interrupt, 1);
        assert_eq!(hud.bomb_spellcard_name_bg.pending_interrupt, 2);

        hud.show_spell_card_name(2, "Test Card", None);
        assert_eq!(hud.enemy_spellcard_portrait.script_id, 3);
        assert_eq!(hud.enemy_spellcard_decor_up.script_id, 5);
        assert_eq!(hud.enemy_spellcard_decor_down.script_id, 7);
        assert_eq!(hud.enemy_spellcard_name_text, "Test Card");
        assert_eq!(hud.enemy_spellcard_name_bg.pending_interrupt, 1);
        assert_eq!(hud.spellcard_bonus_indicator.pending_interrupt, 1);
        hud.end_spell_card_name();
        assert_eq!(hud.enemy_spellcard_name.pending_interrupt, 1);
        assert_eq!(hud.enemy_spellcard_name_bg.pending_interrupt, 2);
        assert_eq!(hud.spellcard_bonus_indicator.pending_interrupt, 2);
    }

    #[test]
    fn stage_text_vms_and_music_banner_match_gui_cpp() {
        let mut hud = GuiHud::new();
        hud.configure_stage(crate::gamemanager::ShotType::ReimuA, 3);
        assert_eq!(hud.stage_text_anm, "std3txt.anm");
        hud.reset_for_stage(false, None);
        assert_eq!(hud.stage_text_vms.len(), 5);
        for (i, vm) in hud.stage_text_vms.iter().enumerate() {
            assert_eq!(vm.anm_key, "std3txt.anm");
            assert_eq!(vm.script_id, i as u32);
        }
        hud.show_stage_music_text(1, false, None);
        assert_eq!(hud.stage_text_vms[0].script_id, 4);
        assert_eq!(hud.stage_text_vms[0].active_sprite_id, 3 + 1);
        hud.show_stage_music_text(0, true, None);
        assert_eq!(hud.stage_text_vms[0].script_id, 5);
        assert_eq!(hud.stage_text_vms[0].active_sprite_id, 3);
    }
}
