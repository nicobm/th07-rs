//! `Cirno-Labs/th07/src/bullet.cpp` / `bullet.h`: bullet/laser types,
//! lookup tables, command state and hitbox classification rules.

use crate::gui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};
use crate::sound::global_sound;
use crate::spriteengine::{AnmManager, AnmVm};
use crate::unsorted::Rng;

/// Official `g_BulletColorsArray[28]` (`BulletManager.cpp:74-79`).
pub const BULLET_COLORS_ARRAY: [u32; 28] = [
    0xFF00_0000, 0xFF30_3030, 0xFF60_6060, 0xFF50_0000, 0xFF90_0000, 0xFFFF_2020, 0xFF40_0040,
    0xFF80_0080, 0xFFFF_30FF, 0xFF00_0050, 0xFF00_0090, 0xFF20_20FF, 0xFF20_3060, 0xFF30_4090,
    0xFF30_80FF, 0xFF00_5000, 0xFF00_9000, 0xFF20_FF20, 0xFF20_6000, 0xFF40_9010, 0xFF80_FF20,
    0xFF50_5000, 0xFF90_9000, 0xFFFF_FF20, 0xFF60_3000, 0xFF90_4010, 0xFFF0_8020, 0xFFFF_FFFF,
];

/// Official `g_DefaultBulletColors[28]` (`BulletManager.cpp:82-87`).
pub const DEFAULT_BULLET_COLORS: [u32; 28] = [
    0xFFF0_F0F0,
    0xFFF0_F0F0,
    0xFFFF_FFFF,
    0xFFFF_E0E0,
    0xFFFF_E0E0,
    0xFFFF_E0E0,
    0xFFFF_E0FF,
    0xFFFF_E0FF,
    0xFFFF_E0FF,
    0xFFE0_E0FF,
    0xFFE0_E0FF,
    0xFFE0_E0FF,
    0xFFE0_FFFF,
    0xFFE0_FFFF,
    0xFFE0_FFFF,
    0xFFE0_FFE0,
    0xFFE0_FFE0,
    0xFFE0_FFE0,
    0xFFE0_FFE0,
    0xFFE0_FFE0,
    0xFFE0_FFE0,
    0xFFFF_FFE0,
    0xFFFF_FFE0,
    0xFFFF_FFE0,
    0xFFFF_E0E0,
    0xFFFF_E0E0,
    0xFFFF_E0E0,
    0xFFFF_FFFF,
];

/// Official `g_BulletSpriteOffset16Px[16]` (`BulletManager.cpp:93-94`).
pub const BULLET_SPRITE_OFFSET_16PX: [i32; 16] = [0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 0];

/// Official `g_BulletSpriteOffset32Px[8]` (`BulletManager.cpp:97`).
pub const BULLET_SPRITE_OFFSET_32PX: [i32; 8] = [0, 1, 1, 2, 2, 3, 4, 0];

/// Bullet type IDs matching `g_BulletTypeInfos[11]` (`BulletManager.cpp:15-71`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BulletTypeId {
    Pellet = 0,
    RingBall = 1,
    Rice = 2,
    Ball = 3,
    Kunai = 4,
    Shard = 5,
    Arrowhead = 6,
    BigBall = 7,
    Butterfly = 8,
    Knife = 9,
    Bubble = 10,
}

impl BulletTypeId {
    #[must_use]
    pub const fn from_u8(id: u8) -> Self {
        match id {
            0 => Self::Pellet,
            1 => Self::RingBall,
            2 => Self::Rice,
            3 => Self::Ball,
            4 => Self::Kunai,
            5 => Self::Shard,
            6 => Self::Arrowhead,
            7 => Self::BigBall,
            8 => Self::Butterfly,
            9 => Self::Knife,
            _ => Self::Bubble,
        }
    }
}

/// Computes `(graze_half_size, collision_type)` matching
/// `BulletManager.cpp:1399-1463`.
#[must_use]
pub fn bullet_hitbox_and_collision(bullet_type: BulletTypeId, sprite_height_px: f32) -> (f32, u8) {
    if sprite_height_px <= 8.0 {
        (4.0, 5)
    } else if sprite_height_px <= 16.0 {
        match bullet_type {
            BulletTypeId::Rice
            | BulletTypeId::Kunai
            | BulletTypeId::Arrowhead
            | BulletTypeId::Shard => (4.0, 4),
            _ => (6.0, 3),
        }
    } else if sprite_height_px <= 32.0 {
        match bullet_type {
            BulletTypeId::Butterfly => (5.0, 1),
            BulletTypeId::Knife => (8.0, 2),
            _ => (10.0, 2),
        }
    } else {
        (24.0, 0)
    }
}

/// Returns the bullet color from `g_BulletColorsArray` for a color index (`0..=27`).
#[must_use]
pub fn bullet_color(color_idx: usize) -> u32 {
    BULLET_COLORS_ARRAY[color_idx.min(BULLET_COLORS_ARRAY.len() - 1)]
}

/// Returns the default bullet sprite tint for a color index (`0..=27`).
#[must_use]
pub fn default_bullet_color(color_idx: usize) -> u32 {
    DEFAULT_BULLET_COLORS[color_idx.min(DEFAULT_BULLET_COLORS.len() - 1)]
}

/// `BulletCommand` from `BulletManager.hpp`: a per-bullet movement command
/// added by `ECL_INIT_BULLET_CMD` (79).
#[derive(Clone, Copy, Debug, Default)]
pub struct BulletCommand {
    pub speed: f32,
    pub angle: f32,
    pub duration: i32,
    pub loop_count: i32,
    pub kind: u32,
    pub flag: i32,
}

/// `BulletCommandState`: runtime state for one of the five command slots.
#[derive(Clone, Copy, Debug, Default)]
pub struct BulletCmdState {
    pub timer: i32,
    pub timer_sub: f32,
    pub speed: f32,
    pub angle: f32,
    pub vec: [f32; 2],
    pub duration: i32,
    pub max_times: i32,
    pub min_times: i32,
}

/// `Bullet` spawn/despawn animation state (`bullet.cpp` / `BulletManager`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BulletSpawnState {
    #[default]
    Normal,
    /// `flags & 2`: `BULLET_SPAWNING_FAST`.
    SpawningFast,
    /// `flags & 4`: `BULLET_SPAWNING_NORMAL`.
    SpawningNormal,
    /// `flags & 8`: `BULLET_SPAWNING_SLOW`.
    SpawningSlow,
    /// `BULLET_DESPAWN`: donut spawn effect plays while moving at `vel / 2`.
    Despawn,
}

/// Maps a TH07 bullet type (`0..=10`) to `(etama_entry, base_sprite_id,
/// default_height_px)` matching `g_BulletTypeInfos` / `AnmIdx.hpp`.
#[must_use]
pub fn bullet_type_layout(bullet_type: i32) -> (usize, i32, f32) {
    match bullet_type {
        0 => (0, 0, 8.0),
        1 => (0, 16, 16.0),
        2 => (0, 32, 16.0),
        3 => (0, 48, 16.0),
        4 => (0, 64, 16.0),
        5 => (0, 80, 16.0),
        6 => (0, 96, 16.0),
        7 => (0, 112, 32.0),
        8 => (0, 120, 32.0),
        9 => (0, 128, 32.0),
        10 => (1, 0, 64.0),
        _ => (0, (bullet_type * 16).max(0), 16.0),
    }
}

/// `g_BulletTypeInfos[bulletType]` script indices:
/// `(bullet, spawnFast, spawnNormal, spawnSlow, spawnDonut)`.
#[must_use]
pub fn bullet_script_ids(bullet_type: i32) -> (u32, u32, u32, u32, u32) {
    match bullet_type {
        0 => (0, 18, 19, 20, 15),
        1..=6 => (bullet_type as u32, 21, 22, 23, 16),
        7..=9 => (bullet_type as u32, 24, 24, 24, 17),
        10 => (0xa8, 0xaa, 0xaa, 0xaa, 0xa9),
        other => (other.max(0) as u32, 24, 24, 24, 17),
    }
}

/// Fallback spawn-effect duration when `etama.anm` is not loaded.
#[must_use]
pub const fn bullet_spawn_duration(bullet_type: i32, state: BulletSpawnState) -> i32 {
    match bullet_type {
        7..=9 => 32,
        10 => 24,
        _ => match state {
            BulletSpawnState::SpawningFast => 10,
            BulletSpawnState::SpawningNormal => 16,
            BulletSpawnState::SpawningSlow => 32,
            BulletSpawnState::Normal | BulletSpawnState::Despawn => 0,
        },
    }
}

/// Fallback despawn-effect duration (`bullet.cpp`).
#[must_use]
pub const fn bullet_despawn_duration(bullet_type: i32) -> i32 {
    if bullet_type == 10 { 16 } else { 12 }
}

/// One active enemy bullet (`Bullet` in `BulletManager.hpp`).
#[derive(Clone, Debug)]
pub struct EnemyBullet {
    pub x: f32,
    pub y: f32,
    /// Playfield-local coordinates matching C++ `Bullet::pos` (`0..384`, `0..448`).
    pub(crate) local_x: f32,
    pub(crate) local_y: f32,
    pub vx: f32,
    pub vy: f32,
    pub angle: f32,
    /// `Bullet::speed` (kept in sync by the command handlers).
    pub speed: f32,
    pub radius: f32,
    /// `Bullet` template index (`0..=10`), `etama.anm` entry (`0` or `1`), and color offset.
    pub bullet_type: i32,
    pub anm_entry: usize,
    pub sprite_offset: i32,
    pub sprite_id: i32,
    /// Saved `baseSpriteIdx` used by `ExInsYoumuSetGameSpeed` / `RestoreGameSpeed`.
    pub base_sprite_id: i32,
    pub color: u32,
    pub grazed: bool,
    pub active: bool,
    /// `Bullet::commands` copied from `enemy->bulletProps.commands`.
    pub commands: [BulletCommand; 6],
    pub cmd_states: [BulletCmdState; 5],
    pub cur_cmd: usize,
    /// `Bullet::soundIdx` (copied from `bulletProps.soundOverride`).
    pub sound_idx: i32,
    /// `Bullet::exFlags` — currently active command bits.
    pub ex_flags: u32,
    /// `Bullet::moreFlags` — the pattern's `flags` argument.
    pub more_flags: u32,
    /// `Bullet::timer2`: collision/graze age gate (`CheckGraze` requires >= 16).
    pub timer2: i32,
    pub timer2_sub: f32,
    /// `Bullet::spawnDelay`: frames the bullet stays inert and uncollidable.
    pub spawn_delay: i32,
    /// `Bullet::state` spawning animation phase (`flags & 2 / 4 / 8`).
    pub spawn_state: BulletSpawnState,
    pub spawn_timer: i32,
    pub spawn_timer_sub: f32,
    /// `Bullet::sprites.spriteBullet`: normal bullet ANM VM state.
    pub vm: AnmVm,
    /// Active fast/normal/slow spawn-effect VM (`spriteSpawnEffect*`) while
    /// `spawn_state` is spawning.
    pub spawn_vm: Option<AnmVm>,
    /// `Bullet::sprites.spriteSpawnEffectDonut`: copied from the template at
    /// spawn and played when the bullet enters `BULLET_DESPAWN`.
    pub despawn_vm: Option<AnmVm>,
    /// `Bullet::state2`: per-bullet gate reused by the EX instructions.
    pub state2: i32,
    /// `Bullet::outOfBoundsTime`: frames spent outside `IsInBounds`.
    pub out_of_bounds_time: i32,
    /// Slot index in the fixed `g_BulletManager.bullets[0..0x400]` pool.
    pub slot: u16,
}

/// Evaluated `EnemyBulletShooter` (`bulletProps` in the original): the
/// parameters of the last bullet pattern, kept on the enemy so that
/// `ECL_SET_SHOOT_INTERVAL` can re-fire it every N frames.
#[derive(Clone, Copy, Debug)]
pub struct BulletProps {
    pub bullet_type: i32,
    pub anm_entry: usize,
    pub sprite_offset: i32,
    pub sprite_id: i32,
    pub radius: f32,
    pub color: u32,
    pub count1: i32,
    pub count2: i32,
    pub speed1: f32,
    pub speed2: f32,
    pub angle1: f32,
    pub angle2: f32,
    pub aim_mode: i16,
    /// `EnemyBulletShooter::flags` — gating for the per-bullet commands.
    pub flags: u32,
    /// `EnemyBulletShooter::soundIdx` / `soundOverride`.
    pub sound_idx: i32,
    pub sound_override: i32,
    /// `EnemyBulletShooter::commands`, filled by `ECL_INIT_BULLET_CMD` (79).
    pub commands: [BulletCommand; 6],
}

impl Default for BulletProps {
    fn default() -> Self {
        Self {
            bullet_type: 0,
            anm_entry: 0,
            sprite_offset: 0,
            sprite_id: 0,
            radius: 0.0,
            color: 0,
            count1: 0,
            count2: 0,
            speed1: 0.0,
            speed2: 0.0,
            angle1: 0.0,
            angle2: 0.0,
            aim_mode: 0,
            flags: 0,
            sound_idx: 0,
            sound_override: -1,
            commands: [BulletCommand::default(); 6],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaserState {
    /// `LASER_SPAWNING`: warning beam growing to full width.
    Spawning = 0,
    /// `LASER_ACTIVE`: damaging beam.
    Active = 1,
    /// `LASER_DESPAWNING`: shrinking beam.
    Despawning = 2,
}

#[derive(Clone, Debug)]
pub struct EnemyLaser {
    /// Stable id so ECL control ops (`ECL_ADD_LASER_ANGLE`, ...) can address a
    /// laser across frames even though the vector is compacted.
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub angle: f32,
    /// `Laser::speed`: per-frame growth of `end_offset` (`speed1`).
    pub speed: f32,
    pub start_offset: f32,
    pub end_offset: f32,
    pub start_length: f32,
    /// Target (full) width.
    pub width: f32,
    pub target_width: f32,
    pub timer: i32,
    pub timer_sub: f32,
    pub start_time: i32,
    pub duration: i32,
    pub end_time: i32,
    pub hitbox_start_time: i32,
    pub hitbox_end_time: i32,
    pub flags: u32,
    pub hide_warning: i32,
    pub state: LaserState,
    /// `Laser::color` low 16 bits / `EnemyLaserShooter.spriteOffset`, plus the
    /// `EnemyLaserShooter.sprite` script selector (etama laser scripts 10..13).
    pub sprite: i32,
    pub sprite_offset: i32,
    pub color: u32,
    pub grazed: bool,
    pub active: bool,
}

/// `BulletManager::SpawnLaserPattern` (`BulletManager.cpp:683-690`):
/// `laserShooter->sprite` selects etama laser script 10..13, whose first
/// `ANM_SET_ACTIVE_SPRITE` is 152 (sprite 0/2) or 48 (sprite 1/3); scripts
/// 10/11 also enable additive blending.
pub fn laser_beam_sprite(sprite: i32) -> (i32, bool) {
    match sprite & 3 {
        0 => (152, true),
        1 => (48, true),
        2 => (152, false),
        _ => (48, false),
    }
}

impl EnemyLaser {
    /// Effective beam length for the current offsets.
    #[must_use]
    pub fn length(&self) -> f32 {
        (self.end_offset - self.start_offset).max(0.0)
    }

    /// Beam width for the current state (the spawn/despawn ramps).
    #[must_use]
    pub fn effective_width(&self) -> f32 {
        if self.flags & 1 != 0 {
            // Alpha-fade lasers keep their full width.
            return self.width;
        }
        match self.state {
            LaserState::Spawning => {
                let wait = self.start_time.min(30);
                if self.start_time - wait < self.timer {
                    self.timer as f32 * self.width / self.start_time.max(1) as f32
                } else {
                    1.2
                }
            }
            LaserState::Active => self.width,
            LaserState::Despawning => {
                if self.end_time > 0 {
                    (self.width - self.timer as f32 * self.width / self.end_time as f32).max(0.0)
                } else {
                    0.0
                }
            }
        }
    }
}

/// `EnemyLaserShooter` (`enemy->laserProps`): the persistent laser template
/// that `ECL_SPAWN_LASER_PATTERN_FIXED` / `_MOVING` fill in.
#[derive(Clone, Copy, Debug, Default)]
pub struct LaserProps {
    pub sprite: i32,
    pub sprite_offset: i32,
    pub angle1: f32,
    pub speed1: f32,
    pub start_offset: f32,
    pub end_offset: f32,
    pub start_length: f32,
    pub width: f32,
    pub start_time: i32,
    pub duration: i32,
    pub end_time: i32,
    pub hitbox_start_time: i32,
    pub hitbox_end_time: i32,
    pub flags: u32,
    /// 0 = `ECL_SPAWN_LASER_PATTERN_MOVING` (aims at the player),
    /// 1 = `..._FIXED`.
    pub laser_type: i32,
}

/// Deferred laser operations produced by the ECL VM and applied by
/// `CombatWorld::update`, which owns the laser array.
#[derive(Clone, Debug)]
pub enum LaserOp {
    Spawn {
        id: u32,
        props: LaserProps,
        x: f32,
        y: f32,
    },
    AddAngle {
        id: u32,
        delta: f32,
    },
    SetAngle {
        id: u32,
        angle: f32,
    },
    AimAtPlayer {
        id: u32,
        offset: f32,
    },
    SetPos {
        id: u32,
        x: f32,
        y: f32,
    },
    SetHideWarning {
        id: u32,
        value: i32,
    },
    Stop {
        id: u32,
    },
    SetStartLength {
        id: u32,
        length: f32,
    },
    SetOffsets {
        id: u32,
        start: f32,
        end: f32,
    },
}


pub(crate) fn play_bullet_sound(idx: i32) {
        if idx >= 0
            && let Ok(snd) = global_sound().lock()
        {
            snd.play_sfx(idx as usize);
        }
    }

    /// `Bullet::RunCommands`: activates pending commands (`0x2000` continues
    /// through `goto next` like the original).
pub(crate) fn run_bullet_commands(b: &mut EnemyBullet, framerate_mul: f32) {
        loop {
            if b.cur_cmd >= b.commands.len() {
                return;
            }
            let cmd = b.commands[b.cur_cmd];
            if cmd.kind == 0 {
                return;
            }
            if cmd.flag == 0 && b.ex_flags != 0 {
                return;
            }
            if (b.more_flags & cmd.kind) == 0 {
                b.cur_cmd += 1;
                continue;
            }
            match cmd.kind {
                1 => {
                    b.ex_flags |= 1;
                    b.cmd_states[0] = BulletCmdState::default();
                }
                0x10 => {
                    b.ex_flags |= 0x10;
                    let angle = if cmd.angle > -990.0 { cmd.angle } else { b.angle };
                    let mag = cmd.speed * framerate_mul;
                    b.cmd_states[1] = BulletCmdState {
                        speed: cmd.speed,
                        angle,
                        vec: [angle.cos() * mag, angle.sin() * mag],
                        duration: cmd.duration,
                        ..Default::default()
                    };
                    if b.cur_cmd != 0 && b.sound_idx >= 0 {
                        play_bullet_sound(b.sound_idx);
                    }
                }
                0x20 => {
                    b.ex_flags |= 0x20;
                    b.cmd_states[2] = BulletCmdState {
                        speed: cmd.speed,
                        angle: cmd.angle,
                        duration: cmd.duration,
                        ..Default::default()
                    };
                    if b.cur_cmd != 0 && b.sound_idx >= 0 {
                        play_bullet_sound(b.sound_idx);
                    }
                }
                0x40 | 0x80 | 0x100 => {
                    b.ex_flags |= cmd.kind;
                    let fallback_speed = b.speed;
                    b.cmd_states[3] = BulletCmdState {
                        // ZUN quirk: the command's `speed` becomes the state's
                        // angle, and vice versa.
                        angle: cmd.speed,
                        speed: if cmd.angle > -999.0 {
                            cmd.angle
                        } else {
                            fallback_speed
                        },
                        duration: cmd.duration,
                        max_times: cmd.loop_count,
                        ..Default::default()
                    };
                }
                0x2000 => {
                    b.spawn_delay = cmd.duration;
                    b.cur_cmd += 1;
                    continue;
                }
                0x400 | 0x800 => {
                    b.ex_flags |= cmd.kind;
                    let fallback_speed = b.speed;
                    b.cmd_states[4] = BulletCmdState {
                        speed: if cmd.speed >= 0.0 {
                            cmd.speed
                        } else {
                            fallback_speed
                        },
                        // `duration` is the bounce counter, `maxTimes` the limit.
                        max_times: cmd.duration,
                        ..Default::default()
                    };
                }
                _ => {}
            }
            b.cur_cmd += 1;
            return;
        }
    }

    /// Per-frame command handlers from `BulletManager.cpp` (`725-910`),
    /// including the `effectiveFramerateMultiplier` scaling and loop sounds.
#[cfg(test)]
pub(crate) fn update_bullet_commands(
        b: &mut EnemyBullet,
        player_x: f32,
        player_y: f32,
        framerate_mul: f32,
        mgr: Option<&AnmManager>,
    ) {
        update_bullet_commands_local(
            b,
            player_x - PLAYFIELD_X,
            player_y - PLAYFIELD_Y,
            framerate_mul,
            mgr,
        );
    }

pub(crate) fn update_bullet_commands_local(
        b: &mut EnemyBullet,
        player_lx: f32,
        player_ly: f32,
        framerate_mul: f32,
        mgr: Option<&AnmManager>,
    ) {
        // 1: burst speed (the spawn "pop").
        if b.ex_flags & 1 != 0 {
            if b.cmd_states[0].timer <= 16 {
                let t = b.cmd_states[0].timer as f32 + b.cmd_states[0].timer_sub;
                let boost = 5.0 - t * 5.0 / 16.0;
                let mag = (boost + b.speed) * framerate_mul;
                b.vx = b.angle.cos() * mag;
                b.vy = b.angle.sin() * mag;
            } else {
                b.ex_flags ^= 1;
            }
            crate::timer::tick_timer(
                &mut b.cmd_states[0].timer,
                &mut b.cmd_states[0].timer_sub,
                framerate_mul,
            );
        }

        // 0x10: accelerate toward a target velocity.
        if b.ex_flags & 0x10 != 0 {
            if b.cmd_states[1].timer >= b.cmd_states[1].duration {
                b.ex_flags &= !0x10;
            } else {
                b.vx += b.cmd_states[1].vec[0] * framerate_mul;
                b.vy += b.cmd_states[1].vec[1] * framerate_mul;
                if b.vx.abs() > 0.0001 || b.vy.abs() > 0.0001 {
                    b.angle = b.vy.atan2(b.vx);
                }
            }
            crate::timer::tick_timer(
                &mut b.cmd_states[1].timer,
                &mut b.cmd_states[1].timer_sub,
                framerate_mul,
            );
        }

        // 0x20: angular acceleration / deceleration.
        if b.ex_flags & 0x20 != 0 {
            if b.cmd_states[2].timer >= b.cmd_states[2].duration {
                b.ex_flags &= !0x20;
            } else {
                b.angle = crate::core::zun_math::reduce_angle(
                    b.angle + b.cmd_states[2].angle * framerate_mul,
                );
                b.speed += b.cmd_states[2].speed * framerate_mul;
                let mag = b.speed * framerate_mul;
                b.vx = b.angle.cos() * mag;
                b.vy = b.angle.sin() * mag;
            }
            crate::timer::tick_timer(
                &mut b.cmd_states[2].timer,
                &mut b.cmd_states[2].timer_sub,
                framerate_mul,
            );
        }

        // 0x40 relative / 0x100 absolute / 0x80 aim-at-player direction
        // changes, each with the resume-speed ramp.
        for (flag, mode) in [(0x40u32, 0u8), (0x100, 1u8), (0x80, 2u8)] {
            if b.ex_flags & flag == 0 {
                continue;
            }
            let duration = b.cmd_states[3].duration.max(1);
            let step_speed;
            if b.cmd_states[3].timer >= b.cmd_states[3].duration {
                play_bullet_sound(b.sound_idx);
                b.cmd_states[3].min_times += 1;
                if b.cmd_states[3].min_times >= b.cmd_states[3].max_times {
                    b.ex_flags &= !flag;
                }
                b.angle = match mode {
                    0 => b.angle + b.cmd_states[3].angle,
                    1 => b.cmd_states[3].angle,
                    _ => {
                        let dx = player_lx - b.local_x;
                        let dy = player_ly - b.local_y;
                        let aim = if dx == 0.0 && dy == 0.0 {
                            std::f32::consts::FRAC_PI_2
                        } else {
                            dy.atan2(dx)
                        };
                        crate::core::zun_math::reduce_angle(aim + b.cmd_states[3].angle)
                    }
                };
                b.speed = b.cmd_states[3].speed;
                step_speed = b.speed;
                b.cmd_states[3].timer = 0;
                b.cmd_states[3].timer_sub = 0.0;
            } else {
                let t = b.cmd_states[3].timer as f32 + b.cmd_states[3].timer_sub;
                step_speed = b.speed - t * b.speed / duration as f32;
            }
            let mag = step_speed * framerate_mul;
            b.vx = b.angle.cos() * mag;
            b.vy = b.angle.sin() * mag;
            crate::timer::tick_timer(
                &mut b.cmd_states[3].timer,
                &mut b.cmd_states[3].timer_sub,
                framerate_mul,
            );
        }

        // 0x400 / 0x800: bounce off the playfield walls.
        if b.ex_flags & 0xc00 != 0 {
            update_bullet_bounce(b, framerate_mul, mgr);
        }
    }

pub(crate) fn update_bullet_bounce(
        b: &mut EnemyBullet,
        framerate_mul: f32,
        mgr: Option<&AnmManager>,
    ) {
        // `GameManager::IsInBounds` uses the active bullet sprite dimensions
        // in playfield-local coordinates.
        let (bw, bh) = mgr
            .and_then(|m| m.get_entry_sprite("etama.anm", b.anm_entry, b.sprite_id))
            .map_or((16.0, bullet_type_layout(b.bullet_type).2), |sp| {
                (sp.width, sp.height)
            });
        if (b.x - (PLAYFIELD_X + b.local_x)).abs() > 1e-3 {
            b.local_x = b.x - PLAYFIELD_X;
        }
        if (b.y - (PLAYFIELD_Y + b.local_y)).abs() > 1e-3 {
            b.local_y = b.y - PLAYFIELD_Y;
        }
        let x = b.local_x;
        let y = b.local_y;
        let in_bounds = bw / 2.0 + x >= 0.0
            && x - bw / 2.0 <= PLAYFIELD_W
            && bh / 2.0 + y >= 0.0
            && y - bh / 2.0 <= PLAYFIELD_H;
        if in_bounds {
            return;
        }
        play_bullet_sound(b.sound_idx);
        if x < 0.0 || x >= PLAYFIELD_W {
            b.angle = crate::core::zun_math::reduce_angle(-b.angle - std::f32::consts::PI);
        }
        if y < 0.0 || (y >= PLAYFIELD_H && b.ex_flags & 0x400 != 0) {
            b.angle = -b.angle;
        }
        b.speed = b.cmd_states[4].speed;
        let mag = b.speed * framerate_mul;
        b.vx = b.angle.cos() * mag;
        b.vy = b.angle.sin() * mag;
        b.cmd_states[4].duration += 1;
        if b.cmd_states[4].duration >= b.cmd_states[4].max_times {
            b.ex_flags &= !0xc00;
        }
    }


    /// Bullet sprite height in pixels from `etama.anm`, falling back to the
    /// canonical height for `bullet_type` when ANM assets are not loaded.
pub(crate) fn bullet_height_px(
        mgr: Option<&AnmManager>,
        bullet_type: i32,
        anm_entry: usize,
        sprite_id: i32,
    ) -> f32 {
        mgr.and_then(|m| m.get_entry_sprite("etama.anm", anm_entry, sprite_id))
            .map_or_else(|| bullet_type_layout(bullet_type).2, |sp| sp.height)
    }

    /// Bullet graze/hitbox full side length from the `grazeSize` table in
    /// `BulletManager.cpp` (`x`/`y` are equal square sizes).
pub(crate) fn bullet_graze_radius(
        mgr: Option<&AnmManager>,
        type_idx: i32,
        anm_entry: usize,
        sprite_id: i32,
    ) -> f32 {
        let height = mgr
            .and_then(|m| m.get_entry_sprite("etama.anm", anm_entry, sprite_id))
            .map_or_else(|| bullet_type_layout(type_idx).2, |sp| sp.height);
        let bullet_type = crate::bullet::BulletTypeId::from_u8(type_idx.clamp(0, 10) as u8);
        crate::bullet::bullet_hitbox_and_collision(bullet_type, height).0
    }
    /// Applies the ECL laser operations gathered for this frame.
pub(crate) fn apply_laser_ops(
        lasers: &mut Vec<EnemyLaser>,
        ops: Vec<LaserOp>,
        player: &crate::player::Player,
        screen_clear_time: i32,
    ) {
        for op in ops {
            match op {
                LaserOp::Spawn { id, props, x, y } => {
                    // `SpawnLaserPattern` (`BulletManager.cpp:671`): suppress
                    // non-immune lasers while screenClearTime is active.
                    if screen_clear_time != 0 && props.flags & 4 == 0 {
                        continue;
                    }
                    let angle = if props.laser_type == 0 {
                        // MOVING: `AngleToPlayer + angle1`.
                        (player.y - y).atan2(player.x - x) + props.angle1
                    } else {
                        props.angle1
                    };
                    let new_laser = EnemyLaser {
                        id,
                        x,
                        y,
                        angle: crate::core::zun_math::reduce_angle(angle),
                        speed: props.speed1,
                        start_offset: props.start_offset,
                        end_offset: props.end_offset.max(props.start_offset),
                        start_length: props.start_length,
                        width: props.width.max(1.0),
                        target_width: props.width.max(1.0),
                        timer: 0,
                        timer_sub: 0.0,
                        start_time: props.start_time.max(0),
                        duration: props.duration.max(0),
                        end_time: props.end_time.max(0),
                        hitbox_start_time: props.hitbox_start_time.max(0),
                        hitbox_end_time: props.hitbox_end_time.max(0),
                        flags: props.flags,
                        hide_warning: 0,
                        // `SpawnLaserPattern` (`BulletManager.cpp:713-718`):
                        // startTime == 0 starts already active.
                        state: if props.start_time == 0 {
                            LaserState::Active
                        } else {
                            LaserState::Spawning
                        },
                        sprite: props.sprite,
                        sprite_offset: props.sprite_offset,
                        color: 0xffff_77dd,
                        grazed: false,
                        active: true,
                    };
                    // `BulletManager::SpawnLaser` (`bullet.cpp:583-595`): scan
                    // the fixed 64-slot laser array from slot 0 so slot indices
                    // stay stable for `EX 7` (`timer % 2 == li`) and `EX 8`
                    // (`timer % 3 == li % 3`, `scriptFuncState = li + 1`).
                    if let Some(slot) = lasers.iter_mut().find(|l| !l.active) {
                        *slot = new_laser;
                    } else if lasers.len() < 64 {
                        lasers.push(new_laser);
                    }
                }
                LaserOp::AddAngle { id, delta } => {
                    if let Some(l) = lasers.iter_mut().find(|l| l.active && l.id == id) {
                        l.angle = crate::core::zun_math::reduce_angle(l.angle + delta);
                    }
                }
                LaserOp::SetAngle { id, angle } => {
                    if let Some(l) = lasers.iter_mut().find(|l| l.active && l.id == id) {
                        l.angle = angle;
                    }
                }
                LaserOp::AimAtPlayer { id, offset } => {
                    if let Some(l) = lasers.iter_mut().find(|l| l.active && l.id == id) {
                        l.angle = (player.y - l.y).atan2(player.x - l.x) + offset;
                    }
                }
                LaserOp::SetPos { id, x, y } => {
                    if let Some(l) = lasers.iter_mut().find(|l| l.active && l.id == id) {
                        l.x = x;
                        l.y = y;
                    }
                }
                LaserOp::SetHideWarning { id, value } => {
                    if let Some(l) = lasers.iter_mut().find(|l| l.active && l.id == id) {
                        l.hide_warning = value;
                    }
                }
                LaserOp::Stop { id } => {
                    if let Some(l) = lasers.iter_mut().find(|l| l.active && l.id == id)
                        && l.state != LaserState::Despawning
                    {
                        l.state = LaserState::Despawning;
                        l.timer = 0;
                        l.timer_sub = 0.0;
                        l.width = l.target_width;
                    }
                }
                LaserOp::SetStartLength { id, length } => {
                    if let Some(l) = lasers.iter_mut().find(|l| l.active && l.id == id) {
                        l.start_length = length;
                    }
                }
                LaserOp::SetOffsets { id, start, end } => {
                    if let Some(l) = lasers.iter_mut().find(|l| l.active && l.id == id) {
                        l.start_offset = start;
                        l.end_offset = end;
                    }
                }
            }
        }
    }

    /// `SetSpawnEffect` / `CopyBulletSpriteData` offset selection for bullet
    /// spawn-effect and donut VMs based on the bullet sprite height.
    #[must_use]
pub(crate) fn bullet_effect_sprite_offset(
        mgr: Option<&AnmManager>,
        props: &BulletProps,
    ) -> i32 {
        let height = bullet_height_px(
            mgr,
            props.bullet_type,
            props.anm_entry,
            props.sprite_id,
        );
        if height <= 16.0 {
            BULLET_SPRITE_OFFSET_16PX[props.sprite_offset.rem_euclid(16) as usize]
        } else if height <= 32.0 {
            crate::bullet::BULLET_SPRITE_OFFSET_32PX
                [props.sprite_offset.rem_euclid(8) as usize]
        } else {
            props.sprite_offset
        }
    }

    /// Builds one bullet spawn-effect VM from the template (`BulletManager::
    /// AddedCallback` executes the script once, then spawn copies its state).
    #[must_use]
pub(crate) fn make_bullet_effect_vm(
        mgr: Option<&AnmManager>,
        props: &BulletProps,
        script_id: u32,
    ) -> AnmVm {
        let mut vm = AnmVm::with_script("etama.anm", script_id);
        vm.z_write_disable = true;
        if let Some(mgr) = mgr {
            vm.tick_at_normal_speed(mgr);
        }
        if vm.active_sprite_id >= 0 {
            vm.active_sprite_id += bullet_effect_sprite_offset(mgr, props);
        }
        vm
    }

    /// Switches a bullet to `BULLET_DESPAWN` (donut animation) and lazily
    /// creates the donut VM for synthetic bullets built without one.
pub(crate) fn enter_bullet_despawn(b: &mut EnemyBullet, mgr: Option<&AnmManager>) {
        if b.spawn_state == BulletSpawnState::Despawn {
            return;
        }
        b.spawn_state = BulletSpawnState::Despawn;
        b.spawn_timer = 0;
        b.spawn_timer_sub = 0.0;
        b.spawn_vm = None;
        if b.despawn_vm.is_none() {
            let (_, _, _, _, donut_script) = bullet_script_ids(b.bullet_type);
            let base = bullet_type_layout(b.bullet_type).1;
            let props = BulletProps {
                bullet_type: b.bullet_type,
                anm_entry: b.anm_entry,
                sprite_offset: b.sprite_offset,
                sprite_id: (base + b.sprite_offset).max(0),
                ..BulletProps::default()
            };
            b.despawn_vm = Some(make_bullet_effect_vm(mgr, &props, donut_script));
        }
    }

    /// `BulletManager::FirePattern` with explicit remaining 1024-slot pool
    /// capacity so `SpawnBullet` stops before consuming `g_Rng` once the pool
    /// is full (`bullet.cpp:140-156, 549-569`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_bullet_props_at_capped(
        origin_x: f32,
        origin_y: f32,
        props: &BulletProps,
        player_x: f32,
        player_y: f32,
        framerate_mul: f32,
        mgr: Option<&AnmManager>,
        rng: &mut Rng,
        dest: &mut Vec<EnemyBullet>,
        max_new: usize,
    ) {
        emit_bullet_props_at_capped_local(
            origin_x - PLAYFIELD_X,
            origin_y - PLAYFIELD_Y,
            props,
            player_x - PLAYFIELD_X,
            player_y - PLAYFIELD_Y,
            framerate_mul,
            mgr,
            rng,
            dest,
            max_new,
        );
    }

    /// Playfield-local `BulletManager::FirePattern` matching C++ `Enemy::pos`
    /// and `Bullet::pos` without `+PLAYFIELD_X/+PLAYFIELD_Y` binade drift.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_bullet_props_at_capped_local(
        origin_lx: f32,
        origin_ly: f32,
        props: &BulletProps,
        player_lx: f32,
        player_ly: f32,
        framerate_mul: f32,
        mgr: Option<&AnmManager>,
        rng: &mut Rng,
        dest: &mut Vec<EnemyBullet>,
        max_new: usize,
    ) {
        let angle_to_player = (player_ly - origin_ly).atan2(player_lx - origin_lx);
        let two_pi = std::f32::consts::TAU;
        let count1_f = props.count1.max(1) as f32;
        let mut emitted = 0usize;

        // Outer loop = count2 (`layer` picks the interpolated speed), inner
        // loop = count1 (the ring/spread slot).
        'outer: for layer in 0..props.count2 {
            let layer_speed = if props.count2 > 1 {
                props.speed1
                    - (props.speed1 - props.speed2) * layer as f32 / props.count2 as f32
            } else {
                props.speed1
            };
            for slot in 0..props.count1 {
                if emitted >= max_new {
                    break 'outer;
                }
                emitted += 1;
                let mut speed = layer_speed;
                let mut angle = 0.0f32;
                match props.aim_mode {
                    // BULLET_AIM_SPREAD_AIMED / _ABSOLUTE
                    0 | 1 => {
                        if props.count1 & 1 != 0 {
                            angle += props.angle2 * ((slot + 1) / 2) as f32;
                        } else {
                            angle += (slot / 2) as f32 * props.angle2 + props.angle2 * 0.5;
                        }
                        if slot & 1 != 0 {
                            angle = -angle;
                        }
                        if props.aim_mode == 0 {
                            angle += angle_to_player;
                        }
                        angle += props.angle1;
                    }
                    // BULLET_AIM_RING_AIMED / _ABSOLUTE
                    2 | 3 => {
                        if props.aim_mode == 2 {
                            angle += angle_to_player;
                        }
                        angle += slot as f32 * two_pi / count1_f;
                        angle += layer as f32 * props.angle2 + props.angle1;
                    }
                    // BULLET_AIM_RING_SHIFTED_AIMED / _ABSOLUTE
                    4 | 5 => {
                        if props.aim_mode == 4 {
                            angle += angle_to_player;
                        }
                        angle += std::f32::consts::PI / count1_f;
                        angle += slot as f32 * two_pi / count1_f;
                        angle += props.angle1;
                    }
                    // BULLET_AIM_ANGLE_RANDOM
                    6 => {
                        angle =
                            rng.get_random_f32_in_range(props.angle1 - props.angle2) + props.angle2;
                    }
                    // BULLET_AIM_RING_SPEED_RANDOM
                    7 => {
                        speed =
                            rng.get_random_f32_in_range(props.speed1 - props.speed2) + props.speed2;
                        angle += slot as f32 * two_pi / count1_f;
                        angle += layer as f32 * props.angle2 + props.angle1;
                    }
                    // BULLET_AIM_RANDOM
                    _ => {
                        angle =
                            rng.get_random_f32_in_range(props.angle1 - props.angle2) + props.angle2;
                        speed =
                            rng.get_random_f32_in_range(props.speed1 - props.speed2) + props.speed2;
                    }
                }

                let vx = angle.cos() * speed * framerate_mul;
                let vy = angle.sin() * speed * framerate_mul;
                // `BulletManager::SpawnSingleBullet`: flags 2 / 4 / 8 select
                // fast / normal / slow spawn animations and pull back by `4 * vel`.
                let (spawn_state, local_x, local_y) = if props.flags & 2 != 0 {
                    (
                        BulletSpawnState::SpawningFast,
                        origin_lx - vx * 4.0,
                        origin_ly - vy * 4.0,
                    )
                } else if props.flags & 4 != 0 {
                    (
                        BulletSpawnState::SpawningNormal,
                        origin_lx - vx * 4.0,
                        origin_ly - vy * 4.0,
                    )
                } else if props.flags & 8 != 0 {
                    (
                        BulletSpawnState::SpawningSlow,
                        origin_lx - vx * 4.0,
                        origin_ly - vy * 4.0,
                    )
                } else {
                    (BulletSpawnState::Normal, origin_lx, origin_ly)
                };
                let x = PLAYFIELD_X + local_x;
                let y = PLAYFIELD_Y + local_y;

                let (
                    normal_script,
                    fast_script,
                    normal_spawn_script,
                    slow_script,
                    donut_script,
                ) = bullet_script_ids(props.bullet_type);
                let mut vm = AnmVm::with_script("etama.anm", normal_script);
                vm.z_write_disable = true;
                if let Some(mgr) = mgr {
                    vm.tick_at_normal_speed(mgr);
                }
                let spawn_script = match spawn_state {
                    BulletSpawnState::SpawningFast => Some(fast_script),
                    BulletSpawnState::SpawningNormal => Some(normal_spawn_script),
                    BulletSpawnState::SpawningSlow => Some(slow_script),
                    BulletSpawnState::Normal | BulletSpawnState::Despawn => None,
                };
                let spawn_vm = spawn_script.map(|script| {
                    make_bullet_effect_vm(mgr, props, script)
                });
                let despawn_vm = Some(make_bullet_effect_vm(mgr, props, donut_script));
                let mut bullet = EnemyBullet {
                    x,
                    y,
                    local_x,
                    local_y,
                    vx,
                    vy,
                    angle: crate::core::zun_math::reduce_angle(angle),
                    speed,
                    radius: props.radius,
                    bullet_type: props.bullet_type,
                    anm_entry: props.anm_entry,
                    sprite_offset: props.sprite_offset,
                    sprite_id: props.sprite_id,
                    base_sprite_id: bullet_type_layout(props.bullet_type).1,
                    color: props.color,
                    grazed: false,
                    active: true,
                    commands: props.commands,
                    cmd_states: [BulletCmdState::default(); 5],
                    cur_cmd: 0,
                    sound_idx: props.sound_override,
                    ex_flags: 0,
                    more_flags: props.flags,
                    timer2: 0,
                    timer2_sub: 0.0,
                    spawn_delay: 0,
                    spawn_state,
                    spawn_timer: 0,
                    spawn_timer_sub: 0.0,
                    vm,
                    spawn_vm,
                    despawn_vm,
                    state2: 0,
                    out_of_bounds_time: 0,
                    slot: 0,
                };
                // `SpawnSingleBullet` runs the command list right after the
                // bullet is initialised.
                run_bullet_commands(&mut bullet, framerate_mul);
                dest.push(bullet);
            }
        }
        if props.flags & 0x200 != 0 {
            play_bullet_sound(props.sound_idx);
        }
    }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bullet_hitbox_rules_match_bullet_manager_cpp() {
        assert_eq!(bullet_hitbox_and_collision(BulletTypeId::Pellet, 8.0), (4.0, 5));
        assert_eq!(bullet_hitbox_and_collision(BulletTypeId::Rice, 16.0), (4.0, 4));
        assert_eq!(bullet_hitbox_and_collision(BulletTypeId::Kunai, 16.0), (4.0, 4));
        assert_eq!(bullet_hitbox_and_collision(BulletTypeId::Arrowhead, 16.0), (4.0, 4));
        assert_eq!(bullet_hitbox_and_collision(BulletTypeId::Shard, 16.0), (4.0, 4));
        assert_eq!(bullet_hitbox_and_collision(BulletTypeId::Ball, 16.0), (6.0, 3));
        assert_eq!(bullet_hitbox_and_collision(BulletTypeId::Butterfly, 32.0), (5.0, 1));
        assert_eq!(bullet_hitbox_and_collision(BulletTypeId::Knife, 32.0), (8.0, 2));
        assert_eq!(bullet_hitbox_and_collision(BulletTypeId::BigBall, 32.0), (10.0, 2));
        assert_eq!(bullet_hitbox_and_collision(BulletTypeId::Bubble, 64.0), (24.0, 0));
    }

    #[test]
    fn color_and_sprite_offset_tables_have_official_lengths() {
        assert_eq!(BULLET_COLORS_ARRAY.len(), 28);
        assert_eq!(bullet_color(0), 0xFF00_0000);
        assert_eq!(bullet_color(5), 0xFFFF_2020);
        assert_eq!(bullet_color(99), 0xFFFF_FFFF);
        assert_eq!(DEFAULT_BULLET_COLORS.len(), 28);
        assert_eq!(default_bullet_color(0), 0xFFF0_F0F0);
        assert_eq!(default_bullet_color(99), 0xFFFF_FFFF);
        assert_eq!(BULLET_SPRITE_OFFSET_16PX[15], 0);
        assert_eq!(BULLET_SPRITE_OFFSET_32PX[6], 4);
    }
}
