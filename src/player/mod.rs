//! Touhou 07 `Player` (Reimu, Marisa, Sakuya with real `player00/01/02.anm`
//! & `etama.anm` sprites) and 3D `Stage` (`.std` background).

pub mod bomb_data;
pub mod sht_parser;
pub mod stage;
pub mod std_parser;

pub use bomb_data::{ActiveBombState, BombSpec};
pub use sht_parser::{ShtFile, ShtHeader};

use crate::anm::{draw_solid_rect, global_anm};
use crate::core::button;
use crate::game::{GameState, ShotType};
use crate::sound::{global_sound, sfx};
use crate::ui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};
pub use stage::Stage;
pub use std_parser::StdFile;

#[derive(Clone, Debug)]
pub struct PlayerBullet {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub damage: i32,
    pub homing: bool,
    pub color: u32,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct Player {
    pub x: f32,
    pub y: f32,
    pub focused: bool,
    pub move_dir: i8,
    pub anim_tick: i32,
    pub fire_cooldown: i32,
    pub invuln_timer: i32,
    pub bomb_timer: i32,
    pub active_bomb: Option<ActiveBombState>,
    pub deathbomb_timer: i32,
    pub anm_key: String,
    pub sht_header: Option<ShtHeader>,
    pub bullets: Vec<PlayerBullet>,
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

        let sht_header = crate::assets::read_game_file(sht_parser::SHOOTER_FILES[shot_type as usize])
            .ok()
            .and_then(|bytes| ShtFile::parse(&bytes).ok())
            .map(|sht| sht.header);

        Self {
            x: PLAYFIELD_X + PLAYFIELD_W * 0.5,
            y: PLAYFIELD_Y + PLAYFIELD_H - 64.0,
            focused: false,
            move_dir: 0,
            anim_tick: 0,
            fire_cooldown: 0,
            invuln_timer: 120,
            bomb_timer: 0,
            active_bomb: None,
            deathbomb_timer: 0,
            anm_key,
            sht_header,
            bullets: Vec::with_capacity(128),
        }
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
        if self.fire_cooldown > 0 {
            self.fire_cooldown -= 1;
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

        // Shooting (J or Z)
        if (input & button::TH_BUTTON_SHOOT) != 0 && self.fire_cooldown == 0 {
            self.fire_cooldown = 4;
            self.spawn_shot(state.shot_type, state.power);
            if let Ok(snd) = global_sound().lock() {
                snd.play_sfx(sfx::SHOOTING);
            }
        }

        for b in &mut self.bullets {
            if !b.active {
                continue;
            }
            b.x += b.vx;
            b.y += b.vy;
            if b.y < PLAYFIELD_Y
                || b.y > PLAYFIELD_Y + PLAYFIELD_H
                || b.x < PLAYFIELD_X
                || b.x > PLAYFIELD_X + PLAYFIELD_W
            {
                b.active = false;
            }
        }
        self.bullets.retain(|b| b.active);

        bomb_just_activated
    }

    fn spawn_shot(&mut self, shot: ShotType, power: i32) {
        let dmg = 14 + (power / 16);
        let spread = if self.focused { 0.6 } else { 2.4 };
        match shot {
            ShotType::ReimuA => {
                // Spirit: twin ofuda + homing amulets
                for ox in [-7.0, 7.0] {
                    self.bullets.push(PlayerBullet {
                        x: self.x + ox,
                        y: self.y - 12.0,
                        vx: 0.0,
                        vy: -14.0,
                        damage: dmg,
                        homing: false,
                        color: 0xffff_5566,
                        active: true,
                    });
                }
                if power >= 8 {
                    for ox in [-18.0, 18.0] {
                        self.bullets.push(PlayerBullet {
                            x: self.x + ox,
                            y: self.y - 4.0,
                            vx: ox.signum() * spread,
                            vy: -11.5,
                            damage: (dmg / 4).max(3),
                            homing: true,
                            color: 0xffff_aacc,
                            active: true,
                        });
                    }
                }
            }
            ShotType::ReimuB => {
                // Dream: high-damage focused persuasion needles
                for ox in [-8.0, 0.0, 8.0] {
                    self.bullets.push(PlayerBullet {
                        x: self.x + ox,
                        y: self.y - 14.0,
                        vx: ox * (if self.focused { 0.02 } else { 0.12 }),
                        vy: -16.0,
                        damage: dmg + 2,
                        homing: false,
                        color: 0xffcc_88ff,
                        active: true,
                    });
                }
            }
            ShotType::MarisaA => {
                // Magic: fast stars + magic missiles
                for ox in [-8.0, 8.0] {
                    self.bullets.push(PlayerBullet {
                        x: self.x + ox,
                        y: self.y - 12.0,
                        vx: 0.0,
                        vy: -15.0,
                        damage: dmg + 3,
                        homing: false,
                        color: 0xffff_dd55,
                        active: true,
                    });
                }
                if power >= 8 {
                    for ox in [-20.0, 20.0] {
                        self.bullets.push(PlayerBullet {
                            x: self.x + ox,
                            y: self.y - 6.0,
                            vx: 0.0,
                            vy: -10.5,
                            damage: dmg + 6,
                            homing: false,
                            color: 0xff66_ccff,
                            active: true,
                        });
                    }
                }
            }
            ShotType::MarisaB => {
                // Love: focused high-velocity piercing laser streams
                for ox in [-10.0, -3.0, 3.0, 10.0] {
                    self.bullets.push(PlayerBullet {
                        x: self.x + ox,
                        y: self.y - 14.0,
                        vx: if self.focused { 0.0 } else { ox * 0.08 },
                        vy: -17.0,
                        damage: dmg,
                        homing: false,
                        color: 0xff88_ffff,
                        active: true,
                    });
                }
            }
            ShotType::SakuyaA => {
                // Illusion: wide fan of silver knives
                let fan = if self.focused { 0.05 } else { 0.14 };
                for i in -2..=2 {
                    let a = -std::f32::consts::FRAC_PI_2 + i as f32 * fan;
                    self.bullets.push(PlayerBullet {
                        x: self.x + i as f32 * 5.0,
                        y: self.y - 10.0,
                        vx: a.cos() * 14.5,
                        vy: a.sin() * 14.5,
                        damage: dmg - 2,
                        homing: false,
                        color: 0xffcc_eeff,
                        active: true,
                    });
                }
            }
            ShotType::SakuyaB => {
                // Time: straight + homing time knives
                for ox in [-7.0, 7.0] {
                    self.bullets.push(PlayerBullet {
                        x: self.x + ox,
                        y: self.y - 12.0,
                        vx: 0.0,
                        vy: -15.0,
                        damage: dmg,
                        homing: false,
                        color: 0xffcc_ddff,
                        active: true,
                    });
                }
                if power >= 8 {
                    for ox in [-16.0, 16.0] {
                        self.bullets.push(PlayerBullet {
                            x: self.x + ox,
                            y: self.y - 6.0,
                            vx: ox.signum() * 1.4,
                            vy: -13.0,
                            damage: (dmg / 4 + 1).max(4),
                            homing: true,
                            color: 0xffdd_bbff,
                            active: true,
                        });
                    }
                }
            }
        }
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

        // Player shots (real sprites from `player00/01/02.anm`: sp 64 main, sp 65 sub)
        // Strictly clipped to the playfield so shots never appear over the frame border.
        for b in &self.bullets {
            if b.x < PLAYFIELD_X
                || b.x > PLAYFIELD_X + PLAYFIELD_W
                || b.y < PLAYFIELD_Y
                || b.y > PLAYFIELD_Y + PLAYFIELD_H
            {
                continue;
            }
            let sp_id = if b.homing { 65 } else { 64 };
            let drew = anm_guard.as_ref().is_some_and(|anm| {
                anm.draw_sprite(&self.anm_key, sp_id, b.x, b.y, 1.0, 1.0, 0.0, 0xccff_ffff, false)
            });
            if !drew {
                draw_solid_rect(b.x - 3.0, b.y - 8.0, 6.0, 16.0, b.color, true);
            }
        }

        // Player options (Yin-Yang Orbs / Mini-Hakkero / Knives) when power >= 8
        if state.power >= 8 {
            let opt_dx = if self.focused { 16.0 } else { 28.0 };
            let opt_dy = if self.focused { -18.0 } else { 4.0 };
            let opt_rot = frame as f32 * 0.08;
            for sign in [-1.0f32, 1.0] {
                let ox = (self.x + sign * opt_dx)
                    .clamp(PLAYFIELD_X + 6.0, PLAYFIELD_X + PLAYFIELD_W - 6.0);
                let oy = (self.y + opt_dy)
                    .clamp(PLAYFIELD_Y + 6.0, PLAYFIELD_Y + PLAYFIELD_H - 6.0);
                let _ = anm_guard.as_ref().is_some_and(|anm| {
                    anm.draw_sprite(&self.anm_key, 128, ox, oy, 1.0, 1.0, opt_rot, 0xffff_ffff, false)
                });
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
    use super::*;

    #[test]
    fn player_movement_and_bullets_stay_inside_playfield() {
        let mut p = Player::new(ShotType::SakuyaA);
        let mut st = GameState::new(crate::game::Difficulty::Normal, ShotType::SakuyaA, 1, false);
        st.power = 128;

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
