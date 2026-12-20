//! Touhou 07 `Supervisor` state machine and 60 FPS Wayland/Vulkan/GL main loop.

pub mod controller;

#[cfg(feature = "vulkan")]
use std::time::{Duration, Instant};

use crate::anm::draw_solid_rect;
use crate::combat::CombatWorld;
use crate::core::{button, Rng};
use crate::game::{Difficulty, GameState, ShotType};
use crate::player::{Player, Stage};
use crate::replay::{ReplayController, Th07Config};
use crate::screens::{EndingScreen, MainMenu, MenuAction, ScoreData};
use crate::sound::{global_sound, sfx};
use crate::ui::ascii_manager::{draw_text_centered, PopupManager};
use crate::ui::dialogue::DialogueVm;
use crate::ui::{draw_hud, GuiHud};

/// Official Japanese window title (rendered natively via pure-Rust `ab_glyph`
/// with automatic CJK+Latin font selection on GNOME/Adwaita Wayland CSD).
pub const WINDOW_TITLE: &str = "東方妖々夢 ～ Perfect Cherry Blossom";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupervisorState {
    MainMenu,
    InGame,
    Paused,
    Ending,
    GameOver,
    Exit,
}

pub struct Supervisor {
    pub state: SupervisorState,
    pub menu: MainMenu,
    pub ending: EndingScreen,
    pub scores: ScoreData,
    pub game: GameState,
    pub player: Player,
    pub stage: Option<Stage>,
    pub combat: Option<CombatWorld>,
    pub dialogue: Option<DialogueVm>,
    pub config: Th07Config,
    pub replay: ReplayController,
    pub popups: PopupManager,
    pub gui: GuiHud,
    pub prev_input: u16,
    pub prev_game_input: u16,
    pub pause_cursor: usize,
    pub stage_fade_frames: i32,
    pub frame: i32,
    pub fps: f32,
}

impl Default for Supervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl Supervisor {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: SupervisorState::MainMenu,
            menu: MainMenu::new(),
            ending: EndingScreen::new(),
            scores: ScoreData::default(),
            game: GameState::default(),
            player: Player::new(ShotType::ReimuA),
            stage: None,
            combat: None,
            dialogue: None,
            config: Th07Config::default(),
            replay: ReplayController::new(),
            popups: PopupManager::new(),
            gui: GuiHud::new(),
            prev_input: 0,
            prev_game_input: 0,
            pause_cursor: 0,
            stage_fade_frames: 0,
            frame: 0,
            fps: 60.0,
        }
    }

    pub fn init(&mut self) {
        // Load persistent `Th07.cfg` (56 bytes) if present
        if let Some(cfg_path) = crate::assets::resolve_path("Th07.cfg") {
            if let Ok(bytes) = std::fs::read(&cfg_path) {
                if let Ok(cfg) = Th07Config::from_bytes(&bytes) {
                    self.config = cfg;
                }
            }
        }
        if let Some(score_path) = crate::assets::resolve_path("score.dat") {
            self.scores = ScoreData::load_from_path(&score_path);
        }
        if let Ok(mut snd) = global_sound().lock() {
            snd.bgm_enabled = self.config.music_mode != 0;
            snd.sfx_enabled = self.config.play_sounds != 0;
            snd.init();
        }
        if let Ok(mut anm) = crate::anm::global_anm().lock() {
            let _ = anm.load_anm("ascii.anm");
            let _ = anm.load_anm("front.anm");
        }
        self.menu.enter();
    }

    fn save_config(&mut self) {
        if let Ok(snd) = global_sound().lock() {
            self.config.music_mode = u8::from(snd.bgm_enabled);
            self.config.play_sounds = u8::from(snd.sfx_enabled);
        }
        #[cfg(feature = "vulkan")]
        {
            self.config.windowed = u8::from(!crate::platform::is_fullscreen());
        }
        if let Some(cfg_path) = crate::assets::resolve_path("Th07.cfg") {
            let _ = std::fs::write(cfg_path, self.config.to_bytes());
        }
    }

    fn record_and_save_score(&mut self) {
        if !self.game.practice && self.game.score > 0 {
            self.scores.record_score(
                self.game.score,
                self.game.shot_type,
                self.game.difficulty,
                self.game.stage,
                "PLAYER",
            );
            if let Some(score_path) = crate::assets::resolve_path("score.dat") {
                let _ = self.scores.save_to_path(&score_path);
            }
        }
    }

    fn start_stage(&mut self, difficulty: Difficulty, shot_type: ShotType, stage_num: i32, practice: bool) {
        self.game = GameState::new(difficulty, shot_type, stage_num, practice);
        self.player = Player::new(shot_type);
        self.stage = Some(Stage::load(stage_num));
        Self::reset_stage_effects(stage_num);
        let combat = CombatWorld::new(stage_num);
        let seed = combat.rng.get_seed();
        self.combat = Some(combat);
        self.dialogue = Some(DialogueVm::load(stage_num, shot_type));
        self.popups.clear();
        {
            let anm = crate::anm::global_anm().lock().ok();
            self.gui.reset_for_stage(true, anm.as_deref());
        }
        self.replay.begin_recording(difficulty, shot_type, self.config);
        self.replay.begin_stage_recording(stage_num, &self.game, seed);
        self.prev_game_input = 0;
        self.state = SupervisorState::InGame;
    }

    fn start_replay_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (difficulty, shot_type, stage_num) = self.replay.load_for_playback(bytes)?;
        self.load_playback_stage(difficulty, shot_type, stage_num);
        Ok(())
    }

    fn start_replay_file(&mut self, filename: &str) {
        let Some(replay_dir) = crate::assets::resolve_path("replay") else {
            return;
        };
        let path = replay_dir.join(filename);
        if let Ok(bytes) = std::fs::read(&path) {
            let _ = self.start_replay_bytes(&bytes);
        }
    }

    fn load_playback_stage(&mut self, difficulty: Difficulty, shot_type: ShotType, stage_num: i32) {
        self.game = GameState::new(difficulty, shot_type, stage_num, false);
        self.player = Player::new(shot_type);
        self.stage = Some(Stage::load(stage_num));
        Self::reset_stage_effects(stage_num);
        let mut combat = CombatWorld::new(stage_num);
        if let Some(seed) = self
            .replay
            .apply_stage_playback_snapshot(stage_num, &mut self.game)
        {
            combat.rng = Rng::new(seed);
        }
        self.combat = Some(combat);
        self.dialogue = Some(DialogueVm::load(stage_num, shot_type));
        self.popups.clear();
        {
            let anm = crate::anm::global_anm().lock().ok();
            self.gui.reset_for_stage(true, anm.as_deref());
        }
        self.prev_game_input = 0;
        self.state = SupervisorState::InGame;
    }

    fn save_current_replay(&mut self) {
        if let Some(replay_dir) = crate::assets::resolve_path("replay") {
            let _ = self.replay.save_to_dir(&replay_dir, self.game.score);
        }
    }

    /// `EffectManager::Reset`/`AddedCallback`: clear the pool and load the
    /// per-stage effect ANM (plus `etama.anm`, which holds the effect scripts).
    fn reset_stage_effects(stage_num: i32) {
        // Lock order everywhere is ANM -> effects; keep it here too.
        if let Ok(mut anm) = crate::anm::global_anm().lock() {
            let _ = anm.load_anm(crate::effect::stage_effect_anm(stage_num));
            let _ = anm.load_anm("etama.anm");
            for file in crate::player::stage::spellcard_anm_files(stage_num) {
                let _ = anm.load_anm(file);
            }
        }
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            fx.reset_for_stage(stage_num);
        }
        crate::player::stage::reset_spellcard_runtime(stage_num);
    }

    fn advance_next_stage(&mut self) {
        if self.replay.is_playing() {
            if let Some(next_stage) = self
                .replay
                .next_recorded_stage(self.game.stage, self.game.difficulty)
            {
                let d = self.game.difficulty;
                let s = self.game.shot_type;
                self.load_playback_stage(d, s, next_stage);
            } else {
                self.replay.stop();
                self.state = SupervisorState::MainMenu;
                self.menu.enter();
            }
            return;
        }
        let next = self.game.stage + 1;
        if self.game.practice {
            self.replay.commit_active_recording(self.game.score);
            self.state = SupervisorState::MainMenu;
            self.menu.enter();
            return;
        }
        if next > 6 || self.game.stage >= 7 {
            self.replay.commit_active_recording(self.game.score);
            self.record_and_save_score();
            self.ending.enter_for_shot(self.game.shot_type);
            self.state = SupervisorState::Ending;
            return;
        }
        self.game.stage = next;
        self.game.stage_frame = 0;
        self.game.graze_in_stage = 0;
        self.game.point_items_stage = 0;
        self.prev_game_input = 0;
        self.player.reset_stage_shots();
        self.player.active_bomb = None;
        self.player.bomb_timer = 0;
        self.stage = Some(Stage::load(next));
        Self::reset_stage_effects(next);
        let combat = CombatWorld::new(next);
        let seed = combat.rng.get_seed();
        self.combat = Some(combat);
        self.dialogue = Some(DialogueVm::load(next, self.game.shot_type));
        self.popups.clear();
        {
            let anm = crate::anm::global_anm().lock().ok();
            self.gui.reset_for_stage(false, anm.as_deref());
        }
        self.stage_fade_frames = 45;
        self.replay.begin_stage_recording(next, &self.game, seed);
    }

    pub fn tick(&mut self, input: u16) {
        self.frame += 1;
        if self.stage_fade_frames > 0 {
            self.stage_fade_frames -= 1;
        }
        let pressed = |bit: u16| (input & bit) != 0 && (self.prev_input & bit) == 0;

        match self.state {
            SupervisorState::MainMenu => {
                match self.menu.update(input, self.prev_input) {
                    MenuAction::None => {}
                    MenuAction::StartGame {
                        difficulty,
                        shot_type,
                        stage,
                        practice,
                    } => {
                        self.start_stage(difficulty, shot_type, stage, practice);
                    }
                    MenuAction::PlayReplay(filename) => {
                        self.start_replay_file(&filename);
                    }
                    MenuAction::SaveConfig => {
                        self.save_config();
                    }
                    MenuAction::Quit => {
                        self.state = SupervisorState::Exit;
                    }
                }
            }
            SupervisorState::InGame => {
                if pressed(button::TH_BUTTON_MENU) || pressed(button::TH_BUTTON_ENTER) {
                    self.state = SupervisorState::Paused;
                    self.pause_cursor = 0;
                    if let Ok(snd) = global_sound().lock() {
                        snd.play_sfx(sfx::PAUSED);
                    }
                } else {
                    if let Ok(anm) = crate::anm::global_anm().lock() {
                        self.gui.tick_ascii_vms(&anm);
                    }
                    let game_input = if self.replay.is_playing() {
                        match self.replay.next_playback_input() {
                            Some(recorded) => recorded,
                            None => {
                                self.advance_next_stage();
                                self.prev_input = input;
                                return;
                            }
                        }
                    } else {
                        self.replay.record_frame(self.game.stage_frame, input, self.fps);
                        input
                    };
                    let mut next_level = false;
                    let mut stage_results = false;
                    if let Some(dlg) = &mut self.dialogue {
                        dlg.update(game_input, self.prev_game_input);
                        next_level = dlg.next_level;
                        stage_results = dlg.stage_results;
                        dlg.stage_results = false;
                    }
                    if stage_results {
                        self.gui.begin_stage_results(&self.game);
                    }
                    if next_level {
                        self.prev_game_input = game_input;
                        self.advance_next_stage();
                        self.prev_input = input;
                        return;
                    }
                    let dialogue_active = self
                        .dialogue
                        .as_ref()
                        .is_some_and(|d| d.is_active());
                    let msg_wait = self
                        .dialogue
                        .as_ref()
                        .is_some_and(|d| d.msg_wait());
                    let bomb = if dialogue_active {
                        false
                    } else {
                        self.player
                            .update(game_input, self.prev_game_input, &mut self.game)
                    };
                    self.prev_game_input = game_input;
                    self.gui.update_ui_fade(
                        self.player.x - crate::ui::PLAYFIELD_X,
                        self.player.y - crate::ui::PLAYFIELD_Y,
                    );
                    if let Some(st) = &mut self.stage {
                        st.update();
                    }
                    // `EffectManager::OnUpdate` runs after the stage camera is
                    // published and before combat, so this frame's spawns draw.
                    let (cam_pos, cam_look) = crate::player::stage::global_camera();
                    let fx_ctx = crate::effect::EffectCtx {
                        cam_pos,
                        cam_look,
                        player_pos: [
                            self.player.x - crate::ui::PLAYFIELD_X,
                            self.player.y - crate::ui::PLAYFIELD_Y,
                            0.0,
                        ],
                        cherry: self.game.cherry,
                        cherry_max: self.game.cherry_max,
                    };
                    if let Ok(anm) = crate::anm::global_anm().lock() {
                        if let Ok(mut fx) = crate::effect::global_effects().lock() {
                            fx.update(&anm, &fx_ctx);
                        }
                    }
                    let mut game_over = false;
                    let mut stage_done = false;
                    let mut popup_requests = Vec::new();
                    let mut framerate_multiplier = 1.0;
                    let mut boss_marker_updates = Vec::new();
                    if let Some(combat) = &mut self.combat {
                        game_over = combat.update(&mut self.player, &mut self.game, bomb, msg_wait);
                        popup_requests = std::mem::take(&mut combat.pending_popups);
                        framerate_multiplier = combat.effective_framerate_multiplier;
                        for e in &combat.enemies {
                            if e.active && e.is_boss && (0..4).contains(&e.boss_id) {
                                let marker_x = if e.has_no_collision { -999.0 } else { e.x };
                                boss_marker_updates.push((e.boss_id as usize, marker_x));
                            }
                        }
                        if let Some(msg_id) = combat.pending_msg.take() {
                            // `GuiImpl::MsgRead`: clear bullets, non-boss
                            // enemies and collect items when a dialogue starts.
                            combat.clear_for_msg();
                            crate::player::stage::ack_msg_read(msg_id);
                            if let Some(dlg) = &mut self.dialogue {
                                dlg.start(msg_id);
                            }
                        }
                        if combat.stage_cleared && combat.clear_timer == 0 {
                            stage_done = true;
                        }
                    }
                    for request in popup_requests {
                        self.popups.apply_request(request);
                    }
                    self.popups.update(framerate_multiplier);
                    if let Some((idx, interrupt)) = self
                        .combat
                        .as_mut()
                        .and_then(|c| c.pending_boss_marker_interrupt.take())
                    {
                        self.gui.set_boss_marker_interrupt(idx, interrupt);
                    }
                    for (idx, marker_x) in boss_marker_updates {
                        self.gui.set_boss_marker(idx, marker_x, 472.0, 0);
                    }
                    if let Some((arg, popup_type)) = self.game.pending_status_popup.take() {
                        self.gui.show_status_popup(arg, popup_type);
                    }
                    if let Some(score) = self
                        .combat
                        .as_mut()
                        .and_then(|c| c.pending_gui_bonus_score.take())
                    {
                        self.gui.show_bonus_score(score);
                    }
                    if let Some(score) = self
                        .combat
                        .as_mut()
                        .and_then(|c| c.pending_gui_spellcard_bonus.take())
                    {
                        self.gui.show_spellcard_bonus(score);
                    }
                    let boss_present = self
                        .combat
                        .as_ref()
                        .is_some_and(|c| c.boss_spawned);
                    let boss_hp = self
                        .combat
                        .as_ref()
                        .and_then(|c| c.active_boss())
                        .map(|b| b.hp as f32 / b.max_hp.max(1) as f32);
                    let life_count = self.config.life_count;
                    let is_replay = self.replay.is_playing();
                    self.gui.advance(
                        &mut self.game,
                        boss_present,
                        boss_hp.unwrap_or(0.0),
                        life_count,
                        is_replay,
                    );
                    if let Ok(anm) = crate::anm::global_anm().lock() {
                        self.gui.tick_vms(&anm);
                    }
                    if game_over {
                        if self.replay.is_playing() {
                            self.replay.stop();
                            self.state = SupervisorState::MainMenu;
                            self.menu.enter();
                        } else {
                            self.replay.commit_active_recording(self.game.score);
                            self.record_and_save_score();
                            self.state = SupervisorState::GameOver;
                            self.pause_cursor = 0;
                        }
                    } else if stage_done {
                        self.advance_next_stage();
                    }
                }
            }
            SupervisorState::Ending => {
                self.ending.update(input, self.prev_input);
                if self.ending.finished {
                    self.state = SupervisorState::MainMenu;
                    self.menu.enter();
                }
            }
            SupervisorState::Paused => {
                let item_count = if self.replay.is_recording() { 4 } else { 3 };
                if pressed(button::TH_BUTTON_Q) {
                    self.state = SupervisorState::Exit;
                } else if pressed(button::TH_BUTTON_UP) {
                    self.pause_cursor = (self.pause_cursor + item_count - 1) % item_count;
                } else if pressed(button::TH_BUTTON_DOWN) {
                    self.pause_cursor = (self.pause_cursor + 1) % item_count;
                } else if pressed(button::TH_BUTTON_MENU) {
                    self.state = SupervisorState::InGame;
                } else if pressed(button::TH_BUTTON_SHOOT) || pressed(button::TH_BUTTON_ENTER) {
                    if self.replay.is_recording() {
                        match self.pause_cursor {
                            0 => self.state = SupervisorState::InGame,
                            1 => {
                                let d = self.game.difficulty;
                                let s = self.game.shot_type;
                                let st = self.game.stage;
                                let p = self.game.practice;
                                self.start_stage(d, s, st, p);
                            }
                            2 => {
                                self.save_current_replay();
                            }
                            _ => {
                                self.replay.stop();
                                self.state = SupervisorState::MainMenu;
                                self.menu.enter();
                            }
                        }
                    } else {
                        match self.pause_cursor {
                            0 => self.state = SupervisorState::InGame,
                            1 => {
                                let d = self.game.difficulty;
                                let s = self.game.shot_type;
                                let st = self.game.stage;
                                let p = self.game.practice;
                                self.start_stage(d, s, st, p);
                            }
                            _ => {
                                self.replay.stop();
                                self.state = SupervisorState::MainMenu;
                                self.menu.enter();
                            }
                        }
                    }
                }
            }
            SupervisorState::GameOver => {
                if pressed(button::TH_BUTTON_UP) || pressed(button::TH_BUTTON_DOWN) {
                    self.pause_cursor = (self.pause_cursor + 1) % 2;
                } else if pressed(button::TH_BUTTON_MENU) {
                    self.replay.stop();
                    self.state = SupervisorState::MainMenu;
                    self.menu.enter();
                } else if pressed(button::TH_BUTTON_SHOOT) || pressed(button::TH_BUTTON_ENTER) {
                    if self.pause_cursor == 0 {
                        self.save_current_replay();
                    } else {
                        self.replay.stop();
                        self.state = SupervisorState::MainMenu;
                        self.menu.enter();
                    }
                }
            }
            SupervisorState::Exit => {}
        }

        self.prev_input = input;
    }

    pub fn draw(&self) {
        match self.state {
            SupervisorState::MainMenu => {
                self.menu.draw(&self.scores);
            }
            SupervisorState::Ending => {
                self.ending.draw(&self.game);
            }
            SupervisorState::InGame | SupervisorState::Paused | SupervisorState::GameOver => {
                if let Some(st) = &self.stage {
                    st.draw(self.frame);
                }
                if let Ok(anm) = crate::anm::global_anm().lock() {
                    // `Stage.cpp:646-675`: DrawLayer1Effects then the
                    // spellcard transition square / background VMs.
                    if crate::player::stage::spellcard_state()
                        <= crate::player::stage::SPELLCARD_STATE_STARTING
                    {
                        if let Ok(fx) = crate::effect::global_effects().lock() {
                            fx.draw_layer1(&anm);
                        }
                    }
                    crate::player::stage::draw_spellcard_phase(&anm);
                    if let Ok(fx) = crate::effect::global_effects().lock() {
                        fx.draw(&anm);
                    }
                }
                if let Some(combat) = &self.combat {
                    combat.draw();
                }
                self.player.draw(&self.game, self.frame);
                self.popups.draw(
                    self.player.x - crate::ui::PLAYFIELD_X,
                    self.player.y - crate::ui::PLAYFIELD_Y,
                );
                if let Some(dlg) = &self.dialogue {
                    dlg.draw();
                }
                if self.stage_fade_frames > 0 {
                    let alpha = ((self.stage_fade_frames as f32 / 45.0).clamp(0.0, 1.0) * 255.0) as u32;
                    draw_solid_rect(32.0, 16.0, 384.0, 448.0, alpha << 24, false);
                }

                let spellcard_active = self
                    .combat
                    .as_ref()
                    .is_some_and(|c| c.spellcard_active());
                let (b_name, b_hp, sc_name, sc_secs) = match self
                    .combat
                    .as_ref()
                    .and_then(|c| c.active_boss())
                {
                    Some(boss) => (
                        Some(boss.name),
                        Some(boss.hp as f32 / boss.max_hp.max(1) as f32),
                        boss.spellcard.as_deref().filter(|_| spellcard_active),
                        spellcard_active
                            .then_some(((boss.max_timer - boss.timer).max(0)) / 60),
                    ),
                    None => (None, None, None, None),
                };
                let boss_present = self
                    .combat
                    .as_ref()
                    .is_some_and(|c| c.boss_spawned);
                draw_hud(
                    &self.gui,
                    &self.game,
                    boss_present,
                    b_name,
                    b_hp,
                    sc_name,
                    sc_secs,
                    self.player.x,
                    self.player.border_state,
                    self.config.life_count,
                    self.replay.is_playing(),
                );
                if self.replay.is_playing() {
                    draw_text_centered("REPLAY", 76.0, 26.0, 1.3, 0xffaa_eeff);
                }

                if self.state == SupervisorState::Paused {
                    draw_solid_rect(32.0, 16.0, 384.0, 448.0, 0xaa10_0818, false);
                    let drew_pause_title = crate::anm::global_anm()
                        .lock()
                        .ok()
                        .is_some_and(|anm| {
                            anm.draw_entry_sprite(
                                "ascii.anm",
                                2,
                                0,
                                224.0,
                                146.0,
                                1.2,
                                1.2,
                                0.0,
                                0xffff_ffff,
                                false,
                            )
                        });
                    if !drew_pause_title {
                        draw_text_centered("PAUSED", 224.0, 140.0, 2.6, 0xffff_ccff);
                    }
                    let items: &[(&str, Option<i32>)] = if self.replay.is_recording() {
                        &[
                            ("Resume", Some(1)),
                            ("Restart Stage", Some(3)),
                            ("Save Replay", None),
                            ("Return to Title", Some(2)),
                        ]
                    } else {
                        &[
                            ("Resume", Some(1)),
                            ("Restart Stage", Some(3)),
                            ("Return to Title", Some(2)),
                        ]
                    };
                    for (i, (label, sp_opt)) in items.iter().enumerate() {
                        let selected = i == self.pause_cursor;
                        let y = 214.0 + i as f32 * 36.0;
                        let mut drew = false;
                        if let Some(sp_id) = *sp_opt {
                            let (ox, oy, col) = if selected {
                                (-2.0, -2.0, 0xffff_ffff)
                            } else {
                                (0.0, 0.0, 0xaa88_8899)
                            };
                            drew = crate::anm::global_anm().lock().ok().is_some_and(|anm| {
                                anm.draw_entry_sprite(
                                    "ascii.anm",
                                    2,
                                    sp_id,
                                    224.0 + ox,
                                    y + oy,
                                    1.0,
                                    1.0,
                                    0.0,
                                    col,
                                    false,
                                )
                            });
                        }
                        if !drew {
                            let col = if selected { 0xffff_ee66 } else { 0xffdd_ccee };
                            draw_text_centered(label, 224.0, y - 6.0, 1.75, col);
                        }
                    }
                    if let Some(saved) = &self.replay.last_saved_file {
                        draw_text_centered(
                            &format!("SAVED: {saved}"),
                            224.0,
                            350.0,
                            1.2,
                            0xff88_ffaa,
                        );
                    }
                    draw_text_centered("Q: INSTANT QUIT", 224.0, 382.0, 1.2, 0xffaa_99bb);
                } else if self.state == SupervisorState::GameOver {
                    draw_solid_rect(32.0, 16.0, 384.0, 448.0, 0xbb18_0410, false);
                    draw_text_centered("GAME OVER", 224.0, 170.0, 2.8, 0xffff_6688);
                    let items: &[(&str, Option<i32>)] = &[
                        ("Save Replay", None),
                        ("Return to Title", Some(2)),
                    ];
                    for (i, (label, sp_opt)) in items.iter().enumerate() {
                        let selected = i == self.pause_cursor;
                        let y = 246.0 + i as f32 * 40.0;
                        let mut drew = false;
                        if let Some(sp_id) = *sp_opt {
                            let (ox, oy, col) = if selected {
                                (-2.0, -2.0, 0xffff_ffff)
                            } else {
                                (0.0, 0.0, 0xaa88_8899)
                            };
                            drew = crate::anm::global_anm().lock().ok().is_some_and(|anm| {
                                anm.draw_entry_sprite(
                                    "ascii.anm",
                                    2,
                                    sp_id,
                                    224.0 + ox,
                                    y + oy,
                                    1.0,
                                    1.0,
                                    0.0,
                                    col,
                                    false,
                                )
                            });
                        }
                        if !drew {
                            let col = if selected { 0xffff_ee66 } else { 0xffdd_ccee };
                            draw_text_centered(label, 224.0, y - 6.0, 1.8, col);
                        }
                    }
                    if let Some(saved) = &self.replay.last_saved_file {
                        draw_text_centered(
                            &format!("SAVED: {saved}"),
                            224.0,
                            330.0,
                            1.25,
                            0xff88_ffaa,
                        );
                    }
                }
            }
            SupervisorState::Exit => {}
        }
    }
}

/// Runs the native Wayland + Vulkan/GL 60 FPS game loop.
#[cfg(feature = "vulkan")]
pub fn run_game_loop() -> Result<(), String> {
    crate::platform::init(1024, 768, WINDOW_TITLE)?;
    let mut supervisor = Supervisor::new();
    supervisor.init();

    // `TH07_TRACE_FRAMES=1` prints one line per second of game time. If the
    // loop ever stalls, the last line names the exact frame/state/subsystem
    // counts, which is the quickest way to tell a deadlock (frame stops
    // advancing) from a slow frame (frame advances, fps collapses).
    let trace = std::env::var_os("TH07_TRACE_FRAMES").is_some();

    let frame_dur = Duration::from_nanos(16_666_667);
    let mut fps_timer = Instant::now();
    let mut fps_frames = 0u32;

    while supervisor.state != SupervisorState::Exit && !crate::platform::is_closing() {
        let start = Instant::now();
        let pad_mapping = controller::mapping_from_cfg(supervisor.config.controller_mapping);
        let pad_bits = controller::poll_input_bits(
            pad_mapping,
            supervisor.config.pad_axis_x,
            supervisor.config.pad_axis_y,
        );
        let input = crate::platform::raw_input_bits() | pad_bits;
        supervisor.tick(input);

        if trace && supervisor.frame % 60 == 0 {
            let (enemies, bullets, items) = supervisor
                .combat
                .as_ref()
                .map(|c| (c.enemies.len(), c.bullets.len(), c.items.len()))
                .unwrap_or((0, 0, 0));
            eprintln!(
                "[th07] frame={} state={:?} stage={} enemies={} bullets={} items={} fps={:.1}",
                supervisor.frame,
                supervisor.state,
                supervisor.game.stage,
                enemies,
                bullets,
                items,
                supervisor.fps
            );
        }

        crate::platform::begin_frame();
        crate::platform::clear(1, 0xff0d_0618);
        supervisor.draw();
        crate::platform::end_frame();

        fps_frames += 1;
        let elapsed_fps = fps_timer.elapsed();
        if elapsed_fps >= Duration::from_millis(500) {
            supervisor.fps = fps_frames as f32 / elapsed_fps.as_secs_f32();
            fps_frames = 0;
            fps_timer = Instant::now();
        }

        let spent = start.elapsed();
        if spent < frame_dur {
            std::thread::sleep(frame_dur - spent);
        }
    }

    if let Ok(mut snd) = global_sound().lock() {
        snd.stop_bgm();
    }
    Ok(())
}

#[cfg(not(feature = "vulkan"))]
pub fn run_game_loop() -> Result<(), String> {
    Err("th07 was built without the `vulkan` feature".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supervisor_advances_stage_when_dialogue_reaches_next_level() {
        use crate::ui::msg_parser::{MsgFile, MsgInstr};

        let mut sup = Supervisor::new();
        sup.state = SupervisorState::InGame;
        sup.game = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        sup.player = Player::new(ShotType::ReimuA);
        sup.stage = Some(Stage::load(1));
        sup.combat = Some(CombatWorld::new(1));
        let mut dlg = DialogueVm::load(1, ShotType::ReimuA);
        dlg.msg_file = Some(MsgFile {
            scripts: vec![vec![MsgInstr {
                time: 0,
                opcode: 11, // MSG_NEXT_LEVEL
                args: vec![],
            }]],
        });
        dlg.start(0);
        sup.dialogue = Some(dlg);

        sup.tick(0);
        assert_eq!(sup.state, SupervisorState::InGame);
        assert_eq!(sup.game.stage, 2);
    }

    #[test]
    fn supervisor_records_and_replays_player_movement_deterministically() {
        let mut sup = Supervisor::new();
        sup.start_stage(Difficulty::Normal, ShotType::ReimuA, 1, false);
        assert!(sup.replay.is_recording());

        // Move right for 10 frames, then up-left with focus for 10 frames.
        for _ in 0..10 {
            sup.tick(button::TH_BUTTON_RIGHT);
        }
        for _ in 0..10 {
            sup.tick(button::TH_BUTTON_UP | button::TH_BUTTON_LEFT | button::TH_BUTTON_FOCUS);
        }
        let recorded_x = sup.player.x;
        let recorded_y = sup.player.y;

        let bytes = sup
            .replay
            .export_recorded_bytes(sup.game.score)
            .expect("recorded T7RP bytes");

        let mut replay_sup = Supervisor::new();
        replay_sup
            .start_replay_bytes(&bytes)
            .expect("load recorded replay");
        assert!(replay_sup.replay.is_playing());

        // Feed zero live inputs: playback must drive the player to the exact same position.
        for _ in 0..20 {
            replay_sup.tick(0);
        }
        assert!(
            (replay_sup.player.x - recorded_x).abs() < 1e-4
                && (replay_sup.player.y - recorded_y).abs() < 1e-4,
            "replay position ({}, {}) must match recorded ({}, {})",
            replay_sup.player.x,
            replay_sup.player.y,
            recorded_x,
            recorded_y
        );

        // One more tick exhausts the 20 recorded frames and returns to MainMenu.
        replay_sup.tick(0);
        assert_eq!(replay_sup.state, SupervisorState::MainMenu);
        assert!(!replay_sup.replay.is_playing());
    }
}
