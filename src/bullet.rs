//! `Cirno-Labs/th07/src/bullet.cpp` / `bullet.h`: bullet lookup tables,
//! type infos and hitbox classification rules.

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

use crate::spriteengine::AnmVm;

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
    /// `Bullet::spawnDelay`: frames the bullet stays inert and uncollidable.
    pub spawn_delay: i32,
    /// `Bullet::state` spawning animation phase (`flags & 2 / 4 / 8`).
    pub spawn_state: BulletSpawnState,
    pub spawn_timer: i32,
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
