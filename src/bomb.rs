#![allow(clippy::needless_range_loop)]
//! `Cirno-Labs/th07/src/bomb.cpp`: bomb durations, invulnerability timers,
//! cherry-drain math, viewport darkening curve, and Reimu A orb launch angles
//! for all 12 shot-type / focus combinations.

use std::f32::consts::{FRAC_PI_2, TAU};

use crate::spriteengine::{AnmManager, AnmVm};
use crate::core::zun_math::{reduce_angle, reduce_angle_add, ZUN_PI};
use crate::core::global::with_rng;
use crate::effect::EffectCtx;
use crate::gamemanager::{Difficulty, GameState, ShotType};
use crate::player::Player;
use crate::sound::{global_sound, sfx};
use crate::gui::{PLAYFIELD_X, PLAYFIELD_Y};

/// Official timing and cherry-drain parameters for one player spellcard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BombSpec {
    /// `bombInfo->bombDuration` (frames).
    pub duration: i32,
    /// `player->invulnerabilityTimer` (frames).
    pub invuln_frames: i32,
    /// `minCost` passed to `BombData::ComputeBombCherryDrain`.
    pub min_cherry_cost: i32,
    /// `scale` passed to `BombData::ComputeBombCherryDrain`.
    pub cherry_scale: f32,
    /// Official English spellcard title.
    pub name: &'static str,
}

impl BombSpec {
    /// Returns the exact `BombData.cpp` parameters for `(shot_type, focused)`.
    #[must_use]
    pub const fn for_shot(shot_type: ShotType, focused: bool) -> Self {
        match (shot_type, focused) {
            (ShotType::ReimuA, false) => Self {
                duration: 140,
                invuln_frames: 200,
                min_cherry_cost: 4000,
                cherry_scale: 0.20,
                name: "Spirit Sign \"Fantasy Seal -Spread-\"",
            },
            (ShotType::ReimuA, true) => Self {
                duration: 300,
                invuln_frames: 360,
                min_cherry_cost: 5000,
                cherry_scale: 0.22,
                name: "Spirit Sign \"Fantasy Seal -Concentrate-\"",
            },
            (ShotType::ReimuB, false) => Self {
                duration: 140,
                invuln_frames: 200,
                min_cherry_cost: 3000,
                cherry_scale: 0.17,
                name: "Dream Sign \"Duplex Barrier\"",
            },
            (ShotType::ReimuB, true) => Self {
                duration: 190,
                invuln_frames: 250,
                min_cherry_cost: 3000,
                cherry_scale: 0.17,
                name: "Dream Land \"Great Duplex Barrier\"",
            },
            (ShotType::MarisaA, false) => Self {
                duration: 200,
                invuln_frames: 250,
                min_cherry_cost: 8000,
                cherry_scale: 0.30,
                name: "Magic Sign \"Milky Way\"",
            },
            (ShotType::MarisaA, true) => Self {
                duration: 260,
                invuln_frames: 310,
                min_cherry_cost: 9000,
                cherry_scale: 0.33,
                name: "Magic Space \"Asteroid Belt\"",
            },
            (ShotType::MarisaB, false) => Self {
                duration: 300,
                invuln_frames: 300,
                min_cherry_cost: 8000,
                cherry_scale: 0.35,
                name: "Love Sign \"Non-Directional Laser\"",
            },
            (ShotType::MarisaB, true) => Self {
                duration: 340,
                invuln_frames: 390,
                min_cherry_cost: 10000,
                cherry_scale: 0.41,
                name: "Love Storm \"Starlight Typhoon\"",
            },
            (ShotType::SakuyaA, false) => Self {
                duration: 160,
                invuln_frames: 210,
                min_cherry_cost: 6000,
                cherry_scale: 0.28,
                name: "Illusion Image \"Luna Clock\"",
            },
            (ShotType::SakuyaA, true) => Self {
                duration: 250,
                invuln_frames: 290,
                min_cherry_cost: 6500,
                cherry_scale: 0.29,
                name: "Illusion World \"The World\"",
            },
            (ShotType::SakuyaB, false) => Self {
                duration: 160,
                invuln_frames: 260,
                min_cherry_cost: 5500,
                cherry_scale: 0.26,
                name: "Time Sign \"Perfect Square\"",
            },
            (ShotType::SakuyaB, true) => Self {
                duration: 300,
                invuln_frames: 420,
                min_cherry_cost: 6000,
                cherry_scale: 0.29,
                name: "Time Sign \"Private Square\"",
            },
        }
    }
}

/// Exact port of `BombData::ComputeBombCherryDrain` (`BombData.cpp:88-113`).
///
/// Returns the per-frame cherry drain (rounded down to a multiple of 10).
#[must_use]
pub fn compute_bomb_cherry_drain(
    cherry: i32,
    cherry_start: i32,
    difficulty: Difficulty,
    spec: &BombSpec,
) -> i32 {
    let duration = spec.duration.max(1);
    let mut drain = ((cherry.saturating_sub(cherry_start)) as f32 * spec.cherry_scale) as i32;
    match difficulty {
        Difficulty::Hard => drain /= 2,
        Difficulty::Lunatic => drain /= 4,
        Difficulty::Extra | Difficulty::Phantasm => drain /= 3,
        Difficulty::Easy | Difficulty::Normal => {}
    }
    drain /= duration;
    drain -= drain % 10;

    let mut min_cost = spec.min_cherry_cost / duration;
    min_cost -= min_cost % 10;

    drain.max(min_cost)
}

/// Exact port of `BombData::DarkenViewport` (`BombData.cpp:32-61`).
///
/// Returns the grayscale channel (`48..=128`) used to dim the stage background
/// during an active player spellcard.
#[must_use]
pub fn darken_viewport_gray(timer: i32, duration: i32) -> u8 {
    let v = if timer < 60 {
        128 - timer.max(0) * 80 / 60
    } else if timer >= duration - 60 {
        128 - (duration - timer).max(0) * 80 / 60
    } else {
        48
    };
    v.clamp(0, 255) as u8
}

/// Exact port of `BombData::DarkenViewport`'s `ZunColor` (`BombData.cpp:32-60`):
/// `a = 128` with `r = g = b = darken_viewport_gray(timer, duration)`.
#[must_use]
pub fn darken_viewport_color(timer: i32, duration: i32) -> u32 {
    let gray = u32::from(darken_viewport_gray(timer, duration));
    (128u32 << 24) | (gray << 16) | (gray << 8) | gray
}

/// Exact port of the Reimu A orb launch angle (`BombData.cpp:166-174`).
#[must_use]
pub fn reimu_a_orb_angle(index: i32, start_x_local: f32) -> f32 {
    let signed = if start_x_local < 192.0 { index } else { -index };
    reduce_angle(signed as f32 * TAU / 8.0 - FRAC_PI_2)
}

/// `struct PlayerBombProjectile` (`Player.hpp:76-96`); coordinates are
/// playfield-local like the original.
#[derive(Clone, Debug)]
pub struct PlayerBombProjectile {
    pub state: i32,
    pub counter: i32,
    pub custom: f32,
    pub speed: f32,
    pub angle: f32,
    pub pos: [f32; 2],
    pub pos_history: [[f32; 2]; 32],
    pub velocity: [f32; 2],
    pub accel: [f32; 2],
    pub vms: [AnmVm; 4],
    pub effect: Option<usize>,
}

impl Default for PlayerBombProjectile {
    fn default() -> Self {
        Self {
            state: 0,
            counter: 0,
            custom: 0.0,
            speed: 0.0,
            angle: 0.0,
            pos: [0.0, 0.0],
            pos_history: [[0.0, 0.0]; 32],
            velocity: [0.0, 0.0],
            accel: [0.0, 0.0],
            vms: std::array::from_fn(|_| AnmVm::default()),
            effect: None,
        }
    }
}

/// Runtime state of an active player spellcard (`PlayerBombInfo` subset plus
/// the per-shot `BombData::Bomb*Calc` projectiles).
#[derive(Clone, Debug)]
pub struct ActiveBombState {
    pub spec: BombSpec,
    pub timer: i32,
    pub duration: i32,
    pub cherry_drain_per_frame: i32,
    pub start_x_local: f32,
    pub start_pos: [f32; 2],
    pub shot_type: ShotType,
    pub focused: bool,
    pub projectiles: Vec<PlayerBombProjectile>,
    pub effect: Option<usize>,
    pub active: bool,
}

impl ActiveBombState {
    #[must_use]
    pub fn start(
        shot_type: ShotType,
        focused: bool,
        cherry: i32,
        cherry_start: i32,
        difficulty: Difficulty,
        start_x_local: f32,
    ) -> Self {
        let spec = BombSpec::for_shot(shot_type, focused);
        let cherry_drain_per_frame =
            compute_bomb_cherry_drain(cherry, cherry_start, difficulty, &spec);
        Self {
            spec,
            timer: 0,
            duration: spec.duration,
            cherry_drain_per_frame,
            start_x_local,
            start_pos: [0.0, 0.0],
            shot_type,
            focused,
            projectiles: vec![PlayerBombProjectile::default(); 128],
            effect: None,
            active: true,
        }
    }

    /// Advances the bomb timer by one frame. Returns `true` while still active.
    pub fn tick(&mut self) -> bool {
        if !self.active {
            return false;
        }
        self.timer += 1;
        if self.timer >= self.spec.duration {
            self.active = false;
            false
        } else {
            true
        }
    }

    /// Returns the `BombData::DarkenViewport` target color for this frame.
    #[must_use]
    pub fn darken_viewport_argb(&self) -> u32 {
        darken_viewport_color(self.timer, self.spec.duration)
    }
}

fn player_local(player: &Player) -> [f32; 2] {
    [player.x - PLAYFIELD_X, player.y - PLAYFIELD_Y]
}

fn effect_ctx(player: &Player, state: &GameState) -> EffectCtx {
    let (cam_pos, cam_look) = crate::stage::global_camera();
    EffectCtx {
        cam_pos,
        cam_look,
        player_pos: [player.x - PLAYFIELD_X, player.y - PLAYFIELD_Y, 0.0],
        cherry: state.cherry,
        cherry_max: state.cherry_max,
    }
}

fn spawn_effect(
    player: &Player,
    state: &GameState,
    mgr: Option<&AnmManager>,
    id: i32,
    pos: [f32; 2],
    count: i32,
    color: u32,
) -> Option<usize> {
    let ctx = effect_ctx(player, state);
    if let Ok(mut fx) = crate::effect::global_effects().lock() {
        with_rng(|rng| fx.spawn_effect(id, [pos[0], pos[1], 0.0], count, color, rng, &ctx, mgr))
    } else {
        None
    }
}

fn spawn_bomb_special_effect(
    player: &Player,
    state: &GameState,
    mgr: Option<&AnmManager>,
    id: i32,
    pos: [f32; 2],
    special_idx: i32,
    color: u32,
) -> Option<usize> {
    let ctx = effect_ctx(player, state);
    if let Ok(mut fx) = crate::effect::global_effects().lock() {
        with_rng(|rng| {
            fx.spawn_reserved_effect(
                id,
                [pos[0], pos[1], 0.0],
                special_idx,
                0,
                color,
                rng,
                &ctx,
                mgr,
            )
        })
    } else {
        None
    }
}

fn set_cancel_circle(
    player: &mut Player,
    pos: [f32; 2],
    radius: f32,
    growth: f32,
    lifetime: i32,
    item_type: i32,
) -> usize {
    player.spawn_cancel_region_circle(
        PLAYFIELD_X + pos[0],
        PLAYFIELD_Y + pos[1],
        radius,
        growth,
        lifetime,
        item_type,
    )
}

fn set_cancel_rect(
    player: &mut Player,
    pos: [f32; 2],
    size_x: f32,
    size_y: f32,
    item_type: i32,
) -> usize {
    player.spawn_cancel_region_rect(
        PLAYFIELD_X + pos[0],
        PLAYFIELD_Y + pos[1],
        size_x,
        size_y,
        item_type,
    )
}

fn set_damage_region(
    player: &mut Player,
    idx: usize,
    pos: [f32; 2],
    size_x: f32,
    size_y: f32,
    lifetime: i32,
) {
    if let Some(region) = player.bomb_damage_regions.get_mut(idx) {
        region.pos = [PLAYFIELD_X + pos[0], PLAYFIELD_Y + pos[1]];
        region.size = [size_x, size_y];
        region.lifetime = lifetime;
    }
}

fn set_vm_script(vm: &mut AnmVm, anm_key: &str, local_script: u32, mgr: Option<&AnmManager>) {
    *vm = AnmVm::with_script(anm_key, local_script);
    vm.visible = false;
    if let Some(mgr) = mgr {
        vm.tick(mgr);
    }
}

fn vm_sprite_height(vm: &AnmVm, mgr: Option<&AnmManager>) -> f32 {
    mgr.and_then(|m| m.get_sprite(&vm.anm_key, vm.active_sprite_id))
        .map_or(0.0, |sp| sp.height)
}

fn rand_range(range: f32) -> f32 {
    with_rng(|rng| rng.get_random_f32_in_range(range))
}

fn rand_u16_range(range: u16) -> u16 {
    with_rng(|rng| rng.get_random_u16_in_range(range))
}

fn play_sound(idx: usize) {
    if let Ok(snd) = global_sound().lock() {
        snd.play_sfx(idx);
    }
}

fn spawn_bomb_invuln_effect(
    player: &mut Player,
    state: &GameState,
    mgr: Option<&AnmManager>,
) {
    if let Some(old) = player.effect.take()
        && let Ok(mut fx) = crate::effect::global_effects().lock() {
            fx.clear_effect(old);
        }
    let pos = player_local(player);
    let slot = spawn_bomb_special_effect(player, state, mgr, 25, pos, 0, 0xffff_ffff);
    if let Some(slot) = slot
        && let Ok(mut fx) = crate::effect::global_effects().lock()
            && let Some(effect) = fx.effect_mut(slot) {
                let vm = &mut effect.vm;
                vm.interp_start[4] = 0;
                vm.interp_end[4] = player.invuln_timer;
                vm.interp_ease[4] = 0;
                vm.scale_interp_initial = vm.scale;
                vm.scale_interp_final = [1.0 / 16.0, 1.0 / 16.0];
                vm.vars_i[0] = player.invuln_timer;
                vm.angle_vel[2] *= -1.0;
                vm.color = (vm.color & 0xff00_0000) | 0x00ff_4040;
            }
    player.effect = slot;
}


/// `ShowBombNamePortrait` sprite index inside the loaded face ANM
/// (`BombData.cpp` calls with `ANM_SPRITE_FACE_PORTRAIT_ARRAY + 1/2/3`).
#[must_use]
pub const fn bomb_portrait_sprite(shot_type: ShotType, focused: bool) -> i32 {
    match (shot_type, focused) {
        (ShotType::ReimuA | ShotType::ReimuB | ShotType::SakuyaA, _) => 1,
        (ShotType::MarisaA, false) => 3,
        (ShotType::MarisaA, true) => 2,
        (ShotType::MarisaB, false) => 1,
        (ShotType::MarisaB, true) => 2,
        (ShotType::SakuyaB, _) => 3,
    }
}

impl ActiveBombState {
    /// Dispatches the active shot type's `BombData::Bomb*Calc`.
    pub(crate) fn calc(
        &mut self,
        player: &mut Player,
        state: &mut GameState,
        mgr: Option<&AnmManager>,
    ) -> bool {
        if self.timer == 0 {
            player.pending_bomb_banner = Some((
                bomb_portrait_sprite(self.shot_type, self.focused),
                self.spec.name.to_owned(),
            ));
        }
        let active = match (self.shot_type, self.focused) {
            (ShotType::ReimuA, false) => bomb_reimu_a_calc(self, player, state, mgr),
            (ShotType::ReimuA, true) => bomb_reimu_a_focus_calc(self, player, state, mgr),
            (ShotType::ReimuB, false) => bomb_reimu_b_calc(self, player, state, mgr),
            (ShotType::ReimuB, true) => bomb_reimu_b_focus_calc(self, player, state, mgr),
            (ShotType::MarisaA, false) => bomb_marisa_a_calc(self, player, state, mgr),
            (ShotType::MarisaA, true) => bomb_marisa_a_focus_calc(self, player, state, mgr),
            (ShotType::MarisaB, false) => bomb_marisa_b_calc(self, player, state, mgr),
            (ShotType::MarisaB, true) => bomb_marisa_b_focus_calc(self, player, state, mgr),
            (ShotType::SakuyaA, false) => bomb_sakuya_a_calc(self, player, state, mgr),
            (ShotType::SakuyaA, true) => bomb_sakuya_a_focus_calc(self, player, state, mgr),
            (ShotType::SakuyaB, false) => bomb_sakuya_b_calc(self, player, state, mgr),
            (ShotType::SakuyaB, true) => bomb_sakuya_b_focus_calc(self, player, state, mgr),
        };
        if active {
            player.player_state = crate::player::PlayerState::Invulnerable;
            self.timer += 1;
        } else {
            self.active = false;
            player.pending_end_bomb_banner = true;
        }
        active
    }
}

fn start_bomb_frame(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) {
    let invuln = bomb.spec.invuln_frames;
    player.invuln_timer = invuln;
    bomb.duration = bomb.spec.duration;
    bomb.cherry_drain_per_frame = compute_bomb_cherry_drain(
        state.cherry,
        0,
        state.difficulty,
        &bomb.spec,
    );
    spawn_bomb_invuln_effect(player, state, mgr);
    player.pending_remove_all_items = true;
    bomb.start_pos = player_local(player);
}

fn restore_movement_multipliers(player: &mut Player) {
    player.horizontal_movement_speed_multiplier_during_bomb = 1.0;
    player.vertical_movement_speed_multiplier_during_bomb = 1.0;
}

fn tick_projectile_vms(
    vms: &mut [AnmVm],
    mgr: Option<&AnmManager>,
) {
    for vm in vms {
        if let Some(mgr) = mgr {
            vm.tick(mgr);
        }
    }
}

fn bomb_reimu_a_calc(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) -> bool {
    if bomb.timer >= bomb.duration {
        restore_movement_multipliers(player);
        return false;
    }
    if bomb.timer == 0 {
        bomb.duration = 140;
        start_bomb_frame(bomb, player, state, mgr);
        for projectile in bomb.projectiles.iter_mut().take(32) {
            projectile.state = 0;
        }
        let pos = player_local(player);
        spawn_effect(player, state, mgr, 12, pos, 1, 0xff40_40ff);
        set_cancel_circle(player, pos, 32.0, 8.0, 16, 6);
        bomb.start_pos = pos;
    }
    if (8..80).contains(&bomb.timer) && bomb.timer % 6 == 0 {
        let i = ((bomb.timer - 8) / 6) as usize;
        let ppos = player_local(player);
        let angle = if bomb.start_pos[0] < 192.0 {
            i as f32 * TAU / 8.0 - FRAC_PI_2
        } else {
            -(i as f32) * TAU / 8.0 - FRAC_PI_2
        };
        let angle = reduce_angle_add(angle, 0.0);
        {
            let projectile = &mut bomb.projectiles[i];
            projectile.state = 1;
            projectile.speed = 15.0;
            projectile.pos = ppos;
            projectile.angle = angle;
            projectile.counter = 0;
            if let Some(region) = player.bomb_damage_regions.get_mut(i) {
                region.damage = 0;
            }
            for j in 0..4 {
                set_vm_script(
                    &mut projectile.vms[j],
                    &player.anm_key,
                    133 + j as u32,
                    mgr,
                );
            }
        }
        play_sound(sfx::BOMB_REIMU_A);
    }
    for i in 0..8 {
        let state_p = bomb.projectiles[i].state;
        if state_p == 0 {
            continue;
        }
        if state_p == 1 {
            bomb.projectiles[i].speed -= 0.4 * player.effective_framerate_multiplier;
            let angle = bomb.projectiles[i].angle;
            let speed = bomb.projectiles[i].speed;
            bomb.projectiles[i].velocity = [angle.cos() * speed, angle.sin() * speed];
            if bomb.projectiles[i].speed < -10.0 {
                let pos = bomb.projectiles[i].pos;
                spawn_effect(player, state, mgr, 6, pos, 8, 0xffff_ffff);
                spawn_effect(player, state, mgr, 12, pos, 1, 0xff40_40ff);
                if let Some(projectile) = bomb.projectiles.get_mut(i) {
                    projectile.state = 2;
                    for vm in &mut projectile.vms {
                        vm.pending_interrupt = 1;
                    }
                    projectile.velocity = [0.0, 0.0];
                }
                set_damage_region(player, i, pos, 256.0, 256.0, 400);
                set_cancel_circle(player, pos, 64.0, 4.266667, 30, 6);
                play_sound(sfx::ENEMY_SPELLCARD_END);
                player.pending_screen_shakes.push((16, 8.0, 0.0));
            }
            if bomb.timer > 0 {
                let pos = bomb.projectiles[i].pos;
                set_damage_region(player, i, pos, 48.0, 48.0, 8);
                set_cancel_circle(player, pos, 128.0, 0.0, 0, 6);
            }
        } else if bomb.projectiles[i].state != 0 && bomb.timer > 0 {
            let pos = bomb.projectiles[i].pos;
            set_damage_region(player, i, pos, 256.0, 256.0, 2);
            bomb.projectiles[i].counter += 1;
            if bomb.projectiles[i].counter >= 30 {
                bomb.projectiles[i].state = 0;
            }
        }
        let mul = player.effective_framerate_multiplier;
        bomb.projectiles[i].pos[0] += bomb.projectiles[i].velocity[0] * mul;
        bomb.projectiles[i].pos[1] += bomb.projectiles[i].velocity[1] * mul;
        tick_projectile_vms(&mut bomb.projectiles[i].vms, mgr);
    }
    true
}

fn bomb_reimu_a_focus_calc(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) -> bool {
    if bomb.timer >= bomb.duration {
        restore_movement_multipliers(player);
        return false;
    }
    if bomb.timer == 0 {
        bomb.duration = 300;
        start_bomb_frame(bomb, player, state, mgr);
        for projectile in bomb.projectiles.iter_mut().take(8) {
            projectile.state = 0;
        }
        let pos = player_local(player);
        spawn_effect(player, state, mgr, 12, pos, 1, 0xff40_40ff);
        set_cancel_circle(player, pos, 32.0, 8.0, 16, 6);
        player.horizontal_movement_speed_multiplier_during_bomb = 0.6;
        player.vertical_movement_speed_multiplier_during_bomb = 0.6;
    }
    if (60..180).contains(&bomb.timer) && bomb.timer % 16 == 0 {
        let i = ((bomb.timer - 60) / 16) as usize;
        if i > 0 && i < 8 {
            let ppos = player_local(player);
            let angle = rand_range(TAU) - ZUN_PI;
            let speed = 8.0;
            bomb.projectiles[i].state = 1;
            bomb.projectiles[i].counter = 0;
            bomb.projectiles[i].custom = speed;
            bomb.projectiles[i].pos = ppos;
            bomb.projectiles[i].velocity = [angle.cos() * speed, angle.sin() * speed];
            if let Some(region) = player.bomb_damage_regions.get_mut(i) {
                region.damage = 0;
            }
            for j in 0..4 {
                set_vm_script(
                    &mut bomb.projectiles[i].vms[j],
                    &player.anm_key,
                    133 + j as u32,
                    mgr,
                );
            }
            play_sound(sfx::BOMB_REIMU_A);
        }
    }
    for i in 0..8 {
        if bomb.projectiles[i].state == 0 {
            continue;
        }
        if bomb.projectiles[i].state == 1 {
            let ppos = player_local(player);
            let target = if player.position_of_last_enemy_hit[0] > -100.0 {
                [
                    player.position_of_last_enemy_hit[0] - PLAYFIELD_X,
                    player.position_of_last_enemy_hit[1] - PLAYFIELD_Y,
                ]
            } else {
                ppos
            };
            let mut dx = target[0] - bomb.projectiles[i].pos[0];
            let mut dy = target[1] - bomb.projectiles[i].pos[1];
            let mut length = (dx * dx + dy * dy).sqrt() / (bomb.projectiles[i].custom / 8.0);
            if length < 1.0 {
                length = 1.0;
            }
            dx = dx / length + bomb.projectiles[i].velocity[0];
            dy = dy / length + bomb.projectiles[i].velocity[1];
            length = (dx * dx + dy * dy).sqrt();
            let mut custom = if length > 10.0 { 10.0 } else { length };
            if custom < 1.0 {
                custom = 1.0;
            }
            bomb.projectiles[i].custom = custom;
            bomb.projectiles[i].velocity = [dx * custom / length, dy * custom / length];

            let pos = bomb.projectiles[i].pos;
            set_damage_region(player, i, pos, 48.0, 48.0, 8);
            set_cancel_circle(player, pos, 128.0, 0.0, 0, 6);
            let damage = player
                .bomb_damage_regions
                .get(i)
                .map_or(0, |region| region.damage);
            if damage >= 100 || bomb.timer >= bomb.duration - 30 {
                spawn_effect(player, state, mgr, 6, pos, 8, 0xffff_ffff);
                spawn_effect(player, state, mgr, 12, pos, 1, 0xff40_40ff);
                bomb.projectiles[i].state = 2;
                for vm in &mut bomb.projectiles[i].vms {
                    vm.pending_interrupt = 1;
                }
                set_damage_region(player, i, pos, 256.0, 256.0, 400);
                set_cancel_circle(player, pos, 32.0, 6.6666665, 15, 6);
                play_sound(sfx::ENEMY_SPELLCARD_END);
                player.pending_screen_shakes.push((16, 8.0, 0.0));
            }
        } else if bomb.projectiles[i].state != 0 && bomb.timer > 0 {
            bomb.projectiles[i].counter += 1;
            if bomb.projectiles[i].counter >= 30 {
                bomb.projectiles[i].state = 0;
            }
        }
        let mul = player.effective_framerate_multiplier;
        bomb.projectiles[i].pos[0] += bomb.projectiles[i].velocity[0] * mul;
        bomb.projectiles[i].pos[1] += bomb.projectiles[i].velocity[1] * mul;
        tick_projectile_vms(&mut bomb.projectiles[i].vms, mgr);
    }
    true
}

fn bomb_reimu_b_calc(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) -> bool {
    if bomb.timer >= bomb.duration {
        restore_movement_multipliers(player);
        return false;
    }
    if bomb.timer == 0 {
        bomb.duration = 140;
        start_bomb_frame(bomb, player, state, mgr);
        for i in 0..4 {
            let script = 137 + i as u32;
            set_vm_script(&mut bomb.projectiles[i].vms[0], &player.anm_key, script, mgr);
        }
        play_sound(sfx::BOMB_REIMARI);
        let ppos = player_local(player);
        bomb.projectiles[0].pos = [ppos[0], 224.0];
        bomb.projectiles[1].pos = [192.0, ppos[1]];
        bomb.projectiles[2].pos = [ppos[0], 224.0];
        bomb.projectiles[3].pos = [192.0, ppos[1]];
        player.pending_screen_shakes.push((60, 2.0, 6.0));
    } else {
        if bomb.timer == 60 {
            player.pending_screen_shakes.push((80, 20.0, 0.0));
        }
        let ppos = player_local(player);
        let regions = [
            set_cancel_rect(player, ppos, 62.0, 448.0, 6),
            set_cancel_rect(player, ppos, 384.0, 62.0, 6),
            set_cancel_rect(player, ppos, 62.0, 448.0, 6),
            set_cancel_rect(player, ppos, 384.0, 62.0, 6),
        ];
        for i in 0..4 {
            tick_projectile_vms(&mut bomb.projectiles[i].vms[0..1], mgr);
            if bomb.timer % 2 != 0 {
                let proj = &bomb.projectiles[i];
                let vx = proj.vms[0].offset[0];
                let vy = proj.vms[0].offset[1];
                let pos = [proj.pos[0] + vx, proj.pos[1] + vy];
                let region = regions[i];
                if let Some(cancel) = player.bomb_cancel_regions.get_mut(region) {
                    cancel.pos = [PLAYFIELD_X + pos[0], PLAYFIELD_Y + pos[1]];
                }
                let sx = player
                    .bomb_cancel_regions
                    .get(region)
                    .map_or(0.0, |r| r.size[0]);
                let sy = player
                    .bomb_cancel_regions
                    .get(region)
                    .map_or(0.0, |r| r.size[1]);
                set_damage_region(player, i, pos, sx, sy, 16);
            }
        }
    }
    true
}

fn bomb_reimu_b_focus_calc(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) -> bool {
    if bomb.timer >= bomb.duration {
        restore_movement_multipliers(player);
        return false;
    }
    if bomb.timer == 0 {
        bomb.duration = 190;
        start_bomb_frame(bomb, player, state, mgr);
        for i in 0..3 {
            set_vm_script(
                &mut bomb.projectiles[0].vms[i],
                &player.anm_key,
                141 + i as u32,
                mgr,
            );
        }
        play_sound(sfx::BOMB_REIMARI);
        player.pending_screen_shakes.push((60, 2.0, 6.0));
        bomb.start_pos = player_local(player);
        player.horizontal_movement_speed_multiplier_during_bomb = 0.4;
        player.vertical_movement_speed_multiplier_during_bomb = 0.4;
        let pos = player_local(player);
        set_cancel_circle(player, pos, 192.0, 0.384, 210, 6);
    } else {
        if bomb.timer == 60 {
            player.pending_screen_shakes.push((80, 20.0, 0.0));
        }
        for i in 0..3 {
            tick_projectile_vms(&mut bomb.projectiles[0].vms[i..i + 1], mgr);
        }
        let off = bomb.projectiles[0].vms[0].offset;
        let pos = [bomb.start_pos[0] + off[0], bomb.start_pos[1] + off[1]];
        set_damage_region(player, 0, pos, 256.0, 256.0, 18);
    }
    true
}

fn bomb_marisa_a_calc(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) -> bool {
    if bomb.timer >= bomb.duration {
        restore_movement_multipliers(player);
        return false;
    }
    if bomb.timer == 0 {
        bomb.duration = 200;
        start_bomb_frame(bomb, player, state, mgr);
        let ppos = player_local(player);
        for i in 0..8 {
            let script = 5 + (i % 3) as u32;
            set_vm_script(
                &mut bomb.projectiles[i].vms[0],
                &player.anm_key,
                script,
                mgr,
            );
            bomb.projectiles[i].pos = ppos;
            let angle = i as f32 * TAU / 8.0;
            bomb.projectiles[i].velocity = [angle.cos() * 2.0, angle.sin() * 2.0];
        }
        play_sound(sfx::BOMB_REIMARI);
        player.pending_screen_shakes.push((120, 4.0, 1.0));
    } else {
        for i in 0..8 {
            let mul = player.effective_framerate_multiplier;
            bomb.projectiles[i].pos[0] += bomb.projectiles[i].velocity[0] * mul;
            bomb.projectiles[i].pos[1] += bomb.projectiles[i].velocity[1] * mul;
            if bomb.timer % 3 != 0 {
                let pos = bomb.projectiles[i].pos;
                set_cancel_circle(player, pos, 96.0, 0.0, 0, 6);
                set_damage_region(player, i, pos, 128.0, 128.0, 8);
            }
            tick_projectile_vms(&mut bomb.projectiles[i].vms[0..1], mgr);
        }
    }
    true
}

fn bomb_marisa_a_focus_calc(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) -> bool {
    if bomb.timer >= bomb.duration {
        restore_movement_multipliers(player);
        return false;
    }
    if bomb.timer == 0 {
        bomb.duration = 260;
        start_bomb_frame(bomb, player, state, mgr);
        for projectile in bomb.projectiles.iter_mut().take(24) {
            projectile.state = 0;
        }
        player.horizontal_movement_speed_multiplier_during_bomb = 0.4;
        player.vertical_movement_speed_multiplier_during_bomb = 0.4;
    }
    if bomb.timer % 6 == 0 {
        let i = (bomb.timer / 6) as usize;
        if i < 24 {
            let ppos = player_local(player);
            let script = 5 + (i % 3) as u32;
            set_vm_script(
                &mut bomb.projectiles[i].vms[0],
                &player.anm_key,
                script,
                mgr,
            );
            let angle = rand_range(ZUN_PI / 8.0) - ZUN_PI / 16.0 - ZUN_PI / 2.0;
            let v = [angle.cos() * -5.0, angle.sin() * -5.0];
            let angle2 = rand_range(ZUN_PI / 8.0) - ZUN_PI / 16.0 - ZUN_PI / 2.0;
            let a = [angle2.cos() * 0.24, angle2.sin() * 0.24];
            let projectile = &mut bomb.projectiles[i];
            projectile.pos = ppos;
            for slot in projectile.pos_history.iter_mut().take(8) {
                *slot = ppos;
            }
            projectile.state = 1;
            projectile.velocity = v;
            projectile.accel = a;
            play_sound(sfx::BOMB_MARISA_A_FOCUS);
            player.pending_screen_shakes.push((120, 4.0, 1.0));
            if let Some(region) = player.bomb_damage_regions.get_mut(i) {
                region.damage = 0;
            }
        }
    }
    for i in 0..24 {
        if bomb.projectiles[i].state == 0 {
            continue;
        }
        for j in (1..8).rev() {
            bomb.projectiles[i].pos_history[j] = bomb.projectiles[i].pos_history[j - 1];
        }
        bomb.projectiles[i].pos_history[0] = bomb.projectiles[i].pos;
        let mul = player.effective_framerate_multiplier;
        bomb.projectiles[i].pos[0] += bomb.projectiles[i].velocity[0] * mul;
        bomb.projectiles[i].pos[1] += bomb.projectiles[i].velocity[1] * mul;
        bomb.projectiles[i].velocity[0] += bomb.projectiles[i].accel[0] * mul;
        bomb.projectiles[i].velocity[1] += bomb.projectiles[i].accel[1] * mul;
        if bomb.projectiles[i].pos[1] < -256.0 {
            bomb.projectiles[i].state = 0;
        }
        let pos = bomb.projectiles[i].pos;
        set_cancel_circle(player, pos, 96.0, 0.0, 0, 6);
        let damage = player
            .bomb_damage_regions
            .get(i)
            .map_or(0, |region| region.damage);
        if damage < 80 {
            set_damage_region(player, i, pos, 128.0, 128.0, 12);
        }
        tick_projectile_vms(&mut bomb.projectiles[i].vms[0..1], mgr);
    }
    true
}

fn bomb_marisa_b_calc(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) -> bool {
    if bomb.timer >= bomb.duration {
        restore_movement_multipliers(player);
        return false;
    }
    if bomb.timer == 0 {
        bomb.duration = 300;
        start_bomb_frame(bomb, player, state, mgr);
        let ppos = player_local(player);
        bomb.start_pos = ppos;
        for i in 0..3 {
            let script = 12 + i as u32;
            set_vm_script(
                &mut bomb.projectiles[i].vms[0],
                &player.anm_key,
                script,
                mgr,
            );
            bomb.projectiles[i].pos = ppos;
            bomb.projectiles[i].custom = i as f32 * TAU / 3.0 - FRAC_PI_2;
        }
        play_sound(sfx::BOMB_SAKUMARI);
        player.horizontal_movement_speed_multiplier_during_bomb = 0.4;
        player.vertical_movement_speed_multiplier_during_bomb = 0.4;
    } else {
        let ppos = player_local(player);
        for i in 0..3 {
            let delta = if bomb.start_pos[0] < 192.0 {
                bomb.timer as f32 * ZUN_PI / 30.0 / bomb.duration as f32
            } else {
                -bomb.timer as f32 * ZUN_PI / 30.0 / bomb.duration as f32
            };
            bomb.projectiles[i].custom = reduce_angle_add(bomb.projectiles[i].custom, delta);
            let angle = bomb.projectiles[i].custom;
            let height = vm_sprite_height(&bomb.projectiles[i].vms[0], mgr)
                * bomb.projectiles[i].vms[0].scale[1];
            let vm_pos = [
                ppos[0] + angle.cos() * height / 2.0,
                ppos[1] + angle.sin() * height / 2.0,
            ];
            bomb.projectiles[i].vms[0].pos = [vm_pos[0], vm_pos[1], 0.0];
            let mut offset = 32.0f32;
            for j in 0..6 {
                let idx = i * 6 + j;
                let pos = [
                    ppos[0] + angle.cos() * offset,
                    ppos[1] + angle.sin() * offset,
                ];
                set_damage_region(player, idx, pos, 128.0, 128.0, 10);
                set_cancel_circle(player, pos, 64.0, 0.0, 0, 6);
                offset += height / 5.0;
            }
            tick_projectile_vms(&mut bomb.projectiles[i].vms[0..1], mgr);
        }
        if bomb.timer == 20 {
            player.pending_screen_shakes.push((60, 1.0, 7.0));
        } else if bomb.timer == 80 {
            player.pending_screen_shakes.push((100, 24.0, 0.0));
        }
    }
    true
}

fn bomb_marisa_b_focus_calc(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) -> bool {
    if bomb.timer >= bomb.duration {
        restore_movement_multipliers(player);
        return false;
    }
    if bomb.timer == 0 {
        bomb.duration = 340;
        start_bomb_frame(bomb, player, state, mgr);
        let ppos = player_local(player);
        for i in 0..4 {
            let script = 8 + i as u32;
            let vm = &mut bomb.projectiles[0].vms[i];
            set_vm_script(vm, &player.anm_key, script, mgr);
            bomb.projectiles[i].pos = ppos;
        }
        play_sound(sfx::BOMB_SAKUMARI);
        player.horizontal_movement_speed_multiplier_during_bomb = 0.2;
        player.vertical_movement_speed_multiplier_during_bomb = 0.2;
    } else {
        if bomb.timer == 60 {
            player.pending_screen_shakes.push((60, 1.0, 7.0));
        } else if bomb.timer == 120 {
            player.pending_screen_shakes.push((200, 24.0, 0.0));
        }
        if bomb.timer % 4 != 0 {
            let ppos = player_local(player);
            let pos = [192.0, ppos[1] / 2.0];
            set_damage_region(player, 0, pos, 384.0, ppos[1], 23);
            set_cancel_rect(player, pos, 384.0, ppos[1], 6);
        }
        for i in 0..4 {
            tick_projectile_vms(&mut bomb.projectiles[0].vms[i..i + 1], mgr);
        }
    }
    true
}

fn bomb_sakuya_a_calc(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) -> bool {
    if bomb.timer >= bomb.duration {
        restore_movement_multipliers(player);
        return false;
    }
    if bomb.timer == 0 {
        bomb.duration = 160;
        start_bomb_frame(bomb, player, state, mgr);
        for projectile in bomb.projectiles.iter_mut().take(96) {
            projectile.state = 0;
        }
        let pos = player_local(player);
        bomb.projectiles[0].effect =
            spawn_effect(player, state, mgr, 21, pos, 1, 0xffff_ffff);
        play_sound(sfx::BOMB_SAKUYA_A);
    }
    if bomb.timer >= 60 {
        let mut spawns_remaining = 5;
        let ppos = player_local(player);
        for i in 0..96 {
            if bomb.projectiles[i].state == 0 {
                if bomb.timer <= 120 && spawns_remaining != 0 {
                    let angle = rand_range(TAU) - ZUN_PI;
                    let speed = rand_range(6.0) + 5.5;
                    let custom = rand_range(0.1) + 0.1;
                    let accel = rand_range(ZUN_PI / 50.0) - ZUN_PI / 100.0;
                    let projectile = &mut bomb.projectiles[i];
                    projectile.state = 1;
                    let script = 5 + (i & 1) as u32;
                    set_vm_script(&mut projectile.vms[0], &player.anm_key, script, mgr);
                    projectile.angle = angle;
                    projectile.speed = speed;
                    projectile.custom = custom;
                    projectile.accel = [accel, 0.0];
                    projectile.velocity = [angle.cos() * 24.0, angle.sin() * 24.0];
                    projectile.pos = [
                        bomb.start_pos[0] + projectile.velocity[0],
                        bomb.start_pos[1] + projectile.velocity[1],
                    ];
                    if let Some(region) = player.bomb_damage_regions.get_mut(i) {
                        region.damage = 0;
                    }
                    spawns_remaining -= 1;
                }
                continue;
            }
            let angle = reduce_angle_add(
                bomb.projectiles[i].angle,
                bomb.projectiles[i].accel[0],
            );
            bomb.projectiles[i].angle = angle;
            bomb.projectiles[i].speed += bomb.projectiles[i].custom;
            bomb.projectiles[i].velocity = [
                angle.cos() * bomb.projectiles[i].speed,
                angle.sin() * bomb.projectiles[i].speed,
            ];
            let damage = player
                .bomb_damage_regions
                .get(i)
                .map_or(0, |r| r.damage);
            if damage < 30 {
                let v = bomb.projectiles[i].velocity;
                let mul = player.effective_framerate_multiplier;
                bomb.projectiles[i].pos[0] += v[0] * mul;
                bomb.projectiles[i].pos[1] += v[1] * mul;
                let pos = bomb.projectiles[i].pos;
                set_cancel_circle(player, pos, 32.0, 0.0, 0, 6);
                set_damage_region(player, i, pos, 24.0, 24.0, 10);
            } else if damage < 999 {
                set_vm_script(&mut bomb.projectiles[i].vms[0], &player.anm_key, 96, mgr);
                if let Some(region) = player.bomb_damage_regions.get_mut(i) {
                    region.damage = 999;
                }
            }
            let pos = bomb.projectiles[i].pos;
            if !crate::gamemanager::is_in_bounds(pos[0], pos[1], 64.0, 64.0) {
                bomb.projectiles[i].state = 0;
            }
            tick_projectile_vms(&mut bomb.projectiles[i].vms[0..1], mgr);
        }
        let _ = ppos;
    }
    true
}

fn bomb_sakuya_a_focus_calc(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) -> bool {
    if bomb.timer >= bomb.duration {
        restore_movement_multipliers(player);
        return false;
    }
    if bomb.timer == 0 {
        bomb.duration = 250;
        start_bomb_frame(bomb, player, state, mgr);
        for projectile in bomb.projectiles.iter_mut().take(96) {
            projectile.state = 0;
        }
        player.horizontal_movement_speed_multiplier_during_bomb = 0.3;
        player.vertical_movement_speed_multiplier_during_bomb = 0.3;
        let pos = player_local(player);
        bomb.projectiles[0].effect =
            spawn_effect(player, state, mgr, 21, pos, 1, 0xffff_ffff);
        play_sound(sfx::BOMB_SAKUYA_A);
    }
    if bomb.timer <= 60
        && let Some(slot) = bomb.projectiles[0].effect
            && let Ok(mut fx) = crate::effect::global_effects().lock() {
                fx.set_effect_pos(slot, [player.x - PLAYFIELD_X, player.y - PLAYFIELD_Y, 0.0]);
            }
    if (20..116).contains(&bomb.timer) {
        for i in 0..96usize {
            if bomb.timer != ((i % 48) * 2 + 20) as i32 {
                continue;
            }
            let angle = i as f32 * TAU / 96.0 - ZUN_PI;
            let speed = rand_range(1.0) + 0.5;
            let custom = rand_range(0.1) + 0.03;
            let accel = if rand_u16_range(1) != 0 {
                ZUN_PI / 20.0
            } else {
                -ZUN_PI / 20.0
            };
            let ppos = player_local(player);
            let projectile = &mut bomb.projectiles[i];
            projectile.state = 1;
            set_vm_script(
                &mut projectile.vms[0],
                &player.anm_key,
                7 + (i & 1) as u32,
                mgr,
            );
            projectile.angle = angle;
            projectile.speed = speed;
            projectile.custom = custom;
            projectile.accel = [accel, 0.0];
            projectile.velocity = [angle.cos() * 24.0, angle.sin() * 24.0];
            projectile.pos = [ppos[0] + projectile.velocity[0], ppos[1] + projectile.velocity[1]];
            projectile.counter = 0;
            if let Some(region) = player.bomb_damage_regions.get_mut(i) {
                region.damage = 0;
            }
        }
        play_sound(sfx::BOMB_REIMARI);
        player.pending_screen_shakes.push((120, 4.0, 1.0));
    }
    for i in 0..96 {
        if bomb.projectiles[i].state == 0 {
            continue;
        }
        if bomb.projectiles[i].counter < 30 || bomb.projectiles[i].counter >= 70 {
            if bomb.projectiles[i].counter == 70 {
                if player.position_of_last_enemy_hit[0] > -100.0 {
                    let target = [
                        player.position_of_last_enemy_hit[0] - PLAYFIELD_X,
                        player.position_of_last_enemy_hit[1] - PLAYFIELD_Y,
                    ];
                    let angle = (target[1] - bomb.projectiles[i].pos[1])
                        .atan2(target[0] - bomb.projectiles[i].pos[0]);
                    bomb.projectiles[i].angle = reduce_angle_add(angle, 0.0);
                }
                bomb.projectiles[i].speed = 14.0;
            }
            bomb.projectiles[i].speed += bomb.projectiles[i].custom;
            let angle = bomb.projectiles[i].angle;
            bomb.projectiles[i].velocity = [
                angle.cos() * bomb.projectiles[i].speed,
                angle.sin() * bomb.projectiles[i].speed,
            ];
        } else {
            let angle = reduce_angle_add(
                bomb.projectiles[i].angle,
                bomb.projectiles[i].accel[0],
            );
            bomb.projectiles[i].angle = angle;
            bomb.projectiles[i].velocity = [0.0, 0.0];
        }
        let damage = player
            .bomb_damage_regions
            .get(i)
            .map_or(0, |r| r.damage);
        if damage == 0 {
            let mul = player.effective_framerate_multiplier;
            bomb.projectiles[i].pos[0] += bomb.projectiles[i].velocity[0] * mul;
            bomb.projectiles[i].pos[1] += bomb.projectiles[i].velocity[1] * mul;
            let pos = bomb.projectiles[i].pos;
            set_cancel_circle(player, pos, 32.0, 0.0, 0, 6);
            set_damage_region(player, i, pos, 24.0, 24.0, 22);
        } else if damage < 999 {
            set_vm_script(&mut bomb.projectiles[i].vms[0], &player.anm_key, 96, mgr);
            if let Some(region) = player.bomb_damage_regions.get_mut(i) {
                region.damage = 999;
            }
            let pos = bomb.projectiles[i].pos;
            spawn_effect(player, state, mgr, 0, pos, 1, 0xff_ff80ff);
        }
        tick_projectile_vms(&mut bomb.projectiles[i].vms[0..1], mgr);
        bomb.projectiles[i].counter += 1;
    }
    true
}

fn bomb_sakuya_b_calc(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) -> bool {
    if bomb.timer >= bomb.duration {
        restore_movement_multipliers(player);
        let pos = player_local(player);
        set_cancel_circle(player, pos, 800.0, 0.0, 0, 6);
        return false;
    }
    if bomb.timer == 0 {
        bomb.duration = 160;
        start_bomb_frame(bomb, player, state, mgr);
        for projectile in bomb.projectiles.iter_mut().take(4) {
            projectile.state = 0;
        }
        play_sound(sfx::BOMB_SAKUMARI);
        player.horizontal_movement_speed_multiplier_during_bomb = 2.0;
        player.vertical_movement_speed_multiplier_during_bomb = 2.0;
        player.pending_stop_bullet_movement = true;
    }
    if bomb.timer == 60 || bomb.timer == 120 {
        player.pending_stop_bullet_movement = true;
    }
    if bomb.timer == 30 {
        for i in 0..4 {
            let projectile = &mut bomb.projectiles[i];
            projectile.state = 1;
            let script = 9 + i as u32;
            set_vm_script(&mut projectile.vms[0], &player.anm_key, script, mgr);
            bomb.projectiles[i].vms[0].pos = [
                192.0 + if i & 1 != 0 { 128.0 } else { -128.0 },
                224.0 + if i / 2 != 0 { 128.0 } else { -128.0 },
                0.49,
            ];
        }
    }
    if bomb.timer >= 30 && bomb.timer % 4 == 0 {
        set_damage_region(player, 0, [192.0, 224.0], 352.0, 416.0, 3);
    }
    if bomb.timer == 40 {
        player.pending_screen_shakes.push((60, 1.0, 7.0));
    }
    if bomb.timer == 100 {
        player.pending_screen_shakes.push((70, 24.0, 0.0));
    }
    for i in 0..4 {
        if bomb.projectiles[i].state == 0 {
            continue;
        }
        tick_projectile_vms(&mut bomb.projectiles[i].vms[0..1], mgr);
    }
    true
}

fn bomb_sakuya_b_focus_calc(
    bomb: &mut ActiveBombState,
    player: &mut Player,
    state: &mut GameState,
    mgr: Option<&AnmManager>,
) -> bool {
    if bomb.timer >= bomb.duration {
        restore_movement_multipliers(player);
        let pos = player_local(player);
        set_cancel_circle(player, pos, 800.0, 0.0, 0, 6);
        let px = PLAYFIELD_X + 192.0;
        let py = PLAYFIELD_Y + 224.0;
        if let Some(region) = player.bomb_cancel_regions.get_mut(0) {
            region.pos = [px, py];
            region.size = [448.0, 512.0];
        }
        return false;
    }
    if bomb.timer == 0 {
        bomb.duration = 300;
        start_bomb_frame(bomb, player, state, mgr);
        // `BombSakuyaBCalcFocus` (`BombData.cpp:1656`): focused Sakuya B
        // clears `isBombing` while `bombInfo.isInUse` stays true.
        player.is_bombing = false;
        let ppos = player_local(player);
        for i in 0..2 {
            let script = 13 + i as u32;
            set_vm_script(
                &mut bomb.projectiles[i].vms[0],
                &player.anm_key,
                script,
                mgr,
            );
            bomb.projectiles[i].state = 1;
            bomb.projectiles[i].pos = ppos;
            bomb.projectiles[i].pos_history = [ppos; 32];
            bomb.projectiles[i].velocity = [0.0, 0.0];
            bomb.projectiles[i].accel = [0.0, -0.008];
        }
        player.horizontal_movement_speed_multiplier_during_bomb = 1.5;
        player.vertical_movement_speed_multiplier_during_bomb = 1.5;
        play_sound(sfx::BOMB_SAKUMARI);
    }
    let pos0 = bomb.projectiles[0].pos;
    set_cancel_circle(player, pos0, 96.0, 0.0, 0, 6);
    set_damage_region(player, 0, pos0, 160.0, 160.0, 1);
    if bomb.timer == 40 {
        player.pending_screen_shakes.push((60, 1.0, 7.0));
        player.pending_stop_bullet_movement = true;
    }
    if bomb.timer == 100 {
        player.pending_stop_bullet_movement = true;
        player.pending_screen_shakes.push((70, 24.0, 0.0));
    }
    let ppos = player_local(player);
    for i in 0..2 {
        if bomb.projectiles[i].state == 0 {
            continue;
        }
        let mul = player.effective_framerate_multiplier;
        bomb.projectiles[i].accel = [
            (ppos[0] - bomb.projectiles[i].pos[0]) / 1700.0 * mul,
            (ppos[1] - bomb.projectiles[i].pos[1]) / 1700.0 * mul,
        ];
        bomb.projectiles[i].velocity[0] += bomb.projectiles[i].accel[0] * mul;
        bomb.projectiles[i].velocity[1] += bomb.projectiles[i].accel[1] * mul;
        for j in (1..32).rev() {
            bomb.projectiles[i].pos_history[j] = bomb.projectiles[i].pos_history[j - 1];
        }
        bomb.projectiles[i].pos_history[0] = bomb.projectiles[i].pos;
        bomb.projectiles[i].pos[0] += bomb.projectiles[i].velocity[0] * mul;
        bomb.projectiles[i].pos[1] += bomb.projectiles[i].velocity[1] * mul;
        tick_projectile_vms(&mut bomb.projectiles[i].vms[0..1], mgr);
    }
    true
}


fn draw_vm(
    anm: &AnmManager,
    vm: &AnmVm,
    local_x: f32,
    local_y: f32,
    scale: Option<[f32; 2]>,
    rotation_z: Option<f32>,
) {
    anm.draw_vm_screen_transformed(
        vm,
        PLAYFIELD_X + local_x,
        PLAYFIELD_Y + local_y,
        rotation_z.unwrap_or(vm.rotation[2]),
        scale.unwrap_or(vm.scale),
        vm.color,
    );
}

/// `AnmManager::DrawNoRotation` at a playfield-local position.
fn draw_vm_no_rotation(anm: &AnmManager, vm: &AnmVm, local_x: f32, local_y: f32) {
    anm.draw_vm_screen_no_rotation(vm, PLAYFIELD_X + local_x, PLAYFIELD_Y + local_y);
}

/// `AnmVm` draw with an explicit rotation at **screen** coordinates (no
/// playfield top-left offset). `BombSakuyaADraw` omits the arcade-region
/// offset in the original, so its projectile VMs are drawn at raw local
/// positions.
fn draw_vm_screen_raw(
    anm: &AnmManager,
    vm: &AnmVm,
    x: f32,
    y: f32,
    rotation_z: Option<f32>,
    scale: Option<[f32; 2]>,
) {
    anm.draw_vm_screen_transformed(
        vm,
        x,
        y,
        rotation_z.unwrap_or(vm.rotation[2]),
        scale.unwrap_or(vm.scale),
        vm.color,
    );
}

impl ActiveBombState {
    /// Per-shot `BombData::Bomb*Draw` projectile drawing. Each original draw
    /// function begins with `BombData::DarkenViewport(player)`.
    pub(crate) fn draw(&self, player: &Player, anm: &AnmManager) {
        crate::stage::darken_viewport(anm, self.darken_viewport_argb());
        match (self.shot_type, self.focused) {
            (ShotType::ReimuA, false) => {
                for i in 0..8 {
                    let projectile = &self.projectiles[i];
                    if projectile.state == 0 {
                        continue;
                    }
                    for vm in &projectile.vms {
                        draw_vm_no_rotation(
                            anm,
                            vm,
                            projectile.pos[0] + vm.offset[0],
                            projectile.pos[1] + vm.offset[1],
                        );
                    }
                }
            }
            (ShotType::ReimuA, true) => {
                for i in 0..8 {
                    let projectile = &self.projectiles[i];
                    if projectile.state == 0 {
                        continue;
                    }
                    for vm in &projectile.vms {
                        draw_vm_no_rotation(
                            anm,
                            vm,
                            projectile.pos[0] + vm.offset[0],
                            projectile.pos[1] + vm.offset[1],
                        );
                    }
                }
            }
            (ShotType::ReimuB, false) => {
                for i in 0..4 {
                    let projectile = &self.projectiles[i];
                    let vm = &projectile.vms[0];
                    draw_vm(
                        anm,
                        vm,
                        projectile.pos[0] + vm.offset[0],
                        projectile.pos[1] + vm.offset[1],
                        None,
                        None,
                    );
                }
            }
            (ShotType::ReimuB, true) => {
                for vm in &self.projectiles[0].vms[0..3] {
                    draw_vm(
                        anm,
                        vm,
                        self.start_pos[0] + vm.offset[0],
                        self.start_pos[1] + vm.offset[1],
                        None,
                        None,
                    );
                }
            }
            (ShotType::MarisaA, false) => {
                for i in 0..8 {
                    let projectile = &self.projectiles[i];
                    let vm = &projectile.vms[0];
                    let v = projectile.velocity;
                    let mut px = projectile.pos[0];
                    let mut py = projectile.pos[1];
                    draw_vm(anm, vm, px, py, Some([3.2, 3.2]), None);
                    px -= v[0] * 6.0;
                    py -= v[1] * 6.0;
                    px -= 32.0;
                    py -= 32.0;
                    draw_vm(anm, vm, px, py, Some([2.2, 2.2]), None);
                    px -= v[0] * 2.0;
                    py -= v[1] * 2.0;
                    px += 64.0;
                    py += 64.0;
                    px -= v[0] * 2.0;
                    py -= v[1] * 2.0;
                    px -= 32.0;
                    py -= 32.0;
                    draw_vm(anm, vm, px, py, Some([1.0, 1.0]), None);
                }
            }
            (ShotType::MarisaA, true) => {
                for i in 0..24 {
                    let projectile = &self.projectiles[i];
                    if projectile.state == 0 {
                        continue;
                    }
                    let vm = &projectile.vms[0];
                    draw_vm(
                        anm,
                        vm,
                        projectile.pos[0],
                        projectile.pos[1],
                        Some([3.2, 3.2]),
                        None,
                    );
                    draw_vm(
                        anm,
                        vm,
                        projectile.pos_history[3][0],
                        projectile.pos_history[3][1],
                        Some([2.2, 2.2]),
                        None,
                    );
                    draw_vm(
                        anm,
                        vm,
                        projectile.pos_history[7][0],
                        projectile.pos_history[7][1],
                        Some([1.3, 1.3]),
                        None,
                    );
                }
            }
            (ShotType::MarisaB, false) => {
                let ppos = player_local(player);
                for i in 0..3 {
                    let projectile = &self.projectiles[i];
                    let vm = &projectile.vms[0];
                    let angle = projectile.custom;
                    let height = vm_sprite_height(vm, Some(anm)) * vm.scale[1];
                    let px = ppos[0] + angle.cos() * height / 2.0;
                    let py = ppos[1] + angle.sin() * height / 2.0;
                    draw_vm(
                        anm,
                        vm,
                        px,
                        py,
                        None,
                        Some(reduce_angle_add(angle, FRAC_PI_2)),
                    );
                }
            }
            (ShotType::MarisaB, true) => {
                let ppos = player_local(player);
                for (i, vm) in self.projectiles[0].vms[0..4].iter().enumerate() {
                    let angle = i as f32 * (ZUN_PI / 5.0) / 3.0 - ZUN_PI + TAU / 5.0;
                    let height = vm_sprite_height(vm, Some(anm)) * vm.scale[1];
                    let px = ppos[0] + angle.cos() * height / 2.0;
                    let py = ppos[1] + angle.sin() * height / 2.0;
                    draw_vm(
                        anm,
                        vm,
                        px,
                        py,
                        None,
                        Some(reduce_angle_add(angle, FRAC_PI_2)),
                    );
                }
            }
            (ShotType::SakuyaA, false) => {
                for i in 0..96 {
                    let projectile = &self.projectiles[i];
                    if projectile.state == 0 {
                        continue;
                    }
                    let vm = &projectile.vms[0];
                    // `BombSakuyaADraw` forgets the arcade top-left offset
                    // (`BombData.cpp:1324-1326`); preserve that original quirk.
                    draw_vm_screen_raw(
                        anm,
                        vm,
                        projectile.pos[0],
                        projectile.pos[1],
                        Some(reduce_angle_add(projectile.angle, FRAC_PI_2)),
                        None,
                    );
                }
            }
            (ShotType::SakuyaA, true) => {
                for i in 0..96 {
                    let projectile = &self.projectiles[i];
                    if projectile.state == 0 {
                        continue;
                    }
                    let vm = &projectile.vms[0];
                    draw_vm(
                        anm,
                        vm,
                        projectile.pos[0],
                        projectile.pos[1],
                        None,
                        Some(reduce_angle_add(projectile.angle, FRAC_PI_2)),
                    );
                }
            }
            (ShotType::SakuyaB, false) => {
                for i in 0..4 {
                    let projectile = &self.projectiles[i];
                    if projectile.state == 0 {
                        continue;
                    }
                    let vm = &projectile.vms[0];
                    anm.draw_vm_screen_at(
                        vm,
                        PLAYFIELD_X + vm.pos[0],
                        PLAYFIELD_Y + vm.pos[1],
                    );
                }
            }
            (ShotType::SakuyaB, true) => {
                for i in 0..2 {
                    let projectile = &self.projectiles[i];
                    if projectile.state == 0 {
                        continue;
                    }
                    let vm = &projectile.vms[0];
                    let old_alpha = (vm.color >> 24) & 0xff;
                    draw_vm(anm, vm, projectile.pos[0], projectile.pos[1], None, None);
                    for j in (3..32).step_by(4) {
                        let alpha = old_alpha - old_alpha * j as u32 / 32;
                        let trail_color = (alpha << 24) | (vm.color & 0x00ff_ffff);
                        anm.draw_vm_screen_transformed(
                            vm,
                            PLAYFIELD_X + projectile.pos_history[j][0],
                            PLAYFIELD_Y + projectile.pos_history[j][1],
                            vm.rotation[2],
                            vm.scale,
                            trail_color,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compute_bomb_cherry_drain, darken_viewport_gray, reimu_a_orb_angle, ActiveBombState,
        BombSpec,
    };
    use crate::gamemanager::{Difficulty, GameState, ShotType};
    use crate::player::Player;
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn bomb_specs_match_bomb_data_cpp_durations_and_invuln() {
        let ra = BombSpec::for_shot(ShotType::ReimuA, false);
        assert_eq!(ra.duration, 140);
        assert_eq!(ra.invuln_frames, 200);
        let raf = BombSpec::for_shot(ShotType::ReimuA, true);
        assert_eq!(raf.duration, 300);
        assert_eq!(raf.invuln_frames, 360);
        let mbf = BombSpec::for_shot(ShotType::MarisaB, true);
        assert_eq!(mbf.duration, 340);
        assert_eq!(mbf.invuln_frames, 390);
        let sbf = BombSpec::for_shot(ShotType::SakuyaB, true);
        assert_eq!(sbf.duration, 300);
        assert_eq!(sbf.invuln_frames, 420);
    }

    #[test]
    fn cherry_drain_scales_by_difficulty_and_enforces_minimum() {
        let spec = BombSpec::for_shot(ShotType::ReimuA, false);
        let normal = compute_bomb_cherry_drain(50_000, 0, Difficulty::Normal, &spec);
        let hard = compute_bomb_cherry_drain(50_000, 0, Difficulty::Hard, &spec);
        let lunatic = compute_bomb_cherry_drain(50_000, 0, Difficulty::Lunatic, &spec);
        assert_eq!(normal % 10, 0);
        assert!(normal >= hard && hard >= lunatic);

        // Low cherry falls back to min_cherry_cost / duration rounded down to 10s.
        assert_eq!(compute_bomb_cherry_drain(0, 0, Difficulty::Normal, &spec), 20);
    }

    #[test]
    fn darken_viewport_gray_ramps_down_holds_and_ramps_up() {
        assert_eq!(darken_viewport_gray(0, 140), 128);
        assert_eq!(darken_viewport_gray(60, 140), 48);
        assert_eq!(darken_viewport_gray(70, 140), 48);
        assert_eq!(darken_viewport_gray(140, 140), 128);
        assert_eq!(
            super::darken_viewport_color(60, 140),
            0x8030_3030,
            "DarkenViewport packs a=128 and gray=48 into ARGB"
        );
    }

    #[test]
    fn reimu_a_orb_angle_mirrors_around_playfield_center() {
        let left = reimu_a_orb_angle(1, 100.0);
        let right = reimu_a_orb_angle(1, 280.0);
        assert!((left - (-FRAC_PI_2 + std::f32::consts::FRAC_PI_4)).abs() < 1e-4);
        assert!((right - (-FRAC_PI_2 - std::f32::consts::FRAC_PI_4)).abs() < 1e-4);
    }

    fn test_player(shot: ShotType) -> (Player, GameState) {
        let mut player = Player::new(shot);
        player.player_state = crate::player::PlayerState::Alive;
        player.invuln_timer = 0;
        player.respawn_timer = 15;
        (player, GameState::default())
    }

    #[test]
    fn reimu_a_bombs_spawn_cancel_region_and_orb_projectiles() {
        let (mut player, mut state) = test_player(ShotType::ReimuA);
        let mut bomb = ActiveBombState::start(ShotType::ReimuA, false, 0, 0, Difficulty::Normal, 192.0);
        // Frame 0: invuln effect, cancel circle radius 32 item 6.
        assert!(bomb.calc(&mut player, &mut state, None));
        assert_eq!(player.invuln_timer, 200);
        assert!(player
            .bomb_cancel_regions
            .iter()
            .any(|r| r.radius == 32.0 && r.item_type == 6));
        assert!(player.pending_remove_all_items);
        assert_eq!(bomb.timer, 1);

        // Advance past timer 12 where orb 0 is fired with speed 15.
        while bomb.timer < 13 {
            assert!(bomb.calc(&mut player, &mut state, None));
        }
        assert_eq!(bomb.projectiles[0].state, 1);
        assert!(bomb.projectiles[0].speed > 13.0);

        // Advance until it explodes (speed < -10) and creates a 256x256
        // damage region + cancel circle.
        let mut guard = 0;
        while bomb.projectiles[0].state == 1 && guard < 100 {
            assert!(bomb.calc(&mut player, &mut state, None));
            guard += 1;
        }
        assert_eq!(bomb.projectiles[0].state, 2);
        // Same frame the HasTicked damage region overwrites the 256 box with
        // the active orb's 48x48 region; the next frame's state-2 branch sets
        // the 256x256 box (lifetime 2) again.
        assert_eq!(player.bomb_damage_regions[0].size, [48.0, 48.0]);
        assert!(player.pending_screen_shakes.iter().any(|&(d, _, _)| d == 16));
        assert!(bomb.calc(&mut player, &mut state, None));
        assert_eq!(player.bomb_damage_regions[0].size, [256.0, 256.0]);
        assert_eq!(player.bomb_damage_regions[0].lifetime, 2);

        // Duration ends at 140 active frames (timer reaches 140, then the
        // next Calc call returns false).
        while bomb.timer < 140 {
            assert!(bomb.calc(&mut player, &mut state, None));
        }
        assert!(!bomb.calc(&mut player, &mut state, None));
        assert!(!bomb.active);
        assert_eq!(player.horizontal_movement_speed_multiplier_during_bomb, 1.0);
    }

    #[test]
    fn reimu_b_bomb_rect_regions_and_sakuya_b_stop_movement() {
        let (mut player, mut state) = test_player(ShotType::ReimuB);
        let mut bomb = ActiveBombState::start(ShotType::ReimuB, false, 0, 0, Difficulty::Normal, 192.0);
        assert!(bomb.calc(&mut player, &mut state, None));
        assert_eq!(bomb.duration, 140);
        assert!(bomb.calc(&mut player, &mut state, None));
        assert!(player
            .bomb_cancel_regions
            .iter()
            .any(|r| r.size == [62.0, 448.0]));
        assert!(player
            .bomb_cancel_regions
            .iter()
            .any(|r| r.size == [384.0, 62.0]));

        let (mut player, mut state) = test_player(ShotType::SakuyaB);
        let mut bomb = ActiveBombState::start(ShotType::SakuyaB, true, 0, 0, Difficulty::Normal, 192.0);
        assert!(bomb.calc(&mut player, &mut state, None));
        assert_eq!(bomb.duration, 300);
        assert_eq!(bomb.projectiles[0].state, 1);
        assert_eq!(bomb.projectiles[1].state, 1);
        while bomb.timer < 41 {
            let _ = bomb.calc(&mut player, &mut state, None);
        }
        assert!(player.pending_stop_bullet_movement);
    }

    #[test]
    fn bomb_projectiles_scale_with_effective_framerate_multiplier() {
        let (mut player, mut state) = test_player(ShotType::MarisaA);
        player.effective_framerate_multiplier = 2.0;
        let mut bomb =
            ActiveBombState::start(ShotType::MarisaA, false, 0, 0, Difficulty::Normal, 192.0);
        assert!(bomb.calc(&mut player, &mut state, None));
        assert_eq!(player.pending_bomb_banner.as_ref().map(|(s, _)| *s), Some(3));
        let x0 = bomb.projectiles[0].pos[0];
        let vx = bomb.projectiles[0].velocity[0];
        assert!(bomb.calc(&mut player, &mut state, None));
        assert!(
            (bomb.projectiles[0].pos[0] - (x0 + vx * 2.0)).abs() < 1e-4,
            "projectile position uses effectiveFramerateMultiplier"
        );

        let (mut player, mut state) = test_player(ShotType::SakuyaB);
        player.is_bombing = true;
        let mut bomb =
            ActiveBombState::start(ShotType::SakuyaB, true, 0, 0, Difficulty::Normal, 192.0);
        assert!(bomb.calc(&mut player, &mut state, None));
        assert!(
            !player.is_bombing,
            "BombSakuyaBCalcFocus clears Player::isBombing"
        );
    }

    #[test]
    fn reimu_b_nonfocus_only_ticks_vms0_like_cpp() {
        use crate::spriteengine::LoadedAnm;
        use std::collections::HashMap;
        let mut mgr = crate::spriteengine::AnmManager::new();
        let mut scripts = HashMap::new();
        for id in [0u32, 137, 138, 139, 140] {
            scripts.insert(id, Vec::new());
        }
        mgr.loaded.insert(
            "fake.anm".to_owned(),
            LoadedAnm {
                name: "fake.anm".to_owned(),
                sprites: HashMap::new(),
                scripts,
                script_sprite_offsets: HashMap::new(),
                entries: Vec::new(),
                texture_ids: Vec::new(),
            },
        );
        let (mut player, mut state) = test_player(ShotType::ReimuB);
        player.anm_key = "fake.anm".to_owned();
        let mut bomb =
            ActiveBombState::start(ShotType::ReimuB, false, 0, 0, Difficulty::Normal, 192.0);
        assert!(bomb.calc(&mut player, &mut state, Some(&mgr)));
        assert!(bomb.calc(&mut player, &mut state, Some(&mgr)));
        assert!(bomb.projectiles[0].vms[0].time > 0);
        assert_eq!(
            bomb.projectiles[0].vms[1].time, 0,
            "BombReimuBCalc executes only projectiles[i].vms[0]"
        );
    }

    #[test]
    fn reimu_a_nonfocus_spawns_twelve_orb_slots_like_cpp() {
        let (mut player, mut state) = test_player(ShotType::ReimuA);
        let mut bomb =
            ActiveBombState::start(ShotType::ReimuA, false, 0, 0, Difficulty::Normal, 192.0);
        while bomb.timer < 79 {
            assert!(bomb.calc(&mut player, &mut state, None));
        }
        // C++ loops 8..80 with %6 == 0 -> timers 12..78 produce 12
        // iterations (indices 0..=11); only the first 8 slots are
        // updated/drawn by the follow-up loop.
        assert_eq!(bomb.projectiles[11].state, 1);
    }

    #[test]
    fn marisa_a_focus_updates_only_eight_history_slots() {
        let (mut player, mut state) = test_player(ShotType::MarisaA);
        let mut bomb =
            ActiveBombState::start(ShotType::MarisaA, true, 0, 0, Difficulty::Normal, 192.0);
        while bomb.timer < 7 {
            assert!(bomb.calc(&mut player, &mut state, None));
        }
        let p = &bomb.projectiles[1];
        assert_eq!(p.state, 1);
        assert_ne!(p.pos_history[0], [0.0, 0.0]);
        assert_ne!(p.pos_history[7], [0.0, 0.0]);
        assert_eq!(
            p.pos_history[8], [0.0, 0.0],
            "BombMarisaACalcFocus only copies/shifts posHistory[0..8]"
        );
    }

    #[test]
    fn active_bomb_state_expires_at_spec_duration() {
        let mut bomb = ActiveBombState::start(ShotType::ReimuA, false, 0, 0, Difficulty::Normal, 192.0);
        for _ in 0..139 {
            assert!(bomb.tick());
        }
        assert!(!bomb.tick());
        assert!(!bomb.active);
    }
}
