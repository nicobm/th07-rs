//! Touhou 07 `Player` (Reimu, Marisa, Sakuya) and `Stage` (`.std` background).

pub mod std_parser;

use crate::anm::draw_solid_rect;
use crate::core::button;
use crate::game::{GameState, ShotType};
use crate::sound::{global_sound, sfx};
use crate::ui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};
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
    pub fire_cooldown: i32,
    pub invuln_timer: i32,
    pub bomb_timer: i32,
    pub deathbomb_timer: i32,
    pub bullets: Vec<PlayerBullet>,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    #[must_use]
    pub fn new() -> Self {
        Self {
            x: PLAYFIELD_X + PLAYFIELD_W * 0.5,
            y: PLAYFIELD_Y + PLAYFIELD_H - 64.0,
            focused: false,
            fire_cooldown: 0,
            invuln_timer: 120,
            bomb_timer: 0,
            deathbomb_timer: 0,
            bullets: Vec::with_capacity(128),
        }
    }

    pub fn update(&mut self, input: u16, prev_input: u16, state: &mut GameState) -> bool {
        let mut bomb_just_activated = false;
        self.focused = (input & button::TH_BUTTON_FOCUS) != 0;
        let (fast, slow) = state.shot_type.move_speeds();
        let speed = if self.focused { slow } else { fast };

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
        if dx != 0.0 && dy != 0.0 {
            let inv = std::f32::consts::FRAC_1_SQRT_2;
            dx *= inv;
            dy *= inv;
        }

        self.x = (self.x + dx * speed).clamp(PLAYFIELD_X + 8.0, PLAYFIELD_X + PLAYFIELD_W - 8.0);
        self.y = (self.y + dy * speed).clamp(PLAYFIELD_Y + 16.0, PLAYFIELD_Y + PLAYFIELD_H - 16.0);

        if self.invuln_timer > 0 {
            self.invuln_timer -= 1;
        }
        if self.bomb_timer > 0 {
            self.bomb_timer -= 1;
        }
        if self.fire_cooldown > 0 {
            self.fire_cooldown -= 1;
        }

        // Bomb / Spellcard (K or X)
        let bomb_pressed =
            (input & button::TH_BUTTON_BOMB) != 0 && (prev_input & button::TH_BUTTON_BOMB) == 0;
        if bomb_pressed && self.bomb_timer == 0 && state.bombs > 0 {
            state.bombs -= 1;
            self.bomb_timer = 180;
            self.invuln_timer = self.invuln_timer.max(210);
            bomb_just_activated = true;
            if let Ok(snd) = global_sound().lock() {
                snd.play_sfx(sfx::BOMB_REIMU_A);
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
            if b.y < PLAYFIELD_Y - 16.0
                || b.x < PLAYFIELD_X - 16.0
                || b.x > PLAYFIELD_X + PLAYFIELD_W + 16.0
            {
                b.active = false;
            }
        }
        self.bullets.retain(|b| b.active);

        bomb_just_activated
    }

    fn spawn_shot(&mut self, shot: ShotType, power: i32) {
        let (main_col, sub_col, homing) = match shot {
            ShotType::ReimuA => (0xffff_5566, 0xffff_aacc, true),
            ShotType::ReimuB => (0xffff_5566, 0xffaa_88ff, false),
            ShotType::MarisaA => (0xffff_dd55, 0xff66_ccff, false),
            ShotType::MarisaB => (0xffff_dd55, 0xff88_ffff, false),
            ShotType::SakuyaA => (0xffcc_ddff, 0xff99_eeff, false),
            ShotType::SakuyaB => (0xffcc_ddff, 0xffdd_bbff, true),
        };
        let dmg = 14 + (power / 16);
        self.bullets.push(PlayerBullet {
            x: self.x - 7.0,
            y: self.y - 12.0,
            vx: 0.0,
            vy: -14.0,
            damage: dmg,
            homing: false,
            color: main_col,
            active: true,
        });
        self.bullets.push(PlayerBullet {
            x: self.x + 7.0,
            y: self.y - 12.0,
            vx: 0.0,
            vy: -14.0,
            damage: dmg,
            homing: false,
            color: main_col,
            active: true,
        });

        if power >= 16 {
            let spread = if self.focused { 0.8 } else { 2.4 };
            self.bullets.push(PlayerBullet {
                x: self.x - 16.0,
                y: self.y - 6.0,
                vx: -spread,
                vy: -12.0,
                damage: dmg / 2 + 4,
                homing,
                color: sub_col,
                active: true,
            });
            self.bullets.push(PlayerBullet {
                x: self.x + 16.0,
                y: self.y - 6.0,
                vx: spread,
                vy: -12.0,
                damage: dmg / 2 + 4,
                homing,
                color: sub_col,
                active: true,
            });
        }
    }

    pub fn draw(&self, state: &GameState, frame: i32) {
        // Supernatural Border protective sakura ring
        if state.border_timer > 0 {
            let r = 34.0 + ((frame as f32 * 0.12).sin() * 3.0);
            for i in 0..16 {
                let a = (i as f32 / 16.0) * std::f32::consts::TAU + (frame as f32 * 0.04);
                let px = self.x + a.cos() * r;
                let py = self.y + a.sin() * r;
                draw_solid_rect(px - 3.0, py - 3.0, 6.0, 6.0, 0xccff_99dd, true);
            }
        }

        // Bomb flash ring
        if self.bomb_timer > 0 {
            let radius = (180 - self.bomb_timer) as f32 * 2.5;
            for i in 0..24 {
                let a = (i as f32 / 24.0) * std::f32::consts::TAU - (frame as f32 * 0.08);
                let px = self.x + a.cos() * radius.min(180.0);
                let py = self.y + a.sin() * radius.min(180.0);
                draw_solid_rect(px - 6.0, py - 6.0, 12.0, 12.0, 0xbbff_bbff, true);
            }
        }

        // Player shots
        for b in &self.bullets {
            draw_solid_rect(b.x - 3.0, b.y - 8.0, 6.0, 16.0, b.color, true);
        }

        // Player sprite / silhouette (blinks during invulnerability)
        if self.invuln_timer == 0 || (self.invuln_timer / 4) % 2 == 0 {
            let body_col = match state.shot_type {
                ShotType::ReimuA | ShotType::ReimuB => 0xffee_3344,
                ShotType::MarisaA | ShotType::MarisaB => 0xffff_dd44,
                ShotType::SakuyaA | ShotType::SakuyaB => 0xff66_88ee,
            };
            draw_solid_rect(self.x - 9.0, self.y - 14.0, 18.0, 28.0, body_col, false);
            draw_solid_rect(self.x - 6.0, self.y - 11.0, 12.0, 10.0, 0xffff_eeee, false);
        }

        // TH07 signature visible focus hitbox!
        if self.focused {
            draw_solid_rect(self.x - 4.0, self.y - 4.0, 8.0, 8.0, 0xffff_4466, false);
            draw_solid_rect(self.x - 2.0, self.y - 2.0, 4.0, 4.0, 0xffff_ffff, false);
        }
    }
}

/// Stage metadata and parsed `.std` file for Stages 1-6, Extra (7), Phantasm (8).
pub struct Stage {
    pub stage_num: i32,
    pub std_file: Option<StdFile>,
    pub scroll: f32,
}

impl Stage {
    pub fn load(stage_num: i32) -> Self {
        let std_name = format!("stage{stage_num}.std");
        let std_file = crate::assets::read_game_file(&std_name)
            .ok()
            .and_then(|bytes| StdFile::parse(&bytes).ok());

        // Start stage BGM from Thbgm.dat
        let bgm_name = match stage_num {
            1 => "th07_02.wav",
            2 => "th07_04.wav",
            3 => "th07_06.wav",
            4 => "th07_08.wav",
            5 => "th07_10.wav",
            6 => "th07_12.wav",
            7 => "th07_15.wav",
            8 => "th07_17.wav",
            _ => "th07_02.wav",
        };
        if let Ok(mut snd) = global_sound().lock() {
            snd.play_bgm_by_name(bgm_name);
        }

        Self {
            stage_num,
            std_file,
            scroll: 0.0,
        }
    }

    pub fn update(&mut self) {
        self.scroll = (self.scroll + 1.2) % 64.0;
    }

    pub fn draw(&self, frame: i32) {
        // Stage-themed winter / cherry blossom backdrop inside playfield
        let (bg_top, grid_col) = match self.stage_num {
            1 => (0xff10_182e, 0x3399_ccff), // Snowy mountain
            2 => (0xff16_1228, 0x33aa_88dd), // Mayohiga village
            3 => (0xff1e_122a, 0x33cc_77aa), // Puppeteer's sky
            4 => (0xff20_1632, 0x33dd_bbff), // Cloud barrier
            5 => (0xff1c_1026, 0x33ee_99cc), // Hakugyokurou stairs
            6 => (0xff26_0e24, 0x44ff_88cc), // Saigyou Ayakashi
            7 => (0xff14_0c2a, 0x44aa_88ff), // Extra
            _ => (0xff22_082a, 0x44ff_66dd), // Phantasm
        };
        draw_solid_rect(PLAYFIELD_X, PLAYFIELD_Y, PLAYFIELD_W, PLAYFIELD_H, bg_top, false);

        // Scrolling perspective grid lines
        let mut y = PLAYFIELD_Y + self.scroll;
        while y < PLAYFIELD_Y + PLAYFIELD_H {
            draw_solid_rect(PLAYFIELD_X, y, PLAYFIELD_W, 1.0, grid_col, false);
            y += 32.0;
        }
        for i in 1..6 {
            let x = PLAYFIELD_X + (PLAYFIELD_W / 6.0) * i as f32;
            draw_solid_rect(x, PLAYFIELD_Y, 1.0, PLAYFIELD_H, grid_col, false);
        }

        // Falling snow / sakura petals
        for i in 0..24 {
            let fi = i as f32;
            let px = PLAYFIELD_X + ((fi * 53.0 + frame as f32 * (0.6 + (i % 3) as f32 * 0.3)) % PLAYFIELD_W);
            let py = PLAYFIELD_Y + ((fi * 37.0 + frame as f32 * (1.2 + (i % 4) as f32 * 0.4)) % PLAYFIELD_H);
            let col = if self.stage_num >= 5 || i % 3 == 0 {
                0x99ff_bbee
            } else {
                0x88ee_f6ff
            };
            draw_solid_rect(px, py, 3.0, 3.0, col, true);
        }
    }
}
