//! Touhou 07 `Supervisor` state machine and 60 FPS Wayland/Vulkan/GL main loop.

use std::time::{Duration, Instant};

use crate::anm::draw_solid_rect;
use crate::combat::CombatWorld;
use crate::core::button;
use crate::game::{Difficulty, GameState, ShotType};
use crate::player::{Player, Stage};
use crate::replay::Th07Config;
use crate::screens::{EndingScreen, MainMenu, MenuAction, ScoreData};
use crate::sound::{global_sound, sfx};
use crate::ui::ascii_manager::draw_text_centered;
use crate::ui::dialogue::DialogueVm;
use crate::ui::draw_hud;

/// Official Japanese window title (rendered natively via pure-Rust `ab_glyph`
/// with automatic CJK+Latin font selection on GNOME/Adwaita Wayland CSD).
pub const WINDOW_TITLE: &str = "東方妖々夢　〜 Perfect Cherry Blossom";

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
    pub prev_input: u16,
    pub pause_cursor: usize,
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
            prev_input: 0,
            pause_cursor: 0,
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
        self.combat = Some(CombatWorld::new(stage_num));
        self.dialogue = Some(DialogueVm::load(stage_num, shot_type));
        self.state = SupervisorState::InGame;
    }

    /// `EffectManager::Reset`/`AddedCallback`: clear the pool and load the
    /// per-stage effect ANM (plus `etama.anm`, which holds the effect scripts).
    fn reset_stage_effects(stage_num: i32) {
        // Lock order everywhere is ANM -> effects; keep it here too.
        if let Ok(mut anm) = crate::anm::global_anm().lock() {
            let _ = anm.load_anm(crate::effect::stage_effect_anm(stage_num));
            let _ = anm.load_anm("etama.anm");
        }
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            fx.reset_for_stage(stage_num);
        }
    }

    fn advance_next_stage(&mut self) {
        let next = self.game.stage + 1;
        if self.game.practice {
            self.state = SupervisorState::MainMenu;
            self.menu.enter();
            return;
        }
        if next > 6 || self.game.stage >= 7 {
            self.record_and_save_score();
            self.ending.enter();
            self.state = SupervisorState::Ending;
            return;
        }
        self.game.stage = next;
        self.game.stage_frame = 0;
        self.stage = Some(Stage::load(next));
        Self::reset_stage_effects(next);
        self.combat = Some(CombatWorld::new(next));
        self.dialogue = Some(DialogueVm::load(next, self.game.shot_type));
    }

    pub fn tick(&mut self, input: u16) {
        self.frame += 1;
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
                    let dialogue_active = self
                        .dialogue
                        .as_ref()
                        .is_some_and(|d| d.is_active());
                    if let Some(dlg) = &mut self.dialogue {
                        dlg.update(input, self.prev_input);
                    }
                    let bomb = if dialogue_active {
                        false
                    } else {
                        self.player.update(input, self.prev_input, &mut self.game)
                    };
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
                    if let Some(combat) = &mut self.combat {
                        game_over = combat.update(&mut self.player, &mut self.game, bomb, dialogue_active);
                        if let Some(msg_id) = combat.pending_msg.take() {
                            if let Some(dlg) = &mut self.dialogue {
                                dlg.start(msg_id);
                            }
                        }
                        if combat.stage_cleared && combat.clear_timer == 0 {
                            stage_done = true;
                        }
                    }
                    if game_over {
                        self.record_and_save_score();
                        self.state = SupervisorState::GameOver;
                        self.pause_cursor = 0;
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
                if pressed(button::TH_BUTTON_Q) {
                    self.state = SupervisorState::Exit;
                } else if pressed(button::TH_BUTTON_UP) {
                    self.pause_cursor = (self.pause_cursor + 2) % 3;
                } else if pressed(button::TH_BUTTON_DOWN) {
                    self.pause_cursor = (self.pause_cursor + 1) % 3;
                } else if pressed(button::TH_BUTTON_MENU) {
                    self.state = SupervisorState::InGame;
                } else if pressed(button::TH_BUTTON_SHOOT) || pressed(button::TH_BUTTON_ENTER) {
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
                            self.state = SupervisorState::MainMenu;
                            self.menu.enter();
                        }
                    }
                }
            }
            SupervisorState::GameOver => {
                if pressed(button::TH_BUTTON_SHOOT)
                    || pressed(button::TH_BUTTON_ENTER)
                    || pressed(button::TH_BUTTON_MENU)
                {
                    self.state = SupervisorState::MainMenu;
                    self.menu.enter();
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
                    if let Ok(fx) = crate::effect::global_effects().lock() {
                        fx.draw(&anm);
                    }
                }
                if let Some(combat) = &self.combat {
                    combat.draw();
                }
                self.player.draw(&self.game, self.frame);
                if let Some(dlg) = &self.dialogue {
                    dlg.draw();
                }

                let (b_name, b_hp, b_x, sc_name, sc_secs) = match self
                    .combat
                    .as_ref()
                    .and_then(|c| c.active_boss())
                {
                    Some(boss) => (
                        Some(boss.name),
                        Some(boss.hp as f32 / boss.max_hp.max(1) as f32),
                        Some(boss.x),
                        boss.spellcard.as_deref(),
                        Some(((boss.max_timer - boss.timer).max(0)) / 60),
                    ),
                    None => (None, None, None, None, None),
                };
                draw_hud(&self.game, b_name, b_hp, b_x, sc_name, sc_secs, self.fps);

                if self.state == SupervisorState::Paused {
                    draw_solid_rect(32.0, 16.0, 384.0, 448.0, 0xaa10_0818, false);
                    draw_text_centered("PAUSED", 224.0, 150.0, 2.6, 0xffff_ccff);
                    for (i, label) in ["Resume", "Restart Stage", "Return to Title"].iter().enumerate() {
                        let col = if i == self.pause_cursor {
                            0xffff_ee66
                        } else {
                            0xffdd_ccee
                        };
                        draw_text_centered(label, 224.0, 220.0 + i as f32 * 36.0, 1.8, col);
                    }
                    draw_text_centered("Q: INSTANT QUIT", 224.0, 360.0, 1.2, 0xffaa_99bb);
                } else if self.state == SupervisorState::GameOver {
                    draw_solid_rect(32.0, 16.0, 384.0, 448.0, 0xbb18_0410, false);
                    draw_text_centered("GAME OVER", 224.0, 190.0, 2.8, 0xffff_6688);
                    draw_text_centered("PRESS J / ENTER TO RETURN", 224.0, 260.0, 1.4, 0xffff_eeff);
                }
            }
            SupervisorState::Exit => {}
        }
    }
}

/// Runs the native Wayland + Vulkan/GL 60 FPS game loop.
#[cfg(feature = "vulkan")]
pub fn run_game_loop() -> Result<(), String> {
    crate::platform::init(800, 600, WINDOW_TITLE)?;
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
        let input = crate::platform::raw_input_bits();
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
