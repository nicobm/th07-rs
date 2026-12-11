//! Touhou 07 `Supervisor` state machine and 60 FPS Wayland/Vulkan/GL main loop.

use std::time::{Duration, Instant};

use crate::anm::draw_solid_rect;
use crate::combat::CombatWorld;
use crate::core::button;
use crate::game::{Difficulty, GameState, ShotType};
use crate::player::{Player, Stage};
use crate::screens::{MainMenu, MenuAction};
use crate::sound::{global_sound, sfx};
use crate::ui::ascii_manager::draw_text_centered;
use crate::ui::draw_hud;

/// Official Japanese window title (rendered natively via pure-Rust `ab_glyph`
/// with automatic CJK+Latin font selection on GNOME/Adwaita Wayland CSD).
pub const WINDOW_TITLE: &str = "東方妖々夢　〜 Perfect Cherry Blossom";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupervisorState {
    MainMenu,
    InGame,
    Paused,
    GameOver,
    Exit,
}

pub struct Supervisor {
    pub state: SupervisorState,
    pub menu: MainMenu,
    pub game: GameState,
    pub player: Player,
    pub stage: Option<Stage>,
    pub combat: Option<CombatWorld>,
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
            game: GameState::default(),
            player: Player::new(),
            stage: None,
            combat: None,
            prev_input: 0,
            pause_cursor: 0,
            frame: 0,
            fps: 60.0,
        }
    }

    pub fn init(&mut self) {
        if let Ok(mut snd) = global_sound().lock() {
            snd.init();
        }
        self.menu.enter();
    }

    fn start_stage(&mut self, difficulty: Difficulty, shot_type: ShotType, stage_num: i32, practice: bool) {
        self.game = GameState::new(difficulty, shot_type, stage_num, practice);
        self.player = Player::new();
        self.stage = Some(Stage::load(stage_num));
        self.combat = Some(CombatWorld::new(stage_num));
        self.state = SupervisorState::InGame;
    }

    fn advance_next_stage(&mut self) {
        let next = self.game.stage + 1;
        if self.game.practice || next > 6 || self.game.stage >= 7 {
            self.state = SupervisorState::MainMenu;
            self.menu.enter();
            return;
        }
        self.game.stage = next;
        self.game.stage_frame = 0;
        self.stage = Some(Stage::load(next));
        self.combat = Some(CombatWorld::new(next));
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
                    let bomb = self.player.update(input, self.prev_input, &mut self.game);
                    if let Some(st) = &mut self.stage {
                        st.update();
                    }
                    let mut game_over = false;
                    let mut stage_done = false;
                    if let Some(combat) = &mut self.combat {
                        game_over = combat.update(&mut self.player, &mut self.game, bomb);
                        if combat.stage_cleared && combat.clear_timer == 0 {
                            stage_done = true;
                        }
                    }
                    if game_over {
                        self.state = SupervisorState::GameOver;
                        self.pause_cursor = 0;
                    } else if stage_done {
                        self.advance_next_stage();
                    }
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
                self.menu.draw();
            }
            SupervisorState::InGame | SupervisorState::Paused | SupervisorState::GameOver => {
                if let Some(st) = &self.stage {
                    st.draw(self.frame);
                }
                if let Some(combat) = &self.combat {
                    combat.draw();
                }
                self.player.draw(&self.game, self.frame);

                let (b_name, b_hp, b_x, sc_name, sc_secs) = match self
                    .combat
                    .as_ref()
                    .and_then(|c| c.active_boss())
                {
                    Some(boss) => (
                        Some(boss.name),
                        Some(boss.hp as f32 / boss.max_hp.max(1) as f32),
                        Some(boss.x),
                        boss.spellcard,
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

    let frame_dur = Duration::from_nanos(16_666_667);
    let mut fps_timer = Instant::now();
    let mut fps_frames = 0u32;

    while supervisor.state != SupervisorState::Exit && !crate::platform::is_closing() {
        let start = Instant::now();
        let input = crate::platform::raw_input_bits();
        supervisor.tick(input);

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
