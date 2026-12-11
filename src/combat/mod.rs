//! Touhou 07 combat engine: `.ecl` loader, enemies, bosses, bullets,
//! items, grazing, and Supernatural Border / bomb bullet cancellation.

pub mod ecl_parser;

use crate::anm::draw_solid_rect;
use crate::core::Rng;
use crate::game::{GameState, Item, ItemKind};
use crate::player::Player;
use crate::sound::{global_sound, sfx};
use crate::ui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};
pub use ecl_parser::EclFile;

#[derive(Clone, Debug)]
pub struct EnemyBullet {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    pub color: u32,
    pub grazed: bool,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct Enemy {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub hp: i32,
    pub max_hp: i32,
    pub is_boss: bool,
    pub name: &'static str,
    pub spellcard: Option<&'static str>,
    pub timer: i32,
    pub max_timer: i32,
    pub fire_timer: i32,
    pub active: bool,
}

pub struct CombatWorld {
    pub ecl: Option<EclFile>,
    pub enemies: Vec<Enemy>,
    pub bullets: Vec<EnemyBullet>,
    pub items: Vec<Item>,
    pub rng: Rng,
    pub boss_spawned: bool,
    pub stage_cleared: bool,
    pub clear_timer: i32,
}

impl CombatWorld {
    pub fn new(stage: i32) -> Self {
        let ecl_name = format!("ecldata{stage}.ecl");
        let ecl = crate::assets::read_game_file(&ecl_name)
            .ok()
            .and_then(|b| EclFile::parse(&b).ok());
        Self {
            ecl,
            enemies: Vec::with_capacity(64),
            bullets: Vec::with_capacity(512),
            items: Vec::with_capacity(128),
            rng: Rng::new((stage as u16).wrapping_mul(0x1337).wrapping_add(7)),
            boss_spawned: false,
            stage_cleared: false,
            clear_timer: 0,
        }
    }

    pub fn stage_boss_info(stage: i32) -> (&'static str, &'static str, &'static str) {
        match stage {
            1 => ("Letty Whiterock", "Cold Sign \"Lingering Cold\"", "th07_03.wav"),
            2 => ("Chen", "Hermit Sign \"Phoenix Egg\"", "th07_05.wav"),
            3 => ("Alice Margatroid", "Blue Sign \"Benevolent Orleans Dolls\"", "th07_07.wav"),
            4 => ("Prismriver Sisters", "Noisy Sign \"Phantom Dinning\"", "th07_09.wav"),
            5 => ("Youmu Konpaku", "Human World Sword \"Fasting of the Young Preta\"", "th07_11.wav"),
            6 => ("Yuyuko Saigyouji", "Ghostly Elegance \"Light Trap of Passing Away\"", "th07_13.wav"),
            7 => ("Ran Yakumo", "Shikigami \"Banquet of Twelve General Gods\"", "th07_16.wav"),
            _ => ("Yukari Yakumo", "Barrier \"Boundary of Life and Death\"", "th07_18.wav"),
        }
    }

    /// Cancels all enemy bullets into auto-collecting Star / Cherry items.
    pub fn cancel_all_bullets(&mut self, state: &mut GameState) {
        for b in &mut self.bullets {
            if b.active {
                b.active = false;
                self.items.push(Item {
                    kind: ItemKind::Star,
                    x: b.x,
                    y: b.y,
                    vy: -1.5,
                    auto_collect: true,
                    active: true,
                });
                state.add_cherry(100);
            }
        }
        self.bullets.clear();
    }

    /// Advances enemies, bullets, items, collisions, and Supernatural Border.
    /// Returns `true` if the player ran out of lives (Game Over).
    pub fn update(
        &mut self,
        player: &mut Player,
        state: &mut GameState,
        bomb_activated: bool,
    ) -> bool {
        state.stage_frame += 1;
        let frame = state.stage_frame;

        if bomb_activated {
            self.cancel_all_bullets(state);
            for e in &mut self.enemies {
                if e.active {
                    e.hp -= 180;
                }
            }
        }

        // Tick Supernatural Border
        if state.tick_border() {
            self.cancel_all_bullets(state);
            if let Ok(snd) = global_sound().lock() {
                snd.play_sfx(sfx::BORDER_BREAK);
            }
        }

        // Spawn fairy waves during stage portion (frames 60..720)
        if !self.boss_spawned && frame >= 60 && frame < 720 && frame % 55 == 0 {
            let side = if (frame / 55) % 2 == 0 { 0.25 } else { 0.75 };
            for i in 0..3 {
                let x = PLAYFIELD_X + PLAYFIELD_W * side + (i as f32 - 1.0) * 34.0;
                self.enemies.push(Enemy {
                    x,
                    y: PLAYFIELD_Y - 12.0 - i as f32 * 14.0,
                    vx: if side < 0.5 { 0.45 } else { -0.45 },
                    vy: 1.35,
                    hp: 45 + state.difficulty as i32 * 15,
                    max_hp: 45 + state.difficulty as i32 * 15,
                    is_boss: false,
                    name: "Fairy",
                    spellcard: None,
                    timer: 0,
                    max_timer: 360,
                    fire_timer: 30 + i * 12,
                    active: true,
                });
            }
        }

        // Spawn stage boss at frame 760
        if !self.boss_spawned && frame >= 760 {
            self.boss_spawned = true;
            let (name, spell, bgm) = Self::stage_boss_info(state.stage);
            let hp = 1400 + state.stage * 350 + state.difficulty as i32 * 300;
            self.enemies.push(Enemy {
                x: PLAYFIELD_X + PLAYFIELD_W * 0.5,
                y: PLAYFIELD_Y + 96.0,
                vx: 0.0,
                vy: 0.0,
                hp,
                max_hp: hp,
                is_boss: true,
                name,
                spellcard: Some(spell),
                timer: 0,
                max_timer: 60 * 45,
                fire_timer: 45,
                active: true,
            });
            if let Ok(mut snd) = global_sound().lock() {
                snd.play_bgm_by_name(bgm);
            }
        }

        // Update enemies & fire patterns
        let diff_mult = 1 + state.difficulty as usize;
        let mut new_bullets = Vec::new();
        for e in &mut self.enemies {
            if !e.active {
                continue;
            }
            e.timer += 1;
            if e.is_boss {
                let target_x = PLAYFIELD_X
                    + PLAYFIELD_W * 0.5
                    + (e.timer as f32 * 0.018).sin() * 110.0;
                let target_y = PLAYFIELD_Y + 96.0 + (e.timer as f32 * 0.03).cos() * 24.0;
                e.x += (target_x - e.x) * 0.06;
                e.y += (target_y - e.y) * 0.06;

                e.fire_timer -= 1;
                if e.fire_timer <= 0 {
                    e.fire_timer = (32 - (state.difficulty as i32 * 4)).max(12);
                    let ways = 10 + diff_mult * 3;
                    let base_angle = (e.timer as f32) * 0.07;
                    for k in 0..ways {
                        let a = base_angle + (k as f32 / ways as f32) * std::f32::consts::TAU;
                        let spd = 2.0 + ((state.difficulty as i32) as f32 * 0.35);
                        new_bullets.push(EnemyBullet {
                            x: e.x,
                            y: e.y,
                            vx: a.cos() * spd,
                            vy: a.sin() * spd,
                            radius: 4.5,
                            color: if k % 2 == 0 { 0xffff_66bb } else { 0xff88_ccff },
                            grazed: false,
                            active: true,
                        });
                    }
                }
                if e.timer >= e.max_timer {
                    e.hp = 0;
                }
            } else {
                e.x += e.vx;
                e.y += e.vy;
                e.fire_timer -= 1;
                if e.fire_timer <= 0 {
                    e.fire_timer = 55;
                    let ang = (player.y - e.y).atan2(player.x - e.x);
                    let count = (1 + state.difficulty as i32).min(5);
                    for i in 0..count {
                        let spread = (i as f32 - (count - 1) as f32 * 0.5) * 0.16;
                        let a = ang + spread;
                        let spd = 2.4 + (state.difficulty as i32) as f32 * 0.25;
                        new_bullets.push(EnemyBullet {
                            x: e.x,
                            y: e.y,
                            vx: a.cos() * spd,
                            vy: a.sin() * spd,
                            radius: 4.0,
                            color: 0xff99_eeff,
                            grazed: false,
                            active: true,
                        });
                    }
                }
                if e.y > PLAYFIELD_Y + PLAYFIELD_H + 24.0
                    || e.x < PLAYFIELD_X - 32.0
                    || e.x > PLAYFIELD_X + PLAYFIELD_W + 32.0
                {
                    e.active = false;
                }
            }
        }
        self.bullets.extend(new_bullets);

        // Homing & player bullet hits
        for pb in &mut player.bullets {
            if !pb.active {
                continue;
            }
            if pb.homing {
                if let Some(target) = self.enemies.iter().find(|e| e.active) {
                    let ang = (target.y - pb.y).atan2(target.x - pb.x);
                    pb.vx = pb.vx * 0.8 + ang.cos() * 11.0 * 0.2;
                    pb.vy = pb.vy * 0.8 + ang.sin() * 11.0 * 0.2;
                }
            }
            for e in &mut self.enemies {
                if !e.active {
                    continue;
                }
                let hit_r = if e.is_boss { 26.0 } else { 15.0 };
                let dx = pb.x - e.x;
                let dy = pb.y - e.y;
                if dx * dx + dy * dy <= hit_r * hit_r {
                    pb.active = false;
                    e.hp -= pb.damage;
                    state.add_score(100);
                    state.add_cherry(20);
                    if state.add_cherry_plus(35) {
                        if let Ok(snd) = global_sound().lock() {
                            snd.play_sfx(sfx::BORDER_ACTIVATE);
                        }
                    }
                    break;
                }
            }
        }

        // Handle defeated enemies & item drops
        let mut boss_defeated = false;
        for e in &mut self.enemies {
            if e.active && e.hp <= 0 {
                e.active = false;
                if e.is_boss {
                    boss_defeated = true;
                    state.add_score(250_000);
                    for i in 0..10 {
                        let ox = (i as f32 - 4.5) * 14.0;
                        self.items.push(Item {
                            kind: if i % 2 == 0 { ItemKind::Point } else { ItemKind::Cherry },
                            x: e.x + ox,
                            y: e.y,
                            vy: -2.5,
                            auto_collect: true,
                            active: true,
                        });
                    }
                    if let Ok(snd) = global_sound().lock() {
                        snd.play_sfx(sfx::ENEMY_SPELLCARD_END);
                    }
                } else {
                    state.add_score(2_500);
                    let r = self.rng.get_random_u16() % 3;
                    let kind = match r {
                        0 => ItemKind::Power,
                        1 => ItemKind::Point,
                        _ => ItemKind::Cherry,
                    };
                    self.items.push(Item {
                        kind,
                        x: e.x,
                        y: e.y,
                        vy: -2.0,
                        auto_collect: false,
                        active: true,
                    });
                    if let Ok(snd) = global_sound().lock() {
                        snd.play_sfx(sfx::ENEMY_DAMAGED);
                    }
                }
            }
        }
        self.enemies.retain(|e| e.active);
        if boss_defeated {
            self.cancel_all_bullets(state);
            self.stage_cleared = true;
            self.clear_timer = 150;
        }

        // Update bullets, graze, and player hit detection
        let mut hit_player = false;
        for b in &mut self.bullets {
            if !b.active {
                continue;
            }
            b.x += b.vx;
            b.y += b.vy;
            if b.x < PLAYFIELD_X - 16.0
                || b.x > PLAYFIELD_X + PLAYFIELD_W + 16.0
                || b.y < PLAYFIELD_Y - 16.0
                || b.y > PLAYFIELD_Y + PLAYFIELD_H + 16.0
            {
                b.active = false;
                continue;
            }
            let dx = b.x - player.x;
            let dy = b.y - player.y;
            let dist_sq = dx * dx + dy * dy;
            if !b.grazed && dist_sq < 24.0 * 24.0 {
                b.grazed = true;
                state.graze += 1;
                state.add_score(500);
                state.add_cherry(150);
                if state.add_cherry_plus(250) {
                    if let Ok(snd) = global_sound().lock() {
                        snd.play_sfx(sfx::BORDER_ACTIVATE);
                    }
                }
                if let Ok(snd) = global_sound().lock() {
                    snd.play_sfx(sfx::GRAZE);
                }
            }
            let hit_r = b.radius + 2.2;
            if player.invuln_timer == 0 && dist_sq < hit_r * hit_r {
                b.active = false;
                hit_player = true;
            }
        }
        self.bullets.retain(|b| b.active);

        if hit_player {
            if state.border_timer > 0 {
                // Supernatural Border absorbs the hit (Border Break)!
                state.border_timer = 0;
                player.invuln_timer = 120;
                self.cancel_all_bullets(state);
                if let Ok(snd) = global_sound().lock() {
                    snd.play_sfx(sfx::BORDER_BREAK);
                }
            } else {
                state.lives -= 1;
                state.bombs = state.shot_type.initial_bombs();
                state.cherry = (state.cherry * 2) / 3;
                state.cherry_plus = 0;
                player.invuln_timer = 180;
                self.cancel_all_bullets(state);
                if let Ok(snd) = global_sound().lock() {
                    snd.play_sfx(sfx::PICHUN);
                }
                if state.lives < 0 {
                    return true;
                }
            }
        }

        // Update items & Point-of-Collection auto-collect
        let at_poc = player.y <= PLAYFIELD_Y + 116.0 && state.power >= 128;
        for item in &mut self.items {
            if !item.active {
                continue;
            }
            if at_poc || state.border_timer > 0 {
                item.auto_collect = true;
            }
            if item.auto_collect {
                let ang = (player.y - item.y).atan2(player.x - item.x);
                item.x += ang.cos() * 7.5;
                item.y += ang.sin() * 7.5;
            } else {
                item.vy = (item.vy + 0.08).min(2.6);
                item.y += item.vy;
            }
            let dx = item.x - player.x;
            let dy = item.y - player.y;
            if dx * dx + dy * dy < 22.0 * 22.0 {
                item.active = false;
                match item.kind {
                    ItemKind::Power => {
                        state.power = (state.power + 1).min(128);
                        state.add_score(1_000);
                    }
                    ItemKind::BigPower => {
                        state.power = (state.power + 8).min(128);
                        state.add_score(5_000);
                    }
                    ItemKind::FullPower => {
                        state.power = 128;
                        state.add_score(10_000);
                    }
                    ItemKind::Point => {
                        if state.collect_point_item(at_poc) {
                            if let Ok(snd) = global_sound().lock() {
                                snd.play_sfx(sfx::EXTEND);
                            }
                        }
                    }
                    ItemKind::Bomb => {
                        state.bombs = (state.bombs + 1).min(8);
                    }
                    ItemKind::Life => {
                        state.lives = (state.lives + 1).min(8);
                    }
                    ItemKind::Cherry => {
                        state.add_cherry(1_000);
                        if state.add_cherry_plus(1_000) {
                            if let Ok(snd) = global_sound().lock() {
                                snd.play_sfx(sfx::BORDER_ACTIVATE);
                            }
                        }
                        state.add_score(2_000);
                    }
                    ItemKind::Star => {
                        state.add_score(500);
                        state.add_cherry(100);
                    }
                }
                if let Ok(snd) = global_sound().lock() {
                    snd.play_sfx(sfx::ITEM_GET);
                }
            } else if item.y > PLAYFIELD_Y + PLAYFIELD_H + 16.0 {
                item.active = false;
            }
        }
        self.items.retain(|i| i.active);

        if self.stage_cleared && self.clear_timer > 0 {
            self.clear_timer -= 1;
        }
        false
    }

    #[must_use]
    pub fn active_boss(&self) -> Option<&Enemy> {
        self.enemies.iter().find(|e| e.active && e.is_boss)
    }

    pub fn draw(&self) {
        for item in &self.items {
            let col = match item.kind {
                ItemKind::Power | ItemKind::BigPower | ItemKind::FullPower => 0xffff_4444,
                ItemKind::Point => 0xff44_88ff,
                ItemKind::Bomb => 0xff44_ff66,
                ItemKind::Life => 0xffff_44cc,
                ItemKind::Cherry => 0xffff_aadd,
                ItemKind::Star => 0xffff_ee88,
            };
            draw_solid_rect(item.x - 4.0, item.y - 4.0, 8.0, 8.0, col, false);
        }

        for e in &self.enemies {
            if e.is_boss {
                draw_solid_rect(e.x - 18.0, e.y - 22.0, 36.0, 44.0, 0xffff_77cc, false);
                draw_solid_rect(e.x - 10.0, e.y - 14.0, 20.0, 20.0, 0xffff_eeff, false);
            } else {
                draw_solid_rect(e.x - 10.0, e.y - 10.0, 20.0, 20.0, 0xff77_bbff, false);
                draw_solid_rect(e.x - 5.0, e.y - 5.0, 10.0, 10.0, 0xffff_ffff, false);
            }
        }

        for b in &self.bullets {
            let d = b.radius * 2.0;
            draw_solid_rect(b.x - b.radius, b.y - b.radius, d, d, b.color, true);
            draw_solid_rect(b.x - 2.0, b.y - 2.0, 4.0, 4.0, 0xffff_ffff, true);
        }
    }
}
