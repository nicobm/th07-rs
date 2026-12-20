//! Touhou 07 `Player` (Reimu, Marisa, Sakuya with real `player00/01/02.anm`
//! & `etama.anm` sprites) and 3D `Stage` (`.std` background).

pub mod bomb_data;
pub mod shots;
pub mod sht_parser;
pub mod stage;
pub mod std_parser;

pub use bomb_data::{ActiveBombState, BombSpec};
pub use sht_parser::{ShtFile, ShtHeader};
pub use shots::{
    BombDamageRegion, OptionState, PlayerBullet, PlayerBulletTimer, ShtEntryKey,
    MAX_BULLET_HISTORY, MAX_PLAYER_BULLETS,
};

use crate::anm::{draw_solid_rect, global_anm};
use crate::core::button;
use crate::game::{GameState, ShotType};
use crate::sound::{global_sound, sfx};
use crate::ui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};
pub use stage::Stage;
pub use std_parser::StdFile;

#[derive(Clone, Debug)]
pub struct Player {
    pub x: f32,
    pub y: f32,
    pub focused: bool,
    pub move_dir: i8,
    pub anim_tick: i32,
    pub invuln_timer: i32,
    pub bomb_timer: i32,
    pub active_bomb: Option<ActiveBombState>,
    pub deathbomb_timer: i32,
    pub anm_key: String,
    pub sht_header: Option<ShtHeader>,
    pub sht: Option<ShtFile>,
    pub sht_focus: Option<ShtFile>,
    pub bullets: Vec<PlayerBullet>,
    pub shot_type: ShotType,

    // `Player` option / shot state (`Player.hpp:229-282`).
    pub option_state: OptionState,
    pub option_angle: f32,
    pub focus_movement_timer: i32,
    pub options_position: [[f32; 2]; 2],
    pub focus_effect: Option<usize>,
    pub timers: [PlayerBulletTimer; 3],
    pub fire_bullet_timer: i32,
    pub fire_bullet_prev: i32,
    pub position_of_last_enemy_hit: [f32; 2],
    pub sakuya_target_position: [f32; 2],
    pub targeting_enemy: bool,
    pub bomb_damage_regions: [BombDamageRegion; 112],
    pub bomb_particle_time: u8,
    pub next_bullet_uid: u64,
}

impl Default for Player {
    fn default() -> Self {
        Self::new(ShotType::ReimuA)
    }
}

impl Player {
    #[must_use]
    pub fn new(shot_type: ShotType) -> Self {
        let anm_key = match shot_type {
            ShotType::ReimuA | ShotType::ReimuB => "player00.anm",
            ShotType::MarisaA | ShotType::MarisaB => "player01.anm",
            ShotType::SakuyaA | ShotType::SakuyaB => "player02.anm",
        }
        .to_owned();

        if let Ok(mut anm) = global_anm().lock() {
            let _ = anm.load_anm(&anm_key);
            let _ = anm.load_anm("etama.anm");
        }

        let sht = crate::assets::read_game_file(sht_parser::SHOOTER_FILES[shot_type as usize])
            .ok()
            .and_then(|bytes| ShtFile::parse(&bytes).ok());
        let sht_focus = crate::assets::read_game_file(
            sht_parser::SHOOTER_FILES_FOCUS[shot_type as usize],
        )
        .ok()
        .and_then(|bytes| ShtFile::parse(&bytes).ok());
        let sht_header = sht.as_ref().map(|file| file.header.clone());
        let x = PLAYFIELD_X + PLAYFIELD_W * 0.5;
        let y = PLAYFIELD_Y + PLAYFIELD_H - 64.0;

        Self {
            x,
            y,
            focused: false,
            move_dir: 0,
            anim_tick: 0,
            invuln_timer: 120,
            bomb_timer: 0,
            active_bomb: None,
            deathbomb_timer: 0,
            anm_key,
            sht_header,
            sht,
            sht_focus,
            bullets: Vec::with_capacity(128),
            shot_type,
            option_state: OptionState::Unfocused,
            option_angle: -std::f32::consts::FRAC_PI_2,
            focus_movement_timer: 0,
            options_position: [[x, y], [x, y]],
            focus_effect: None,
            timers: [
                PlayerBulletTimer::default(),
                PlayerBulletTimer::default(),
                PlayerBulletTimer::default(),
            ],
            fire_bullet_timer: -1,
            fire_bullet_prev: -999,
            position_of_last_enemy_hit: [-999.0, -999.0],
            sakuya_target_position: [-999.0, -999.0],
            targeting_enemy: false,
            bomb_damage_regions: [BombDamageRegion::default(); 112],
            bomb_particle_time: 0,
            next_bullet_uid: 0,
        }
    }

    /// Resets per-stage shot/timer state, matching `Player::AddedCallback`'s
    /// fresh `PlayerBullet[96]` table and `fireBulletTimer = -1`.
    pub fn reset_stage_shots(&mut self) {
        self.bullets.clear();
        self.fire_bullet_timer = -1;
        self.fire_bullet_prev = -999;
        self.timers = [
            PlayerBulletTimer::default(),
            PlayerBulletTimer::default(),
            PlayerBulletTimer::default(),
        ];
        self.focus_effect = None;
        self.option_angle = -std::f32::consts::FRAC_PI_2;
        self.option_state = OptionState::Unfocused;
        self.focus_movement_timer = 0;
        self.options_position = [[self.x, self.y], [self.x, self.y]];
        self.position_of_last_enemy_hit = [-999.0, -999.0];
        self.sakuya_target_position = [-999.0, -999.0];
        self.targeting_enemy = false;
        self.bomb_particle_time = 0;
        for region in &mut self.bomb_damage_regions {
            *region = BombDamageRegion::default();
        }
        self.init_shot_state();
    }

    pub fn update(&mut self, input: u16, prev_input: u16, state: &mut GameState) -> bool {
        let mut bomb_just_activated = false;
        self.anim_tick += 1;
        self.focused = (input & button::TH_BUTTON_FOCUS) != 0;

        let mut dx = 0.0f32;
        let mut dy = 0.0f32;
        if (input & button::TH_BUTTON_LEFT) != 0 {
            dx -= 1.0;
        }
        if (input & button::TH_BUTTON_RIGHT) != 0 {
            dx += 1.0;
        }
        if (input & button::TH_BUTTON_UP) != 0 {
            dy -= 1.0;
        }
        if (input & button::TH_BUTTON_DOWN) != 0 {
            dy += 1.0;
        }
        self.move_dir = if dx < 0.0 {
            -1
        } else if dx > 0.0 {
            1
        } else {
            0
        };
        let is_diag = dx != 0.0 && dy != 0.0;
        let speed = if let Some(h) = &self.sht_header {
            match (self.focused, is_diag) {
                (false, false) => h.speed,
                (true, false) => h.speed_focus,
                (false, true) => h.speed_diagonal,
                (true, true) => h.speed_diagonal_focus,
            }
        } else {
            let (fast, slow) = state.shot_type.move_speeds();
            let base = if self.focused { slow } else { fast };
            if is_diag {
                base * std::f32::consts::FRAC_1_SQRT_2
            } else {
                base
            }
        };
        let horizontal_velocity = dx * speed;

        self.x = (self.x + dx * speed).clamp(PLAYFIELD_X + 12.0, PLAYFIELD_X + PLAYFIELD_W - 12.0);
        self.y = (self.y + dy * speed).clamp(PLAYFIELD_Y + 18.0, PLAYFIELD_Y + PLAYFIELD_H - 18.0);

        if self.invuln_timer > 0 {
            self.invuln_timer -= 1;
        }
        if self.bomb_timer > 0 {
            self.bomb_timer -= 1;
        }
        if let Some(bomb) = &mut self.active_bomb {
            state.cherry = (state.cherry - bomb.cherry_drain_per_frame).max(0);
            if !bomb.tick() {
                self.active_bomb = None;
            }
        }

        // Bomb / Spellcard (K or X) using official `BombData.cpp` parameters.
        let bomb_pressed =
            (input & button::TH_BUTTON_BOMB) != 0 && (prev_input & button::TH_BUTTON_BOMB) == 0;
        if bomb_pressed && self.bomb_timer == 0 && state.bombs > 0 {
            state.bombs -= 1;
            state.decrease_subrank(200);
            let bomb = ActiveBombState::start(
                state.shot_type,
                self.focused,
                state.cherry,
                0,
                state.difficulty,
                self.x - PLAYFIELD_X,
            );
            self.bomb_timer = bomb.spec.duration;
            self.invuln_timer = self.invuln_timer.max(bomb.spec.invuln_frames);
            self.active_bomb = Some(bomb);
            bomb_just_activated = true;
            if let Ok(snd) = global_sound().lock() {
                snd.play_sfx(sfx::BOMB);
            }
        }

        // `UpdateBombProjectiles` clears all bomb damage-region widths every
        // frame before `UpdateShots` (via PlayerLaser) repopulates them.
        self.clear_bomb_damage_regions();

        // `HandlePlayerInputs`: option placement state machine.
        self.update_options(state);

        // Shooting option-angle steering (Sakuya's rotating options).
        let shoot_held = (input & button::TH_BUTTON_SHOOT) != 0;
        if shoot_held && !self.focused {
            let pi = std::f32::consts::PI;
            if horizontal_velocity != 0.0 {
                let angle_step = -(horizontal_velocity / 4.0) * pi / 5.0 / 10.0;
                self.option_angle -= angle_step;
                if self.option_angle < -(7.0 * pi / 10.0) {
                    self.option_angle = -(7.0 * pi / 10.0);
                } else if self.option_angle > -(3.0 * pi / 10.0) {
                    self.option_angle = -(3.0 * pi / 10.0);
                }
            } else if (self.option_angle - (-pi / 2.0)).abs() > pi / 100.0 {
                let angle_step = if self.option_angle < -pi / 2.0 {
                    pi / 50.0
                } else {
                    -pi / 50.0
                };
                self.option_angle += angle_step;
            } else {
                self.option_angle = -pi / 2.0;
            }
        }
        if shoot_held {
            self.start_fire_bullet_timer();
        }

        // `UpdateShots` then `UpdateFireBulletTimer`, matching `Player::OnUpdate`.
        self.update_shots();
        self.update_fire_bullet_timer(state.power);
        self.update_ui();

        bomb_just_activated
    }

    fn spawn_focus_effect(&mut self, state: &GameState) {
        let (cam_pos, cam_look) = stage::global_camera();
        let ctx = crate::effect::EffectCtx {
            cam_pos,
            cam_look,
            player_pos: [
                self.x - PLAYFIELD_X,
                self.y - PLAYFIELD_Y,
                0.0,
            ],
            cherry: state.cherry,
            cherry_max: state.cherry_max,
        };
        let guard = global_anm().lock().ok();
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            self.focus_effect = fx.spawn_special_effect(
                24,
                [self.x - PLAYFIELD_X, self.y - PLAYFIELD_Y, 0.0],
                2,
                0xffff_ffff,
                &ctx,
                guard.as_deref(),
            );
        }
    }

    fn interrupt_focus_effect(&mut self) {
        if let Some(slot) = self.focus_effect.take() {
            if let Ok(mut fx) = crate::effect::global_effects().lock() {
                if let Some(effect) = fx.effect_mut(slot) {
                    effect.vm.pending_interrupt = 1;
                }
            }
        }
    }

    /// `Player::HandlePlayerInputs` option-position/state block
    /// (`Player.cpp:1413-1610`), including Sakuya B's rotating option spread.
    fn update_options(&mut self, state: &GameState) {
        self.options_position[0] = [self.x, self.y];
        self.options_position[1] = [self.x, self.y];
        let focused = self.focused;
        let pi = std::f32::consts::PI;

        if self.shot_type != ShotType::SakuyaB {
            let mut offset_x = 0.0f32;
            let mut offset_y = 0.0f32;
            let mut phase = self.option_state;
            for _ in 0..4 {
                let mut fallthrough = false;
                match phase {
                    OptionState::Hidden => {
                        self.focus_movement_timer = 0;
                    }
                    OptionState::Unfocused => {
                        offset_x = 24.0;
                        self.focus_movement_timer = 0;
                        if focused {
                            self.option_state = OptionState::Focusing;
                            self.spawn_focus_effect(state);
                            phase = OptionState::Focusing;
                            fallthrough = true;
                        }
                    }
                    OptionState::Focusing => {
                        self.focus_movement_timer += 1;
                        let mut t = self.focus_movement_timer as f32 / 8.0;
                        offset_y = -32.0 + (1.0 - t) * 32.0;
                        t *= t;
                        offset_x = -16.0 * t + 24.0;
                        if self.focus_movement_timer >= 8 {
                            self.option_state = OptionState::Focused;
                        }
                        if !focused {
                            self.option_state = OptionState::Unfocusing;
                            self.focus_movement_timer = 8 - self.focus_movement_timer;
                            self.interrupt_focus_effect();
                            phase = OptionState::Unfocusing;
                            fallthrough = true;
                        }
                    }
                    OptionState::Focused => {
                        offset_x = 8.0;
                        offset_y = -32.0;
                        self.focus_movement_timer = 0;
                        if !focused {
                            self.option_state = OptionState::Unfocusing;
                            self.interrupt_focus_effect();
                            phase = OptionState::Unfocusing;
                            fallthrough = true;
                        }
                    }
                    OptionState::Unfocusing => {
                        self.focus_movement_timer += 1;
                        let mut t = self.focus_movement_timer as f32 / 8.0;
                        offset_y = -32.0 + 32.0 * t;
                        t *= t;
                        t = 1.0 - t;
                        offset_x = -16.0 * t + 24.0;
                        if self.focus_movement_timer >= 8 {
                            self.option_state = OptionState::Unfocused;
                        }
                        if focused {
                            self.option_state = OptionState::Focusing;
                            self.focus_movement_timer = 8 - self.focus_movement_timer;
                            self.spawn_focus_effect(state);
                            phase = OptionState::Focusing;
                            fallthrough = true;
                        }
                    }
                }
                if !fallthrough {
                    break;
                }
            }
            self.options_position[0][0] -= offset_x;
            self.options_position[1][0] += offset_x;
            self.options_position[0][1] += offset_y;
            self.options_position[1][1] += offset_y;
        } else {
            let mut phase = self.option_state;
            for _ in 0..4 {
                let mut fallthrough = false;
                match phase {
                    OptionState::Hidden => {
                        self.focus_movement_timer = 0;
                    }
                    OptionState::Unfocused => {
                        let ox = (self.option_angle + pi / 2.0).cos() * 24.0;
                        let oy = (self.option_angle + pi / 2.0).sin() * 24.0;
                        self.focus_movement_timer = 0;
                        if focused {
                            self.option_state = OptionState::Focusing;
                            self.spawn_focus_effect(state);
                            phase = OptionState::Focusing;
                            fallthrough = true;
                        } else {
                            self.options_position[0][0] -= ox;
                            self.options_position[1][0] += ox;
                            self.options_position[0][1] -= oy;
                            self.options_position[1][1] += oy;
                        }
                    }
                    OptionState::Focusing => {
                        if !focused {
                            self.option_state = OptionState::Unfocusing;
                            self.focus_movement_timer = 8 - self.focus_movement_timer;
                            self.interrupt_focus_effect();
                            phase = OptionState::Unfocusing;
                            fallthrough = true;
                        } else {
                            self.focus_movement_timer += 1;
                            let t = self.focus_movement_timer as f32 / 8.0;
                            let ox = (self.option_angle + pi / 2.0).cos() * 24.0;
                            let oy = (self.option_angle + pi / 2.0).sin() * 24.0;
                            let mut tx = (self.option_angle + pi / 14.0).cos() * 24.0;
                            let mut ty = (self.option_angle + pi / 14.0).sin() * 24.0;
                            tx = (tx - ox) * t + ox;
                            ty = (ty - oy) * t + oy;
                            self.options_position[1][0] += tx;
                            self.options_position[1][1] += ty;
                            tx = (self.option_angle - pi / 14.0).cos() * 24.0;
                            ty = (self.option_angle - pi / 14.0).sin() * 24.0;
                            tx = (tx + ox) * t - ox;
                            ty = (ty + oy) * t - oy;
                            if self.focus_movement_timer >= 8 {
                                self.option_state = OptionState::Focused;
                            }
                            self.options_position[0][0] += tx;
                            self.options_position[0][1] += ty;
                        }
                    }
                    OptionState::Focused => {
                        self.focus_movement_timer = 0;
                        if !focused {
                            self.option_state = OptionState::Unfocusing;
                            self.interrupt_focus_effect();
                            phase = OptionState::Unfocusing;
                            fallthrough = true;
                        } else {
                            let tx = (self.option_angle + pi / 14.0).cos() * 24.0;
                            let ty = (self.option_angle + pi / 14.0).sin() * 24.0;
                            self.options_position[1][0] += tx;
                            self.options_position[1][1] += ty;
                            let tx = (self.option_angle - pi / 14.0).cos() * 24.0;
                            let ty = (self.option_angle - pi / 14.0).sin() * 24.0;
                            self.options_position[0][0] += tx;
                            self.options_position[0][1] += ty;
                        }
                    }
                    OptionState::Unfocusing => {
                        if focused {
                            self.option_state = OptionState::Focusing;
                            self.focus_movement_timer = 8 - self.focus_movement_timer;
                            self.spawn_focus_effect(state);
                            phase = OptionState::Focusing;
                            fallthrough = true;
                        } else {
                            self.focus_movement_timer += 1;
                            let t = 1.0 - self.focus_movement_timer as f32 / 8.0;
                            let ox = (self.option_angle + pi / 2.0).cos() * 24.0;
                            let oy = (self.option_angle + pi / 2.0).sin() * 24.0;
                            let mut tx = (self.option_angle + pi / 14.0).cos() * 24.0;
                            let mut ty = (self.option_angle + pi / 14.0).sin() * 24.0;
                            tx = (tx - ox) * t + ox;
                            ty = (ty - oy) * t + oy;
                            self.options_position[1][0] += tx;
                            self.options_position[1][1] += ty;
                            tx = (self.option_angle - pi / 14.0).cos() * 24.0;
                            ty = (self.option_angle - pi / 14.0).sin() * 24.0;
                            tx = (tx + ox) * t - ox;
                            ty = (ty + oy) * t - oy;
                            if self.focus_movement_timer >= 8 {
                                self.option_state = OptionState::Unfocused;
                            }
                            self.options_position[0][0] += tx;
                            self.options_position[0][1] += ty;
                        }
                    }
                }
                if !fallthrough {
                    break;
                }
            }
        }
    }

    /// `Player::UpdateUI` resets the homing target positions every frame
    /// (`Player.cpp:2187-2191`); `EnemyManager::OnUpdate` repopulates them
    /// later in the same frame.
    fn update_ui(&mut self) {
        self.position_of_last_enemy_hit = [-999.0, -999.0];
        self.sakuya_target_position = [-999.0, -999.0];
        self.targeting_enemy = false;
    }

    pub fn draw(&self, state: &GameState, frame: i32) {
        let anm_guard = global_anm().lock().ok();

        // Real Supernatural Border ring from `etama.anm` entry 3 (`etama4.png`)
        if state.border_timer > 0 {
            let rot = frame as f32 * 0.04;
            let pulse = 0.52 + (frame as f32 * 0.1).sin() * 0.04;
            let drew_border = anm_guard.as_ref().is_some_and(|anm| {
                anm.draw_entry_sprite("etama.anm", 3, 0, self.x, self.y, pulse, pulse, rot, 0xddff_ccff, true)
            });
            if !drew_border {
                let r = 34.0;
                for i in 0..16 {
                    let a = (i as f32 / 16.0) * std::f32::consts::TAU + rot;
                    draw_solid_rect(self.x + a.cos() * r - 3.0, self.y + a.sin() * r - 3.0, 6.0, 6.0, 0xccff_99dd, true);
                }
            }
        }

        // Bomb viewport darkening + spell ring (`BombData::DarkenViewport` + `etama.anm` entry 2)
        if let Some(bomb) = &self.active_bomb {
            let dim = bomb.darken_overlay_argb();
            if (dim & 0xff00_0000) != 0 {
                draw_solid_rect(PLAYFIELD_X, PLAYFIELD_Y, PLAYFIELD_W, PLAYFIELD_H, dim, false);
            }
            let t = bomb.timer as f32 / bomb.spec.duration.max(1) as f32;
            let scale = 0.4 + t * 1.6;
            let alpha = ((1.0 - t) * 220.0) as u32;
            let col = (alpha << 24) | 0x00ff_ccff;
            let _ = anm_guard.as_ref().is_some_and(|anm| {
                anm.draw_entry_sprite("etama.anm", 2, 0, self.x, self.y, scale, scale, -t * 4.0, col, true)
            });
        } else if self.bomb_timer > 0 {
            let t = (180 - self.bomb_timer) as f32 / 180.0;
            let scale = 0.4 + t * 1.6;
            let alpha = ((1.0 - t) * 220.0) as u32;
            let col = (alpha << 24) | 0x00ff_ccff;
            let _ = anm_guard.as_ref().is_some_and(|anm| {
                anm.draw_entry_sprite("etama.anm", 2, 0, self.x, self.y, scale, scale, -t * 4.0, col, true)
            });
        }

        // Player shots: real `.sht` ANM scripts via `DrawBullets` /
        // `DrawBulletExplosions` + `ShtData::DrawBulletWithTrail`.
        if let Some(anm) = anm_guard.as_ref() {
            let drew_any = self.draw_bullets(anm);
            if !drew_any {
                for b in &self.bullets {
                    if b.bullet_state == 0 {
                        continue;
                    }
                    if b.x < PLAYFIELD_X
                        || b.x > PLAYFIELD_X + PLAYFIELD_W
                        || b.y < PLAYFIELD_Y
                        || b.y > PLAYFIELD_Y + PLAYFIELD_H
                    {
                        continue;
                    }
                    draw_solid_rect(b.x - 3.0, b.y - 8.0, 6.0, 16.0, b.color, true);
                }
            }
        }

        // Player sprite from `player00/01/02.anm` (0..3 idle, 4..7 left, 11..14 right)
        if self.invuln_timer == 0 || (self.invuln_timer / 4) % 2 == 0 {
            let anim_frame = (self.anim_tick / 5) % 4;
            let sprite_id = match self.move_dir {
                -1 => 4 + anim_frame,
                1 => 11 + anim_frame,
                _ => anim_frame,
            };
            let drew_player = anm_guard.as_ref().is_some_and(|anm| {
                anm.draw_sprite(&self.anm_key, sprite_id, self.x, self.y, 1.0, 1.0, 0.0, 0xffff_ffff, false)
            });
            if !drew_player {
                let body_col = match state.shot_type {
                    ShotType::ReimuA | ShotType::ReimuB => 0xffee_3344,
                    ShotType::MarisaA | ShotType::MarisaB => 0xffff_dd44,
                    ShotType::SakuyaA | ShotType::SakuyaB => 0xff66_88ee,
                };
                draw_solid_rect(self.x - 9.0, self.y - 14.0, 18.0, 28.0, body_col, false);
            }
        }

        // Player options (`OPTION_HIDDEN` hides them): positions and spread
        // come from `HandlePlayerInputs` (`optionsPosition[0..1]`).
        if self.option_state != OptionState::Hidden {
            let opt_rot = frame as f32 * 0.08;
            for (i, pos) in self.options_position.iter().enumerate() {
                let ox = pos[0].clamp(PLAYFIELD_X + 6.0, PLAYFIELD_X + PLAYFIELD_W - 6.0);
                let oy = pos[1].clamp(PLAYFIELD_Y + 6.0, PLAYFIELD_Y + PLAYFIELD_H - 6.0);
                let sp = if i == 0 { 128 } else { 129 };
                let drew = anm_guard.as_ref().is_some_and(|anm| {
                    anm.draw_sprite(&self.anm_key, sp, ox, oy, 1.0, 1.0, opt_rot, 0xffff_ffff, false)
                });
                if !drew {
                    let _ = anm_guard.as_ref().is_some_and(|anm| {
                        anm.draw_sprite(&self.anm_key, 128, ox, oy, 1.0, 1.0, opt_rot, 0xffff_ffff, false)
                    });
                }
            }
        }

        // TH07 signature visible focus hitbox!
        if self.focused {
            let rot = frame as f32 * 0.06;
            let drew_hb = anm_guard.as_ref().is_some_and(|anm| {
                anm.draw_entry_sprite("etama.anm", 1, 22, self.x, self.y, 0.55, 0.55, rot, 0xddff_ffff, true)
            });
            if !drew_hb {
                draw_solid_rect(self.x - 4.0, self.y - 4.0, 8.0, 8.0, 0xffff_4466, false);
                draw_solid_rect(self.x - 2.0, self.y - 2.0, 4.0, 4.0, 0xffff_ffff, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sht_parser::{
        ShtDrawFunc, ShtEntry, ShtFireFunc, ShtHeader, ShtHitFunc, ShtLevel, ShtUpdateFunc,
    };
    use super::*;
    use crate::core::Rng;

    fn entry(
        interval: i16,
        offset: i16,
        damage: i16,
        fire_callback: ShtFireFunc,
        update_callback: ShtUpdateFunc,
    ) -> ShtEntry {
        ShtEntry {
            fire_interval: interval,
            fire_offset: offset,
            offset: [1.0, 2.0],
            hitbox_size: [4.0, 6.0],
            angle: -std::f32::consts::FRAC_PI_2,
            speed: 10.0,
            damage,
            option: 0,
            bullet_state2: 0,
            anm_file_idx: 1024 + 64,
            sound_idx: -1,
            fire_callback,
            update_callback,
            draw_callback: ShtDrawFunc::None,
            hit_callback: ShtHitFunc::None,
        }
    }

    fn header() -> ShtHeader {
        ShtHeader {
            num_levels: 3,
            initial_bombs: 3.0,
            initial_respawn_timer: 120,
            hitbox_radius: 2.0,
            grab_item_radius: 24.0,
            item_collect_speed: 8.0,
            item_collect_radius: 32.0,
            cherry_penalty_multiplier: 1.0 / 3.0,
            poc_y: 116.0,
            speed: 4.0,
            speed_focus: 1.6,
            speed_diagonal: 2.828427,
            speed_diagonal_focus: 1.1313709,
        }
    }

    fn make_sht() -> ShtFile {
        let mut e0 = entry(5, 0, 7, ShtFireFunc::Default, ShtUpdateFunc::None);
        e0.hitbox_size = [4.0, 6.0];
        e0.angle = -std::f32::consts::FRAC_PI_2;
        e0.speed = 10.0;
        ShtFile {
            header: header(),
            levels: vec![
                ShtLevel {
                    entry_offset: 0,
                    required_power: 8,
                    entries: vec![e0],
                },
                ShtLevel {
                    entry_offset: 0,
                    required_power: 16,
                    entries: vec![entry(5, 0, 20, ShtFireFunc::Default, ShtUpdateFunc::None)],
                },
                ShtLevel {
                    entry_offset: 0,
                    required_power: 999,
                    entries: vec![entry(5, 0, 33, ShtFireFunc::Default, ShtUpdateFunc::None)],
                },
            ],
        }
    }

    fn player_with_sht() -> Player {
        let mut p = Player::new(ShotType::ReimuA);
        let sht = make_sht();
        p.sht_header = Some(sht.header.clone());
        p.sht_focus = Some(sht.clone());
        p.sht = Some(sht);
        p
    }

    #[test]
    fn sht_spawn_bullets_selects_level_and_applies_entry_fields() {
        let mut p = player_with_sht();
        p.spawn_bullets(0, 0, None);
        assert_eq!(p.bullets.len(), 1);
        let b = &p.bullets[0];
        assert!((b.x - (p.x + 1.0)).abs() < 1e-4);
        assert!((b.y - (p.y + 2.0)).abs() < 1e-4);
        assert_eq!(b.damage, 7);
        assert_eq!(b.hitbox_size, [4.0, 6.0]);
        assert!((b.vx).abs() < 1e-4);
        assert!((b.vy + 10.0).abs() < 1e-4);
        assert_eq!(b.bullet_state, 1);
        assert_eq!(b.anm_file_idx, 1088);
        assert_eq!(b.vm.script_id, 64);
        assert!(b.vm.z_write_disable);

        // Power 8 selects the next level (required_power 8 is its threshold).
        p.bullets.clear();
        p.spawn_bullets(0, 8, None);
        assert_eq!(p.bullets[0].damage, 20);
        p.bullets.clear();
        p.spawn_bullets(0, 128, None);
        assert_eq!(p.bullets[0].damage, 33);

        // `fireTime % fireInterval == fireOffset` gates Default fire.
        p.bullets.clear();
        p.spawn_bullets(1, 0, None);
        assert!(p.bullets.is_empty());
    }

    #[test]
    fn fire_bullet_timer_resets_after_thirty_frames() {
        let mut p = player_with_sht();
        let mut st = GameState::new(crate::game::Difficulty::Normal, ShotType::ReimuA, 1, false);
        st.power = 0;
        if let Some(sht) = p.sht.as_mut() {
            sht.levels[0].entries[0].speed = 0.0;
        }
        for _ in 0..30 {
            p.update(button::TH_BUTTON_SHOOT, 0, &mut st);
        }
        assert_eq!(p.bullets.len(), 6, "fires at timers 0,5,10,15,20,25");
        assert_eq!(p.fire_bullet_timer, -1);
        p.update(button::TH_BUTTON_SHOOT, 0, &mut st);
        assert_eq!(p.bullets.len(), 7, "holding shoot restarts timer at 0");
    }

    #[test]
    fn orb_unfocused_keeps_one_persistent_bullet_per_timer() {
        let mut p = player_with_sht();
        let mut orb = entry(10, 0, 3, ShtFireFunc::OrbUnfocused, ShtUpdateFunc::OrbLaser);
        orb.option = 1;
        orb.bullet_state2 = 4;
        orb.hit_callback = ShtHitFunc::SpawnHitParticles;
        if let Some(sht) = p.sht.as_mut() {
            sht.levels[0].entries = vec![orb];
        }
        p.option_state = OptionState::Unfocused;

        p.spawn_bullets(0, 0, None);
        assert_eq!(p.bullets.len(), 1);
        assert!(p.timers[0].bullet_uid.is_some());
        assert_eq!(p.timers[0].timer, 10);
        p.spawn_bullets(0, 0, None);
        assert_eq!(p.bullets.len(), 1, "occupied timer refuses a second orb");
        assert_eq!(p.bullets[0].option_id, 1);
        assert_eq!(p.bullets[0].bullet_state2, 4);
    }

    #[test]
    fn update_shots_culls_bounds_except_orb_states() {
        let mut p = Player::new(ShotType::ReimuA);
        p.bullets.push(PlayerBullet::simple(
            PLAYFIELD_X + 20.0,
            PLAYFIELD_Y - 100.0,
            0.0,
            0.0,
            10,
            false,
        ));
        p.update_shots();
        assert!(p.bullets.is_empty(), "normal shots outside playfield are culled");

        let mut orb = PlayerBullet::simple(
            PLAYFIELD_X + 20.0,
            PLAYFIELD_Y - 100.0,
            0.0,
            0.0,
            10,
            false,
        );
        orb.bullet_state2 = 4;
        p.bullets.push(orb);
        p.update_shots();
        assert_eq!(p.bullets.len(), 1, "state2 4/5 bullets skip bounds culls");
    }

    #[test]
    fn calc_damage_to_enemy_uses_hitbox_rect_and_marks_explosion() {
        let mut p = Player::new(ShotType::ReimuA);
        let mut b = PlayerBullet::simple(100.0, 100.0, 0.0, -8.0, 20, false);
        b.hitbox_size = [10.0, 10.0];
        p.bullets.push(b);
        let mut rng = Rng::new(1);
        let mut hit_by_bomb = 0;

        let miss = p.calc_damage_to_enemy(
            [130.0, 100.0],
            [20.0, 20.0],
            false,
            &mut rng,
            None,
            None,
            &mut hit_by_bomb,
        );
        assert_eq!(miss, 0);
        assert_eq!(p.bullets[0].bullet_state, 1);

        let dmg = p.calc_damage_to_enemy(
            [100.0, 100.0],
            [20.0, 20.0],
            false,
            &mut rng,
            None,
            None,
            &mut hit_by_bomb,
        );
        assert_eq!(dmg, 20);
        assert_eq!(p.bullets[0].bullet_state, 2);
        assert_eq!(p.bullets[0].anm_file_idx, 1088 + 32);
        assert!((p.bullets[0].vy + 1.0).abs() < 1e-4, "velocity is /8 on hit");

        // During a bomb player shot damage is /3 (minimum 1).
        let mut p2 = Player::new(ShotType::ReimuA);
        let b2 = PlayerBullet::simple(100.0, 100.0, 0.0, 0.0, 20, false);
        p2.bullets.push(b2);
        let dmg2 = p2.calc_damage_to_enemy(
            [100.0, 100.0],
            [20.0, 20.0],
            true,
            &mut rng,
            None,
            None,
            &mut hit_by_bomb,
        );
        assert_eq!(dmg2, 6);
    }

    #[test]
    fn player_movement_and_bullets_stay_inside_playfield() {
        let mut p = player_with_sht();
        let mut st = GameState::new(crate::game::Difficulty::Normal, ShotType::ReimuA, 1, false);
        st.power = 128;
        if let Some(sht) = p.sht.as_mut() {
            sht.levels[2].entries[0].speed = 10.0;
        }

        // Slam left and shoot for 80 frames
        for _ in 0..80 {
            p.update(button::TH_BUTTON_LEFT | button::TH_BUTTON_SHOOT, 0, &mut st);
            assert!(p.x >= PLAYFIELD_X + 12.0 && p.x <= PLAYFIELD_X + PLAYFIELD_W - 12.0);
            assert!(p.y >= PLAYFIELD_Y + 18.0 && p.y <= PLAYFIELD_Y + PLAYFIELD_H - 18.0);
            for b in &p.bullets {
                assert!(
                    b.x >= PLAYFIELD_X && b.x <= PLAYFIELD_X + PLAYFIELD_W,
                    "bullet escaped horizontally: {}",
                    b.x
                );
                assert!(
                    b.y >= PLAYFIELD_Y && b.y <= PLAYFIELD_Y + PLAYFIELD_H,
                    "bullet escaped vertically: {}",
                    b.y
                );
            }
        }
    }
}
