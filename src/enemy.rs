//! `Cirno-Labs/th07/src/enemy.cpp` / `enemy.h` plus the shared combat engine:
//! complete `.ecl` timeline & subroutine VM (jumps, conditionals, math/RNG,
//! call stack, callbacks, spellcards, lasers), real `stg{N}enm.anm`
//! enemy/boss sprites, `etama.anm` bullet/item sprites, grazing, and
//! Supernatural Border / bomb bullet cancellation.

use crate::enemyscript::EclFile;
use crate::spriteengine::{global_anm, AnmManager, AnmVm};
use crate::unsorted::Rng;
use crate::gamemanager::{GameState, Item, ItemKind, ItemState};
use crate::player::{BorderState, Player};
use crate::sound::{global_sound, sfx};
use crate::ascii::PopupRequest;
use crate::gui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};

/// `MAX_BULLETS` from `BulletManager.cpp`: the original stops spawning once
/// its bullet array is full. The port keeps the same ceiling so a runaway
/// script cannot grow the bullet vector without bound.
const MAX_BULLETS: usize = 0x400;

/// `MAX_ITEMS` (`ItemManager.hpp:64`): fixed ring-pool size.
const MAX_ITEMS: usize = 0x44c;

/// Inserts an item into the fixed `ItemManager::items` ring pool using
/// `SpawnItem`'s next-fit `nextIndex` scan and keeps the vector ordered by
/// pool slot so `ItemManager::OnUpdate` visits items in `items[0..0x44c]`
/// order.
fn alloc_item_slot(items: &mut Vec<Item>, cursor: &mut usize, mut item: Item) -> Option<usize> {
    let mut occupied = [false; MAX_ITEMS];
    for it in items.iter() {
        if it.active && (it.slot as usize) < MAX_ITEMS {
            occupied[it.slot as usize] = true;
        }
    }
    let mut slot = *cursor % MAX_ITEMS;
    let mut scanned = 0usize;
    while occupied[slot] && scanned < MAX_ITEMS {
        slot = (slot + 1) % MAX_ITEMS;
        scanned += 1;
    }
    if scanned >= MAX_ITEMS {
        return None;
    }
    item.slot = slot as u16;
    *cursor = (slot + 1) % MAX_ITEMS;
    let pos = items.partition_point(|it| it.slot < item.slot);
    items.insert(pos, item);
    Some(pos)
}

/// Official `g_SpellcardScore[141]` (`EnemyManager.cpp:15-37`).
pub const SPELLCARD_SCORES: [u32; 141] = [
    2000000, 2000000, 2200000, 2200000, 2400000, 2400000, 2400000, 2400000, 2400000, 2400000, 2600000, 2600000,
    2600000, 2600000, 2600000, 2600000, 2600000, 2600000, 2600000, 2600000, 2600000, 2600000, 2600000, 2600000,
    2600000, 2600000, 3000000, 3000000, 3000000, 3000000, 3000000, 3000000, 3000000, 3000000, 3000000, 3000000,
    3000000, 3000000, 3000000, 3000000, 3000000, 3000000, 3000000, 3000000, 3500000, 3500000, 3500000, 3500000,
    3500000, 3500000, 3500000, 3500000, 3500000, 3500000, 3500000, 3500000, 3500000, 3500000, 3500000, 3500000,
    3500000, 3500000, 3500000, 3500000, 3500000, 3500000, 3500000, 3500000, 4000000, 4000000, 4000000, 4000000,
    4000000, 4000000, 4000000, 4000000, 4000000, 4000000, 4000000, 4000000, 4000000, 4000000, 4000000, 4000000,
    4000000, 4000000, 4000000, 4000000, 5000000, 5000000, 5000000, 5000000, 5000000, 5000000, 5000000, 5000000,
    5000000, 5000000, 5000000, 5000000, 5000000, 5000000, 5000000, 5000000, 5000000, 5000000, 5000000, 5000000,
    5000000, 5000000, 5000000, 5000000, 3000000, 3000000, 3000000, 3000000, 6000000, 6000000, 7000000, 7000000,
    7000000, 7000000, 7000000, 7000000, 7000000, 7000000, 4000000, 7000000, 7000000, 7000000, 8000000, 8000000,
    8000000, 8000000, 8000000, 8000000, 8000000, 8000000, 4000000, 8000000, 4000000,
];

/// `EclInterp` from `EclManager.hpp`: a value interpolation targeting one ECL
/// variable (`ECL_INIT_INTERP`, 27).
#[derive(Clone, Copy, Debug, Default)]
pub struct EclInterp {
    pub active: bool,
    pub timer: i32,
    pub timer_sub: f32,
    pub duration: i32,
    /// Target ECL variable id (`args[7]` in the original).
    pub target: i32,
    /// `0..=6` = `MathLerp`, `7` = `MathCubicInterp`.
    pub fn_idx: i32,
    /// `ANM_EASE_*` mode applied to `t`.
    pub ease: i32,
    pub p0: f32,
    pub p1: f32,
    pub m0: f32,
    pub m1: f32,
}

/// `EclContextArgs` local-variable banks (`EclManager.hpp`). The `int3` /
/// `float3` banks are this context's copy of `g_GlobalEclVars`, refreshed on
/// `ECL_SUB_CALL` and restored with the saved context on `ECL_SUB_RET`.
#[derive(Clone, Copy, Debug, Default)]
pub struct EclArgsSnapshot {
    pub vars_i: [i32; 8],
    pub vars_f: [f32; 8],
    pub vars_f2: [f32; 2],
    pub vars_i3: [i32; 4],
    pub vars_f3: [f32; 4],
}

/// Saved `EnemyEclContext` for `ECL_SUB_CALL` / interrupts. The original
/// stores the complete context (instruction pointer, time, locals, wait timer,
/// interps), so callee writes to local variables must not leak back to the
/// caller when it returns.
#[derive(Clone, Copy, Debug)]
pub struct EclCallFrame {
    pub sub_id: usize,
    pub pc: usize,
    pub time: i32,
    pub time_sub: f32,
    pub wait_timer: i32,
    pub wait_timer_sub: f32,
    pub args: EclArgsSnapshot,
    pub interps: [EclInterp; 8],
    pub persistent_ex: Option<(u8, [i32; 8])>,
    pub laser_not_in_use: bool,
    pub is_periodic_sub: bool,
}

use crate::bullet::{
    BULLET_SPRITE_OFFSET_16PX, BulletCmdState, BulletCommand, BulletProps, BulletSpawnState,
    EnemyBullet, EnemyLaser, LaserOp, LaserProps, LaserState, bullet_despawn_duration,
    bullet_script_ids, bullet_spawn_duration, bullet_type_layout, laser_beam_sprite, bullet_height_px, bullet_graze_radius, apply_laser_ops,
    run_bullet_commands, update_bullet_commands_local, make_bullet_effect_vm, enter_bullet_despawn,
    emit_bullet_props_at_capped, emit_bullet_props_at_capped_local,
};
#[cfg(test)]
use crate::bullet::update_bullet_commands;
use crate::screeneffect::{ScreenEffect, ScreenEffectType};

/// Exact port of `IsPointInRotatedRect` (`EnemyEclInstr.cpp`, `0x004185d0`).
#[must_use]
fn is_point_in_rotated_rect(
    point: [f32; 2],
    center: [f32; 2],
    size: [f32; 2],
    pivot: [f32; 2],
    sine: f32,
    cosine: f32,
) -> bool {
    let dx = point[0] - pivot[0];
    let dy = point[1] - pivot[1];
    let rot_x = dx * cosine + dy * sine;
    let rot_y = dy * cosine - dx * sine;
    let px = rot_x + pivot[0];
    let py = rot_y + pivot[1];
    let min_x = center[0] - size[0] * 0.5;
    let min_y = center[1] - size[1] * 0.5;
    let max_x = center[0] + size[0] * 0.5;
    let max_y = center[1] + size[1] * 0.5;
    !(px > max_x || px < min_x || py > max_y || py < min_y)
}

/// `g_GlobalEclVars`: the four int and four float variables every enemy in a
/// stage shares (`ECL_VAR_GLOBAL_INT_1..4` / `..._FLOAT_1..4`), plus the
/// stage-wide `g_EnemyManager.spellcardInfo.isActive` flag.
#[derive(Clone, Copy, Debug, Default)]
pub struct EclGlobals {
    pub ints: [i32; 4],
    pub floats: [f32; 4],
    /// `spellcardInfo.isActive != 0`.
    pub spellcard_active: bool,
    /// `spellcardInfo.isActive == 2` (failed via timer callback).
    pub spellcard_failed: bool,
    /// `spellcardInfo.isCapturing`.
    pub spellcard_capturing: bool,
    /// `spellcardInfo.captureScore` (drained over the spellcard timer).
    pub spellcard_capture_score: i32,
    /// `spellcardInfo.scoreDrainRate`.
    pub spellcard_score_drain_rate: i32,
    /// `spellcardInfo.spellcardIdx`.
    pub spellcard_idx: usize,
    /// `spellcardInfo.usedBomb`: set when a bomb starts during a spellcard.
    pub spellcard_used_bomb: bool,
    /// `g_EnemyManager.timer` while a spellcard is being captured.
    pub spellcard_timer: i32,
    pub spellcard_timer_sub: f32,
    /// `g_EnemyManager.spellcardInfo.grazeBonusScore` (`Player::ScoreGraze`).
    pub graze_bonus_score: i32,
}

/// Shared, interior-mutable handle to [`EclGlobals`]. Every enemy of a stage
/// holds a clone, so `ECL_SET_INT_VAR` on one enemy is visible to the rest.
pub type EclGlobalsHandle = std::sync::Arc<std::sync::Mutex<EclGlobals>>;

/// Snapshot of the ECL-visible state of one enemy. `ECL_GET_BOSS_INT` (43) and
/// `ECL_GET_BOSS_FLOAT` (44) read a variable out of *another* enemy
/// (`g_EnemyManager.bosses[idx]`), which the per-enemy VM cannot borrow while it
/// is mutating the current one, so the combat update snapshots every boss once
/// per frame into these views.
#[derive(Clone, Copy, Debug, Default)]
struct EclVarsView {
    vars_i: [i32; 8],
    vars_f: [f32; 8],
    vars_f2: [f32; 2],
    vars_i3: [i32; 4],
    vars_f3: [f32; 4],
    local_x: f32,
    local_y: f32,
    z: f32,
    angle: f32,
    angular_vel: f32,
    speed: f32,
    accel: f32,
    orbit_radius: f32,
    orbit_angle: f32,
    orbit_angle_vel: f32,
    timer: i32,
    hp: i32,
    boss_id: i32,
    item_drop: i32,
    score_value: u64,
    last_damage: f32,
    delta_pos: [f32; 3],
    local_move_interp_start_pos: [f32; 3],
    move_interp: [f32; 3],
    life_cb_thresholds: [i32; 4],
    globals_i: [i32; 4],
    globals_f: [f32; 4],
}

impl EclVarsView {
    fn of(e: &Enemy) -> Self {
        let (globals_i, globals_f) = e
            .ecl_globals
            .lock()
            .map_or(([0; 4], [0.0; 4]), |g| (g.ints, g.floats));
        Self {
            vars_i: e.vars_i,
            vars_f: e.vars_f,
            vars_f2: e.vars_f2,
            vars_i3: e.vars_i3,
            vars_f3: e.vars_f3,
            local_x: e.local_x,
            local_y: e.local_y,
            z: e.z,
            angle: e.angle,
            angular_vel: e.angular_vel,
            speed: e.speed,
            accel: e.accel,
            orbit_radius: e.orbit_radius,
            orbit_angle: e.orbit_angle,
            orbit_angle_vel: e.orbit_angle_vel,
            timer: e.timer,
            hp: e.hp,
            boss_id: e.boss_id,
            item_drop: e.item_drop,
            score_value: e.score_value,
            last_damage: e.last_damage,
            delta_pos: e.delta_pos,
            local_move_interp_start_pos: e.local_move_interp_start_pos,
            move_interp: e.move_interp,
            life_cb_thresholds: e.life_cb_thresholds,
            globals_i,
            globals_f,
        }
    }

    /// `EclManager::GetVarValue` for the snapshotted enemy.
    #[allow(clippy::too_many_arguments)]
    fn int_var(
        &self,
        var_id: i32,
        state: &GameState,
        rng: &mut Rng,
        player_lx: f32,
        player_ly: f32,
        player_z: f32,
    ) -> i32 {
        match var_id {
            10000..=10003 => self.vars_i[(var_id - 10000) as usize],
            10012..=10015 => self.vars_i[(var_id - 10012 + 4) as usize],
            10029..=10032 => self.vars_i3[(var_id - 10029) as usize],
            10004..=10011 => self.vars_f[(var_id - 10004) as usize] as i32,
            10033..=10036 => self.vars_f3[(var_id - 10033) as usize] as i32,
            10072..=10073 => self.vars_f2[(var_id - 10072) as usize] as i32,
            10037..=10040 => self.globals_i[(var_id - 10037) as usize],
            10041..=10044 => self.globals_f[(var_id - 10041) as usize] as i32,
            10016 => state.difficulty as i32,
            10017 => state.rank,
            10018 => self.local_x as i32,
            10019 => self.local_y as i32,
            10020 => self.z as i32,
            10021 => player_lx as i32,
            10022 => player_ly as i32,
            10023 => player_z as i32,
            10024 => (player_ly - self.local_y).atan2(player_lx - self.local_x) as i32,
            10025 => self.timer,
            10026 => ((player_lx - self.local_x).powi(2) + (player_ly - self.local_y).powi(2)).sqrt() as i32,
            10027 => self.hp,
            10028 => state.shot_type as i32,
            10045 => self.angle as i32,
            10046 => self.angular_vel as i32,
            10047 => self.speed as i32,
            10048 => self.accel as i32,
            10049 => self.orbit_radius as i32,
            10050 => self.local_move_interp_start_pos[0] as i32,
            10051 => self.local_move_interp_start_pos[1] as i32,
            10052 => self.local_move_interp_start_pos[2] as i32,
            10053 => self.orbit_angle as i32,
            10054 => self.orbit_angle_vel as i32,
            10055 => rng.get_random_u32() as i32,
            10056 => {
                let range = self.vars_i3[0].max(0) as u32;
                rng.get_random_u32_in_range(range) as i32 + self.vars_i3[1]
            }
            10057 => self.move_interp[0] as i32,
            10058 => self.move_interp[1] as i32,
            10059 => self.move_interp[2] as i32,
            10061 => self.last_damage as i32,
            10062 => self.boss_id,
            10063 => self.delta_pos[0] as i32,
            10064 => self.delta_pos[1] as i32,
            10065 => self.delta_pos[2] as i32,
            10066 => self.life_cb_thresholds[0],
            10067 => self.life_cb_thresholds[1],
            10068 => self.life_cb_thresholds[2],
            10069 => self.life_cb_thresholds[3],
            10070 => self.item_drop,
            10071 => self.score_value as i32,
            other => other,
        }
    }

    /// `EclManager::GetFloatVarValue` for the snapshotted enemy.
    fn float_var(
        &self,
        var_id: i32,
        state: &GameState,
        player_lx: f32,
        player_ly: f32,
        player_z: f32,
        rng: &mut Rng,
    ) -> f32 {
        match var_id {
            10000..=10003 => self.vars_i[(var_id - 10000) as usize] as f32,
            10012..=10015 => self.vars_i[(var_id - 10012 + 4) as usize] as f32,
            10029..=10032 => self.vars_i3[(var_id - 10029) as usize] as f32,
            10004..=10011 => self.vars_f[(var_id - 10004) as usize],
            10033..=10036 => self.vars_f3[(var_id - 10033) as usize],
            10072..=10073 => self.vars_f2[(var_id - 10072) as usize],
            10037..=10040 => self.globals_i[(var_id - 10037) as usize] as f32,
            10041..=10044 => self.globals_f[(var_id - 10041) as usize],
            10016 => state.difficulty as i32 as f32,
            10017 => state.rank as f32,
            10018 => self.local_x,
            10019 => self.local_y,
            10020 => self.z,
            10021 => player_lx,
            10022 => player_ly,
            10023 => player_z,
            10024 => (player_ly - self.local_y).atan2(player_lx - self.local_x),
            10025 => self.timer as f32,
            10026 => ((player_lx - self.local_x).powi(2) + (player_ly - self.local_y).powi(2)).sqrt(),
            10027 => self.hp as f32,
            10028 => state.shot_type as i32 as f32,
            10045 => self.angle,
            10046 => self.angular_vel,
            10047 => self.speed,
            10048 => self.accel,
            10049 => self.orbit_radius,
            10050 => self.local_move_interp_start_pos[0],
            10051 => self.local_move_interp_start_pos[1],
            10052 => self.local_move_interp_start_pos[2],
            10053 => self.orbit_angle,
            10054 => self.orbit_angle_vel,
            10057 => self.move_interp[0],
            10058 => self.move_interp[1],
            10059 => self.move_interp[2],
            10063 => self.delta_pos[0],
            10064 => self.delta_pos[1],
            10065 => self.delta_pos[2],
            10066 => self.life_cb_thresholds[0] as f32,
            10067 => self.life_cb_thresholds[1] as f32,
            10068 => self.life_cb_thresholds[2] as f32,
            10069 => self.life_cb_thresholds[3] as f32,
            10055 => rng.get_random_f32(),
            10056 => {
                let range = self.vars_f3[0];
                rng.get_random_f32_in_range(range) + self.vars_f3[1]
            }
            10060 => rng.get_random_f32() * std::f32::consts::TAU - std::f32::consts::PI,
            10061 => self.last_damage,
            10062 => self.boss_id as f32,
            10070 => self.item_drop as f32,
            10071 => self.score_value as f32,
            other => other as f32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveMode {
    /// `ENEMY_MOVE_AXIS`: `vx`/`vy` are integrated directly.
    Axis,
    /// `ENEMY_MOVE_POLAR`: `angle`/`speed` with angular velocity + acceleration.
    Polar,
    /// `ENEMY_MOVE_ORBIT`: circular motion around `move_interp_start_pos`.
    Orbit,
    /// `ENEMY_MOVE_INTERP`: eased movement from `move_interp_start_pos`
    /// towards `start + move_interp` over `move_interp_timer` frames.
    Interp,
}

#[derive(Clone, Copy, Debug)]
/// `EnemyHistory`: one entry of `Enemy::enemyHistory[96]` used by trails.
pub struct EnemyHistory {
    pub pos: [f32; 3],
    pub velocity: [f32; 3],
    pub angle: f32,
}

impl EnemyHistory {
    pub const EMPTY: Self = Self {
        pos: [-999.0, 0.0, 0.0],
        velocity: [0.0; 3],
        angle: 0.0,
    };
}

/// `LerpAngle` (`enemy.cpp`): interpolates between two angles along the
/// shorter wrapped arc.
#[must_use]
pub fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let (diff, wrap, start) = if a < b {
        (b - a, a + std::f32::consts::TAU - b, a)
    } else {
        (a - b, b + std::f32::consts::TAU - a, b)
    };
    if diff < wrap {
        diff * t + start
    } else {
        wrap * t + start
    }
}

#[derive(Clone, Debug)]
pub struct Enemy {
    pub x: f32,
    pub y: f32,
    /// Playfield-local coordinates matching C++ `Enemy::pos` (`0..384`, `0..448`).
    pub(crate) local_x: f32,
    pub(crate) local_y: f32,
    /// `Enemy::pos.z` (playfield-local Z, matching C++ `pos.z`).
    pub z: f32,
    pub vx: f32,
    pub vy: f32,
    /// `Enemy::velocity.z`.
    pub vz: f32,
    pub speed: f32,
    pub angle: f32,
    pub angular_vel: f32,
    pub accel: f32,
    /// `Enemy::moveMode` from `EnemyManager.hpp`.
    pub move_mode: MoveMode,
    /// `ECL_MOVE_ORBIT` state.
    pub orbit_angle: f32,
    pub orbit_angle_vel: f32,
    pub orbit_radius: f32,
    pub orbit_radial_vel: f32,
    pub move_interp_start_pos: [f32; 3],
    pub(crate) local_move_interp_start_pos: [f32; 3],
    pub move_interp_timer: i32,
    pub move_interp_timer_sub: f32,
    pub move_interp_start_time: i32,
    /// `flags1.interpEasing` (`ANM_EASE_*`) for `ENEMY_MOVE_INTERP`.
    pub interp_easing: u8,
    /// `EnemyEclContext::interps` (`ECL_INIT_INTERP`, 27).
    pub interps: [EclInterp; 8],
    /// `ECL_SET_MOVEMENT_BOUNDS` / `ECL_DISABLE_MOVEMENT_BOUNDS`.
    pub has_move_bounds: bool,
    pub lower_move_limit: [f32; 2],
    pub upper_move_limit: [f32; 2],
    pub(crate) local_lower_move_limit: [f32; 2],
    pub(crate) local_upper_move_limit: [f32; 2],
    /// `Enemy::shootOffset` (`ECL_SET_SHOOT_OFFSET`, 78).
    pub shoot_offset: [f32; 3],
    /// `Enemy::disableBullets` (`ECL_DISABLE_BULLETS` / `ECL_ENABLE_BULLETS`).
    pub bullets_disabled: bool,
    /// `Enemy::bulletRankSpeed{Low,High}` (`ECL_SET_BULLET_RANK_PARAMS`, 131).
    pub bullet_rank_speed: [f32; 2],
    /// `Enemy::bulletRankAmount1{Low,High}` — extra bullets per rank step.
    pub bullet_rank_amount1: [i32; 2],
    /// `Enemy::bulletRankAmount2{Low,High}` — extra layers per rank step.
    pub bullet_rank_amount2: [i32; 2],
    /// `ECL_SET_SHOOT_INTERVAL`: re-fire `bullet_props` every N frames.
    pub shoot_interval: i32,
    pub shoot_timer: i32,
    pub shoot_timer_sub: f32,
    /// Last evaluated bullet pattern (`enemy->bulletProps`).
    pub bullet_props: Option<BulletProps>,
    /// `enemy->laserProps`: the persistent laser template.
    pub laser_props: LaserProps,
    /// `enemy->lasers[32]` as stable ids (`0` = empty).
    pub laser_ids: [u32; 32],
    pub laser_idx: usize,
    /// `Enemy::hitboxSize` (`ECL_SET_HITBOX_SIZE`, 101) — shot hitbox.
    pub hitbox: [f32; 3],
    /// `Enemy::grazeSize` (`ECL_SET_GRAZE_SIZE`, 153) — shot graze box.
    pub graze_box: [f32; 3],
    /// `flags.contactDamage` (opcode 102): touching the player's hitbox is a
    /// body contact (`Enemy::CheckPlayerContact`).
    pub contact_damage: bool,
    /// `flags.shootable` (opcode 116): can be shot, touched and killed.
    pub shootable: bool,
    /// `flags.hitByShots` (opcode 104): the player's shots and bombs hit it.
    pub hit_by_shots: bool,
    /// `flags.takesDamage` (opcode 103): shot damage comes off the life.
    pub takes_damage: bool,
    /// `flags.deathMode` (opcode 106).
    pub death_mode: i32,
    /// `flags.rotateSprite` (opcode 120): turns the main sprite (and trail
    /// ghosts) with the enemy's angle.
    pub rotate_sprite: bool,
    /// `deathEffect` / `deathEffect2` / `deathEffect3` (opcode 98).
    pub death_anm: [i32; 3],
    /// `flags.hidden` (opcode 132): the enemy is not drawn (including its
    /// trails, sub-sprites and following effects) and skips contact, shots
    /// and target selection.
    pub hidden: bool,
    /// `flags.hiddenByBomb` (`enemyscript.cpp:2158-2167`): Extra/Phantasm
    /// bosses hide their main sprite and skip contact/shots while a bomb is
    /// active during spellcards from `SPELLCARD_EX_BOSS_1` onward.
    pub invisible_on_bomb: bool,
    /// `Enemy::hiddenByBombDelay` (u16): one-frame linger before
    /// `hiddenByBomb` clears after the bomb ends.
    pub spellcard_delay_timer: u16,
    /// `flags.grazeable` (opcode 136): grazes the player every sixth frame
    /// instead of taking body contact; also moves the enemy to draw list 2.
    pub grazeable: bool,
    /// `flags.keepSpellCard` (opcode 135): the timeout callback keeps the
    /// spell card and bullets, as th06's.
    pub keep_spell_card: bool,
    /// `flags.staysOffscreen` (opcode 137): do not despawn once offscreen.
    pub stays_offscreen: bool,
    /// `Enemy::isInBounds`: set once the enemy has entered the playfield;
    /// OOB despawn only applies after that point.
    pub is_in_bounds: bool,
    /// `Enemy::freezeEclDuringBombs` (`ECL_FREEZE_ECL_DURING_BOMB`, 161).
    pub freeze_ecl_during_bombs: bool,
    /// `Enemy::noStackRet` (`ECL_SET_NO_STACK_RET`, 130): sub calls do not push
    /// a return frame (`EnemyManager.cpp` tail-call style).
    pub no_stack_ret: bool,
    /// `EnemyContext::laserNotInUse` (`ECL_TEST_LASER_NOT_IN_USE`, 88).
    pub laser_not_in_use: bool,
    /// `Enemy::periodicTimer` / `periodicCallbackSub` / `periodicCounter`
    /// (`ECL_SET_PERIODIC_CALLBACK`, 144).
    pub periodic_timer: i32,
    pub periodic_sub: Option<usize>,
    pub periodic_counter: i32,
    pub periodic_counter_sub: f32,
    /// `Enemy::savedEclContextArgs` (`ECL_SET_PERIODIC_CALLBACK`).
    pub saved_ecl_args: EclArgsSnapshot,
    /// `EnemyEclContext::isPeriodicSub`.
    pub is_periodic_sub: bool,
    /// `Enemy::effects[24]` / `effectsNum` / `effectDistance`: effect slots
    /// owned by this enemy (`ECL_SPAWN_EFFECT`, 100).
    pub effects: [Option<usize>; 24],
    pub effects_num: usize,
    pub effect_distance: f32,
    /// `Enemy::specialEffect` (the spell ring) and `customSpecialEffectPos`
    /// (`ECL_SET_SPECIAL_EFFECT_POS`, 149).
    pub special_effect: Option<usize>,
    pub custom_special_effect_pos: bool,
    /// `Enemy::trailFlags` / `trailCount` / `trailInterval` / `trailNodeStep`
    /// and the 96-entry position history (`ECL_SET_TRAIL`, 138).
    pub trail_flags: u8,
    pub trail_count: i16,
    pub trail_interval: i16,
    pub trail_node_step: i16,
    pub enemy_history: [EnemyHistory; 96],
    /// `currentContext.func` / `eclExInstr` (`ECL_SET_EX_INS`, 122): an EX
    /// instruction re-run every frame until cleared with a negative index.
    pub persistent_ex: Option<(u8, [i32; 8])>,
    /// Stable identity for deferred operations (EX instructions, `ECL_*BOSS*`).
    pub uid: u32,
    /// `Enemy::interrupts[32]` + `runInterrupt` (108/109).
    pub interrupts: [i32; 32],
    pub run_interrupt: i32,
    pub hp: i32,
    pub max_hp: i32,
    pub invuln_timer: i32,
    pub invuln_timer_sub: f32,
    pub item_drop: i32,
    pub score_value: u64,
    pub is_boss: bool,
    /// `Enemy::mirror` (`EnemyManager.cpp`): mirrors horizontal movement when true.
    pub mirror: bool,
    /// `Enemy::disableMovement` (`EnemyManager.cpp:672`): set by EX 0
    /// (`ExInsSetPosToBoss`) and never cleared until respawn.
    pub disable_movement: bool,
    pub name: &'static str,
    pub spellcard: Option<String>,
    pub timer: i32,
    pub timer_sub: f32,
    pub max_timer: i32,
    pub sub_id: Option<usize>,
    pub pc: usize,
    pub ecl_time: i32,
    pub ecl_time_sub: f32,
    /// `ECL_SET_WAIT_TIMER` (45): while non-zero the ECL context time is held.
    pub wait_timer: i32,
    pub wait_timer_sub: f32,
    pub call_stack: Vec<EclCallFrame>,
    /// `Enemy::lifeCallbackThreshold[4]` / `lifeCallbackSub[4]`
    /// (`ECL_SET_LIFE_CALLBACK_THRESHOLD` 112, `_SUB` 113, `_CALLBACK` 148).
    pub life_cb_thresholds: [i32; 4],
    pub life_cb_subs: [i32; 4],
    /// Set when a life marker fires: every non-boss enemy is wiped on the next
    /// update (`Enemy::HandleLifeCallback`).
    pub clear_minions: bool,
    /// `Enemy::lastDamage` (`ECL_VAR_LAST_DAMAGE`).
    pub last_damage: f32,
    /// `Enemy::damageTintTimer`: one-frame `primaryVm.useColor2` flash.
    pub damage_tint_timer: i32,
    /// `Enemy::primaryVm.useColor2` (draws `color2 = ff:80:c0`).
    pub use_color2: bool,
    /// `collisionOut` from this frame's `Player::CalcDamageToEnemy` calls
    /// (1 = hit by a bomb damage region), used as the item drop state.
    pub last_collision_out: i32,
    /// `Enemy::bossId` (`ECL_SET_BOSS` 99, `ECL_VAR_BOSS_ID`).
    pub boss_id: i32,
    /// `Enemy::prevPos` (`enemy.cpp:28-29`), stored in screen coordinates
    /// (initialized to playfield origin `[PLAYFIELD_X, PLAYFIELD_Y, 0.0]`).
    pub prev_pos: [f32; 3],
    pub(crate) local_prev_pos: [f32; 3],
    /// `Enemy::posDelta` (`ECL_VAR_DELTA_POS_*`, `enemy.cpp:28`).
    pub delta_pos: [f32; 3],
    /// `g_GlobalEclVars`, shared by every enemy of the stage.
    pub ecl_globals: EclGlobalsHandle,
    pub timer_cb_threshold: i32,
    pub timer_cb_sub: Option<usize>,
    pub death_cb_sub: Option<usize>,
    pub vars_i: [i32; 8],
    pub vars_f: [f32; 8],
    /// `ECL_VAR_LOCAL_FLOAT2_*` (10072/10073).
    pub vars_f2: [f32; 2],
    /// `ECL_VAR_LOCAL_INT3_*` / `ECL_VAR_LOCAL_FLOAT3_*` banks.
    pub vars_i3: [i32; 4],
    pub vars_f3: [f32; 4],
    /// `Enemy::moveInterp` (`ECL_VAR_MOVE_INTERP_TARGET_*`).
    pub move_interp: [f32; 3],
    pub vm: AnmVm,
    /// `Enemy::turnStill` / `turnStillFromLeft` / `turnStillFromRight` /
    /// `turnLeft` / `turnRight` / `spriteDirection` (opcode 96).
    pub turn_still: i32,
    pub turn_still_from_left: i32,
    pub turn_still_from_right: i32,
    pub turn_left: i32,
    pub turn_right: i32,
    pub sprite_direction: i32,
    /// `Enemy::vms[2]`: `ECL_SET_SUB_ANM` (97). `None` = `anmFileIdx < 0`.
    pub sub_vms: [Option<AnmVm>; 2],
    pub active: bool,
}

impl Enemy {
    /// `EnemyManager::OnUpdate` (`enemy.cpp:1046`): only active, non-hidden
    /// enemies are inserted into the draw list.
    fn in_draw_list(&self) -> bool {
        self.active && !self.hidden
    }

    #[inline]
    pub(crate) fn sync_local_from_screen(&mut self) {
        if (self.x - (PLAYFIELD_X + self.local_x)).abs() > 1e-3 {
            self.local_x = self.x - PLAYFIELD_X;
        }
        if (self.y - (PLAYFIELD_Y + self.local_y)).abs() > 1e-3 {
            self.local_y = self.y - PLAYFIELD_Y;
        }
        if (self.move_interp_start_pos[0] - (PLAYFIELD_X + self.local_move_interp_start_pos[0]))
            .abs()
            > 1e-3
        {
            self.local_move_interp_start_pos[0] = self.move_interp_start_pos[0] - PLAYFIELD_X;
        }
        if (self.move_interp_start_pos[1] - (PLAYFIELD_Y + self.local_move_interp_start_pos[1]))
            .abs()
            > 1e-3
        {
            self.local_move_interp_start_pos[1] = self.move_interp_start_pos[1] - PLAYFIELD_Y;
        }
        self.local_move_interp_start_pos[2] = self.move_interp_start_pos[2];
        if (self.lower_move_limit[0] - (PLAYFIELD_X + self.local_lower_move_limit[0])).abs() > 1e-3
        {
            self.local_lower_move_limit[0] = self.lower_move_limit[0] - PLAYFIELD_X;
        }
        if (self.lower_move_limit[1] - (PLAYFIELD_Y + self.local_lower_move_limit[1])).abs() > 1e-3
        {
            self.local_lower_move_limit[1] = self.lower_move_limit[1] - PLAYFIELD_Y;
        }
        if (self.upper_move_limit[0] - (PLAYFIELD_X + self.local_upper_move_limit[0])).abs() > 1e-3
        {
            self.local_upper_move_limit[0] = self.upper_move_limit[0] - PLAYFIELD_X;
        }
        if (self.upper_move_limit[1] - (PLAYFIELD_Y + self.local_upper_move_limit[1])).abs() > 1e-3
        {
            self.local_upper_move_limit[1] = self.upper_move_limit[1] - PLAYFIELD_Y;
        }
    }

    #[inline]
    pub(crate) fn set_local_xy(&mut self, lx: f32, ly: f32) {
        self.local_x = lx;
        self.local_y = ly;
        self.x = PLAYFIELD_X + lx;
        self.y = PLAYFIELD_Y + ly;
    }

    #[inline]
    pub(crate) fn set_local_interp_start(&mut self, lx: f32, ly: f32, z: f32) {
        self.local_move_interp_start_pos = [lx, ly, z];
        self.move_interp_start_pos = [PLAYFIELD_X + lx, PLAYFIELD_Y + ly, z];
    }

    #[inline]
    pub(crate) fn set_local_move_limits(&mut self, low: [f32; 2], high: [f32; 2]) {
        self.local_lower_move_limit = low;
        self.local_upper_move_limit = high;
        self.lower_move_limit = [PLAYFIELD_X + low[0], PLAYFIELD_Y + low[1]];
        self.upper_move_limit = [PLAYFIELD_X + high[0], PLAYFIELD_Y + high[1]];
    }

    /// `Enemy::ClampPos` (`enemy.cpp`): clamps to movement bounds when armed.
    pub fn clamp_position(&mut self) {
        self.sync_local_from_screen();
        if !self.has_move_bounds {
            return;
        }
        let lx = self
            .local_x
            .clamp(self.local_lower_move_limit[0], self.local_upper_move_limit[0]);
        let ly = self
            .local_y
            .clamp(self.local_lower_move_limit[1], self.local_upper_move_limit[1]);
        self.set_local_xy(lx, ly);
    }
}

pub struct CombatWorld {
    pub stage_num: i32,
    pub enm_anm: String,
    pub ecl: Option<EclFile>,
    pub timeline_idx: usize,
    pub timeline_time: i32,
    /// Per-timeline instruction cursors and timers (`EnemyManager.cpp:640-647`).
    pub timeline_indices: Vec<usize>,
    pub timeline_times: Vec<i32>,
    pub timeline_time_subs: Vec<f32>,
    /// `EnemyManager::frameTimer` (`enemy.h:461`): ticked once per
    /// `EnemyManager::OnUpdate` (`enemy.cpp:1056`) regardless of boss presence
    /// or dialogue, driving periodic rank increases (`enemy.cpp:617`).
    /// Initialised to `(0, 0, 0.0)` by `memset` in `EnemyManager::Initialize`.
    pub frame_timer: i32,
    pub frame_timer_prev: i32,
    pub frame_timer_sub: f32,
    pub pending_msg: Option<i32>,
    pub enemies: Vec<Enemy>,
    /// Active bullets kept in ascending fixed-pool slot order.
    pub bullets: Vec<EnemyBullet>,
    /// `BulletManager::bulletsStart` cursor for next-fit slot allocation.
    pub bullet_cursor: usize,
    /// Persistent `Bullet::outOfBoundsFrames` per fixed `bullets[0..0x400]`
    /// pool slot (`bullet.cpp:875-895, 1375`): `FreeBullet` and `SpawnBullet`
    /// leave `outOfBoundsFrames` untouched, so a slot previously vacated by an
    /// OOB `0xdc0` bullet retains its counter until zeroed by an in-bounds
    /// frame or a `memset`-based clear (`Reset` / `ClearAll` /
    /// `ConvertBulletsToItems`).
    pub bullet_slot_oob_frames: [i32; MAX_BULLETS],
    /// `BulletManager::bulletCount` from the most recent bullet update tick
    /// (`bullet.cpp:554, 814`): `FirePattern` exits early when `>= 0x400`.
    pub prev_bullet_count: usize,
    pub lasers: Vec<EnemyLaser>,
    /// Active items kept in ascending fixed-pool slot order.
    pub items: Vec<Item>,
    /// `ItemManager::nextIndex` cursor for next-fit slot allocation.
    pub item_cursor: usize,
    pub rng: Rng,
    /// `EnemyManager::randomItemSpawnIdx` / `randomItemTableIdx`: sequence for
    /// `itemDrop == -1` (-1 = random) drops (`EnemyManager.cpp:1383-1384`).
    pub random_item_spawn_idx: u16,
    pub random_item_table_idx: u16,
    /// `g_GlobalEclVars`: shared with every enemy of the stage.
    pub ecl_globals: EclGlobalsHandle,
    /// `g_Supervisor.effectiveFramerateMultiplier` (modified by Youmu's EX 10/11).
    pub effective_framerate_multiplier: f32,
    /// `BulletManager::screenClearTime`: newly spawned bullets/lasers are
    /// suppressed for 10 frames after a screen clear.
    pub screen_clear_time: i32,
    /// `BulletManager::itemType` (starts as PointBullet; stages 6/7/8 switch
    /// it to Star on dialogue start, `Gui.cpp:797-808`).
    pub bullet_item_type: ItemKind,
    /// Active playfield pulse overlays (`SCREEN_EFFECT_PULSE`).
    pub screen_pulses: Vec<ScreenEffect>,
    /// Active screen shake effects (`SCREEN_EFFECT_SHAKE`).
    pub screen_shakes: Vec<ScreenEffect>,
    /// Current per-frame screen shake pixel offset `[x, y]`.
    pub shake_offset: [f32; 2],
    pub boss_spawned: bool,
    /// `g_Gui.SetSpellcardSecondsRemaining((timerCallbackThreshold - timer) /
    /// 60)` for boss 0 (`EnemyManager.cpp:440-444`), updated before a timer
    /// callback fires. `None` on frames where boss 0 has no timer threshold.
    pub spellcard_seconds_remaining: Option<i32>,
    pub stage_cleared: bool,
    pub clear_timer: i32,
    /// Deferred `AsciiManager::CreatePopup1`/`CreatePopup2` calls produced by
    /// item collection, bullet despawning and enemy clearing this frame.
    pub pending_popups: Vec<PopupRequest>,
    /// Deferred `Gui::ShowBonusScore(score)`.
    pub pending_gui_bonus_score: Option<i32>,
    /// Deferred `Gui::ShowSpellcardBonus(score)`.
    pub pending_gui_spellcard_bonus: Option<i32>,
    /// Deferred `AsciiManager::SetBossMarkerInterrupt(idx, interrupt)`.
    pub pending_boss_marker_interrupt: Option<(i32, i32)>,
    /// Deferred `EclManager::BeginSpellcard` CATK attempt:
    /// `(idx, portrait sprite, display name, raw Shift-JIS bytes)`.
    pub pending_spellcard_begin: Option<(usize, i32, String, Vec<u8>)>,
    /// Deferred `EclManager::EndSpellcard` CATK capture: `(idx, bonus score)`.
    pub pending_spellcard_capture: Option<(usize, i32)>,
    /// Deferred `Gui::EndEnemySpellcard()` request.
    pub pending_end_spellcard_banner: bool,
    /// Deferred `Gui::SetBossHealth` segment updates for the HUD.
    pub pending_boss_health_ops: Vec<BossHealthOp>,
}

/// Deferred `Gui` boss-bar segment event produced by `ECL_SET_BOSS_HEALTH`
/// (139) and the boss-id-0 reset in `ECL_SET_LIFE` (110).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BossHealthOp {
    /// `ECL_SET_LIFE` on boss 0 clears `bossHealth`/`bossHealthEased[0..8]`.
    ClearSegments,
    /// `Gui::SetBossHealth(idx, eased, health)` plus `bossColor[idx]`.
    Set {
        idx: usize,
        eased: f32,
        health: f32,
        color: u32,
    },
}

/// `EnemyManager::SpawnEnemy` / `SpawnEnemyEx` request: sub id, screen
/// position, explicit life/score, item drop, mirror flags, and the parent
/// context's `eclContextArgs` copy (op92/93 only).
#[derive(Clone, Debug)]
struct PendingEnemySpawn {
    sub_id: usize,
    x: f32,
    y: f32,
    z: f32,
    life: Option<i32>,
    item_drop: i32,
    score: Option<u64>,
    mirror: bool,
    mirror_after_core: bool,
    /// `SpawnEnemyEx` re-applies an explicit `life` after the synchronous
    /// initial ECL core; timeline `SpawnEnemy` keeps a t0 `ECL_SET_LIFE`.
    reapply_life: bool,
    args: Option<EclArgsSnapshot>,
}

#[derive(Clone, Debug, Default)]
struct SpellcardEndInfo {
    failed: bool,
    capturing: bool,
    capture_score: i32,
    graze_bonus_score: i32,
    spellcard_idx: usize,
    name: String,
    enemies_cleared: bool,
    enemy_bonus: i32,
}

struct EclStepOutputs {
    spellcard_seconds_remaining: Option<i32>,
    spellcard_begin: Option<(usize, i32, String, Vec<u8>)>,
    spellcard_end: Option<SpellcardEndInfo>,
    boss_present: Option<bool>,
    boss_marker_interrupt: Option<(i32, i32)>,
    new_bullets: Vec<EnemyBullet>,
    laser_ops: Vec<LaserOp>,
    new_items: Vec<Item>,
    new_enemies: Vec<PendingEnemySpawn>,
    clear_bullets: Option<bool>, // Some(true) = spawn items, Some(false) = no items
    /// `RemoveAllBullets(10)` (timeout callback) also clears `flags & 4` lasers.
    clear_all_lasers: bool,
    remove_non_boss_enemies: bool,
    /// `ECL_END_SPELLCARD` (91): release every boss's special ring effect.
    clear_special_effects: bool,
    /// `ECL_REMOVE_BULLETS_RADIUS` (143): `(x, y, radius)` circles whose bullets
    /// turn into auto-collected point items (`BulletManager::RemoveBulletsInRadius`).
    remove_bullet_radius: Vec<(f32, f32, f32)>,
    /// `ECL_SET_BOSS_RUN_INTERRUPT` (145): `(boss_id, runInterrupt)` requests
    /// aimed at another enemy's VM.
    boss_run_interrupts: Vec<(i32, i32)>,
    /// `ECL_RUN_EX_INS` (121) / `ECL_SET_EX_INS` (122): deferred EX instruction
    /// calls `(enemy_id, table_index, args)`.
    ex_requests: Vec<(u32, u8, [i32; 8])>,
    /// `ECL_SET_BOSS_HEALTH` (139) / boss-0 `ECL_SET_LIFE` (110) GUI updates.
    boss_health_ops: Vec<BossHealthOp>,
    /// `ECL_ADD_CHERRY_PLUS` (160) crossed 50,000 Cherry+ (C++
    /// `AddCherryPlus` calls `g_Player.ActivateBorder()` immediately).
    border_activate: bool,
    /// Remaining free slots in the 1024-bullet pool for `FirePattern` ->
    /// `SpawnBullet` budget enforcement before consuming `g_Rng`.
    bullet_budget: usize,
    /// Mirrors `g_BulletManager.bulletCount >= 0x400` in `FirePattern`.
    bullet_pool_blocked: bool,
}

impl Default for EclStepOutputs {
    fn default() -> Self {
        Self {
            spellcard_seconds_remaining: None,
            spellcard_begin: None,
            spellcard_end: None,
            boss_present: None,
            boss_marker_interrupt: None,
            new_bullets: Vec::new(),
            laser_ops: Vec::new(),
            new_items: Vec::new(),
            new_enemies: Vec::new(),
            clear_bullets: None,
            clear_all_lasers: false,
            remove_non_boss_enemies: false,
            clear_special_effects: false,
            remove_bullet_radius: Vec::new(),
            boss_run_interrupts: Vec::new(),
            ex_requests: Vec::new(),
            boss_health_ops: Vec::new(),
            border_activate: false,
            bullet_budget: MAX_BULLETS,
            bullet_pool_blocked: false,
        }
    }
}

/// Monotonic id source for `Enemy`, so deferred EX instruction calls can
/// address an enemy after the vector is compacted.
static NEXT_ENEMY_UID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// Monotonic id source for `EnemyLaser`, so deferred ECL laser operations can
/// address a laser even after the vector is compacted.
static NEXT_LASER_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// Shortest squared distance from point `(px, py)` to segment `(x0, y0)-(x1, y1)`.
#[cfg(test)]
fn point_to_segment_dist_sq(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 0.0001 {
        return (px - x0) * (px - x0) + (py - y0) * (py - y0);
    }
    let t = (((px - x0) * dx + (py - y0) * dy) / len_sq).clamp(0.0, 1.0);
    let cx = x0 + dx * t;
    let cy = y0 + dy * t;
    (px - cx) * (px - cx) + (py - cy) * (py - cy)
}

/// `ItemManager::DespawnAllItems` over a local item pool: power/big-power
/// items become cherries (returning effect-0 positions in playfield-local
/// coordinates).
fn despawn_pool_items(
    pool: &mut [Item],
    skip_item_idx: usize,
    rng: &mut Rng,
    fx_ctx: &crate::effect::EffectCtx,
    mgr: Option<&AnmManager>,
) {
    for (i, item) in pool.iter_mut().enumerate() {
        if !item.active || i == skip_item_idx {
            continue;
        }
        if matches!(item.kind, ItemKind::Power | ItemKind::BigPower) {
            if item.vy > -0.5 {
                item.vx = 0.0;
                item.vy = -0.5;
            }
            if let Ok(mut fx) = crate::effect::global_effects().lock() {
                fx.spawn_effect(
                    0,
                    [item.x - PLAYFIELD_X, item.y - PLAYFIELD_Y, 0.0],
                    1,
                    0xffff_ffff,
                    rng,
                    fx_ctx,
                    mgr,
                );
            }
            item.kind = ItemKind::Cherry;
            // `ItemManager::ConvertPowerItems` (`item.cpp:540-550`):
            // switch itemType to Cherry and execute item script 0x2cb
            // immediately.
            let old_color = item.sprite.color;
            item.sprite = AnmVm::with_script(
                "etama.anm",
                crate::gamemanager::ITEM_ETAMA_SCRIPT_BASE + ItemKind::Cherry.id() as u32,
            );
            item.sprite.z_write_disable = true;
            item.sprite.color = old_color;
            if let Some(m) = mgr {
                item.sprite.tick_with_rng(m, rng);
                item.sprite_started = true;
            }
        }
    }
}

/// `EnemyManager.cpp:1042-1061`: per-frame hit flash timer and damage sound.
/// The C++ `if/else if` means hits on consecutive frames only retrigger the
/// flash and `SOUND_ENEMY_DAMAGED` every other frame while the 1-frame timer
/// clears.
fn apply_enemy_damage_feedback(e: &mut Enemy, played_damage_sound: bool) {
    if e.damage_tint_timer != 0 {
        e.damage_tint_timer -= 1;
        e.use_color2 = false;
    } else if played_damage_sound {
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(sfx::ENEMY_DAMAGED);
        }
        e.use_color2 = true;
        e.damage_tint_timer = 1;
    } else {
        e.use_color2 = false;
    }
}

/// `EnemyManager.cpp:1042-1061` / `AnmManager::DrawInner`: hit flash replaces
/// the RGB channels with `ff:80:c0` while preserving the current alpha.
fn enemy_color2(e: &Enemy, color: u32) -> u32 {
    if e.use_color2 {
        (color & 0xff00_0000) | 0x00ff_80c0
    } else {
        color
    }
}

/// `EnemyManager::ActualOnDraw` primary VM state:
/// `primaryVm.pos = enemy->pos + primaryVm.offset`, rotation driven by
/// `flags.rotateSprite` or the VM script, color with `useColor2` override.
fn enemy_primary_draw_state(e: &Enemy) -> (f32, f32, f32, [f32; 2], u32) {
    let rot = if e.rotate_sprite {
        e.angle
    } else {
        e.vm.rotation[2]
    };
    (
        e.x + e.vm.offset[0],
        e.y + e.vm.offset[1],
        rot,
        e.vm.scale,
        enemy_color2(e, e.vm.color),
    )
}

/// `EnemyManager::ActualOnDraw` sub-VM state (`vms[0]`/`vms[1]`): only
/// `AnmVm.autoRotate` substitutes `+enemy->angle` / `-enemy->angle`;
/// otherwise the VM's own rotation.z is kept.
fn enemy_sub_vm_draw_state(
    e: &Enemy,
    slot: usize,
    vm: &AnmVm,
) -> (f32, f32, f32, [f32; 2], u32) {
    let rot = if vm.auto_rotate != 0 {
        if slot == 0 { e.angle } else { -e.angle }
    } else {
        vm.rotation[2]
    };
    (
        e.x + vm.offset[0],
        e.y + vm.offset[1],
        rot,
        vm.scale,
        vm.color,
    )
}

/// `EnemyManager::ActualOnDraw` trail ghost scale (`trailFlags & 2` taper) and
/// alpha fade (`trailFlags & 4`).
fn enemy_trail_ghost_transform(
    e: &Enemy,
    node: usize,
    count: usize,
) -> ([f32; 2], u32) {
    let j = node as f32;
    let count_f = count.max(1) as f32;
    let scale_x = if e.trail_flags & 2 != 0 {
        e.vm.scale[0] - j * e.vm.scale[0] / count_f
    } else {
        e.vm.scale[0]
    };
    let base_color = e.vm.color;
    let color = if e.trail_flags & 4 != 0 {
        let base_alpha = (base_color >> 24) & 0xff;
        let alpha = base_alpha.saturating_sub((base_alpha * node as u32) / count.max(1) as u32);
        (base_color & 0x00ff_ffff) | (alpha << 24)
    } else {
        base_color
    };
    ([scale_x, e.vm.scale[1]], enemy_color2(e, color))
}

/// Ribbon trail vertex color (`EnemyManager.cpp:1313-1320`): uses
/// `primaryVm.color` directly (not color2) and fades alpha for `flags & 4`.
fn enemy_trail_ribbon_color(base_color: u32, fade: bool, node: usize, count: usize) -> u32 {
    if fade {
        let base_alpha = (base_color >> 24) & 0xff;
        let alpha = base_alpha.saturating_sub((base_alpha * node as u32) / count.max(1) as u32);
        (base_color & 0x00ff_ffff) | (alpha << 24)
    } else {
        base_color
    }
}

impl CombatWorld {
    pub fn new(stage: i32) -> Self {
        let ecl_name = format!("ecldata{stage}.ecl");
        let enm_anm = format!("stg{stage}enm.anm");
        if let Ok(mut anm) = global_anm().lock() {
            let _ = anm.load_anm(&enm_anm);
            let _ = anm.load_anm("etama.anm");
        }
        let ecl = crate::assets::read_game_file(&ecl_name)
            .ok()
            .and_then(|b| EclFile::parse(&b).ok());
        let tl_count = ecl.as_ref().map_or(0, |e| e.timelines.len());
        let mut rng = Rng::new((stage as u16).wrapping_mul(0x1337).wrapping_add(7));
        let random_item_spawn_idx = rng.get_random_u16_in_range(3);
        let random_item_table_idx = rng.get_random_u16_in_range(8);
        crate::timer::set_game_speed(1.0);
        Self {
            stage_num: stage,
            enm_anm,
            ecl,
            timeline_idx: 0,
            timeline_time: 0,
            timeline_indices: vec![0; tl_count],
            timeline_times: vec![0; tl_count],
            timeline_time_subs: vec![0.0; tl_count],
            frame_timer: 0,
            frame_timer_prev: 0,
            frame_timer_sub: 0.0,
            pending_msg: None,
            enemies: Vec::with_capacity(64),
            bullets: Vec::with_capacity(1024),
            bullet_cursor: 0,
            bullet_slot_oob_frames: [0; MAX_BULLETS],
            prev_bullet_count: 0,
            lasers: Vec::with_capacity(32),
            items: Vec::with_capacity(256),
            item_cursor: 0,
            rng,
            random_item_spawn_idx,
            random_item_table_idx,
            ecl_globals: std::sync::Arc::default(),
            effective_framerate_multiplier: 1.0,
            screen_clear_time: 0,
            bullet_item_type: ItemKind::PointBullet,
            screen_pulses: Vec::new(),
            screen_shakes: Vec::new(),
            shake_offset: [0.0, 0.0],
            boss_spawned: false,
            spellcard_seconds_remaining: None,
            stage_cleared: false,
            clear_timer: 0,
            pending_popups: Vec::new(),
            pending_gui_bonus_score: None,
            pending_gui_spellcard_bonus: None,
            pending_boss_marker_interrupt: None,
            pending_spellcard_begin: None,
            pending_spellcard_capture: None,
            pending_end_spellcard_banner: false,
            pending_boss_health_ops: Vec::new(),
        }
    }

    /// Inserts freshly spawned bullets into the fixed 0x400-slot pool using
    /// `BulletManager::SpawnSingleBullet`'s `bulletsStart` next-fit scan, then
    /// keeps the vector ordered by pool slot so EX instructions and the bullet
    /// update loop visit bullets in `bullets[0..0x400]` order.
    fn insert_spawned_bullets(&mut self, spawned: Vec<EnemyBullet>) {
        if spawned.is_empty() {
            return;
        }
        let mut occupied = [false; MAX_BULLETS];
        for b in &self.bullets {
            if b.active && (b.slot as usize) < MAX_BULLETS {
                occupied[b.slot as usize] = true;
            }
        }
        for mut b in spawned {
            let mut slot = self.bullet_cursor % MAX_BULLETS;
            let mut scanned = 0usize;
            while occupied[slot] && scanned < MAX_BULLETS {
                slot = (slot + 1) % MAX_BULLETS;
                scanned += 1;
            }
            if scanned >= MAX_BULLETS {
                break;
            }
            occupied[slot] = true;
            b.slot = slot as u16;
            b.out_of_bounds_time = self.bullet_slot_oob_frames[slot];
            self.bullets.push(b);
            self.bullet_cursor = (slot + 1) % MAX_BULLETS;
        }
        self.bullets.sort_by_key(|b| b.slot);
    }

    fn insert_item(&mut self, item: Item) {
        alloc_item_slot(&mut self.items, &mut self.item_cursor, item);
    }

    fn insert_items(&mut self, items: Vec<Item>) {
        for item in items {
            alloc_item_slot(&mut self.items, &mut self.item_cursor, item);
        }
    }

    /// `EnemyManager::AddedCallback` (`enemy.cpp:1296-1297`): rolls
    /// `dropCounter` and `dropIndex` from the stage's shared `g_Rng`.
    pub fn init_drop_table_from_global_rng(&mut self) {
        let mut rng = crate::core::global::get_rng();
        self.random_item_spawn_idx = rng.get_random_u16_in_range(3);
        self.random_item_table_idx = rng.get_random_u16_in_range(8);
        self.rng = rng;
        crate::core::global::set_rng(rng);
    }

    /// Queues `AsciiManager::CreatePopup1` with an absolute playfield-space
    /// `(x, y)` coordinate (converted to playfield-local before adding the
    /// arcade top-left offset inside `PopupManager`).
    fn push_popup1(&mut self, x: f32, y: f32, value: i32, color: u32) {
        self.pending_popups.push(PopupRequest::popup1(
            x - PLAYFIELD_X,
            y - PLAYFIELD_Y,
            value,
            color,
        ));
    }

    /// Queues `AsciiManager::CreatePopup2` (the 3-slot point-bullet ring).
    fn push_popup2(&mut self, x: f32, y: f32, value: i32, color: u32) {
        self.pending_popups.push(PopupRequest::popup2(
            x - PLAYFIELD_X,
            y - PLAYFIELD_Y,
            value,
            color,
        ));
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

    /// Initial boss-name texture copied by `GuiImpl::AddedCallback`
    /// (`Gui.cpp:510-640`): stage midboss names. The stage boss name replaces
    /// it when `MsgRead` loads a script with `msgIdx % 10 == 0`
    /// (`Gui.cpp:775-808`).
    #[must_use]
    pub const fn stage_midboss_name(stage: i32) -> &'static str {
        match stage {
            1 => "Cirno",
            2 | 7 => "Chen",
            3 => "Alice Margatroid",
            4 => "Lily White",
            5 | 6 => "Youmu Konpaku",
            _ => "Ran Yakumo",
        }
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    fn make_enemy(
        enm_anm: &str,
        mgr: Option<&AnmManager>,
        sub_id: usize,
        screen_x: f32,
        screen_y: f32,
        life: i32,
        item_drop: i32,
        score_value: u64,
    ) -> Enemy {
        Self::make_enemy_with_rng(
            enm_anm,
            mgr,
            None,
            sub_id,
            screen_x,
            screen_y,
            life,
            item_drop,
            score_value,
        )
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    fn make_enemy_with_rng(
        enm_anm: &str,
        mgr: Option<&AnmManager>,
        rng: Option<&mut Rng>,
        sub_id: usize,
        screen_x: f32,
        screen_y: f32,
        life: i32,
        item_drop: i32,
        score_value: u64,
    ) -> Enemy {
        Self::make_enemy_local_with_rng(
            enm_anm,
            mgr,
            rng,
            sub_id,
            screen_x - PLAYFIELD_X,
            screen_y - PLAYFIELD_Y,
            life,
            item_drop,
            score_value,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn make_enemy_local_with_rng(
        enm_anm: &str,
        mgr: Option<&AnmManager>,
        rng: Option<&mut Rng>,
        sub_id: usize,
        lx: f32,
        ly: f32,
        life: i32,
        item_drop: i32,
        score_value: u64,
    ) -> Enemy {
        let mut vm = AnmVm::with_script(enm_anm, 0);
        // Never lock `global_anm()` here: callers already hold the frame's
        // `AnmManager` guard (a std `Mutex` is not re-entrant).
        if let Some(mgr) = mgr {
            if let Some(rng) = rng {
                vm.tick_with_rng(mgr, rng);
            } else {
                vm.tick(mgr);
            }
        }
        let screen_x = PLAYFIELD_X + lx;
        let screen_y = PLAYFIELD_Y + ly;
        Enemy {
            x: screen_x,
            y: screen_y,
            local_x: lx,
            local_y: ly,
            z: 0.0,
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
            speed: 0.0,
            angle: 0.0,
            angular_vel: 0.0,
            accel: 0.0,
            move_mode: MoveMode::Axis,
            orbit_angle: 0.0,
            orbit_angle_vel: 0.0,
            orbit_radius: 0.0,
            orbit_radial_vel: 0.0,
            move_interp_start_pos: [screen_x, screen_y, 0.0],
            local_move_interp_start_pos: [lx, ly, 0.0],
            move_interp_timer: 0,
            move_interp_timer_sub: 0.0,
            move_interp_start_time: 0,
            interp_easing: 0,
            interps: [EclInterp::default(); 8],
            has_move_bounds: false,
            lower_move_limit: [0.0, 0.0],
            upper_move_limit: [0.0, 0.0],
            local_lower_move_limit: [-PLAYFIELD_X, -PLAYFIELD_Y],
            local_upper_move_limit: [-PLAYFIELD_X, -PLAYFIELD_Y],
            shoot_offset: [0.0, 0.0, 0.0],
            bullets_disabled: false,
            // `EnemyManager::Initialize` template defaults.
            bullet_rank_speed: [-0.15, 0.15],
            bullet_rank_amount1: [0, 0],
            bullet_rank_amount2: [0, 0],
            shoot_interval: 0,
            shoot_timer: 0,
            shoot_timer_sub: 0.0,
            bullet_props: Some(BulletProps {
                sound_idx: 7,      // SOUND_BOMB_MARISA_A_FOCUS
                sound_override: 25, // SOUND_DIR_CHANGING
                ..BulletProps::default()
            }),
            laser_props: LaserProps::default(),
            laser_ids: [0; 32],
            laser_idx: 0,
            turn_still: -1,
            turn_still_from_left: -1,
            turn_still_from_right: -1,
            turn_left: -1,
            turn_right: -1,
            sprite_direction: 0xff,
            sub_vms: [None, None],
            // `EnemyManager::Initialize` template defaults
            // (`EnemyManager.hpp:302,325`): 12x12 hitbox and contact damage on.
            hitbox: [12.0, 12.0, 12.0],
            graze_box: [0.0, 0.0, 0.0],
            contact_damage: true,
            shootable: true,
            hit_by_shots: true,
            takes_damage: true,
            death_mode: 0,
            rotate_sprite: false,
            death_anm: [0, 0, 0],
            hidden: false,
            invisible_on_bomb: false,
            spellcard_delay_timer: 0,
            grazeable: false,
            keep_spell_card: false,
            stays_offscreen: false,
            is_in_bounds: false,
            freeze_ecl_during_bombs: false,
            no_stack_ret: false,
            laser_not_in_use: false,
            periodic_timer: 0,
            periodic_sub: None,
            periodic_counter: 0,
            periodic_counter_sub: 0.0,
            saved_ecl_args: EclArgsSnapshot::default(),
            is_periodic_sub: false,
            effects: [None; 24],
            effects_num: 0,
            effect_distance: 0.0,
            special_effect: None,
            custom_special_effect_pos: false,
            trail_flags: 0,
            trail_count: 0,
            trail_interval: 0,
            trail_node_step: 1,
            enemy_history: [EnemyHistory::EMPTY; 96],
            persistent_ex: None,
            uid: NEXT_ENEMY_UID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            interrupts: [-1; 32],
            run_interrupt: -1,
            hp: life,
            max_hp: life,
            invuln_timer: 0,
            invuln_timer_sub: 0.0,
            item_drop,
            score_value,
            is_boss: false,
            mirror: false,
            disable_movement: false,
            name: "Fairy",
            spellcard: None,
            timer: 0,
            timer_sub: 0.0,
            max_timer: 60 * 60,
            sub_id: Some(sub_id),
            pc: 0,
            ecl_time: 0,
            ecl_time_sub: 0.0,
            wait_timer: 0,
            wait_timer_sub: 0.0,
            call_stack: Vec::new(),
            life_cb_thresholds: [-1; 4],
            life_cb_subs: [0; 4],
            clear_minions: false,
            last_damage: 0.0,
            damage_tint_timer: 0,
            use_color2: false,
            last_collision_out: 0,
            boss_id: -1,
            prev_pos: [PLAYFIELD_X, PLAYFIELD_Y, 0.0],
            local_prev_pos: [0.0, 0.0, 0.0],
            delta_pos: [0.0; 3],
            ecl_globals: std::sync::Arc::default(),
            timer_cb_threshold: -1,
            timer_cb_sub: None,
            death_cb_sub: None,
            vars_i: [0; 8],
            vars_f: [0.0; 8],
            vars_f2: [0.0; 2],
            vars_i3: [0; 4],
            vars_f3: [0.0; 4],
            move_interp: [0.0; 3],
            vm,
            active: true,
        }
    }

    /// Builds an item like `ItemManager::SpawnItem`: power items become
    /// cherries at max power, and `MoveRandom` stores the start position in
    /// velocity with a random screen-space target.
    fn make_item(
        kind: ItemKind,
        x: f32,
        y: f32,
        state: ItemState,
        power: i32,
        rng: &mut Rng,
    ) -> Item {
        let mut kind = kind;
        if power >= 128 && matches!(kind, ItemKind::Power | ItemKind::BigPower) {
            kind = ItemKind::Cherry;
        }
        let mut item = Item::new(kind, x, y);
        item.state = state;
        if state == ItemState::MoveRandom {
            let ltx = rng.get_random_f32_in_range(288.0) + 48.0;
            let lty = rng.get_random_f32_in_range(192.0) - 64.0;
            item.local_target_x = ltx;
            item.local_target_y = lty;
            item.local_start_x = item.local_x;
            item.local_start_y = item.local_y;
            item.target_x = PLAYFIELD_X + ltx;
            item.target_y = PLAYFIELD_Y + lty;
            item.vx = x;
            item.vy = y;
        }
        item
    }

    fn make_auto_item(kind: ItemKind, x: f32, y: f32) -> Item {
        let mut item = Item::new(kind, x, y);
        item.state = ItemState::AutoCollect;
        item
    }

    fn make_auto_item_local(kind: ItemKind, lx: f32, ly: f32) -> Item {
        let mut item = Item::new(kind, PLAYFIELD_X + lx, PLAYFIELD_Y + ly);
        item.local_x = lx;
        item.local_y = ly;
        item.state = ItemState::AutoCollect;
        item
    }

    /// `ItemManager::RemoveAllItems` (`ItemManager.cpp:490-507`).
    pub fn remove_all_items(&mut self) {
        for item in &mut self.items {
            if !item.active {
                continue;
            }
            item.state = ItemState::AutoCollect;
            item.vx = 0.0;
            item.vy = -0.5;
        }
    }

    /// `ItemManager::ActivateAllItems` (`ItemManager.cpp:538-558`).
    pub fn activate_all_items(&mut self) {
        for item in &mut self.items {
            if !item.active {
                continue;
            }
            if item.state == ItemState::AutoCollect {
                item.state = ItemState::Default;
                item.vx = 0.0;
                item.vy = -0.9;
            }
        }
    }

    /// `GuiImpl::MsgRead` side effects: remove all bullets/lasers, mark all
    /// active non-boss enemies for removal and make existing items collect.
    /// `EnemyManager::RemoveAllEnemies` (`EnemyManager.cpp:1458-1531`):
    /// kills every non-boss enemy; projectile enemies (and their trail nodes)
    /// drop auto-collected point-bullet items worth up to `score_max` each.
    /// `EnemyManager::ClearEnemiesForBonus` (`enemy.cpp:1356-1415`): marks all
    /// active non-boss enemies dead, spawns auto-collected point-bullet items
    /// and popups for `grazeable` enemies, and switches `!shootable` enemies
    /// onto their `deathSub` immediately.
    fn clear_non_boss_enemies_for_bonus(
        enemies: &mut [Enemy],
        items: &mut Vec<Item>,
        popups: &mut Vec<PopupRequest>,
        score_max: i32,
        score_min: i32,
    ) -> i32 {
        let mut total_score = score_min;
        let mut popup_score = 2000;
        for e in enemies.iter_mut() {
            if !e.active || e.is_boss {
                continue;
            }
            e.hp = 0;
            if e.grazeable {
                items.push(Self::make_auto_item(ItemKind::PointBullet, e.x, e.y));
                let color = if popup_score >= score_max {
                    0xffff_ff00
                } else {
                    0xffff_ffff
                };
                popups.push(PopupRequest::popup1(
                    e.x - PLAYFIELD_X,
                    e.y - PLAYFIELD_Y,
                    popup_score,
                    color,
                ));
                total_score += popup_score;
                popup_score = (popup_score + 30).min(score_max);
                if e.trail_flags != 0 {
                    let count = (e.trail_count.max(0) as usize).min(e.enemy_history.len());
                    let mut j = 0usize;
                    while j < count {
                        let p = e.enemy_history[j].pos;
                        items.push(Self::make_auto_item(
                            ItemKind::PointBullet,
                            p[0] + PLAYFIELD_X,
                            p[1] + PLAYFIELD_Y,
                        ));
                        let color = if popup_score >= score_max {
                            0xffff_ff00
                        } else {
                            0xffff_ffff
                        };
                        popups.push(PopupRequest::popup1(p[0], p[1], popup_score, color));
                        total_score += popup_score;
                        popup_score = (popup_score + 30).min(score_max);
                        j += 6;
                    }
                }
            }
            // `RemoveAllEnemies` triggers non-dying enemies' death callback
            // immediately (`EnemyManager.cpp:1520-1526`).
            if !e.shootable
                && let Some(cb) = e.death_cb_sub.take()
            {
                e.life_cb_thresholds.fill(-1);
                e.timer_cb_threshold = -1;
                e.timer_cb_sub = None;
                e.periodic_sub = None;
                e.bullet_props = None;
                e.shoot_interval = 0;
                e.call_stack.clear();
                e.wait_timer = 0;
                e.wait_timer_sub = 0.0;
                e.sub_id = Some(cb);
                e.pc = 0;
                e.ecl_time = 0;
                e.ecl_time_sub = 0.0;
            }
        }
        total_score
    }

    pub fn remove_all_enemies(&mut self, score_max: i32, score_min: i32) -> i32 {
        let mut popups = Vec::new();
        let total_score = Self::clear_non_boss_enemies_for_bonus(
            &mut self.enemies,
            &mut self.items,
            &mut popups,
            score_max,
            score_min,
        );
        self.pending_popups.extend(popups);
        total_score
    }

    /// `GuiImpl::MsgRead` (`Gui.cpp:772-774`): `RemoveAllBullets(AUTOCOLLECT)`,
    /// `RemoveAllEnemies(0, 0)`, `RemoveAllItems()`.
    pub fn clear_for_msg(&mut self, state: &mut GameState) {
        self.cancel_all_bullets(state);
        self.remove_all_enemies(0, 0);
        self.remove_all_items();
    }

    /// `BulletManager::RemoveAllBullets(ITEM_STATE_AUTOCOLLECT)`: every active
    /// bullet becomes an auto-collecting item, and lasers spawn items every
    /// 32 px along the beam.
    pub fn cancel_all_bullets_as(&mut self, kind: ItemKind, _state: &mut GameState) {
        let mut pool = std::mem::take(&mut self.items);
        self.cancel_all_bullets_as_into_pool(kind, &mut pool, None);
        self.items = pool;
    }

    /// `BulletManager::ClearAll(1)` spawning directly into an active item pool
    /// (used both by `cancel_all_bullets_as` and inline inside
    /// `ItemManager::UpdateItems` when reaching full power so newly spawned
    /// `PointBullet` items update on the same frame as in `item.cpp:224,372`).
    /// When `cur_idx` is supplied, any wrapped-around insertion at `pos <= idx`
    /// advances `*cur_idx` so the caller's active-pool index still points at
    /// the current item slot.
    fn cancel_all_bullets_as_into_pool(
        &mut self,
        kind: ItemKind,
        pool: &mut Vec<Item>,
        mut cur_idx: Option<&mut usize>,
    ) {
        let mut spawned = Vec::new();
        for b in &mut self.bullets {
            if !b.active || b.spawn_state == BulletSpawnState::Despawn {
                continue;
            }
            spawned.push(Self::make_auto_item_local(kind, b.local_x, b.local_y));
            // `BulletManager::RemoveAllBullets` (`BulletManager.cpp:477`):
            // item-spawning clears `memset` the bullet inactive immediately
            // instead of starting its donut despawn animation.
            if (b.slot as usize) < MAX_BULLETS {
                self.bullet_slot_oob_frames[b.slot as usize] = 0;
            }
            b.active = false;
        }
        self.bullets.retain(|b| b.active);
        for l in &mut self.lasers {
            if !l.active {
                continue;
            }
            // `BulletManager::RemoveAllBullets` (`BulletManager.cpp:491`):
            // `flags & 4` lasers survive non-10 screen clears.
            if l.flags & 4 != 0 {
                continue;
            }
            if l.state != LaserState::Despawning {
                l.state = LaserState::Despawning;
                l.timer = 0;
                l.width = l.target_width;
                let (sine, cosine) = l.angle.sin_cos();
                let mut offset = l.start_offset;
                while l.end_offset > offset {
                    spawned.push(Self::make_auto_item(
                        kind,
                        l.x + cosine * offset,
                        l.y + sine * offset,
                    ));
                    offset += 32.0;
                }
            }
            l.hitbox_end_time = 0;
        }
        for item in spawned {
            if let Some(pos) = alloc_item_slot(pool, &mut self.item_cursor, item)
                && let Some(ci) = cur_idx.as_deref_mut()
                && pos <= *ci
            {
                *ci += 1;
            }
        }
        self.screen_clear_time = 10;
    }

    /// `BulletManager::RemoveAllBullets(ITEM_STATE_DEFAULT / 10)`: moves every
    /// live bullet/laser into its despawn animation without spawning items.
    /// `include_flags4` corresponds to the `itemState == 10` timeout-clear path
    /// that also despawns `flags & 4` lasers.
    fn remove_all_bullets_default(
        &mut self,
        include_flags4: bool,
        mgr: Option<&AnmManager>,
    ) {
        for b in &mut self.bullets {
            if b.active {
                enter_bullet_despawn(b, mgr);
            }
        }
        for l in &mut self.lasers {
            if !l.active {
                continue;
            }
            if l.flags & 4 != 0 && !include_flags4 {
                continue;
            }
            if l.state != LaserState::Despawning {
                l.state = LaserState::Despawning;
                l.timer = 0;
                l.width = l.target_width;
            }
            l.hitbox_end_time = 0;
        }
        self.screen_clear_time = 10;
    }

    pub fn cancel_all_bullets(&mut self, state: &mut GameState) {
        let kind = self.bullet_item_type;
        self.cancel_all_bullets_as(kind, state);
    }

    /// `BulletManager::DespawnBullets` (`BulletManager.cpp:529-600`): every
    /// active bullet becomes an auto-collected point-bullet item and awards a
    /// rising score popup (2000, +20 each, capped at `max_score`). When
    /// `turn_into_item` is set, lasers also drop items at 32 px intervals.
    pub fn despawn_bullets(&mut self, max_score: i32, turn_into_item: bool) -> i32 {
        let mut score = 0i32;
        let mut score_bonus = 2000i32;
        let item_kind = self.bullet_item_type;
        let mut spawned_items = Vec::new();
        let mut popups = Vec::new();
        for b in &mut self.bullets {
            if !b.active {
                continue;
            }
            spawned_items.push(Self::make_auto_item_local(item_kind, b.local_x, b.local_y));
            let color = if score_bonus >= max_score {
                0xffff_ff00
            } else {
                0xffff_ffff
            };
            popups.push((b.x, b.y, score_bonus, color));
            score += score_bonus;
            score_bonus += 20;
            if score_bonus > max_score {
                score_bonus = max_score;
            }
            enter_bullet_despawn(b, None);
        }
        for l in &mut self.lasers {
            if !l.active {
                continue;
            }
            if l.state != LaserState::Despawning {
                l.state = LaserState::Despawning;
                l.timer = 0;
                l.width = l.target_width;
                if turn_into_item {
                    spawned_items.push(Self::make_auto_item(item_kind, l.x, l.y));
                    let (sine, cosine) = l.angle.sin_cos();
                    let mut offset = l.start_offset;
                    while l.end_offset > offset {
                        spawned_items.push(Self::make_auto_item(
                            item_kind,
                            l.x + cosine * offset,
                            l.y + sine * offset,
                        ));
                        offset += 32.0;
                    }
                }
            }
            l.hitbox_end_time = 0;
        }
        self.insert_items(spawned_items);
        for (x, y, value, color) in popups {
            self.push_popup1(x, y, value, color);
        }
        self.screen_clear_time = 10;
        score
    }

    /// Applies deferred side effects produced by `Player::update` / `Die` /
    /// `BreakBorder`, mirroring the direct manager calls in `Player.cpp`.
    fn apply_player_events(
        &mut self,
        player: &mut Player,
        state: &mut GameState,
        mgr: Option<&AnmManager>,
    ) {
        let pending_items = std::mem::take(&mut player.pending_spawn_items);
        if !pending_items.is_empty() {
            for (kind, target_x, target_y) in pending_items {
                let kind = if state.power >= 128
                    && matches!(kind, ItemKind::Power | ItemKind::BigPower)
                {
                    ItemKind::Cherry
                } else {
                    kind
                };
                let [plx, ply] = player.local_xy();
                let mut item = Item::new(kind, player.x, player.y);
                item.local_x = plx;
                item.local_y = ply;
                item.state = ItemState::MoveRandom;
                item.target_x = target_x;
                item.target_y = target_y;
                item.local_target_x = target_x - PLAYFIELD_X;
                item.local_target_y = target_y - PLAYFIELD_Y;
                item.local_start_x = plx;
                item.local_start_y = ply;
                item.vx = player.x;
                item.vy = player.y;
                self.insert_item(item);
            }
        }
        if player.pending_activate_all_items {
            player.pending_activate_all_items = false;
            self.activate_all_items();
        }
        if player.pending_remove_all_items {
            player.pending_remove_all_items = false;
            self.remove_all_items();
        }
        if player.pending_clear_bullets {
            player.pending_clear_bullets = false;
            // `RemoveAllBullets(ITEM_STATE_DEFAULT)` (`Player.cpp:1904`).
            self.remove_all_bullets_default(false, mgr);
        }
        if player.pending_spellcard_fail {
            player.pending_spellcard_fail = false;
            if let Ok(mut g) = self.ecl_globals.lock() {
                g.spellcard_capture_score = 0;
                g.spellcard_capturing = false;
            }
        }
        let shakes = std::mem::take(&mut player.pending_screen_shakes);
        for (duration, start, end) in shakes {
            self.register_shake(duration, start, end);
        }
        if player.pending_stop_bullet_movement {
            player.pending_stop_bullet_movement = false;
            // `BulletManager::StopAllBullets` (`bullet.cpp:1309-1329`): zeroes
            // `velocity`, `speed`, color, and the unused legacy TH06 `accel` /
            // `turnSpeed` / `accelSpeed` fields; it does NOT clear `ex[1]` /
            // `ex[2]` command states, so active `0x10`/`0x20` commands keep
            // accelerating/turning stopped bullets.
            for b in &mut self.bullets {
                if !b.active {
                    continue;
                }
                b.vx = 0.0;
                b.vy = 0.0;
                b.speed = 0.0;
                b.sprite_offset = 0;
                b.sprite_id = b.base_sprite_id;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step_ecl_timeline_from(
        &mut self,
        msg_wait: bool,
        state: &mut GameState,
        mgr: Option<&AnmManager>,
        player_x: f32,
        player_y: f32,
        player_z: f32,
        out: &mut EclStepOutputs,
        boss_views: &mut Vec<Option<EclVarsView>>,
        bomb_in_use: bool,
        framerate_mul: f32,
    ) {
        // Borrow the timelines out of `self.ecl` instead of deep-cloning the
        // whole `.ecl` file every frame (that clone dominated the update cost).
        let Some(ecl) = self.ecl.as_ref() else {
            return;
        };
        let tl_count = ecl.timelines.len();
        if tl_count == 0 {
            return;
        }
        if self.timeline_indices.len() < tl_count {
            self.timeline_indices.resize(tl_count, 0);
        }
        if self.timeline_times.len() < tl_count {
            self.timeline_times.resize(tl_count, 0);
        }
        if self.timeline_time_subs.len() < tl_count {
            self.timeline_time_subs.resize(tl_count, 0.0);
        }
        let character = match state.shot_type {
            crate::gamemanager::ShotType::ReimuA | crate::gamemanager::ShotType::ReimuB => 0,
            crate::gamemanager::ShotType::MarisaA | crate::gamemanager::ShotType::MarisaB => 1,
            crate::gamemanager::ShotType::SakuyaA | crate::gamemanager::ShotType::SakuyaB => 2,
        };

        // Exact port of `EnemyManager.cpp:640-647`: run every timeline in
        // parallel with its own instruction cursor and frame timer.
        for ti in 0..tl_count {
            let tl = &ecl.timelines[ti];
            let mut idx = self.timeline_indices[ti];
            let mut time = self.timeline_times[ti];
            let mut time_sub = self.timeline_time_subs[ti];
            let mut held = false;

            while idx < tl.len() {
                let ins = &tl[idx];
                let ins_time = i32::from(ins.time);
                if ins_time > time {
                    break;
                }
                if ins_time < time {
                    // `EnemyManager.cpp:357-360`: later-than-current entries
                    // wait; entries already in the past are skipped.
                    idx += 1;
                    continue;
                }
                match ins.opcode {
                    0..=7 => {
                        // `EnemyManager.cpp`: every timeline spawn is skipped
                        // while a boss is present (`g_Gui.BossPresent()`).
                        if self.enemies.iter().any(|e| e.active && e.is_boss) {
                            idx += 1;
                            continue;
                        }
                        let sub_id = ins.arg0.max(0) as usize;
                        let mut ex = ins.arg_f32(0);
                        let mut ey = ins.arg_f32(1);
                        let mut ez = ins.arg_f32(2);
                        // Opcodes 4..7 randomize off-screen sentinel coordinates
                        // within `playerMovementAreaSize` (368x416) in local
                        // playfield space; z is randomized in [0, 800) too.
                        if ins.opcode >= 4 {
                            if ex <= -990.0 {
                                ex = self.rng.get_random_f32_in_range(368.0);
                            }
                            if ey <= -990.0 {
                                ey = self.rng.get_random_f32_in_range(416.0);
                            }
                            if ez <= -990.0 {
                                ez = self.rng.get_random_f32_in_range(800.0);
                            }
                        }
                        let even = ins.opcode % 2 == 0;
                        let life_arg = if even { ins.arg_i32(3) } else { -1 };
                        let item_drop = if even {
                            ins.arg_i32(4) as i8 as i32
                        } else {
                            -1
                        };
                        let score_arg = if even { ins.arg_i32(5) } else { -1 };
                        Self::spawn_enemy_now(
                            &mut self.enemies,
                            Some(ecl),
                            &self.enm_anm,
                            mgr,
                            &mut self.rng,
                            &self.ecl_globals,
                            state,
                            player_x,
                            player_y,
                            player_z,
                            out,
                            boss_views,
                            bomb_in_use,
                            framerate_mul,
                            PendingEnemySpawn {
                                sub_id,
                                x: ex,
                                y: ey,
                                z: ez,
                                life: (life_arg >= 0).then_some(life_arg),
                                item_drop,
                                score: (score_arg >= 0).then_some(score_arg as u64),
                                mirror: matches!(ins.opcode, 2 | 3),
                                mirror_after_core: matches!(ins.opcode, 6 | 7),
                                reapply_life: false,
                                args: None,
                            },
                        );
                    }
                    8 => {
                        // `EnemyManager.cpp`: MsgRead(arg0 + character * 10)
                        self.pending_msg = Some(i32::from(ins.arg0) + character * 10);
                    }
                    9 => {
                        // `EnemyManager.cpp`: MsgWait() — hold timeline until
                        // the current message finishes (or its ignore window).
                        if msg_wait || self.pending_msg.is_some() {
                            held = true;
                            break;
                        }
                    }
                    10 => {
                        // `EnemyManager.cpp`: bosses[arg0]->runInterrupt = arg1
                        let boss_slot = ins.arg_i32(0);
                        let interrupt = ins.arg_i32(1);
                        if let Some(boss) = self
                            .enemies
                            .iter_mut()
                            .find(|e| e.active && e.is_boss && e.boss_id == boss_slot)
                        {
                            boss.run_interrupt = interrupt;
                        }
                    }
                    11 => {
                        // `EnemyManager.cpp:345-347`: SetPower(arg0) then
                        // `RerollChecksumKeys()`.
                        state.power = i32::from(ins.arg0);
                        GameState::reroll_checksum_keys_rng(&mut self.rng);
                    }
                    12 => {
                        // `EnemyManager.cpp`: hold timeline while bosses[arg0] is active.
                        let boss_slot = i32::from(ins.arg0);
                        if self
                            .enemies
                            .iter()
                            .any(|e| e.active && e.is_boss && e.boss_id == boss_slot)
                        {
                            held = true;
                            break;
                        }
                    }
                    _ => {}
                }
                idx += 1;
            }
            if !held {
                crate::timer::tick_timer(&mut time, &mut time_sub, framerate_mul);
            }
            self.timeline_indices[ti] = idx;
            self.timeline_times[ti] = time;
            self.timeline_time_subs[ti] = time_sub;
        }
        self.timeline_idx = self.timeline_indices[0];
        self.timeline_time = self.timeline_times[0];
    }

    #[cfg(test)]
    fn step_ecl_timeline(&mut self, msg_wait: bool, state: &mut GameState, mgr: Option<&AnmManager>) {
        let mut out = EclStepOutputs::default();
        let mut boss_views = Vec::new();
        self.step_ecl_timeline_from(
            msg_wait,
            state,
            mgr,
            0.0,
            0.0,
            0.0,
            &mut out,
            &mut boss_views,
            false,
            self.effective_framerate_multiplier,
        );
    }

    /// Applies queued `ECL_SET_BOSS_RUN_INTERRUPT` (145) writes to the live
    /// boss list immediately, as C++ writes `bosses[slot]->runInterrupt`
    /// during the instruction.
    /// `Enemy::CheckLifeCallback` (`enemy.cpp:395-445`): fires the first life
    /// marker whose threshold the enemy's HP dropped strictly below.
    fn check_life_callback(e: &mut Enemy) -> bool {
        for i in 0..4 {
            let threshold = e.life_cb_thresholds[i];
            if threshold >= 0 && e.hp < threshold {
                e.hp = threshold;
                e.life_cb_thresholds[i] = -1;
                e.clear_minions = true;
                e.timer_cb_threshold = -1;
                e.periodic_sub = None;
                e.periodic_counter = 0;
                e.periodic_counter_sub = 0.0;
                e.wait_timer = 0;
                e.wait_timer_sub = 0.0;
                e.sub_id = Some(e.life_cb_subs[i].max(0) as usize);
                e.pc = 0;
                e.ecl_time = 0;
                e.ecl_time_sub = 0.0;
                e.call_stack.clear();
                e.bullet_rank_speed = [-0.5, 0.5];
                e.bullet_rank_amount1 = [0, 0];
                e.bullet_rank_amount2 = [0, 0];
                e.shoot_interval = 0;
                e.bullet_props = None;
                return true;
            }
        }
        false
    }

    /// `Enemy::CheckTimerCallback` (`enemy.cpp:447-519`): updates boss 0's HUD
    /// timer and fires `timerCallbackSub` once `callbackTimer >= timerCallbackTime`.
    fn check_timer_callback(
        e: &mut Enemy,
        state: &mut GameState,
        out: &mut EclStepOutputs,
    ) -> bool {
        if e.is_boss && e.boss_id == 0 {
            out.spellcard_seconds_remaining =
                Some((e.timer_cb_threshold - e.timer) / 60);
        }
        if e.timer < e.timer_cb_threshold {
            return false;
        }
        let mut max = 0i32;
        let mut max_idx = None;
        for (i, &threshold) in e.life_cb_thresholds.iter().enumerate() {
            if threshold >= 0 && max < threshold {
                max = threshold;
                max_idx = Some(i);
            }
        }
        if max > 0 {
            e.hp = max;
            if let Some(idx) = max_idx {
                e.life_cb_thresholds[idx] = -1;
            }
        }
        let sub = e.timer_cb_sub.unwrap_or(0);
        e.timer_cb_threshold = -1;
        e.timer_cb_sub = e.death_cb_sub;
        e.timer = 0;
        e.timer_sub = 0.0;
        if !e.keep_spell_card {
            if out.clear_bullets.is_none() {
                out.clear_bullets = Some(false);
            }
            out.clear_all_lasers = true;
            let globals = e.ecl_globals.clone();
            if let Ok(mut g) = globals.lock() {
                g.spellcard_capture_score = 0;
                g.spellcard_capturing = false;
                if g.spellcard_active {
                    g.spellcard_failed = true;
                }
            }
            let mut penalty = ((state.cherry as f32) * 0.25) as i32;
            penalty -= penalty % 10;
            state.cherry = (state.cherry - penalty).max(0);
        }
        e.clear_minions = true;
        e.periodic_sub = None;
        e.periodic_counter = 0;
        e.periodic_counter_sub = 0.0;
        e.bullet_props = None;
        e.shoot_interval = 0;
        e.bullet_rank_speed = [-0.5, 0.5];
        e.bullet_rank_amount1 = [0, 0];
        e.bullet_rank_amount2 = [0, 0];
        e.call_stack.clear();
        e.wait_timer = 0;
        e.wait_timer_sub = 0.0;
        e.sub_id = Some(sub);
        e.pc = 0;
        e.ecl_time = 0;
        e.ecl_time_sub = 0.0;
        true
    }

    /// `Enemy::CheckLifeCallback` / `CheckTimerCallback` minion wipe
    /// (`enemy.cpp:420-436, 493-509`).
    fn wipe_non_boss_minions(enemies: &mut [Enemy]) {
        for other in enemies.iter_mut() {
            if other.is_boss || !other.active {
                continue;
            }
            other.hp = 0;
            if !other.shootable
                && let Some(cb) = other.death_cb_sub.take()
            {
                other.life_cb_thresholds.fill(-1);
                other.timer_cb_threshold = -1;
                other.timer_cb_sub = None;
                other.periodic_sub = None;
                other.bullet_props = None;
                other.shoot_interval = 0;
                other.call_stack.clear();
                other.wait_timer = 0;
                other.wait_timer_sub = 0.0;
                other.sub_id = Some(cb);
                other.pc = 0;
                other.ecl_time = 0;
                other.ecl_time_sub = 0.0;
            }
        }
    }

    fn apply_boss_run_interrupts(enemies: &mut [Enemy], out: &mut EclStepOutputs) {
        for (boss_id, value) in std::mem::take(&mut out.boss_run_interrupts) {
            for e in enemies.iter_mut() {
                if e.is_boss && e.boss_id == boss_id {
                    e.run_interrupt = value;
                }
            }
        }
    }

    fn refresh_boss_view(slots: &mut Vec<Option<EclVarsView>>, e: &Enemy) {
        if e.is_boss && e.boss_id >= 0 {
            let idx = e.boss_id as usize;
            if slots.len() <= idx {
                slots.resize(idx + 1, None);
            }
            slots[idx] = Some(EclVarsView::of(e));
        }
    }

    /// `EnemyManager::SpawnEnemy` / `SpawnEnemyEx`: allocates an enemy,
    /// executes its initial t=0 ECL core synchronously (so op99/op145/op108
    /// setup is visible to the spawning context and the rest of the frame),
    /// then applies the allocator's post-core life/item/score overrides.
    #[allow(clippy::too_many_arguments)]
    fn spawn_enemy_now(
        enemies: &mut Vec<Enemy>,
        ecl: Option<&EclFile>,
        enm_anm: &str,
        mgr: Option<&AnmManager>,
        rng: &mut Rng,
        ecl_globals: &EclGlobalsHandle,
        state: &mut GameState,
        player_x: f32,
        player_y: f32,
        player_z: f32,
        out: &mut EclStepOutputs,
        boss_views: &mut Vec<Option<EclVarsView>>,
        bomb_in_use: bool,
        framerate_mul: f32,
        spawn: PendingEnemySpawn,
    ) {
        let template_life = spawn.life.unwrap_or(1);
        let mut enemy = Self::make_enemy_local_with_rng(
            enm_anm,
            mgr,
            Some(rng),
            spawn.sub_id,
            spawn.x,
            spawn.y,
            template_life,
            0,
            100,
        );
        enemy.z = spawn.z;
        enemy.mirror = spawn.mirror;
        enemy.ecl_globals = ecl_globals.clone();
        if let Some(args) = spawn.args {
            Self::apply_ecl_args(&mut enemy, args);
        }
        // `EnemyManager::Spawn` (`enemy.cpp:120-126`): scan from slot 0 for
        // the first inactive entry in the 480-slot pool before growing.
        let idx = if let Some(slot) = enemies.iter().position(|e| !e.active) {
            enemies[slot] = enemy;
            slot
        } else if enemies.len() < 0x1e0 {
            let slot = enemies.len();
            enemies.push(enemy);
            slot
        } else {
            return;
        };

        if let Some(ecl) = ecl {
            let mut resume = false;
            loop {
                let paused = Self::run_enemy_ecl_from(
                    &mut enemies[idx],
                    ecl,
                    enm_anm,
                    mgr,
                    player_x,
                    player_y,
                    state,
                    rng,
                    out,
                    boss_views,
                    bomb_in_use,
                    framerate_mul,
                    player_z,
                    resume,
                );
                Self::apply_boss_run_interrupts(enemies, out);
                Self::refresh_boss_view(boss_views, &enemies[idx]);
                if !out.new_enemies.is_empty() {
                    let pending = std::mem::take(&mut out.new_enemies);
                    for child in pending {
                        Self::spawn_enemy_now(
                            enemies,
                            Some(ecl),
                            enm_anm,
                            mgr,
                            rng,
                            ecl_globals,
                            state,
                            player_x,
                            player_y,
                            player_z,
                            out,
                            boss_views,
                            bomb_in_use,
                            framerate_mul,
                            child,
                        );
                    }
                }
                if !paused {
                    break;
                }
                resume = true;
            }
        }
        Self::refresh_boss_view(boss_views, &enemies[idx]);
        if enemies[idx].active {
            enemies[idx].item_drop = spawn.item_drop;
            if spawn.reapply_life
                && let Some(life) = spawn.life
            {
                enemies[idx].hp = life;
            }
            if let Some(score) = spawn.score {
                enemies[idx].score_value = score;
            }
            enemies[idx].max_hp = enemies[idx].hp;
        }
        if spawn.mirror_after_core {
            enemies[idx].mirror = true;
        }
    }

    /// `GET_INT_PTR` destination for `EclManager::GetVar`
    /// (`EclManager.cpp:269-325`): only the local int banks, engine int
    /// fields, and global ints accept writes; all other IDs are literal
    /// values / instruction memory in the original.
    fn set_int_var(e: &mut Enemy, var_id: i32, val: i32) {
        match var_id {
            10000..=10003 => e.vars_i[(var_id - 10000) as usize] = val,
            10012..=10015 => e.vars_i[(var_id - 10012 + 4) as usize] = val,
            10029..=10032 => e.vars_i3[(var_id - 10029) as usize] = val,
            10025 => e.timer = val,
            10027 => e.hp = val,
            10037..=10040 => {
                if let Ok(mut g) = e.ecl_globals.lock() {
                    g.ints[(var_id - 10037) as usize] = val;
                }
            }
            10070 => e.item_drop = val,
            10071 => e.score_value = val.max(0) as u64,
            _ => {}
        }
    }

    /// `GET_INT_PTR` read side of `EclManager::GetVar`: mirrors the pointer
    /// cases above (used by INC/DEC/DEC_JUMP; scalar reads use
    /// [`Self::ecl_int_var`], which mirrors `GetVarValue`).
    fn get_int_var_value(e: &Enemy, var_id: i32) -> i32 {
        match var_id {
            10000..=10003 => e.vars_i[(var_id - 10000) as usize],
            10012..=10015 => e.vars_i[(var_id - 10012 + 4) as usize],
            10029..=10032 => e.vars_i3[(var_id - 10029) as usize],
            10037..=10040 => e
                .ecl_globals
                .lock()
                .map_or(0, |g| g.ints[(var_id - 10037) as usize]),
            10025 => e.timer,
            10027 => e.hp,
            10070 => e.item_drop,
            10071 => e.score_value as i32,
            other => other,
        }
    }

    /// `EclManager::GetVarValue`: resolves an ECL int variable id. The
    /// original function shares one switch for int and float variables, so
    /// reading a float variable through an int instruction truncates it (and
    /// vice versa in [`Self::ecl_float_var`]).
    #[allow(clippy::too_many_arguments)]
    fn ecl_int_var(
        e: &Enemy,
        var_id: i32,
        state: &GameState,
        rng: &mut Rng,
        player_x: f32,
        player_y: f32,
        player_z: f32,
    ) -> i32 {
        match var_id {
            10000..=10003 => e.vars_i[(var_id - 10000) as usize],
            10012..=10015 => e.vars_i[(var_id - 10012 + 4) as usize],
            10029..=10032 => e.vars_i3[(var_id - 10029) as usize],
            10004..=10011 => e.vars_f[(var_id - 10004) as usize] as i32,
            10033..=10036 => e.vars_f3[(var_id - 10033) as usize] as i32,
            10072..=10073 => e.vars_f2[(var_id - 10072) as usize] as i32,
            10037..=10040 => e
                .ecl_globals
                .lock()
                .map_or(0, |g| g.ints[(var_id - 10037) as usize]),
            10041..=10044 => e
                .ecl_globals
                .lock()
                .map_or(0, |g| g.floats[(var_id - 10041) as usize] as i32),
            10016 => state.difficulty as i32,
            10017 => state.rank,
            10018 => e.local_x as i32,
            10019 => e.local_y as i32,
            10020 => e.z as i32,
            10021 => player_x as i32,
            10022 => player_y as i32,
            10023 => player_z as i32,
            10024 => (player_y - e.local_y).atan2(player_x - e.local_x) as i32,
            10025 => e.timer,
            10026 => ((player_x - e.local_x).powi(2) + (player_y - e.local_y).powi(2)).sqrt() as i32,
            10027 => e.hp,
            10028 => state.shot_type as i32,
            10045 => e.angle as i32,
            10046 => e.angular_vel as i32,
            10047 => e.speed as i32,
            10048 => e.accel as i32,
            10049 => e.orbit_radius as i32,
            10050 => e.local_move_interp_start_pos[0] as i32,
            10051 => e.local_move_interp_start_pos[1] as i32,
            10052 => e.local_move_interp_start_pos[2] as i32,
            10053 => e.orbit_angle as i32,
            10054 => e.orbit_angle_vel as i32,
            10055 => rng.get_random_u32() as i32,
            10056 => {
                let range = e.vars_i3[0].max(0) as u32;
                rng.get_random_u32_in_range(range) as i32 + e.vars_i3[1]
            }
            10057 => e.move_interp[0] as i32,
            10058 => e.move_interp[1] as i32,
            10059 => e.move_interp[2] as i32,
            10061 => e.last_damage as i32,
            10062 => e.boss_id,
            10063 => e.delta_pos[0] as i32,
            10064 => e.delta_pos[1] as i32,
            10065 => e.delta_pos[2] as i32,
            10066 => e.life_cb_thresholds[0],
            10067 => e.life_cb_thresholds[1],
            10068 => e.life_cb_thresholds[2],
            10069 => e.life_cb_thresholds[3],
            10070 => e.item_drop,
            10071 => e.score_value as i32,
            other => other,
        }
    }

    /// `EclManager::GetFloatVarValue`: resolves an ECL float variable id.
    /// Int variables are converted to `f32` by the original's shared switch.
    fn ecl_float_var(
        e: &Enemy,
        var_id: i32,
        state: &GameState,
        player_x: f32,
        player_y: f32,
        player_z: f32,
        rng: &mut Rng,
    ) -> f32 {
        match var_id {
            10000..=10003 => e.vars_i[(var_id - 10000) as usize] as f32,
            10012..=10015 => e.vars_i[(var_id - 10012 + 4) as usize] as f32,
            10029..=10032 => e.vars_i3[(var_id - 10029) as usize] as f32,
            10004..=10011 => e.vars_f[(var_id - 10004) as usize],
            10033..=10036 => e.vars_f3[(var_id - 10033) as usize],
            10072..=10073 => e.vars_f2[(var_id - 10072) as usize],
            10037..=10040 => e
                .ecl_globals
                .lock()
                .map_or(0.0, |g| g.ints[(var_id - 10037) as usize] as f32),
            // `g_GlobalEclVars.floatVars[0..4]`
            10041..=10044 => e
                .ecl_globals
                .lock()
                .map_or(0.0, |g| g.floats[(var_id - 10041) as usize]),
            10016 => state.difficulty as i32 as f32,
            10017 => state.rank as f32,
            10018 => e.local_x,
            10019 => e.local_y,
            10020 => e.z,
            10021 => player_x,
            10022 => player_y,
            10023 => player_z,
            10024 => (player_y - e.local_y).atan2(player_x - e.local_x),
            10025 => e.timer as f32,
            10026 => ((player_x - e.local_x).powi(2) + (player_y - e.local_y).powi(2)).sqrt(),
            10027 => e.hp as f32,
            10028 => state.shot_type as i32 as f32,
            10045 => e.angle,
            10046 => e.angular_vel,
            10047 => e.speed,
            10048 => e.accel,
            10049 => e.orbit_radius,
            10050 => e.local_move_interp_start_pos[0],
            10051 => e.local_move_interp_start_pos[1],
            10052 => e.local_move_interp_start_pos[2],
            10053 => e.orbit_angle,
            10054 => e.orbit_angle_vel,
            10055 => rng.get_random_f32(),
            10056 => {
                let range = e.vars_f3[0];
                rng.get_random_f32_in_range(range) + e.vars_f3[1]
            }
            10057 => e.move_interp[0],
            10058 => e.move_interp[1],
            10059 => e.move_interp[2],
            10060 => rng.get_random_f32() * std::f32::consts::TAU - std::f32::consts::PI,
            10061 => e.last_damage,
            10062 => e.boss_id as f32,
            10063 => e.delta_pos[0],
            10064 => e.delta_pos[1],
            10065 => e.delta_pos[2],
            10066 => e.life_cb_thresholds[0] as f32,
            10067 => e.life_cb_thresholds[1] as f32,
            10068 => e.life_cb_thresholds[2] as f32,
            10069 => e.life_cb_thresholds[3] as f32,
            10070 => e.item_drop as f32,
            10071 => e.score_value as f32,
            other => other as f32,
        }
    }

    /// `GET_FLOAT_VALUE`: decodes an ECL float-variable id (stored as a f32
    /// numeric value in the instruction stream, e.g. `10005.0f`) or accepts a
    /// plain integer id from synthetic tests.
    fn float_var_id_at(ins: &crate::enemyscript::EclInstr, idx: usize) -> i32 {
        let raw_i = ins.arg_i32(idx);
        if (10000..=10100).contains(&raw_i) {
            raw_i
        } else {
            ins.arg_f32(idx) as i32
        }
    }

    /// `GET_INT_VALUE_D`: argument `idx`, whose "is a variable" bit is `bit`.
    #[allow(clippy::too_many_arguments)]
    fn masked_int(
        e: &Enemy,
        ins: &crate::enemyscript::EclInstr,
        idx: usize,
        bit: usize,
        state: &GameState,
        rng: &mut Rng,
        player_x: f32,
        player_y: f32,
        player_z: f32,
    ) -> i32 {
        let raw = ins.arg_i32(idx);
        if (ins.param_mask & (1 << bit)) == 0 {
            raw
        } else {
            Self::ecl_int_var(e, raw, state, rng, player_x, player_y, player_z)
        }
    }

    /// `GET_FLOAT_VALUE_D`: argument `idx`, whose "is a variable" bit is `bit`.
    #[allow(clippy::too_many_arguments)]
    fn masked_float(
        e: &Enemy,
        ins: &crate::enemyscript::EclInstr,
        idx: usize,
        bit: usize,
        state: &GameState,
        player_x: f32,
        player_y: f32,
        player_z: f32,
        rng: &mut Rng,
    ) -> f32 {
        if (ins.param_mask & (1 << bit)) == 0 {
            ins.arg_f32(idx)
        } else {
            Self::ecl_float_var(
                e,
                Self::float_var_id_at(ins, idx),
                state,
                player_x,
                player_y,
                player_z,
                rng,
            )
        }
    }

    /// `Enemy::BulletRankAmountInner` / `BulletRankSpeedInner`:
    /// `scale * (high - low) / 32 + low`.
    fn rank_scale_i32(low: i32, high: i32, rank: i32) -> i32 {
        rank * (high - low) / 32 + low
    }

    fn rank_scale_f32(low: f32, high: f32, rank: i32) -> f32 {
        rank as f32 * (high - low) / 32.0 + low
    }


    /// Evaluates a bullet-pattern instruction (`SpawnBulletPattern` argument
    /// decoding + rank scaling) and stores it on the enemy as
    /// `enemy->bulletProps`, then fires it.
    #[allow(clippy::too_many_arguments)]
    fn spawn_bullet_pattern(
        e: &mut Enemy,
        ins: &crate::enemyscript::EclInstr,
        mgr: Option<&AnmManager>,
        player_x: f32,
        player_y: f32,
        state: &GameState,
        rng: &mut Rng,
        out: &mut EclStepOutputs,
        framerate_mul: f32,
        player_z: f32,
    ) {
        // `if (enemy->life <= 0) break;`
        if e.hp <= 0 {
            return;
        }

        // args[0].s[0] = bullet type, args[0].s[1] = sprite/colour offset.
        // `EclManager.cpp:1218-1256` (`Cirno-Labs/th07/src/enemyscript.cpp`):
        // operand evaluation order is `sprite`, `count1`, `count2`, `angle1`,
        // `speed1`, `angle2`, `speed2`, and `color` last. Order matters when
        // multiple operands reference RNG variables (`10055`/`10056`/`10060`).
        let word0 = ins.arg_i32(0);
        let type_raw = (word0 & 0xffff) as i16 as i32;
        let offset_raw = (word0 >> 16) as u16 as i16 as i32;
        let bullet_type = if (ins.param_mask & 1) == 0 {
            type_raw
        } else {
            Self::ecl_int_var(e, type_raw, state, rng, player_x, player_y, player_z)
        };

        let mut count1 = Self::masked_int(e, ins, 1, 2, state, rng, player_x, player_y, player_z);
        let mut count2 = Self::masked_int(e, ins, 2, 3, state, rng, player_x, player_y, player_z);
        let angle1 = Self::masked_float(e, ins, 5, 6, state, player_x, player_y, player_z, rng);
        let mut speed1 = Self::masked_float(e, ins, 3, 4, state, player_x, player_y, player_z, rng);
        let angle2 = Self::masked_float(e, ins, 6, 7, state, player_x, player_y, player_z, rng);
        let mut speed2 = Self::masked_float(e, ins, 4, 5, state, player_x, player_y, player_z, rng);
        let flags = ins.arg_i32(7) as u32;
        let sprite_offset = if (ins.param_mask & 2) == 0 {
            offset_raw
        } else {
            Self::ecl_int_var(e, offset_raw, state, rng, player_x, player_y, player_z)
        };

        // `if (!g_EnemyManager.spellcardInfo.isActive)`.
        let spellcard_active = e
            .ecl_globals
            .lock()
            .is_ok_and(|g| g.spellcard_active);
        if !spellcard_active {
            let rank = state.rank;
            count1 += Self::rank_scale_i32(
                e.bullet_rank_amount1[0],
                e.bullet_rank_amount1[1],
                rank,
            );
            if count1 <= 0 {
                count1 = 1;
            }
            count2 += Self::rank_scale_i32(
                e.bullet_rank_amount2[0],
                e.bullet_rank_amount2[1],
                rank,
            );
            if count2 <= 0 {
                count2 = 1;
            }
            let speed_scale =
                Self::rank_scale_f32(e.bullet_rank_speed[0], e.bullet_rank_speed[1], rank);
            if speed1 != 0.0 {
                speed1 += speed_scale;
                if speed1 < 0.3 {
                    speed1 = 0.3;
                }
            }
            speed2 += speed_scale / 2.0;
            if speed2 < 0.3 {
                speed2 = 0.3;
            }
        }

        if count1 <= 0 || count2 <= 0 {
            return;
        }

        let (anm_entry, base_sprite_id, _) = bullet_type_layout(bullet_type);
        let sprite_id = (base_sprite_id + sprite_offset).max(0);
        let radius = bullet_graze_radius(mgr, bullet_type, anm_entry, sprite_id);
        let color = match sprite_offset.rem_euclid(4) {
            0 => 0xffff_6688,
            1 => 0xff66_bbff,
            2 => 0xff88_ffaa,
            _ => 0xffff_ee77,
        };
        let prev_props = e.bullet_props;
        let props = BulletProps {
            bullet_type,
            anm_entry,
            sprite_offset,
            sprite_id,
            radius,
            color,
            count1,
            count2,
            speed1,
            speed2,
            angle1,
            angle2,
            aim_mode: ins.id - 64,
            flags,
            // The original writes only these fields into the persistent
            // `enemy->bulletProps`; `commands` set by `ECL_INIT_BULLET_CMD`
            // (and the sound set by `ECL_SET_BULLET_SOUND`) survive until the
            // enemy is re-initialised.
            sound_idx: prev_props.map_or(0, |p| p.sound_idx),
            sound_override: prev_props.map_or(-1, |p| p.sound_override),
            commands: prev_props.map_or([BulletCommand::default(); 6], |p| p.commands),
        };
        // The original writes `enemy->shooter` even while `holdFire`
        // (`bullets_disabled`) is set, then only skips `FirePattern`
        // (`enemyscript.cpp:1257-1260`), so `ECL_SET_SHOOT_INTERVAL` (73/74)
        // and `ECL_FIRE_BULLET` (77) replay the newly configured pattern.
        e.bullet_props = Some(props);
        if !e.bullets_disabled && !out.bullet_pool_blocked {
            let before = out.new_bullets.len();
            emit_bullet_props_at_capped_local(
                e.local_x + e.shoot_offset[0],
                e.local_y + e.shoot_offset[1],
                &props,
                player_x,
                player_y,
                framerate_mul,
                mgr,
                rng,
                &mut out.new_bullets,
                out.bullet_budget,
            );
            let added = out.new_bullets.len() - before;
            out.bullet_budget = out.bullet_budget.saturating_sub(added);
        }
    }


    /// `Bullet::UpdateBulletBounce`: reflects the angle when the bullet leaves
    /// the playfield, at most `maxTimes` times (`0x800` only bounces on x).
    /// `SpawnBulletPattern` + `SpawnSingleBullet`: emits the bullets of an
    /// already-evaluated pattern from the enemy's current position plus its
    /// `shootOffset`.
    #[allow(clippy::too_many_arguments)]
    fn emit_bullet_props(
        e: &Enemy,
        props: &BulletProps,
        player_x: f32,
        player_y: f32,
        mgr: Option<&AnmManager>,
        rng: &mut Rng,
        out: &mut EclStepOutputs,
        framerate_mul: f32,
    ) {
        if out.bullet_pool_blocked {
            return;
        }
        let before = out.new_bullets.len();
        emit_bullet_props_at_capped_local(
            e.local_x + e.shoot_offset[0],
            e.local_y + e.shoot_offset[1],
            props,
            player_x,
            player_y,
            framerate_mul,
            mgr,
            rng,
            &mut out.new_bullets,
            out.bullet_budget,
        );
        let added = out.new_bullets.len() - before;
        out.bullet_budget = out.bullet_budget.saturating_sub(added);
    }

    /// `ANM_EASE_*` curve (`AnmManager.hpp`), shared by `ENEMY_MOVE_INTERP`
    /// and `EclInterp` easing.
    fn anm_ease(mode: u8, t: f32) -> f32 {
        match mode {
            1 => t * t,
            2 => t * t * t,
            3 => t * t * t * t,
            4 => {
                let u = 1.0 - t;
                1.0 - u * u
            }
            5 => {
                let u = 1.0 - t;
                1.0 - u * u * u
            }
            6 => {
                let u = 1.0 - t;
                1.0 - u * u * u * u
            }
            _ => t,
        }
    }

    /// `EclManager::MathLerp` / `MathCubicInterp` for one active `EclInterp`.
    fn update_interps(e: &mut Enemy, framerate_mul: f32) {
        e.sync_local_from_screen();
        let old = [e.local_x, e.local_y, e.z];
        let mut pos_modified = false;

        for i in 0..e.interps.len() {
            let mut it = e.interps[i];
            if !it.active {
                continue;
            }
            crate::timer::tick_timer(&mut it.timer, &mut it.timer_sub, framerate_mul);
            if it.timer >= it.duration {
                it.timer = it.duration;
                it.timer_sub = 0.0;
            }
            let mut t = if it.duration > 0 {
                (it.timer as f32 + it.timer_sub) / it.duration as f32
            } else {
                1.0
            };
            t = Self::anm_ease(it.ease as u8, t);
            let value = if it.fn_idx == 7 {
                // MathCubicInterp: Hermite basis.
                let h00 = (t - 1.0) * (t - 1.0) * (2.0 * t + 1.0);
                let h01 = t * t * (3.0 - 2.0 * t);
                let h10 = (1.0 - t) * (1.0 - t) * t;
                let h11 = (t - 1.0) * t * t;
                h00 * it.p0 + h01 * it.p1 + h10 * it.m0 + h11 * it.m1
            } else {
                // MathLerp: (b - a) * t + a.
                (it.p1 - it.p0) * t + it.p0
            };
            Self::set_float_var(e, it.target, value);
            e.interps[i].timer = it.timer;
            e.interps[i].timer_sub = it.timer_sub;
            if it.timer >= it.duration {
                e.interps[i].active = false;
            }
            if matches!(it.target, 10018..=10020) {
                pos_modified = true;
            }
        }

        // `EclManager.cpp`: when an interp wrote a position component the delta
        // becomes this frame's velocity and `pos` is restored so the normal
        // integration moves the enemy.
        if pos_modified {
            e.vx = e.local_x - old[0];
            e.vy = e.local_y - old[1];
            e.vz = e.z - old[2];
            e.angle = e.vy.atan2(e.vx);
            e.set_local_xy(old[0], old[1]);
            e.z = old[2];
        }
    }

    /// `Enemy::ClampPos()` — clamps to `ECL_SET_MOVEMENT_BOUNDS` when armed.
    fn clamp_pos(e: &mut Enemy) {
        e.clamp_position();
    }

    /// Writes an ECL float variable, including the engine fields that
    /// `EclManager::GetFloatVar` exposes (position is playfield-local there,
    /// so the playfield offset is applied here).
    fn set_float_var(e: &mut Enemy, var_id: i32, val: f32) {
        match var_id {
            10004..=10011 => e.vars_f[(var_id - 10004) as usize] = val,
            10033..=10036 => e.vars_f3[(var_id - 10033) as usize] = val,
            10072..=10073 => e.vars_f2[(var_id - 10072) as usize] = val,
            10018 => {
                e.local_x = val;
                e.x = PLAYFIELD_X + val;
            }
            10019 => {
                e.local_y = val;
                e.y = PLAYFIELD_Y + val;
            }
            10020 => e.z = val,
            10045 => e.angle = val,
            10046 => e.angular_vel = val,
            10047 => e.speed = val,
            10048 => e.accel = val,
            10049 => e.orbit_radius = val,
            10050 => {
                e.local_move_interp_start_pos[0] = val;
                e.move_interp_start_pos[0] = PLAYFIELD_X + val;
            }
            10051 => {
                e.local_move_interp_start_pos[1] = val;
                e.move_interp_start_pos[1] = PLAYFIELD_Y + val;
            }
            10052 => {
                e.local_move_interp_start_pos[2] = val;
                e.move_interp_start_pos[2] = val;
            }
            10053 => e.orbit_angle = val,
            10054 => e.orbit_angle_vel = val,
            10057 => e.move_interp[0] = val,
            10058 => e.move_interp[1] = val,
            10059 => e.move_interp[2] = val,
            10041..=10044 => {
                if let Ok(mut g) = e.ecl_globals.lock() {
                    g.floats[(var_id - 10041) as usize] = val;
                }
            }
            _ => {}
        }
    }

    fn jump_by_offset(e: &mut Enemy, instrs: &[crate::enemyscript::EclInstr], cur_off: usize, rel: i32, new_time: i32) {
        let target = (cur_off as isize + rel as isize).max(0) as usize;
        if let Some(idx) = instrs.iter().position(|i| i.byte_offset >= target) {
            e.pc = idx;
            e.ecl_time = new_time;
        } else {
            e.pc = instrs.len();
        }
    }

    /// Raw EX-instruction arguments (`instr->args[0..7]`).
    fn ex_args(ins: &crate::enemyscript::EclInstr) -> [i32; 8] {
        let mut args = [0i32; 8];
        for (i, slot) in args.iter_mut().enumerate() {
            *slot = ins.arg_i32(i);
        }
        args
    }

    /// Builds the context the effect manager needs from the ECL VM.
    fn effect_ctx(
        player_x: f32,
        player_y: f32,
        state: &GameState,
    ) -> crate::effect::EffectCtx {
        Self::effect_ctx_local(player_x - PLAYFIELD_X, player_y - PLAYFIELD_Y, state)
    }

    fn effect_ctx_local(
        player_lx: f32,
        player_ly: f32,
        state: &GameState,
    ) -> crate::effect::EffectCtx {
        let (cam_pos, cam_look) = crate::stage::global_camera();
        crate::effect::EffectCtx {
            cam_pos,
            cam_look,
            player_pos: [player_lx, player_ly, 0.0],
            cherry: state.cherry,
            cherry_max: state.cherry_max,
        }
    }

    /// `Player::ScoreGraze` (`Player.cpp:1169-1225`).
    fn score_graze(
        player: &mut Player,
        state: &mut GameState,
        mgr: Option<&AnmManager>,
        ecl_globals: &EclGlobalsHandle,
        pos: [f32; 2],
        rng: &mut Rng,
    ) {
        if !player.is_bomb_in_use() {
            if state.graze < 999_999 {
                state.graze += 1;
            }
            if state.graze_in_stage < 9999 {
                state.graze_in_stage += 1;
            }
        }
        // `grazePos = (player.pos + pos) / 2`, converted back to local space
        // for the effect manager.
        let gx = (player.x + pos[0]) * 0.5 - PLAYFIELD_X;
        let gy = (player.y + pos[1]) * 0.5 - PLAYFIELD_Y;
        let (count, color) = if player.border_state == BorderState::Active {
            if player.focused {
                (1, 0xffff_ffff)
            } else {
                (3, 0xffff_8080)
            }
        } else {
            (1, 0xffff_ffff)
        };
        let ctx = Self::effect_ctx(player.x, player.y, state);
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            fx.spawn_effect(8, [gx, gy, 0.0], count, color, rng, &ctx, mgr);
        }
        state.add_sub_rank(6);
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(sfx::GRAZE);
        }
        if let Ok(mut globals) = ecl_globals.lock() {
            globals.graze_bonus_score += 2500 + (state.cherry / 1500) * 20;
        }
        state.add_score_tag(2_000, "graze");
        if player.border_state == BorderState::Active {
            let bonus = if player.focused { 30 } else { 80 };
            state.increase_cherry_max(bonus);
            state.increase_cherry(bonus);
        }
    }

    /// `Enemy::CheckBulletPlayerCollision` (`EnemyManager.cpp:576-595`).
    /// Returns the damage dealt to the enemy (`10` for body contact with a
    /// regular non-boss enemy, otherwise `0`).
    #[allow(clippy::too_many_arguments)]
    fn enemy_contact_collision(
        player: &mut Player,
        state: &mut GameState,
        rng: &mut Rng,
        mgr: Option<&AnmManager>,
        ecl_globals: &EclGlobalsHandle,
        grazeable: bool,
        shootable: bool,
        is_boss: bool,
        timer: i32,
        center: [f32; 2],
        size: [f32; 2],
    ) -> i32 {
        if grazeable && timer % 6 == 0 {
            let graze_size = [size[0] / 0.7, size[1] / 0.7];
            if player.check_graze_local(center, graze_size) == 1 {
                if std::env::var_os("TH07_TRACE_GRAZE").is_some() {
                    eprintln!("[graze-enemy S{} sf={}]", state.stage, state.stage_frame);
                }
                Self::score_graze(
                    player,
                    state,
                    mgr,
                    ecl_globals,
                    [PLAYFIELD_X + center[0], PLAYFIELD_Y + center[1]],
                    rng,
                );
            }
        }
        let hit_size = [size[0] / 1.5, size[1] / 1.5];
        let hit = player.calc_killbox_collision_local_with_mgr(state, rng, mgr, center, hit_size);
        if player.pending_spellcard_fail {
            player.pending_spellcard_fail = false;
            if let Ok(mut g) = ecl_globals.lock() {
                g.spellcard_capture_score = 0;
                g.spellcard_capturing = false;
            }
        }
        if hit == 1 && shootable && !is_boss && !grazeable {
            10
        } else {
            0
        }
    }

    /// Registers a playfield flash/pulse (`ScreenEffect::RegisterChain(SCREEN_EFFECT_PULSE, ...)`).
    fn register_pulse(&mut self, duration: i32, repeats: i32, color: u32) {
        self.screen_pulses.push(ScreenEffect::new(
            ScreenEffectType::Flash,
            duration.max(1),
            repeats.max(1) as u32,
            color,
            0,
        ));
    }

    /// Registers a screen shake (`ScreenEffect::RegisterChain(SCREEN_EFFECT_SHAKE, ...)`).
    fn register_shake(&mut self, duration: i32, start_amp: f32, end_amp: f32) {
        self.screen_shakes.push(ScreenEffect::new(
            ScreenEffectType::Shake,
            duration.max(1),
            start_amp.max(0.0) as u32,
            end_amp.max(0.0) as u32,
            0,
        ));
    }

    /// Advances active screen pulses and shakes (`ScreenEffect::OnUpdate*`).
    fn update_screen_effects(&mut self, stage_frame: i32) {
        let rng = &mut self.rng;
        self.screen_pulses
            .retain_mut(|p| p.update(false, stage_frame, rng));

        self.shake_offset = [0.0, 0.0];
        let shake_out = &mut self.shake_offset;
        self.screen_shakes.retain_mut(|s| {
            let alive = s.update(false, stage_frame, rng);
            if alive {
                *shake_out = s.shake_offset;
            }
            alive
        });
    }

    /// Helper to build a `BulletProps` for EX-spawned bullet patterns.
    #[allow(clippy::too_many_arguments)]
    fn ex_bullet_props(
        mgr: Option<&AnmManager>,
        bullet_type: i32,
        sprite_offset: i32,
        count1: i32,
        count2: i32,
        speed1: f32,
        angle1: f32,
        angle2: f32,
        aim_mode: i16,
        flags: u32,
    ) -> BulletProps {
        let (anm_entry, base_sprite_id, _) = bullet_type_layout(bullet_type);
        let sprite_id = (base_sprite_id + sprite_offset).max(0);
        let radius = bullet_graze_radius(mgr, bullet_type, anm_entry, sprite_id);
        let color = match sprite_offset.rem_euclid(4) {
            0 => 0xffff_6688,
            1 => 0xff66_bbff,
            2 => 0xff88_ffaa,
            _ => 0xffff_ee77,
        };
        BulletProps {
            bullet_type,
            anm_entry,
            sprite_offset,
            sprite_id,
            radius,
            color,
            count1,
            count2,
            speed1,
            speed2: speed1,
            angle1,
            angle2,
            aim_mode,
            flags,
            sound_idx: 0,
            sound_override: -1,
            commands: [BulletCommand::default(); 6],
        }
    }

    /// `g_EclExInstr[index](enemy, instr)`: complete 24-entry EX instruction
    /// table translated from `some100/th07/src/th07/EnemyEclInstr.cpp`.
    /// Returns any child enemies requested by `EX 17` (`SpawnWithVars`) so
    /// the caller runs `spawn_enemy_now` (slot-0 reuse + immediate t=0 ECL).
    #[allow(clippy::too_many_arguments)]
    fn apply_ex_ins(
        &mut self,
        uid: u32,
        index: u8,
        args: &[i32; 8],
        difficulty: crate::gamemanager::Difficulty,
        player_x: f32,
        player_y: f32,
        mgr: Option<&AnmManager>,
    ) -> Vec<PendingEnemySpawn> {
        let Some(enemy_idx) = self.enemies.iter().position(|x| x.uid == uid) else {
            return Vec::new();
        };
        let lunatic = difficulty == crate::gamemanager::Difficulty::Lunatic;
        match index {
            0 => {
                // ExInsSetPosToBoss: copy the boss position/velocity/angle.
                let boss_idx = self.nth_boss_index(args[1].max(0) as usize);
                if let Some(boss_idx) = boss_idx {
                    let (blx, bly, bz, bvx, bvy, bvz, bang) = {
                        let b = &mut self.enemies[boss_idx];
                        b.sync_local_from_screen();
                        (b.local_x, b.local_y, b.z, b.vx, b.vy, b.vz, b.angle)
                    };
                    let e = &mut self.enemies[enemy_idx];
                    e.set_local_xy(blx, bly);
                    e.z = bz;
                    e.vx = bvx;
                    e.vy = bvy;
                    e.vz = bvz;
                    e.angle = bang;
                    e.disable_movement = true;
                }
            }
            1 => self.ex_alice_curve(enemy_idx, args[1], lunatic),
            2 => self.ex_turn_bullets_into_other_bullets(enemy_idx, args[1], player_x, player_y, mgr),
            3 => {} // ExInsNoOp
            4 => self.ex_despawn_large_bullet(enemy_idx, mgr),
            5 => {
                // ExInsCopyMainBossMovement: adopt the main boss movement.
                if let Some(boss_idx) = self.nth_boss_index(0) {
                    let (blx, bly, bz, radius, angle_vel) = {
                        let b = &mut self.enemies[boss_idx];
                        b.sync_local_from_screen();
                        (b.local_x, b.local_y, b.z, b.orbit_radius, b.orbit_angle_vel)
                    };
                    let e = &mut self.enemies[enemy_idx];
                    e.set_local_interp_start(blx, bly, bz);
                    e.orbit_radius = radius;
                    e.orbit_angle_vel = angle_vel;
                }
            }
            6 => self.ex_split_bullets_or_shoot_backwards(args[1], lunatic, player_x, player_y, mgr),
            7 => self.ex_reflect_bullets_from_lasers(enemy_idx, mgr),
            8 => self.ex_shoot_bullets_along_laser(enemy_idx, difficulty, mgr),
            9 => {
                // ExInsEffect1eAccel
                self.register_shake(80, 8.0, 0.0);
                if let Ok(mut fx) = crate::effect::global_effects().lock() {
                    fx.modify_effect_1e_acceleration();
                }
            }
            10 => self.ex_youmu_set_game_speed(args[1]),
            11 => self.ex_youmu_restore_game_speed(),
            12 => self.ex_burst_large_bullets(enemy_idx, args[1], difficulty, player_x, player_y, mgr),
            13 => self.ex_youmu_curve_bullets_below(enemy_idx),
            14 => self.ex_youmu_redirect_bullets_to_player(player_x, player_y),
            15 => {
                // ExInsFlashScreen
                self.register_pulse(args[1].max(1), 1, 0xd0cf_cfff);
            }
            16 => self.ex_yuyuko_transform_butterfly_bullets(enemy_idx, player_x, player_y, mgr),
            17 => return self.ex_yuyuko_butterfly_spawn_enemy(enemy_idx),
            18 => self.ex_yuyuko_count_butterfly_bullets(enemy_idx),
            19 => {
                // ExInsYuyukoFadeOutMusic
                if let Ok(mut snd) = global_sound().lock() {
                    snd.fade_out_bgm(3.0);
                }
            }
            20 => {
                // `ExInsYuyukoPlayResurrectionButterflyBgm` (`EnemyEclInstr.cpp:930-936`):
                // play preloaded slot 2 (`bgm/th07_13b.mid`), else fall back to
                // `PlayAudio("bgm/th07_13b.mid")`.
                if let Ok(mut snd) = global_sound().lock()
                    && snd.play_preloaded_bgm(2) != 0 {
                        let _ = snd.load_bgm("bgm/th07_13b.mid");
                    }
            }
            21 => self.ex_burst_large_bullets_2(enemy_idx, args[1], difficulty, player_x, player_y, mgr),
            22 => self.ex_spawn_bullets_with_dir_change(enemy_idx, player_x, player_y, mgr),
            23 => self.ex_spawn_bullets_with_dir_change_2(enemy_idx, player_x, player_y, mgr),
            _ => {}
        }
        Vec::new()
    }

    /// `g_EnemyManager.bosses[idx]`: indexed by `Enemy::bossId`, not by
    /// spawn order (`EnemyManager.cpp:349,545`; `EclManager.cpp:1514`).
    fn nth_boss_index(&self, idx: usize) -> Option<usize> {
        let boss_id = i32::try_from(idx).ok()?;
        self.enemies
            .iter()
            .position(|e| e.is_boss && e.active && e.boss_id == boss_id)
    }

    /// `ExInsAliceCurveBullets` (EX 1): slow every live bullet of the selected
    /// sprite offsets and give it one angular-acceleration command.
    fn ex_alice_curve(&mut self, _enemy_idx: usize, selector: i32, lunatic: bool) {
        self.register_shake(30, 12.0, 0.0);
        self.register_pulse(4, 3, 0x80ff_cfcf);
        let duration = if lunatic { 240 } else { 60 };
        let accel = if lunatic { 1.0 / 190.0 } else { 1.0 / 60.0 };
        let rng = &mut self.rng;
        for b in &mut self.bullets {
            if !b.active
                || b.spawn_state == BulletSpawnState::Despawn
                || b.state2 != 0
            {
                continue;
            }
            let offset = b.sprite_offset;
            if selector == 1 && offset != 8 {
                continue;
            }
            if selector == 2 && offset != 4 {
                continue;
            }
            let sign = match offset {
                2 | 4 => -1.0f32,
                6 | 8 => 1.0f32,
                _ => continue,
            };
            let pi = std::f32::consts::PI;
            let angle = sign * pi / (rng.get_random_f32_in_range(60.0) + 180.0);
            b.speed = 0.3;
            b.commands = [BulletCommand::default(); 6];
            b.commands[0] = BulletCommand {
                speed: accel,
                angle,
                duration,
                loop_count: 0,
                kind: 0x20,
                flag: 0,
            };
            b.more_flags |= 0x20;
            b.cur_cmd = 0;
            b.cmd_states = [BulletCmdState::default(); 5];
            b.state2 = 1;
        }
    }

    /// Flushes bullets spawned by an EX instruction through the same
    /// `clearAllFrames` despawn gate and fixed 1024-slot pool insertion as
    /// `BulletManager::FirePattern` (`bullet.cpp:277-280`).
    fn flush_ex_spawned_bullets(&mut self, mut spawned: Vec<EnemyBullet>, mgr: Option<&AnmManager>) {
        if spawned.is_empty() {
            return;
        }
        if self.screen_clear_time != 0 {
            for b in &mut spawned {
                if b.more_flags & 0x1000 == 0 {
                    enter_bullet_despawn(b, mgr);
                }
            }
        }
        self.insert_spawned_bullets(spawned);
    }

    /// `ExInsTurnBulletsIntoOtherBullets` (EX 2): turns nearby `sprite_offset == 2`
    /// bullets into falling random-angle pairs.
    fn ex_turn_bullets_into_other_bullets(
        &mut self,
        enemy_idx: usize,
        stage_arg: i32,
        player_x: f32,
        player_y: f32,
        mgr: Option<&AnmManager>,
    ) {
        let max_dist = match stage_arg {
            0 => {
                self.register_shake(32, 12.0, 0.0);
                self.register_pulse(4, 1, 0x80cf_cfff);
                128.0
            }
            1 => 192.0,
            2 => 256.0,
            _ => 999.0,
        };
        let (elx, ely) = (self.enemies[enemy_idx].local_x, self.enemies[enemy_idx].local_y);
        let mul = self.effective_framerate_multiplier;
        let pool_blocked = self.prev_bullet_count >= MAX_BULLETS;
        let mut budget = MAX_BULLETS.saturating_sub(
            self.bullets.iter().filter(|b| b.active).count(),
        );
        let mut spawned = Vec::new();
        for b in &mut self.bullets {
            if !b.active
                || b.spawn_state == BulletSpawnState::Despawn
                || b.sprite_offset != 2
            {
                continue;
            }
            let dist = ((elx - b.local_x).powi(2) + (ely - b.local_y).powi(2)).sqrt();
            if dist < max_dist {
                let mut props = Self::ex_bullet_props(
                    mgr,
                    0,
                    6,
                    2,
                    1,
                    0.7,
                    0.0,
                    -std::f32::consts::PI,
                    6,
                    2 | 0x10,
                );
                props.commands[0] = BulletCommand {
                    speed: self.rng.get_random_f32_in_range(0.005) + 0.013,
                    angle: std::f32::consts::FRAC_PI_2,
                    duration: 180,
                    loop_count: 0,
                    kind: 0x10,
                    flag: 0,
                };
                if !pool_blocked && budget > 0 {
                    let before = spawned.len();
                    emit_bullet_props_at_capped_local(
                        b.local_x,
                        b.local_y,
                        &props,
                        player_x - PLAYFIELD_X,
                        player_y - PLAYFIELD_Y,
                        mul,
                        mgr,
                        &mut self.rng,
                        &mut spawned,
                        budget,
                    );
                    budget = budget.saturating_sub(spawned.len() - before);
                }
                b.active = false;
                budget = (budget + 1).min(MAX_BULLETS);
            }
        }
        self.flush_ex_spawned_bullets(spawned, mgr);
    }

    /// `ExInsDespawnLargeBulletAndSavePos` (EX 4): consume the first bullet whose
    /// sprite is at least 60px tall, store its position in context float
    /// vars 1/2 and spawn effect 2 there.
    fn ex_despawn_large_bullet(&mut self, enemy_idx: usize, mgr: Option<&AnmManager>) {
        self.enemies[enemy_idx].vars_f[0] = -999.0;
        let mut saved = None;
        for b in &mut self.bullets {
            if !b.active || b.spawn_state == BulletSpawnState::Despawn {
                continue;
            }
            let tall = bullet_height_px(mgr, b.bullet_type, b.anm_entry, b.sprite_id) >= 60.0;
            if tall {
                saved = Some((b.local_x, b.local_y));
                b.active = false;
                break;
            }
        }
        if let Some((lx, ly)) = saved {
            self.enemies[enemy_idx].vars_f[0] = lx;
            self.enemies[enemy_idx].vars_f[1] = ly;
            let ctx = crate::effect::EffectCtx::default();
            if let Ok(mut fx) = crate::effect::global_effects().lock() {
                fx.spawn_effect(
                    2,
                    [lx, ly, 0.0],
                    1,
                    0xffff_ffff,
                    &mut self.rng,
                    &ctx,
                    mgr,
                );
            }
        }
    }

    /// `ExInsSplitBulletsOrShootBackwards` (EX 6): Prismriver / Alice split
    /// patterns firing 3 backward arrowhead bursts with a 130-frame spawn delay.
    fn ex_split_bullets_or_shoot_backwards(
        &mut self,
        mode: i32,
        lunatic: bool,
        player_x: f32,
        player_y: f32,
        mgr: Option<&AnmManager>,
    ) {
        let mul = self.effective_framerate_multiplier;
        let pool_blocked = self.prev_bullet_count >= MAX_BULLETS;
        let mut budget = MAX_BULLETS.saturating_sub(
            self.bullets.iter().filter(|b| b.active).count(),
        );
        let mut spawned = Vec::new();
        for b in &mut self.bullets {
            if !b.active || b.spawn_state == BulletSpawnState::Despawn {
                continue;
            }
            let matched = (mode == 0 && b.sprite_offset == 6)
                || (mode == 1 && b.sprite_offset == 15)
                || (mode == 2 && b.sprite_offset == 2);
            if !matched {
                continue;
            }
            let back_angle = crate::core::zun_math::reduce_angle(b.angle + std::f32::consts::PI);
            let (count1_first, angle2_first) = if lunatic {
                (2, std::f32::consts::FRAC_PI_2)
            } else {
                (4, std::f32::consts::PI / 6.0)
            };
            let (flags_first, flags_rest, offset) = match mode {
                0 => (0x2002u32, 0x2000u32, 15),
                1 => {
                    if lunatic {
                        (0x2002, 0x2000, 2)
                    } else {
                        (2, 0, 2)
                    }
                }
                2 => (2, 0, 10),
                _ => (2, 0, 15),
            };
            let delay_cmd = BulletCommand {
                speed: 0.0,
                angle: 0.0,
                duration: 130,
                loop_count: 0,
                kind: 0x2000,
                flag: 0,
            };

            let mut props = Self::ex_bullet_props(
                mgr,
                6,
                offset,
                count1_first,
                1,
                b.speed * 1.1,
                back_angle,
                angle2_first,
                1,
                flags_first,
            );
            props.commands[0] = delay_cmd;
            if !pool_blocked && budget > 0 {
                let before = spawned.len();
                emit_bullet_props_at_capped(
                    b.x,
                    b.y,
                    &props,
                    player_x,
                    player_y,
                    mul,
                    mgr,
                    &mut self.rng,
                    &mut spawned,
                    budget,
                );
                budget = budget.saturating_sub(spawned.len() - before);
            }

            props.angle2 = std::f32::consts::PI / 3.0;
            props.flags = flags_rest;
            props.speed1 = b.speed * 0.7;
            props.count1 = 2;
            if !pool_blocked && budget > 0 {
                let before = spawned.len();
                emit_bullet_props_at_capped(
                    b.x,
                    b.y,
                    &props,
                    player_x,
                    player_y,
                    mul,
                    mgr,
                    &mut self.rng,
                    &mut spawned,
                    budget,
                );
                budget = budget.saturating_sub(spawned.len() - before);
            }

            props.speed1 = b.speed * 0.85;
            props.count1 = 1;
            if !pool_blocked && budget > 0 {
                let before = spawned.len();
                emit_bullet_props_at_capped(
                    b.x,
                    b.y,
                    &props,
                    player_x,
                    player_y,
                    mul,
                    mgr,
                    &mut self.rng,
                    &mut spawned,
                    budget,
                );
                budget = budget.saturating_sub(spawned.len() - before);
            }

            b.active = false;
            budget = (budget + 1).min(MAX_BULLETS);
        }
        self.flush_ex_spawned_bullets(spawned, mgr);
    }

    /// Copies bullet-type-5 (shard) sprite/collision template data after an
    /// EX conversion (`bullet->sprites = bulletTypeTemplates[5]`).
    fn convert_bullet_to_shard(b: &mut EnemyBullet, mgr: Option<&AnmManager>) {
        let (anm_entry, base, _) = bullet_type_layout(5);
        let sprite_id = (base + b.sprite_offset).max(0);
        b.bullet_type = 5;
        b.anm_entry = anm_entry;
        b.sprite_id = sprite_id;
        b.base_sprite_id = base;
        b.radius = bullet_graze_radius(mgr, 5, anm_entry, sprite_id);
        let props = BulletProps {
            bullet_type: 5,
            anm_entry,
            sprite_offset: b.sprite_offset,
            sprite_id,
            radius: b.radius,
            ..BulletProps::default()
        };
        let (normal, fast, spawn_normal, slow, donut) = bullet_script_ids(5);
        let mut vm = AnmVm::with_script("etama.anm", normal);
        vm.z_write_disable = true;
        if let Some(mgr) = mgr {
            vm.tick_at_normal_speed(mgr);
        }
        b.vm = vm;
        if b.spawn_vm.is_some() {
            let script = match b.spawn_state {
                BulletSpawnState::SpawningFast => fast,
                BulletSpawnState::SpawningNormal => spawn_normal,
                BulletSpawnState::SpawningSlow => slow,
                BulletSpawnState::Normal | BulletSpawnState::Despawn => normal,
            };
            b.spawn_vm = Some(make_bullet_effect_vm(mgr, &props, script));
        }
        b.despawn_vm = Some(make_bullet_effect_vm(mgr, &props, donut));
    }

    /// `ExInsReflectBulletsFromLasers` (EX 7): reflects bullets crossing an
    /// active/spawning laser perpendicularly and converts them to shards.
    fn ex_reflect_bullets_from_lasers(&mut self, enemy_idx: usize, mgr: Option<&AnmManager>) {
        let timer = self.enemies[enemy_idx].timer;
        let mul = self.effective_framerate_multiplier;
        for (i, laser) in self.lasers.iter().enumerate() {
            if !laser.active || laser.state == LaserState::Despawning {
                continue;
            }
            if timer % 2 != i as i32 {
                continue;
            }
            let size = [laser.end_offset - laser.start_offset, laser.width];
            let lx = laser.x - PLAYFIELD_X;
            let ly = laser.y - PLAYFIELD_Y;
            let center = [
                (laser.end_offset - laser.start_offset) * 0.5 + laser.start_offset + lx,
                ly,
            ];
            let (sine, cosine) = laser.angle.sin_cos();
            for b in &mut self.bullets {
                if !b.active || b.spawn_state == BulletSpawnState::Despawn {
                    continue;
                }
                if !is_point_in_rotated_rect(
                    [b.local_x, b.local_y],
                    center,
                    size,
                    [lx, ly],
                    sine,
                    cosine,
                ) {
                    continue;
                }
                if b.state2 > 0 {
                    b.state2 -= 1;
                }
                if b.state2 == 0 {
                    if b.speed > 0.5 {
                        b.speed -= 0.1;
                    }
                    let dot = cosine * b.vy + sine * b.vx;
                    let delta = if dot >= 0.0 {
                        std::f32::consts::FRAC_PI_2
                    } else {
                        -std::f32::consts::FRAC_PI_2
                    };
                    b.angle = crate::core::zun_math::reduce_angle(laser.angle + delta);
                    b.vx = b.angle.cos() * b.speed * mul;
                    b.vy = b.angle.sin() * b.speed * mul;
                    b.state2 = 10;
                    Self::convert_bullet_to_shard(b, mgr);
                }
            }
        }
    }

    /// `ExInsShootBulletsAlongLaser` (EX 8): redirects bullets touching a laser
    /// perpendicular to its axis, randomises speed by difficulty, and swaps to shards.
    fn ex_shoot_bullets_along_laser(
        &mut self,
        enemy_idx: usize,
        difficulty: crate::gamemanager::Difficulty,
        mgr: Option<&AnmManager>,
    ) {
        let timer = self.enemies[enemy_idx].timer;
        let hard_plus = (difficulty as u8) >= (crate::gamemanager::Difficulty::Hard as u8);
        for (i, laser) in self.lasers.iter().enumerate() {
            if !laser.active || laser.state == LaserState::Despawning {
                continue;
            }
            if timer % 3 != (i as i32) % 3 {
                continue;
            }
            let size = [laser.end_offset - laser.start_offset, laser.width * 1.5];
            let lx = laser.x - PLAYFIELD_X;
            let ly = laser.y - PLAYFIELD_Y;
            let center = [
                (laser.end_offset - laser.start_offset) * 0.5 + laser.start_offset + lx,
                ly,
            ];
            let (sine, cosine) = laser.angle.sin_cos();
            let dir_x = -sine;
            let dir_y = cosine;
            for b in &mut self.bullets {
                if !b.active
                    || b.spawn_state == BulletSpawnState::Despawn
                    || b.state2 == (i as i32) + 1
                    || b.state2 < 0
                {
                    continue;
                }
                if !is_point_in_rotated_rect(
                    [b.local_x, b.local_y],
                    center,
                    size,
                    [lx, ly],
                    sine,
                    cosine,
                ) {
                    continue;
                }
                if hard_plus {
                    b.speed *= self.rng.get_random_f32_in_range(0.4) + 0.8;
                } else {
                    b.speed *= self.rng.get_random_f32_in_range(0.3) + 0.7;
                }
                let dot = dir_x * b.vx + dir_y * b.vy;
                let (nx, ny) = if dot >= 0.0 {
                    (dir_x, dir_y)
                } else {
                    (-dir_x, -dir_y)
                };
                b.angle = ny.atan2(nx);
                b.vx = b.angle.cos() * b.speed;
                b.vy = b.angle.sin() * b.speed;
                Self::convert_bullet_to_shard(b, mgr);
                b.state2 = if hard_plus { (i as i32) + 1 } else { -1 };
            }
        }
    }

    /// `ExInsYoumuSetGameSpeed` (EX 10): slows bullets by `1 / divisor` and turns
    /// arrowhead bullets (`96..=111`) white (`111`).
    fn ex_youmu_set_game_speed(&mut self, divisor: i32) {
        let denom = divisor.max(1) as f32;
        self.effective_framerate_multiplier = 1.0 / denom;
        crate::timer::set_game_speed(self.effective_framerate_multiplier);
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            fx.framerate_multiplier = self.effective_framerate_multiplier;
        }
        crate::stage::set_spellcard_vm_interrupts(2);
        let mul = self.effective_framerate_multiplier;
        for b in &mut self.bullets {
            if !b.active {
                continue;
            }
            b.vx *= mul;
            b.vy *= mul;
            b.base_sprite_id = b.sprite_id;
            if b.anm_entry == 0 && (96..=111).contains(&b.sprite_id) {
                b.sprite_id = 111;
            }
        }
    }

    /// `ExInsYoumuRestoreGameSpeed` (EX 11): restores bullet speeds and arrowhead
    /// colours after Youmu's slow-motion slash.
    fn ex_youmu_restore_game_speed(&mut self) {
        let inv = 1.0 / self.effective_framerate_multiplier.max(1e-4);
        for b in &mut self.bullets {
            if !b.active {
                continue;
            }
            b.vx *= inv;
            b.vy *= inv;
            if b.anm_entry == 0 && (96..=111).contains(&b.sprite_id) {
                b.sprite_id = b.base_sprite_id;
            }
        }
        self.effective_framerate_multiplier = 1.0;
        crate::timer::set_game_speed(1.0);
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            fx.framerate_multiplier = 1.0;
        }
        crate::stage::set_spellcard_vm_interrupts(1);
    }

    /// `ExInsBurstLargeBullets` (EX 12): shatters large bullets near the enemy's
    /// Y coordinate into accelerating fragments.
    fn ex_burst_large_bullets(
        &mut self,
        enemy_idx: usize,
        dir_arg: i32,
        difficulty: crate::gamemanager::Difficulty,
        player_x: f32,
        player_y: f32,
        mgr: Option<&AnmManager>,
    ) {
        self.register_pulse(8, 1, 0x50cf_cfff);
        let num_bullets = match difficulty {
            crate::gamemanager::Difficulty::Easy => 10,
            crate::gamemanager::Difficulty::Normal => 18,
            crate::gamemanager::Difficulty::Hard => 22,
            _ => 25,
        };
        let band = if (difficulty as u8) < (crate::gamemanager::Difficulty::Hard as u8) {
            64.0
        } else {
            48.0
        };
        let ey = self.enemies[enemy_idx].y;
        let mul = self.effective_framerate_multiplier;
        let pi = std::f32::consts::PI;
        let pool_blocked = self.prev_bullet_count >= MAX_BULLETS;
        let mut budget = MAX_BULLETS.saturating_sub(
            self.bullets.iter().filter(|b| b.active).count(),
        );
        let mut spawned = Vec::new();
        for b in &mut self.bullets {
            if !b.active {
                continue;
            }
            let h = bullet_height_px(mgr, b.bullet_type, b.anm_entry, b.sprite_id);
            if h > 48.0 && b.y > ey - band && b.y < ey + band {
                for j in 0..num_bullets {
                    let ox = b.x + self.rng.get_random_f32_in_range(32.0) - 16.0;
                    let oy = b.y + self.rng.get_random_f32_in_range(32.0) - 16.0;
                    let (btype, boff) = match self.rng.get_random_u16() % 3 {
                        0 => (0, 2),
                        1 => (3, 2),
                        _ => (7, 1),
                    };
                    let angle1 = if dir_arg == 0 {
                        self.rng.get_random_f32_in_range(1.5 * pi) - pi * 0.5
                    } else {
                        crate::core::zun_math::reduce_angle(
                            self.rng.get_random_f32_in_range(1.5 * pi) + pi * 0.25,
                        )
                    };
                    let flags = if (j & 1) != 0 { 2 | 0x20 } else { 0x20 };
                    let mut props = Self::ex_bullet_props(
                        mgr, btype, boff, 1, 1, 0.1, angle1, 0.0, 1, flags,
                    );
                    props.commands[0] = BulletCommand {
                        speed: self.rng.get_random_f32_in_range(0.008) + 0.01,
                        angle: 0.0,
                        duration: 100,
                        loop_count: 0,
                        kind: 0x20,
                        flag: 0,
                    };
                    if !pool_blocked && budget > 0 {
                        let before = spawned.len();
                        emit_bullet_props_at_capped(
                            ox,
                            oy,
                            &props,
                            player_x,
                            player_y,
                            mul,
                            mgr,
                            &mut self.rng,
                            &mut spawned,
                            budget,
                        );
                        budget = budget.saturating_sub(spawned.len() - before);
                    }
                }
                b.active = false;
                budget = (budget + 1).min(MAX_BULLETS);
            }
        }
        self.flush_ex_spawned_bullets(spawned, mgr);
    }

    /// `ExInsYoumuCurveBulletsBelow` (EX 13): curves `state2 == 0` bullets in a
    /// vertical strip directly below the enemy.
    fn ex_youmu_curve_bullets_below(&mut self, enemy_idx: usize) {
        let (elx, ely) = (self.enemies[enemy_idx].local_x, self.enemies[enemy_idx].local_y);
        let pi = std::f32::consts::PI;
        for b in &mut self.bullets {
            if !b.active {
                continue;
            }
            if b.state2 == 0
                && b.local_y > ely
                && b.local_y < 352.0
                && b.local_x > elx - 16.0
                && b.local_x < elx + 16.0
            {
                let ang_vel = if (b.slot & 1) != 0 {
                    pi / 60.0
                } else {
                    -pi / 60.0
                };
                b.commands[0] = BulletCommand {
                    speed: -b.speed / 180.0,
                    angle: ang_vel,
                    duration: 160,
                    loop_count: 0,
                    kind: 0x20,
                    flag: 0,
                };
                b.more_flags |= 0x20;
                b.cur_cmd = 0;
                b.state2 = 1;
            }
        }
    }

    /// `ExInsYoumuRedirectBulletsToPlayer` (EX 14): accelerates all `state2 == 1`
    /// bullets directly toward the player.
    fn ex_youmu_redirect_bullets_to_player(&mut self, player_x: f32, player_y: f32) {
        self.register_pulse(16, 1, 0x50cf_cfff);
        let plx = player_x - PLAYFIELD_X;
        let ply = player_y - PLAYFIELD_Y;
        for b in &mut self.bullets {
            if !b.active || b.state2 != 1 {
                continue;
            }
            let ang = (ply - b.local_y).atan2(plx - b.local_x);
            b.commands[0] = BulletCommand {
                speed: 2.0 / 75.0,
                angle: ang,
                duration: 90,
                loop_count: 0,
                kind: 0x10,
                flag: 0,
            };
            b.commands[1] = BulletCommand::default();
            b.more_flags |= 0x10;
            b.cur_cmd = 0;
            b.state2 = 2;
        }
    }

    /// `ExInsYuyukoTransformButterflyBullets` (EX 16): spawns a 5-way backward
    /// spread from every live butterfly bullet (`120..=127`).
    fn ex_yuyuko_transform_butterfly_bullets(
        &mut self,
        enemy_idx: usize,
        player_x: f32,
        player_y: f32,
        mgr: Option<&AnmManager>,
    ) {
        let speed1 = self.enemies[enemy_idx].vars_f[1];
        let mul = self.effective_framerate_multiplier;
        let pool_blocked = self.prev_bullet_count >= MAX_BULLETS;
        let mut budget = MAX_BULLETS.saturating_sub(
            self.bullets.iter().filter(|b| b.active).count(),
        );
        let mut spawned = Vec::new();
        for b in &self.bullets {
            if !b.active || b.state2 != 0 {
                continue;
            }
            if b.anm_entry == 0 && (120..=127).contains(&b.sprite_id) {
                let props = Self::ex_bullet_props(
                    mgr,
                    0,
                    6,
                    5,
                    1,
                    speed1,
                    crate::core::zun_math::reduce_angle(b.angle + std::f32::consts::PI),
                    std::f32::consts::PI / 8.0,
                    1,
                    2,
                );
                if !pool_blocked && budget > 0 {
                    let before = spawned.len();
                    emit_bullet_props_at_capped(
                        b.x,
                        b.y,
                        &props,
                        player_x,
                        player_y,
                        mul,
                        mgr,
                        &mut self.rng,
                        &mut spawned,
                        budget,
                    );
                    budget = budget.saturating_sub(spawned.len() - before);
                }
            }
        }
        self.flush_ex_spawned_bullets(spawned, mgr);
    }

    /// `ExInsYuyukoButterflySpawnEnemy` (EX 17, `unsorted417af0.cpp:650-682`):
    /// turns light-blue butterflies (`124`) into child enemies via
    /// `EnemyManager::SpawnWithVars(sub_id + 1, pos, 1, -2, 10, &childVars)`
    /// and clears other butterflies.
    fn ex_yuyuko_butterfly_spawn_enemy(&mut self, enemy_idx: usize) -> Vec<PendingEnemySpawn> {
        self.register_pulse(12, 1, 0x80cf_cfff);
        let (next_sub, vars_i, vars_f, vars_f2, vars_i3, vars_f3) = {
            let e = &self.enemies[enemy_idx];
            (
                e.sub_id.unwrap_or(0) + 1,
                e.vars_i,
                e.vars_f,
                e.vars_f2,
                e.vars_i3,
                e.vars_f3,
            )
        };
        let mut angle_offset = -std::f32::consts::PI;
        let mut spawns = Vec::new();
        for b in &mut self.bullets {
            if !b.active {
                continue;
            }
            if b.state2 == 0 && b.anm_entry == 0 && b.sprite_id == 124 {
                let mut child_f = vars_f;
                child_f[0] = b.angle;
                child_f[7] = angle_offset;
                angle_offset += std::f32::consts::FRAC_PI_4;
                spawns.push(PendingEnemySpawn {
                    sub_id: next_sub,
                    x: b.local_x,
                    y: b.local_y,
                    z: 0.1,
                    life: Some(1),
                    item_drop: -2,
                    score: Some(10),
                    mirror: false,
                    mirror_after_core: false,
                    reapply_life: true,
                    args: Some(EclArgsSnapshot {
                        vars_i,
                        vars_f: child_f,
                        vars_f2,
                        vars_i3,
                        vars_f3,
                    }),
                });
                b.active = false;
            } else if b.anm_entry == 0 && (120..=127).contains(&b.sprite_id) {
                b.active = false;
            }
        }
        spawns
    }

    /// `ExInsYuyukoCountButterflyBullets` (EX 18): counts active light-blue
    /// butterfly bullets (`124`) into `enemy.vars_i[0]`.
    fn ex_yuyuko_count_butterfly_bullets(&mut self, enemy_idx: usize) {
        let count = self
            .bullets
            .iter()
            .filter(|b| b.active && b.state2 == 0 && b.anm_entry == 0 && b.sprite_id == 124)
            .count() as i32;
        self.enemies[enemy_idx].vars_i[0] = count;
    }

    /// `ExInsBurstLargeBullets2` (EX 21): shatters large bullets within
    /// `128` (Hard) / `180` px vertically into 15 accelerating fragments.
    fn ex_burst_large_bullets_2(
        &mut self,
        enemy_idx: usize,
        dir_arg: i32,
        difficulty: crate::gamemanager::Difficulty,
        player_x: f32,
        player_y: f32,
        mgr: Option<&AnmManager>,
    ) {
        self.register_pulse(8, 1, 0x50cf_cfff);
        let trigger_h = if difficulty == crate::gamemanager::Difficulty::Hard {
            128.0
        } else {
            180.0
        };
        let ey = self.enemies[enemy_idx].y;
        let mul = self.effective_framerate_multiplier;
        let pi = std::f32::consts::PI;
        let pool_blocked = self.prev_bullet_count >= MAX_BULLETS;
        let mut budget = MAX_BULLETS.saturating_sub(
            self.bullets.iter().filter(|b| b.active).count(),
        );
        let mut spawned = Vec::new();
        for b in &mut self.bullets {
            if !b.active {
                continue;
            }
            let h = bullet_height_px(mgr, b.bullet_type, b.anm_entry, b.sprite_id);
            if h > 48.0 && ey - trigger_h < b.y && b.y < ey + trigger_h {
                for _ in 0..15 {
                    let ox = b.x + self.rng.get_random_f32_in_range(32.0) - 16.0;
                    let oy = b.y + self.rng.get_random_f32_in_range(32.0) - 16.0;
                    let (btype, boff) = match self.rng.get_random_u16() % 3 {
                        0 => (0, 4),
                        1 => (3, 4),
                        _ => (7, 2),
                    };
                    let angle1 = if dir_arg == 0 {
                        self.rng.get_random_f32_in_range(1.5 * pi) - pi * 0.5
                    } else {
                        crate::core::zun_math::reduce_angle(
                            self.rng.get_random_f32_in_range(1.5 * pi) + pi * 0.25,
                        )
                    };
                    let mut props = Self::ex_bullet_props(
                        mgr, btype, boff, 1, 1, 0.1, angle1, 0.0, 1, 0x20,
                    );
                    props.commands[0] = BulletCommand {
                        speed: self.rng.get_random_f32_in_range(0.008) + 0.01,
                        angle: 0.0,
                        duration: 100,
                        loop_count: 0,
                        kind: 0x20,
                        flag: 0,
                    };
                    if !pool_blocked && budget > 0 {
                        let before = spawned.len();
                        emit_bullet_props_at_capped(
                            ox,
                            oy,
                            &props,
                            player_x,
                            player_y,
                            mul,
                            mgr,
                            &mut self.rng,
                            &mut spawned,
                            budget,
                        );
                        budget = budget.saturating_sub(spawned.len() - before);
                    }
                }
                b.active = false;
                budget = (budget + 1).min(MAX_BULLETS);
            }
        }
        self.flush_ex_spawned_bullets(spawned, mgr);
    }

    /// `ExInsSpawnBulletsWithDirChange` (EX 22): Ran / Yukari orb emitters
    /// spawning aimed dir-change bullets from large orbs (`y < 320`, `h > 60`).
    fn ex_spawn_bullets_with_dir_change(
        &mut self,
        enemy_idx: usize,
        player_x: f32,
        player_y: f32,
        mgr: Option<&AnmManager>,
    ) {
        let timer = self.enemies[enemy_idx].timer;
        if timer % 3 == 0 {
            return;
        }
        let timer_mod_2 = timer % 2;
        let mul = self.effective_framerate_multiplier;
        let pool_blocked = self.prev_bullet_count >= MAX_BULLETS;
        let mut budget = MAX_BULLETS.saturating_sub(
            self.bullets.iter().filter(|b| b.active).count(),
        );
        let mut spawned = Vec::new();
        for b in &self.bullets {
            if !b.active || (b.ex_flags & 0x40) != 0 || (b.y - PLAYFIELD_Y) >= 320.0 {
                continue;
            }
            let h = bullet_height_px(mgr, b.bullet_type, b.anm_entry, b.sprite_id);
            if h <= 60.0 {
                continue;
            }
            let btype = if timer_mod_2 != 0 { 1 } else { 3 };
            let boff = if b.sprite_offset == 1 { 6 } else { 2 };
            let angle1 = self.rng.get_random_f32_in_range(std::f32::consts::TAU)
                - std::f32::consts::PI;
            let speed1 = if timer_mod_2 != 0 { 1.2 } else { 0.8 };
            let count1 = if timer_mod_2 != 0 { 1 } else { 2 };
            let flags = if timer_mod_2 != 0 { 0x208 | 0x80 } else { 0x208 };
            let mut props = Self::ex_bullet_props(
                mgr,
                btype,
                boff,
                count1,
                1,
                speed1,
                angle1,
                -std::f32::consts::PI,
                3,
                flags,
            );
            if timer_mod_2 != 0 {
                props.commands[0] = BulletCommand {
                    speed: 0.0,
                    angle: 3.1,
                    duration: 60,
                    loop_count: 1,
                    kind: 0x80,
                    flag: 0,
                };
            }
            if !pool_blocked && budget > 0 {
                let before = spawned.len();
                emit_bullet_props_at_capped(
                    b.x,
                    b.y,
                    &props,
                    player_x,
                    player_y,
                    mul,
                    mgr,
                    &mut self.rng,
                    &mut spawned,
                    budget,
                );
                budget = budget.saturating_sub(spawned.len() - before);
            }
        }
        self.flush_ex_spawned_bullets(spawned, mgr);
    }

    /// `ExInsSpawnBulletsWithDirChange2` (EX 23): Phantasm Yukari variant of EX 22.
    fn ex_spawn_bullets_with_dir_change_2(
        &mut self,
        enemy_idx: usize,
        player_x: f32,
        player_y: f32,
        mgr: Option<&AnmManager>,
    ) {
        let timer = self.enemies[enemy_idx].timer;
        if timer % 3 == 2 {
            return;
        }
        let timer_mod_3 = timer % 3;
        let mul = self.effective_framerate_multiplier;
        let pool_blocked = self.prev_bullet_count >= MAX_BULLETS;
        let mut budget = MAX_BULLETS.saturating_sub(
            self.bullets.iter().filter(|b| b.active).count(),
        );
        let mut spawned = Vec::new();
        for b in &self.bullets {
            if !b.active || (b.ex_flags & 0x40) != 0 || (b.y - PLAYFIELD_Y) >= 320.0 {
                continue;
            }
            let h = bullet_height_px(mgr, b.bullet_type, b.anm_entry, b.sprite_id);
            if h <= 60.0 {
                continue;
            }
            let btype = if timer_mod_3 != 0 { 1 } else { 3 };
            let boff = if b.sprite_offset == 2 { 10 } else { 13 };
            let angle1 = self.rng.get_random_f32_in_range(std::f32::consts::TAU)
                - std::f32::consts::PI;
            let speed1 = if timer_mod_3 != 0 { 1.2 } else { 0.8 };
            let flags = if timer_mod_3 != 0 { 0x208 | 0x80 } else { 0x208 };
            let mut props = Self::ex_bullet_props(
                mgr,
                btype,
                boff,
                1,
                1,
                speed1,
                angle1,
                -std::f32::consts::PI,
                3,
                flags,
            );
            if timer_mod_3 != 0 {
                props.commands[0] = BulletCommand {
                    speed: 0.0,
                    angle: 2.9,
                    duration: 40,
                    loop_count: 1,
                    kind: 0x80,
                    flag: 0,
                };
            }
            if !pool_blocked && budget > 0 {
                let before = spawned.len();
                emit_bullet_props_at_capped(
                    b.x,
                    b.y,
                    &props,
                    player_x,
                    player_y,
                    mul,
                    mgr,
                    &mut self.rng,
                    &mut spawned,
                    budget,
                );
                budget = budget.saturating_sub(spawned.len() - before);
            }
        }
        self.flush_ex_spawned_bullets(spawned, mgr);
    }

    /// `Enemy::UpdateEffects`: keeps the owned effects attached to the enemy.
    fn update_enemy_effects(e: &mut Enemy) {
        if e.effects_num == 0 {
            return;
        }
        let pos = [e.x - PLAYFIELD_X, e.y - PLAYFIELD_Y, e.z];
        let visible = !e.hidden;
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            for i in 0..e.effects_num {
                let Some(slot) = e.effects[i] else { continue };
                if let Some(effect) = fx.effect_mut(slot) {
                    effect.vm.active = visible;
                    effect.emitter_pos = pos;
                    if effect.radius < e.effect_distance {
                        effect.radius += 0.3;
                    }
                    effect.angle_vel = crate::core::zun_math::reduce_angle(
                        effect.angle_vel + std::f32::consts::PI / 100.0,
                    );
                }
            }
        }
    }

    /// `Enemy::ResetEffectArray`: fades the owned effects out and drops the ring.
    fn reset_enemy_effects(e: &mut Enemy) {
        if e.effects_num == 0 && e.special_effect.is_none() {
            e.effects = [None; 24];
            e.effects_num = 0;
            return;
        }
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            for slot in e.effects.iter().take(e.effects_num).flatten() {
                if let Some(effect) = fx.effect_mut(*slot) {
                    effect.is_fading_out = true;
                }
            }
            if let Some(slot) = e.special_effect.take() {
                fx.clear_effect(slot);
            }
        }
        e.effects = [None; 24];
        e.effects_num = 0;
    }

    fn snapshot_ecl_args(e: &Enemy) -> EclArgsSnapshot {
        EclArgsSnapshot {
            vars_i: e.vars_i,
            vars_f: e.vars_f,
            vars_f2: e.vars_f2,
            vars_i3: e.vars_i3,
            vars_f3: e.vars_f3,
        }
    }

    fn apply_ecl_args(e: &mut Enemy, args: EclArgsSnapshot) {
        e.vars_i = args.vars_i;
        e.vars_f = args.vars_f;
        e.vars_f2 = args.vars_f2;
        e.vars_i3 = args.vars_i3;
        e.vars_f3 = args.vars_f3;
    }

    fn push_ecl_frame(e: &mut Enemy, sub_id: usize, pc: usize, time: i32) {
        if e.call_stack.len() < 15 {
            let args = Self::snapshot_ecl_args(e);
            e.call_stack.push(EclCallFrame {
                sub_id,
                pc,
                time,
                time_sub: e.ecl_time_sub,
                wait_timer: e.wait_timer,
                wait_timer_sub: e.wait_timer_sub,
                args,
                interps: e.interps,
                persistent_ex: e.persistent_ex,
                laser_not_in_use: e.laser_not_in_use,
                is_periodic_sub: e.is_periodic_sub,
            });
        }
    }

    fn restore_ecl_frame(e: &mut Enemy, frame: EclCallFrame) {
        e.sub_id = Some(frame.sub_id);
        e.pc = frame.pc;
        e.ecl_time = frame.time;
        e.ecl_time_sub = frame.time_sub;
        e.wait_timer = frame.wait_timer;
        e.wait_timer_sub = frame.wait_timer_sub;
        Self::apply_ecl_args(e, frame.args);
        e.interps = frame.interps;
        e.persistent_ex = frame.persistent_ex;
        e.laser_not_in_use = frame.laser_not_in_use;
        e.is_periodic_sub = frame.is_periodic_sub;
    }

    fn copy_global_vars_to_locals(e: &mut Enemy) {
        if let Ok(g) = e.ecl_globals.lock() {
            e.vars_i3 = g.ints;
            e.vars_f3 = g.floats;
        }
    }

    /// Executes one frame of an enemy's `.ecl` subroutine instructions.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    fn run_enemy_ecl(
        e: &mut Enemy,
        ecl: &EclFile,
        enm_anm: &str,
        mgr: Option<&AnmManager>,
        player_x: f32,
        player_y: f32,
        state: &mut GameState,
        rng: &mut Rng,
        out: &mut EclStepOutputs,
        boss_views: &[Option<EclVarsView>],
        bomb_in_use: bool,
        framerate_mul: f32,
        player_z: f32,
    ) {
        let _ = Self::run_enemy_ecl_from(
            e,
            ecl,
            enm_anm,
            mgr,
            player_x - PLAYFIELD_X,
            player_y - PLAYFIELD_Y,
            state,
            rng,
            out,
            boss_views,
            bomb_in_use,
            framerate_mul,
            player_z,
            false,
        );
    }

    /// `run_enemy_ecl` with `resume = true` when continuing a context paused
    /// at `ECL_SPAWN_ENEMY_ABS/REL` so the child core can run synchronously
    /// before the parent resumes (C++ `SpawnEnemyEx` calls `RunEcl` inline).
    #[allow(clippy::too_many_arguments)]
    fn run_enemy_ecl_from(
        e: &mut Enemy,
        ecl: &EclFile,
        enm_anm: &str,
        mgr: Option<&AnmManager>,
        player_x: f32,
        player_y: f32,
        state: &mut GameState,
        rng: &mut Rng,
        out: &mut EclStepOutputs,
        boss_views: &[Option<EclVarsView>],
        bomb_in_use: bool,
        framerate_mul: f32,
        player_z: f32,
        resume: bool,
    ) -> bool {
        e.sync_local_from_screen();
        // `g_GameManager.difficultyMask` is `1 << difficulty` and an instruction
        // is *skipped* when the bit for the current difficulty is set
        // (`skipInstrOnDifficulty & difficultyMask != 0`).
        let diff_mask = 1u8 << (state.difficulty as u8);
        // C++ `RunEcl` has no per-frame instruction budget: same-time loops
        // (`DEC_JUMP` resetting time to 0) and nested subroutines can execute
        // well over a hundred instructions in one frame (Stage 3 Alice's
        // `sub14 -> sub15 -> sub16` chain does). Keep a generous safety bound
        // so malformed synthetic scripts cannot hang the loop.
        let mut steps = 0usize;
        // `enemyscript.cpp:868`: `restart:` runs on initial entry and after
        // `case 41` (`SUB_CALL`), `case 42` (`SUB_RET`), and `case 109`
        // (`interrupt:`), ticking `periodicSubTimer` each time through.
        let mut at_restart = !resume;

        while steps < 16_384 {
            if at_restart {
                at_restart = false;
                // `enemyscript.cpp:870-873` & `1603-1614`: dispatch any
                // pending interrupt armed by timeline opcode 10 or
                // `ECL_SET_BOSS_RUN_INTERRUPT` (145), then jump back to
                // `restart:` so `periodicSubTimer` still ticks.
                if e.run_interrupt >= 0 {
                    let slot = (e.run_interrupt as usize).min(e.interrupts.len() - 1);
                    let target = e.interrupts[slot];
                    e.run_interrupt = -1;
                    if target >= 0 && (target as usize) < ecl.subs.len() {
                        if !e.no_stack_ret
                            && let Some(cur_sub) = e.sub_id {
                                // `EclManager.cpp:1682`: the interrupt saves the
                                // context *after* advancing past the pending instruction.
                                Self::push_ecl_frame(e, cur_sub, e.pc + 1, e.ecl_time);
                            }
                        e.sub_id = Some(target as usize);
                        e.pc = 0;
                        e.ecl_time = 0;
                        e.ecl_time_sub = 0.0;
                        e.wait_timer = 0;
                        e.wait_timer_sub = 0.0;
                    }
                    at_restart = true;
                    continue;
                }

                // `ECL_SET_PERIODIC_CALLBACK` (144): every `periodic_timer` frames
                // the configured sub runs in place of the main script
                // (`enemyscript.cpp:874-889`). Because `case 42` (`SUB_RET`) jumps
                // to `restart:`, returning from the periodic sub ticks
                // `periodicSubTimer` to 1 on the same frame.
                if let Some(sub) = e.periodic_sub {
                    crate::timer::tick_timer(
                        &mut e.periodic_counter,
                        &mut e.periodic_counter_sub,
                        framerate_mul,
                    );
                    if e.periodic_counter >= e.periodic_timer {
                        e.periodic_counter = 0;
                        e.periodic_counter_sub = 0.0;
                        if let Some(cur_sub) = e.sub_id {
                            Self::push_ecl_frame(e, cur_sub, e.pc, e.ecl_time);
                            let args = e.saved_ecl_args;
                            Self::apply_ecl_args(e, args);
                            e.sub_id = Some(sub);
                            e.pc = 0;
                            e.ecl_time = 0;
                            e.ecl_time_sub = 0.0;
                            e.wait_timer = 0;
                            e.wait_timer_sub = 0.0;
                            e.is_periodic_sub = true;
                        }
                    }
                }
            }
            // `EclManager.cpp:927-935`: the wait timer is tested before every
            // instruction. The original decrements both waitTimer and time and
            // jumps to `exit`, whose trailing `time++` cancels the decrement.
            if e.wait_timer > 0 {
                crate::timer::sub_timer_one(
                    &mut e.wait_timer,
                    &mut e.wait_timer_sub,
                    framerate_mul,
                );
                crate::timer::sub_timer_one(
                    &mut e.ecl_time,
                    &mut e.ecl_time_sub,
                    framerate_mul,
                );
                break;
            }
            let Some(sub_id) = e.sub_id else {
                break;
            };
            let Some(instrs) = ecl.subs.get(sub_id) else {
                break;
            };
            if e.pc >= instrs.len() {
                if let Some(frame) = e.call_stack.pop() {
                    // Scripts without an explicit ECL_SUB_RET (synthetic tests
                    // and malformed tails) return to the caller's instruction
                    // stream while keeping the writes to locals.
                    if e.is_periodic_sub {
                        e.saved_ecl_args = Self::snapshot_ecl_args(e);
                        e.is_periodic_sub = false;
                    }
                    e.sub_id = Some(frame.sub_id);
                    e.pc = frame.pc;
                    e.ecl_time = frame.time;
                    e.wait_timer = frame.wait_timer;
                    continue;
                }
                break;
            }
            let ins = &instrs[e.pc];
            // `EclManager.cpp:936`: instructions only execute on their exact
            // time; otherwise `RunEcl` exits and the trailing `time++` waits
            // for the next frame.
            if ins.time as i32 != e.ecl_time {
                break;
            }
            steps += 1;

            // `EclManager.cpp:938`:
            // `if ((instr->skipInstrOnDifficulty & g_GameManager.difficultyMask) == 0) goto skip;`
            if (ins.difficulty_mask & diff_mask) == 0 {
                e.pc += 1;
                continue;
            }

            let resolve_i = |enemy: &Enemy, idx: usize, rng: &mut Rng| -> i32 {
                let raw = ins.arg_i32(idx);
                if (ins.param_mask & (1 << idx)) == 0 {
                    return raw;
                }
                Self::ecl_int_var(enemy, raw, state, rng, player_x, player_y, player_z)
            };
            // `EclManager.cpp:328`: float variable IDs are encoded as `f32` (e.g. `10004.0f`).
            let float_var_id = |idx: usize| -> i32 { Self::float_var_id_at(ins, idx) };
            let resolve_f = |enemy: &Enemy, idx: usize, rng: &mut Rng| -> f32 {
                if (ins.param_mask & (1 << idx)) == 0 {
                    return ins.arg_f32(idx);
                }
                Self::ecl_float_var(enemy, float_var_id(idx), state, player_x, player_y, player_z, rng)
            };

            let cur_off = ins.byte_offset;
            match ins.id {
                1 => {
                    e.active = false;
                    return false;
                }
                2 => {
                    // ECL_JUMP: arg0 = new_time, arg1 = relative byte offset
                    let new_time = ins.arg_i32(0);
                    let rel = ins.arg_i32(1);
                    Self::jump_by_offset(e, instrs, cur_off, rel, new_time);
                    continue;
                }
                3 => {
                    // ECL_DEC_JUMP: decrement the int variable named by arg2;
                    // fall through to ECL_JUMP while it stays above zero.
                    let var = ins.arg_i32(2);
                    let cur = Self::get_int_var_value(e, var).wrapping_sub(1);
                    Self::set_int_var(e, var, cur);
                    if cur > 0 {
                        let new_time = ins.arg_i32(0);
                        let rel = ins.arg_i32(1);
                        Self::jump_by_offset(e, instrs, cur_off, rel, new_time);
                        continue;
                    }
                }
                4 => {
                    let var = ins.arg_i32(0);
                    let val = resolve_i(e, 1, rng);
                    Self::set_int_var(e, var, val);
                }
                5 => {
                    let var = float_var_id(0);
                    let val = resolve_f(e, 1, rng);
                    Self::set_float_var(e, var, val);
                }
                6 => {
                    // ECL_RAND
                    let var = ins.arg_i32(0);
                    let max = resolve_i(e, 1, rng) as u32;
                    Self::set_int_var(e, var, rng.get_random_u32_in_range(max) as i32);
                }
                7 => {
                    // ECL_RAND_ADD
                    let var = ins.arg_i32(0);
                    let max = resolve_i(e, 1, rng) as u32;
                    let base = resolve_i(e, 2, rng);
                    Self::set_int_var(e, var, base + rng.get_random_u32_in_range(max) as i32);
                }
                8 => {
                    // ECL_RAND_FLOAT
                    let var = float_var_id(0);
                    let max = resolve_f(e, 1, rng);
                    Self::set_float_var(e, var, rng.get_random_f32() * max);
                }
                9 => {
                    // ECL_RAND_FLOAT_ADD (`EclManager.cpp`): destination var ID may be f32-encoded.
                    let var = float_var_id(0);
                    let max = resolve_f(e, 1, rng);
                    let base = resolve_f(e, 2, rng);
                    Self::set_float_var(e, var, base + rng.get_random_f32() * max);
                }
                10 => {
                    let var = ins.arg_i32(0);
                    let mag = resolve_i(e, 1, rng);
                    let sign = if (rng.get_random_u16() & 1) != 0 { 1 } else { -1 };
                    Self::set_int_var(e, var, sign * mag);
                }
                11 => {
                    let var = float_var_id(0);
                    let mag = resolve_f(e, 1, rng);
                    let sign = if (rng.get_random_u16() & 1) != 0 { 1.0 } else { -1.0 };
                    Self::set_float_var(e, var, sign * mag);
                }
                12..=16 => {
                    let var = ins.arg_i32(0);
                    let a = resolve_i(e, 1, rng);
                    let b = resolve_i(e, 2, rng);
                    let res = match ins.id {
                        12 => a.wrapping_add(b),
                        13 => a.wrapping_sub(b),
                        14 => a.wrapping_mul(b),
                        15 => if b != 0 { a / b } else { 0 },
                        _ => if b != 0 { a % b } else { 0 },
                    };
                    Self::set_int_var(e, var, res);
                }
                17 => {
                    // ECL_INC: increment the int variable named by arg0.
                    let var = ins.arg_i32(0);
                    let cur = Self::get_int_var_value(e, var).wrapping_add(1);
                    Self::set_int_var(e, var, cur);
                }
                18 => {
                    // ECL_DEC: decrement the int variable named by arg0.
                    let var = ins.arg_i32(0);
                    let cur = Self::get_int_var_value(e, var).wrapping_sub(1);
                    Self::set_int_var(e, var, cur);
                }
                43 | 44 => {
                    // ECL_GET_BOSS_INT / _FLOAT: copy a variable of
                    // `g_EnemyManager.bosses[args[2]]` into a variable of the
                    // current enemy. The boss is read through this frame's
                    // snapshot (the VM cannot borrow another enemy).
                    let boss_idx = resolve_i(e, 2, rng).max(0) as usize;
                    let target = ins.arg_i32(0);
                    let boss = boss_views.get(boss_idx).and_then(Option::as_ref);
                    if ins.id == 43 {
                        let var = ins.arg_i32(1);
                        let value = if (ins.param_mask & (1 << 1)) == 0 {
                            var
                        } else {
                            boss.map_or(0, |b| {
                                b.int_var(var, state, rng, player_x, player_y, player_z)
                            })
                        };
                        Self::set_int_var(e, target, value);
                    } else {
                        let var = float_var_id(1);
                        let value = if (ins.param_mask & (1 << 1)) == 0 {
                            ins.arg_f32(1)
                        } else {
                            boss.map_or(0.0, |b| {
                                b.float_var(var, state, player_x, player_y, player_z, rng)
                            })
                        };
                        Self::set_float_var(e, float_var_id(0), value);
                    }
                }
                19..=23 => {
                    let var = float_var_id(0);
                    let a = resolve_f(e, 1, rng);
                    let b = resolve_f(e, 2, rng);
                    let res = match ins.id {
                        19 => a + b,
                        20 => a - b,
                        21 => a * b,
                        22 => if b.abs() > 1e-6 { a / b } else { 0.0 },
                        _ => if b.abs() > 1e-6 { a % b } else { 0.0 },
                    };
                    Self::set_float_var(e, var, res);
                }
                24 => {
                    let var = float_var_id(0);
                    Self::set_float_var(e, var, resolve_f(e, 1, rng).sin());
                }
                25 => {
                    let var = float_var_id(0);
                    Self::set_float_var(e, var, resolve_f(e, 1, rng).cos());
                }
                26 => {
                    // ECL_ATAN2: arg0 = target, then x1,y1,x2,y2
                    // (`atan2f(v4 - v2, v3 - v1)` in `EclManager.cpp`).
                    let var = float_var_id(0);
                    let x1 = resolve_f(e, 1, rng);
                    let y1 = resolve_f(e, 2, rng);
                    let x2 = resolve_f(e, 3, rng);
                    let y2 = resolve_f(e, 4, rng);
                    Self::set_float_var(e, var, (y2 - y1).atan2(x2 - x1));
                }
                159 => {
                    // ECL_LERP: out = (v1 - v2) * v3 + v2
                    let var = float_var_id(0);
                    let a = resolve_f(e, 1, rng);
                    let b = resolve_f(e, 2, rng);
                    let t = resolve_f(e, 3, rng);
                    Self::set_float_var(e, var, (a - b) * t + b);
                }
                28 | 30 | 32 | 34 | 36 | 38 => {
                    // Int conditional jumps: arg0=a, arg1=b, arg2=time, arg3=rel
                    let a = resolve_i(e, 0, rng);
                    let b = resolve_i(e, 1, rng);
                    let cond = match ins.id {
                        28 => a == b,
                        30 => a != b,
                        32 => a < b,
                        34 => a <= b,
                        36 => a > b,
                        _ => a >= b,
                    };
                    if cond {
                        let new_time = ins.arg_i32(2);
                        let rel = ins.arg_i32(3);
                        Self::jump_by_offset(e, instrs, cur_off, rel, new_time);
                        continue;
                    }
                }
                29 | 31 | 33 | 35 | 37 | 39 => {
                    // Float conditional jumps
                    let a = resolve_f(e, 0, rng);
                    let b = resolve_f(e, 1, rng);
                    let cond = match ins.id {
                        29 => a == b,
                        31 => a != b,
                        33 => a < b,
                        35 => a <= b,
                        37 => a > b,
                        _ => a >= b,
                    };
                    if cond {
                        let new_time = ins.arg_i32(2);
                        let rel = ins.arg_i32(3);
                        Self::jump_by_offset(e, instrs, cur_off, rel, new_time);
                        continue;
                    }
                }
                40 => {
                    // ECL_NORMALIZE_ANGLE: `AddNormalizeAngle(v, 0.0f)`.
                    // The bounded helper (16 iterations, like `Global.cpp`)
                    // replaces two unbounded `while` loops that could spin
                    // forever on a huge or infinite angle.
                    let var = float_var_id(0);
                    let a = resolve_f(e, 0, rng);
                    Self::set_float_var(e, var, crate::core::zun_math::reduce_angle(a));
                }
                45 => {
                    // ECL_SET_WAIT_TIMER: hold the context time for N frames.
                    e.wait_timer = resolve_i(e, 0, rng).max(0);
                    e.wait_timer_sub = 0.0;
                }
                123 => {
                    // ECL_ADD_TIME: skip N frames of script time.
                    let amount = resolve_i(e, 0, rng).max(0);
                    e.ecl_time = e.ecl_time.saturating_add(amount);
                }
                126 => {
                    // ECL_SET_NUM_BOSS_LIFE_MARKERS: the marker count the boss
                    // gauge draws (`g_Gui.bossLifeMarkers`). The original also
                    // adds 1800 to `totalPlayTime` here (`EclManager.cpp:1827-1829`).
                    state.boss_life_markers = resolve_i(e, 0, rng);
                    state.total_play_time = state.total_play_time.saturating_add(1800);
                }
                125 => {
                    // ECL_SET_SCRIPT_WAIT_TIME: `g_Stage.scriptWaitTime`.
                    crate::stage::set_stage_script_wait(resolve_i(e, 0, rng));
                }
                41 => {
                    // ECL_SUB_CALL. `ECL_SET_NO_STACK_RET` (130) turns this into
                    // a tail call: no return frame is pushed. C++ (`enemyscript.cpp:1112-1125`)
                    // always enters `target_sub` even when `stackDepth == 15` (it merely
                    // stops incrementing `stackDepth`, overwriting `savedCtx[15]`).
                    let target_sub = resolve_i(e, 0, rng).max(0) as usize;
                    if target_sub < ecl.subs.len() {
                        if !e.no_stack_ret {
                            Self::push_ecl_frame(e, sub_id, e.pc + 1, e.ecl_time);
                        }
                        e.sub_id = Some(target_sub);
                        e.pc = 0;
                        e.ecl_time = 0;
                        e.ecl_time_sub = 0.0;
                        e.wait_timer = 0;
                        e.wait_timer_sub = 0.0;
                        // `EclManager.cpp:1180`: SUB_CALL refreshes the
                        // context's local globalVars copy from g_GlobalEclVars.
                        Self::copy_global_vars_to_locals(e);
                        at_restart = true;
                        continue;
                    }
                }
                42 => {
                    // ECL_SUB_RET (`EclManager.cpp:1186-1199`).
                    if let Some(frame) = e.call_stack.pop() {
                        if e.is_periodic_sub {
                            e.saved_ecl_args = Self::snapshot_ecl_args(e);
                            e.is_periodic_sub = false;
                        }
                        Self::restore_ecl_frame(e, frame);
                        at_restart = true;
                        continue;
                    }
                }
                46 => {
                    // ECL_SET_POS (+ `ClampPos()`)
                    let lx = resolve_f(e, 0, rng);
                    let ly = resolve_f(e, 1, rng);
                    e.set_local_xy(lx, ly);
                    e.z = resolve_f(e, 2, rng);
                    Self::clamp_pos(e);
                }
                47 => {
                    // ECL_SET_AXIS_SPEED → `ENEMY_MOVE_AXIS`
                    e.vx = resolve_f(e, 0, rng);
                    e.vy = resolve_f(e, 1, rng);
                    e.vz = resolve_f(e, 2, rng);
                    e.angle = e.vy.atan2(e.vx);
                    e.move_mode = MoveMode::Axis;
                }
                48 => {
                    // ECL_SET_ANGULAR_VEL → `ENEMY_MOVE_POLAR`
                    e.angular_vel = resolve_f(e, 0, rng);
                    e.move_mode = MoveMode::Polar;
                }
                49 => {
                    // ECL_SET_MOVE_SPEED → `ENEMY_MOVE_POLAR`
                    e.speed = resolve_f(e, 0, rng);
                    e.vx = e.angle.cos() * e.speed;
                    e.vy = e.angle.sin() * e.speed;
                    e.move_mode = MoveMode::Polar;
                }
                50 => {
                    // ECL_SET_MOVE_ACCEL → `ENEMY_MOVE_POLAR`
                    e.accel = resolve_f(e, 0, rng);
                    e.move_mode = MoveMode::Polar;
                }
                51 => {
                    // ECL_RAND_FLOAT_RANGE: out = rand * (max - min) + min
                    let var = float_var_id(0);
                    let min = resolve_f(e, 1, rng);
                    let max = resolve_f(e, 2, rng);
                    Self::set_float_var(e, var, rng.get_random_f32_in_range(max - min) + min);
                }
                53 => {
                    // ECL_MOVE_AT_PLAYER → `ENEMY_MOVE_POLAR`
                    e.sync_local_from_screen();
                    e.angle = (player_y - e.local_y).atan2(player_x - e.local_x) + resolve_f(e, 0, rng);
                    e.speed = resolve_f(e, 1, rng);
                    e.vx = e.angle.cos() * e.speed;
                    e.vy = e.angle.sin() * e.speed;
                    e.move_mode = MoveMode::Polar;
                }
                54 => {
                    // `EclManager::MoveDirTime` (`EclManager.cpp`):
                    // arg0 = duration (i32), arg1 = easing (i32),
                    // arg2 = angle (f32), arg3 = speed (f32).
                    let dur = resolve_i(e, 0, rng);
                    let easing = resolve_i(e, 1, rng);
                    let angle = crate::core::zun_math::reduce_angle(resolve_f(e, 2, rng));
                    let speed = resolve_f(e, 3, rng);
                    if dur <= 0 {
                        e.angle = angle;
                        e.speed = speed;
                        e.vx = e.angle.cos() * e.speed;
                        e.vy = e.angle.sin() * e.speed;
                        e.vz = 0.0;
                        e.move_interp_timer = dur;
                        e.move_interp_start_time = dur;
                        e.move_mode = MoveMode::Polar;
                    } else {
                        let dx = angle.cos() * speed * dur as f32;
                        let dy = angle.sin() * speed * dur as f32;
                        e.sync_local_from_screen();
                        e.move_interp = [if e.mirror { -dx } else { dx }, dy, 0.0];
                        e.set_local_interp_start(e.local_x, e.local_y, e.z);
                        e.move_interp_timer = dur;
                        e.move_interp_start_time = dur;
                        e.interp_easing = easing.rem_euclid(8) as u8;
                        e.move_mode = MoveMode::Interp;
                    }
                }
                55 => {
                    // ECL_MOVE_POS_TIME: `MovePosTime()` — eased move to
                    // (args 2,3,4) over args[0] frames with args[1] easing.
                    let dur = resolve_i(e, 0, rng).max(1);
                    let easing = resolve_i(e, 1, rng);
                    let ltx = resolve_f(e, 2, rng);
                    let lty = resolve_f(e, 3, rng);
                    let tz = resolve_f(e, 4, rng);
                    e.sync_local_from_screen();
                    let dx = ltx - e.local_x;
                    e.move_interp = [if e.mirror { -dx } else { dx }, lty - e.local_y, tz - e.z];
                    e.set_local_interp_start(e.local_x, e.local_y, e.z);
                    e.move_interp_timer = dur;
                    e.move_interp_start_time = dur;
                    e.interp_easing = easing.rem_euclid(8) as u8;
                    e.move_mode = MoveMode::Interp;
                    e.vx = 0.0;
                    e.vy = 0.0;
                    e.vz = 0.0;
                }
                27 => {
                    // ECL_INIT_INTERP: arg0 = target var, arg1 = duration,
                    // arg2 = interpolation function, arg3 = easing,
                    // args 4..7 = p0, p1, m0, m1.
                    let target = float_var_id(0);
                    let duration = resolve_i(e, 1, rng).max(1);
                    let fn_idx = resolve_i(e, 2, rng);
                    let ease = resolve_i(e, 3, rng);
                    let p0 = resolve_f(e, 4, rng);
                    let p1 = resolve_f(e, 5, rng);
                    let m0 = resolve_f(e, 6, rng);
                    let m1 = resolve_f(e, 7, rng);

                    // Reuse the first free slot, or the one already animating
                    // the same target variable (`interp->args[7] == args[0]`).
                    let mut slot = None;
                    for (i, it) in e.interps.iter().enumerate() {
                        if !it.active || it.target == target {
                            slot = Some(i);
                            break;
                        }
                    }
                    if let Some(i) = slot {
                        e.interps[i] = EclInterp {
                            active: true,
                            timer: 0,
                            timer_sub: 0.0,
                            duration,
                            target,
                            fn_idx,
                            ease,
                            p0,
                            p1,
                            m0,
                            m1,
                        };
                    }
                }
                52 => {
                    // ECL_GET_EXIT_ANGLE: a random "fly away" angle that points
                    // out of the field, bounced off the movement bounds.
                    use std::f32::consts::PI;
                    e.sync_local_from_screen();
                    let mut exit_angle = if player_x < e.local_x {
                        crate::core::zun_math::reduce_angle(
                            rng.get_random_f32() * (PI / 2.0) + 3.0 * PI / 4.0,
                        )
                    } else {
                        rng.get_random_f32() * (PI / 2.0) - PI / 4.0
                    };
                    if e.local_x < e.local_lower_move_limit[0] + 96.0 {
                        if exit_angle > PI / 2.0 {
                            exit_angle = PI - exit_angle;
                        } else if exit_angle < -PI / 2.0 {
                            exit_angle = -PI - exit_angle;
                        }
                    }
                    if e.local_upper_move_limit[0] - 96.0 < e.local_x {
                        if (0.0..PI / 2.0).contains(&exit_angle) {
                            exit_angle = PI - e.angle;
                        } else if exit_angle > -PI / 2.0 && exit_angle <= 0.0 {
                            exit_angle = -PI - exit_angle;
                        }
                    }
                    if e.local_lower_move_limit[1] + 48.0 > e.local_y && exit_angle < 0.0 {
                        exit_angle = -exit_angle;
                    }
                    if e.local_upper_move_limit[1] - 48.0 < e.local_y && exit_angle > 0.0 {
                        exit_angle = -exit_angle;
                    }
                    let var = float_var_id(0);
                    Self::set_float_var(e, var, exit_angle);
                }
                56 => {
                    // ECL_MOVE_ORBIT → `ENEMY_MOVE_ORBIT`
                    e.move_interp_timer = resolve_i(e, 0, rng).max(0);
                    e.move_interp_start_time = e.move_interp_timer;
                    let lx = resolve_f(e, 1, rng);
                    let ly = resolve_f(e, 2, rng);
                    let lz = resolve_f(e, 3, rng);
                    e.set_local_interp_start(lx, ly, lz);
                    e.orbit_angle = resolve_f(e, 4, rng);
                    e.orbit_angle_vel = resolve_f(e, 5, rng);
                    e.orbit_radius = resolve_f(e, 6, rng);
                    e.orbit_radial_vel = resolve_f(e, 7, rng);
                    e.move_mode = MoveMode::Orbit;
                }
                57 => {
                    // ECL_SET_ORBIT_RADIUS
                    e.orbit_radius = resolve_f(e, 0, rng);
                    e.orbit_radial_vel = resolve_f(e, 1, rng);
                }
                58 => {
                    // ECL_SET_ORBIT_ANGLE
                    e.orbit_angle = resolve_f(e, 0, rng);
                    e.orbit_angle_vel = resolve_f(e, 1, rng);
                }
                59..=61 => {
                    // ECL_SET_MOVE_INTERP_TIMER_{POLAR,RADIAL,INTERP}:
                    // arm a timed movement mode.
                    let frames = resolve_i(e, 0, rng).max(0);
                    e.move_interp_timer = frames;
                    e.move_interp_start_time = frames;
                    e.move_mode = match ins.id {
                        59 => MoveMode::Polar,
                        60 => MoveMode::Orbit,
                        _ => MoveMode::Interp,
                    };
                }
                62 => {
                    // ECL_SET_MOVEMENT_BOUNDS (playfield-local → screen space)
                    let low = [resolve_f(e, 0, rng), resolve_f(e, 1, rng)];
                    let high = [resolve_f(e, 2, rng), resolve_f(e, 3, rng)];
                    e.set_local_move_limits(low, high);
                    e.has_move_bounds = true;
                }
                63 => {
                    // ECL_DISABLE_MOVEMENT_BOUNDS
                    e.has_move_bounds = false;
                }
                111 => {
                    // ECL_SET_TIMER
                    e.timer = resolve_i(e, 0, rng);
                    e.timer_sub = 0.0;
                }
                64..=72 => {
                    Self::spawn_bullet_pattern(
                        e, ins, mgr, player_x, player_y, state, rng, out, framerate_mul,
                        player_z,
                    );
                }
                75 => e.bullets_disabled = true,
                76 => e.bullets_disabled = false,
                73 => {
                    // ECL_SET_SHOOT_INTERVAL: auto-repeat the last pattern.
                    // `enemy->shootInterval += ShootInterval(rank)` where
                    // `ShootInterval` interpolates `interval/5 .. -interval/5`.
                    let raw = resolve_i(e, 0, rng);
                    if raw != 0 {
                        let spread = Self::rank_scale_i32(raw / 5, -(raw / 5), state.rank);
                        e.shoot_interval = (raw + spread).max(1);
                        e.shoot_timer = 0;
                    } else {
                        e.shoot_interval = 0;
                    }
                }
                74 => {
                    // ECL_SET_SHOOT_INTERVAL_RAND: same, with a random phase.
                    let raw = resolve_i(e, 0, rng);
                    if raw != 0 {
                        let spread = Self::rank_scale_i32(raw / 5, -(raw / 5), state.rank);
                        e.shoot_interval = (raw + spread).max(1);
                        e.shoot_timer =
                            rng.get_random_u32_in_range(e.shoot_interval as u32) as i32;
                    } else {
                        e.shoot_interval = 0;
                    }
                }
                78 => {
                    // ECL_SET_SHOOT_OFFSET
                    e.shoot_offset = [
                        resolve_f(e, 0, rng),
                        resolve_f(e, 1, rng),
                        resolve_f(e, 2, rng),
                    ];
                }
                79 => {
                    // ECL_INIT_BULLET_CMD: fill one of the six command slots of
                    // the persistent `enemy->bulletProps`.
                    let idx = resolve_i(e, 0, rng).clamp(0, 5) as usize;
                    let kind = resolve_i(e, 1, rng).max(0) as u32;
                    let flag = resolve_i(e, 2, rng);
                    let duration = resolve_i(e, 3, rng);
                    let loop_count = resolve_i(e, 4, rng);
                    let speed = resolve_f(e, 5, rng);
                    let angle = resolve_f(e, 6, rng);
                    let mut props = e.bullet_props.unwrap_or_default();
                    props.commands[idx] = BulletCommand {
                        speed,
                        angle,
                        duration,
                        loop_count,
                        kind,
                        flag,
                    };
                    e.bullet_props = Some(props);
                }
                131 => {
                    // ECL_SET_BULLET_RANK_PARAMS
                    e.bullet_rank_speed = [resolve_f(e, 0, rng), resolve_f(e, 1, rng)];
                    e.bullet_rank_amount1 = [resolve_i(e, 2, rng), resolve_i(e, 3, rng)];
                    e.bullet_rank_amount2 = [resolve_i(e, 4, rng), resolve_i(e, 5, rng)];
                }
                81 => {
                    // ECL_SET_BULLET_SOUND: `bulletProps.soundIdx` plus the
                    // `0x200` "has sound" flag, and the per-bullet override.
                    let mut props = e.bullet_props.unwrap_or_default();
                    let sound = resolve_i(e, 0, rng);
                    if sound >= 0 {
                        props.sound_idx = sound;
                        props.flags |= 0x200;
                    } else {
                        props.flags &= 0xffff_fdff;
                    }
                    props.sound_override = resolve_i(e, 1, rng);
                    e.bullet_props = Some(props);
                }
                80 => out.clear_bullets = Some(true),
                82 | 83 => {
                    // ECL_SPAWN_LASER_PATTERN_FIXED (82) / _MOVING (83).
                    // args[0] = sprite | sprite offset (two i16 halves), then
                    // angle1, speed1, startOffset, endOffset, startLength,
                    // width, startTime, duration, endTime, hitboxStart,
                    // hitboxEnd, flags.
                    // `EclManager.cpp:1382-1388`: low/high i16 halves are
                    // resolved independently from paramMask bits 0 and 1.
                    if e.hp <= 0 {
                        return false;
                    }
        let word0 = ins.arg_i32(0);
                    let sprite_raw = (word0 & 0xffff) as i16 as i32;
                    let offset_raw = (word0 >> 16) as u16 as i16 as i32;
                    let sprite = if (ins.param_mask & 1) == 0 {
                        sprite_raw
                    } else {
                        Self::ecl_int_var(e, sprite_raw, state, rng, player_x, player_y, player_z)
                    };
                    let sprite_offset = if (ins.param_mask & 2) == 0 {
                        offset_raw
                    } else {
                        Self::ecl_int_var(e, offset_raw, state, rng, player_x, player_y, player_z)
                    };
                    let props = LaserProps {
                        sprite,
                        sprite_offset,
                        angle1: Self::masked_float(e, ins, 1, 2, state, player_x, player_y, player_z, rng),
                        speed1: Self::masked_float(e, ins, 2, 3, state, player_x, player_y, player_z, rng),
                        start_offset: Self::masked_float(e, ins, 3, 4, state, player_x, player_y, player_z, rng),
                        end_offset: Self::masked_float(e, ins, 4, 5, state, player_x, player_y, player_z, rng),
                        start_length: Self::masked_float(e, ins, 5, 6, state, player_x, player_y, player_z, rng),
                        width: ins.arg_f32(6),
                        start_time: ins.arg_i32(7),
                        duration: ins.arg_i32(8),
                        end_time: ins.arg_i32(9),
                        hitbox_start_time: ins.arg_i32(10),
                        hitbox_end_time: ins.arg_i32(11),
                        flags: ins.arg_i32(12) as u32,
                        // 83 (moving) aims at the player, 82 is fixed.
                        laser_type: if ins.id == 83 { 0 } else { 1 },
                    };
                    e.laser_props = props;
                    let id = NEXT_LASER_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let slot = e.laser_idx.min(31);
                    e.laser_ids[slot] = id;
                    out.laser_ops.push(LaserOp::Spawn {
                        id,
                        props,
                        x: e.x + e.shoot_offset[0],
                        y: e.y + e.shoot_offset[1],
                    });
                }
                84 => {
                    // ECL_SET_LASER_IDX
                    e.laser_idx = resolve_i(e, 0, rng).clamp(0, 31) as usize;
                }
                85 => {
                    // ECL_ADD_LASER_ANGLE
                    let slot = resolve_i(e, 0, rng).clamp(0, 31) as usize;
                    let delta = resolve_f(e, 1, rng);
                    if e.laser_ids[slot] != 0 {
                        out.laser_ops.push(LaserOp::AddAngle {
                            id: e.laser_ids[slot],
                            delta,
                        });
                    }
                }
                86 => {
                    // ECL_AIM_LASER_ANGLE_AT_PLAYER
                    let slot = resolve_i(e, 0, rng).clamp(0, 31) as usize;
                    let offset = resolve_f(e, 1, rng);
                    if e.laser_ids[slot] != 0 {
                        out.laser_ops.push(LaserOp::AimAtPlayer {
                            id: e.laser_ids[slot],
                            offset,
                        });
                    }
                }
                87 => {
                    // ECL_SET_LASER_POS_REL
                    let slot = resolve_i(e, 0, rng).clamp(0, 31) as usize;
                    if e.laser_ids[slot] != 0 {
                        out.laser_ops.push(LaserOp::SetPos {
                            id: e.laser_ids[slot],
                            x: e.x + resolve_f(e, 1, rng),
                            y: e.y + resolve_f(e, 2, rng),
                        });
                    }
                }
                88 => {
                    // ECL_TEST_LASER_NOT_IN_USE: records whether the addressed
                    // laser slot is free. The laser objects live in the combat
                    // world, so the slot id is the best view the per-enemy VM
                    // has; nothing in the current script set reads the flag.
                    let slot = resolve_i(e, 0, rng).clamp(0, 31) as usize;
                    e.laser_not_in_use = e.laser_ids[slot] == 0;
                }
                89 => {
                    // ECL_STOP_LASER: jump straight to the despawn phase.
                    let slot = resolve_i(e, 0, rng).clamp(0, 31) as usize;
                    if e.laser_ids[slot] != 0 {
                        out.laser_ops.push(LaserOp::Stop {
                            id: e.laser_ids[slot],
                        });
                    }
                }
                152 => {
                    // ECL_SET_LASER_ANGLE
                    let slot = resolve_i(e, 0, rng).clamp(0, 31) as usize;
                    let angle = resolve_f(e, 1, rng);
                    if e.laser_ids[slot] != 0 {
                        out.laser_ops.push(LaserOp::SetAngle {
                            id: e.laser_ids[slot],
                            angle,
                        });
                    }
                }
                156 => {
                    // ECL_SET_LASER_HIDE_WARNING
                    let slot = resolve_i(e, 0, rng).clamp(0, 31) as usize;
                    let value = resolve_i(e, 1, rng);
                    if e.laser_ids[slot] != 0 {
                        out.laser_ops.push(LaserOp::SetHideWarning {
                            id: e.laser_ids[slot],
                            value,
                        });
                    }
                }
                157 => {
                    // ECL_SET_LASER_START_LEN
                    let slot = resolve_i(e, 0, rng).clamp(0, 31) as usize;
                    let length = resolve_f(e, 1, rng);
                    if e.laser_ids[slot] != 0 {
                        out.laser_ops.push(LaserOp::SetStartLength {
                            id: e.laser_ids[slot],
                            length,
                        });
                    }
                }
                158 => {
                    // ECL_SET_LASER_OFFSETS
                    let slot = resolve_i(e, 0, rng).clamp(0, 31) as usize;
                    let start = resolve_f(e, 1, rng);
                    let end = resolve_f(e, 2, rng);
                    if e.laser_ids[slot] != 0 {
                        out.laser_ops.push(LaserOp::SetOffsets {
                            id: e.laser_ids[slot],
                            start,
                            end,
                        });
                    }
                }
                90 => {
                    // ECL_BEGIN_SPELLCARD (`EclManager.cpp:661-675`):
                    // name starts at `&instr->args[1]` (byte offset 4), up to 48
                    // bytes, XOR-obfuscated with `0xaa` and encoded in Shift-JIS.
                    let (_, default_spell, _) = Self::stage_boss_info(state.stage);
                    let (name, raw_name) = if ins.args.len() > 4 {
                        let max_end = ins.args.len().min(4 + 48);
                        let mut decoded_bytes = Vec::with_capacity(max_end - 4);
                        for &b in &ins.args[4..max_end] {
                            let c = b ^ 0xaa;
                            if c == 0 {
                                break;
                            }
                            decoded_bytes.push(c);
                        }
                        let decoded = crate::compat::shift_jis::decode_shift_jis(&decoded_bytes);
                        let display = if decoded.is_empty() {
                            default_spell.to_owned()
                        } else {
                            decoded
                        };
                        (display, decoded_bytes)
                    } else {
                        (default_spell.to_owned(), Vec::new())
                    };
                    e.spellcard = Some(name.clone());
                    // `EclManager::BeginSpellcard`: reset the spellcard capture
                    // bookkeeping (the original reads the index from the high
                    // 16 bits of args[0]).
                    let arg0 = ins.arg_i32(0);
                    let spellcard_idx = ((arg0 as u32 >> 16) & 0xffff) as usize;
                    let portrait_sprite = (arg0 & 0xffff) as u16 as i16 as i32;
                    out.spellcard_begin = Some((spellcard_idx, portrait_sprite, name, raw_name));
                    let capture_score =
                        SPELLCARD_SCORES.get(spellcard_idx).copied().unwrap_or(0) as i32;
                    let drain_divisor = (e.timer_cb_threshold / 60 + 10).max(1);
                    let score_drain_rate = capture_score / drain_divisor;
                    if let Ok(mut g) = e.ecl_globals.lock() {
                        g.spellcard_active = true;
                        g.spellcard_failed = false;
                        g.spellcard_capturing = true;
                        g.spellcard_capture_score = capture_score;
                        g.spellcard_score_drain_rate = score_drain_rate;
                        g.spellcard_idx = spellcard_idx;
                        g.spellcard_timer = 0;
                        g.spellcard_timer_sub = 0.0;
                        g.graze_bonus_score = 0;
                    }
                    crate::stage::begin_spellcard(mgr);
                    e.bullet_rank_speed = [-0.5, 0.5];
                    e.bullet_rank_amount1 = [0, 0];
                    e.bullet_rank_amount2 = [0, 0];
                    out.clear_bullets = Some(true);
                    // `BeginSpellcard` spawns the spell ring (special effect 25)
                    // whose scale interpolates over the timer threshold.
                    let pos = [e.local_x, e.local_y, e.z];
                    let ctx = Self::effect_ctx_local(player_x, player_y, state);
                    let threshold = e.timer_cb_threshold;
                    if let Ok(mut fx) = crate::effect::global_effects().lock()
                        && let Some(slot) =
                            fx.spawn_reserved_effect(25, pos, 1, 0, 0xffff_ffff, rng, &ctx, mgr)
                        {
                            if let Some(effect) = fx.effect_mut(slot) {
                                effect.vm.interp_start[4] = 0;
                                effect.vm.interp_end[4] = threshold;
                                effect.vm.interp_ease[4] = 0;
                                effect.vm.scale_interp_initial = effect.vm.scale;
                                effect.vm.scale_interp_final = [1.0 / 8.0, 1.0 / 8.0];
                                effect.pos = pos;
                            }
                            e.special_effect = Some(slot);
                            e.custom_special_effect_pos = false;
                        }
                }
                91 => {
                    // ECL_END_SPELLCARD -> `EclManager::EndSpellcard`. Pause
                    // immediately so the caller can clear bullets/enemies,
                    // award score and flush item spawns at the exact point in
                    // the instruction stream, then resume the remaining
                    // same-frame instructions (`EclManager.cpp:1719-1721`).
                    let name = e.spellcard.take().unwrap_or_default();
                    let mut end_info = None;
                    if let Ok(mut g) = e.ecl_globals.lock()
                        && g.spellcard_active {
                            end_info = Some(SpellcardEndInfo {
                                failed: g.spellcard_failed,
                                capturing: g.spellcard_capturing,
                                capture_score: g.spellcard_capture_score,
                                graze_bonus_score: g.graze_bonus_score,
                                spellcard_idx: g.spellcard_idx,
                                name,
                                enemies_cleared: false,
                                enemy_bonus: 0,
                            });
                            g.spellcard_active = false;
                            g.spellcard_capturing = false;
                            g.spellcard_failed = false;
                        }
                    let have_end = end_info.is_some();
                    if let Some(info) = end_info {
                        out.spellcard_end = Some(info);
                        out.clear_special_effects = true;
                        if let Ok(snd) = global_sound().lock() {
                            snd.play_sfx(sfx::ENEMY_SPELLCARD_END);
                        }
                    }
                    crate::stage::end_spellcard();
                    if have_end {
                        e.pc += 1;
                        return true;
                    }
                }
                92 | 93 => {
                    // ECL_SPAWN_ENEMY_ABS / REL (`EclManager.cpp:1831-1859`).
                    if e.hp > 0 {
                        // `absSpawnInstrArgs[0].i` / `relSpawnInstrArgs[0].i`
                        // are read raw (no plain-argument value lookup).
                        let child_sub = ins.arg_i32(0).max(0) as usize;
                        let cx = resolve_f(e, 1, rng);
                        let cy = resolve_f(e, 2, rng);
                        let cz = resolve_f(e, 3, rng);
                        let (sx, sy, sz) = if ins.id == 92 {
                            (cx, cy, cz)
                        } else {
                            (e.local_x + cx, e.local_y + cy, e.z + cz)
                        };
                        let life = resolve_i(e, 4, rng);
                        let drop = (resolve_i(e, 5, rng) as i8) as i32;
                        let score = resolve_i(e, 6, rng);
                        out.new_enemies.push(PendingEnemySpawn {
                            sub_id: child_sub,
                            x: sx,
                            y: sy,
                            z: sz,
                            life: (life >= 0).then_some(life),
                            item_drop: drop,
                            score: (score >= 0).then_some(score as u64),
                            mirror: false,
                            mirror_after_core: false,
                            reapply_life: true,
                            args: Some(Self::snapshot_ecl_args(e)),
                        });
                        // C++ `SpawnEnemyEx` calls the child's `RunEcl`
                        // inline and only then returns to the parent's next
                        // instruction. Pause here; the caller spawns the
                        // child and resumes this context at `pc`.
                        e.pc += 1;
                        return true;
                    }
                }
                94 => out.remove_non_boss_enemies = true,
                95 => {
                    // ECL_SET_ANM: `stg{N}enm.anm` script index in arg0.
                    // Uses the manager borrowed from `update` — never
                    // `global_anm().lock()` (that would re-enter the frame's
                    // own guard and deadlock the game loop).
                    let script_id = resolve_i(e, 0, rng).max(0) as u32;
                    e.vm.start_script(enm_anm, script_id);
                    if let Some(mgr) = mgr {
                        e.vm.tick_with_rng(mgr, rng);
                    }
                }
                96 => {
                    // `enemyscript.cpp:1561-1567`: the five signed 16-bit
                    // turning sprite script ids, then reset spriteDirection.
                    let w0 = ins.arg_i32(0);
                    let w1 = ins.arg_i32(1);
                    let w2 = ins.arg_i32(2);
                    e.turn_still = (w0 & 0xffff) as i16 as i32;
                    e.turn_still_from_left = ((w0 >> 16) & 0xffff) as i16 as i32;
                    e.turn_still_from_right = (w1 & 0xffff) as i16 as i32;
                    e.turn_left = ((w1 >> 16) & 0xffff) as i16 as i32;
                    e.turn_right = (w2 & 0xffff) as i16 as i32;
                    e.sprite_direction = 0xff;
                }
                97 => {
                    // ECL_SET_SUB_ANM (`EclManager.cpp:1204-1220`):
                    // `vms[arg0]` = script `arg1` (`-1` disables the slot).
                    let slot = resolve_i(e, 0, rng).clamp(0, 1) as usize;
                    let script_id = resolve_i(e, 1, rng);
                    if script_id >= 0 {
                        let mut vm = AnmVm::with_script(enm_anm, script_id as u32);
                        if let Some(mgr) = mgr {
                            vm.tick_with_rng(mgr, rng);
                        }
                        e.sub_vms[slot] = Some(vm);
                    } else {
                        e.sub_vms[slot] = None;
                    }
                }
                98 => {
                    // ECL_SET_DEATH_ANM: three signed bytes naming the death
                    // effect ANMs (`enemy->deathAnm[3]`, consumed by the effect
                    // manager when the enemy dies).
                    let word = ins.arg_i32(0);
                    e.death_anm = [
                        (word & 0xff) as u8 as i8 as i32,
                        ((word >> 8) & 0xff) as u8 as i8 as i32,
                        ((word >> 16) & 0xff) as u8 as i8 as i32,
                    ];
                }
                77 => {
                    // ECL_SPAWN_PREV_BULLET_PATTERN: re-fire `bulletProps`.
                    if let Some(props) = e.bullet_props {
                        Self::emit_bullet_props(
                            e, &props, player_x, player_y, mgr, rng, out, framerate_mul,
                        );
                    }
                }
                103 => {
                    // `enemyscript.cpp:1582`: `flags.takesDamage`
                    e.takes_damage = (ins.arg_i32(0) & 0xff) != 0;
                }
                104 => {
                    // `enemyscript.cpp:1585`: `flags.hitByShots`
                    e.hit_by_shots = (ins.arg_i32(0) & 0xff) != 0;
                }
                106 => e.death_mode = ins.arg_i32(0) & 0xff,
                116 => {
                    // `enemyscript.cpp:1672`: `flags.shootable`
                    e.shootable = (ins.arg_i32(0) & 0xff) != 0;
                }
                120 => {
                    // `enemyscript.cpp:1727`: `flags.rotateSprite`
                    e.rotate_sprite = (ins.arg_i32(0) & 0xff) != 0;
                }
                121 => {
                    // ECL_RUN_EX_INS: one-shot EX instruction executes inline
                    // before subsequent same-frame ECL instructions (`enemyscript.cpp`).
                    let index = resolve_i(e, 0, rng).clamp(0, 23) as u8;
                    out.ex_requests.push((e.uid, index, Self::ex_args(ins)));
                    e.pc += 1;
                    return true;
                }
                122 => {
                    // ECL_SET_EX_INS: register (or clear) the per-frame EX call.
                    let index = resolve_i(e, 0, rng);
                    e.persistent_ex = if index >= 0 {
                        Some((index.clamp(0, 23) as u8, Self::ex_args(ins)))
                    } else {
                        None
                    };
                }
                128 => {
                    // ECL_SET_PRIMARY_VM_INTERRUPT
                    e.vm.pending_interrupt = resolve_i(e, 0, rng);
                }
                129 => {
                    // ECL_SET_VM_INTERRUPT: raw slot index, 16-bit interrupt id
                    // (`enemy->vms[args[0]].pendingInterrupt`).
                    let slot = ins.arg_i32(0).clamp(0, 1) as usize;
                    let value = (ins.arg_i32(1) & 0xffff) as u16 as i16 as i32;
                    if let Some(vm) = &mut e.sub_vms[slot] {
                        vm.pending_interrupt = value;
                    }
                }
                130 => e.no_stack_ret = (ins.arg_i32(0) & 0xff) != 0,
                132 => {
                    // `enemyscript.cpp:1827`: `flags.hidden`
                    e.hidden = (ins.arg_i32(0) & 0xff) != 0;
                }
                133 => {
                    // `enemyscript.cpp:1830`: timerCallbackSub = deathSub and
                    // reset callbackTimer.
                    e.timer_cb_sub = e.death_cb_sub;
                    e.timer = 0;
                }
                135 => {
                    // `enemyscript.cpp:1834`: `flags.keepSpellCard`
                    e.keep_spell_card = (ins.arg_i32(0) & 0xff) != 0;
                }
                136 => {
                    // `enemyscript.cpp:1837`: `flags.grazeable` and
                    // `drawListIndex = 2`.
                    e.grazeable = (ins.arg_i32(0) & 0xff) != 0;
                }
                137 => {
                    // `enemyscript.cpp:1841`: `flags.staysOffscreen`
                    e.stays_offscreen = (ins.arg_i32(0) & 0xff) != 0;
                }
                108 => {
                    // ECL_SET_INTERRUPT: store sub `arg0` under index `arg1`.
                    let slot = resolve_i(e, 1, rng).clamp(0, 31) as usize;
                    e.interrupts[slot] = resolve_i(e, 0, rng);
                }
                109 => {
                    // ECL_SET_RUN_INTERRUPT: run the stored interrupt now and
                    // return to the next instruction. C++ (`enemyscript.cpp:1600-1614`)
                    // always enters the interrupt sub even when `stackDepth == 15`.
                    let slot = resolve_i(e, 0, rng).clamp(0, 31) as usize;
                    let target = e.interrupts[slot];
                    if target >= 0 && (target as usize) < ecl.subs.len() {
                        if !e.no_stack_ret {
                            Self::push_ecl_frame(e, sub_id, e.pc + 1, e.ecl_time);
                        }
                        e.sub_id = Some(target as usize);
                        e.pc = 0;
                        e.ecl_time = 0;
                        e.ecl_time_sub = 0.0;
                        e.wait_timer = 0;
                        e.wait_timer_sub = 0.0;
                        e.run_interrupt = -1;
                        at_restart = true;
                        continue;
                    }
                    e.run_interrupt = -1;
                }
                99 => {
                    let boss_id = resolve_i(e, 0, rng);
                    let was_boss = e.is_boss;
                    let old_boss_id = e.boss_id;
                    e.is_boss = boss_id >= 0;
                    e.boss_id = if e.is_boss { boss_id } else { -1 };
                    if e.is_boss {
                        let (name, _spell, _bgm) = Self::stage_boss_info(state.stage);
                        e.name = name;
                        // `EclManager.cpp:1511-1519`: register the boss and
                        // show its bottom marker (music changes come from
                        // `MSG_MUSIC`, not ECL_SET_BOSS).
                        out.boss_present = Some(true);
                        if (0..4).contains(&boss_id) {
                            out.boss_marker_interrupt = Some((boss_id, 1));
                        }
                    } else if was_boss {
                        // `EclManager.cpp:1521-1531`: ECL_SET_BOSS(-1) removes
                        // the boss from its slot and drops its owned effects.
                        if (0..4).contains(&old_boss_id) {
                            out.boss_present = Some(false);
                            out.boss_marker_interrupt = Some((old_boss_id, 2));
                        }
                        Self::reset_enemy_effects(e);
                    }
                }
                100 => {
                    // ECL_SPAWN_EFFECT: attach effect 13 (orbit aura) to this
                    // enemy; args 1..3 = orbit axis, arg 4 = radius target.
                    // `BulletManager::RegisterChain` points `g_BulletColor`
                    // at `g_DefaultBulletColors`; ECL_SPAWN_EFFECT uses that
                    // runtime table (not `g_BulletColorsArray`).
                    let color = crate::bullet::default_bullet_color(
                        resolve_i(e, 0, rng).rem_euclid(28) as usize,
                    );
                    let ctx = Self::effect_ctx_local(player_x, player_y, state);
                    let pos = [e.local_x, e.local_y, e.z];
                    let mut spawned = None;
                    if let Ok(mut fx) = crate::effect::global_effects().lock() {
                        spawned = fx.spawn_effect(13, pos, 1, color, rng, &ctx, mgr);
                        if let Some(slot) = spawned
                            && let Some(effect) = fx.effect_mut(slot) {
                                effect.direction =
                                    [ins.arg_f32(1), ins.arg_f32(2), ins.arg_f32(3)];
                            }
                    }
                    if let Some(slot) = spawned {
                        e.effect_distance = ins.arg_f32(4);
                        if e.effects_num < e.effects.len() {
                            e.effects[e.effects_num] = Some(slot);
                            e.effects_num += 1;
                        }
                    }
                }
                117 => {
                    // ECL_SPAWN_PARTICLES: effect id, count, colour.
                    let id = resolve_i(e, 0, rng);
                    let count = resolve_i(e, 1, rng);
                    let color = resolve_i(e, 2, rng) as u32;
                    let ctx = Self::effect_ctx_local(player_x, player_y, state);
                    let pos = [e.local_x, e.local_y, e.z];
                    if let Ok(mut fx) = crate::effect::global_effects().lock() {
                        fx.spawn_effect(id, pos, count, color, rng, &ctx, mgr);
                    }
                }
                118 => {
                    // ECL_SPAWN_MOVING_PARTICLES: id, count, colour, then the
                    // per-particle velocity in args 3..5.
                    let id = resolve_i(e, 0, rng);
                    let count = resolve_i(e, 1, rng);
                    let color = resolve_i(e, 2, rng) as u32;
                    let custom = [
                        resolve_f(e, 3, rng),
                        resolve_f(e, 4, rng),
                        resolve_f(e, 5, rng),
                    ];
                    let ctx = Self::effect_ctx_local(player_x, player_y, state);
                    let pos = [e.local_x, e.local_y, e.z];
                    if let Ok(mut fx) = crate::effect::global_effects().lock() {
                        fx.spawn_effect_with_velocity(id, pos, custom, count, color, rng, &ctx, mgr);
                    }
                }
                138 => {
                    // ECL_SET_TRAIL: flags byte, node count, collision interval,
                    // nodes per ribbon step.
                    e.trail_flags = (ins.arg_i32(0) & 0xff) as u8;
                    e.trail_count = resolve_i(e, 1, rng).clamp(0, 96) as i16;
                    e.trail_interval = resolve_i(e, 2, rng).clamp(0, 96) as i16;
                    e.trail_node_step = resolve_i(e, 3, rng).clamp(1, 96) as i16;
                }
                140 => {
                    // ECL_SET_GLOBAL_EFFECT_COLOR_MUL
                    let rgba = [
                        resolve_f(e, 0, rng),
                        resolve_f(e, 1, rng),
                        resolve_f(e, 2, rng),
                        resolve_f(e, 3, rng),
                    ];
                    if let Ok(mut fx) = crate::effect::global_effects().lock() {
                        fx.global_color_mul = rgba;
                    }
                }
                149 => {
                    // ECL_SET_SPECIAL_EFFECT_POS: when arg0 == 0 the ring
                    // follows the enemy and is reset to args 1..3; arg0 != 0
                    // marks a custom (non-following) position.
                    let custom = resolve_i(e, 0, rng) != 0;
                    e.custom_special_effect_pos = custom;
                    if !custom
                        && let Some(slot) = e.special_effect {
                            let pos = [
                                resolve_f(e, 1, rng),
                                resolve_f(e, 2, rng),
                                resolve_f(e, 3, rng),
                            ];
                            if let Ok(mut fx) = crate::effect::global_effects().lock() {
                                fx.set_effect_pos(slot, pos);
                            }
                        }
                }
                105 => {
                    let sfx_id = resolve_i(e, 0, rng).max(0) as usize;
                    if let Ok(snd) = global_sound().lock() {
                        snd.play_sfx(sfx_id);
                    }
                }
                107 => {
                    // `EclManager.cpp`: `enemy->deathCallbackSub = (u32)instr->args[0].b[0]`
                    e.death_cb_sub = Some((ins.arg_i32(0) & 0xff) as usize);
                }
                110 => {
                    // `EclManager.cpp:1696-1706`: sets both `life` and
                    // `maxLife` without clamping; boss 0 also clears the bar.
                    let life = resolve_i(e, 0, rng);
                    e.hp = life;
                    e.max_hp = life;
                    if e.is_boss && e.boss_id == 0 {
                        out.boss_health_ops.push(BossHealthOp::ClearSegments);
                    }
                }
                139 => {
                    // `EclManager.cpp:1707-1715`: `SetBossHealth(bossIdx,
                    // arg1 / maxLife, arg2 / maxLife)` plus `bossColor[bossIdx]`
                    // resolved through `GetFourthIntValue`.
                    let boss_idx = resolve_i(e, 0, rng);
                    let eased = resolve_i(e, 1, rng) as f32 / e.max_hp.max(1) as f32;
                    let health = resolve_i(e, 2, rng) as f32 / e.max_hp.max(1) as f32;
                    let color = resolve_i(e, 3, rng) as u32;
                    if let Ok(idx) = usize::try_from(boss_idx)
                        && idx < 8
                    {
                        out.boss_health_ops.push(BossHealthOp::Set {
                            idx,
                            eased,
                            health,
                            color,
                        });
                    }
                }
                112 => e.life_cb_thresholds[0] = resolve_i(e, 0, rng),
                113 => e.life_cb_subs[0] = resolve_i(e, 0, rng).max(0),
                114 => {
                    // ECL_SET_TIMER_CALLBACK_THRESHOLD: also resets the timer
                    // (`enemy->timer = 0`) like `EclManager.cpp`.
                    e.timer_cb_threshold = resolve_i(e, 0, rng);
                    e.timer = 0;
                    e.timer_sub = 0.0;
                }
                115 => e.timer_cb_sub = Some(resolve_i(e, 0, rng).max(0) as usize),
                119 => {
                    // ECL_SPAWN_ITEMS: `numDrops` items scattered within
                    // ±64 px of the enemy; the first is a big power item
                    // while below max power, then small power items (or
                    // point items at max power).
                    let num_drops = resolve_i(e, 0, rng).max(0);
                    let below_max = state.power < 128;
                    for idx in 0..num_drops {
                        let ox = rng.get_random_f32_in_range(128.0) - 64.0;
                        let oy = rng.get_random_f32_in_range(128.0) - 64.0;
                        let kind = if below_max {
                            if idx == 0 {
                                ItemKind::BigPower
                            } else {
                                ItemKind::Power
                            }
                        } else {
                            ItemKind::Point
                        };
                        out.new_items.push(Self::make_item(
                            kind,
                            e.x + ox,
                            e.y + oy,
                            ItemState::Default,
                            state.power,
                            rng,
                        ));
                    }
                }
                154 => {
                    // ECL_SPAWN_POINT_ITEMS: `numPointItems` scattered point
                    // items within ±64 px of the enemy.
                    let num_items = resolve_i(e, 0, rng).max(0);
                    for _ in 0..num_items {
                        let ox = rng.get_random_f32_in_range(128.0) - 64.0;
                        let oy = rng.get_random_f32_in_range(128.0) - 64.0;
                        out.new_items.push(Self::make_item(
                            ItemKind::Point,
                            e.x + ox,
                            e.y + oy,
                            ItemState::Default,
                            state.power,
                            rng,
                        ));
                    }
                }
                124 => {
                    // ECL_SPAWN_ITEM: single item at the enemy position.
                    let kind = ItemKind::from_id(resolve_i(e, 0, rng));
                    out.new_items.push(Self::make_item(
                        kind,
                        e.x,
                        e.y,
                        ItemState::Default,
                        state.power,
                        rng,
                    ));
                }
                143 => {
                    // ECL_REMOVE_BULLETS_RADIUS: every bullet inside the circle
                    // becomes an auto-collected point item. Deferred to the end
                    // of the frame because the bullets live in the world.
                    out.remove_bullet_radius.push((
                        e.x,
                        e.y,
                        resolve_f(e, 0, rng).max(0.0),
                    ));
                }
                144 => {
                    // ECL_SET_PERIODIC_CALLBACK: run `sub` every `timer` frames.
                    let timer = resolve_i(e, 0, rng);
                    let sub = resolve_i(e, 1, rng);
                    e.periodic_timer = timer;
                    e.periodic_sub = if sub >= 0 { Some(sub as usize) } else { None };
                    e.periodic_counter = 0;
                    e.periodic_counter_sub = 0.0;
                    e.saved_ecl_args = Self::snapshot_ecl_args(e);
                }
                145 => {
                    // ECL_SET_BOSS_RUN_INTERRUPT: arm another boss's interrupt
                    // (`g_EnemyManager.bosses[args[0]]->runInterrupt = args[1]`).
                    out.boss_run_interrupts
                        .push((resolve_i(e, 0, rng), resolve_i(e, 1, rng)));
                }
                147 => {
                    // ECL_IDFK: writes the unused `g_EnemyManager.unused_9545f0`
                    // slot in the original; nothing reads it.
                }
                134 => {
                    // `ECL_CLEAR_LASERS` (`EclManager.cpp:1484-1488`) only
                    // clears this enemy's laser slot pointers; it does not stop
                    // the global laser instances.
                    e.laser_ids = [0; 32];
                }
                142 => {
                    e.invuln_timer = resolve_i(e, 0, rng).max(0);
                    e.invuln_timer_sub = 0.0;
                }
                146 => out.clear_bullets = Some(false),
                101 => {
                    // ECL_SET_HITBOX_SIZE
                    e.hitbox = [resolve_f(e, 0, rng), resolve_f(e, 1, rng), resolve_f(e, 2, rng)];
                }
                102 => {
                    // `enemyscript.cpp:1579`: `flags.contactDamage`
                    e.contact_damage = (ins.arg_i32(0) & 0xff) != 0;
                }
                153 => {
                    // ECL_SET_GRAZE_SIZE
                    e.graze_box = [resolve_f(e, 0, rng), resolve_f(e, 1, rng), resolve_f(e, 2, rng)];
                }
                148 => {
                    // ECL_SET_LIFE_CALLBACK: index, threshold, sub.
                    let idx = resolve_i(e, 0, rng).clamp(0, 3) as usize;
                    e.life_cb_thresholds[idx] = resolve_i(e, 1, rng);
                    e.life_cb_subs[idx] = resolve_i(e, 2, rng).max(0);
                }
                160 => {
                    let amt = resolve_i(e, 0, rng);
                    if state.add_cherry_plus(amt) {
                        out.border_activate = true;
                    }
                }
                150 => {
                    // ECL_SET_PRIMARY_VM_ROT_Z: `enemy->primaryVm.rotation.z`
                    // (this port rotates the enemy sprite with the same field).
                    e.vm.rotation[2] = resolve_f(e, 0, rng);
                }
                151 => {
                    // ECL_VEC_FROM_ANGLE_MAG: writes `(cos, sin) * magnitude`
                    // into the two float variables named by args 0 and 1
                    // (`sinf(angle) * mag` into args[1] first, as in the original).
                    let out_y = float_var_id(1);
                    let out_x = float_var_id(0);
                    let angle = resolve_f(e, 2, rng);
                    let mag = resolve_f(e, 3, rng);
                    Self::set_float_var(e, out_y, angle.sin() * mag);
                    Self::set_float_var(e, out_x, angle.cos() * mag);
                }
                155 => {
                    // ECL_RAND_EXIT_ANGLE: a random "fly away" angle biased away
                    // from the player near the horizontal edges of the field.
                    use std::f32::consts::PI;
                    let px = player_x;
                    let ex = e.local_x;
                    let angle = if (px < ex && ex > 96.0) || ex > 288.0 {
                        crate::core::zun_math::reduce_angle(
                            rng.get_random_f32() * (PI / 2.0) + 3.0 * PI / 4.0,
                        )
                    } else {
                        rng.get_random_f32() * (PI / 2.0) - PI / 4.0
                    };
                    Self::set_float_var(e, float_var_id(0), angle);
                }
                161 => {
                    // ECL_FREEZE_ECL_DURING_BOMB: skip this enemy's script while
                    // a bomb is running (`EnemyManager.cpp`).
                    e.freeze_ecl_during_bombs = resolve_i(e, 0, rng) != 0;
                }
                _ => {}
            }
            e.pc += 1;
        }
        // `currentContext.func` (`ECL_SET_EX_INS`) runs once per frame after
        // the script step for as long as it is registered, only while the
        // enemy is still alive (`EclManager.cpp:2097,2172-2175`).
        if e.hp > 0
            && let Some((index, args)) = e.persistent_ex
        {
            out.ex_requests.push((e.uid, index, args));
        }

        // `EclManager::RunEnemy` `done:` block (`enemyscript.cpp:1914-2135`):
        // runs both during `EnemyManager::Spawn` and during `EnemyManager::OnUpdate`.
        match e.move_mode {
            MoveMode::Axis => {}
            MoveMode::Polar => {
                e.angle = crate::core::zun_math::reduce_angle(
                    e.angle + framerate_mul * e.angular_vel,
                );
                e.speed += framerate_mul * e.accel;
                e.vx = e.angle.cos() * e.speed;
                e.vy = e.angle.sin() * e.speed;
                e.vz = 0.0;
                if e.move_interp_start_time > 0 {
                    crate::timer::sub_timer_one(
                        &mut e.move_interp_timer,
                        &mut e.move_interp_timer_sub,
                        framerate_mul,
                    );
                    if e.move_interp_timer <= 0 {
                        e.move_mode = MoveMode::Axis;
                    }
                }
            }
            MoveMode::Orbit => {
                e.sync_local_from_screen();
                e.orbit_angle = crate::core::zun_math::reduce_angle(
                    e.orbit_angle + framerate_mul * e.orbit_angle_vel,
                );
                e.orbit_radius += framerate_mul * e.orbit_radial_vel;
                let tx = e.local_move_interp_start_pos[0] + e.orbit_angle.cos() * e.orbit_radius;
                let ty = e.local_move_interp_start_pos[1] + e.orbit_angle.sin() * e.orbit_radius;
                e.vx = tx - e.local_x;
                e.vy = ty - e.local_y;
                e.angle = e.vy.atan2(e.vx);
                if e.move_interp_start_time > 0 {
                    crate::timer::sub_timer_one(
                        &mut e.move_interp_timer,
                        &mut e.move_interp_timer_sub,
                        framerate_mul,
                    );
                    if e.move_interp_timer <= 0 {
                        e.move_mode = MoveMode::Axis;
                    }
                }
            }
            MoveMode::Interp => {
                e.sync_local_from_screen();
                crate::timer::sub_timer_one(
                    &mut e.move_interp_timer,
                    &mut e.move_interp_timer_sub,
                    framerate_mul,
                );
                let mut t = if e.move_interp_start_time > 0 {
                    1.0 - (e.move_interp_timer as f32 + e.move_interp_timer_sub)
                        / e.move_interp_start_time as f32
                } else {
                    1.0
                };
                t = t.max(0.0);
                let t = Self::anm_ease(e.interp_easing, t);
                let tx = e.local_move_interp_start_pos[0] + e.move_interp[0] * t;
                let ty = e.local_move_interp_start_pos[1] + e.move_interp[1] * t;
                let tz = e.local_move_interp_start_pos[2] + e.move_interp[2] * t;
                e.vx = tx - e.local_x;
                e.vy = ty - e.local_y;
                e.vz = tz - e.z;
                if e.mirror {
                    e.vx = -e.vx;
                }
                e.angle = e.vy.atan2(e.vx);
                if e.move_interp_timer <= 0 {
                    e.move_mode = MoveMode::Axis;
                    let end_x = e.local_move_interp_start_pos[0] + e.move_interp[0];
                    let end_y = e.local_move_interp_start_pos[1] + e.move_interp[1];
                    e.set_local_xy(end_x, end_y);
                    e.z = e.local_move_interp_start_pos[2] + e.move_interp[2];
                    e.vx = 0.0;
                    e.vy = 0.0;
                    e.vz = 0.0;
                }
            }
        }
        if e.hp > 0 {
            if e.shoot_interval > 0 {
                crate::timer::tick_timer(
                    &mut e.shoot_timer,
                    &mut e.shoot_timer_sub,
                    framerate_mul,
                );
                if e.shoot_timer >= e.shoot_interval {
                    if let Some(props) = e.bullet_props {
                        Self::emit_bullet_props(
                            e,
                            &props,
                            player_x,
                            player_y,
                            mgr,
                            rng,
                            out,
                            framerate_mul,
                        );
                    }
                    e.shoot_timer = 0;
                    e.shoot_timer_sub = 0.0;
                }
            }
            Self::update_interps(e, framerate_mul);
        }
        crate::timer::tick_timer(&mut e.ecl_time, &mut e.ecl_time_sub, framerate_mul);
        // `EclManager.cpp:2247-2264`: drain the spellcard capture score once
        // per frame for boss slot 0 while the spellcard is still capturing.
        if e.is_boss && e.boss_id == 0 {
            let survival = e.keep_spell_card;
            let globals = e.ecl_globals.clone();
            if let Ok(mut g) = globals.lock()
                && g.spellcard_active && g.spellcard_capturing {
                    if !survival {
                        let base = SPELLCARD_SCORES
                            .get(g.spellcard_idx)
                            .copied()
                            .unwrap_or(0) as f32;
                        let mut score = (base
                            - (g.spellcard_timer as f32 + g.spellcard_timer_sub)
                                * g.spellcard_score_drain_rate as f32
                                / 60.0)
                            as i32;
                        score -= score % 10;
                        g.spellcard_capture_score = score;
                    }
                    let g = &mut *g;
                    crate::timer::tick_timer(
                        &mut g.spellcard_timer,
                        &mut g.spellcard_timer_sub,
                        framerate_mul,
                    );
                };
        }
        // `EclManager.cpp:2265-2281`: on Extra/Phantasm, boss spellcards from
        // `SPELLCARD_EX_BOSS_1` (index 118) hide and disable collisions for the
        // boss while `g_Player.bombInfo.isInUse` is set, lingering one frame
        // through `spellcardDelayTimer` after the bomb ends.
        if e.is_boss && state.stage >= 7 {
            let (spellcard_active, spellcard_idx) = e
                .ecl_globals
                .lock()
                .map_or((false, 0), |g| (g.spellcard_active, g.spellcard_idx));
            if bomb_in_use && spellcard_active && spellcard_idx >= 118 {
                e.invisible_on_bomb = true;
                e.spellcard_delay_timer = 1;
            } else if e.spellcard_delay_timer > 0 {
                e.spellcard_delay_timer -= 1;
            } else {
                e.invisible_on_bomb = false;
            }
        }
        false
    }

    /// Advances enemies, bullets, lasers, items, collisions, and Supernatural Border.
    /// Returns `true` if the player ran out of lives (Game Over).
    pub fn update(
        &mut self,
        player: &mut Player,
        state: &mut GameState,
        bomb_activated: bool,
        msg_wait: bool,
    ) -> bool {
        state.stage_frame += 1;

        // Bomb damage/cancellation now comes from `BombData::Bomb*Calc`
        // opening real `bomb_damage_regions` and `bomb_cancel_regions`.
        if bomb_activated
            && let Ok(mut g) = self.ecl_globals.lock() {
                g.spellcard_capture_score = 0;
                g.spellcard_capturing = false;
                g.spellcard_used_bomb = g.spellcard_active;
            }

        // Exactly ONE `global_anm()` lock for the whole frame. `run_enemy_ecl`,
        // `make_enemy` and `AnmVm::tick` all borrow this guard: taking the
        // manager lock again inside them re-enters a non-reentrant std::Mutex
        // and hangs the loop on the first `ECL_SET_ANM` (95) instruction.
        let mut out = EclStepOutputs::default();
        let anm_guard = global_anm().lock().ok();
        let mgr = anm_guard.as_deref();

        // Flush side-effects queued during `Player::OnUpdate` (calc chain
        // priority 8) before `EnemyManager::OnUpdate` (priority 10) runs so
        // `StopAllBullets`, `CollectAll`, `ClearAll`, death drops, and border
        // effects do not retroactively affect bullets/items spawned this frame.
        self.apply_player_events(player, state, mgr);
        out.bullet_budget =
            MAX_BULLETS.saturating_sub(self.bullets.iter().filter(|b| b.active).count());
        out.bullet_pool_blocked = self.prev_bullet_count >= MAX_BULLETS;

        // Exact port of `EnemyManager::OnUpdate` (`enemy.cpp:613-621`):
        // periodic rank increase on `mgr->frameTimer` while no dialogue is
        // running (continues ticking during boss fights unlike the timeline).
        if !msg_wait {
            let timer_limit = (2400 - state.lives.max(0) * 240).max(1);
            if self.frame_timer != self.frame_timer_prev
                && self.frame_timer % timer_limit == 0
            {
                state.add_sub_rank(100);
            }
        }

        // `ECL_GET_BOSS_INT` / `_FLOAT` (43/44) read another enemy's variables;
        // snapshot the bosses once per frame so the VM can consult them.
        let mut boss_views: Vec<Option<EclVarsView>> = {
            let mut slots: Vec<Option<EclVarsView>> = Vec::new();
            for e in &self.enemies {
                if e.is_boss && e.boss_id >= 0 {
                    let idx = e.boss_id as usize;
                    if slots.len() <= idx {
                        slots.resize(idx + 1, None);
                    }
                    slots[idx] = Some(EclVarsView::of(e));
                }
            }
            slots
        };

        let [plx, ply] = player.local_xy();
        self.step_ecl_timeline_from(
            msg_wait,
            state,
            mgr,
            plx,
            ply,
            player.z,
            &mut out,
            &mut boss_views,
            player.is_bomb_in_use(),
            self.effective_framerate_multiplier,
        );
        if let Some(msg_id) = self.pending_msg {
            // `GuiImpl::MsgRead`: timeline opcode 8 runs inside
            // `EnemyManager::OnUpdate` before `ItemManager::UpdateItems`, so
            // bullets converted to auto-collecting items tick on this frame.
            self.clear_for_msg(state);
            if msg_id % 10 == 0 && state.stage >= 6 {
                self.bullet_item_type = crate::gamemanager::ItemKind::Star;
            }
        }

        let stage_factor = if state.stage >= 5 { 10 } else { state.stage * 2 };
        let mut boss_removed = false;

        // Single-pass `EnemyManager::OnUpdate` loop (`enemy.cpp:637-1055`):
        // ECL execution, movement, OOB despawn, sprite step, player contact,
        // player-shot damage/homing, death/item drops, hit-flash, and timers
        // run per enemy slot in index order so `g_Rng` and `g_EffectManager`
        // interleaving across enemies matches the original.
        {
            let mut enemies = std::mem::take(&mut self.enemies);
            let mut enemy_idx = 0usize;
            while enemy_idx < enemies.len() {
                if !enemies[enemy_idx].active {
                    enemy_idx += 1;
                    continue;
                }
                // `ECL_FREEZE_ECL_DURING_BOMB` (161): while a bomb runs or the
                // player is not Alive, skip script, movement, collisions and
                // timer increment (`enemy.cpp:645-649`, `goto flash`).
                if enemies[enemy_idx].freeze_ecl_during_bombs
                    && (player.bomb_timer > 0
                        || player.player_state != crate::player::PlayerState::Alive)
                {
                    let e = &mut enemies[enemy_idx];
                    e.last_collision_out = 0;
                    apply_enemy_damage_feedback(e, false);
                    Self::update_enemy_effects(e);
                    if e.invuln_timer > 0 {
                        crate::timer::sub_timer_one(
                            &mut e.invuln_timer,
                            &mut e.invuln_timer_sub,
                            self.effective_framerate_multiplier,
                        );
                    }
                    Self::refresh_boss_view(&mut boss_views, e);
                    enemy_idx += 1;
                    continue;
                }
                'enemy_body: {
                for _again in 0..16 {
                let mut resume = false;
                loop {
                    out.bullet_budget = MAX_BULLETS.saturating_sub(
                        self.bullets.iter().filter(|b| b.active).count() + out.new_bullets.len(),
                    );
                    out.bullet_pool_blocked = self.prev_bullet_count >= MAX_BULLETS;
                    let [plx, ply] = player.local_xy();
                    let paused = if let Some(ecl_ref) = self.ecl.as_ref() {
                        let p = Self::run_enemy_ecl_from(
                            &mut enemies[enemy_idx],
                            ecl_ref,
                            self.enm_anm.as_str(),
                            mgr,
                            plx,
                            ply,
                            state,
                            &mut self.rng,
                            &mut out,
                            &boss_views,
                            player.is_bomb_in_use(),
                            self.effective_framerate_multiplier,
                            player.z,
                            resume,
                        );
                        Self::apply_boss_run_interrupts(&mut enemies, &mut out);
                        Self::refresh_boss_view(&mut boss_views, &enemies[enemy_idx]);
                        if !out.new_enemies.is_empty() {
                            let pending = std::mem::take(&mut out.new_enemies);
                            for child in pending {
                                Self::spawn_enemy_now(
                                    &mut enemies,
                                    Some(ecl_ref),
                                    self.enm_anm.as_str(),
                                    mgr,
                                    &mut self.rng,
                                    &self.ecl_globals,
                                    state,
                                    plx,
                                    ply,
                                    player.z,
                                    &mut out,
                                    &mut boss_views,
                                    player.is_bomb_in_use(),
                                    self.effective_framerate_multiplier,
                                    child,
                                );
                            }
                        }
                        p
                    } else {
                        false
                    };
                    // `EnemyManager::OnUpdate` spawns bullets/items directly
                    // into the fixed pools; flush before applying any inline
                    // one-shot EX (opcode 121) or persistent EX (opcode 122).
                    if !out.new_bullets.is_empty() {
                        let active_count = self.bullets.iter().filter(|b| b.active).count();
                        let budget = MAX_BULLETS.saturating_sub(active_count);
                        if out.new_bullets.len() > budget {
                            out.new_bullets.truncate(budget);
                        }
                        if self.screen_clear_time != 0 {
                            for b in &mut out.new_bullets {
                                if b.more_flags & 0x1000 == 0 {
                                    enter_bullet_despawn(b, mgr);
                                }
                            }
                        }
                        self.insert_spawned_bullets(std::mem::take(&mut out.new_bullets));
                    }
                    if !out.laser_ops.is_empty() {
                        apply_laser_ops(
                            &mut self.lasers,
                            std::mem::take(&mut out.laser_ops),
                            player,
                            self.screen_clear_time,
                        );
                    }
                    if !out.new_items.is_empty() {
                        self.insert_items(std::mem::take(&mut out.new_items));
                    }
                    if out.border_activate {
                        out.border_activate = false;
                        player.try_activate_border_with_rng(state, msg_wait, mgr, &mut self.rng);
                    }
                    if !out.ex_requests.is_empty() {
                        let requests = std::mem::take(&mut out.ex_requests);
                        self.enemies = std::mem::take(&mut enemies);
                        let mut ex_spawns = Vec::new();
                        for (uid, index, args) in requests {
                            if std::env::var_os("TH07_TRACE_EX").is_some() && state.stage == 2 {
                                eprintln!(
                                    "  [ex-f] sf={} idx={} args={:?}",
                                    state.stage_frame, index, args
                                );
                            }
                            ex_spawns.extend(self.apply_ex_ins(
                                uid,
                                index,
                                &args,
                                state.difficulty,
                                player.x,
                                player.y,
                                mgr,
                            ));
                        }
                        enemies = std::mem::take(&mut self.enemies);
                        if !ex_spawns.is_empty() {
                            let [plx, ply] = player.local_xy();
                            for child in ex_spawns {
                                Self::spawn_enemy_now(
                                    &mut enemies,
                                    self.ecl.as_ref(),
                                    self.enm_anm.as_str(),
                                    mgr,
                                    &mut self.rng,
                                    &self.ecl_globals,
                                    state,
                                    plx,
                                    ply,
                                    player.z,
                                    &mut out,
                                    &mut boss_views,
                                    player.is_bomb_in_use(),
                                    self.effective_framerate_multiplier,
                                    child,
                                );
                            }
                        }
                        Self::refresh_boss_view(&mut boss_views, &enemies[enemy_idx]);
                    }
                    if let Some(info) = out.spellcard_end.take() {
                        if std::env::var_os("TH07_TRACE_SPELLS").is_some() && state.stage == 2 {
                            eprintln!(
                                "  [spell-end] sf={} idx={} failed={} capturing={} cap={} graze={}",
                                state.stage_frame,
                                info.spellcard_idx,
                                info.failed,
                                info.capturing,
                                info.capture_score,
                                info.graze_bonus_score
                            );
                        }
                        // `EndSpellCard` (`enemyscript.cpp:760-775`): clear bullets
                        // into the item pool FIRST, then clear non-boss enemies for
                        // bonus so item pool order and same-frame minion `deathSub`
                        // execution match C++.
                        self.pending_end_spellcard_banner = true;
                        if !info.failed {
                            let mut bonus_score = self.despawn_bullets(8000, true);
                            bonus_score += Self::clear_non_boss_enemies_for_bonus(
                                &mut enemies,
                                &mut out.new_items,
                                &mut self.pending_popups,
                                8000,
                                0,
                            );
                            if !out.new_items.is_empty() {
                                self.insert_items(std::mem::take(&mut out.new_items));
                            }
                            if bonus_score != 0 {
                                state.add_score_tag(bonus_score as u64, "clear_bonus");
                                self.pending_gui_bonus_score = Some(bonus_score);
                            }
                            if info.capturing {
                                let capture_bonus =
                                    info.capture_score + info.graze_bonus_score;
                                self.pending_gui_spellcard_bonus = Some(capture_bonus);
                                state.add_score_tag(capture_bonus.max(0) as u64, "spell");
                                state.spell_cards_captured += 1;
                                self.pending_spellcard_capture =
                                    Some((info.spellcard_idx, capture_bonus.max(0)));
                            }
                        }
                        let _ = info.name;
                    }
                    if !paused {
                        break;
                    }
                    resume = true;
                }
                if out.remove_non_boss_enemies {
                    out.remove_non_boss_enemies = false;
                    Self::clear_non_boss_enemies_for_bonus(
                        &mut enemies,
                        &mut out.new_items,
                        &mut self.pending_popups,
                        8000,
                        0,
                    );
                }
                if !out.new_items.is_empty() {
                    self.insert_items(std::mem::take(&mut out.new_items));
                }
                if let Some(spawn_items) = out.clear_bullets.take() {
                    let include_flags4 = std::mem::take(&mut out.clear_all_lasers);
                    if spawn_items {
                        self.cancel_all_bullets(state);
                    } else {
                        self.remove_all_bullets_default(include_flags4, mgr);
                    }
                }
                let e = &mut enemies[enemy_idx];
                if !e.active {
                    state.replay_event_flags |= crate::replay::replay_event::ENEMY_KILLED;
                    Self::reset_enemy_effects(e);
                    break 'enemy_body;
                }

                // `enemy.cpp:657-666`: `ClampPos(); Move(); ClampPos();` (and
                // the attached specialEffect movement) are skipped entirely
                // when `disableMovement` is set by EX 0, while trail history
                // still records the stationary position below.
                if !e.disable_movement {
                    Self::clamp_pos(e);
                    // `Enemy::Move()` (`enemy.cpp:26-40`): record the delta
                    // from the previous `Move()` position BEFORE integrating
                    // this frame's velocity, then update `prevPos` and add
                    // velocity scaled by `effectiveFramerateMultiplier`.
                    e.delta_pos = [
                        e.local_x - e.local_prev_pos[0],
                        e.local_y - e.local_prev_pos[1],
                        e.z - e.local_prev_pos[2],
                    ];
                    e.local_prev_pos = [e.local_x, e.local_y, e.z];
                    e.prev_pos = [e.x, e.y, e.z];
                    let move_mul = self.effective_framerate_multiplier;
                    let next_lx = if e.mirror {
                        e.local_x - e.vx * move_mul
                    } else {
                        e.local_x + e.vx * move_mul
                    };
                    let next_ly = e.local_y + e.vy * move_mul;
                    e.set_local_xy(next_lx, next_ly);
                    e.z += e.vz * move_mul;
                    Self::clamp_pos(e);
                    // `enemy.cpp:662-665`: the spellcard ring follows the
                    // enemy with 1/16 easing unless customSpecialEffectPos is set.
                    if !e.custom_special_effect_pos
                        && let Some(slot) = e.special_effect
                    {
                        let target = [e.x - PLAYFIELD_X, e.y - PLAYFIELD_Y, e.z];
                        if let Ok(mut fx) = crate::effect::global_effects().lock()
                            && let Some(effect) = fx.effect_mut(slot)
                        {
                            for k in 0..3 {
                                effect.pos[k] += (target[k] - effect.pos[k]) / 16.0;
                            }
                        }
                    }
                }
                if e.trail_flags != 0 && e.trail_count > 0 {
                    let count = e.trail_count as usize;
                    for j in (1..count).rev() {
                        e.enemy_history[j] = e.enemy_history[j - 1];
                    }
                    e.enemy_history[0] = EnemyHistory {
                        pos: [e.local_x, e.local_y, e.z],
                        velocity: [e.vx, e.vy, e.vz],
                        angle: e.angle,
                    };
                }

                // `enemyscript.cpp:2018-2071`: turning sprite scripts from
                // opcode 96 are selected from horizontal velocity and
                // `mirrored`, starting at `turnStill` when `spriteDirection`
                // is still `0xff`.
                if e.hp > 0 && e.turn_left >= 0 {
                    let dir = if !e.mirror {
                        if e.vx < -0.01 {
                            1
                        } else if e.vx > 0.01 {
                            2
                        } else {
                            0
                        }
                    } else if e.vx < -0.01 {
                        2
                    } else if e.vx > 0.01 {
                        1
                    } else {
                        0
                    };
                    if e.sprite_direction != dir {
                        let script_id = match dir {
                            0 => {
                                if e.sprite_direction == 255 {
                                    e.turn_still
                                } else if e.sprite_direction == 1 {
                                    e.turn_still_from_left
                                } else {
                                    e.turn_still_from_right
                                }
                            }
                            1 => e.turn_left,
                            _ => e.turn_right,
                        };
                        if script_id >= 0 {
                            e.vm.start_script(&self.enm_anm, script_id as u32);
                            if let Some(mgr) = mgr {
                                e.vm.tick_with_rng(mgr, &mut self.rng);
                            }
                        }
                        e.sprite_direction = dir;
                    }
                }

                // `enemy.cpp:679-702`: sprite-size `IsInPlayArea` and OOB
                // despawn. Enemies only despawn after they have entered the
                // playfield at least once (`isInBounds`), and `Enemy::Despawn`
                // sets `replay_event::ENEMY_KILLED` (`enemy.cpp:550`).
                let sprite = mgr.and_then(|m| {
                    let key = e
                        .vm
                        .sprite_anm_key
                        .as_deref()
                        .unwrap_or(e.vm.anm_key.as_str());
                    m.get_sprite(key, e.vm.active_sprite_id)
                });
                let (sw, sh) = match sprite {
                    Some(sp) => (sp.width, sp.height),
                    None => {
                        if mgr.is_some_and(|m| m.get(&e.vm.anm_key).is_some()) {
                            e.hidden = true;
                        }
                        (e.hitbox[0].max(1.0), e.hitbox[1].max(1.0))
                    }
                };
                let head_in = crate::gamemanager::is_in_bounds(
                    e.local_x,
                    e.local_y,
                    sw,
                    sh,
                );
                if !e.hidden && !e.is_in_bounds && head_in {
                    e.is_in_bounds = true;
                }
                let should_oob_despawn = if e.is_in_bounds && !e.stays_offscreen {
                    if e.trail_flags == 0 {
                        !head_in
                    } else if !head_in {
                        let count = e.trail_count.max(0) as usize;
                        let tail_idx = count
                            .saturating_sub(1)
                            .min(e.enemy_history.len() - 1);
                        let tail = e.enemy_history[tail_idx].pos;
                        !crate::gamemanager::is_in_bounds(tail[0], tail[1], sw, sh)
                    } else {
                        false
                    }
                } else {
                    false
                };
                if should_oob_despawn {
                    e.active = false;
                    state.replay_event_flags |= crate::replay::replay_event::ENEMY_KILLED;
                    if e.is_boss {
                        out.boss_present = Some(false);
                    }
                    Self::reset_enemy_effects(e);
                    break 'enemy_body;
                }

                // `enemy.cpp:704-712`: CheckLifeCallback / CheckTimerCallback
                // run AFTER `RunEnemy` + `Move` + OOB despawn, looping back to
                // `again:` when a callback transitions to a new sub.
                if Self::check_life_callback(&mut enemies[enemy_idx]) {
                    enemies[enemy_idx].clear_minions = false;
                    Self::wipe_non_boss_minions(&mut enemies);
                    continue;
                }
                if enemies[enemy_idx].timer_cb_threshold >= 0
                    && Self::check_timer_callback(&mut enemies[enemy_idx], state, &mut out)
                {
                    enemies[enemy_idx].clear_minions = false;
                    Self::wipe_non_boss_minions(&mut enemies);
                    if let Some(spawn_items) = out.clear_bullets.take() {
                        let include_flags4 = std::mem::take(&mut out.clear_all_lasers);
                        if spawn_items {
                            self.cancel_all_bullets(state);
                        } else {
                            self.remove_all_bullets_default(include_flags4, mgr);
                        }
                    }
                    continue;
                }
                break;
                }
                let e = &mut enemies[enemy_idx];

                // `enemy.cpp:711-720`: step primary and sub-ANM VMs after OOB
                // despawn check so despawned enemies do not consume `g_Rng`.
                if let Some(mgr) = mgr {
                    e.vm.tick_with_rng(mgr, &mut self.rng);
                    for slot in &mut e.sub_vms {
                        if let Some(vm) = slot {
                            vm.pos = [e.x, e.y, 0.3];
                            vm.tick_with_rng(mgr, &mut self.rng);
                            if vm.finished {
                                *slot = None;
                            }
                        }
                    }
                }

                // `enemy.cpp:721-885`: contact damage, player shot damage,
                // cherry-plus, score, HP loss, and homing target selection.
                let mut hit = false;
                e.last_collision_out = 0;
                if !e.hidden && !e.invisible_on_bomb {
                    if e.shootable && e.contact_damage {
                        let base_box = [e.hitbox[0], e.hitbox[1]];
                        let loss = Self::enemy_contact_collision(
                            player,
                            state,
                            &mut self.rng,
                            mgr,
                            &self.ecl_globals,
                            e.grazeable,
                            e.shootable,
                            e.is_boss,
                            e.timer,
                            [e.local_x, e.local_y],
                            base_box,
                        );
                        if loss > 0 {
                            e.hp -= loss;
                        }
                        if e.trail_flags != 0 && e.trail_interval > 1 {
                            let mut j = 1usize;
                            while j < e.trail_interval as usize
                                && j < e.enemy_history.len()
                            {
                                let box_now = if e.trail_flags & 2 != 0 {
                                    let frac = j as f32 / e.trail_interval as f32;
                                    [
                                        base_box[0] - base_box[0] * frac,
                                        base_box[1] - base_box[1] * frac,
                                    ]
                                } else {
                                    base_box
                                };
                                let p = e.enemy_history[j].pos;
                                let loss = Self::enemy_contact_collision(
                                    player,
                                    state,
                                    &mut self.rng,
                                    mgr,
                                    &self.ecl_globals,
                                    e.grazeable,
                                    e.shootable,
                                    e.is_boss,
                                    e.timer,
                                    [p[0], p[1]],
                                    box_now,
                                );
                                if loss > 0 {
                                    e.hp -= loss;
                                }
                                j += 6;
                            }
                        }
                    }

                    e.last_damage = 0.0;
                    if e.shootable && e.hit_by_shots {
                        let bomb_in_use = player.is_bomb_in_use();
                        let shot_ctx = Self::effect_ctx(player.x, player.y, state);
                        let mut collision_out = 0i32;
                        let mut raw_damage = player.calc_damage_to_enemy_local(
                            [e.local_x, e.local_y],
                            [e.hitbox[0], e.hitbox[1]],
                            bomb_in_use,
                            &mut self.rng,
                            Some(&shot_ctx),
                            mgr,
                            &mut collision_out,
                        );
                        if e.graze_box[0] > 0.0 {
                            let graze_damage = player.calc_damage_to_enemy_local(
                                [e.local_x, e.local_y],
                                [e.graze_box[0], e.graze_box[1]],
                                bomb_in_use,
                                &mut self.rng,
                                Some(&shot_ctx),
                                mgr,
                                &mut collision_out,
                            );
                            if collision_out == 0 {
                                raw_damage += (graze_damage as f32 / 2.5) as i32;
                            }
                        }
                        e.last_collision_out = collision_out;

                        if raw_damage > 0 {
                            let mut damage = raw_damage;
                            if (e.is_boss || !player.focused) && !bomb_in_use {
                                let mut cherry_gain = if e.is_boss && !player.focused {
                                    damage / (10 - stage_factor / 3) * 10
                                } else {
                                    damage / (30 - stage_factor) * 10
                                };
                                cherry_gain = cherry_gain.min(70);
                                if cherry_gain == 0 && (!player.focused || (e.timer & 1) != 0) {
                                    cherry_gain = 10;
                                }
                                if state.shot_type == crate::gamemanager::ShotType::ReimuA {
                                    if (cherry_gain == 20 || cherry_gain == 30)
                                        && (e.timer & 1) != 0
                                    {
                                        cherry_gain -= 10;
                                    }
                                    if (5..=6).contains(&state.stage) && !e.is_boss {
                                        damage /= 2;
                                    }
                                    if state.stage == 4 && !e.is_boss {
                                        damage -= damage / 4 + damage / 16;
                                    }
                                }
                                if cherry_gain != 0 && state.add_cherry_plus(cherry_gain) {
                                    // `enemy.cpp:784` -> `GameManager::AddBonusPoints` ->
                                    // `StartBombState` activates Border immediately so later
                                    // enemies in the same `EnemyManager::OnUpdate` pass (e.g.
                                    // Ran's `sub=114` grazeable Chen trail) see `BorderState::Active`.
                                    player.try_activate_border_with_rng(
                                        state,
                                        msg_wait,
                                        mgr,
                                        &mut self.rng,
                                    );
                                }
                            }
                            if damage >= 70 {
                                damage = 70;
                            }
                            state.add_score_tag((damage / 5 * 10) as u64, "damage");
                            if e.takes_damage {
                                let (spellcard_active, spellcard_used_bomb) = self
                                    .ecl_globals
                                    .lock()
                                    .map_or((false, false), |g| {
                                        (g.spellcard_active, g.spellcard_used_bomb)
                                    });
                                if spellcard_active {
                                    if collision_out == 0 {
                                        if damage > 7 {
                                            damage /= 7;
                                        } else if damage != 0 {
                                            damage = 1;
                                        }
                                    } else if spellcard_used_bomb {
                                        if damage > 2 {
                                            damage = (damage as f32 / 2.5) as i32;
                                        } else if damage != 0 {
                                            damage = 1;
                                        }
                                    } else {
                                        damage = 0;
                                    }
                                }
                                if e.invuln_timer > 0 {
                                    if e.is_boss {
                                        damage /= 9;
                                    } else {
                                        damage = 0;
                                    }
                                }
                                e.hp -= damage;
                                e.last_damage = damage as f32;
                            }
                            hit = true;
                        }

                        // Homing / Sakuya target selection (`enemy.cpp:855-885`).
                        let sakuya = matches!(
                            state.shot_type,
                            crate::gamemanager::ShotType::SakuyaA
                                | crate::gamemanager::ShotType::SakuyaB
                        );
                        let [plx, ply] = player.local_xy();
                        if e.is_boss {
                            let diff_x = player.local_pos_of_last_enemy_hit[0] - plx;
                            let enemy_diff_x = e.local_x - plx;
                            if !player.targeting_enemy || diff_x.abs() > enemy_diff_x.abs() {
                                player.position_of_last_enemy_hit = [e.x, e.y];
                                player.local_pos_of_last_enemy_hit = [e.local_x, e.local_y];
                            }
                            if sakuya {
                                let diff_x = player.local_sakuya_target_position[0] - plx;
                                let angle = (e.local_y - ply).atan2(e.local_x - plx);
                                if (-std::f32::consts::TAU / 3.0
                                    ..=-std::f32::consts::PI / 3.0)
                                    .contains(&angle)
                                    && (!player.targeting_enemy
                                        || diff_x.abs() > enemy_diff_x.abs())
                                {
                                    player.sakuya_target_position = [e.x, e.y];
                                    player.local_sakuya_target_position = [e.local_x, e.local_y];
                                    player.targeting_enemy = true;
                                }
                            } else {
                                player.targeting_enemy = true;
                            }
                        }
                        if !player.targeting_enemy {
                            if player.local_pos_of_last_enemy_hit[1] < e.local_y {
                                player.position_of_last_enemy_hit = [e.x, e.y];
                                player.local_pos_of_last_enemy_hit = [e.local_x, e.local_y];
                            }
                            if sakuya && player.local_sakuya_target_position[1] < -900.0 {
                                let angle = (e.local_y - ply).atan2(e.local_x - plx);
                                if (-std::f32::consts::TAU / 3.0
                                    ..=-std::f32::consts::PI / 3.0)
                                    .contains(&angle)
                                {
                                    player.sakuya_target_position = [e.x, e.y];
                                    player.local_sakuya_target_position = [e.local_x, e.local_y];
                                }
                            }
                        }
                    }
                }

                // `enemy.cpp:890-991`: defeated enemy, item drop, death
                // effects, SFX, and death callback.
                if e.hp <= 0 && e.shootable {
                    e.life_cb_thresholds.fill(-1);
                    e.timer_cb_threshold = -1;
                    e.timer_cb_sub = None;
                    e.periodic_sub = None;
                    let death_mode = e.death_mode;
                    let pos = [e.x - PLAYFIELD_X, e.y - PLAYFIELD_Y, e.z];
                    let death_ctx = Self::effect_ctx(player.x, player.y, state);
                    match death_mode {
                        3 => {
                            e.hp = 1;
                            e.takes_damage = false;
                            e.death_mode = 0;
                            boss_removed = true;
                            state.replay_event_flags |= crate::replay::replay_event::ENEMY_KILLED;
                            if e.death_anm[0] >= 0
                                && let Ok(mut fx) = crate::effect::global_effects().lock()
                            {
                                for _ in 0..3 {
                                    fx.spawn_effect(
                                        e.death_anm[0],
                                        pos,
                                        1,
                                        0xffff_ffff,
                                        &mut self.rng,
                                        &death_ctx,
                                        mgr,
                                    );
                                }
                            }
                        }
                        1 => {
                            state.add_score_tag(e.score_value, "kill");
                            e.shootable = false;
                            if e.is_boss {
                                boss_removed = true;
                                Self::reset_enemy_effects(e);
                            }
                        }
                        0 => {
                            state.add_score_tag(e.score_value, "kill");
                            e.active = false;
                            if e.is_boss {
                                boss_removed = true;
                                Self::reset_enemy_effects(e);
                            }
                        }
                        _ => {}
                    }
                    let mut do_boss_death_clear = false;
                    if death_mode != 3 {
                        state.replay_event_flags |= crate::replay::replay_event::ENEMY_KILLED;
                        let drop_state = if e.last_collision_out != 0 {
                            ItemState::AutoCollect
                        } else {
                            ItemState::Default
                        };
                        if e.item_drop >= 0 {
                            let kind = ItemKind::from_id(e.item_drop);
                            if let Ok(mut fx) = crate::effect::global_effects().lock() {
                                fx.spawn_effect(
                                    e.death_anm[1] + 4,
                                    pos,
                                    3,
                                    0xffff_ffff,
                                    &mut self.rng,
                                    &death_ctx,
                                    mgr,
                                );
                            }
                            let item = Self::make_item(
                                kind,
                                e.x,
                                e.y,
                                drop_state,
                                state.power,
                                &mut self.rng,
                            );
                            self.insert_item(item);
                        } else if e.item_drop == -1 {
                            if i32::from(self.random_item_spawn_idx) % 3 == 0 {
                                if let Ok(mut fx) = crate::effect::global_effects().lock() {
                                    fx.spawn_effect(
                                        e.death_anm[1] + 4,
                                        pos,
                                        6,
                                        0xffff_ffff,
                                        &mut self.rng,
                                        &death_ctx,
                                        mgr,
                                    );
                                }
                                let table_len = crate::item::ITEM_DROP_TABLE.len();
                                let idx = usize::from(self.random_item_table_idx) % table_len;
                                let kind = ItemKind::from_id(i32::from(
                                    crate::item::ITEM_DROP_TABLE[idx],
                                ));
                                let item = Self::make_item(
                                    kind,
                                    e.x,
                                    e.y,
                                    drop_state,
                                    state.power,
                                    &mut self.rng,
                                );
                                self.insert_item(item);
                                self.random_item_table_idx = ((idx + 1) % table_len) as u16;
                            }
                            self.random_item_spawn_idx = self.random_item_spawn_idx.wrapping_add(1);
                        }
                        if e.is_boss && !self.spellcard_active() {
                            do_boss_death_clear = true;
                        }
                        e.hp = 0;
                    }
                    if do_boss_death_clear {
                        // `enemy.cpp:948-959`: boss death outside a spellcard
                        // clears bullets and non-boss enemies inline so
                        // later-slot enemies see `life = 0` on the same frame
                        // and item pool order matches C++.
                        let mut bonus_score = self.despawn_bullets(8000, true);
                        let mut clear_items = Vec::new();
                        bonus_score = Self::clear_non_boss_enemies_for_bonus(
                            &mut enemies,
                            &mut clear_items,
                            &mut self.pending_popups,
                            8000,
                            bonus_score,
                        );
                        if !clear_items.is_empty() {
                            self.insert_items(clear_items);
                        }
                        if bonus_score != 0 {
                            state.add_score_tag(bonus_score as u64, "boss_clear");
                            self.pending_gui_bonus_score = Some(bonus_score);
                        }
                    }
                    let e = &mut enemies[enemy_idx];
                    if e.death_anm[0] >= 0
                        && let Ok(mut fx) = crate::effect::global_effects().lock()
                    {
                        fx.spawn_effect(
                            e.death_anm[0],
                            pos,
                            1,
                            0xffff_ffff,
                            &mut self.rng,
                            &death_ctx,
                            mgr,
                        );
                        fx.spawn_effect(
                            e.death_anm[1] + 4,
                            pos,
                            4,
                            0xffff_ffff,
                            &mut self.rng,
                            &death_ctx,
                            mgr,
                        );
                    }
                    if let Ok(snd) = global_sound().lock() {
                        snd.play_sfx(2 + (enemy_idx & 1));
                    }
                    if let Some(cb) = e.death_cb_sub.take() {
                        e.life_cb_thresholds.fill(-1);
                        e.timer_cb_threshold = -1;
                        e.timer_cb_sub = None;
                        e.periodic_sub = None;
                        e.bullet_props = None;
                        e.shoot_interval = 0;
                        e.bullet_rank_speed = [-0.5, 0.5];
                        e.bullet_rank_amount1 = [0, 0];
                        e.bullet_rank_amount2 = [0, 0];
                        e.call_stack.clear();
                        e.wait_timer = 0;
                        e.sub_id = Some(cb);
                        e.pc = 0;
                        e.ecl_time = 0;
                    }
                }

                // `flash:` (`enemy.cpp:992-1046`): hit flash, effect follow,
                // and per-enemy `callbackTimer` / `invulnTimer` tick.
                let e = &mut enemies[enemy_idx];
                apply_enemy_damage_feedback(e, hit);
                Self::update_enemy_effects(e);
                let spd = self.effective_framerate_multiplier;
                crate::timer::tick_timer(&mut e.timer, &mut e.timer_sub, spd);
                if e.invuln_timer > 0 {
                    crate::timer::sub_timer_one(
                        &mut e.invuln_timer,
                        &mut e.invuln_timer_sub,
                        spd,
                    );
                }
                if !e.active {
                    Self::reset_enemy_effects(e);
                }
                Self::refresh_boss_view(&mut boss_views, e);
                }
                enemy_idx += 1;
            }
            self.enemies = enemies;
        }

        if out.border_activate {
            out.border_activate = false;
            player.try_activate_border_with_rng(state, msg_wait, mgr, &mut self.rng);
        }
        self.spellcard_seconds_remaining = out.spellcard_seconds_remaining;

        if !out.ex_requests.is_empty() {
            let requests = std::mem::take(&mut out.ex_requests);
            let difficulty = state.difficulty;
            for (uid, index, args) in requests {
                if std::env::var_os("TH07_TRACE_EX").is_some() && state.stage == 2 {
                    eprintln!(
                        "  [ex-f] sf={} idx={} args={:?}",
                        state.stage_frame, index, args
                    );
                }
                let ex_spawns = self.apply_ex_ins(
                    uid,
                    index,
                    &args,
                    difficulty,
                    player.x,
                    player.y,
                    mgr,
                );
                if !ex_spawns.is_empty() {
                    let mut enemies = std::mem::take(&mut self.enemies);
                    for child in ex_spawns {
                        Self::spawn_enemy_now(
                            &mut enemies,
                            self.ecl.as_ref(),
                            self.enm_anm.as_str(),
                            mgr,
                            &mut self.rng,
                            &self.ecl_globals,
                            state,
                            player.x,
                            player.y,
                            player.z,
                            &mut out,
                            &mut boss_views,
                            player.is_bomb_in_use(),
                            self.effective_framerate_multiplier,
                            child,
                        );
                    }
                    self.enemies = enemies;
                }
            }
        }

        if let Some(begin) = out.spellcard_begin.take() {
            if std::env::var("TH07_TRACE_SPELLS")
                .ok()
                .and_then(|v| v.parse::<i32>().ok())
                .is_some_and(|s| s == 0 || s == state.stage)
            {
                eprintln!(
                    "  [spell-begin S{}] sf={} idx={} name={:?}",
                    state.stage, state.stage_frame, begin.0, begin.2
                );
            }
            self.pending_spellcard_begin = Some(begin);
        }
        if let Some(info) = out.spellcard_end.take() {
            if std::env::var_os("TH07_TRACE_SPELLS").is_some() && state.stage == 2 {
                eprintln!(
                    "  [spell-end] sf={} idx={} failed={} capturing={} cap={} graze={}",
                    state.stage_frame,
                    info.spellcard_idx,
                    info.failed,
                    info.capturing,
                    info.capture_score,
                    info.graze_bonus_score
                );
            }
            // `EclManager::EndSpellcard` (`EclManager.cpp:760-846`).
            self.pending_end_spellcard_banner = true;
            if !info.failed {
                let mut bonus_score = self.despawn_bullets(8000, true);
                bonus_score += if info.enemies_cleared {
                    info.enemy_bonus
                } else {
                    self.remove_all_enemies(8000, 0)
                };
                if bonus_score != 0 {
                    state.add_score_tag(bonus_score as u64, "clear_bonus");
                    self.pending_gui_bonus_score = Some(bonus_score);
                }
                if info.capturing {
                    let capture_bonus = info.capture_score + info.graze_bonus_score;
                    self.pending_gui_spellcard_bonus = Some(capture_bonus);
                    state.add_score_tag(capture_bonus.max(0) as u64, "spell");
                    state.spell_cards_captured += 1;
                    self.pending_spellcard_capture =
                        Some((info.spellcard_idx, capture_bonus.max(0)));
                }
            }
            let _ = info.name;
        }
        if let Some(spawn_items) = out.clear_bullets {
            if spawn_items {
                self.cancel_all_bullets(state);
            } else {
                // `RemoveAllBullets(ITEM_STATE_DEFAULT)` or `(10)` (`BulletManager.cpp:479-524`).
                self.remove_all_bullets_default(out.clear_all_lasers, mgr);
            }
        }
        // `ECL_REMOVE_BULLETS_RADIUS` (143): each cleared bullet becomes an
        // auto-collected point item (`BulletManager::RemoveBulletsInRadius`).
        for (cx, cy, radius) in out.remove_bullet_radius {
            let r2 = radius * radius;
            let mut cleared = Vec::new();
            let oob_frames = &mut self.bullet_slot_oob_frames;
            self.bullets.retain(|b| {
                if b.active
                    && b.spawn_state != BulletSpawnState::Despawn
                    && (b.x - cx) * (b.x - cx) + (b.y - cy) * (b.y - cy) <= r2
                {
                    if (b.slot as usize) < MAX_BULLETS {
                        oob_frames[b.slot as usize] = 0;
                    }
                    cleared.push((b.x, b.y));
                    false
                } else {
                    true
                }
            });
            for (x, y) in cleared {
                self.insert_item(Self::make_auto_item(ItemKind::PointBullet, x, y));
            }
        }
        if let Some(present) = out.boss_present.take() {
            self.boss_spawned = present;
        }
        if let Some(marker_interrupt) = out.boss_marker_interrupt.take() {
            self.pending_boss_marker_interrupt = Some(marker_interrupt);
        }
        self.pending_boss_health_ops
            .extend(std::mem::take(&mut out.boss_health_ops));
        if out.remove_non_boss_enemies {
            // `ECL_REMOVE_ALL_ENEMIES` (94) -> `EnemyManager::RemoveAllEnemies`.
            self.remove_all_enemies(8000, 0);
        }
        if out.clear_special_effects {
            // `EndSpellcard` releases every boss's special ring.
            for e in &mut self.enemies {
                if !e.is_boss {
                    continue;
                }
                if let Some(slot) = e.special_effect.take()
                    && let Ok(mut fx) = crate::effect::global_effects().lock()
                {
                    fx.clear_effect(slot);
                }
            }
        }
        // `SpawnSingleBullet` (`BulletManager.cpp:335-338`): bullets spawned
        // while `screenClearTime != 0` are immediately put into despawn unless
        // they carry `moreFlags & 0x1000`.
        let budget = MAX_BULLETS.saturating_sub(self.bullets.len());
        if out.new_bullets.len() > budget {
            out.new_bullets.truncate(budget);
        }
        if self.screen_clear_time != 0 {
            for b in &mut out.new_bullets {
                if b.more_flags & 0x1000 == 0 {
                    enter_bullet_despawn(b, mgr);
                }
            }
        }
        self.insert_spawned_bullets(std::mem::take(&mut out.new_bullets));
        apply_laser_ops(
            &mut self.lasers,
            out.laser_ops,
            player,
            self.screen_clear_time,
        );
        self.insert_items(std::mem::take(&mut out.new_items));

        if boss_removed {
            self.boss_spawned = false;
        }

        self.apply_player_events(player, state, mgr);

        // `EnemyManager::OnUpdate` (`enemy.cpp:1056`): `mgr->frameTimer.Tick()`.
        self.frame_timer_prev = self.frame_timer;
        crate::timer::tick_timer(
            &mut self.frame_timer,
            &mut self.frame_timer_sub,
            self.effective_framerate_multiplier,
        );

        // `EffectManager::OnUpdate` (calc chain priority 11: after
        // `EnemyManager` priority 10, before `BulletManager` priority 12).
        if let Some(anm) = mgr {
            let (cam_pos, cam_look) = crate::stage::global_camera();
            let fx_ctx = crate::effect::EffectCtx {
                cam_pos,
                cam_look,
                player_pos: [
                    player.x - PLAYFIELD_X,
                    player.y - PLAYFIELD_Y,
                    0.0,
                ],
                cherry: state.cherry,
                cherry_max: state.cherry_max,
            };
            if let Ok(mut fx) = crate::effect::global_effects().lock() {
                fx.framerate_multiplier = self.effective_framerate_multiplier;
                fx.on_update(anm, &fx_ctx, &mut self.rng);
            }
        }

        // `ItemManager::OnUpdate` (`ItemManager.cpp:104-486`).
        let header = player.sht_header.as_ref();
        let poc_local_y = header.map_or(128.0, |h| h.poc_y);
        let poc_y = PLAYFIELD_Y + poc_local_y;
        let collect_speed = header.map_or(8.0, |h| h.item_collect_speed);
        let item_collect_radius = header.map_or(20.0, |h| h.item_collect_radius);
        let player_local_y = player.local_xy()[1];
        let is_extra_or_phantasm = matches!(
            state.difficulty,
            crate::gamemanager::Difficulty::Extra | crate::gamemanager::Difficulty::Phantasm
        );
        let player_spawning =
            player.player_state == crate::player::PlayerState::Spawning;
        let item_framerate_mul = self.effective_framerate_multiplier;
        let spellcard_active_items = self.spellcard_active();

        let mut pool = std::mem::take(&mut self.items);
        let mut item_acquired = false;
        let mut idx = 0usize;
        while idx < pool.len() {
            if !pool[idx].active {
                idx += 1;
                continue;
            }
            let mut item = pool[idx].clone();
            if !item.sprite_started {
                if let Some(m) = mgr {
                    item.sprite.tick_with_rng(m, &mut self.rng);
                }
                // `ItemManager::SpawnItem` (`ItemManager.cpp:90-93`):
                // execute the spawn script, then reset sprite color to white.
                item.sprite.color = 0xffff_ffff;
                item.sprite.z_write_disable = true;
                item.sprite_started = true;
            }
            let mut check_collision = false;
            let mut move_random_finished = false;

            if (item.x - (PLAYFIELD_X + item.local_x)).abs() > 1e-3 {
                item.local_x = item.x - PLAYFIELD_X;
            }
            if (item.y - (PLAYFIELD_Y + item.local_y)).abs() > 1e-3 {
                item.local_y = item.y - PLAYFIELD_Y;
            }
            if item.state == ItemState::MoveRandom {
                if (item.target_x - (PLAYFIELD_X + item.local_target_x)).abs() > 1e-3 {
                    item.local_target_x = item.target_x - PLAYFIELD_X;
                }
                if (item.target_y - (PLAYFIELD_Y + item.local_target_y)).abs() > 1e-3 {
                    item.local_target_y = item.target_y - PLAYFIELD_Y;
                }
                if (item.vx - (PLAYFIELD_X + item.local_start_x)).abs() > 1e-3 {
                    item.local_start_x = item.vx - PLAYFIELD_X;
                }
                if (item.vy - (PLAYFIELD_Y + item.local_start_y)).abs() > 1e-3 {
                    item.local_start_y = item.vy - PLAYFIELD_Y;
                }
                if item.timer < 60 {
                    let t = (item.timer as f32 + item.timer_sub) / 60.0;
                    item.local_x = item.local_target_x * t + item.local_start_x * (1.0 - t);
                    item.local_y = item.local_target_y * t + item.local_start_y * (1.0 - t);
                    item.x = PLAYFIELD_X + item.local_x;
                    item.y = PLAYFIELD_Y + item.local_y;
                    check_collision = true;
                } else if item.timer == 60 {
                    item.vx = 0.0;
                    item.vy = 0.0;
                    item.state = ItemState::Default;
                    // `ItemManager.cpp:144-149`: this frame falls straight
                    // through to movement/gravity and does not enter the
                    // auto-collect condition until the next frame.
                    move_random_finished = true;
                }
            }
            if !check_collision {
                // `item.cpp:162-166`: read `power >= 128` and `bombState == 1`
                // live each iteration so a border activation or full-power
                // pickup earlier in the pool immediately pulls later-slot items
                // on the same frame.
                if !move_random_finished {
                    let border_active = player.border_state == BorderState::Active;
                    let at_poc =
                        (state.power >= 128 || is_extra_or_phantasm) && player_local_y < poc_local_y;
                    if item.state == ItemState::AutoCollect || at_poc || border_active {
                        if !player_spawning {
                            let angle = player.angle_from_local([item.local_x, item.local_y]);
                            item.vx = angle.cos() * collect_speed;
                            item.vy = angle.sin() * collect_speed;
                            item.state = ItemState::AutoCollect;
                            if border_active {
                                item.auto_collect = true;
                            }
                        } else {
                            item.vy = -0.5;
                            item.state = ItemState::Default;
                        }
                    } else {
                        item.vx = 0.0;
                        if item.vy < -2.2 {
                            item.vy = -2.2;
                        }
                    }
                }
                item.local_x += item.vx * item_framerate_mul;
                item.local_y += item.vy * item_framerate_mul;
                item.x = PLAYFIELD_X + item.local_x;
                item.y = PLAYFIELD_Y + item.local_y;
                if item.local_y >= PLAYFIELD_H + 16.0 {
                    state.sub_sub_rank(3);
                    pool[idx].active = false;
                    idx += 1;
                    continue;
                }
                if item.vy < 3.0 {
                    item.vy += 0.03 * item_framerate_mul;
                } else {
                    item.vy = 3.0;
                }
            }

            // `Player::CalcItemBoxCollision`: only alive/invulnerable/border
            // states collect; the grab box is ±12 px and the item box is
            // ±itemCollectRadius / 2.
            let collided = player.calc_item_box_collision_local(
                [item.local_x, item.local_y],
                [item_collect_radius, item_collect_radius],
            ) == 1;
            if std::env::var_os("TH07_TRACE_ITEMS").is_some()
                && state.stage == 2
                && (8935..=8955).contains(&state.stage_frame)
                && (item.x - player.x).abs() < 40.0
                && (item.y - player.y).abs() < 40.0
            {
                eprintln!(
                    "  [item] f={} t={} kind={:?} st={:?} pos=({:.4},{:.4}) v=({:.4},{:.4}) p=({:.4},{:.4}) col={} r={} collided={}",
                    state.stage_frame,
                    item.timer,
                    item.kind,
                    item.state,
                    item.x,
                    item.y,
                    item.vx,
                    item.vy,
                    player.x,
                    player.y,
                    item_collect_radius,
                    item_collect_radius,
                    collided
                );
            }
            if collided {
                state.replay_event_flags |= crate::replay::replay_event::ITEM_COLLECTED;
                let item_below_poc = item.y < poc_y;
                let kind = item.kind;
                let in_bomb = player.is_bombing;
                let bomb_in_use = player.is_bomb_in_use();
                match kind {
                    ItemKind::Power => {
                        if state.power >= 128 {
                            state.power_item_count_for_score += 1;
                            state.power_item_count_for_score =
                                state.power_item_count_for_score.min(30);
                            let score = crate::item::full_power_bonus(
                                state.power_item_count_for_score as usize,
                            );
                            state.add_score_tag(score as u64, "power_full");
                            let color = if score >= 12_800 {
                                0xffff_ff00
                            } else {
                                0xffff_ffff
                            };
                            self.push_popup1(item.x, item.y, score, color);
                        } else {
                            let prev_tier = crate::item::power_tier(state.power);
                            state.power_item_count_for_score = 0;
                            state.power = (state.power + 1).min(128);
                            // `AddPower(1)` (`item.cpp:242`).
                            GameState::reroll_checksum_keys_rng(&mut self.rng);
                            if state.power >= 128 {
                                state.power = 128;
                                // `item.cpp:246`: clamp to 128 rerolls again.
                                GameState::reroll_checksum_keys_rng(&mut self.rng);
                                if !spellcard_active_items {
                                    let kind = self.bullet_item_type;
                                    self.cancel_all_bullets_as_into_pool(
                                        kind,
                                        &mut pool,
                                        Some(&mut idx),
                                    );
                                }
                                state.pending_status_popup = Some((0, 1));
                                let fx_ctx = Self::effect_ctx(player.x, player.y, state);
                                despawn_pool_items(&mut pool, idx, &mut self.rng, &fx_ctx, mgr);
                            }
                            state.add_score_tag(10, "power_small");
                            if crate::item::power_tier(state.power) != prev_tier {
                                self.push_popup1(item.x, item.y, -1, 0xffff_c0a0);
                                if let Ok(snd) = global_sound().lock() {
                                    snd.play_sfx(sfx::POWERUP);
                                }
                            } else {
                                self.push_popup1(item.x, item.y, 10, 0xffff_ffff);
                            }
                        }
                        state.add_sub_rank(1);
                    }
                    ItemKind::Point => {
                        // `ItemManager.cpp:276-283`: subrank uses the fixed
                        // 128px playfield line, not the shot's POC y.
                        let subrank_gain = if item.y < PLAYFIELD_Y + 128.0 {
                            10
                        } else {
                            3
                        };
                        state.add_sub_rank(subrank_gain);
                        let pts = crate::item::point_item_score(
                            item.y,
                            poc_y,
                            item.auto_collect,
                            state.cherry,
                            0,
                        );
                        if std::env::var_os("TH07_TRACE_SCORE").is_some() {
                            eprintln!("SCORE\tpoint\t{}\tgraze={}\tcherry={}", pts, state.graze, state.cherry);
                        }
                        let color = if item_below_poc || item.auto_collect {
                            0xffff_ff00
                        } else {
                            0xffff_ffff
                        };
                        self.push_popup1(item.x, item.y, pts, color);
                        if state.collect_point_item_with_score(pts as u64) {
                            // `AddLifeOrBomb()` -> `AddLives(1)` / `AddBombs(1)` (`item.cpp:341`).
                            GameState::reroll_checksum_keys_rng(&mut self.rng);
                            if let Ok(snd) = global_sound().lock() {
                                snd.play_sfx(sfx::EXTEND);
                            }
                        }
                    }
                    ItemKind::BigPower => {
                        if state.power >= 128 {
                            // ZUN reads the uninitialised `itemScore` local
                            // here; gameplay-wise the only stable value seen
                            // on this path is the standard 10-point popup.
                            self.push_popup1(item.x, item.y, 10, 0xffff_ffff);
                        } else {
                            let prev_tier = crate::item::power_tier(state.power);
                            state.power = (state.power + 8).min(128);
                            // `AddPower(8)` (`item.cpp:366`).
                            GameState::reroll_checksum_keys_rng(&mut self.rng);
                            if state.power >= 128 {
                                state.power = 128;
                                // `item.cpp:370`: clamp to 128 rerolls again.
                                GameState::reroll_checksum_keys_rng(&mut self.rng);
                                if !spellcard_active_items {
                                    let kind = self.bullet_item_type;
                                    self.cancel_all_bullets_as_into_pool(
                                        kind,
                                        &mut pool,
                                        Some(&mut idx),
                                    );
                                }
                                state.pending_status_popup = Some((0, 1));
                                let fx_ctx = Self::effect_ctx(player.x, player.y, state);
                                despawn_pool_items(&mut pool, idx, &mut self.rng, &fx_ctx, mgr);
                            }
                            state.add_score_tag(10, "power_big");
                            if crate::item::power_tier(state.power) != prev_tier {
                                self.push_popup1(item.x, item.y, -1, 0xffff_c0a0);
                                if let Ok(snd) = global_sound().lock() {
                                    snd.play_sfx(sfx::POWERUP);
                                }
                            } else {
                                self.push_popup1(item.x, item.y, 10, 0xffff_ffff);
                            }
                        }
                    }
                    ItemKind::Bomb => {
                        if state.bombs < 8 {
                            state.bombs += 1;
                            // `AddBombs(1)` (`item.cpp:398`).
                            GameState::reroll_checksum_keys_rng(&mut self.rng);
                        }
                        state.add_sub_rank(5);
                    }
                    ItemKind::Life => {
                        if state.extend_from_points() {
                            // `AddLifeOrBomb()` (`item.cpp:404`).
                            GameState::reroll_checksum_keys_rng(&mut self.rng);
                            if let Ok(snd) = global_sound().lock() {
                                snd.play_sfx(sfx::EXTEND);
                            }
                        }
                    }
                    ItemKind::FullPower => {
                        if state.power < 128 {
                            if !spellcard_active_items {
                                let kind = self.bullet_item_type;
                                self.cancel_all_bullets_as_into_pool(
                                    kind,
                                    &mut pool,
                                    Some(&mut idx),
                                );
                            }
                            state.pending_status_popup = Some((0, 1));
                            if let Ok(snd) = global_sound().lock() {
                                snd.play_sfx(sfx::POWERUP);
                            }
                            self.push_popup1(item.x, item.y, -1, 0xffff_c0a0);
                            let fx_ctx = Self::effect_ctx(player.x, player.y, state);
                            despawn_pool_items(&mut pool, idx, &mut self.rng, &fx_ctx, mgr);
                        }
                        state.power = 128;
                        // `item.cpp:416`.
                        GameState::reroll_checksum_keys_rng(&mut self.rng);
                        state.add_score_tag(1_000, "full_power");
                        self.push_popup1(item.x, item.y, 1_000, 0xffff_ffff);
                    }
                    ItemKind::PointBullet => {
                        let score = if in_bomb {
                            100
                        } else {
                            ((state.graze / 40) * 10 + 300).max(10)
                        };
                        self.push_popup2(item.x, item.y, score, 0xffff_ffff);
                        state.add_score_tag(score as u64, "point_bullet");
                        if !bomb_in_use {
                            if state.add_cherry_plus(20) {
                                player.try_activate_border_with_rng(
                                    state,
                                    msg_wait,
                                    mgr,
                                    &mut self.rng,
                                );
                            }
                        } else if item.slot.is_multiple_of(2) {
                            if state.add_cherry_plus(10) {
                                player.try_activate_border_with_rng(
                                    state,
                                    msg_wait,
                                    mgr,
                                    &mut self.rng,
                                );
                            }
                        } else {
                            state.add_cherry(10);
                        }
                    }
                    ItemKind::CherrySmall => {
                        if state.add_cherry_plus(30) {
                            player.try_activate_border_with_rng(
                                state,
                                msg_wait,
                                mgr,
                                &mut self.rng,
                            );
                        }
                        state.add_cherry(70);
                    }
                    ItemKind::Cherry => {
                        let at_max = state.cherry >= state.cherry_max;
                        if at_max {
                            let pts = crate::item::cherry_item_score(
                                item.y,
                                poc_y,
                                item.auto_collect,
                            );
                            let color = if item_below_poc || item.auto_collect {
                                0xffff_ff00
                            } else {
                                0xffff_ffff
                            };
                            self.push_popup1(item.x, item.y, pts, color);
                            state.add_score_tag(pts as u64, "cherry");
                        }
                        let bonus = 1_000 + state.spell_cards_captured * 100;
                        if !at_max {
                            self.push_popup1(item.x, item.y, bonus, 0xffff_4040);
                        }
                        if state.add_cherry_plus(bonus) {
                            player.try_activate_border_with_rng(
                                state,
                                msg_wait,
                                mgr,
                                &mut self.rng,
                            );
                        }
                    }
                    ItemKind::Star => {
                        let at_max = state.cherry >= state.cherry_max;
                        let score = ((state.graze / 40) * 10 + 300).max(10);
                        if at_max {
                            self.push_popup1(item.x, item.y, score, 0xffff_ffff);
                        }
                        state.add_score_tag(score as u64, "star");
                        if !at_max {
                            self.push_popup1(item.x, item.y, 100, 0xffff_4040);
                        }
                        if state.add_cherry_plus(100) {
                            player.try_activate_border_with_rng(
                                state,
                                msg_wait,
                                mgr,
                                &mut self.rng,
                            );
                        }
                    }
                }
                pool[idx].active = false;
                item_acquired = true;
                item.active = false;
                idx += 1;
                continue;
            }
            crate::timer::tick_timer(&mut item.timer, &mut item.timer_sub, item_framerate_mul);
            // `ItemManager.cpp:468-471`: `if (item->sprite.currentInstruction)
            // ExecuteScript(&item->sprite);`
            if !item.sprite.finished
                && let Some(m) = mgr
            {
                item.sprite.tick_with_rng(m, &mut self.rng);
            }
            pool[idx] = item;
            idx += 1;
        }
        pool.retain(|i| i.active);
        self.items = pool;

        if item_acquired
            && let Ok(snd) = global_sound().lock() {
                snd.play_sfx(sfx::ITEM_GET);
            }


        // Update bullets, lasers, graze, and player hit detection
        let bullet_framerate_mul = self.effective_framerate_multiplier;
        self.prev_bullet_count = self.bullets.iter().filter(|b| b.active).count();
        {
            let Self {
                bullets,
                bullet_slot_oob_frames,
                items,
                item_cursor,
                rng,
                ecl_globals,
                ..
            } = self;
            // `BulletManager::OnUpdate` (`bullet.cpp:803, 966-972`): visits
            // pool slot 0 first, then walks backwards from slot 1023 down to 1.
            // Because `bullets` is kept sorted by ascending `slot`, slot 0 (if
            // present) is at index 0 and slots 1..1024 are visited in reverse
            // index order. This ensures a mid-frame `BreakBorder` / cancel
            // circle spawned by a newer bullet cancels older bullets on the
            // same frame.
            let has_slot_zero = bullets.first().is_some_and(|b| b.slot == 0);
            let bullet_count = bullets.len();
            let walk_start = usize::from(has_slot_zero);
            for step in 0..bullet_count {
                let idx = if step == 0 && has_slot_zero {
                    0
                } else {
                    bullet_count - 1 - (step - walk_start)
                };
                let b = &mut bullets[idx];
                if !b.active {
                    continue;
                }
                // Spawning animation states (`flags & 2 / 4 / 8`): move at
                // fractional speed while the spawn effect plays, then fall
                // through to the normal update on the completion frame, as in
                // `BulletManager::OnUpdate`.
                let mut spawn_done = true;
                if (b.x - (PLAYFIELD_X + b.local_x)).abs() > 1e-3 {
                    b.local_x = b.x - PLAYFIELD_X;
                }
                if (b.y - (PLAYFIELD_Y + b.local_y)).abs() > 1e-3 {
                    b.local_y = b.y - PLAYFIELD_Y;
                }
                match b.spawn_state {
                    BulletSpawnState::SpawningFast
                    | BulletSpawnState::SpawningNormal
                    | BulletSpawnState::SpawningSlow => {
                        let divisor = match b.spawn_state {
                            BulletSpawnState::SpawningFast => 2.0,
                            BulletSpawnState::SpawningNormal => 2.5,
                            BulletSpawnState::SpawningSlow => 3.0,
                            _ => 2.0,
                        };
                        crate::timer::sub_timer_one(
                            &mut b.timer2,
                            &mut b.timer2_sub,
                            bullet_framerate_mul,
                        );
                        b.local_x += b.vx / divisor;
                        b.local_y += b.vy / divisor;
                        b.x = PLAYFIELD_X + b.local_x;
                        b.y = PLAYFIELD_Y + b.local_y;
                        crate::timer::tick_timer(
                            &mut b.spawn_timer,
                            &mut b.spawn_timer_sub,
                            bullet_framerate_mul,
                        );
                        let finished = if let Some(vm) = b.spawn_vm.as_mut() {
                            let has_script = mgr.is_some_and(|m| {
                                m.get(&vm.anm_key)
                                    .is_some_and(|anm| anm.scripts.contains_key(&vm.script_id))
                            });
                            if let Some(mgr) = mgr {
                                vm.tick_with_rng(mgr, rng);
                            }
                            if has_script {
                                vm.finished
                            } else {
                                b.spawn_timer
                                    >= bullet_spawn_duration(b.bullet_type, b.spawn_state)
                            }
                        } else {
                            b.spawn_timer
                                >= bullet_spawn_duration(b.bullet_type, b.spawn_state)
                        };
                        if finished {
                            b.spawn_state = BulletSpawnState::Normal;
                            b.spawn_timer = 0;
                            b.spawn_timer_sub = 0.0;
                            b.spawn_vm = None;
                        } else {
                            spawn_done = false;
                        }
                    }
                    BulletSpawnState::Despawn => {
                        b.local_x += b.vx / 2.0;
                        b.local_y += b.vy / 2.0;
                        b.x = PLAYFIELD_X + b.local_x;
                        b.y = PLAYFIELD_Y + b.local_y;
                        crate::timer::tick_timer(
                            &mut b.spawn_timer,
                            &mut b.spawn_timer_sub,
                            bullet_framerate_mul,
                        );
                        let finished = if let Some(vm) = b.despawn_vm.as_mut() {
                            let has_script = mgr.is_some_and(|m| {
                                m.get(&vm.anm_key)
                                    .is_some_and(|anm| anm.scripts.contains_key(&vm.script_id))
                            });
                            if let Some(mgr) = mgr {
                                vm.tick_with_rng(mgr, rng);
                            }
                            if has_script {
                                vm.finished
                            } else {
                                b.spawn_timer >= bullet_despawn_duration(b.bullet_type)
                            }
                        } else {
                            b.spawn_timer >= bullet_despawn_duration(b.bullet_type)
                        };
                        if finished {
                            b.active = false;
                            continue;
                        }
                        crate::timer::tick_timer(
                            &mut b.timer2,
                            &mut b.timer2_sub,
                            bullet_framerate_mul,
                        );
                        continue;
                    }
                    BulletSpawnState::Normal => {}
                }
                if !spawn_done {
                    // C++ (`bullet.cpp:948-965`) decrements `grazeDelayTimer`
                    // in the spawning case (`b.timer2 -= 1` above) and
                    // increments it at loop end (net 0).
                    crate::timer::tick_timer(
                        &mut b.timer2,
                        &mut b.timer2_sub,
                        bullet_framerate_mul,
                    );
                    continue;
                }
                // Per-bullet commands (`ECL_INIT_BULLET_CMD`): activate the next
                // pending command, then run whichever handlers are active.
                run_bullet_commands(b, bullet_framerate_mul);
                let [plx, ply] = player.local_xy();
                update_bullet_commands_local(
                    b,
                    plx,
                    ply,
                    bullet_framerate_mul,
                    mgr,
                );
                if b.spawn_delay != 0 {
                    b.spawn_delay -= 1;
                }
                b.local_x += b.vx;
                b.local_y += b.vy;
                b.x = PLAYFIELD_X + b.local_x;
                b.y = PLAYFIELD_Y + b.local_y;
                // C++ (`BulletManager.cpp:996-1025`) only gates the bounds
                // check on `spawnDelay`; graze/killbox still run while the
                // delay is active.
                if b.spawn_delay == 0 {
                    // `GameManager::IsInBounds` (`GameManager.cpp:40-63`) uses
                    // the active bullet sprite's width/height in playfield-local
                    // coordinates. Normal bullets die as soon as they leave the
                    // bounds; bullets with active command bits (`exFlags & 0xdc0`)
                    // survive up to 128 OOB frames, and still run collisions while
                    // outside.
                    let (bw, bh) = mgr
                        .and_then(|m| m.get_entry_sprite("etama.anm", b.anm_entry, b.sprite_id))
                        .map_or((16.0, bullet_type_layout(b.bullet_type).2), |sp| {
                            (sp.width, sp.height)
                        });
                    let lx = b.local_x;
                    let ly = b.local_y;
                    let in_bounds = !(bw / 2.0 + lx < 0.0
                        || lx - bw / 2.0 > PLAYFIELD_W
                        || bh / 2.0 + ly < 0.0
                        || ly - bh / 2.0 > PLAYFIELD_H);
                    let slot_idx = b.slot as usize;
                    if !in_bounds {
                        if b.ex_flags & 0xdc0 != 0 {
                            b.out_of_bounds_time += 1;
                            if slot_idx < MAX_BULLETS {
                                bullet_slot_oob_frames[slot_idx] = b.out_of_bounds_time;
                            }
                            if b.out_of_bounds_time >= 128 {
                                b.active = false;
                                continue;
                            }
                        } else if b.out_of_bounds_time == 0 {
                            b.active = false;
                            continue;
                        } else {
                            b.out_of_bounds_time -= 1;
                            if slot_idx < MAX_BULLETS {
                                bullet_slot_oob_frames[slot_idx] = b.out_of_bounds_time;
                            }
                        }
                    } else {
                        b.out_of_bounds_time = 0;
                        if slot_idx < MAX_BULLETS {
                            bullet_slot_oob_frames[slot_idx] = 0;
                        }
                    }
                }
                // `grazeSize` is the full box size (`4x4`, `6x6`, ...), not a
                // radius: `Player::CheckGraze` / `CalcKillboxCollision` halve it.
                let bullet_size = [b.radius, b.radius];
                let mut run_killbox = true;
                let mut remove = false;
                let mut spawn_item = false;
                if !b.grazed && b.timer2 >= 16 {
                    let res = player.check_graze_local([b.local_x, b.local_y], bullet_size);
                    if res == 1 {
                        b.grazed = true;
                        if std::env::var_os("TH07_TRACE_GRAZE").is_some() {
                            eprintln!("[graze-bullet S{} sf={}]", state.stage, state.stage_frame);
                        }
                        Self::score_graze(player, state, mgr, ecl_globals, [b.x, b.y], rng);
                    } else if res == 2 {
                        if b.more_flags & 0x1000 == 0 {
                            remove = true;
                            spawn_item = true;
                        }
                        run_killbox = false;
                    } else {
                        run_killbox = false;
                    }
                }
                if run_killbox && !remove {
                    let res = player.calc_killbox_collision_local_with_mgr(
                        state,
                        rng,
                        mgr,
                        [b.local_x, b.local_y],
                        bullet_size,
                    );
                    if player.pending_spellcard_fail {
                        player.pending_spellcard_fail = false;
                        if let Ok(mut g) = ecl_globals.lock() {
                            g.spellcard_capture_score = 0;
                            g.spellcard_capturing = false;
                        }
                    }
                    if res == 1 && std::env::var_os("TH07_TRACE_REPLAY").is_some() {
                        eprintln!(
                            "[bullet-hit] type={} color={} pos=({:.2},{:.2}) vel=({:.3},{:.3}) angle={:.3} speed={:.3} radius={:.2} timer2={} flags={:#x} more={:#x} spawn={:?} delay={}",
                            b.bullet_type,
                            b.color,
                            b.x,
                            b.y,
                            b.vx,
                            b.vy,
                            b.angle,
                            b.speed,
                            b.radius,
                            b.timer2,
                            b.ex_flags,
                            b.more_flags,
                            b.spawn_state,
                            b.spawn_delay
                        );
                    }
                    if res != 0 && (res != 2 || b.more_flags & 0x1000 == 0) {
                        remove = true;
                        if res == 2 {
                            spawn_item = true;
                        }
                    }
                }
                if remove {
                    if spawn_item {
                        let kind = ItemKind::from_id(player.item_type);
                        alloc_item_slot(
                            items,
                            item_cursor,
                            Self::make_auto_item_local(kind, b.local_x, b.local_y),
                        );
                    }
                    enter_bullet_despawn(b, mgr);
                }
                crate::timer::tick_timer(
                    &mut b.timer2,
                    &mut b.timer2_sub,
                    bullet_framerate_mul,
                );
            }
        }
        self.bullets.retain(|b| b.active);

        {
            let laser_framerate_mul = self.effective_framerate_multiplier;
            let Self {
                lasers,
                rng,
                ecl_globals,
                ..
            } = self;
            for l in lasers.iter_mut() {
                if !l.active {
                    continue;
                }
                // `Laser::OnUpdate`: the beam's far end advances by
                // `effectiveFramerateMultiplier * speed`, and `startLength`
                // keeps a maximum length by pushing the near end.
                l.end_offset += l.speed * laser_framerate_mul;
                if l.start_length > 0.0 && l.start_length < l.end_offset - l.start_offset {
                    l.start_offset = l.end_offset - l.start_length;
                }
                if l.start_offset < 0.0 {
                    l.start_offset = 0.0;
                }
                let length = l.end_offset - l.start_offset;
                let laser_center = [l.start_offset + length / 2.0 + l.x, l.y];
                let hitbox_y = l.width / 2.0;
                let mut hitbox_x = length;

                // The original `switch` falls through: a state that finishes
                // this frame also runs the next state's hitbox check.
                if l.state == LaserState::Spawning {
                    let width = l.effective_width();
                    if l.flags & 1 == 0 {
                        l.target_width = width;
                        hitbox_x = width / 2.0;
                    }
                    if l.timer >= l.hitbox_start_time {
                        let can_graze = l.timer % 12 == 0;
                        let res = player.calc_laser_hitbox_with_mgr(
                            state,
                            rng,
                            mgr,
                            laser_center,
                            [hitbox_x, hitbox_y],
                            [l.x, l.y],
                            l.angle,
                            can_graze,
                        );
                        if player.pending_spellcard_fail {
                            player.pending_spellcard_fail = false;
                            if let Ok(mut g) = ecl_globals.lock() {
                                g.spellcard_capture_score = 0;
                                g.spellcard_capturing = false;
                            }
                        }
                        if res == 2 {
                            Self::score_graze(
                                player,
                                state,
                                mgr,
                                ecl_globals,
                                [player.x, player.y],
                                rng,
                            );
                        }
                    }
                    if l.timer < l.start_time {
                        crate::timer::tick_timer(
                            &mut l.timer,
                            &mut l.timer_sub,
                            laser_framerate_mul,
                        );
                        if l.start_offset >= 640.0 {
                            l.active = false;
                        }
                        continue;
                    }
                    l.timer = 0;
                    l.timer_sub = 0.0;
                    l.state = LaserState::Active;
                    l.target_width = l.width;
                }
                if l.state == LaserState::Active {
                    let can_graze = l.timer % 12 == 0;
                    let res = player.calc_laser_hitbox_with_mgr(
                        state,
                        rng,
                        mgr,
                        laser_center,
                        [hitbox_x, hitbox_y],
                        [l.x, l.y],
                        l.angle,
                        can_graze,
                    );
                    if player.pending_spellcard_fail {
                        player.pending_spellcard_fail = false;
                        if let Ok(mut g) = ecl_globals.lock() {
                            g.spellcard_capture_score = 0;
                            g.spellcard_capturing = false;
                        }
                    }
                    if res == 2 {
                        Self::score_graze(
                            player,
                            state,
                            mgr,
                            ecl_globals,
                            [player.x, player.y],
                            rng,
                        );
                    }
                    if l.timer < l.duration {
                        crate::timer::tick_timer(
                            &mut l.timer,
                            &mut l.timer_sub,
                            laser_framerate_mul,
                        );
                        if l.start_offset >= 640.0 {
                            l.active = false;
                        }
                        continue;
                    }
                    l.timer = 0;
                    l.timer_sub = 0.0;
                    l.state = LaserState::Despawning;
                    if l.end_time == 0 {
                        l.active = false;
                        continue;
                    }
                }
                if l.state == LaserState::Despawning {
                    if l.flags & 1 == 0 && l.end_time > 0 {
                        let width = l.effective_width();
                        hitbox_x = width / 2.0;
                    }
                    if l.timer < l.hitbox_end_time {
                        let can_graze = l.timer % 12 == 0;
                        let res = player.calc_laser_hitbox_with_mgr(
                            state,
                            rng,
                            mgr,
                            laser_center,
                            [hitbox_x, hitbox_y],
                            [l.x, l.y],
                            l.angle,
                            can_graze,
                        );
                        if player.pending_spellcard_fail {
                            player.pending_spellcard_fail = false;
                            if let Ok(mut g) = ecl_globals.lock() {
                                g.spellcard_capture_score = 0;
                                g.spellcard_capturing = false;
                            }
                        }
                        if res == 2 {
                            Self::score_graze(
                                player,
                                state,
                                mgr,
                                ecl_globals,
                                [player.x, player.y],
                                rng,
                            );
                        }
                    }
                    if l.timer < l.end_time {
                        crate::timer::tick_timer(
                            &mut l.timer,
                            &mut l.timer_sub,
                            laser_framerate_mul,
                        );
                        if l.start_offset >= 640.0 {
                            l.active = false;
                        }
                        continue;
                    }
                    l.active = false;
                    continue;
                }
            }
        }
        let dead_laser_ids: Vec<u32> = self
            .lasers
            .iter()
            .filter(|l| !l.active && l.id != 0)
            .map(|l| l.id)
            .collect();
        if !dead_laser_ids.is_empty() {
            for l in &mut self.lasers {
                if !l.active {
                    l.id = 0;
                }
            }
            for e in &mut self.enemies {
                for id in &mut e.laser_ids {
                    if *id != 0 && dead_laser_ids.contains(id) {
                        *id = 0;
                    }
                }
            }
        }
        if self.screen_clear_time != 0 {
            self.screen_clear_time -= 1;
        }
        self.apply_player_events(player, state, mgr);
        // `ScreenEffect::OnUpdate*` runs at calc-chain priority `0x0f`,
        // after `EnemyManager` (`10`), `EffectManager` (`11`), and
        // `BulletManager` / `ItemManager` (`12`) (`screeneffect.cpp:344`).
        self.update_screen_effects(state.stage_frame);

        if !self.stage_cleared && !msg_wait && self.pending_msg.is_none() {
            let timeline_done = self.ecl.as_ref().is_some_and(|ecl| {
                !ecl.timelines.is_empty()
                    && ecl.timelines.iter().any(|tl| !tl.is_empty())
                    && ecl.timelines.iter().enumerate().all(|(ti, tl)| {
                        self.timeline_indices.get(ti).copied().unwrap_or(0) >= tl.len()
                    })
            });
            if timeline_done && !self.enemies.iter().any(|e| e.active) {
                self.cancel_all_bullets(state);
                self.stage_cleared = true;
                self.clear_timer = 150;
            }
        }

        if self.stage_cleared && self.clear_timer > 0 {
            self.clear_timer -= 1;
        }
        // Items spawned after `ItemManager::OnUpdate` (bullet clear, etc.)
        // execute their spawn script immediately, matching SpawnItem.
        if let Some(m) = mgr {
            for item in &mut self.items {
                if item.active && !item.sprite_started {
                    item.sprite.tick_with_rng(m, &mut self.rng);
                    item.sprite.color = 0xffff_ffff;
                    item.sprite.z_write_disable = true;
                    item.sprite_started = true;
                }
            }
        }
        drop(anm_guard);
        if player.pending_game_over {
            player.pending_game_over = false;
            return true;
        }
        false
    }

    #[must_use]
    pub fn active_boss(&self) -> Option<&Enemy> {
        self.enemies.iter().find(|e| e.active && e.is_boss)
    }

    /// `g_EnemyManager.spellcardInfo.isActive`.
    #[must_use]
    pub fn spellcard_active(&self) -> bool {
        self.ecl_globals
            .lock()
            .is_ok_and(|g| g.spellcard_active)
    }

    pub fn draw(&mut self) {
        let anm_guard = global_anm().lock().ok();
        let item_entry_base = anm_guard
            .as_ref()
            .and_then(|anm| anm.entry_sprite_offset("etama.anm", 1))
            .unwrap_or(0xa8);

        for item in &mut self.items {
            if !item.active {
                continue;
            }
            let local_y = item.y - PLAYFIELD_Y;
            let draw_y = if local_y < -8.0 {
                // `ItemManager::OnDraw` (`ItemManager.cpp:574-604`): above the
                // playfield clamp at local y=8, swap to the off-edge sprite
                // array and fade alpha down to 64.
                if item.is_onscreen {
                    item.sprite.active_sprite_id =
                        item_entry_base + 14 + item.kind.id();
                    item.is_onscreen = false;
                    item.sprite.z_write_disable = true;
                }
                let alpha =
                    (255.0 - (8.0 - local_y) * 255.0 / 128.0).max(64.0) as u32;
                item.sprite.color = (item.sprite.color & 0x00ff_ffff) | (alpha << 24);
                PLAYFIELD_Y + 8.0
            } else {
                if !item.is_onscreen {
                    item.sprite.active_sprite_id =
                        item_entry_base + 4 + item.kind.id();
                    item.is_onscreen = true;
                    item.sprite.color = 0xffff_ffff;
                    item.sprite.z_write_disable = true;
                }
                item.y
            };
            let _ = anm_guard
                .as_ref()
                .is_some_and(|anm| anm.draw_vm_screen_at(&item.sprite, item.x, draw_y));
        }

        for e in &self.enemies {
            // `EnemyManager::OnUpdate` (`enemy.cpp:1046-1050`) only adds an
            // enemy to the draw list when it is active and not hidden.
            if !e.in_draw_list() {
                continue;
            }
            let sp_id = if e.vm.active_sprite_id >= 0 {
                e.vm.active_sprite_id
            } else if e.is_boss {
                32
            } else {
                0
            };
            // `trailFlags & 16` hides the head sprite; the trail remains.
            if e.trail_flags & 16 == 0 && !e.invisible_on_bomb && e.vm.visible {
                let (x, y, rot, scale, color) = enemy_primary_draw_state(e);
                let _ = anm_guard.as_ref().is_some_and(|anm| {
                    anm.draw_vm_screen_transformed(&e.vm, x, y, rot, scale, color)
                });
            }

            if e.trail_flags != 0 && e.trail_count > 1 {
                let step = e.trail_node_step.max(1) as usize;
                let limit = (e.trail_count.max(0) as usize).min(e.enemy_history.len());
                if e.trail_flags & 8 == 0 {
                    // `EnemyManager.cpp:1226-1254`: repeated primaryVm sprites
                    // at each history node, starting at trailNodeStep.
                    if let Some(anm) = anm_guard.as_ref() {
                        let mut j = step;
                        while j < limit {
                            let p = e.enemy_history[j].pos;
                            if p[0] >= -990.0 {
                                let rot = if e.rotate_sprite {
                                    e.enemy_history[j].angle
                                } else {
                                    e.vm.rotation[2]
                                };
                                let (scale, color) = enemy_trail_ghost_transform(e, j, limit);
                                let _ = anm.draw_vm_screen_transformed(
                                    &e.vm,
                                    p[0] + PLAYFIELD_X + e.vm.offset[0],
                                    p[1] + PLAYFIELD_Y + e.vm.offset[1],
                                    rot,
                                    scale,
                                    color,
                                );
                            }
                            j += step;
                        }
                    }
                } else if let Some(anm) = anm_guard.as_ref() {
                    // `EnemyManager.cpp:1255-1344`: continuous triangle-strip
                    // ribbon mesh from enemy_history.
                    let base_hw = anm
                        .get_sprite(&self.enm_anm, sp_id)
                        .map_or(12.0, |sp| sp.width * 0.5 * e.vm.scale[0].abs());
                    let mut nodes: Vec<(usize, [f32; 2])> = Vec::new();
                    let mut j = 0usize;
                    while j < limit {
                        let p = e.enemy_history[j].pos;
                        if p[0] <= -990.0 {
                            break;
                        }
                        nodes.push((j, [p[0] + PLAYFIELD_X, p[1] + PLAYFIELD_Y]));
                        j += step;
                    }
                    let segs = nodes.len().saturating_sub(1);
                    if segs > 0 {
                        let taper = (e.trail_flags & 2) != 0;
                        let fade = (e.trail_flags & 4) != 0;
                        let mut prev_left = [0.0f32; 2];
                        let mut prev_right = [0.0f32; 2];
                        for s in 0..segs {
                            let (n0, a) = nodes[s];
                            let (_, b) = nodes[s + 1];
                            let dx = b[0] - a[0];
                            let dy = b[1] - a[1];
                            let len = (dx * dx + dy * dy).sqrt().max(1e-4);
                            let nx = -dy / len;
                            let ny = dx / len;
                            let f0 = n0 as f32 / limit.max(1) as f32;
                            let f1 = nodes[s + 1].0 as f32 / limit.max(1) as f32;
                            let hw0 = if taper { base_hw * (1.0 - f0) } else { base_hw };
                            let hw1 = if taper { base_hw * (1.0 - f1) } else { base_hw };
                            let (l0, r0) = if s == 0 {
                                (
                                    [a[0] - nx * hw0, a[1] - ny * hw0],
                                    [a[0] + nx * hw0, a[1] + ny * hw0],
                                )
                            } else {
                                (prev_left, prev_right)
                            };
                            let l1 = [b[0] - nx * hw1, b[1] - ny * hw1];
                            let r1 = [b[0] + nx * hw1, b[1] + ny * hw1];
                            let color = enemy_trail_ribbon_color(e.vm.color, fade, n0, limit);
                            let _ = anm.draw_sprite_ribbon_quad(
                                &self.enm_anm,
                                sp_id,
                                [l0, r0, l1, r1],
                                f0,
                                f1,
                                color,
                                false,
                            );
                            prev_left = l1;
                            prev_right = r1;
                        }
                    }
                }
            }

            // `ECL_SET_SUB_ANM` VMs: autoRotate mirrors `+enemy.angle` for
            // slot 0 and `-enemy.angle` for slot 1; otherwise keep VM angle.
            for (slot, vm) in e.sub_vms.iter().enumerate() {
                let Some(vm) = vm else { continue };
                if vm.active_sprite_id < 0 || !vm.visible {
                    continue;
                }
                let (x, y, rot, scale, color) = enemy_sub_vm_draw_state(e, slot, vm);
                let _ = anm_guard.as_ref().is_some_and(|anm| {
                    anm.draw_vm_screen_transformed(vm, x, y, rot, scale, color)
                });
            }
        }

        // `BulletManager::OnDraw` (`BulletManager.cpp:1307-1345`): laser beam
        // VM0 from etama script 10..13 and additive orb cap VM1.
        for l in &self.lasers {
            if !l.active {
                continue;
            }
            let len = l.length();
            let (sine, cosine) = l.angle.sin_cos();
            let mid = (l.end_offset - l.start_offset) / 2.0 + l.start_offset;
            let beam_x = cosine * mid + l.x;
            let beam_y = sine * mid + l.y;
            let beam_rot =
                crate::core::zun_math::reduce_angle(std::f32::consts::FRAC_PI_2 + l.angle);
            let (base_sprite, additive) = laser_beam_sprite(l.sprite);
            let beam_sprite_id = base_sprite + l.sprite_offset;
            let width = l.effective_width();
            let beam_color = if l.flags & 1 != 0
                && matches!(l.state, LaserState::Spawning | LaserState::Despawning)
            {
                let alpha = (l.timer as f32 * 255.0 / l.start_time.max(1) as f32)
                    .clamp(0.0, 255.0) as u32;
                alpha << 24
            } else {
                0xffff_ffff
            };
            let beam_size = anm_guard.as_ref().and_then(|anm| {
                anm.get_entry_sprite("etama.anm", 0, beam_sprite_id)
                    .map(|sp| (sp.width.max(1.0), sp.height.max(1.0)))
            });
            let _ = anm_guard.as_ref().is_some_and(|anm| {
                let (sw, sh) = beam_size.unwrap_or((16.0, 16.0));
                anm.draw_entry_sprite(
                    "etama.anm",
                    0,
                    beam_sprite_id,
                    beam_x,
                    beam_y,
                    width / sw,
                    len / sh,
                    beam_rot,
                    beam_color,
                    additive,
                )
            });
            if (l.start_offset < 16.0 || l.speed == 0.0)
                && (l.hide_warning == 0 || l.state != LaserState::Spawning)
            {
                let orb_offset = BULLET_SPRITE_OFFSET_16PX
                    [l.sprite_offset.rem_euclid(16) as usize];
                let orb_sprite = 146 + orb_offset;
                let px = cosine * l.start_offset + l.x;
                let py = sine * l.start_offset + l.y;
                let mut scale =
                    l.width / 10.0 * ((16.0 - l.start_offset) / 16.0);
                if scale <= 0.0 {
                    scale = l.width / 10.0;
                }
                let orb_color = (beam_color & 0x00ff_ffff) | 0xff00_0000;
                let _ = anm_guard.as_ref().is_some_and(|anm| {
                    anm.draw_entry_sprite(
                        "etama.anm",
                        0,
                        orb_sprite,
                        px,
                        py,
                        scale,
                        scale,
                        0.0,
                        orb_color,
                        true,
                    )
                });
            }
        }

        for b in &self.bullets {
            match b.spawn_state {
                BulletSpawnState::Normal => {
                    // `Bullet::Draw`: normal bullet VM supplies autoRotate,
                    // additive blend and scale; RGB is forced white while
                    // preserving the VM alpha.
                    let rot = if b.vm.auto_rotate != 0 {
                        crate::core::zun_math::reduce_angle(
                            std::f32::consts::FRAC_PI_2 + b.angle,
                        )
                    } else {
                        b.vm.rotation[2]
                    };
                    let scale = b.vm.scale;
                    let color = (b.vm.color & 0xff00_0000) | 0x00ff_ffff;
                    let _ = anm_guard.as_ref().is_some_and(|anm| {
                        anm.draw_entry_sprite(
                            "etama.anm",
                            b.anm_entry,
                            b.sprite_id,
                            b.x,
                            b.y,
                            scale[0],
                            scale[1],
                            rot,
                            color,
                            b.vm.additive,
                        )
                    });
                }
                BulletSpawnState::SpawningFast
                | BulletSpawnState::SpawningNormal
                | BulletSpawnState::SpawningSlow
                | BulletSpawnState::Despawn => {
                    let vm = if b.spawn_state == BulletSpawnState::Despawn {
                        b.despawn_vm.as_ref()
                    } else {
                        b.spawn_vm.as_ref()
                    };
                    let Some(vm) = vm else { continue };
                    let color = (vm.color & 0xff00_0000) | 0x00ff_ffff;
                    let _ = anm_guard.as_ref().is_some_and(|anm| {
                        anm.draw_vm_screen_transformed(
                            vm,
                            b.x,
                            b.y,
                            vm.rotation[2],
                            vm.scale,
                            color,
                        )
                    });
                }
            }
        }

        // Playfield pulse overlays (`ScreenEffect::OnDrawPlayAreaPulseColor`).
        for p in &self.screen_pulses {
            p.draw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enemyscript::EclInstr;
    use crate::gamemanager::{Difficulty, ShotType};
    use crate::player::{PlayerBullet, PlayerState};
    use std::sync::mpsc;
    use std::time::Duration;

    /// Builds a synthetic `EclInstr` whose 32-bit little-endian `args` are `args`.
    fn ins(id: i16, time: u32, byte_offset: usize, args: &[i32]) -> EclInstr {
        let mut bytes = Vec::with_capacity(args.len() * 4);
        for a in args {
            bytes.extend_from_slice(&a.to_le_bytes());
        }
        EclInstr {
            byte_offset,
            time,
            id,
            size: 12,
            difficulty_mask: 0xff,
            param_mask: 0,
            args: bytes,
        }
    }

    fn world_with_sub(sub: Vec<EclInstr>) -> CombatWorld {
        let mut world = CombatWorld::new(1);
        world.enemies.clear();
        world.ecl = Some(EclFile {
            sub_count: 1,
            timeline_count: 0,
            timelines: Vec::new(),
            subs: vec![sub],
        });
        world
    }

    /// Builds a synthetic world whose ECL has one sub per entry of `subs`.
    fn world_with_subs(subs: Vec<Vec<EclInstr>>) -> CombatWorld {
        let mut world = CombatWorld::new(1);
        world.enemies.clear();
        world.ecl = Some(EclFile {
            sub_count: subs.len(),
            timeline_count: 0,
            timelines: Vec::new(),
            subs,
        });
        world
    }

    fn enemy_running(sub_id: usize) -> Enemy {
        let mut e = CombatWorld::make_enemy("stg1enm.anm", None, 1, 192.0, 100.0, 100, 0, 1000);
        e.sub_id = Some(sub_id);
        e
    }

    #[test]
    fn hidden_and_inactive_enemies_are_excluded_from_draw_list() {
        // `enemy.cpp:1046`: the draw list only receives active, non-hidden
        // enemies, so opcode 132 hidden controllers stay invisible.
        let mut e = enemy_running(0);
        assert!(e.in_draw_list());
        e.hidden = true;
        assert!(!e.in_draw_list());
        e.hidden = false;
        e.active = false;
        assert!(!e.in_draw_list());
    }

    fn step_enemy(e: &mut Enemy, world: &CombatWorld) {
        step_enemy_at(e, world, 0.0, 0.0);
    }

    fn step_enemy_at(e: &mut Enemy, world: &CombatWorld, px: f32, py: f32) {
        let ecl = world.ecl.as_ref().expect("synthetic ecl");
        let mut state = GameState::default();
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();
        CombatWorld::run_enemy_ecl(
            e,
            ecl,
            "stg1enm.anm",
            None,
            px,
            py,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            false,
            1.0,
            0.49,
        );
        if !CombatWorld::check_life_callback(e) && e.timer_cb_threshold >= 0 {
            CombatWorld::check_timer_callback(e, &mut state, &mut out);
        }
    }

    #[test]
    fn laser_beam_script_sprite_and_blend_mapping_matches_etama() {
        assert_eq!(laser_beam_sprite(0), (152, true));
        assert_eq!(laser_beam_sprite(1), (48, true));
        assert_eq!(laser_beam_sprite(2), (152, false));
        assert_eq!(laser_beam_sprite(3), (48, false));
        assert_eq!(BULLET_SPRITE_OFFSET_16PX[0], 0);
        assert_eq!(BULLET_SPRITE_OFFSET_16PX[5], 2);
        assert_eq!(BULLET_SPRITE_OFFSET_16PX[12], 4);
        assert_eq!(BULLET_SPRITE_OFFSET_16PX[15], 0);
    }

    #[test]
    fn laser_segment_distance_check() {
        let d_on = point_to_segment_dist_sq(50.0, 10.0, 0.0, 10.0, 100.0, 10.0);
        assert!(d_on < 0.001);
        let d_off = point_to_segment_dist_sq(50.0, 20.0, 0.0, 10.0, 100.0, 10.0);
        assert!((d_off - 100.0).abs() < 0.01);
    }

    #[test]
    fn inc_and_dec_operate_on_the_named_variable() {
        // ECL_SET_INT var1 = 5, then INC INC DEC, mirroring
        // `*GET_INT_PTR(enemy, 0) += 1` in `EclManager.cpp`.
        let world = world_with_sub(vec![
            ins(4, 0, 0, &[10000, 5]),
            ins(17, 0, 12, &[10000]),
            ins(17, 0, 24, &[10000]),
            ins(18, 0, 36, &[10000]),
        ]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world);
        assert_eq!(e.vars_i[0], 6);
    }

    #[test]
    fn dec_jump_loops_until_the_counter_hits_zero() {
        // var1 = 3, then ECL_DEC_JUMP back onto itself (relative offset 0).
        let world = world_with_sub(vec![
            ins(3, 0, 0, &[0, 0, 10000]),
            ins(1, 0, 12, &[]), // ECL_UNIMP: deactivate
        ]);
        let mut e = enemy_running(0);
        e.vars_i[0] = 3;
        step_enemy(&mut e, &world);
        assert_eq!(e.vars_i[0], 0);
        assert!(
            !e.active,
            "DEC_JUMP should fall through to the next instruction"
        );
    }

    #[test]
    fn skip_instr_on_difficulty_matches_gamemanager_difficulty_mask() {
        let mut skipped = ins(4, 0, 0, &[10000, 7]);
        skipped.difficulty_mask = 1 << (Difficulty::Normal as u8);

        let ecl = world_with_sub(vec![skipped.clone()]);
        let mut e = enemy_running(0);
        let mut state = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();
        CombatWorld::run_enemy_ecl(
            &mut e,
            ecl.ecl.as_ref().expect("synthetic ecl"),
            "stg1enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            false,
        1.0,
        0.49,
        );
        assert_eq!(
            e.vars_i[0], 7,
            "instruction marked for Normal must execute on Normal (EclManager.cpp:938)"
        );

        // The same instruction is skipped on Easy.
        let ecl = world_with_sub(vec![skipped]);
        let mut e = enemy_running(0);
        let mut state = GameState::new(Difficulty::Easy, ShotType::ReimuA, 1, false);
        CombatWorld::run_enemy_ecl(
            &mut e,
            ecl.ecl.as_ref().expect("synthetic ecl"),
            "stg1enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            false,
        1.0,
        0.49,
        );
        assert_eq!(e.vars_i[0], 0);

        // `difficultyMask = 1 << difficulty` (GameManager.cpp:493): Extra and
        // Phantasm use bits 4 and 5, never the Lunatic bit.
        for (difficulty, mask) in [
            (Difficulty::Lunatic, 1u8 << 3),
            (Difficulty::Extra, 1u8 << 4),
            (Difficulty::Phantasm, 1u8 << 5),
        ] {
            let mut marked = ins(4, 0, 0, &[10000, 9]);
            marked.difficulty_mask = mask;
            let ecl = world_with_sub(vec![marked]);
            let mut e = enemy_running(0);
            let mut state = GameState::new(difficulty, ShotType::ReimuA, 1, false);
            let mut out = EclStepOutputs::default();
            CombatWorld::run_enemy_ecl(
                &mut e,
                ecl.ecl.as_ref().expect("synthetic ecl"),
                "stg1enm.anm",
                None,
                0.0,
                0.0,
                &mut state,
                &mut rng,
                &mut out,
                &[],
                false,
                1.0,
                0.49,
            );
            assert_eq!(e.vars_i[0], 9, "{difficulty:?} must match its bit");
        }

        let mut extra_marked = ins(4, 0, 0, &[10000, 9]);
        extra_marked.difficulty_mask = 1u8 << 3; // Lunatic bit
        let ecl = world_with_sub(vec![extra_marked]);
        let mut e = enemy_running(0);
        let mut state = GameState::new(Difficulty::Extra, ShotType::ReimuA, 7, false);
        let mut out = EclStepOutputs::default();
        CombatWorld::run_enemy_ecl(
            &mut e,
            ecl.ecl.as_ref().expect("synthetic ecl"),
            "stg7enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            false,
            1.0,
            0.49,
        );
        assert_eq!(e.vars_i[0], 0, "Extra must not use the Lunatic bit");
    }

    #[test]
    fn wait_timer_holds_ecl_time() {
        let world = world_with_sub(vec![ins(45, 0, 0, &[2])]);
        let mut e = enemy_running(0);

        // `EclManager.cpp:927-935`: after ECL_SET_WAIT_TIMER sets the counter,
        // the next loop iteration immediately decrements waitTimer and time,
        // then `exit` increments time again (net time unchanged).
        step_enemy(&mut e, &world);
        assert_eq!(e.wait_timer, 1, "the set frame consumes one wait tick");
        assert_eq!(e.ecl_time, 0, "wait timer must hold the context time");

        step_enemy(&mut e, &world);
        assert_eq!(e.wait_timer, 0);
        assert_eq!(e.ecl_time, 0, "wait timer must hold the context time");

        step_enemy(&mut e, &world);
        assert_eq!(e.wait_timer, 0);
        assert_eq!(e.ecl_time, 1, "time resumes once the wait counter is empty");
    }

    #[test]
    fn orbit_mode_moves_toward_the_orbit_target() {
        let mut world = world_with_sub(Vec::new());
        let mut e = enemy_running(0);
        e.sub_id = None;
        e.move_mode = MoveMode::Orbit;
        e.move_interp_start_pos = [192.0, 200.0, 0.0];
        e.orbit_angle = 0.0;
        e.orbit_angle_vel = 0.0;
        e.orbit_radius = 50.0;
        e.orbit_radial_vel = 0.0;
        e.move_interp_start_time = 0;
        e.x = 192.0;
        e.y = 200.0;
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);

        let e = &world.enemies[0];
        assert!(e.x > 192.0, "orbit target is +50 on x, so the enemy moves right");
        assert!((e.y - 200.0).abs() < 0.01, "y should not change at angle 0");
    }

    #[test]
    fn lerp_angle_and_enemy_clamp_position_match_enemy_cpp() {
        assert!((lerp_angle(0.0, 0.5, 0.5) - 0.25).abs() < 1e-6);
        let wrapped = lerp_angle(6.0, 0.1, 0.5);
        assert!((wrapped - (0.1 + (0.1 + std::f32::consts::TAU - 6.0) * 0.5)).abs() < 1e-5);

        let mut e = enemy_running(0);
        e.has_move_bounds = true;
        e.lower_move_limit = [100.0, 120.0];
        e.upper_move_limit = [300.0, 320.0];
        e.x = 50.0;
        e.y = 500.0;
        e.clamp_position();
        assert_eq!([e.x, e.y], [100.0, 320.0]);
        e.has_move_bounds = false;
        e.x = -10.0;
        e.clamp_position();
        assert_eq!(e.x, -10.0);
    }

    #[test]
    fn movement_bounds_clamp_the_enemy() {
        let world_ins = vec![
            ins(
                62,
                0,
                0,
                &[
                    100.0f32.to_bits() as i32,
                    100.0f32.to_bits() as i32,
                    200.0f32.to_bits() as i32,
                    200.0f32.to_bits() as i32,
                ],
            ),
            ins(47, 0, 12, &[40.0f32.to_bits() as i32, 0]),
        ];
        let mut world = world_with_sub(world_ins);
        let mut e = enemy_running(0);
        e.x = 150.0;
        e.y = 100.0; // above the lower y bound
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        for _ in 0..3 {
            world.update(&mut player, &mut state, false, false);
        }
        let e = &world.enemies[0];
        assert!(e.y >= PLAYFIELD_Y + 100.0 - 0.001, "lower bound must clamp y");
        assert!(
            e.x <= PLAYFIELD_X + 200.0 + 0.001,
            "upper bound must clamp x (got {})",
            e.x
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn bullet_ins(
        id: i16,
        type_idx: i32,
        offset: i32,
        count1: i32,
        count2: i32,
        speed1: f32,
        speed2: f32,
        angle1: f32,
        angle2: f32,
    ) -> EclInstr {
        let word0 = ((offset & 0xffff) << 16) | (type_idx & 0xffff);
        ins(
            id,
            0,
            0,
            &[
                word0,
                count1,
                count2,
                speed1.to_bits() as i32,
                speed2.to_bits() as i32,
                angle1.to_bits() as i32,
                angle2.to_bits() as i32,
            ],
        )
    }

    /// Runs one ECL frame with the player parked at (300, 100) and returns the
    /// bullets/lasers/items the instruction produced.
    fn run_pattern(e: &Enemy, ins: &EclInstr, state: &mut GameState) -> EclStepOutputs {
        let ecl = EclFile {
            sub_count: 1,
            timeline_count: 0,
            timelines: Vec::new(),
            subs: vec![vec![ins.clone()]],
        };
        let mut enemy = e.clone();
        enemy.sub_id = Some(0);
        enemy.pc = 0;
        enemy.ecl_time = 0;
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();
        CombatWorld::run_enemy_ecl(
            &mut enemy,
            &ecl,
            "stg1enm.anm",
            None,
            300.0,
            100.0,
            state,
            &mut rng,
            &mut out,
            &[],
            false,
        1.0,
        0.49,
        );
        out
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn absolute_ring_places_bullets_evenly_on_the_circle() {
        let mut e = enemy_running(0);
        e.x = 100.0;
        e.y = 100.0;
        let mut state = GameState::default();
        // ECL_SPAWN_BULLET_PATTERN_RING_ABS (67), 4 bullets, speed 2, angle 0.
        let out = run_pattern(
            &e,
            &bullet_ins(67, 3, 0, 4, 1, 2.0, 2.0, 0.0, 0.0),
            &mut state,
        );
        assert_eq!(out.new_bullets.len(), 4);
        let expected = [(2.0, 0.0), (0.0, 2.0), (-2.0, 0.0), (0.0, -2.0)];
        for (b, (ex, ey)) in out.new_bullets.iter().zip(expected) {
            assert!(
                close(b.vx, ex) && close(b.vy, ey),
                "bullet velocity ({}, {}) != ({ex}, {ey})",
                b.vx,
                b.vy
            );
        }
    }

    #[test]
    fn spread_pattern_is_symmetric_around_the_base_angle() {
        let mut e = enemy_running(0);
        e.x = 100.0;
        e.y = 100.0;
        let mut state = GameState::default();
        let step = std::f32::consts::PI / 8.0;
        // ECL_SPAWN_BULLET_PATTERN_SPREAD_ABS (65), 4 bullets.
        let out = run_pattern(
            &e,
            &bullet_ins(65, 0, 0, 4, 1, 2.0, 2.0, 0.0, step),
            &mut state,
        );
        let mut angles: Vec<f32> = out.new_bullets.iter().map(|b| b.angle).collect();
        angles.sort_by(f32::total_cmp);
        for (got, want) in angles.iter().zip([-1.5 * step, -0.5 * step, 0.5 * step, 1.5 * step]) {
            assert!(close(*got, want), "angle {got} != {want}");
        }
    }

    #[test]
    fn ring_layers_interpolate_speed_with_count2() {
        let mut e = enemy_running(0);
        e.x = 100.0;
        e.y = 100.0;
        let mut state = GameState::default();
        // 2 layers: `speed1 - (speed1 - speed2) * layer / count2`.
        let out = run_pattern(
            &e,
            &bullet_ins(67, 0, 0, 1, 2, 4.0, 2.0, 0.0, 0.0),
            &mut state,
        );
        assert_eq!(out.new_bullets.len(), 2);
        assert!(close(out.new_bullets[0].vx, 4.0));
        assert!(close(out.new_bullets[1].vx, 3.0));
    }

    #[test]
    fn aimed_ring_points_at_the_player() {
        let mut e = enemy_running(0);
        e.x = 100.0;
        e.y = 100.0;
        let mut state = GameState::default();
        // ECL_SPAWN_BULLET_PATTERN_RING_AIMED (66), single bullet: the player is
        // straight above at (300, 100) -> +x, angle 0.
        let out = run_pattern(
            &e,
            &bullet_ins(66, 0, 0, 1, 1, 2.0, 2.0, 0.0, 0.0),
            &mut state,
        );
        assert_eq!(out.new_bullets.len(), 1);
        assert!(close(out.new_bullets[0].vx, 2.0));
        assert!(close(out.new_bullets[0].vy, 0.0));
    }

    #[test]
    fn rank_scaling_adds_bullets_and_speed() {
        let mut e = enemy_running(0);
        e.x = 100.0;
        e.y = 100.0;
        e.bullet_rank_amount1 = [0, 8];
        e.bullet_rank_speed = [-1.0, 1.0];
        // Rank 24 (Lunatic max is 32, default start is 16 per g_RankArray) -> amount1 = 24 * 8 / 32 = 6, speed = -1 + 1.5.
        let mut state = GameState::new(Difficulty::Lunatic, ShotType::ReimuA, 1, false);
        assert_eq!(state.rank, 16);
        state.rank = 24;
        let out = run_pattern(
            &e,
            &bullet_ins(67, 0, 0, 4, 1, 2.0, 2.0, 0.0, 0.0),
            &mut state,
        );
        assert_eq!(out.new_bullets.len(), 10);
        let speed = out.new_bullets[0].vx;
        assert!(close(speed, 2.5), "rank-scaled speed was {speed}");
    }

    #[test]
    fn shoot_offest_and_disabled_bullets_are_honoured() {
        let mut e = enemy_running(0);
        e.x = 100.0;
        e.y = 100.0;
        e.shoot_offset = [10.0, -5.0, 2.5];
        let mut state = GameState::default();
        let out = run_pattern(
            &e,
            &bullet_ins(67, 0, 0, 1, 1, 2.0, 2.0, 0.0, 0.0),
            &mut state,
        );
        assert_eq!(out.new_bullets.len(), 1);
        assert!(close(out.new_bullets[0].x, 110.0));
        assert!(close(out.new_bullets[0].y, 95.0));

        e.bullets_disabled = true;
        let out = run_pattern(
            &e,
            &bullet_ins(67, 0, 0, 1, 1, 2.0, 2.0, 0.0, 0.0),
            &mut state,
        );
        assert!(out.new_bullets.is_empty());
    }

    #[test]
    fn shoot_interval_replays_the_last_pattern() {
        let world_ins = vec![
            bullet_ins(67, 0, 0, 2, 1, 2.0, 2.0, 0.0, 0.0),
            ins(73, 0, 12, &[3]),
        ];
        let mut world = world_with_sub(world_ins);
        let mut e = enemy_running(0);
        e.x = 100.0;
        e.y = 100.0;
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();

        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 2, "first volley fires immediately");
        assert_eq!(world.enemies[0].shoot_interval, 3);

        // The interval is armed on the same frame and counts up from there.
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 2, "no volley before the interval");

        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 4, "interval re-fired the pattern");
    }

    #[test]
    fn player_shots_use_the_enemy_hitbox() {
        let mut world = world_with_sub(Vec::new());
        let mut e = enemy_running(0);
        e.sub_id = None;
        e.x = 200.0;
        e.y = 200.0;
        e.hitbox = [8.0, 8.0, 8.0];
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        player.invuln_timer = 0;
        player.bullets.clear();
        player.bullets.push(PlayerBullet::simple(220.0, 200.0, 0.0, 0.0, 10, false));
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(
            world.enemies[0].hp, 100,
            "a shot 20px out must miss an 8px hitbox"
        );

        // Widen the hitbox; the same shot must now connect.
        world.enemies[0].hitbox = [32.0, 32.0, 32.0];
        player.bullets.push(PlayerBullet::simple(220.0, 200.0, 0.0, 0.0, 10, false));
        world.update(&mut player, &mut state, false, false);
        assert!(
            world.enemies[0].hp < 100,
            "the same shot must hit the widened hitbox"
        );
    }

    #[test]
    fn contact_hitbox_kills_player_then_respawns_after_death_timer() {
        let mut world = world_with_sub(Vec::new());
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.invuln_timer = 0;

        let mut e = enemy_running(0);
        e.sub_id = None;
        e.contact_damage = true;
        e.hitbox = [16.0, 16.0, 16.0];
        e.x = player.x;
        e.y = player.y;
        world.enemies.push(e);

        let mut state = GameState::default();
        let lives = state.lives;
        let bombs = state.bombs;
        world.update(&mut player, &mut state, false, false);
        assert_eq!(player.player_state, PlayerState::Dead);
        assert_eq!(state.lives, lives, "life is lost after the death animation");
        assert_eq!(player.invuln_timer, 0);

        // Drive Player + Combat frames: respawn_timer countdown -> 30-frame
        // death animation -> spawning -> lives-- and bombs reset.
        let mut frames = 0;
        while state.lives == lives && frames < 200 {
            player.update(0, 0, &mut state);
            world.update(&mut player, &mut state, false, false);
            frames += 1;
        }
        assert_eq!(state.lives, lives - 1);
        assert_eq!(state.bombs, bombs, "bombs reset to the shot's initial count");
        assert_eq!(player.player_state, PlayerState::Spawning);
        assert!(
            world
                .items
                .iter()
                .any(|i| i.kind == ItemKind::BigPower || i.kind == ItemKind::Power),
            "death penalty spawns the power scatter items"
        );
    }

    #[test]
    fn trail_records_history_and_keeps_the_tail_in_bounds() {
        let mut world = world_with_sub(Vec::new());
        let mut player = Player::new(ShotType::ReimuA);
        let mut e = enemy_running(0);
        e.sub_id = None;
        e.trail_flags = 1;
        e.trail_count = 8;
        e.trail_interval = 6;
        e.trail_node_step = 1;
        e.x = PLAYFIELD_X + 100.0;
        e.y = PLAYFIELD_Y + 100.0;
        world.enemies.push(e);

        let mut state = GameState::default();
        // Fill the history while the enemy sits inside the playfield.
        for _ in 0..8 {
            world.update(&mut player, &mut state, false, false);
        }
        let e = &world.enemies[0];
        assert!(
            (e.enemy_history[0].pos[0] - (e.x - PLAYFIELD_X)).abs() < 1e-3,
            "history[0] tracks the playfield-local head"
        );
        assert!(
            (e.enemy_history[0].pos[1] - (e.y - PLAYFIELD_Y)).abs() < 1e-3
        );
        assert!(e.enemy_history[7].pos[0] > -990.0, "tail filled");

        // Head far out of bounds; the tail node is still inside, so the trail
        // keeps the enemy alive for one more frame.
        world.enemies[0].x = PLAYFIELD_X + 2100.0;
        world.update(&mut player, &mut state, false, false);
        assert!(world.enemies[0].active, "history tail still in bounds");

        // Once the tail follows the head out, the enemy despawns.
        for _ in 0..9 {
            if world.enemies.iter().all(|e| !e.active) {
                break;
            }
            world.update(&mut player, &mut state, false, false);
        }
        assert!(
            world.enemies.iter().all(|e| !e.active),
            "tail out of bounds despawns"
        );
    }

    #[test]
    fn trail_hitbox_catches_the_player() {
        let mut world = world_with_sub(Vec::new());
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.invuln_timer = 0;
        let mut e = enemy_running(0);
        e.sub_id = None;
        e.contact_damage = true;
        e.hitbox = [8.0, 8.0, 8.0];
        e.trail_flags = 1;
        e.trail_count = 12;
        e.trail_interval = 8;
        e.trail_node_step = 1;
        e.x = PLAYFIELD_X + 50.0;
        e.y = PLAYFIELD_Y + 50.0;
        for node in &mut e.enemy_history {
            node.pos = [player.x - PLAYFIELD_X, player.y - PLAYFIELD_Y, 0.0];
        }
        world.enemies.push(e);

        let mut state = GameState::default();
        let lives = state.lives;
        world.update(&mut player, &mut state, false, false);
        assert_eq!(player.player_state, PlayerState::Dead, "a trail node kills the player");
        assert_eq!(state.lives, lives);
        assert_eq!(player.invuln_timer, 0);
    }

    #[test]
    fn ex_set_pos_to_boss_copies_position_velocity_and_angle() {
        let mut world = world_with_subs(vec![
            vec![ins(121, 0, 0, &[0, 0])], // caster: EX 0, boss 0
            vec![],                        // boss sub
        ]);
        let mut caster = enemy_running(0);
        caster.x = PLAYFIELD_X + 10.0;
        let mut boss = enemy_running(1);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.x = PLAYFIELD_X + 250.0;
        boss.y = PLAYFIELD_Y + 40.0;
        boss.z = 123.5;
        boss.vx = 1.5;
        boss.vy = -0.5;
        boss.vz = 0.25;
        boss.angle = 2.0;
        world.enemies.push(caster);
        world.enemies.push(boss);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);

        // Enemy slots run in order: slot 0's EX 0 copies the boss position
        // before slot 1 moves this frame, matching EnemyManager::OnUpdate.
        assert!((world.enemies[0].x - (PLAYFIELD_X + 250.0)).abs() < 1e-3, "copies boss x");
        assert!((world.enemies[0].y - (PLAYFIELD_Y + 40.0)).abs() < 1e-3, "copies boss y");
        assert!((world.enemies[0].z - 123.5).abs() < 1e-3, "copies boss z");
        assert_eq!(world.enemies[0].vx, 1.5);
        assert_eq!(world.enemies[0].vy, -0.5);
        assert_eq!(world.enemies[0].vz, 0.25);
        assert_eq!(world.enemies[0].angle, 2.0);
        assert!(world.enemies[0].disable_movement);
        let frozen = (world.enemies[0].x, world.enemies[0].y);
        world.update(&mut player, &mut state, false, false);
        assert_eq!((world.enemies[0].x, world.enemies[0].y), frozen);
    }

    #[test]
    fn ex_pos_to_boss_indexes_by_boss_id_not_spawn_order() {
        let mut world = world_with_subs(vec![
            vec![ins(121, 0, 0, &[0, 2])],
            vec![],
            vec![],
        ]);
        let caster = enemy_running(0);
        let mut boss0 = enemy_running(1);
        boss0.is_boss = true;
        boss0.boss_id = 0;
        boss0.x = PLAYFIELD_X + 50.0;
        let mut boss2 = enemy_running(2);
        boss2.is_boss = true;
        boss2.boss_id = 2;
        boss2.x = PLAYFIELD_X + 250.0;
        world.enemies.push(caster);
        world.enemies.push(boss0);
        world.enemies.push(boss2);
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.enemies[0].x, world.enemies[2].x);
        assert_ne!(world.enemies[0].x, world.enemies[1].x);
    }

    #[test]
    fn enemy_z_variables_initial_spawn_and_axis_movement_match_cpp() {
        let mut e = enemy_running(0);
        e.z = 12.5;
        let state = GameState::default();
        let mut rng = Rng::new(1);
        assert_eq!(
            CombatWorld::ecl_float_var(&e, 10020, &state, 0.0, 0.0, 0.49, &mut rng),
            12.5
        );
        assert_eq!(
            CombatWorld::ecl_int_var(&e, 10020, &state, &mut rng, 0.0, 0.0, 0.49),
            12
        );
        assert_eq!(
            CombatWorld::ecl_float_var(&e, 10023, &state, 0.0, 0.0, 0.49, &mut rng),
            0.49
        );
        assert_eq!(
            CombatWorld::ecl_float_var(&e, 10023, &state, 0.0, 0.0, 0.2, &mut rng),
            0.2
        );
        CombatWorld::set_float_var(&mut e, 10020, 7.25);
        assert_eq!(e.z, 7.25);
        assert_eq!(
            CombatWorld::ecl_int_var(&e, 10023, &state, &mut rng, 0.0, 0.0, 0.2),
            0
        );

        // ECL_SET_POS (46) stores z and ECL_SET_AXIS_SPEED (47) stores velocity.z;
        // Enemy::Move then integrates z with the framerate multiplier and
        // deltaPos carries the z delta.
        let world_ins = vec![
            ins(
                46,
                0,
                0,
                &[
                    100.0f32.to_bits() as i32,
                    50.0f32.to_bits() as i32,
                    300.0f32.to_bits() as i32,
                ],
            ),
            ins(
                47,
                0,
                0,
                &[
                    2.0f32.to_bits() as i32,
                    3.0f32.to_bits() as i32,
                    4.0f32.to_bits() as i32,
                ],
            ),
        ];
        let mut world = world_with_sub(world_ins);
        let e = enemy_running(0);
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        let e = &world.enemies[0];
        assert!((e.x - (PLAYFIELD_X + 102.0)).abs() < 1e-3);
        assert!((e.y - (PLAYFIELD_Y + 53.0)).abs() < 1e-3);
        assert!((e.z - 304.0).abs() < 1e-3);
        assert!((e.vz - 4.0).abs() < 1e-6);
        // `enemy.cpp:28-29`: `Enemy::Move()` snapshots `posDelta = pos - prevPos`
        // before applying velocity, so frame 0 records the teleport to z=300 and
        // frame 1 records the axis-velocity delta of +4.
        assert!((e.delta_pos[2] - 300.0).abs() < 1e-3);
        world.update(&mut player, &mut state, false, false);
        assert!((world.enemies[0].delta_pos[2] - 4.0).abs() < 1e-3);
    }

    #[test]
    fn ecl_boss_variable_snapshot_matches_engine_fields() {
        let mut boss = enemy_running(0);
        boss.is_boss = true;
        boss.boss_id = 2;
        boss.z = 33.5;
        boss.angular_vel = 1.25;
        boss.accel = 0.75;
        boss.orbit_radius = 48.0;
        boss.orbit_angle = 0.5;
        boss.orbit_angle_vel = -0.25;
        let view = EclVarsView::of(&boss);
        let state = GameState::default();
        let mut rng = Rng::new(1);
        assert_eq!(view.int_var(10020, &state, &mut rng, 0.0, 0.0, 0.49), 33);
        assert_eq!(view.int_var(10053, &state, &mut rng, 0.0, 0.0, 0.49), 0);
        assert_eq!(view.int_var(10046, &state, &mut rng, 0.0, 0.0, 0.49), 1);
        assert_eq!(view.int_var(10048, &state, &mut rng, 0.0, 0.0, 0.49), 0);
        assert_eq!(view.int_var(10049, &state, &mut rng, 0.0, 0.0, 0.49), 48);
        assert_eq!(view.int_var(10054, &state, &mut rng, 0.0, 0.0, 0.49), 0);
        assert_eq!(view.float_var(10020, &state, 0.0, 0.0, 0.49, &mut rng), 33.5);
        assert_eq!(view.float_var(10023, &state, 0.0, 0.0, 0.49, &mut rng), 0.49);
        assert!((view.float_var(10045, &state, 0.0, 0.0, 0.49, &mut rng) - 0.0).abs() < 1e-6);
        assert_eq!(view.float_var(10046, &state, 0.0, 0.0, 0.49, &mut rng), 1.25);
        assert_eq!(view.float_var(10048, &state, 0.0, 0.0, 0.49, &mut rng), 0.75);
        assert_eq!(view.float_var(10049, &state, 0.0, 0.0, 0.49, &mut rng), 48.0);
        assert_eq!(view.float_var(10053, &state, 0.0, 0.0, 0.49, &mut rng), 0.5);
        assert_eq!(view.float_var(10054, &state, 0.0, 0.0, 0.49, &mut rng), -0.25);
        assert_eq!(view.int_var(10023, &state, &mut rng, 0.0, 0.0, 0.49), 0);
    }

    #[test]
    fn ecl_move_orbit_stores_start_z() {
        let world = world_with_sub(vec![ins(
            56,
            0,
            0,
            &[
                30,
                100.0f32.to_bits() as i32,
                80.0f32.to_bits() as i32,
                40.0f32.to_bits() as i32,
                0,
                0,
                10.0f32.to_bits() as i32,
                0,
            ],
        )]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world);
        assert_eq!(e.move_mode, MoveMode::Orbit);
        assert!((e.move_interp_start_pos[0] - (PLAYFIELD_X + 100.0)).abs() < 1e-4);
        assert!((e.move_interp_start_pos[1] - (PLAYFIELD_Y + 80.0)).abs() < 1e-4);
        assert_eq!(e.move_interp_start_pos[2], 40.0);
    }

    #[test]
    fn ex_set_ex_ins_runs_every_frame_until_cleared() {
        let mut world = world_with_subs(vec![
            vec![ins(122, 0, 0, &[0, 0])], // register EX 0 (follow boss 0)
            vec![],
        ]);
        let mut caster = enemy_running(0);
        caster.x = PLAYFIELD_X + 10.0;
        let mut boss = enemy_running(1);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.x = PLAYFIELD_X + 250.0;
        boss.y = PLAYFIELD_Y + 40.0;
        world.enemies.push(caster);
        world.enemies.push(boss);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert!(
            (world.enemies[0].x - (PLAYFIELD_X + 250.0)).abs() < 1e-3,
            "the persistent call runs on the registration frame"
        );

        world.enemies[1].x = PLAYFIELD_X + 120.0;
        world.enemies[1].y = PLAYFIELD_Y + 80.0;
        world.update(&mut player, &mut state, false, false);
        assert!(
            (world.enemies[0].x - world.enemies[1].x).abs() < 1e-3,
            "the registered EX re-runs every frame"
        );

        // Clear it with a negative table index.
        world.enemies[0].persistent_ex = None;
        world.enemies[0].x = PLAYFIELD_X + 10.0;
        world.enemies[1].x = PLAYFIELD_X + 300.0;
        world.update(&mut player, &mut state, false, false);
        assert!(
            (world.enemies[0].x - (PLAYFIELD_X + 10.0)).abs() < 1e-3,
            "no more EX calls once cleared"
        );
    }

    #[test]
    fn ex_alice_curve_slows_and_curves_bullets() {
        let mut world = world_with_sub(vec![ins(121, 0, 0, &[1, 0])]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 100.0;
        e.y = PLAYFIELD_Y + 100.0;
        world.enemies.push(e);
        world.bullets.push(EnemyBullet {
            x: PLAYFIELD_X + 120.0,
            y: PLAYFIELD_Y + 100.0,
            local_x: 120.0,
            local_y: 100.0,
            vx: 2.0,
            vy: 0.0,
            angle: 0.0,
            speed: 2.0,
            radius: 4.0,
            bullet_type: 0,
            anm_entry: 0,
            sprite_offset: 2,
            sprite_id: 2,
            base_sprite_id: 2,
            color: 0xffff_ffff,
            grazed: false,
            active: true,
            commands: [BulletCommand::default(); 6],
            cmd_states: [BulletCmdState::default(); 5],
            cur_cmd: 0,
            sound_idx: -1,
            ex_flags: 0,
            more_flags: 0,
            timer2: 0,
            timer2_sub: 0.0,
            spawn_delay: 0,
            spawn_state: BulletSpawnState::Normal,
            spawn_timer: 0,
            spawn_timer_sub: 0.0,
            vm: AnmVm::default(),
            spawn_vm: None,
            despawn_vm: None,
            state2: 0,
            out_of_bounds_time: 0,
            slot: 0,
        });

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);

        let b = &world.bullets[0];
        assert_eq!(b.state2, 1, "the EX instruction marks the bullet");
        assert!(
            b.speed >= 0.3 - 1e-6 && b.speed <= 0.32,
            "speed drops to ~0.3 (one accel tick may already run): {}",
            b.speed
        );
        assert_eq!(b.commands[0].kind, 0x20, "angular accel command fitted");
        assert_ne!(b.more_flags & 0x20, 0, "the command bit is enabled");
    }

    #[test]
    fn ecl_add_cherry_plus_activates_border_immediately_or_defers_when_bombing() {
        let mut world = world_with_sub(vec![ins(160, 0, 0, &[50_000])]);
        world.enemies.push(enemy_running(0));
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.invuln_timer = 0;
        player.respawn_timer = 15;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        state.border_timer = 0;
        state.cherry_plus = 0;
        world.update(&mut player, &mut state, false, false);
        assert_eq!(player.border_state, BorderState::Active);
        assert_eq!(player.player_state, PlayerState::Border);
        assert_eq!(player.border_timer, 540);
        assert_eq!(player.invuln_timer, 540);
        assert_eq!(state.border_timer, 540);
        assert_eq!(state.cherry_plus, 50_000);
        assert_ne!(
            state.replay_event_flags & crate::replay::replay_event::BORDER_ACTIVATED,
            0
        );
        if let Some(slot) = player.border_effect.take()
            && let Ok(mut fx) = crate::effect::global_effects().lock()
        {
            fx.clear_effect(slot);
        }

        // While a bomb is active, AddCherryPlus defers activation to READY;
        // `Player::UpdateBorderAndBombState` activates it once the bomb ends.
        let mut world = world_with_sub(vec![ins(160, 0, 0, &[50_000])]);
        world.enemies.push(enemy_running(0));
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.invuln_timer = 0;
        player.respawn_timer = 15;
        player.x = 1000.0;
        player.y = 1000.0;
        player.bomb_timer = 10;
        let mut state = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        state.border_timer = 0;
        state.cherry_plus = 0;
        world.update(&mut player, &mut state, false, false);
        assert_eq!(player.border_state, BorderState::Ready);
        assert_eq!(player.player_state, PlayerState::Alive);
        assert_eq!(state.cherry_plus, 50_000);
        player.bomb_timer = 0;
        player.update(0, 0, &mut state);
        assert_eq!(player.border_state, BorderState::Active);
        assert_eq!(player.player_state, PlayerState::Border);
        assert_eq!(player.border_timer, 540);
        if let Some(slot) = player.border_effect.take()
            && let Ok(mut fx) = crate::effect::global_effects().lock()
        {
            fx.clear_effect(slot);
        }
    }

    #[test]
    fn spellcard_flag_starts_at_opcode_90_and_not_at_set_boss() {
        let world = world_with_sub(vec![ins(99, 0, 0, &[0])]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world);
        assert!(e.is_boss);
        assert!(e.spellcard.is_none(), "ECL_SET_BOSS must not show a spellcard");
        assert!(
            !e.ecl_globals.lock().is_ok_and(|g| g.spellcard_active),
            "the global spellcard flag stays off until ECL_BEGIN_SPELLCARD"
        );

        let world = world_with_sub(vec![ins(90, 0, 0, &[])]);
        let mut e = enemy_running(0);
        e.bullet_rank_speed = [-0.15, 0.15];
        e.bullet_rank_amount1 = [2, 4];
        step_enemy(&mut e, &world);
        assert!(e.spellcard.is_some(), "ECL_BEGIN_SPELLCARD sets the name");
        assert!(e.ecl_globals.lock().is_ok_and(|g| g.spellcard_active));
        assert_eq!(e.bullet_rank_speed, [-0.5, 0.5], "rank speed reset");
        assert_eq!(e.bullet_rank_amount1, [0, 0], "rank amounts reset");
    }

    #[test]
    fn active_spellcard_disables_bullet_rank_scaling() {
        let mut e = enemy_running(0);
        e.x = 100.0;
        e.y = 100.0;
        e.bullet_rank_amount1 = [0, 8];
        if let Ok(mut g) = e.ecl_globals.lock() {
            g.spellcard_active = true;
        }
        let mut state = GameState::new(Difficulty::Lunatic, ShotType::ReimuA, 1, false);
        state.rank = 24;
        let out = run_pattern(
            &e,
            &bullet_ins(67, 0, 0, 4, 1, 2.0, 2.0, 0.0, 0.0),
            &mut state,
        );
        assert_eq!(out.new_bullets.len(), 4, "no rank bullet bonus on spellcards");
    }

    #[test]
    fn life_callback_clamps_hp_and_resets_bullet_rank() {
        let world = world_with_sub(Vec::new());
        let mut e = enemy_running(0);
        e.hp = 40;
        e.life_cb_thresholds[0] = 50;
        e.life_cb_subs[0] = 0;
        e.bullet_rank_amount1 = [2, 4];
        e.shoot_interval = 30;

        step_enemy(&mut e, &world);

        assert_eq!(e.hp, 50, "life is clamped up to the callback threshold");
        assert_eq!(e.life_cb_thresholds[0], -1, "the marker is consumed");
        assert!(e.clear_minions, "the field is wiped on a life marker");
        assert_eq!(e.bullet_rank_amount1, [0, 0], "rank params reset");
        assert_eq!(e.shoot_interval, 0, "shoot interval reset");
    }

    #[test]
    fn global_ecl_vars_are_shared_by_every_enemy() {
        // ECL_SET_INT (4): enemy A writes global int 1 = 7, then enemy B reads
        // the same global.
        let world = world_with_sub(vec![ins(4, 0, 0, &[10037, 7])]);
        let mut a = CombatWorld::make_enemy("stg1enm.anm", None, 1, 192.0, 100.0, 100, 0, 1000);
        a.ecl_globals = world.ecl_globals.clone();
        a.sub_id = Some(0);
        step_enemy(&mut a, &world);

        assert_eq!(
            world.ecl_globals.lock().expect("globals").ints[0],
            7,
            "the global int was written"
        );

        let mut b = CombatWorld::make_enemy("stg1enm.anm", None, 1, 192.0, 100.0, 100, 0, 1000);
        b.ecl_globals = world.ecl_globals.clone();
        assert_eq!(
            CombatWorld::ecl_int_var(
                &b,
                10037,
                &GameState::default(),
                &mut Rng::new(1),
                0.0,
                0.0,
                0.49,
            ),
            7,
            "a different enemy sees the shared global"
        );
    }

    fn ins_masked(
        id: i16,
        time: u32,
        byte_offset: usize,
        param_mask: u16,
        args: &[i32],
    ) -> EclInstr {
        let mut instr = ins(id, time, byte_offset, args);
        instr.param_mask = param_mask;
        instr
    }

    #[test]
    fn sub_call_refreshes_local_global_vars_and_restores_caller_context() {
        // Sub 0: caller locals float1_1 = 1.0, local global copy = 0.25, real
        // global float1 = 0.5, call sub 1, then write float1_2 = 9.0.
        // Sub 1: verify the callee received global 0.5 in its local global copy
        // (shared global int marker = 42), clobber locals, and return with
        // ECL_SUB_RET.
        let f = |v: f32| v.to_bits() as i32;
        let sub0 = vec![
            ins_masked(5, 0, 0, 1, &[10004.0f32.to_bits() as i32, f(1.0)]),
            ins_masked(5, 0, 20, 1, &[10033.0f32.to_bits() as i32, f(0.25)]),
            ins_masked(5, 0, 40, 1, &[10041.0f32.to_bits() as i32, f(0.5)]),
            ins(41, 0, 60, &[1]),
            ins_masked(5, 0, 72, 1, &[10005.0f32.to_bits() as i32, f(9.0)]),
            ins(42, 0, 92, &[]),
        ];
        let sub1 = vec![
            // JUMP_IF_EQ_FLOAT(var10033, 0.5, time=0, offset -> marker)
            ins_masked(
                29,
                0,
                0,
                1,
                &[10033.0f32.to_bits() as i32, f(0.5), 0, 44],
            ),
            ins(2, 0, 28, &[0, 16]),
            ins(4, 0, 44, &[10038, 42]),
            ins_masked(5, 0, 56, 1, &[10004.0f32.to_bits() as i32, f(2.0)]),
            ins_masked(5, 0, 76, 1, &[10033.0f32.to_bits() as i32, f(0.75)]),
            ins(42, 0, 96, &[]),
        ];
        let world = world_with_subs(vec![sub0, sub1]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world);

        assert_eq!(
            e.ecl_globals.lock().expect("globals").ints[1],
            42,
            "callee saw g_GlobalEclVars.floatVars[0]"
        );
        assert_eq!(e.vars_f[0], 1.0, "caller local float1_1 was restored");
        assert_eq!(e.vars_f[1], 9.0, "caller continued after ECL_SUB_RET");
        assert_eq!(e.vars_f3[0], 0.25, "caller local globalVars copy was restored");
        assert!(e.call_stack.is_empty());
    }

    #[test]
    fn float_math_reads_int_variables_and_int_math_reads_floats() {
        let f = |v: f32| v.to_bits() as i32;
        let world = world_with_sub(vec![
            // DIV_FLOAT: float1_3 = 2*pi / int3_2 (int variable converted to f32)
            ins_masked(
                22,
                0,
                0,
                0b0000_0101,
                &[
                    10006.0f32.to_bits() as i32,
                    f(std::f32::consts::TAU),
                    10030.0f32.to_bits() as i32,
                ],
            ),
            // SET_INT: int1_1 = (i32)float1_1 (float variable truncated)
            ins_masked(4, 0, 24, 0b0000_0010, &[10000, 10004]),
        ]);
        let mut e = enemy_running(0);
        e.vars_i3[1] = 3;
        e.vars_f[0] = 7.9;
        step_enemy(&mut e, &world);
        assert!(
            (e.vars_f[2] - std::f32::consts::TAU / 3.0).abs() < 1e-4,
            "float division must resolve int variable 10030, got {}",
            e.vars_f[2]
        );
        assert_eq!(e.vars_i[0], 7, "int read truncates float variable");
    }

    #[test]
    fn int_var_10060_falls_through_as_a_literal_without_drawing_rng() {
        let e = enemy_running(0);
        let state = GameState::default();
        let mut rng = Rng::new(0x1234);
        let before = rng.get_generated();
        let value = CombatWorld::ecl_int_var(&e, 10060, &state, &mut rng, 0.0, 0.0, 0.49);
        assert_eq!(value, 10060);
        assert_eq!(rng.get_generated(), before);
    }

    #[test]
    fn float_conditional_jumps_compare_exactly() {
        let f = |v: f32| v.to_bits() as i32;
        let mut cases = [
            (29i16, 1.0f32, 1.0f32, 2),
            (29, 1.0, 1.0 + 1e-6, 1),
            (31, 1.0, 1.0, 1),
            (31, 1.0, 1.0 + 1e-6, 2),
        ];
        for (op, a, b, expected) in &mut cases {
            let world = world_with_sub(vec![
                ins(*op, 0, 0, &[f(*a), f(*b), 0, 36]),
                ins(4, 0, 12, &[10000, 1]),
                ins(2, 0, 24, &[0, 24]),
                ins(4, 0, 36, &[10000, 2]),
            ]);
            let mut e = enemy_running(0);
            step_enemy(&mut e, &world);
            assert_eq!(e.vars_i[0], *expected, "opcode {op} with {a} vs {b}");
        }
    }

    #[test]
    fn same_time_loop_runs_past_the_old_step_budget() {
        let world = world_with_sub(vec![
            ins(4, 0, 0, &[10012, 60]),
            ins(17, 0, 20, &[10000]),
            ins(3, 0, 40, &[0, -20, 10012]),
        ]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world);
        assert_eq!(e.vars_i[0], 60, "all 60 same-time loop iterations ran");
        assert_eq!(e.vars_i[4], 0, "the loop counter reached zero");
    }

    #[test]
    fn spawn_enemy_inherits_parent_context_args_and_spawn_fields() {
        let mut world = world_with_subs(vec![
            vec![ins(93, 0, 0, &[1, 0, 0, 0, 7, 2, 555])],
            vec![ins(45, 0, 0, &[100])],
        ]);
        let mut parent = enemy_running(0);
        parent.x = PLAYFIELD_X + 100.0;
        parent.y = PLAYFIELD_Y + 80.0;
        parent.vars_i3[0] = 123;
        parent.vars_f3[0] = 0.5;
        world.enemies.push(parent);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);

        let child = world
            .enemies
            .iter()
            .find(|e| e.sub_id == Some(1))
            .expect("ECL 93 spawned the child");
        assert_eq!(child.vars_i3[0], 123, "int3 local-global copy inherited");
        assert_eq!(child.vars_f3[0], 0.5, "float3 local-global copy inherited");
        assert_eq!(child.hp, 7, "ECL 93 arg4 is the child's life");
        assert_eq!(child.item_drop, 2, "ECL 93 arg5 is itemDrop");
        assert_eq!(child.score_value, 555, "ECL 93 arg6 is score");
    }

    #[test]
    fn prismriver_children_spawn_synchronously_and_share_damage_before_trio() {
        // Stage 4 sub42: register controller slot 0, spawn the three sister
        // entities (slots 1..3), and immediately broadcast run_interrupt 0 to
        // them in the same frame. Each sister's t0 script registers its boss
        // slot and installs interrupt 0 -> entrance sub (4/5/6), which clears
        // hidden. The controller then polls slot 1..3 ECL var 10061
        // (lastDamage) at t1 to mirror shot damage onto its shared HP.
        let mut poll = ins(43, 1, 72, &[10000, 10061, 1]);
        poll.param_mask = 0x0003;
        let mut sub_hp = ins(13, 1, 84, &[10027, 10027, 10000]);
        sub_hp.param_mask = 0x0007;
        let mut world = world_with_subs(vec![
            vec![
                ins(99, 0, 0, &[0]),
                ins(132, 0, 12, &[1]),
                ins(
                    92,
                    0,
                    24,
                    &[
                        1,
                        192.0f32.to_bits() as i32,
                        100.0f32.to_bits() as i32,
                        0,
                        20000,
                        -2,
                        1000,
                    ],
                ),
                ins(
                    92,
                    0,
                    36,
                    &[
                        2,
                        250.0f32.to_bits() as i32,
                        100.0f32.to_bits() as i32,
                        0,
                        20000,
                        -2,
                        1000,
                    ],
                ),
                ins(
                    92,
                    0,
                    48,
                    &[
                        3,
                        310.0f32.to_bits() as i32,
                        100.0f32.to_bits() as i32,
                        0,
                        20000,
                        -2,
                        1000,
                    ],
                ),
                ins(145, 0, 60, &[1, 0]),
                ins(145, 0, 72, &[2, 0]),
                ins(145, 0, 84, &[3, 0]),
                poll,
                sub_hp,
            ],
            vec![
                ins(99, 0, 0, &[1]),
                ins(132, 0, 12, &[1]),
                ins(110, 0, 24, &[999999]),
                ins(108, 0, 36, &[4, 0]),
            ],
            vec![
                ins(99, 0, 0, &[2]),
                ins(132, 0, 12, &[1]),
                ins(110, 0, 24, &[999999]),
                ins(108, 0, 36, &[5, 0]),
            ],
            vec![
                ins(99, 0, 0, &[3]),
                ins(132, 0, 12, &[1]),
                ins(110, 0, 24, &[999999]),
                ins(108, 0, 36, &[6, 0]),
            ],
            vec![ins(132, 0, 0, &[0]), ins(103, 0, 12, &[1])],
            vec![ins(132, 0, 0, &[0]), ins(103, 0, 12, &[1])],
            vec![ins(132, 0, 0, &[0]), ins(103, 0, 12, &[1])],
        ]);
        let mut controller = enemy_running(0);
        controller.hp = 22000;
        controller.max_hp = 22000;
        world.enemies.push(controller);

        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.invuln_timer = 0;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);

        assert_eq!(world.enemies.len(), 4, "three Sister scripts spawned");
        for (i, slot) in [1, 2, 3].into_iter().enumerate() {
            let sister = &world.enemies[i + 1];
            assert!(sister.is_boss, "sister registered as boss");
            assert_eq!(sister.boss_id, slot);
            assert!(
                !sister.hidden,
                "t0 broadcast interrupt ran the entrance sub in the same frame"
            );
            assert_eq!(
                sister.hp, 20000,
                "SpawnEnemyEx reapplied explicit life after t0 op110"
            );
        }
        assert_eq!(world.enemies[0].hp, 22000, "damage sharing polls t1");

        // Next frame the controller's op43/op13 loop applies slot 1's
        // lastDamage to the shared HP even though only one sister is active.
        // A real shot on the now-collidable sister sets exactly this value.
        world.enemies[1].last_damage = 10.0;
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.enemies[0].hp, 21990);
    }

    #[test]
    fn periodic_sub_keeps_its_own_persistent_locals() {
        // `enemyscript.cpp:868, 1138`: `case 42` (`SUB_RET`) jumps back to
        // `restart:`, ticking `periodicSubTimer` from 0 to 1 on the same frame.
        // With interval 2, the first invocation fires after 2 ticks (frame 2)
        // and the next fires 1 frame later (frame 3) because of that restart tick.
        let world = world_with_subs(vec![
            vec![
                ins(4, 0, 0, &[10000, 5]),
                ins(144, 0, 12, &[2, 1]),
            ],
            vec![ins(17, 0, 0, &[10000]), ins(42, 0, 12, &[])],
        ]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world);
        assert_eq!(e.vars_i[0], 5);

        step_enemy(&mut e, &world);
        assert_eq!(e.saved_ecl_args.vars_i[0], 5, "first tick (1 < 2) does not fire yet");

        step_enemy(&mut e, &world);
        assert_eq!(e.saved_ecl_args.vars_i[0], 6);
        assert_eq!(e.vars_i[0], 5, "main context locals are restored");
        assert_eq!(e.periodic_counter, 1, "SUB_RET jumps to restart and ticks counter to 1");

        step_enemy(&mut e, &world);
        assert_eq!(
            e.saved_ecl_args.vars_i[0], 7,
            "periodic sub sees its previous locals and fires on interval - 1 cadence"
        );
        assert_eq!(e.vars_i[0], 5);
    }

    #[test]
    fn opcode_155_accepts_f32_encoded_float_var_ids() {
        // ECL_RAND_EXIT_ANGLE arg0 is stored as f32 10004.0f like all float
        // variable ids in the real ECL files.
        let world = world_with_sub(vec![ins(
            155,
            0,
            0,
            &[10004.0f32.to_bits() as i32],
        )]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 192.0;
        e.y = PLAYFIELD_Y + 200.0;
        step_enemy_at(&mut e, &world, PLAYFIELD_X + 100.0, PLAYFIELD_Y + 200.0);
        let a = e.vars_f[0];
        assert!(a.is_finite(), "exit angle was {a}");
        assert!(
            a.abs() >= std::f32::consts::FRAC_PI_2,
            "angle {a} should point away from the player"
        );
    }

    #[test]
    fn boss_id_and_engine_vars_are_readable() {
        let mut e = enemy_running(0);
        e.boss_id = 2;
        e.last_damage = 12.0;
        e.delta_pos = [1.5, -2.5, 0.0];

        let state = GameState::default();
        assert_eq!(
            CombatWorld::ecl_int_var(&e, 10062, &state, &mut Rng::new(1), 0.0, 0.0, 0.49),
            2
        );
        assert_eq!(
            CombatWorld::ecl_int_var(&e, 10061, &state, &mut Rng::new(1), 0.0, 0.0, 0.49),
            12
        );
        assert_eq!(
            CombatWorld::ecl_float_var(&e, 10063, &GameState::default(), 0.0, 0.0, 0.49, &mut Rng::new(1)),
            1.5
        );
        assert_eq!(
            CombatWorld::ecl_float_var(&e, 10064, &GameState::default(), 0.0, 0.0, 0.49, &mut Rng::new(1)),
            -2.5
        );
    }

    #[test]
    fn bullet_angle_accel_command_turns_the_bullet() {
        // ECL_INIT_BULLET_CMD slot 0: type 0x20 (angle accel), duration 300,
        // no speed delta, +0.05 rad/frame.
        let init_cmd = ins(
            79,
            0,
            0,
            &[
                0,
                0x20,
                0,
                300,
                0,
                0.0f32.to_bits() as i32,
                0.05f32.to_bits() as i32,
            ],
        );
        // RING_ABS with a single bullet, plus `flags = 0x20` so the command is
        // allowed to run (`moreFlags & cmd->type`).
        let mut pattern = bullet_ins(67, 0, 0, 1, 1, 2.0, 2.0, 0.0, 0.0);
        pattern.args.extend_from_slice(&0x20u32.to_le_bytes());
        assert_eq!(pattern.arg_i32(7) as u32, 0x20);

        let mut world = world_with_sub(vec![init_cmd, pattern]);
        let mut e = enemy_running(0);
        e.x = 100.0;
        e.y = 100.0;
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();

        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 1);
        assert_eq!(
            world.bullets[0].ex_flags & 0x20,
            0x20,
            "the command activates at spawn"
        );
        // The bullet is already integrated once in its spawn frame.
        let a0 = world.bullets[0].angle;
        assert!((a0 - 0.05).abs() < 1e-4, "angle after the spawn frame was {a0}");

        world.update(&mut player, &mut state, false, false);
        let a1 = world.bullets[0].angle;
        assert!((a1 - 0.10).abs() < 1e-4, "angle after two frames was {a1}");
    }

    #[test]
    fn bullet_burst_command_boosts_the_spawn_speed() {
        // Type 1 = burst speed: for 16 frames the speed gets +5..+0.
        let init_cmd = ins(79, 0, 0, &[0, 1, 0, 0, 0, 0, 0]);
        let mut pattern = bullet_ins(67, 0, 0, 1, 1, 2.0, 2.0, 0.0, 0.0);
        pattern.args.extend_from_slice(&1u32.to_le_bytes());

        let mut world = world_with_sub(vec![init_cmd, pattern]);
        let mut e = enemy_running(0);
        e.x = 100.0;
        e.y = 100.0;
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();

        world.update(&mut player, &mut state, false, false);
        world.update(&mut player, &mut state, false, false);
        let vx = world.bullets[0].vx;
        // timer 0 on the first tick -> 2 + 5 = 7; timer 1 on the second.
        assert!(vx > 6.0, "burst speed should boost the bullet, vx was {vx}");
    }

    #[test]
    fn ecl_writes_can_address_engine_fields() {
        let world = world_with_sub(vec![
            ins(5, 0, 0, &[10018, 100.0f32.to_bits() as i32]), // POS_X = 100
            ins(5, 0, 12, &[10019, 40.0f32.to_bits() as i32]), // POS_Y = 40
            ins(5, 0, 24, &[10045, 0.0f32.to_bits() as i32]),  // ANGLE = 0
            ins(4, 0, 36, &[10027, 7]),                        // LIFE = 7
            ins(4, 0, 48, &[10025, 12]),                       // CUR_TIME = 12
            ins(4, 0, 60, &[10071, 1500]),                     // SCORE = 1500
        ]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world);

        assert_eq!(e.x, PLAYFIELD_X + 100.0, "ECL_VAR_POS_X writes enemy.x");
        assert_eq!(e.y, PLAYFIELD_Y + 40.0, "ECL_VAR_POS_Y writes enemy.y");
        assert_eq!(e.angle, 0.0, "ECL_VAR_ANGLE writes enemy.angle");
        assert_eq!(e.hp, 7, "ECL_VAR_LIFE writes enemy.hp");
        assert_eq!(e.timer, 12, "ECL_VAR_CUR_TIME writes enemy.timer");
        assert_eq!(e.score_value, 1500, "ECL_VAR_SCORE writes enemy.score");
    }

    #[test]
    fn laser_spawn_state_machine_and_control_ops() {
        // ECL 82: fixed laser. args = sprite|offset, angle1, speed1,
        // startOffset, endOffset, startLength, width, then startTime,
        // duration, endTime, hitboxStart, hitboxEnd, flags.
        let spawn = ins(
            82,
            0,
            0,
            &[
                0x0000_0001,
                0.5f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                200.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                8.0f32.to_bits() as i32,
                3,
                4,
                2,
                2,
                1,
                0,
            ],
        );
        // ECL 85: rotate laser slot 0 by one radian (same frame as the spawn).
        let add_angle = ins(85, 0, 0, &[0, 1.0f32.to_bits() as i32]);

        let mut world = world_with_sub(vec![spawn, add_angle]);
        world.enemies.push(enemy_running(0));

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);

        assert_eq!(world.lasers.len(), 1, "the laser should have spawned");
        {
            let l = &world.lasers[0];
            assert_eq!(l.state, LaserState::Spawning);
            assert!((l.angle - 1.5).abs() < 1e-4, "angle was {}", l.angle);
            assert!((l.width - 8.0).abs() < 1e-4);
            assert!((l.length() - 200.0).abs() < 1e-3);
        }

        // `startTime` = 3 -> the damaging beam is live on the 4th update.
        for _ in 0..3 {
            world.update(&mut player, &mut state, false, false);
        }
        assert_eq!(world.lasers[0].state, LaserState::Active);

        // `duration` = 4 -> the beam starts despawning 4 updates later.
        for _ in 0..4 {
            world.update(&mut player, &mut state, false, false);
        }
        assert_eq!(world.lasers[0].state, LaserState::Despawning);
        assert!(
            world.lasers[0].effective_width() < 8.0,
            "the beam should be shrinking"
        );

        // `endTime` = 2 -> gone two updates later.
        for _ in 0..2 {
            world.update(&mut player, &mut state, false, false);
        }
        assert!(
            world.lasers.iter().all(|l| !l.active),
            "the laser should be gone"
        );
    }

    #[test]
    fn laser_start_time_zero_spawns_active_and_expired_slots_clear_ids() {
        // startTime == 0 -> SpawnLaserPattern starts in LASER_ACTIVE with the
        // full width (no 1.2px warning frame).
        let spawn_active = ins(
            82,
            0,
            0,
            &[
                0x0000_0000,
                0.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                200.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                8.0f32.to_bits() as i32,
                0,
                1,
                1,
                0,
                0,
                0,
            ],
        );
        let mut world = world_with_sub(vec![spawn_active]);
        world.enemies.push(enemy_running(0));
        let mut player = Player::new(ShotType::ReimuA);
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.lasers.len(), 1);
        assert_eq!(world.lasers[0].state, LaserState::Active);
        assert_eq!(world.lasers[0].target_width, 8.0);
        assert_eq!(world.lasers[0].effective_width(), 8.0);
        assert_eq!(world.lasers[0].timer, 1, "Active branch timer tick");

        // Let the laser expire; enemy.laser_ids slot is cleared so
        // ECL_TEST_LASER_NOT_IN_USE (88) sees the slot as unused.
        for _ in 0..3 {
            world.update(&mut player, &mut state, false, false);
        }
        assert!(world.lasers.iter().all(|l| !l.active));
        assert_eq!(world.enemies[0].laser_ids[0], 0);

        let test_slot = ins(88, 0, 0, &[0]);
        let mut probe = world_with_sub(vec![test_slot]);
        let mut e = enemy_running(0);
        e.laser_ids[0] = 0;
        probe.enemies.push(e);
        probe.update(&mut player, &mut state, false, false);
        assert!(probe.enemies[0].laser_not_in_use);
    }

    #[test]
    fn spawn_prev_bullet_pattern_replays_the_last_pattern() {
        // ECL 67: a one-bullet ring at frame 0, then 77 re-fires it at frame 1.
        let ring = bullet_ins(67, 0, 0, 1, 1, 3.0, 3.0, 0.0, 0.0);
        let replay = ins(77, 1, 0, &[]);

        let mut world = world_with_sub(vec![ring, replay]);
        world.enemies.push(enemy_running(0));

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 1, "the first pattern fires");

        world.update(&mut player, &mut state, false, false);
        assert_eq!(
            world.bullets.len(),
            2,
            "`ECL_SPAWN_PREV_BULLET_PATTERN` should re-fire the stored pattern"
        );
    }

    #[test]
    fn hit_by_shots_false_and_takes_damage_false_block_damage() {
        let mut world = world_with_sub(Vec::new());
        let mut e = enemy_running(0);
        e.hit_by_shots = false;
        e.hitbox = [32.0, 32.0, 32.0];
        world.enemies.push(e);
        world.enemies[0].x = 200.0;
        world.enemies[0].y = 200.0;

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        player.bullets.push(PlayerBullet::simple(200.0, 200.0, 0.0, 0.0, 10, false));
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.enemies[0].hp, 100, "`isHittable` blocks damage");

        // `canBeDamaged = false` blocks it just the same.
        world.enemies[0].hit_by_shots = true;
        world.enemies[0].takes_damage = false;
        player.bullets.push(PlayerBullet::simple(200.0, 200.0, 0.0, 0.0, 10, false));
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.enemies[0].hp, 100, "`canBeDamaged` blocks damage");
    }

    #[test]
    fn run_interrupt_calls_the_stored_sub() {
        // Sub 0: store sub 1 as interrupt 0, run it, then set var 10000 = 9.
        let store = ins(108, 0, 0, &[1, 0]);
        let run = ins(109, 0, 0, &[0]);
        let after = ins(4, 0, 0, &[10000, 9]);
        // Sub 1: set var 10029 = 5 (an interrupt-only marker).
        let interrupt = ins(4, 0, 0, &[10029, 5]);

        let mut world = world_with_subs(vec![vec![store, run, after], vec![interrupt]]);
        let mut e = enemy_running(0);
        e.sub_id = Some(0);
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);

        let e = &world.enemies[0];
        assert_eq!(e.vars_i3[0], 5, "the interrupt sub ran");
        assert_eq!(e.vars_i[0], 9, "control returned to the caller");
    }

    #[test]
    fn exit_angle_points_away_from_the_field() {
        // ECL 52: write the exit angle into float var 1 (10004). With the
        // player to the right of a centred enemy the angle is in [-pi/4, pi/4].
        let mut world = world_with_sub(vec![ins(52, 0, 0, &[10004])]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 192.0;
        e.y = PLAYFIELD_Y + 224.0;
        // A real script that uses this opcode has established its bounds; with
        // the zero-initialised template every edge check would fire, so arm the
        // playfield-sized box the bounce logic expects.
        e.has_move_bounds = true;
        e.lower_move_limit = [PLAYFIELD_X, PLAYFIELD_Y];
        e.upper_move_limit = [PLAYFIELD_X + PLAYFIELD_W, PLAYFIELD_Y + PLAYFIELD_H];
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        player.x = PLAYFIELD_X + 300.0;
        player.y = PLAYFIELD_Y + 224.0;
        let mut state = GameState::default();
        for _ in 0..8 {
            world.update(&mut player, &mut state, false, false);
            let angle = world.enemies[0].vars_f[0];
            assert!(angle.is_finite(), "exit angle was {angle}");
            assert!(
                angle.abs() <= std::f32::consts::FRAC_PI_4 + 1e-4,
                "exit angle {angle} should stay in [-pi/4, pi/4]"
            );
        }
    }

    #[test]
    fn move_pos_time_reaches_the_target_with_easing() {
        // ECL_MOVE_POS_TIME: 10 frames, linear easing, target (200, 150, 80).
        let world_ins = vec![ins(
            55,
            0,
            0,
            &[
                10,
                0,
                200.0f32.to_bits() as i32,
                150.0f32.to_bits() as i32,
                80.0f32.to_bits() as i32,
            ],
        )];
        let mut world = world_with_sub(world_ins);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 50.0;
        e.y = PLAYFIELD_Y + 200.0;
        e.z = 20.0;
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();

        // Half-way through the interpolation the enemy is roughly half-way.
        for _ in 0..5 {
            world.update(&mut player, &mut state, false, false);
        }
        let e = &world.enemies[0];
        assert_eq!(e.move_mode, MoveMode::Interp);
        let half_x = e.x - PLAYFIELD_X;
        assert!(
            (half_x - 125.0).abs() < 12.0,
            "expected roughly half-way, x was {half_x}"
        );
        assert!(
            (e.z - 50.0).abs() < 12.0,
            "expected z roughly half-way, z was {}",
            e.z
        );

        for _ in 0..6 {
            world.update(&mut player, &mut state, false, false);
        }
        let e = &world.enemies[0];
        assert_eq!(e.move_mode, MoveMode::Axis, "interp ends in AXIS mode");
        assert!((e.x - (PLAYFIELD_X + 200.0)).abs() < 0.01);
        assert!((e.y - (PLAYFIELD_Y + 150.0)).abs() < 0.01);
        assert!((e.z - 80.0).abs() < 0.01);
    }

    #[test]
    fn init_interp_drives_an_ecl_variable() {
        // ECL_INIT_INTERP: target float var 1 (10004), 10 frames, MathLerp,
        // linear easing, p0 = 0, p1 = 10.
        let world_ins = vec![ins(
            27,
            0,
            0,
            &[
                10004,
                10,
                0,
                0,
                0.0f32.to_bits() as i32,
                10.0f32.to_bits() as i32,
                0,
                0,
            ],
        )];
        let mut world = world_with_sub(world_ins);
        let mut e = enemy_running(0);
        e.sub_id = Some(0);
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        for _ in 0..5 {
            world.update(&mut player, &mut state, false, false);
        }
        let v = world.enemies[0].vars_f[0];
        assert!((v - 5.0).abs() < 1.0, "half-way value was {v}");

        for _ in 0..6 {
            world.update(&mut player, &mut state, false, false);
        }
        let v = world.enemies[0].vars_f[0];
        assert!((v - 10.0).abs() < 0.01, "final value was {v}");
        assert!(!world.enemies[0].interps[0].active);
    }

    #[test]
    fn packed_bullet_and_laser_sprite_words_resolve_only_their_own_half() {
        // ECL_SPAWN_BULLET_PATTERN_* (66): args[0].s[0]=variable id 10000
        // (local int1 = 6), args[0].s[1]=offset 2, paramMask bit0 set.
        let mut spawn_ins = ins(
            66,
            0,
            0,
            &[
                ((2u32 << 16) | 10000u32) as i32,
                1,
                1,
                2.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                0,
            ],
        );
        spawn_ins.param_mask = 1;
        let world = world_with_sub(vec![
            ins(4, 0, 0, &[10000, 6]), // local int1 = 6 (arrowhead type)
            spawn_ins,
        ]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 100.0;
        e.y = PLAYFIELD_Y + 100.0;
        let mut state = GameState::default();
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();
        CombatWorld::run_enemy_ecl(
            &mut e,
            world.ecl.as_ref().expect("ecl"),
            "stg1enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            false,
            1.0,
            0.49,
        );
        assert_eq!(out.new_bullets.len(), 1);
        assert_eq!(out.new_bullets[0].bullet_type, 6);
        assert_eq!(out.new_bullets[0].sprite_offset, 2);

        // Same packed-word split for ECL_SPAWN_LASER_PATTERN_FIXED (82).
        let mut laser_ins = ins(
            82,
            0,
            0,
            &[
                ((5u32 << 16) | 10000u32) as i32,
                0.0f32.to_bits() as i32,
                2.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                100.0f32.to_bits() as i32,
                100.0f32.to_bits() as i32,
                8.0f32.to_bits() as i32,
                10,
                20,
                30,
                0,
                30,
                0,
            ],
        );
        laser_ins.param_mask = 1;
        let world = world_with_sub(vec![
            ins(4, 0, 0, &[10000, 3]), // local int1 = 3 (laser sprite type 4)
            laser_ins,
        ]);
        let mut e = enemy_running(0);
        let mut out = EclStepOutputs::default();
        CombatWorld::run_enemy_ecl(
            &mut e,
            world.ecl.as_ref().expect("ecl"),
            "stg1enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            false,
            1.0,
            0.49,
        );
        assert!(matches!(
            out.laser_ops.last(),
            Some(LaserOp::Spawn { props, .. })
                if props.sprite == 3 && props.sprite_offset == 5
        ));
    }

    #[test]
    fn bullet_commands_scale_with_framerate_multiplier_and_follow_2000_chain() {
        // `0x2000` sets spawnDelay and continues to the next command in the
        // same RunCommands call (`goto next` in BulletManager.cpp:439-442).
        let mut chained = make_test_bullet(0, 0, PLAYFIELD_X + 100.0, PLAYFIELD_Y + 100.0, 0.0, 1.0);
        chained.more_flags = 0x2000 | 0x20;
        chained.commands[0] = BulletCommand {
            duration: 5,
            kind: 0x2000,
            ..Default::default()
        };
        chained.commands[1] = BulletCommand {
            speed: 0.1,
            angle: 0.2,
            duration: 10,
            kind: 0x20,
            ..Default::default()
        };
        run_bullet_commands(&mut chained, 1.0);
        assert_eq!(chained.spawn_delay, 5);
        assert_eq!(chained.cur_cmd, 2);
        assert_ne!(chained.ex_flags & 0x20, 0, "0x20 activated after 0x2000");

        // Burst speed 1: velocity is formed with `(boost + speed) * mul`.
        let mut burst = make_test_bullet(0, 0, PLAYFIELD_X + 100.0, PLAYFIELD_Y + 100.0, 0.0, 2.0);
        burst.ex_flags = 1;
        burst.cmd_states[0].timer = 0;
        update_bullet_commands(&mut burst, 0.0, 0.0, 2.0, None);
        assert!((burst.vx - 14.0).abs() < 1e-4);
        assert_eq!(burst.cmd_states[0].timer, 1);

        // Target velocity 0x10: `velocity += vec3 * mul`.
        let mut target = make_test_bullet(0, 0, PLAYFIELD_X + 100.0, PLAYFIELD_Y + 100.0, 0.0, 1.0);
        target.ex_flags = 0x10;
        target.cmd_states[1] = BulletCmdState {
            vec: [1.0, 0.0],
            duration: 5,
            ..Default::default()
        };
        update_bullet_commands(&mut target, 0.0, 0.0, 2.0, None);
        assert!((target.vx - 3.0).abs() < 1e-4, "1.0 initial + 1.0 * 2.0 accel");

        // Target angle 0x20: angle/speed/velocity all scale by mul.
        let mut angle = make_test_bullet(0, 0, PLAYFIELD_X + 100.0, PLAYFIELD_Y + 100.0, 0.0, 1.0);
        angle.angle = 0.0;
        angle.speed = 1.0;
        angle.ex_flags = 0x20;
        angle.cmd_states[2] = BulletCmdState {
            speed: 0.25,
            angle: 0.5,
            duration: 5,
            ..Default::default()
        };
        update_bullet_commands(&mut angle, 0.0, 0.0, 2.0, None);
        assert!((angle.angle - 1.0).abs() < 1e-5);
        assert!((angle.speed - 1.5).abs() < 1e-5);
        let expected_mag = 1.5 * 2.0;
        assert!((angle.vx - 1.0f32.cos() * expected_mag).abs() < 1e-4);

        // Relative direction change 0x40 with loop boundary & resume speed.
        let mut turn = make_test_bullet(0, 0, PLAYFIELD_X + 100.0, PLAYFIELD_Y + 100.0, 0.0, 1.0);
        turn.angle = 0.0;
        turn.ex_flags = 0x40;
        turn.cmd_states[3] = BulletCmdState {
            angle: 0.5,
            speed: 3.0,
            duration: 4,
            max_times: 1,
            timer: 4,
            ..Default::default()
        };
        update_bullet_commands(&mut turn, 0.0, 0.0, 2.0, None);
        assert_eq!(turn.angle, 0.5);
        assert!((turn.vx - 0.5f32.cos() * 6.0).abs() < 1e-4);
        assert_eq!(turn.ex_flags & 0x40, 0);
        assert_eq!(turn.cmd_states[3].timer, 1);

        // Bounce 0x800 uses sprite bounds and mul for reflected velocity.
        let mut bounce = make_test_bullet(0, 0, PLAYFIELD_X + 395.0, PLAYFIELD_Y + 100.0, 0.0, 1.0);
        bounce.angle = 0.0;
        bounce.ex_flags = 0x800;
        bounce.cmd_states[4] = BulletCmdState {
            speed: 5.0,
            max_times: 5,
            ..Default::default()
        };
        update_bullet_commands(&mut bounce, 0.0, 0.0, 2.0, None);
        assert!((bounce.vx + 10.0).abs() < 1e-3);
        assert_eq!(bounce.cmd_states[4].duration, 1);
    }

    #[test]
    fn spawn_delay_gates_bounds_check_but_not_player_collision() {
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = PLAYFIELD_X + 100.0;
        player.y = PLAYFIELD_Y + 100.0;
        let mut b = make_test_bullet(0, 0, player.x, player.y, 0.0, 0.0);
        b.spawn_delay = 5;
        b.timer2 = 18;
        world.bullets.push(b);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 1);
        assert_eq!(
            world.bullets[0].spawn_state,
            BulletSpawnState::Despawn,
            "killbox collision still runs while spawnDelay skips bounds culling"
        );
    }

    #[test]
    fn stop_bullet_movement_zeroes_velocity_and_uses_template_base_sprite() {
        let mut world = world_with_sub(vec![]);
        let b = make_test_bullet(
            0,
            2,
            PLAYFIELD_X + 100.0,
            PLAYFIELD_Y + 100.0,
            0.0,
            3.0,
        );
        assert_eq!(b.sprite_id, 2);
        assert_eq!(b.base_sprite_id, 0);
        world.bullets.push(b);
        let mut player = Player::new(ShotType::ReimuA);
        player.pending_stop_bullet_movement = true;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        let b = &world.bullets[0];
        assert_eq!(b.vx, 0.0);
        assert_eq!(b.vy, 0.0);
        assert_eq!(b.speed, 0.0);
        assert_eq!(b.sprite_offset, 0);
        assert_eq!(b.sprite_id, 0, "StopBulletMovement uses baseSpriteIdx + 0");
    }

    #[test]
    fn bounce_command_reflects_the_bullet_off_the_wall() {
        // Command slot 0: type 0x800 (bounce on x), 5 bounces, resume speed 5.
        let init_cmd = ins(
            79,
            0,
            0,
            &[0, 0x800, 0, 5, 0, 5.0f32.to_bits() as i32, 0],
        );
        let mut pattern = bullet_ins(67, 0, 0, 1, 1, 5.0, 5.0, 0.0, 0.0);
        pattern.args.extend_from_slice(&0x800u32.to_le_bytes());

        let mut world = world_with_sub(vec![init_cmd, pattern]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 370.0;
        e.y = PLAYFIELD_Y + 200.0;
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        for _ in 0..8 {
            world.update(&mut player, &mut state, false, false);
        }

        assert_eq!(world.bullets.len(), 1, "a bouncing bullet must not despawn");
        assert!(
            world.bullets[0].vx < 0.0,
            "the bullet should have bounced back, vx was {}",
            world.bullets[0].vx
        );
    }

    #[test]
    fn set_sub_anm_assigns_and_clears_slots() {
        // ECL 97 (`ECL_SET_SUB_ANM`): slot 1 gets script 3, then is disabled
        // again next frame.
        let set = ins(97, 0, 0, &[1, 3]);
        let clear = ins(97, 1, 0, &[1, -1]);

        let mut world = world_with_sub(vec![set, clear]);
        world.enemies.push(enemy_running(0));

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);

        let vm = world.enemies[0].sub_vms[1]
            .as_ref()
            .expect("slot 1 should hold a VM");
        assert_eq!(vm.script_id, 3);
        assert!(world.enemies[0].sub_vms[0].is_none());

        world.update(&mut player, &mut state, false, false);
        assert!(
            world.enemies[0].sub_vms[1].is_none(),
            "`-1` should disable the slot"
        );
    }

    /// `ECL_SET_ANM` (95) used to re-lock `global_anm()` while `update` already
    /// held it, which deadlocked the whole game on the first enemy that set a
    /// sprite (in-game froze ~1s after the stage started). This test drives
    /// `update` on a watchdog timer: if the manager lock is ever taken twice on
    /// one thread again, it fails instead of hanging silently.
    #[test]
    fn set_anm_does_not_deadlock_the_update_loop() {
        let mut world = world_with_sub(vec![ins(95, 0, 0, &[3])]);
        world.enemies.push(enemy_running(0));

        let (tx, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let mut player = Player::new(ShotType::ReimuA);
            let mut state = GameState::default();
            for _ in 0..3 {
                world.update(&mut player, &mut state, false, false);
            }
            let _ = tx.send(world.enemies[0].vm.script_id);
        });

        let script_id = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("combat update deadlocked: global_anm() locked twice on one thread");
        assert_eq!(script_id, 3, "ECL_SET_ANM should select script 3");
        handle.join().expect("update thread panicked");
    }

    #[test]
    fn vec_from_angle_mag_splits_into_cos_and_sin() {
        // ECL 151: cos(angle)*mag into args[0], sin(angle)*mag into args[1].
        let angle = std::f32::consts::FRAC_PI_6;
        let world = world_with_sub(vec![ins(
            151,
            0,
            0,
            &[
                10004,
                10005,
                angle.to_bits() as i32,
                10.0f32.to_bits() as i32,
            ],
        )]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world);
        assert!(
            close(e.vars_f[0], angle.cos() * 10.0),
            "x component was {}",
            e.vars_f[0]
        );
        assert!(
            close(e.vars_f[1], angle.sin() * 10.0),
            "y component was {}",
            e.vars_f[1]
        );
    }

    #[test]
    fn set_vm_interrupts_write_the_anm_vms() {
        let world = world_with_subs(vec![vec![
            ins(128, 0, 0, &[7]),
            ins(129, 0, 12, &[1, 9]),
        ]]);
        let mut e = enemy_running(0);
        e.sub_vms[1] = Some(AnmVm::with_script("stg1enm.anm", 3));
        step_enemy(&mut e, &world);
        assert_eq!(e.vm.pending_interrupt, 7, "128 targets the primary VM");
        assert_eq!(
            e.sub_vms[1].as_ref().expect("sub vm 1").pending_interrupt,
            9,
            "129 targets vms[args[0]]"
        );
    }

    #[test]
    fn set_primary_vm_rot_z_writes_the_sprite_rotation() {
        let world = world_with_sub(vec![ins(
            150,
            0,
            0,
            &[std::f32::consts::FRAC_PI_2.to_bits() as i32],
        )]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world);
        assert!(close(e.vm.rotation[2], std::f32::consts::FRAC_PI_2));
    }

    #[test]
    fn rand_exit_angle_points_away_from_the_player_at_the_edge() {
        // ECL 155: with the player to the left of a centred enemy the random
        // angle points left (|angle| >= pi/2 after normalisation).
        let world = world_with_sub(vec![ins(155, 0, 0, &[10004])]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 192.0;
        e.y = PLAYFIELD_Y + 200.0;
        step_enemy_at(&mut e, &world, PLAYFIELD_X + 100.0, PLAYFIELD_Y + 200.0);
        let a = e.vars_f[0];
        assert!(a.is_finite(), "exit angle was {a}");
        assert!(
            a.abs() >= std::f32::consts::FRAC_PI_2,
            "angle {a} should point away from the player"
        );
    }

    #[test]
    fn periodic_callback_runs_its_sub_every_n_frames() {
        let world = world_with_subs(vec![
            vec![ins(144, 0, 0, &[2, 1])],
            vec![ins(4, 0, 0, &[10001, 42])],
        ]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world); // arms the callback
        assert_eq!(e.vars_i[1], 0);
        step_enemy(&mut e, &world); // counter = 1
        assert_eq!(e.vars_i[1], 0);
        step_enemy(&mut e, &world); // counter = 2 -> runs sub 1
        assert_eq!(e.vars_i[1], 42, "the periodic sub should have run");
    }

    #[test]
    fn no_stack_ret_turns_sub_calls_into_tail_calls() {
        let world = world_with_subs(vec![
            vec![ins(130, 0, 0, &[1]), ins(41, 0, 0, &[1])],
            vec![ins(4, 0, 0, &[10000, 7])],
        ]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world);
        assert_eq!(e.vars_i[0], 7);
        assert!(
            e.call_stack.is_empty(),
            "ECL_SET_NO_STACK_RET must not push a return frame"
        );
        assert_eq!(e.sub_id, Some(1), "control stays in the tail-called sub");
    }

    #[test]
    fn remove_bullets_radius_spawns_point_bullet_items() {
        // Frame 0 spawns one bullet at the enemy; frame 1 clears everything
        // within 40 px and turns it into an auto-collected point-bullet item.
        let mut world = world_with_sub(vec![
            bullet_ins(67, 0, 0, 1, 1, 0.5, 0.5, 0.0, 0.0),
            ins(143, 1, 12, &[40.0f32.to_bits() as i32]),
        ]);
        let mut e = enemy_running(0);
        e.x = 192.0;
        e.y = 120.0;
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 50.0;
        player.y = 400.0;
        let mut state = GameState::default();

        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 1, "frame 0 spawns one bullet");
        world.update(&mut player, &mut state, false, false);
        assert!(world.bullets.is_empty(), "the radius clears the bullet");
        assert!(
            world
                .items
                .iter()
                .any(|i| i.kind == ItemKind::PointBullet
                    && i.state == ItemState::AutoCollect),
            "the cleared bullet must become an auto-collected point-bullet item"
        );
    }

    #[test]
    fn ecl_spawn_items_and_point_items_scatter_the_full_count() {
        let mut world = world_with_sub(vec![
            ins(119, 0, 0, &[3]),
            ins(154, 0, 12, &[2]),
        ]);
        let mut e = enemy_running(0);
        e.x = 192.0;
        e.y = 120.0;
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        player.x = 50.0;
        player.y = 400.0;
        let mut state = GameState::default();

        world.update(&mut player, &mut state, false, false);

        assert_eq!(world.items.len(), 5, "3 power drops + 2 point items");
        let kinds: Vec<ItemKind> = world.items.iter().map(|i| i.kind).collect();
        assert_eq!(
            kinds,
            vec![
                ItemKind::BigPower,
                ItemKind::Power,
                ItemKind::Power,
                ItemKind::Point,
                ItemKind::Point
            ]
        );
        assert!(world.items.iter().all(|i| {
            (i.x - 192.0).abs() <= 64.0 + 1e-4 && (i.y - 120.0).abs() <= 64.0 + 1e-4
        }));
        assert!(
            world.items.iter().any(|i| (i.x - 192.0).abs() > 0.01 || (i.y - 120.0).abs() > 0.01),
            "drops must use random ±64 scatter offsets"
        );
    }

    #[test]
    fn item_sprites_match_etama_item_scripts() {
        for kind in [
            ItemKind::Power,
            ItemKind::Point,
            ItemKind::BigPower,
            ItemKind::Bomb,
            ItemKind::FullPower,
            ItemKind::Life,
            ItemKind::PointBullet,
            ItemKind::Cherry,
            ItemKind::CherrySmall,
            ItemKind::Star,
        ] {
            let item = Item::new(kind, 0.0, 0.0);
            assert_eq!(
                item.sprite.script_id,
                crate::gamemanager::ITEM_ETAMA_SCRIPT_BASE + kind.id() as u32
            );
            assert!(item.sprite.z_write_disable);
        }
        // SpawnItem resets the script colour to white after execution.
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        world
            .items
            .push(Item::new(ItemKind::Star, 100.0, 100.0));
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.items[0].sprite.color, 0xffff_ffff);
        assert!(world.items[0].sprite_started);
    }

    #[test]
    fn spellcard_reduces_player_damage_and_updates_cherry_score() {
        let mut world = world_with_sub(vec![]);
        let mut e = CombatWorld::make_enemy(
            "stg1enm.anm",
            None,
            0,
            192.0,
            100.0,
            1000,
            0,
            1000,
        );
        e.hitbox = [24.0, 24.0, 12.0];
        world.enemies.push(e);
        if let Ok(mut g) = world.ecl_globals.lock() {
            g.spellcard_active = true;
        }
        let mut player = Player::new(ShotType::ReimuA);
        player.x = 192.0;
        player.y = 400.0;
        player.bullets.push(PlayerBullet::simple(192.0, 100.0, 0.0, 0.0, 14, false));
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);

        // `EnemyManager.cpp:860-866`: 14 -> 2 while a spellcard is active;
        // score is computed from the pre-reduction damage (14 / 5 * 10).
        assert_eq!(world.enemies[0].hp, 998);
        assert_eq!(state.score, 20);
        assert_eq!(state.cherry_plus, 10);
    }

    #[test]
    fn remove_all_enemies_scores_projectile_and_trail_items() {
        let mut world = world_with_sub(vec![]);
        let mut e = CombatWorld::make_enemy(
            "stg1enm.anm",
            None,
            0,
            120.0,
            100.0,
            100,
            0,
            100,
        );
        e.grazeable = true;
        e.trail_flags = 1;
        e.trail_count = 12;
        for (i, node) in e.enemy_history.iter_mut().take(12).enumerate() {
            node.pos = [120.0 + i as f32, 100.0, 0.0];
        }
        world.enemies.push(e);

        let score = world.remove_all_enemies(8000, 0);

        assert_eq!(world.enemies[0].hp, 0);
        // One item at the enemy + nodes 0 and 6 of the trail; score starts at
        // 2000 and increases by 30 per popped item (capped at 8000).
        assert_eq!(world.items.len(), 3);
        assert!(world
            .items
            .iter()
            .all(|i| i.kind == ItemKind::PointBullet && i.state == ItemState::AutoCollect));
        assert_eq!(score, 2000 + 2030 + 2060);
        assert_eq!(world.pending_popups.len(), 3);
        assert_eq!(world.pending_popups[0].value, 2000);
        assert_eq!(world.pending_popups[1].value, 2030);
        assert_eq!(world.pending_popups[2].value, 2060);
        assert_eq!(world.pending_popups[0].ring, 1);
        // Coordinates are playfield-local (`CreatePopup1` adds 32,16).
        assert_eq!(world.pending_popups[0].x, 120.0 - PLAYFIELD_X);
        assert_eq!(world.pending_popups[0].y, 100.0 - PLAYFIELD_Y);
    }

    #[test]
    fn item_collection_queues_ascii_manager_score_popups() {
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.sht_header = None;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 300.0;

        // Point item away from the PoC: white score popup at the item.
        let mut world = world_with_sub(vec![]);
        let mut state = GameState::default();
        world
            .items
            .push(Item::new(ItemKind::Point, player.x, player.y));
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.pending_popups.len(), 1);
        assert_eq!(
            state.replay_event_flags & crate::replay::replay_event::ITEM_COLLECTED,
            crate::replay::replay_event::ITEM_COLLECTED
        );
        let req = world.pending_popups[0];
        assert_eq!(req.ring, 1);
        assert_eq!(req.x, 192.0);
        assert!((req.y - 297.8).abs() < 0.05);
        assert_eq!(req.value as u64, state.score);
        assert_eq!(req.color, 0xffff_ffff);

        // Point bullet uses the 3-slot popup-2 ring.
        let mut world = world_with_sub(vec![]);
        let mut state = GameState {
            graze: 400,
            ..GameState::default()
        };
        world.items.push(Item::new(ItemKind::PointBullet, player.x, player.y));
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.pending_popups.len(), 1);
        let req = world.pending_popups[0];
        assert_eq!(req.ring, 2);
        assert_eq!(req.value, 400);
        assert_eq!(req.color, 0xffff_ffff);

        // Full power pops -1 (orange) then 1000 (white).
        let mut world = world_with_sub(vec![]);
        let mut state = GameState::default();
        world.items.push(Item::new(ItemKind::FullPower, player.x, player.y));
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.pending_popups.len(), 2);
        assert_eq!(world.pending_popups[0].value, -1);
        assert_eq!(world.pending_popups[0].color, 0xffff_c0a0);
        assert_eq!(world.pending_popups[1].value, 1000);
        assert_eq!(world.pending_popups[1].color, 0xffff_ffff);

        // Max-power SmallPower uses the full-power bonus table popup.
        let mut world = world_with_sub(vec![]);
        let mut state = GameState {
            power: 128,
            ..GameState::default()
        };
        world.items.push(Item::new(ItemKind::Power, player.x, player.y));
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.pending_popups.len(), 1);
        assert_eq!(world.pending_popups[0].value, 20);
        assert_eq!(world.pending_popups[0].color, 0xffff_ffff);
    }

    #[test]
    fn item_poc_border_spawning_and_framerate_match_item_manager_cpp() {
        // BORDER_ACTIVE drains items even if GameState::border_timer is 0.
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.border_state = BorderState::Active;
        player.sht_header = None;
        player.x = 300.0;
        player.y = 300.0;
        world.items.push(Item::new(ItemKind::Point, 100.0, 100.0));
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.items[0].state, ItemState::AutoCollect);
        assert!(world.items[0].auto_collect);

        // During PLAYER_STATE_SPAWNING, auto-collect items fall instead of
        // homing (`ItemManager.cpp:154-168`).
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Spawning;
        player.sht_header = None;
        player.x = 300.0;
        player.y = 300.0;
        let mut item = Item::new(ItemKind::Point, 100.0, 100.0);
        item.state = ItemState::AutoCollect;
        item.vx = 0.0;
        item.vy = 0.0;
        world.items.push(item);
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.items[0].state, ItemState::Default);
        assert!((world.items[0].vy + 0.47).abs() < 1e-4);
        assert_eq!(world.items[0].x, 100.0);

        // `g_Supervisor.effectiveFramerateMultiplier` scales item movement
        // and gravity (`ItemManager.cpp:180,189`).
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.sht_header = None;
        player.x = 1000.0;
        player.y = 1000.0;
        world.effective_framerate_multiplier = 2.0;
        world.items.push(Item::new(ItemKind::Point, 100.0, 100.0));
        world.update(&mut player, &mut state, false, false);
        assert!((world.items[0].y - 95.6).abs() < 1e-4);
        assert!((world.items[0].vy + 2.14).abs() < 1e-4);
    }

    #[test]
    fn random_item_drops_follow_spawn_and_table_indices() {
        let mut world = world_with_sub(vec![]);
        world.random_item_spawn_idx = 0;
        world.random_item_table_idx = 7;
        let mut e = CombatWorld::make_enemy(
            "stg1enm.anm",
            None,
            0,
            192.0,
            100.0,
            100,
            0,
            100,
        );
        e.item_drop = -1;
        e.hp = 0;
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();

        world.update(&mut player, &mut state, false, false);

        assert_eq!(world.items.len(), 1);
        assert_eq!(world.items[0].kind, ItemKind::Cherry);
        assert_eq!(world.random_item_spawn_idx, 1);
        assert_eq!(world.random_item_table_idx, 8);
    }

    #[test]
    fn item_collect_box_uses_item_collect_radius_and_poc() {
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.sht_header = None;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 100.0;
        let mut state = GameState {
            power: 128,
            ..GameState::default()
        };
        world
            .items
            .push(Item::new(ItemKind::Point, player.x + 21.0, player.y));

        world.update(&mut player, &mut state, false, false);
        assert!(world.items.is_empty(), "item inside the 22px grab box is collected");
        assert_eq!(state.point_items, 1);
        assert_eq!(state.score, 50_000, "PoC point item awards 50,000");

        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.sht_header = None;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 100.0;
        let mut state = GameState {
            power: 64,
            ..GameState::default()
        };
        world
            .items
            .push(Item::new(ItemKind::Point, player.x + 23.0, player.y));
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.items.len(), 1, "just outside the grab box is not collected");
    }

    #[test]
    fn items_update_before_bullets_so_pickups_survive_same_frame_death() {
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.invuln_timer = 0;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 300.0;
        world
            .items
            .push(Item::new(ItemKind::CherrySmall, player.x, player.y));
        world.bullets.push(make_test_bullet(
            0,
            0,
            player.x,
            player.y,
            0.0,
            0.0,
        ));
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(player.player_state, PlayerState::Dead);
        assert!(
            state.cherry > 0,
            "item collision runs before lethal bullets in the same frame"
        );
    }

    #[test]
    fn max_power_items_use_full_power_bonus_sequence() {
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.sht_header = None;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 300.0;
        let mut state = GameState {
            power: 128,
            ..GameState::default()
        };
        world
            .items
            .push(Item::new(ItemKind::Power, player.x, player.y));
        world
            .items
            .push(Item::new(ItemKind::Power, player.x, player.y));

        world.update(&mut player, &mut state, false, false);
        assert!(world.items.is_empty());
        // g_FullPowerScoreBonus[1] + [2] = 20 + 30.
        assert_eq!(state.power_item_count_for_score, 2);
        assert_eq!(state.score, 50);
        assert_eq!(state.subrank, 2);
    }

    #[test]
    fn reaching_max_power_despawns_power_items_and_clears_bullets() {
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.sht_header = None;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 300.0;
        let mut state = GameState {
            power: 127,
            ..GameState::default()
        };
        world
            .items
            .push(Item::new(ItemKind::Power, player.x, player.y));
        world
            .items
            .push(Item::new(ItemKind::BigPower, player.x + 60.0, player.y));
        world.bullets.push(make_test_bullet(
            0,
            0,
            PLAYFIELD_X + 50.0,
            PLAYFIELD_Y + 50.0,
            0.0,
            0.0,
        ));

        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.power, 128);
        assert!(
            world
                .items
                .iter()
                .any(|i| i.kind == ItemKind::Cherry),
            "remaining power items become cherries"
        );
        assert!(world.bullets.is_empty(), "AUTOCOLLECT clear removes bullets immediately");
        assert!(world
            .items
            .iter()
            .any(|i| i.kind == ItemKind::PointBullet && i.state == ItemState::AutoCollect));
    }

    #[test]
    fn move_random_items_interpolate_for_sixty_frames() {
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.sht_header = None;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        let mut item = Item::new(ItemKind::Point, 100.0, 100.0);
        item.state = ItemState::MoveRandom;
        item.vx = 100.0;
        item.vy = 100.0;
        item.target_x = 200.0;
        item.target_y = 200.0;
        world.items.push(item);

        for _ in 0..60 {
            world.update(&mut player, &mut state, false, false);
        }
        assert_eq!(world.items[0].state, ItemState::MoveRandom);
        assert_eq!(world.items[0].timer, 60);
        assert!((world.items[0].x - 199.3).abs() < 2.0);
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.items[0].state, ItemState::Default);
        assert_eq!(world.items[0].vx, 0.0);
    }

    #[test]
    fn point_bullet_and_cherry_items_award_cherry_values() {
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.sht_header = None;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 300.0;
        player.bomb_timer = 10;
        player.is_bombing = true;
        let mut state = GameState {
            graze: 400,
            ..GameState::default()
        };
        world
            .items
            .push(Item::new(ItemKind::PointBullet, player.x, player.y));
        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.score, 100, "bombing point bullet scores 100");
        assert_eq!(state.cherry, 10);
        assert_eq!(state.cherry_plus, 10);

        // Sakuya B focused clears `isBombing` while `bombInfo.isInUse` stays
        // true: score uses the graze formula but the cherry branch still
        // alternates on `isInUse` (`ItemManager.cpp:392-418`).
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::SakuyaB);
        player.player_state = PlayerState::Alive;
        player.sht_header = None;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 300.0;
        player.bomb_timer = 10;
        player.is_bombing = false;
        let mut state = GameState {
            graze: 400,
            ..GameState::default()
        };
        world
            .items
            .push(Item::new(ItemKind::PointBullet, player.x, player.y));
        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.score, 400, "isBombing=false uses graze-based score");
        assert_eq!(state.cherry, 10);
        assert_eq!(state.cherry_plus, 10);

        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.sht_header = None;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 300.0;
        let mut state = GameState::default();
        world
            .items
            .push(Item::new(ItemKind::CherrySmall, player.x, player.y));
        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.cherry, 100);
        assert_eq!(state.cherry_plus, 30);
    }

    #[test]
    fn bullet_graze_uses_player_box_and_score_graze_rules() {
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.sht_header = None;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 300.0;

        // timer2 < 16 disables CheckGraze; the bullet only runs killbox.
        let mut world = world_with_sub(vec![]);
        let mut b = make_test_bullet(0, 0, player.x + 20.0, player.y, 0.0, 0.0);
        b.timer2 = 15;
        world.bullets.push(b);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.graze, 0);
        assert_eq!(state.score, 0);
        assert!(world.bullets[0].active);

        // timer2 >= 16 grazes at the 35 px graze box but not the 4 px hitbox.
        let mut world = world_with_sub(vec![]);
        let mut b = make_test_bullet(0, 0, player.x + 20.0, player.y, 0.0, 0.0);
        b.timer2 = 16;
        world.bullets.push(b);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.graze, 1);
        assert_eq!(state.score, 2_000);
        assert_eq!(state.subrank, 6);
        // No border active: ScoreGraze does not add cherry or cherryPlus.
        assert_eq!(state.cherry, 0);
        assert_eq!(state.cherry_plus, 0);
        assert!(world.bullets[0].grazed);
        assert!(world.bullets[0].active);
        assert!(world
            .ecl_globals
            .lock()
            .is_ok_and(|g| g.graze_bonus_score == 2500));

        // While bombing graze count is not incremented, but score still is.
        let mut world = world_with_sub(vec![]);
        let mut b = make_test_bullet(0, 0, player.x + 20.0, player.y, 0.0, 0.0);
        b.timer2 = 16;
        world.bullets.push(b);
        player.bomb_timer = 10;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.graze, 0);
        assert_eq!(state.score, 2_000);
        player.bomb_timer = 0;

        // Border active: focused graze raises cherryMax/cherry by 30.
        let mut world = world_with_sub(vec![]);
        let mut b = make_test_bullet(0, 0, player.x + 20.0, player.y, 0.0, 0.0);
        b.timer2 = 16;
        world.bullets.push(b);
        player.player_state = PlayerState::Border;
        player.border_state = BorderState::Active;
        player.focused = true;
        let mut state = GameState {
            cherry: 1_000,
            cherry_max: 50_000,
            ..GameState::default()
        };
        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.cherry, 1_030);
        assert_eq!(state.cherry_max, 50_030);
    }

    #[test]
    fn enemy_template_defaults_and_end_of_frame_timer_match_cpp() {
        let e = CombatWorld::make_enemy("stg1enm.anm", None, 0, 100.0, 100.0, 10, 0, 100);
        assert_eq!(e.hitbox, [12.0, 12.0, 12.0]);
        assert!(e.contact_damage);
        assert_eq!((e.vx, e.vy, e.speed, e.angle), (0.0, 0.0, 0.0, 0.0));
        let props = e.bullet_props.expect("template bullet props");
        assert_eq!((props.sound_idx, props.sound_override), (7, 25));

        let mut world = world_with_sub(vec![]);
        let mut e = enemy_running(0);
        e.sub_id = None;
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.enemies[0].timer, 1, "timer advances once at frame end");
    }

    #[test]
    fn enemy_contact_uses_scaled_boxes_and_loses_ten_life() {
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.invuln_timer = 0;
        let mut e = enemy_running(0);
        e.sub_id = None;
        e.contact_damage = true;
        e.shootable = true;
        e.hitbox = [30.0, 30.0, 0.0];
        e.hp = 100;
        e.x = player.x;
        e.y = player.y;
        world.enemies.push(e);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(player.player_state, PlayerState::Dead);
        assert_eq!(world.enemies[0].hp, 90, "regular body contact costs 10 life");

        // Projectile enemies graze every 6 frames and do not lose life;
        // their killbox still hurts the player.
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.invuln_timer = 0;
        let mut e = enemy_running(0);
        e.sub_id = None;
        e.contact_damage = true;
        e.shootable = true;
        e.grazeable = true;
        e.hitbox = [30.0, 30.0, 0.0];
        e.hp = 100;
        e.timer = 6; // timer is tested before the end-of-frame increment
        e.x = player.x;
        e.y = player.y;
        world.enemies.push(e);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(player.player_state, PlayerState::Dead);
        assert_eq!(world.enemies[0].hp, 100, "projectile contact does not lose life");
        assert_eq!(state.graze, 1);
        assert_eq!(state.score, 2_000);
    }

    #[test]
    fn begin_spellcard_initializes_capture_state_and_drains_score() {
        // idx 0 => 2,000,000; timerCallbackThreshold 600 => 10 + 10 = 20
        // divisor => scoreDrainRate 100,000.
        let mut world = world_with_sub(vec![
            ins(114, 0, 0, &[600]),
            ins(90, 0, 12, &[0]),
        ]);
        let mut e = enemy_running(0);
        e.is_boss = true;
        e.boss_id = 0;
        e.hp = 10_000;
        e.ecl_globals = world.ecl_globals.clone();
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();

        world.update(&mut player, &mut state, false, false);
        {
            let g = world.ecl_globals.lock().expect("globals");
            assert!(g.spellcard_active);
            assert!(!g.spellcard_failed);
            assert!(g.spellcard_capturing);
            assert_eq!(g.spellcard_idx, 0);
            assert_eq!(g.spellcard_score_drain_rate, 100_000);
            assert_eq!(g.spellcard_capture_score, 2_000_000);
            assert_eq!(g.graze_bonus_score, 0);
            assert_eq!(g.spellcard_timer, 1);
        }
        assert!(world.enemies[0].spellcard.is_some());
        let (event_idx, portrait, _event_name, _raw_name) = world
            .pending_spellcard_begin
            .take()
            .expect("BeginSpellcard CATK event");
        assert_eq!(event_idx, 0);
        assert_eq!(portrait, 0);

        // One more frame: 2,000,000 - 100,000 / 60 = 1,998,333 -> rounded to
        // the nearest lower multiple of 10 => 1,998,330.
        world.update(&mut player, &mut state, false, false);
        let g = world.ecl_globals.lock().expect("globals");
        assert_eq!(g.spellcard_capture_score, 1_998_330);
        assert_eq!(g.spellcard_timer, 2);
    }

    #[test]
    fn spellcard_end_awards_capture_bonus_and_clears_bullets() {
        let mut world = world_with_sub(vec![
            ins(114, 0, 0, &[600]),
            ins(90, 0, 12, &[0]),
            ins(91, 1, 24, &[]),
        ]);
        let mut e = enemy_running(0);
        e.is_boss = true;
        e.boss_id = 0;
        e.hp = 10_000;
        e.ecl_globals = world.ecl_globals.clone();
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();

        // Frame 1: BeginSpellcard.
        world.update(&mut player, &mut state, false, false);
        // Add a bullet before the EndSpellcard frame.
        world
            .bullets
            .push(make_test_bullet(0, 0, PLAYFIELD_X + 100.0, PLAYFIELD_Y + 100.0, 0.0, 0.0));

        // Frame 2: EndSpellcard => DespawnBullets(8000,true)=2000 +
        // RemoveAllEnemies(8000,2000) + capture score 2,000,000.
        world.update(&mut player, &mut state, false, false);
        assert!(!world.ecl_globals.lock().expect("globals").spellcard_active);
        assert_eq!(world.bullets.len(), 1);
        assert_eq!(world.bullets[0].spawn_state, BulletSpawnState::Despawn);
        assert_eq!(state.spell_cards_captured, 1);
        assert_eq!(state.score, 2_002_000);
        assert_eq!(world.items.len(), 1);
        assert_eq!(world.items[0].kind, ItemKind::PointBullet);
        assert_eq!(world.pending_popups.len(), 1);
        assert_eq!(world.pending_popups[0].value, 2000);
        assert_eq!(world.pending_gui_bonus_score, Some(2000));
        assert_eq!(world.pending_gui_spellcard_bonus, Some(2_000_000));
        assert_eq!(world.pending_spellcard_capture, Some((0, 2_000_000)));
    }

    #[test]
    fn spellcard_bomb_and_timer_failure_paths() {
        // Bomb during a spellcard clears capture state and marks usedBomb.
        let mut world = world_with_sub(vec![
            ins(114, 0, 0, &[600]),
            ins(90, 0, 12, &[0]),
            ins(91, 2, 24, &[]),
        ]);
        let mut e = enemy_running(0);
        e.is_boss = true;
        e.boss_id = 0;
        e.hp = 10_000;
        e.ecl_globals = world.ecl_globals.clone();
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);

        world.update(&mut player, &mut state, true, false);
        {
            let g = world.ecl_globals.lock().expect("globals");
            assert!(g.spellcard_active);
            assert!(g.spellcard_used_bomb);
            assert!(!g.spellcard_capturing);
            assert_eq!(g.spellcard_capture_score, 0);
        }
        // End on frame 3 (time 2): clears bullets/enemies but grants no capture
        // bonus and does not increment the captured counter.
        world.update(&mut player, &mut state, false, false);
        assert!(!world.ecl_globals.lock().expect("globals").spellcard_active);
        assert_eq!(state.spell_cards_captured, 0);
        assert_eq!(state.score, 0);

        // Timeout callback: non-survival timer callback fails the spellcard,
        // removes bullets, and applies the 25% cherry penalty (multiple of 10).
        let mut world = world_with_subs(vec![vec![]]);
        let mut e = enemy_running(0);
        e.is_boss = true;
        e.boss_id = 0;
        e.timer = 2;
        e.timer_cb_threshold = 2;
        e.ecl_globals = world.ecl_globals.clone();
        world.enemies.push(e);
        if let Ok(mut g) = world.ecl_globals.lock() {
            g.spellcard_active = true;
            g.spellcard_capturing = true;
            g.spellcard_capture_score = 123_450;
            g.spellcard_idx = 0;
        }
        world
            .bullets
            .push(make_test_bullet(0, 0, PLAYFIELD_X + 100.0, PLAYFIELD_Y + 100.0, 0.0, 0.0));
        let mut state = GameState {
            cherry: 1000,
            ..GameState::default()
        };
        world.update(&mut player, &mut state, false, false);
        let g = world.ecl_globals.lock().expect("globals");
        assert!(g.spellcard_failed);
        assert!(!g.spellcard_capturing);
        assert_eq!(g.spellcard_capture_score, 0);
        assert_eq!(state.cherry, 750); // 1000 - 250
        assert_eq!(world.bullets.len(), 1);
        assert_eq!(world.bullets[0].spawn_state, BulletSpawnState::Despawn);
    }

    #[test]
    fn despawn_bullets_scores_and_spawns_items_and_popups() {
        let mut world = world_with_sub(vec![]);
        for (i, x) in [100.0f32, 120.0, 140.0].into_iter().enumerate() {
            let mut b = make_test_bullet(
                0,
                0,
                PLAYFIELD_X + x,
                PLAYFIELD_Y + 80.0,
                0.0,
                0.0,
            );
            b.timer2 = i as i32;
            world.bullets.push(b);
        }
        world.lasers.push(EnemyLaser {
            id: 1,
            x: PLAYFIELD_X + 200.0,
            y: PLAYFIELD_Y + 100.0,
            angle: 0.0,
            speed: 0.0,
            start_offset: 0.0,
            end_offset: 100.0,
            start_length: 100.0,
            width: 16.0,
            target_width: 16.0,
            timer: 0,
            timer_sub: 0.0,
            start_time: 0,
            duration: 100,
            end_time: 10,
            hitbox_start_time: 0,
            hitbox_end_time: 100,
            flags: 0,
            hide_warning: 0,
            state: LaserState::Active,
            sprite: 0,
            sprite_offset: 0,
            color: 0xffff_ffff,
            grazed: false,
            active: true,
        });
        let score = world.despawn_bullets(8000, true);
        assert_eq!(score, 2000 + 2020 + 2040);
        assert_eq!(world.bullets.len(), 3);
        assert!(world
            .bullets
            .iter()
            .all(|b| b.spawn_state == BulletSpawnState::Despawn));
        assert_eq!(world.lasers.len(), 1);
        assert_eq!(world.lasers[0].state, LaserState::Despawning);
        assert_eq!(world.lasers[0].timer, 0);
        assert_eq!(world.lasers[0].width, 16.0);
        assert_eq!(world.lasers[0].hitbox_end_time, 0);
        // 3 bullets + laser origin + offsets 0/32/64/96 (duplicating origin
        // at startOffset 0, as in the C++) = 8 items.
        assert_eq!(world.items.len(), 8);
        assert!(world
            .items
            .iter()
            .all(|i| i.kind == ItemKind::PointBullet && i.state == ItemState::AutoCollect));
        assert_eq!(world.pending_popups.len(), 3);
        assert_eq!(world.pending_popups[0].value, 2000);
        assert_eq!(world.pending_popups[2].value, 2040);
    }

    #[test]
    fn enemy_hit_sets_one_frame_damage_tint_then_clears() {
        let mut world = world_with_subs(vec![vec![]]);
        let mut e = enemy_running(0);
        e.x = 180.0;
        e.y = 120.0;
        e.hp = 500;
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        player.x = 1000.0;
        player.y = 1000.0;
        player
            .bullets
            .push(PlayerBullet::simple(180.0, 120.0, 0.0, 0.0, 10, false));
        let mut state = GameState::default();

        world.update(&mut player, &mut state, false, false);
        assert!(world.enemies[0].hp < 500);
        assert!(world.enemies[0].use_color2);
        assert_eq!(world.enemies[0].damage_tint_timer, 1);

        // No new bullet: the timer decrements and the flash clears.
        world.update(&mut player, &mut state, false, false);
        assert!(!world.enemies[0].use_color2);
        assert_eq!(world.enemies[0].damage_tint_timer, 0);
    }

    #[test]
    fn boss_death_outside_spellcard_clears_bullets_and_minions() {
        let mut world = world_with_subs(vec![vec![]]);
        let mut boss = enemy_running(0);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.hp = 0;
        boss.shootable = true;
        boss.death_mode = 0;
        boss.score_value = 0;
        boss.item_drop = -2;
        boss.ecl_globals = world.ecl_globals.clone();
        world.enemies.push(boss);
        world
            .bullets
            .push(make_test_bullet(0, 0, PLAYFIELD_X + 100.0, PLAYFIELD_Y + 100.0, 0.0, 0.0));
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.score, 2000);
        assert_eq!(world.bullets.len(), 1);
        assert_eq!(world.bullets[0].spawn_state, BulletSpawnState::Despawn);
        assert_eq!(world.items.len(), 1);
    }

    #[test]
    fn bullet_oob_uses_sprite_bounds_and_128_frame_hysteresis_for_commands() {
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();

        // A 16x8 pellet centered 12 px past the right edge (center-x - w/2 =
        // 388 > 384) is out of bounds and dies immediately without commands.
        let x = PLAYFIELD_X + PLAYFIELD_W + 12.0;
        world
            .bullets
            .push(make_test_bullet(0, 0, x, PLAYFIELD_Y + 100.0, 0.0, 0.0));
        world.update(&mut player, &mut state, false, false);
        assert!(world.bullets.is_empty(), "plain OOB bullet despawns immediately");

        // With a bounce command bit active it survives 128 OOB frames.
        let mut b = make_test_bullet(0, 0, x, PLAYFIELD_Y + 100.0, 0.0, 0.0);
        b.ex_flags = 0x400;
        b.cmd_states[4].max_times = 999;
        b.cmd_states[4].speed = 0.0;
        world.bullets.push(b);
        for frame in 1..=127 {
            world.update(&mut player, &mut state, false, false);
            assert_eq!(world.bullets.len(), 1, "still alive at OOB frame {frame}");
            assert_eq!(world.bullets[0].out_of_bounds_time, frame);
        }
        world.update(&mut player, &mut state, false, false);
        assert!(world.bullets.is_empty(), "dies on the 128th OOB frame");
    }

    #[test]
    fn bomb_cancel_region_converts_bullets_to_items() {
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 300.0;
        player.spawn_cancel_region_circle(player.x, player.y, 64.0, 0.0, 5, 8);
        world.bullets.push(make_test_bullet(
            0,
            0,
            player.x + 50.0,
            player.y,
            0.0,
            0.0,
        ));

        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 1);
        assert_eq!(world.bullets[0].spawn_state, BulletSpawnState::Despawn);
        assert!(world
            .items
            .iter()
            .any(|i| i.kind == ItemKind::CherrySmall && i.state == ItemState::AutoCollect));

        // `moreFlags & 0x1000` bullets survive bomb cancellation.
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 300.0;
        player.spawn_cancel_region_circle(player.x, player.y, 64.0, 0.0, 5, 6);
        let mut bullet = make_test_bullet(0, 0, player.x, player.y - 100.0, 0.0, 0.0);
        bullet.more_flags = 0x1000;
        world.bullets.push(bullet);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 1, "bomb-resistant bullet survives");
    }

    #[test]
    fn hidden_lets_player_shots_through() {
        let mut world = world_with_subs(vec![vec![]]);
        let mut e = enemy_running(0);
        e.hidden = true;
        e.hp = 100;
        let (ex, ey) = (e.x, e.y);
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        player.x = 1000.0;
        player.y = 1000.0;
        player.bullets.push(PlayerBullet::simple(ex, ey, 0.0, 0.0, 50, false));

        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(
            world.enemies[0].hp, 100,
            "player shots pass through a no-collision enemy"
        );
    }

    #[test]
    fn despawn_on_oob_can_be_disabled() {
        let mut world = world_with_subs(vec![vec![]]);
        let mut stays = enemy_running(0);
        stays.stays_offscreen = true;
        stays.is_in_bounds = true;
        stays.y = PLAYFIELD_Y + PLAYFIELD_H + 500.0;
        let mut dies = enemy_running(0);
        dies.is_in_bounds = true;
        dies.y = PLAYFIELD_Y + PLAYFIELD_H + 500.0;
        // An enemy that has never entered the playfield is not despawned.
        let mut offscreen_spawn = enemy_running(0);
        offscreen_spawn.y = PLAYFIELD_Y + PLAYFIELD_H + 500.0;
        world.enemies.push(stays);
        world.enemies.push(dies);
        world.enemies.push(offscreen_spawn);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(
            world.enemies.iter().filter(|e| e.active).count(),
            2,
            "the in-bounds enemy despawns out of bounds"
        );
        assert!(
            world.enemies[0].stays_offscreen && world.enemies[0].active,
            "flags.staysOffscreen (opcode 137) keeps the enemy alive"
        );
        assert!(!world.enemies[1].active, "the in-bounds enemy became inactive");
        assert!(!world.enemies[2].is_in_bounds && world.enemies[2].active);
        assert_eq!(
            state.replay_event_flags & crate::replay::replay_event::ENEMY_KILLED,
            crate::replay::replay_event::ENEMY_KILLED
        );
    }

    #[test]
    fn get_boss_int_reads_the_other_enemy() {
        let mut read = ins(43, 0, 0, &[10000, 10027, 0]);
        read.param_mask = 1 << 1; // args[1] is a variable id (LIFE)
        let mut world = world_with_subs(vec![vec![read], vec![]]);

        let mut boss = enemy_running(0);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.hp = 777;
        boss.sub_id = None;
        world.enemies.push(boss);
        world.enemies.push(enemy_running(0));

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(
            world.enemies[1].vars_i[0], 777,
            "ECL_GET_BOSS_INT copies bosses[0].life into the caller"
        );
    }

    #[test]
    fn freeze_ecl_during_bomb_skips_the_script() {
        let mut world = world_with_sub(vec![ins(4, 0, 0, &[10000, 9])]);
        let mut e = enemy_running(0);
        e.freeze_ecl_during_bombs = true;
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        player.bomb_timer = 60;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.enemies[0].vars_i[0], 0, "the ECL script must not run");
        assert_eq!(world.enemies[0].timer, 0, "the timer increment is undone");
    }

    #[test]
    fn stage_clears_when_timeline_finishes_and_boss_exits() {
        use crate::enemyscript::EclTimelineInstr;

        let mut world = world_with_sub(vec![ins(1, 0, 0, &[])]);
        if let Some(ecl) = world.ecl.as_mut() {
            ecl.timelines.push(vec![EclTimelineInstr {
                time: 0,
                arg0: 0,
                opcode: 12, // WAIT_FOR_BOSS(0)
                size: 8,
                args: vec![],
            }]);
        }

        let mut boss = enemy_running(0);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.hp = 500;
        world.enemies.push(boss);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();

        // Frame 0: boss exits via ECL_DELETE (opcode 1) without hp <= 0.
        world.update(&mut player, &mut state, false, false);
        assert!(world.enemies.iter().all(|e| !e.active));

        // Frame 1: WAIT_FOR_BOSS advances past end of timeline, clearing the stage.
        world.update(&mut player, &mut state, false, false);
        assert!(world.stage_cleared);
        assert_eq!(world.clear_timer, 149);
    }

    #[test]
    fn pending_run_interrupt_dispatches_boss_sub() {
        // Sub 0 installs interrupt slot 2 -> sub 1 and waits; sub 1 sets var 0 = 42.
        let mut world = world_with_subs(vec![
            vec![ins(108, 0, 0, &[1, 2]), ins(45, 0, 0, &[999])],
            vec![ins(4, 0, 0, &[10000, 42])],
        ]);
        let mut boss = enemy_running(0);
        boss.is_boss = true;
        boss.boss_id = 0;
        world.enemies.push(boss);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.enemies[0].vars_i[0], 0);
        assert_eq!(world.enemies[0].wait_timer, 998);

        // Armed externally (e.g. timeline opcode 10 or ECL_SET_BOSS_RUN_INTERRUPT 145).
        world.enemies[0].run_interrupt = 2;
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.enemies[0].run_interrupt, -1);
        assert_eq!(world.enemies[0].vars_i[0], 42);
    }

    fn make_test_bullet(
        bullet_type: i32,
        sprite_offset: i32,
        x: f32,
        y: f32,
        angle: f32,
        speed: f32,
    ) -> EnemyBullet {
        let (anm_entry, base, _) = bullet_type_layout(bullet_type);
        let sprite_id = base + sprite_offset;
        EnemyBullet {
            x,
            y,
            local_x: x - PLAYFIELD_X,
            local_y: y - PLAYFIELD_Y,
            vx: angle.cos() * speed,
            vy: angle.sin() * speed,
            angle,
            speed,
            radius: 6.0,
            bullet_type,
            anm_entry,
            sprite_offset,
            sprite_id,
            base_sprite_id: base,
            color: 0xffff_ffff,
            grazed: false,
            active: true,
            commands: [BulletCommand::default(); 6],
            cmd_states: [BulletCmdState::default(); 5],
            cur_cmd: 0,
            sound_idx: -1,
            ex_flags: 0,
            more_flags: 0,
            timer2: 0,
            timer2_sub: 0.0,
            spawn_delay: 0,
            spawn_state: BulletSpawnState::Normal,
            spawn_timer: 0,
            spawn_timer_sub: 0.0,
            vm: AnmVm::default(),
            spawn_vm: None,
            despawn_vm: None,
            state2: 0,
            out_of_bounds_time: 0,
            slot: 0,
        }
    }

    #[test]
    fn ex_turn_bullets_and_split_backwards_replace_matching_bullets() {
        // EX 2: turns nearby sprite_offset == 2 bullets into 2 new bullets + shake/pulse
        let mut world = world_with_sub(vec![ins(121, 0, 0, &[2, 0])]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 192.0;
        e.y = PLAYFIELD_Y + 150.0;
        world.enemies.push(e);
        world
            .bullets
            .push(make_test_bullet(1, 2, PLAYFIELD_X + 200.0, PLAYFIELD_Y + 150.0, 0.0, 1.0));
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 2, "EX 2 replaces 1 bullet with 2");
        assert!(!world.screen_pulses.is_empty(), "EX 2(0) registers a pulse");

        // EX 6: mode 0 matches sprite_offset == 6 and spawns 4 + 2 + 1 = 7 bullets on Normal
        let mut world2 = world_with_sub(vec![ins(121, 0, 0, &[6, 0])]);
        world2.enemies.push(enemy_running(0));
        world2
            .bullets
            .push(make_test_bullet(3, 6, PLAYFIELD_X + 180.0, PLAYFIELD_Y + 180.0, 0.0, 2.0));
        world2.update(&mut player, &mut state, false, false);
        assert_eq!(world2.bullets.len(), 7, "EX 6(0) spawns 7 backward bullets on Normal");
    }

    #[test]
    fn ex_youmu_game_speed_and_curve_redirect() {
        let mut world = world_with_sub(vec![
            ins(121, 0, 0, &[10, 4]),  // YoumuSetGameSpeed(4)
            ins(121, 1, 12, &[11, 1]), // YoumuRestoreGameSpeed
        ]);
        world.enemies.push(enemy_running(0));
        // Arrowhead bullet (type 6, offset 2 -> sprite_id 98)
        world
            .bullets
            .push(make_test_bullet(6, 2, PLAYFIELD_X + 192.0, PLAYFIELD_Y + 150.0, 0.0, 4.0));
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert!((world.effective_framerate_multiplier - 0.25).abs() < 1e-5);
        assert_eq!(world.bullets[0].sprite_id, 111, "arrowheads turn white during slow-mo");
        assert!((world.bullets[0].vx - 1.0).abs() < 1e-5);

        // With live `gameSpeed = 0.25` from EX 10(4), `ecl_time` advances from 0
        // to 1 across 4 slow frames (`0.25 * 4 = 1.0`), so `t=1` (EX 11) runs on
        // the 5th update.
        for _ in 0..3 {
            world.update(&mut player, &mut state, false, false);
            assert!((world.effective_framerate_multiplier - 0.25).abs() < 1e-5);
        }
        world.update(&mut player, &mut state, false, false);
        assert!((world.effective_framerate_multiplier - 1.0).abs() < 1e-5);
        assert_eq!(world.bullets[0].sprite_id, 98, "arrowheads restore original sprite");
        assert!((world.bullets[0].vx - 4.0).abs() < 1e-5);
    }

    #[test]
    fn enemy_target_selection_and_homing_update_match_cpp() {
        let mut world = CombatWorld::new(1);
        world.ecl = None;
        let mut state = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        let mut player = Player::new(ShotType::ReimuA);
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 380.0;
        player.bullets.push(PlayerBullet::simple(
            player.x,
            player.y - 20.0,
            0.0,
            -10.0,
            10,
            true,
        ));

        // Two non-boss enemies: `EnemyManager.cpp:922-925` keeps the one with
        // the larger y (lowest on screen) for homing shots.
        let mut upper = CombatWorld::make_enemy(
            "stg1enm.anm",
            None,
            0,
            player.x + 80.0,
            PLAYFIELD_Y + 120.0,
            100,
            0,
            500,
        );
        upper.hitbox = [0.0, 0.0, 0.0];
        let mut lower = CombatWorld::make_enemy(
            "stg1enm.anm",
            None,
            0,
            player.x - 80.0,
            PLAYFIELD_Y + 220.0,
            100,
            0,
            500,
        );
        lower.hitbox = [0.0, 0.0, 0.0];
        world.enemies = vec![upper, lower];
        let _ = world.update(&mut player, &mut state, false, false);
        assert_eq!(
            player.position_of_last_enemy_hit,
            [player.x - 80.0, world.enemies[1].y]
        );

        // `UpdateHomingBullet` steers toward `positionOfLastEnemyHit`.
        let before_vy = player.bullets[0].vy;
        player.update_shots();
        assert!(
            player.bullets[0].vy > before_vy,
            "homing bullet must turn toward the recorded target below it"
        );
        assert!(player.bullets[0].vx < 0.0);
    }

    #[test]
    fn float_var_ids_accept_f32_encoding() {
        let mut e = enemy_running(0);
        let mut state = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();
        // Mirror `ecldata1.ecl` sub 3 instructions [6..=8]:
        // op 9 writes var 10004.0f and 10005.0f, op 54 reads both via param_mask 0b1100.
        let ecl = EclFile {
            sub_count: 1,
            timeline_count: 0,
            timelines: Vec::new(),
            subs: vec![vec![
                EclInstr {
                    byte_offset: 0,
                    time: 0,
                    id: 9,
                    size: 24,
                    difficulty_mask: 0xff,
                    param_mask: 1,
                    args: [
                        10004.0f32.to_le_bytes(),
                        0.13f32.to_le_bytes(),
                        1.5f32.to_le_bytes(),
                    ]
                    .concat(),
                },
                EclInstr {
                    byte_offset: 24,
                    time: 0,
                    id: 9,
                    size: 24,
                    difficulty_mask: 0xff,
                    param_mask: 1,
                    args: [
                        10005.0f32.to_le_bytes(),
                        0.8f32.to_le_bytes(),
                        1.2f32.to_le_bytes(),
                    ]
                    .concat(),
                },
                EclInstr {
                    byte_offset: 48,
                    time: 0,
                    id: 54,
                    size: 28,
                    difficulty_mask: 0xff,
                    param_mask: 0b1100,
                    args: [
                        0i32.to_le_bytes(),
                        0i32.to_le_bytes(),
                        10004.0f32.to_le_bytes(),
                        10005.0f32.to_le_bytes(),
                    ]
                    .concat(),
                },
            ]],
        };
        CombatWorld::run_enemy_ecl(
            &mut e, &ecl, "stg1enm.anm", None, 200.0, 350.0, &mut state, &mut rng, &mut out, &[], false,
        1.0,
        0.49,
        );
        assert!(
            e.speed < 5.0,
            "enemy speed must come from var 10005, not literal 10005.0 (got {})",
            e.speed
        );
        assert!(e.speed >= 1.2 && e.speed <= 2.1);
    }

    #[test]
    fn ecl_set_float_and_bullet_patterns_decode_f32_var_ids() {
        let mut e = enemy_running(0);
        let mut state = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();

        // Mirrors Stage 1 sub 4: int vars count1=3,count2=2; float var 10005.0f
        // = 1.5; opcode 64 reads 10005.0f through paramMask bit 4.
        let ecl = EclFile {
            sub_count: 1,
            timeline_count: 0,
            timelines: Vec::new(),
            subs: vec![vec![
                EclInstr {
                    byte_offset: 0,
                    time: 0,
                    id: 4,
                    size: 20,
                    difficulty_mask: 0xff,
                    param_mask: 1,
                    args: [10001i32.to_le_bytes(), 3i32.to_le_bytes()].concat(),
                },
                EclInstr {
                    byte_offset: 20,
                    time: 0,
                    id: 4,
                    size: 20,
                    difficulty_mask: 0xff,
                    param_mask: 1,
                    args: [10002i32.to_le_bytes(), 2i32.to_le_bytes()].concat(),
                },
                EclInstr {
                    byte_offset: 40,
                    time: 0,
                    id: 5,
                    size: 20,
                    difficulty_mask: 0xff,
                    param_mask: 1,
                    args: [10005.0f32.to_le_bytes(), 1.5f32.to_le_bytes()].concat(),
                },
                EclInstr {
                    byte_offset: 60,
                    time: 60,
                    id: 64,
                    size: 44,
                    difficulty_mask: 0xff,
                    param_mask: 0b0001_1100,
                    args: [
                        0x0006_0001i32.to_le_bytes(),
                        10001i32.to_le_bytes(),
                        10002i32.to_le_bytes(),
                        10005.0f32.to_le_bytes(),
                        1.0f32.to_le_bytes(),
                        0.0f32.to_le_bytes(),
                        std::f32::consts::FRAC_PI_4.to_le_bytes(),
                        516i32.to_le_bytes(),
                    ]
                    .concat(),
                },
            ]],
        };
        for _ in 0..61 {
            CombatWorld::run_enemy_ecl(
                &mut e, &ecl, "stg1enm.anm", None, 200.0, 350.0, &mut state, &mut rng,
                &mut out, &[], false,
            1.0,
            0.49,
            );
        }
        assert!((e.vars_f[1] - 1.5).abs() < 1e-5, "opcode 5 must resolve 10005.0f");
        assert_eq!(out.new_bullets.len(), 3 * 2);
        assert!(out.new_bullets.iter().any(|b| b.speed > 1.0), "stage 1 spread shots must move");
    }

    #[test]
    fn ecl_rand_sign_opcodes_apply_their_magnitude_argument() {
        let mut e = enemy_running(0);
        let mut state = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        let mut rng = Rng::new(7);
        let mut out = EclStepOutputs::default();
        let ecl = EclFile {
            sub_count: 1,
            timeline_count: 0,
            timelines: Vec::new(),
            subs: vec![vec![
                EclInstr {
                    byte_offset: 0,
                    time: 0,
                    id: 10,
                    size: 20,
                    difficulty_mask: 0xff,
                    param_mask: 1,
                    args: [10000i32.to_le_bytes(), 5i32.to_le_bytes()].concat(),
                },
                EclInstr {
                    byte_offset: 20,
                    time: 0,
                    id: 11,
                    size: 20,
                    difficulty_mask: 0xff,
                    param_mask: 1,
                    args: [10004.0f32.to_le_bytes(), 0.25f32.to_le_bytes()].concat(),
                },
            ]],
        };
        CombatWorld::run_enemy_ecl(
            &mut e, &ecl, "stg1enm.anm", None, 200.0, 350.0, &mut state, &mut rng, &mut out,
            &[], false,
        1.0,
        0.49,
        );
        assert_eq!(e.vars_i[0].abs(), 5);
        assert!((e.vars_f[0].abs() - 0.25).abs() < 1e-6);
    }

    #[test]
    fn ecl_set_boss_health_139_does_not_overwrite_boss_life() {
        let mut boss = CombatWorld::make_enemy("stg1enm.anm", None, 0, 200.0, 100.0, 100, 0, 0);
        let mut state = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();
        let ecl = EclFile {
            sub_count: 1,
            timeline_count: 0,
            timelines: Vec::new(),
            subs: vec![vec![
                EclInstr {
                    byte_offset: 0,
                    time: 0,
                    id: 110,
                    size: 16,
                    difficulty_mask: 0xff,
                    param_mask: 0,
                    args: 10000i32.to_le_bytes().to_vec(),
                },
                EclInstr {
                    byte_offset: 16,
                    time: 0,
                    id: 139,
                    size: 16,
                    difficulty_mask: 0xff,
                    param_mask: 0,
                    args: 0i32.to_le_bytes().to_vec(),
                },
            ]],
        };
        boss.sub_id = Some(0);
        boss.is_boss = true;
        boss.boss_id = 0;
        let views = Vec::new();
        CombatWorld::run_enemy_ecl(
            &mut boss, &ecl, "stg1enm.anm", None, 200.0, 350.0, &mut state, &mut rng, &mut out, &views, false,
        1.0,
        0.49,
        );
        assert_eq!(boss.hp, 10000);
        assert_eq!(boss.max_hp, 10000);
    }

    #[test]
    fn timeline_opcode_10_does_not_freeze_and_opcode_12_waits_for_boss() {
        use crate::enemyscript::EclTimelineInstr;
        let mut world = CombatWorld::new(1);
        world.ecl = Some(EclFile {
            sub_count: 0,
            timeline_count: 1,
            subs: Vec::new(),
            timelines: vec![vec![
                EclTimelineInstr {
                    time: 0,
                    opcode: 10,
                    size: 16,
                    arg0: 0,
                    args: [0i32.to_le_bytes(), 2i32.to_le_bytes()].concat(),
                },
                EclTimelineInstr {
                    time: 1,
                    opcode: 12,
                    size: 16,
                    arg0: 0,
                    args: vec![0u8; 8],
                },
            ]],
        });
        let mut boss = CombatWorld::make_enemy("stg1enm.anm", None, 0, PLAYFIELD_X + 192.0, PLAYFIELD_Y + 100.0, 1000, 0, 0);
        boss.is_boss = true;
        boss.boss_id = 0;
        world.enemies.push(boss);

        // Opcode 10 must NOT set pending_msg.
        let mut state = GameState::default();
        world.step_ecl_timeline(false, &mut state, None);
        assert!(world.pending_msg.is_none());
        assert_eq!(world.enemies[0].run_interrupt, 2);

        // Opcode 12 holds the timeline while boss 0 is active.
        world.step_ecl_timeline(false, &mut state, None);
        assert_eq!(world.timeline_idx, 1);

        // Once boss 0 is gone, opcode 12 advances past it.
        world.enemies[0].active = false;
        world.step_ecl_timeline(false, &mut state, None);
        assert_eq!(world.timeline_idx, 2);
    }

    #[test]
    fn timeline_opcode_11_sets_player_power_from_arg0() {
        use crate::enemyscript::EclTimelineInstr;
        let mut world = world_with_sub(vec![]);
        if let Some(ecl) = world.ecl.as_mut() {
            ecl.timelines.push(vec![EclTimelineInstr {
                time: 0,
                arg0: 128,
                opcode: 11,
                size: 8,
                args: vec![],
            }]);
        }
        let mut state = GameState::default();
        assert_eq!(state.power, 0);
        world.step_ecl_timeline(false, &mut state, None);
        assert_eq!(state.power, 128);
    }

    #[test]
    fn timeline_random_spawns_match_player_movement_area_and_consume_z_rng() {
        use crate::enemyscript::EclTimelineInstr;
        let mut world = world_with_sub(vec![]);
        if let Some(ecl) = world.ecl.as_mut() {
            ecl.timelines.push(vec![EclTimelineInstr {
                time: 0,
                arg0: 0,
                opcode: 4,
                size: 32,
                args: [
                    (-990.0f32).to_le_bytes(),
                    (-990.0f32).to_le_bytes(),
                    (-990.0f32).to_le_bytes(),
                    1000i32.to_le_bytes(),
                    0i32.to_le_bytes(),
                    500i32.to_le_bytes(),
                ]
                .concat(),
            }]);
        }
        let mut expected = world.rng;
        let ex = expected.get_random_f32_in_range(368.0);
        let ey = expected.get_random_f32_in_range(416.0);
        let ez = expected.get_random_f32_in_range(800.0);
        let mut state = GameState::default();
        world.step_ecl_timeline(false, &mut state, None);
        assert_eq!(world.enemies.len(), 1);
        let e = &world.enemies[0];
        assert!((e.x - (PLAYFIELD_X + ex)).abs() < 1e-4);
        assert!((e.y - (PLAYFIELD_Y + ey)).abs() < 1e-4);
        assert!((e.z - ez).abs() < 1e-4);
        assert_eq!(e.hp, 1000);
        assert_eq!(e.score_value, 500);
        assert_eq!(world.rng.seed, expected.seed);
        assert_eq!(world.rng.generation_count, expected.generation_count);

        // Opcodes 0..3 never randomize sentinel positions or consume RNG.
        let mut fixed = world_with_sub(vec![]);
        if let Some(ecl) = fixed.ecl.as_mut() {
            ecl.timelines.push(vec![EclTimelineInstr {
                time: 0,
                arg0: 0,
                opcode: 2,
                size: 16,
                args: [
                    (-990.0f32).to_le_bytes(),
                    (-990.0f32).to_le_bytes(),
                ]
                .concat(),
            }]);
        }
        let before_seed = fixed.rng.seed;
        let before_gen = fixed.rng.generation_count;
        fixed.step_ecl_timeline(false, &mut state, None);
        assert_eq!(fixed.rng.seed, before_seed);
        assert_eq!(fixed.rng.generation_count, before_gen);
        assert_eq!(fixed.enemies.len(), 1);
        assert!(fixed.enemies[0].mirror);
        assert!(fixed.enemies[0].x < PLAYFIELD_X);
    }

    #[test]
    fn ecl_set_boss_health_emits_gui_segment_updates_and_set_life_clears() {
        let mut boss = CombatWorld::make_enemy("stg1enm.anm", None, 0, 200.0, 100.0, 100, 0, 0);
        boss.is_boss = true;
        boss.boss_id = 0;
        let mut state = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();
        let ecl = EclFile {
            sub_count: 1,
            timeline_count: 0,
            timelines: Vec::new(),
            subs: vec![vec![
                EclInstr {
                    byte_offset: 0,
                    time: 0,
                    id: 110,
                    size: 16,
                    difficulty_mask: 0xff,
                    param_mask: 0,
                    args: 1000i32.to_le_bytes().to_vec(),
                },
                EclInstr {
                    byte_offset: 16,
                    time: 0,
                    id: 139,
                    size: 28,
                    difficulty_mask: 0xff,
                    param_mask: 0,
                    args: [
                        1i32.to_le_bytes(),
                        250i32.to_le_bytes(),
                        500i32.to_le_bytes(),
                        0x00ab_cdefi32.to_le_bytes(),
                    ]
                    .concat(),
                },
            ]],
        };
        boss.sub_id = Some(0);
        CombatWorld::run_enemy_ecl(
            &mut boss,
            &ecl,
            "stg1enm.anm",
            None,
            200.0,
            350.0,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            false,
        1.0,
        0.49,
        );
        assert_eq!(boss.hp, 1000);
        assert_eq!(boss.max_hp, 1000);
        assert_eq!(
            out.boss_health_ops,
            vec![
                BossHealthOp::ClearSegments,
                BossHealthOp::Set {
                    idx: 1,
                    eased: 0.25,
                    health: 0.5,
                    color: 0x00ab_cdef,
                },
            ]
        );
    }

    #[test]
    fn timeline_msgread_adds_character_dialogue_offset() {
        use crate::enemyscript::EclTimelineInstr;
        use crate::gamemanager::ShotType;

        for (shot, expected) in [
            (ShotType::ReimuA, 0),
            (ShotType::MarisaB, 10),
            (ShotType::SakuyaA, 20),
        ] {
            let mut world = world_with_sub(vec![]);
            if let Some(ecl) = world.ecl.as_mut() {
                ecl.timelines.push(vec![EclTimelineInstr {
                    time: 0,
                    arg0: 0,
                    opcode: 8,
                    size: 8,
                    args: vec![],
                }]);
            }
            let mut state = GameState {
                shot_type: shot,
                ..GameState::default()
            };
            world.step_ecl_timeline(false, &mut state, None);
            assert_eq!(world.pending_msg, Some(expected));
        }
    }

    #[test]
    fn boss_death_mode_consumes_kill_and_runs_death_callback() {
        let mut world = world_with_subs(vec![vec![], vec![]]);
        let mut boss = enemy_running(0);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.hp = 0;
        boss.shootable = true;
        boss.takes_damage = true;
        boss.death_mode = 3; // ENEMY_DEATH_BOSS
        boss.death_cb_sub = Some(1);
        boss.death_anm = [0, 3, 0];
        boss.bullet_rank_speed = [0.7, -0.7];
        world.enemies.push(boss);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        let boss = &world.enemies[0];
        assert!(boss.active, "dying boss stays alive for its death callback");
        assert_eq!(boss.hp, 1);
        assert!(!boss.takes_damage);
        assert_eq!(boss.death_mode, 0);
        assert_eq!(boss.sub_id, Some(1));
        assert_eq!(boss.death_cb_sub, None);
        assert_eq!(
            boss.bullet_rank_speed,
            [-0.5, 0.5],
            "death callback resets bullet rank params like EnemyManager.cpp:1022"
        );
    }

    #[test]
    fn midboss_score_only_death_runs_callback_and_does_not_die_again() {
        let mut world = world_with_subs(vec![vec![], vec![]]);
        let mut boss = enemy_running(0);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.hp = 0;
        boss.shootable = true;
        boss.death_mode = 1; // ENEMY_DEATH_SCORE_ONLY
        boss.death_cb_sub = Some(1);
        boss.score_value = 100_000;
        world.enemies.push(boss);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        let boss = &world.enemies[0];
        assert_eq!(state.score, 100_000);
        assert!(!boss.shootable);
        assert_eq!(boss.hp, 0);
        assert_eq!(
            state.replay_event_flags & crate::replay::replay_event::ENEMY_KILLED,
            crate::replay::replay_event::ENEMY_KILLED
        );
        assert_eq!(boss.sub_id, Some(1));
        assert_eq!(boss.death_cb_sub, None);
    }

    #[test]
    fn ex_yuyuko_butterflies_count_transform_and_spawn_enemies() {
        // EX 18 counts light-blue butterflies (type 8, offset 4 -> sprite_id 124),
        // EX 17 turns them into enemies running sub_id + 1 and clears other butterflies.
        let mut world = world_with_subs(vec![
            vec![
                ins(121, 0, 0, &[18, 0]),
                ins(121, 1, 12, &[17, 0]),
            ],
            vec![],
        ]);
        world.enemies.push(enemy_running(0));
        world.bullets.push(make_test_bullet(
            8,
            4,
            PLAYFIELD_X + 150.0,
            PLAYFIELD_Y + 120.0,
            0.5,
            1.0,
        ));
        world.bullets.push(make_test_bullet(
            8,
            1,
            PLAYFIELD_X + 200.0,
            PLAYFIELD_Y + 120.0,
            0.0,
            1.0,
        ));
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.enemies[0].vars_i[0], 1, "EX 18 counted 1 lblue butterfly");

        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 0, "EX 17 clears all butterfly bullets");
        assert_eq!(world.enemies.len(), 2, "EX 17 spawned 1 child enemy from the lblue butterfly");
        assert_eq!(world.enemies[1].sub_id, Some(1));
        assert!((world.enemies[1].vars_f[0] - 0.5).abs() < 1e-5);
        assert_eq!(
            world.enemies[1].ecl_time, 2,
            "EX 17 SpawnWithVars runs t=0 synchronously before the outer enemy loop ticks t=1"
        );
    }

    #[test]
    fn ex_laser_reflection_and_large_bullet_burst() {
        // EX 7 reflects bullet crossing laser[0] into shard (type 5)
        let mut world = world_with_sub(vec![ins(121, 0, 0, &[7, 0])]);
        let mut e = enemy_running(0);
        e.timer = 2; // ECL/EX sees the timer before the end-of-frame increment
        world.enemies.push(e);
        world.lasers.push(EnemyLaser {
            id: 1,
            x: PLAYFIELD_X + 100.0,
            y: PLAYFIELD_Y + 150.0,
            angle: 0.0,
            speed: 0.0,
            start_offset: 0.0,
            end_offset: 120.0,
            start_length: 120.0,
            width: 24.0,
            target_width: 24.0,
            timer: 0,
            timer_sub: 0.0,
            start_time: 0,
            duration: 100,
            end_time: 10,
            hitbox_start_time: 0,
            hitbox_end_time: 100,
            flags: 0,
            hide_warning: 0,
            state: LaserState::Active,
            sprite: 0,
            sprite_offset: 0,
            color: 0xffff_ffff,
            grazed: false,
            active: true,
        });
        world.bullets.push(make_test_bullet(
            1,
            3,
            PLAYFIELD_X + 150.0,
            PLAYFIELD_Y + 150.0,
            0.2,
            2.0,
        ));
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets[0].bullet_type, 5, "EX 7 converts reflected bullet to shard");
        assert_eq!(world.bullets[0].state2, 10);
        assert_eq!(world.bullets[0].radius, 4.0, "converted shard uses 4px graze box");
        assert_eq!(world.bullets[0].vm.script_id, 5, "converted bullet VM switches to shard script");

        // EX 12 bursts large bubble bullet (type 10, height 64 > 48) into 18 bullets on Normal
        let mut world2 = world_with_sub(vec![ins(121, 0, 0, &[12, 0])]);
        let mut e2 = enemy_running(0);
        e2.y = PLAYFIELD_Y + 150.0;
        world2.enemies.push(e2);
        world2.bullets.push(make_test_bullet(
            10,
            0,
            PLAYFIELD_X + 180.0,
            PLAYFIELD_Y + 150.0,
            0.0,
            1.0,
        ));
        world2.update(&mut player, &mut state, false, false);
        assert_eq!(world2.bullets.len(), 18, "EX 12 shatters large bullet into 18 on Normal");
    }

    #[test]
    fn bullet_spawn_script_table_matches_cpp_bullet_types() {
        assert_eq!(bullet_script_ids(0), (0, 18, 19, 20, 15));
        assert_eq!(bullet_script_ids(1), (1, 21, 22, 23, 16));
        assert_eq!(bullet_script_ids(6), (6, 21, 22, 23, 16));
        assert_eq!(bullet_script_ids(7), (7, 24, 24, 24, 17));
        assert_eq!(bullet_script_ids(9), (9, 24, 24, 24, 17));
        assert_eq!(bullet_script_ids(10), (0xa8, 0xaa, 0xaa, 0xaa, 0xa9));
        assert_eq!(
            bullet_spawn_duration(0, BulletSpawnState::SpawningFast),
            10
        );
        assert_eq!(
            bullet_spawn_duration(0, BulletSpawnState::SpawningNormal),
            16
        );
        assert_eq!(
            bullet_spawn_duration(0, BulletSpawnState::SpawningSlow),
            32
        );
        assert_eq!(
            bullet_spawn_duration(7, BulletSpawnState::SpawningFast),
            32
        );
        assert_eq!(
            bullet_spawn_duration(10, BulletSpawnState::SpawningSlow),
            24
        );
    }

    #[test]
    fn bullet_templates_tick_normal_and_spawn_vms_like_added_callback() {
        use crate::spriteengine::{AnmInstr, LoadedAnm};
        use std::collections::HashMap;
        fn instr(opcode: i16, time: i16, args: &[i32]) -> AnmInstr {
            let mut bytes = Vec::new();
            for a in args {
                bytes.extend_from_slice(&a.to_le_bytes());
            }
            AnmInstr {
                opcode,
                size: 8 + bytes.len() as u16,
                time,
                flags: 0,
                offset: 0,
                args: bytes,
            }
        }
        let mut mgr = AnmManager::new();
        let mut anm = LoadedAnm {
            name: "etama.anm".to_owned(),
            sprites: HashMap::new(),
            scripts: HashMap::new(),
            script_sprite_offsets: HashMap::new(),
            entries: Vec::new(),
            texture_ids: Vec::new(),
        };
        // Pellet normal: sprite 0, no autoRotate.
        anm.scripts.insert(0, vec![instr(3, 0, &[0]), instr(2, 0, &[])]);
        // Pellet fast spawn: sprite 141, waits until t=10 then exit-hide.
        anm.scripts
            .insert(18, vec![instr(3, 0, &[141]), instr(1, 10, &[])]);
        // Pellet donut: sprite 136, waits until t=12 then exit-hide.
        anm.scripts
            .insert(15, vec![instr(3, 0, &[136]), instr(1, 12, &[])]);
        // Rice normal: sprite 32, autoRotate = 1.
        anm.scripts.insert(
            2,
            vec![instr(3, 0, &[32]), instr(25, 0, &[1]), instr(2, 0, &[])],
        );
        mgr.loaded.insert("etama.anm".to_owned(), anm);

        let mut rng = Rng::new(1);
        let mut out = Vec::new();
        let mut props = CombatWorld::ex_bullet_props(Some(&mgr), 0, 2, 1, 1, 1.0, 0.0, 0.0, 0, 2);
        emit_bullet_props_at_capped(
            100.0,
            100.0,
            &props,
            0.0,
            0.0,
            1.0,
            Some(&mgr),
            &mut rng,
            &mut out,
            usize::MAX,
        );
        assert_eq!(out[0].vm.active_sprite_id, 0);
        assert_eq!(out[0].vm.auto_rotate, 0);
        let spawn = out[0].spawn_vm.as_ref().expect("fast spawn VM");
        assert_eq!(spawn.script_id, 18);
        assert_eq!(
            spawn.active_sprite_id, 142,
            "sprite 141 + g_BulletSpriteOffset16Px[2]"
        );
        assert!(!spawn.finished);
        let donut = out[0].despawn_vm.as_ref().expect("donut VM copied at spawn");
        assert_eq!(donut.script_id, 15);
        assert_eq!(
            donut.active_sprite_id, 137,
            "sprite 136 + g_BulletSpriteOffset16Px[2]"
        );
        assert!(!donut.finished);

        props.bullet_type = 2;
        props.sprite_offset = 0;
        props.sprite_id = 32;
        props.flags = 0;
        out.clear();
        emit_bullet_props_at_capped(
            100.0,
            100.0,
            &props,
            0.0,
            0.0,
            1.0,
            Some(&mgr),
            &mut rng,
            &mut out,
            usize::MAX,
        );
        assert_eq!(out[0].vm.auto_rotate, 1, "rice script sets autoRotate");
        assert!(out[0].vm.finished, "normal script executes ANM_EXIT");
        assert!(out[0].spawn_vm.is_none());
    }

    #[test]
    fn bullet_spawn_flags_delay_collision_until_spawn_finishes() {
        let mut world = world_with_sub(vec![]);
        let mut props = CombatWorld::ex_bullet_props(None, 0, 1, 1, 1, 2.0, 0.0, 0.0, 1, 2);
        props.flags = 2; // BULLET_SPAWNING_FAST
        let mut spawned = Vec::new();
        let anm_guard = crate::spriteengine::global_anm().lock().ok();
        emit_bullet_props_at_capped(
            PLAYFIELD_X + 100.0,
            PLAYFIELD_Y + 100.0,
            &props,
            PLAYFIELD_X + 100.0,
            PLAYFIELD_Y + 100.0,
            1.0,
            anm_guard.as_deref(),
            &mut world.rng,
            &mut spawned,
            usize::MAX,
        );
        drop(anm_guard);
        assert_eq!(spawned[0].spawn_state, BulletSpawnState::SpawningFast);
        assert!((spawned[0].x - (PLAYFIELD_X + 92.0)).abs() < 1e-4, "pulled back by 4 * vel");
        world.bullets = spawned;
        let mut player = Player::new(ShotType::ReimuA);
        player.x = PLAYFIELD_X + 96.0;
        player.y = PLAYFIELD_Y + 100.0;
        let mut state = GameState::default();
        // Run 9 frames: still spawning, must not hit player
        for _ in 0..9 {
            assert!(!world.update(&mut player, &mut state, false, false));
        }
        assert_eq!(world.bullets[0].spawn_state, BulletSpawnState::SpawningFast);
        // 10th frame finishes the 10-frame pellet fast script
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets[0].spawn_state, BulletSpawnState::Normal);
    }

    #[test]
    fn bullet_despawn_plays_donut_twelve_frames_and_moves_at_half_speed() {
        let mut world = world_with_sub(vec![]);
        let x0 = PLAYFIELD_X + 100.0;
        world
            .bullets
            .push(make_test_bullet(0, 0, x0, PLAYFIELD_Y + 100.0, 0.0, 2.0));
        let mut state = GameState::default();
        world.despawn_bullets(8000, true);
        assert_eq!(world.bullets[0].spawn_state, BulletSpawnState::Despawn);
        assert_eq!(world.bullets[0].x, x0);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        for frame in 1..=11 {
            world.update(&mut player, &mut state, false, false);
            assert_eq!(world.bullets.len(), 1, "still despawning at frame {frame}");
            assert_eq!(world.bullets[0].spawn_state, BulletSpawnState::Despawn);
            assert!((world.bullets[0].x - (x0 + frame as f32)).abs() < 1e-4);
        }
        world.update(&mut player, &mut state, false, false);
        assert!(world.bullets.is_empty(), "12-frame donut ends and retires slot");
    }

    #[test]
    fn screen_clear_time_suppresses_new_bullets_and_non_immune_lasers() {
        use crate::enemyscript::EclInstr;

        // ECL 67 spawns one bullet; with screenClearTime active it is dropped.
        let mut world = world_with_sub(vec![
            bullet_ins(67, 0, 0, 1, 1, 0.5, 0.5, 0.0, 0.0),
        ]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 100.0;
        e.y = PLAYFIELD_Y + 100.0;
        world.enemies.push(e);
        world.screen_clear_time = 5;
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 1);
        assert_eq!(
            world.bullets[0].spawn_state,
            BulletSpawnState::Despawn,
            "new bullets enter despawn while screenClearTime is active"
        );
        assert_eq!(world.screen_clear_time, 4, "decremented once per frame");

        // After the clear expires the pattern spawns normally.
        world.bullets.clear();
        world.screen_clear_time = 0;
        world.enemies[0].pc = 0;
        world.enemies[0].ecl_time = 0;
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 1);
        assert_eq!(world.bullets[0].spawn_state, BulletSpawnState::Normal);

        // lasers with flags & 4 survive RemoveAllBullets, others are cleared.
        let mut world = world_with_sub(vec![]);
        let mut laser = EnemyLaser {
            id: 1,
            x: PLAYFIELD_X + 100.0,
            y: PLAYFIELD_Y + 100.0,
            angle: 0.0,
            speed: 0.0,
            start_offset: 0.0,
            end_offset: 100.0,
            start_length: 100.0,
            width: 16.0,
            target_width: 16.0,
            timer: 0,
            timer_sub: 0.0,
            start_time: 10,
            duration: 100,
            end_time: 10,
            hitbox_start_time: 0,
            hitbox_end_time: 100,
            flags: 4,
            hide_warning: 0,
            state: LaserState::Active,
            sprite: 0,
            sprite_offset: 0,
            color: 0xffff_ffff,
            grazed: false,
            active: true,
        };
        world.lasers.push(laser.clone());
        laser.id = 2;
        laser.flags = 0;
        world.lasers.push(laser);
        world.cancel_all_bullets(&mut state);
        assert_eq!(world.lasers.len(), 2);
        assert_eq!(world.lasers[0].id, 1);
        assert_eq!(world.lasers[0].state, LaserState::Active);
        assert_eq!(world.lasers[1].id, 2);
        assert_eq!(world.lasers[1].state, LaserState::Despawning);
        assert_eq!(world.lasers[1].width, 16.0);
        assert_eq!(world.lasers[1].hitbox_end_time, 0);
        assert_eq!(world.screen_clear_time, 10);

        // An ECL laser spawn is skipped while screenClearTime is active.
        let args = [
            0i32, 0i32, 0i32, 0i32, 0i32, 0i32, 16.0f32.to_bits() as i32, 0i32, 60i32,
            10i32, 0i32, 60i32, 0i32,
        ];
        let mut world = world_with_sub(vec![EclInstr {
            byte_offset: 0,
            time: 0,
            id: 82,
            size: (12 + args.len() * 4) as i16,
            difficulty_mask: 0xff,
            param_mask: 0,
            args: args
                .iter()
                .flat_map(|a| a.to_le_bytes())
                .collect(),
        }]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 100.0;
        e.y = PLAYFIELD_Y + 100.0;
        world.enemies.push(e);
        world.screen_clear_time = 5;
        world.update(&mut player, &mut state, false, false);
        assert!(world.lasers.is_empty(), "laser suppressed during clear");
    }

    #[test]
    fn clear_for_msg_spawns_auto_items_and_clears_non_boss_enemies() {
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.bullets.push(make_test_bullet(
            0,
            0,
            PLAYFIELD_X + 100.0,
            PLAYFIELD_Y + 100.0,
            0.0,
            0.0,
        ));
        world.items.push(Item::new(ItemKind::Point, 50.0, 50.0));
        let mut e = enemy_running(0);
        e.grazeable = true;
        e.shootable = true;
        e.x = PLAYFIELD_X + 120.0;
        e.y = PLAYFIELD_Y + 120.0;
        world.enemies.push(e);
        world.clear_for_msg(&mut state);
        assert!(world.bullets.is_empty(), "message clear removes bullets immediately");
        assert_eq!(world.screen_clear_time, 10);
        assert!(world.items.iter().all(|i| i.state == ItemState::AutoCollect));
        assert!(world
            .items
            .iter()
            .any(|i| i.kind == ItemKind::PointBullet));
        assert_eq!(world.enemies[0].hp, 0);
    }

    #[test]
    fn ecl_clear_lasers_134_only_unlinks_enemy_slots() {
        use crate::enemyscript::EclInstr;
        let mut world = world_with_subs(vec![vec![EclInstr {
            byte_offset: 0,
            time: 0,
            id: 134,
            size: 12,
            difficulty_mask: 0xff,
            param_mask: 0,
            args: Vec::new(),
        }]]);
        let mut e = enemy_running(0);
        e.laser_ids[0] = 77;
        world.enemies.push(e);
        world.lasers.push(EnemyLaser {
            id: 77,
            x: PLAYFIELD_X + 100.0,
            y: PLAYFIELD_Y + 100.0,
            angle: 0.0,
            speed: 0.0,
            start_offset: 0.0,
            end_offset: 100.0,
            start_length: 100.0,
            width: 16.0,
            target_width: 16.0,
            timer: 0,
            timer_sub: 0.0,
            start_time: 0,
            duration: 100,
            end_time: 10,
            hitbox_start_time: 0,
            hitbox_end_time: 100,
            flags: 0,
            hide_warning: 0,
            state: LaserState::Active,
            sprite: 0,
            sprite_offset: 0,
            color: 0xffff_ffff,
            grazed: false,
            active: true,
        });
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.lasers.len(), 1, "global laser must keep existing");
        assert_eq!(world.enemies[0].laser_ids, [0; 32]);
    }

    #[test]
    fn screen_clear_uses_bullet_manager_item_type() {
        let mut world = world_with_sub(vec![]);
        world.bullet_item_type = ItemKind::Star;
        world.bullets.push(make_test_bullet(
            0,
            0,
            PLAYFIELD_X + 100.0,
            PLAYFIELD_Y + 100.0,
            0.0,
            0.0,
        ));
        let score = world.despawn_bullets(8000, true);
        assert_eq!(score, 2000);
        assert_eq!(world.items.len(), 1);
        assert_eq!(world.items[0].kind, ItemKind::Star);
    }

    #[test]
    fn enemy_movement_scales_with_effective_framerate_multiplier() {
        let mut world = world_with_subs(vec![vec![]]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 100.0;
        e.y = PLAYFIELD_Y + 100.0;
        e.move_mode = MoveMode::Axis;
        e.vx = 2.0;
        e.vy = -1.0;
        world.enemies.push(e);
        world.effective_framerate_multiplier = 2.0;
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert!((world.enemies[0].x - (PLAYFIELD_X + 104.0)).abs() < 1e-3);
        assert!((world.enemies[0].y - (PLAYFIELD_Y + 98.0)).abs() < 1e-3);

        // Polar angle/accel updates also scale (`EclManager.cpp:2022`).
        let mut world = world_with_subs(vec![vec![]]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 100.0;
        e.y = PLAYFIELD_Y + 100.0;
        e.move_mode = MoveMode::Polar;
        e.angle = 0.0;
        e.speed = 1.0;
        e.angular_vel = 0.5;
        e.accel = 0.25;
        world.enemies.push(e);
        world.effective_framerate_multiplier = 2.0;
        world.update(&mut player, &mut state, false, false);
        assert!((world.enemies[0].angle - 1.0).abs() < 1e-4);
        assert!((world.enemies[0].speed - 1.5).abs() < 1e-4);
    }

    #[test]
    fn bullet_spawn_and_laser_growth_scale_with_framerate_multiplier() {
        let mut world = world_with_sub(vec![bullet_ins(
            67,
            0,
            0,
            1,
            1,
            2.0,
            2.0,
            0.0,
            0.0,
        )]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 100.0;
        e.y = PLAYFIELD_Y + 100.0;
        world.enemies.push(e);
        world.effective_framerate_multiplier = 0.5;
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 1);
        let b = &world.bullets[0];
        assert!(((b.vx * b.vx + b.vy * b.vy).sqrt() - 1.0).abs() < 1e-4);

        let mut world = world_with_sub(vec![ins(
            82,
            0,
            0,
            &[
                0x0000_0001,
                0.0f32.to_bits() as i32,
                4.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                100.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                8.0f32.to_bits() as i32,
                10,
                10,
                10,
                0,
                10,
                0,
            ],
        )]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 100.0;
        e.y = PLAYFIELD_Y + 100.0;
        world.enemies.push(e);
        world.effective_framerate_multiplier = 0.5;
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.lasers.len(), 1);
        assert!((world.lasers[0].end_offset - 102.0).abs() < 1e-3);
    }

    #[test]
    fn ecl_spawn_effect_uses_default_bullet_colors() {
        let mut world = world_with_sub(vec![ins(
            100,
            0,
            0,
            &[
                5,
                1.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                0.0f32.to_bits() as i32,
                123.0f32.to_bits() as i32,
            ],
        )]);
        let old_effects = crate::effect::global_effects()
            .lock()
            .expect("effects")
            .effects
            .clone();
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 50.0;
        e.y = PLAYFIELD_Y + 60.0;
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        let slot = world.enemies[0].effects[0].expect("attached effect");
        {
            let fx = crate::effect::global_effects().lock().expect("effects");
            let effect = &fx.effects[slot];
            assert_eq!(
                effect.vm.color,
                crate::bullet::DEFAULT_BULLET_COLORS[5],
                "ECL_SPAWN_EFFECT uses g_BulletColor == g_DefaultBulletColors"
            );
            assert_eq!(effect.direction, [1.0, 0.0, 0.0]);
        }
        crate::effect::global_effects()
            .lock()
            .expect("effects")
            .effects = old_effects;
    }

    #[test]
    fn enemy_owned_effects_follow_post_move_position_and_active_flag() {
        let mut world = world_with_subs(vec![vec![]]);
        let old_effects = crate::effect::global_effects()
            .lock()
            .expect("effects")
            .effects
            .clone();
        let ctx = crate::effect::EffectCtx::default();
        let slot = {
            let mut fx = crate::effect::global_effects().lock().expect("effects");
            let mut rng = Rng::new(1);
            fx.spawn_effect(3, [0.0; 3], 1, 0xffff_ffff, &mut rng, &ctx, None)
                .expect("effect slot")
        };
        let mut e = enemy_running(0);
        e.sub_id = None;
        e.x = PLAYFIELD_X + 160.0;
        e.y = PLAYFIELD_Y + 100.0;
        e.vx = 16.0;
        e.vy = 0.0;
        e.effects[0] = Some(slot);
        e.effects_num = 1;
        e.effect_distance = 1.0;
        e.hidden = false;
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        let moved_x = world.enemies[0].x;
        {
            let fx = crate::effect::global_effects().lock().expect("effects");
            let effect = &fx.effects[slot];
            assert_eq!(moved_x, PLAYFIELD_X + 176.0);
            assert!((effect.emitter_pos[0] - (moved_x - PLAYFIELD_X)).abs() < 1e-4);
            assert!((effect.emitter_pos[1] - 100.0).abs() < 1e-4);
            assert!(effect.vm.active);
            assert!((effect.radius - 0.3).abs() < 1e-4);
            assert!((effect.angle_vel - std::f32::consts::PI / 100.0).abs() < 1e-6);
        }
        world.enemies[0].hidden = true;
        world.enemies[0].vx = 0.0;
        world.update(&mut player, &mut state, false, false);
        {
            let fx = crate::effect::global_effects().lock().expect("effects");
            assert!(!fx.effects[slot].vm.active);
        }
        crate::effect::global_effects()
            .lock()
            .expect("effects")
            .effects = old_effects;
    }

    #[test]
    fn spellcard_ring_follows_enemy_unless_custom_position_is_set() {
        let mut world = world_with_subs(vec![vec![]]);
        let ctx = crate::effect::EffectCtx::default();
        let slot = {
            let mut fx = crate::effect::global_effects().lock().expect("effects");
            let mut rng = Rng::new(1);
            fx.spawn_reserved_effect(
                25,
                [0.0, 0.0, 0.0],
                7,
                0,
                0xffff_ffff,
                &mut rng,
                &ctx,
                None,
            )
            .expect("special effect slot")
        };
        let old_effect = crate::effect::global_effects()
            .lock()
            .expect("effects")
            .effects[slot]
            .clone();
        let mut e = enemy_running(0);
        e.sub_id = None;
        e.x = PLAYFIELD_X + 160.0;
        e.y = PLAYFIELD_Y + 100.0;
        e.vx = 16.0;
        e.vy = 0.0;
        e.special_effect = Some(slot);
        e.custom_special_effect_pos = false;
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        {
            let fx = crate::effect::global_effects().lock().expect("effects");
            let pos = fx.effects[slot].pos;
            assert!((pos[0] - 11.0).abs() < 1e-4, "1/16 toward local x=176");
            assert!((pos[1] - 6.25).abs() < 1e-4, "1/16 toward local y=100");
        }
        crate::effect::global_effects().lock().expect("effects").effects[slot] = old_effect;
    }

    #[test]
    fn life_marker_wipes_minions_and_runs_non_dying_callbacks() {
        let mut world = world_with_subs(vec![vec![], vec![], vec![]]);
        let mut boss = enemy_running(0);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.hp = 40;
        boss.life_cb_thresholds[0] = 50;
        boss.life_cb_subs[0] = 1;
        let mut minion = enemy_running(0);
        minion.hp = 100;
        let mut special = enemy_running(0);
        special.hp = 100;
        special.shootable = false;
        special.death_cb_sub = Some(2);
        world.enemies.push(boss);
        world.enemies.push(minion);
        world.enemies.push(special);

        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.enemies[0].hp, 50, "boss life clamped to marker");
        assert_eq!(
            world.enemies.iter().filter(|e| e.active).count(),
            2,
            "regular minion was killed/removed"
        );
        let survivor = world
            .enemies
            .iter()
            .skip(1)
            .find(|e| e.active)
            .expect("non-dying minion survives");
        assert_eq!(survivor.hp, 0, "non-dying minion life zeroed");
        assert_eq!(survivor.death_cb_sub, None);
        assert_eq!(survivor.sub_id, Some(2));
        assert_eq!(survivor.pc, 0);
    }

    #[test]
    fn ecl_set_life_zero_kills_enemy_instead_of_clamping_to_one() {
        let mut world = world_with_sub(vec![ins(110, 0, 0, &[0])]);
        let mut e = enemy_running(0);
        e.hp = 50;
        e.max_hp = 50;
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert!(
            world.enemies.iter().all(|e| !e.active),
            "zero-life enemy dies normally"
        );
    }

    #[test]
    fn boss_zero_timer_reports_gui_spellcard_seconds() {
        let mut world = world_with_subs(vec![vec![]]);
        let mut boss = enemy_running(0);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.timer = 99;
        boss.timer_cb_threshold = 600;
        world.enemies.push(boss);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = 1000.0;
        player.y = 1000.0;
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        // HandleTimerCallback sees timer=99 before the end-of-frame increment:
        // (600 - 99) / 60 = 8.
        assert_eq!(world.spellcard_seconds_remaining, Some(8));
        world.enemies[0].timer_cb_threshold = -1;
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.spellcard_seconds_remaining, None);
    }

    #[test]
    fn extra_boss_bomb_invisibility_tracks_spellcard_delay() {
        let mut e = enemy_running(0);
        e.is_boss = true;
        e.boss_id = 0;
        e.ecl_globals = std::sync::Arc::default();
        if let Ok(mut g) = e.ecl_globals.lock() {
            g.spellcard_active = true;
            g.spellcard_idx = 118;
        }
        let ecl = EclFile {
            sub_count: 1,
            timeline_count: 0,
            timelines: Vec::new(),
            subs: vec![vec![]],
        };
        let mut state = GameState::new(Difficulty::Normal, ShotType::ReimuA, 7, false);
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();
        CombatWorld::run_enemy_ecl(
            &mut e,
            &ecl,
            "stg1enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            true,
        1.0,
        0.49,
        );
        assert!(e.invisible_on_bomb);
        assert_eq!(e.spellcard_delay_timer, 1);

        // First non-bomb frame consumes the linger delay but remains hidden.
        CombatWorld::run_enemy_ecl(
            &mut e,
            &ecl,
            "stg1enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            false,
        1.0,
        0.49,
        );
        assert!(e.invisible_on_bomb);
        assert_eq!(e.spellcard_delay_timer, 0);

        // Following frame clears the flag.
        CombatWorld::run_enemy_ecl(
            &mut e,
            &ecl,
            "stg1enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            false,
        1.0,
        0.49,
        );
        assert!(!e.invisible_on_bomb);

        // Spellcards before SPELLCARD_EX_BOSS_1 (118) never trigger it.
        e.invisible_on_bomb = false;
        if let Ok(mut g) = e.ecl_globals.lock() {
            g.spellcard_idx = 117;
        }
        CombatWorld::run_enemy_ecl(
            &mut e,
            &ecl,
            "stg1enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            true,
        1.0,
        0.49,
        );
        assert!(!e.invisible_on_bomb);
    }

    #[test]
    fn invisible_extra_boss_ignores_shots_and_contact_during_bomb() {
        let mut world = world_with_subs(vec![vec![]]);
        let mut boss = enemy_running(0);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.shootable = true;
        boss.contact_damage = true;
        boss.hitbox = [40.0, 40.0, 0.0];
        boss.hp = 100;
        boss.x = PLAYFIELD_X + 192.0;
        boss.y = PLAYFIELD_Y + 200.0;
        boss.ecl_globals = world.ecl_globals.clone();
        if let Ok(mut g) = world.ecl_globals.lock() {
            g.spellcard_active = true;
            g.spellcard_capturing = true;
            g.spellcard_idx = 118;
        }
        world.enemies.push(boss);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = crate::player::PlayerState::Alive;
        player.invuln_timer = 0;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 200.0;
        player.bomb_timer = 10;
        player
            .bullets
            .push(PlayerBullet::simple(player.x, player.y, 0.0, 0.0, 50, false));
        let mut state = GameState::new(Difficulty::Normal, ShotType::ReimuA, 7, false);
        world.update(&mut player, &mut state, false, false);
        assert!(world.enemies[0].invisible_on_bomb);
        assert_eq!(world.enemies[0].hp, 100, "shots pass through hidden boss");
        assert_eq!(
            player.player_state,
            crate::player::PlayerState::Alive,
            "hidden boss has no contact damage"
        );
    }

    #[test]
    fn boss_life_marker_opcode_126_adds_1800_total_play_time() {
        let ecl = EclFile {
            sub_count: 1,
            timeline_count: 0,
            timelines: Vec::new(),
            subs: vec![vec![ins(126, 0, 0, &[5])]],
        };
        let mut e = enemy_running(0);
        let mut state = GameState::default();
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();
        CombatWorld::run_enemy_ecl(
            &mut e,
            &ecl,
            "stg1enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            false,
        1.0,
        0.49,
        );
        assert_eq!(state.boss_life_markers, 5);
        assert_eq!(state.total_play_time, 1800);
    }

    #[test]
    fn enemy_vm_and_trail_draw_state_honors_offsets_rotation_and_fade() {
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 100.0;
        e.y = PLAYFIELD_Y + 200.0;
        e.angle = 0.5;
        e.vm.offset = [8.0, -4.0, 0.0];
        e.vm.rotation[2] = 0.25;
        e.vm.scale = [2.0, 3.0];
        e.vm.color = 0x80aa_bbcc;
        assert_eq!(
            enemy_primary_draw_state(&e),
            (e.x + 8.0, e.y - 4.0, 0.25, [2.0, 3.0], 0x80aa_bbcc)
        );
        e.rotate_sprite = true;
        assert_eq!(enemy_primary_draw_state(&e).2, 0.5);
        e.use_color2 = true;
        assert_eq!(enemy_primary_draw_state(&e).4, 0x80ff_80c0);

        // Sub-VM autoRotate uses +angle for slot 0 and -angle for slot 1.
        let mut vm = AnmVm::with_script("stg1enm.anm", 3);
        vm.offset = [1.0, 2.0, 0.0];
        vm.rotation[2] = 0.75;
        assert_eq!(enemy_sub_vm_draw_state(&e, 0, &vm).2, 0.75);
        vm.auto_rotate = 1;
        assert_eq!(enemy_sub_vm_draw_state(&e, 0, &vm).2, 0.5);
        assert_eq!(enemy_sub_vm_draw_state(&e, 1, &vm).2, -0.5);
        assert_eq!(enemy_sub_vm_draw_state(&e, 0, &vm).0, e.x + 1.0);

        // Trail ghost taper/alpha and ribbon alpha math.
        e.vm.color = 0x80ff_ffff;
        e.trail_flags = 2 | 4;
        let (scale, color) = enemy_trail_ghost_transform(&e, 8, 16);
        assert_eq!(scale[0], 1.0);
        assert_eq!((color >> 24) & 0xff, 0x40);
        assert_eq!(enemy_trail_ribbon_color(0x80ff_ffff, true, 8, 16), 0x40ff_ffff);
        assert_eq!(enemy_trail_ribbon_color(0x80ff_ffff, false, 8, 16), 0x80ff_ffff);
    }

    #[test]
    fn hold_fire_updates_bullet_props_without_emitting() {
        // `enemyscript.cpp:1209-1260`: opcode 75 (`holdFire`) suppresses
        // bullet emission on opcodes 64..=72 while still updating
        // `enemy.bullet_props` so a subsequent opcode 77 fires the new pattern.
        let mut world = world_with_subs(vec![vec![
            ins(75, 0, 0, &[]),
            bullet_ins(67, 0, 0, 5, 1, 2.0, 2.0, 0.0, 0.0),
            ins(76, 1, 0, &[]),
            ins(77, 1, 0, &[]),
        ]]);
        let mut e = enemy_running(0);
        e.hp = 100;
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();

        // Frame 0: holdFire suppresses immediate firing, but stores bullet_props.
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 0);
        let props = world.enemies[0]
            .bullet_props
            .expect("bullet_props must be updated even while holdFire is active");
        assert_eq!(props.count1, 5);

        // Frame 1: unhold + opcode 77 emits the newly configured 5-way pattern.
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 5);
    }

    #[test]
    fn end_spellcard_clears_minions_inline_same_frame() {
        // `enemyscript.cpp:763`: `EndSpellCard` calls `ClearEnemiesForBonus`
        // immediately inside the boss's slot, so a non-shootable minion in a
        // later slot switches to its `deathSub` and executes frame 0 of that
        // death sub on the same frame.
        let mut world = world_with_subs(vec![
            // Sub 0 (boss): begin spellcard at t=0, end spellcard at t=1.
            vec![ins(114, 0, 0, &[600]), ins(90, 0, 12, &[0]), ins(91, 1, 24, &[])],
            // Sub 1 (minion): wait forever.
            vec![ins(1, 999, 0, &[])],
            // Sub 2 (minion deathSub): despawn at t=0.
            vec![ins(1, 0, 0, &[])],
        ]);
        let mut boss = enemy_running(0);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.hp = 10_000;
        boss.ecl_globals = world.ecl_globals.clone();
        let mut minion = enemy_running(1);
        minion.shootable = false;
        minion.death_cb_sub = Some(2);
        minion.ecl_globals = world.ecl_globals.clone();
        world.enemies.push(boss);
        world.enemies.push(minion);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();

        // Frame 0: spellcard starts, minion stays alive.
        world.update(&mut player, &mut state, false, false);
        assert!(world.enemies[1].active);

        // Frame 1: boss runs ECL_END_SPELLCARD -> minion switches to sub 2
        // inline and executes `ECL_END` (opcode 1) on the very same frame.
        world.update(&mut player, &mut state, false, false);
        assert!(
            !world.enemies[1].active,
            "minion must execute its deathSub on the same frame as EndSpellCard"
        );
    }

    #[test]
    fn timeline_msg_clears_bullets_before_item_update_same_frame() {
        // `GuiImpl::MsgRead` runs inside `EnemyManager::OnUpdate` when timeline
        // opcode 8 fires, so converted bullets become auto-collecting items and
        // advance/collect during `ItemManager::UpdateItems` on the same frame.
        let mut world = CombatWorld::new(1);
        world.ecl = Some(crate::enemyscript::EclFile {
            sub_count: 1,
            timeline_count: 1,
            subs: vec![vec![]],
            timelines: vec![vec![crate::enemyscript::EclTimelineInstr {
                time: 0,
                arg0: 0,
                opcode: 8,
                size: 8,
                args: Vec::new(),
            }]],
        });
        world.timeline_indices = vec![0];
        world.timeline_times = vec![0];

        let mut player = Player::new(ShotType::SakuyaB);
        player.player_state = PlayerState::Alive;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 300.0;
        let mut state = GameState {
            shot_type: ShotType::SakuyaB,
            ..GameState::default()
        };

        // Spawn a bullet right on top of the player so same-frame auto-collect
        // collects it immediately on the MSG frame.
        world.insert_spawned_bullets(vec![make_test_bullet(
            0, 0, player.x, player.y, 0.0, 0.0,
        )]);

        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.pending_msg, Some(20));
        assert!(world.bullets.is_empty());
        assert!(
            world.items.is_empty(),
            "bullet cleared by MSG must be collected by ItemManager on the same frame"
        );
        assert_ne!(
            state.replay_event_flags & crate::replay::replay_event::ITEM_COLLECTED,
            0
        );
    }

    #[test]
    fn bomb_point_bullet_cherry_plus_uses_fixed_pool_slot_parity() {
        // `item.cpp:440`: during a bomb, `PointBullet` adds +10 `cherry_plus`
        // only when its fixed pool index `i` (`item.slot`) is even, not its
        // compacted vector index.
        let mut world = world_with_subs(vec![]);
        let mut player = Player::new(ShotType::SakuyaA);
        player.player_state = PlayerState::Alive;
        player.bomb_timer = 60; // `is_bomb_in_use() == true`
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 300.0;
        let mut state = GameState {
            cherry_max: 50_000,
            ..GameState::default()
        };

        // Place a single PointBullet at odd pool slot 1 (compacted Vec idx 0).
        let mut odd_item = CombatWorld::make_auto_item(ItemKind::PointBullet, player.x, player.y);
        odd_item.slot = 1;
        world.items.push(odd_item);

        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.cherry, 10);
        assert_eq!(
            state.cherry_plus, 0,
            "odd pool slot 1 must not add to cherry_plus during a bomb"
        );

        // Now place a PointBullet at even pool slot 2 (compacted Vec idx 0).
        let mut even_item = CombatWorld::make_auto_item(ItemKind::PointBullet, player.x, player.y);
        even_item.slot = 2;
        world.items.push(even_item);

        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.cherry, 20);
        assert_eq!(
            state.cherry_plus, 10,
            "even pool slot 2 must add +10 to cherry_plus during a bomb"
        );
    }

    #[test]
    fn border_activation_inside_item_loop_pulls_later_slot_items_same_frame() {
        // `item.cpp:162-166`: activating the Supernatural Border while
        // collecting an earlier-slot item immediately switches later-slot
        // `Default` items to `AutoCollect` on that same frame.
        let mut world = world_with_subs(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 350.0;
        let mut state = GameState {
            cherry_max: 50_000,
            cherry_plus: 49_500,
            ..GameState::default()
        };

        // Slot 0: Cherry item right on the player -> crosses 50,000 cherry_plus.
        let mut trigger = Item::new(ItemKind::Cherry, player.x, player.y);
        trigger.slot = 0;
        world.items.push(trigger);

        // Slot 1: Default Point item far above the player.
        let mut later = Item::new(ItemKind::Point, player.x, PLAYFIELD_Y + 100.0);
        later.slot = 1;
        world.items.push(later);

        world.update(&mut player, &mut state, false, false);
        assert_eq!(player.border_state, BorderState::Active);
        assert_eq!(world.items.len(), 1);
        assert_eq!(
            world.items[0].state,
            ItemState::AutoCollect,
            "later-slot Default item must switch to AutoCollect on the same frame Border activates"
        );
        assert!(
            world.items[0].auto_collect,
            "Border-pulled item must also mark countsFullValue (`auto_collect = true`) immediately"
        );
    }

    #[test]
    fn full_power_pickup_cancels_bullets_inline_and_handles_cursor_wrap() {
        // `item.cpp:224,372`: reaching power 128 inside `ItemManager::UpdateItems`
        // calls `g_BulletManager.ClearAll(1)` inline. When `item_cursor` wraps
        // to a lower slot (`pos <= idx`), the active-pool index must shift so
        // the picked-up Power item is deactivated rather than the newly spawned
        // `PointBullet`, and any higher-slot `PointBullet` updates on the same frame.
        let mut world = world_with_subs(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 350.0;
        let mut state = GameState {
            power: 127,
            ..GameState::default()
        };

        // Power item sits at slot 5; cursor is at 0 so the first cancelled bullet
        // inserts at slot 0 (pos = 0 <= idx = 0), shifting the Power item to idx 1.
        let mut power_item = Item::new(ItemKind::Power, player.x, player.y);
        power_item.slot = 5;
        world.items.push(power_item);
        world.item_cursor = 0;

        // Place one active enemy bullet far above the player.
        let b = make_test_bullet(0, 0, PLAYFIELD_X + 192.0, PLAYFIELD_Y + 100.0, 0.0, 1.0);
        world.bullets.push(b);

        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.power, 128);
        assert!(world.bullets.is_empty(), "bullet must be cancelled inline");
        assert_eq!(
            world.items.len(),
            1,
            "picked-up Power item must be removed and wrapped PointBullet retained"
        );
        assert_eq!(world.items[0].kind, ItemKind::PointBullet);
        assert_eq!(world.items[0].slot, 0);
        assert!(world.items[0].active);
    }

    #[test]
    fn check_life_callback_runs_after_move_and_loops_goto_again() {
        // `enemy.cpp:649-712`: an enemy whose HP is already below its life
        // callback threshold still executes its current sub and `Move()` first,
        // then `CheckLifeCallback()` switches to the callback sub and jumps
        // back to `again:` to run the new sub + `Move()` in the same frame.
        let mut world = world_with_subs(vec![
            // Sub 0: move +3 px/frame on X (`ECL_SET_AXIS_SPEED` = 47).
            vec![ins(
                47,
                0,
                0,
                &[3.0f32.to_bits() as i32, 0.0f32.to_bits() as i32, 0],
            )],
            // Sub 1 (life callback): move +5 px/frame on X.
            vec![ins(
                47,
                0,
                0,
                &[5.0f32.to_bits() as i32, 0.0f32.to_bits() as i32, 0],
            )],
        ]);
        let mut e = enemy_running(0);
        e.x = PLAYFIELD_X + 100.0;
        e.y = PLAYFIELD_Y + 100.0;
        e.hp = 50;
        e.life_cb_thresholds[0] = 100;
        e.life_cb_subs[0] = 1;
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 350.0;
        let mut state = GameState::default();

        world.update(&mut player, &mut state, false, false);
        let e = &world.enemies[0];
        assert_eq!(e.sub_id, Some(1), "life callback must transition to sub 1");
        assert!(
            (e.x - (PLAYFIELD_X + 108.0)).abs() < 1e-4,
            "both sub 0 (+3) and goto-again sub 1 (+5) must move in the same frame, got {}",
            e.x - PLAYFIELD_X
        );
    }

    #[test]
    fn screen_effect_shake_consumes_rng_after_bullet_and_item_updates() {
        // `screeneffect.cpp:344`: `ScreenEffect::OnUpdateShake` runs at calc
        // priority `0x0f` (after `EnemyManager`, `EffectManager`, `ItemManager`,
        // and `BulletManager`). Verify that a newly registered shake consumes
        // RNG AFTER item-collection RNG (`Item::OnUpdate` priority 12).
        let mut world = world_with_subs(vec![]);
        world.rng = Rng::new(0x1234);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 350.0;
        let mut state = GameState {
            stage_frame: 100,
            ..GameState::default()
        };

        // Register a 10-frame shake (consumes 2 `get_random_u32_in_range(3)`
        // calls = 4 u16 draws per update).
        world.register_shake(10, 8.0, 0.0);
        let before = world.rng.generation_count;
        world.update(&mut player, &mut state, false, false);
        assert_eq!(
            world.rng.generation_count - before,
            4,
            "shake must consume 2 u32 RNG calls (4 u16 draws) on its update frame"
        );
        // `apply_player_events` runs before `update_screen_effects`, so a shake
        // registered by `player.pending_screen_shakes` runs at priority `0x0f`
        // after `BulletManager`/`ItemManager` on the same frame.
        let mut world2 = world_with_subs(vec![]);
        world2.rng = Rng::new(0x5678);
        player.pending_screen_shakes.push((10, 8.0, 0.0));
        let before2 = world2.rng.generation_count;
        world2.update(&mut player, &mut state, false, false);
        assert_eq!(world2.rng.generation_count - before2, 4);
    }

    #[test]
    fn persistent_ex_is_skipped_when_enemy_life_is_zero() {
        // `EclManager.cpp:2097,2172-2175`: the per-frame EX callback lives
        // inside `if (enemy->life > 0)`, so dead enemies (e.g. minions set to
        // life 0 by `RemoveAllEnemies`) do not run EX movement that frame.
        let mut world = world_with_subs(vec![
            vec![ins(122, 0, 0, &[0, 0])], // persistent EX 0 (set pos to boss 0)
            vec![],
        ]);
        let mut caster = enemy_running(0);
        caster.x = PLAYFIELD_X + 10.0;
        let mut boss = enemy_running(1);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.x = PLAYFIELD_X + 250.0;
        boss.y = PLAYFIELD_Y + 40.0;
        world.enemies.push(caster);
        world.enemies.push(boss);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        assert!((world.enemies[0].x - (PLAYFIELD_X + 250.0)).abs() < 1e-3);

        world.enemies[0].hp = 0;
        let frozen_x = world.enemies[0].x;
        world.enemies[1].x = PLAYFIELD_X + 100.0;
        world.update(&mut player, &mut state, false, false);
        assert!(
            (world.enemies[0].x - frozen_x).abs() < 1e-3,
            "dead enemy must not copy boss position through persistent EX"
        );
    }

    #[test]
    fn end_spellcard_pauses_before_same_frame_item_spawns() {
        // t=1: opcode 91 clears existing bullets/enemies inline first, then the
        // following opcode 154 spawns point items after them in the item pool
        // order (`EclManager.cpp:1719-1798`).
        let mut world = world_with_subs(vec![vec![
            ins(114, 0, 0, &[600]),
            ins(90, 0, 12, &[0]),
            ins(91, 1, 24, &[]),
            ins(154, 1, 36, &[1]),
        ]]);
        let mut boss = enemy_running(0);
        boss.is_boss = true;
        boss.boss_id = 0;
        boss.hp = 10_000;
        boss.ecl_globals = world.ecl_globals.clone();
        world.enemies.push(boss);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);
        world
            .bullets
            .push(make_test_bullet(0, 0, PLAYFIELD_X + 100.0, PLAYFIELD_Y + 100.0, 0.0, 0.0));

        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.items.len(), 2);
        assert_eq!(world.items[0].kind, ItemKind::PointBullet);
        assert_eq!(world.items[1].kind, ItemKind::Point);
        assert!(world.items[0].slot < world.items[1].slot);
    }

    #[test]
    fn move_random_timer_60_frame_does_not_autocollect_early() {
        // `ItemManager.cpp:144-149`: on the timer==60 frame the item switches
        // to Default and only moves/falls; the POC/border auto-collect branch
        // is not entered until the following frame.
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.sht_header = None;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 100.0;
        let mut state = GameState {
            power: 128,
            ..GameState::default()
        };
        let mut item = Item::new(ItemKind::Point, PLAYFIELD_X + 20.0, PLAYFIELD_Y + 80.0);
        item.state = ItemState::MoveRandom;
        item.vx = PLAYFIELD_X + 20.0;
        item.vy = PLAYFIELD_Y + 80.0;
        item.target_x = PLAYFIELD_X + 60.0;
        item.target_y = PLAYFIELD_Y + 80.0;
        world.items.push(item);

        for _ in 0..60 {
            world.update(&mut player, &mut state, false, false);
        }
        assert_eq!(world.items[0].state, ItemState::MoveRandom);
        assert_eq!(world.items[0].timer, 60);

        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.items[0].state, ItemState::Default);
        assert_eq!(world.items[0].vx, 0.0);

        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.items[0].state, ItemState::AutoCollect);
    }

    #[test]
    fn bullet_walk_order_cancels_older_slots_same_frame_on_border_break() {
        // `bullet.cpp:803, 966-972`: BulletManager::OnUpdate walks slot 0 first
        // and then walks downwards from 1023..=1, so a border break triggered by
        // a higher-slot bullet cancels lower-slot bullets within the initial
        // 32 px cancel circle on the same frame.
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Border;
        player.border_state = crate::player::BorderState::Active;
        player.border_timer = 540;
        player.invuln_timer = 540;
        player.x = PLAYFIELD_X + 200.0;
        player.y = PLAYFIELD_Y + 200.0;
        let mut state = GameState::default();

        // Older bullet in slot 1, 20 px from player (inside 32 px cancel radius).
        let mut older = make_test_bullet(0, 0, player.x + 20.0, player.y, 0.0, 0.0);
        older.slot = 1;
        older.timer2 = 20;
        // Newer bullet in slot 2, directly on top of player to break border.
        let mut lethal = make_test_bullet(0, 0, player.x, player.y, 0.0, 0.0);
        lethal.slot = 2;
        lethal.timer2 = 20;
        world.bullets.push(older);
        world.bullets.push(lethal);

        world.update(&mut player, &mut state, false, false);
        assert_eq!(player.border_state, crate::player::BorderState::None);
        assert_eq!(
            world.bullets[0].spawn_state,
            BulletSpawnState::Despawn,
            "older slot 1 bullet must be cancelled on the same frame as the border break"
        );
        assert_eq!(
            world.items.len(),
            1,
            "cancelled older bullet must spawn its CherrySmall item on the same frame"
        );
    }

    #[test]
    fn youmu_slowdown_advances_ecl_timer_fractionally() {
        // `unsorted417af0.cpp:464, 506` + `timer.h`: EX 10 sets gameSpeed = 1/3,
        // so ECL time advances once every 3 frames until EX 11 restores 1.0.
        let mut world = world_with_sub(vec![
            ins(121, 0, 0, &[10, 3]),
            ins(4, 2, 0, &[10000, 77]),
            ins(121, 2, 0, &[11, 0]),
        ]);
        world.enemies.push(enemy_running(0));
        let mut player = Player::new(ShotType::ReimuA);
        player.player_state = PlayerState::Alive;
        player.x = PLAYFIELD_X + 192.0;
        player.y = PLAYFIELD_Y + 360.0;
        let mut state = GameState::default();

        // Frame 0 triggers EX 10 inline, so frame 0 itself already ticks
        // ecl_time at 1/3x speed (`0.0 -> 0.333`). Six slow frames (0..=5)
        // reach ecl_time = 2 at end of frame 5, so t=2 executes on frame 6.
        world.update(&mut player, &mut state, false, false);
        assert!((world.effective_framerate_multiplier - 1.0 / 3.0).abs() < 1e-6);
        assert_eq!(world.enemies[0].vars_i[0], 0);

        for _ in 0..5 {
            world.update(&mut player, &mut state, false, false);
            assert_eq!(world.enemies[0].vars_i[0], 0, "still waiting on fractional sub_frame");
        }
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.enemies[0].vars_i[0], 77, "t=2 executes once ecl_time reaches 2");
        assert!((world.effective_framerate_multiplier - 1.0).abs() < 1e-6);
    }

    #[test]
    fn fixed_laser_pool_keeps_slot_index_stable_across_despawn() {
        // `bullet.cpp:583-595`: despawning laser 0 leaves laser 1 at index 1
        // so EX 7 (`timer % 2 == li`) and EX 8 (`li + 1`) keep stable indices.
        let mut lasers = Vec::new();
        let player = Player::new(ShotType::ReimuA);
        let props = LaserProps {
            width: 16.0,
            start_length: 100.0,
            end_offset: 100.0,
            duration: 10,
            ..LaserProps::default()
        };
        apply_laser_ops(
            &mut lasers,
            vec![
                LaserOp::Spawn { id: 10, props, x: 100.0, y: 100.0 },
                LaserOp::Spawn { id: 11, props, x: 200.0, y: 100.0 },
            ],
            &player,
            0,
        );
        assert_eq!(lasers.len(), 2);
        lasers[0].active = false;
        apply_laser_ops(
            &mut lasers,
            vec![LaserOp::Spawn { id: 12, props, x: 300.0, y: 100.0 }],
            &player,
            0,
        );
        assert_eq!(lasers.len(), 2, "slot 0 must be reused in place");
        assert_eq!(lasers[0].id, 12);
        assert_eq!(lasers[1].id, 11, "slot 1 index must not shift");
    }

    #[test]
    fn ecl_bullet_pattern_resolves_angle1_before_speed1() {
        // `enemyscript.cpp:1218-1256`: `angle1` (arg 5, mask bit 6) is evaluated
        // before `speed1` (arg 3, mask bit 4), so RNG-backed operands draw in C++ order.
        let mut fire = ins(
            67,
            0,
            0,
            &[
                (1 << 16) | 1,
                1,
                1,
                10056.0f32.to_bits() as i32,
                1.0f32.to_bits() as i32,
                10060.0f32.to_bits() as i32,
                0,
                0,
            ],
        );
        fire.param_mask = (1 << 4) | (1 << 6);
        let mut world = world_with_sub(vec![fire]);
        world.rng = Rng::new(0x1234);
        let mut expected_rng = Rng::new(0x1234);
        // C++ order: angle1 (10060 -> GetRandomF32 * TAU - PI),
        // then speed1 (10056 -> GetRandomF32InRange(vars_f3[0]) + vars_f3[1]).
        let expected_angle =
            expected_rng.get_random_f32() * std::f32::consts::TAU - std::f32::consts::PI;
        let expected_speed = expected_rng.get_random_f32_in_range(2.0) + 1.0;

        let mut e = enemy_running(0);
        e.hp = 100;
        e.x = PLAYFIELD_X + 192.0;
        e.y = PLAYFIELD_Y + 120.0;
        e.vars_f3[0] = 2.0;
        e.vars_f3[1] = 1.0;
        world.enemies.push(e);
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);

        assert_eq!(world.bullets.len(), 1);
        assert!(
            (world.bullets[0].speed - expected_speed).abs() < 1e-5,
            "expected speed {expected_speed}, got {}",
            world.bullets[0].speed
        );
        let diff =
            crate::core::zun_math::reduce_angle(world.bullets[0].angle - expected_angle).abs();
        assert!(
            diff < 1e-5,
            "expected angle {expected_angle}, got {}",
            world.bullets[0].angle
        );
    }

    #[test]
    fn bullet_pool_cap_preserves_rng_when_full() {
        // `bullet.cpp:140-156, 549-569`: once the 1024-bullet pool is full,
        // `SpawnBullet` returns without consuming further `g_Rng` draws.
        let mut dest = Vec::new();
        let props = BulletProps {
            bullet_type: 1,
            count1: 10,
            count2: 1,
            speed1: 2.0,
            speed2: 1.0,
            aim_mode: 4, // random speed/angle mode draws RNG per bullet
            ..BulletProps::default()
        };
        let mut rng_full = Rng::new(0x4242);
        emit_bullet_props_at_capped(192.0, 100.0, &props, 192.0, 360.0, 1.0, None, &mut rng_full, &mut dest, 0);
        assert!(dest.is_empty());
        assert_eq!(
            rng_full.get_generated(),
            0,
            "capped pool with 0 remaining slots must not consume g_Rng"
        );
    }

    #[test]
    fn stop_all_bullets_preserves_ex1_and_ex2_command_states() {
        // `bullet.cpp:1309-1329`: `StopAllBullets` zeroes velocity, speed and
        // color, but leaves `ex[1]` (0x10 accel vector) and `ex[2]` (0x20 turn
        // angle/speed) intact so active commands keep moving stopped bullets.
        let mut world = world_with_sub(vec![]);
        let mut b = make_test_bullet(1, 3, PLAYFIELD_X + 192.0, PLAYFIELD_Y + 150.0, 0.0, 2.0);
        b.ex_flags = 0x10 | 0x20;
        b.cmd_states[1].vec = [0.25, -0.5];
        b.cmd_states[2].angle = 0.1;
        b.cmd_states[2].speed = 0.2;
        world.bullets.push(b);

        let mut player = Player::new(ShotType::SakuyaB);
        player.pending_stop_bullet_movement = true;
        let mut state = GameState::default();
        world.apply_player_events(&mut player, &mut state, None);

        let b = &world.bullets[0];
        assert_eq!(b.vx, 0.0);
        assert_eq!(b.vy, 0.0);
        assert_eq!(b.speed, 0.0);
        assert_eq!(b.sprite_offset, 0);
        assert_eq!(b.cmd_states[1].vec, [0.25, -0.5]);
        assert_eq!(b.cmd_states[2].angle, 0.1);
        assert_eq!(b.cmd_states[2].speed, 0.2);
    }

    #[test]
    fn frame_timer_periodic_rank_increase_runs_during_boss_fights_and_skips_frame_zero() {
        // `enemy.cpp:613-621, 1056`: periodic rank increase uses
        // `mgr->frameTimer` (which ticks during boss fights unlike the stage
        // timeline) and requires `HasTicked()` so frame 0 does not fire.
        let mut world = world_with_sub(vec![]);
        world.boss_spawned = true;
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState { lives: 5, subrank: 0, ..GameState::default() }; // period = 1200
        let rank_before = state.rank;

        // Frame 0: frame_timer == frame_timer_prev == 0 -> HasTicked() is false.
        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.subrank, 0, "frame 0 must not trigger periodic subrank");
        assert_eq!(world.frame_timer, 1);

        // Jump right before the 1200-frame mark with timeline frozen by boss.
        world.timeline_time = 0;
        world.frame_timer = 1199;
        world.frame_timer_prev = 1198;
        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.subrank, 0);
        assert_eq!(world.frame_timer, 1200);

        // Frame 1200: HasTicked() is true and 1200 % 1200 == 0 -> +100 subrank.
        world.update(&mut player, &mut state, false, false);
        assert_eq!(state.rank, rank_before + 1, "+100 subrank carries into rank");
        assert_eq!(world.timeline_time, 0, "timeline stayed frozen during boss");
    }

    #[test]
    fn bullet_slot_oob_frames_persist_across_respawns_in_same_slot() {
        // `bullet.cpp:870-895`: `Bullet::outOfBoundsFrames` lives on each
        // fixed `bullets[0..0x400]` pool slot and is not cleared on
        // `FreeBullet()` or `SpawnBullets`, so a newly spawned bullet reusing
        // a slot inherits the previous slot's counter until it enters bounds
        // or is wiped by `ClearAll(mode != 0)` / radius cancel.
        let mut world = world_with_sub(vec![]);
        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();

        // Spawn an off-screen bullet with ex_flags 0x40 so OOB counter climbs.
        let mut b1 = make_test_bullet(1, 0, PLAYFIELD_X - 50.0, PLAYFIELD_Y + 100.0, 0.0, 0.0);
        b1.ex_flags = 0x40;
        b1.cmd_states[3].duration = 10;
        b1.cmd_states[3].max_times = 1;
        b1.slot = 0;
        world.insert_spawned_bullets(vec![b1]);
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullet_slot_oob_frames[0], 1);

        // Despawn slot 0 without clearing the slot's OOB counter, then reuse
        // slot 0 for a plain off-screen bullet: it should survive 1 OOB frame
        // by decrementing the inherited counter from 1 -> 0 instead of dying
        // immediately.
        world.bullets.clear();
        world.bullet_cursor = 0;
        let b2 = make_test_bullet(1, 0, PLAYFIELD_X - 50.0, PLAYFIELD_Y + 100.0, 0.0, 0.0);
        world.insert_spawned_bullets(vec![b2]);
        assert_eq!(world.bullets[0].slot, 0);
        assert_eq!(world.bullets[0].out_of_bounds_time, 1);
        world.update(&mut player, &mut state, false, false);
        assert_eq!(world.bullets.len(), 1, "inherited OOB counter keeps bullet alive 1 frame");
        assert_eq!(world.bullet_slot_oob_frames[0], 0);
        world.update(&mut player, &mut state, false, false);
        assert!(world.bullets.is_empty(), "bullet despawns once OOB counter reaches 0");
    }

    #[test]
    fn ecl_move_delta_vars_10057_10058_have_no_playfield_offset() {
        // `enemyscript.cpp:434-439, 548-553`: vars 10057/10058 map directly to
        // `enemy->moveDelta.x`/`.y` (a displacement vector, not a playfield pos).
        let mut e = enemy_running(0);
        let mut rng = Rng::new(1);
        let state = GameState::default();
        CombatWorld::set_float_var(&mut e, 10057, 12.5);
        CombatWorld::set_float_var(&mut e, 10058, -7.25);
        assert!((e.move_interp[0] - 12.5).abs() < 1e-6);
        assert!((e.move_interp[1] + 7.25).abs() < 1e-6);
        assert!(
            (CombatWorld::ecl_float_var(&e, 10057, &state, 0.0, 0.0, 0.0, &mut rng) - 12.5).abs()
                < 1e-6
        );
        assert!(
            (CombatWorld::ecl_float_var(&e, 10058, &state, 0.0, 0.0, 0.0, &mut rng) + 7.25).abs()
                < 1e-6
        );
        assert_eq!(
            CombatWorld::ecl_int_var(&e, 10057, &state, &mut rng, 0.0, 0.0, 0.0),
            12
        );
        assert_eq!(
            CombatWorld::ecl_int_var(&e, 10058, &state, &mut rng, 0.0, 0.0, 0.0),
            -7
        );
    }

    #[test]
    fn ecl_sub_call_and_interrupt_still_enter_when_call_stack_is_full() {
        // `enemyscript.cpp:1112-1125, 1600-1614`: `SUB_CALL` (41) and
        // `RUN_INTERRUPT` (109) still jump into the target subroutine when
        // `stackDepth == 15` (capping `stackDepth` at 15 rather than skipping
        // the call), as Stage 4 Lunasa's violin relies on after 8 `SUB 59`
        // interrupts.
        let sub0 = vec![ins(41, 0, 0, &[1])];
        let mut set_v0 = ins(4, 0, 0, &[10000, 42]);
        set_v0.param_mask = 1;
        let sub1 = vec![
            set_v0,
            ins(108, 0, 12, &[2, 0]),
            ins(109, 0, 24, &[0]),
        ];
        let mut set_v1 = ins(4, 0, 0, &[10001, 99]);
        set_v1.param_mask = 1;
        let sub2 = vec![set_v1, ins(0, 10, 12, &[])];
        let ecl = EclFile {
            sub_count: 3,
            timeline_count: 0,
            subs: vec![sub0, sub1, sub2],
            timelines: vec![],
        };
        let mut e = enemy_running(0);
        for _ in 0..15 {
            e.call_stack.push(EclCallFrame {
                sub_id: 0,
                pc: 0,
                time: 0,
                time_sub: 0.0,
                wait_timer: 0,
                wait_timer_sub: 0.0,
                args: EclArgsSnapshot::default(),
                interps: [EclInterp::default(); 8],
                persistent_ex: None,
                laser_not_in_use: false,
                is_periodic_sub: false,
            });
        }
        assert_eq!(e.call_stack.len(), 15);
        let mut state = GameState::default();
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();
        CombatWorld::run_enemy_ecl(
            &mut e,
            &ecl,
            "stg4enm.anm",
            None,
            PLAYFIELD_X + 192.0,
            PLAYFIELD_Y + 384.0,
            &mut state,
            &mut rng,
            &mut out,
            &[],
            false,
            1.0,
            0.0,
        );
        assert_eq!(e.vars_i[0], 42, "SUB_CALL at depth 15 must still enter callee");
        assert_eq!(
            e.vars_i[1], 99,
            "RUN_INTERRUPT at depth 15 must still enter interrupt sub"
        );
        assert_eq!(e.call_stack.len(), 15, "call stack depth remains capped at 15");
    }
}
