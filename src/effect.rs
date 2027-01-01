//! `EffectManager` from `some100/th07/src/th07/EffectManager.cpp`.
//!
//! A pool of 400 normal + 8 special effects, each an `effect.anm` /
//! `etama.anm` / `stg{N}bg.anm` script plus per-type physics. ECL opcodes
//! `ECL_SPAWN_EFFECT` (100), `ECL_SPAWN_PARTICLES` (117),
//! `ECL_SPAWN_MOVING_PARTICLES` (118), `ECL_SET_GLOBAL_EFFECT_COLOR_MUL` (140)
//! and `ECL_SET_SPECIAL_EFFECT_POS` (149) drive it, and `ECL_BEGIN_SPELLCARD`
//! (90) spawns the spell ring (effect 25).
//!
//! Layer 0/3 effects use the shared 2D `AnmManager` path; billboard/weather
//! layers (1/2) are projected through the active stage camera using the
//! original `CalcBillboardTransform` / `DrawProjected` matrices.

pub use crate::screeneffect as screen_effect;
pub use crate::screeneffect::{ScreenEffect, ScreenEffectType};

use crate::spriteengine::{AnmManager, AnmVm};
use crate::core::zun_math;
use crate::unsorted::Rng;
use crate::gui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};

pub const MAX_NORMAL_EFFECTS: usize = 400;
pub const MAX_SPECIAL_EFFECTS: usize = 8;
pub const MAX_EFFECTS: usize = MAX_NORMAL_EFFECTS + MAX_SPECIAL_EFFECTS;

/// `g_BulletColorsArray` (`BulletManager.cpp`), indexed by the ECL 100 colour
/// argument.
pub const BULLET_COLORS: [u32; 28] = [
    0xFF00_0000,
    0xFF30_3030,
    0xFF60_6060,
    0xFF50_0000,
    0xFF90_0000,
    0xFFFF_2020,
    0xFF40_0040,
    0xFF80_0080,
    0xFFFF_30FF,
    0xFF00_0050,
    0xFF00_0090,
    0xFF20_20FF,
    0xFF20_3060,
    0xFF30_4090,
    0xFF30_80FF,
    0xFF00_5000,
    0xFF00_9000,
    0xFF20_FF20,
    0xFF20_6000,
    0xFF40_9010,
    0xFF80_FF20,
    0xFF50_5000,
    0xFF90_9000,
    0xFFFF_FF20,
    0xFF60_3000,
    0xFF90_4010,
    0xFFF0_8020,
    0xFFFF_FFFF,
];

/// Which `.anm` file an effect script lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnmSource {
    /// `etama.anm`, loaded at sprite/script offset `0x200`.
    Etama,
    /// Per-stage `eff01..eff08.anm`, loaded at offset `0x2dc`.
    Eff,
    /// Per-stage `stg{N}bg.anm`, loaded at offset `0x300`.
    StageBg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateKind {
    None,
    Physics,
    Orbit,
    Gather60,
    Gather240,
    BurstEaseOut30,
    AttachCamera,
    AttachPlayer,
    Weather,
    Burst30,
    NoOp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitKind {
    None,
    DeceleratingBurst,
    DeceleratingBurstFast,
    TwoD,
    RandomDir,
    RandomDirWithSpeed,
    WeatherForward,
    WeatherVortex,
    WeatherBackward,
    WeatherSlow,
    WeatherFalling,
}

#[derive(Clone, Copy, Debug)]
pub struct EffectTypeInfo {
    pub anm: AnmSource,
    /// Script id **local to the file** (global id minus the load offset).
    pub script: u32,
    pub update: UpdateKind,
    pub init: InitKind,
}

const ETAMA: u32 = 0x200;
const EFF: u32 = 0x2dc;
const STAGE_BG: u32 = 0x300;

const fn etama(id: u32, update: UpdateKind, init: InitKind) -> EffectTypeInfo {
    // `AnmManager::LoadAnms("data/etama.anm", ANM_OFFSET_BULLETS=0x200)`
    // maps one shared sprite/script base per multi-entry chunk; the relative
    // IDs are therefore `global_id - ANM_OFFSET_BULLETS` (entry bases land at
    // 0x000, 0x0a8, 0x0da, 0x0db like the C++ loader).
    EffectTypeInfo {
        anm: AnmSource::Etama,
        script: id - ETAMA,
        update,
        init,
    }
}

const fn eff(id: u32, update: UpdateKind, init: InitKind) -> EffectTypeInfo {
    EffectTypeInfo {
        anm: AnmSource::Eff,
        script: id - EFF,
        update,
        init,
    }
}

const fn stage_bg(id: u32, update: UpdateKind, init: InitKind) -> EffectTypeInfo {
    EffectTypeInfo {
        anm: AnmSource::StageBg,
        script: id - STAGE_BG,
        update,
        init,
    }
}

/// `ANM_SPRITE_BULLETS_CHERRY_PETAL` (global), local to `etama.anm`.
pub const CHERRY_PETAL_SPRITE: i32 = 0x2d8 - 0x200;

/// Context the init/update callbacks need from the rest of the game.
#[derive(Clone, Copy, Debug, Default)]
pub struct EffectCtx {
    pub cam_pos: [f32; 3],
    pub cam_look: [f32; 3],
    pub player_pos: [f32; 3],
    pub cherry: i32,
    pub cherry_max: i32,
}

/// `g_EffectMapping[34]` (`EffectManager.cpp`).
pub const EFFECT_MAPPING: [EffectTypeInfo; 34] = [
    // 0: ENEMY_DEATH_EXPLOSION
    etama(0x2ab, UpdateKind::None, InitKind::None),
    // 1: ENEMY_UNK1
    etama(0x2ac, UpdateKind::None, InitKind::None),
    // 2: ENEMY_UNK2
    etama(0x2ad, UpdateKind::None, InitKind::None),
    // 3: ENEMY_UNK3 — decelerating burst
    etama(0x2ae, UpdateKind::Physics, InitKind::DeceleratingBurst),
    // 4..11: UNK8..UNK15 — fast decelerating burst
    etama(0x2b3, UpdateKind::Physics, InitKind::DeceleratingBurstFast),
    etama(0x2b4, UpdateKind::Physics, InitKind::DeceleratingBurstFast),
    etama(0x2b5, UpdateKind::Physics, InitKind::DeceleratingBurstFast),
    etama(0x2b6, UpdateKind::Physics, InitKind::DeceleratingBurstFast),
    etama(0x2b7, UpdateKind::Physics, InitKind::DeceleratingBurstFast),
    etama(0x2b8, UpdateKind::Physics, InitKind::DeceleratingBurstFast),
    etama(0x2b9, UpdateKind::Physics, InitKind::DeceleratingBurstFast),
    etama(0x2ba, UpdateKind::Physics, InitKind::DeceleratingBurstFast),
    // 12: UNK16
    etama(0x2bb, UpdateKind::None, InitKind::None),
    // 13..15: UNK17 — orbiting 2D effect
    etama(0x2bc, UpdateKind::Orbit, InitKind::TwoD),
    etama(0x2bc, UpdateKind::Orbit, InitKind::TwoD),
    etama(0x2bc, UpdateKind::Orbit, InitKind::TwoD),
    // 16: SPELLCARD_BG_ARRAY (eff0X.anm script 0)
    eff(0x2dc, UpdateKind::None, InitKind::None),
    // 17: UNK4 — gather over 60 frames
    etama(0x2af, UpdateKind::Gather60, InitKind::RandomDir),
    // 18: UNK5 — gather over 240 frames
    etama(0x2b0, UpdateKind::Gather240, InitKind::RandomDir),
    // 19: UNK18
    etama(0x2bd, UpdateKind::NoOp, InitKind::None),
    // 20: FALLING_WEATHER — forward
    etama(0x2bf, UpdateKind::Weather, InitKind::WeatherForward),
    // 21: UNK21
    etama(0x2c3, UpdateKind::None, InitKind::None),
    // 22: UNK19 — burst easing out over 30 frames
    etama(0x2c0, UpdateKind::BurstEaseOut30, InitKind::RandomDirWithSpeed),
    // 23: STAGE_BG_SHOW_CRESCENT_ST3 — follows the camera
    stage_bg(0x304, UpdateKind::AttachCamera, InitKind::None),
    // 24: UNK20 — follows the player
    etama(0x2c2, UpdateKind::AttachPlayer, InitKind::None),
    // 25: SHOW_SPELL_RING
    etama(0x2da, UpdateKind::NoOp, InitKind::None),
    // 26: FALLING_WEATHER — vortex
    etama(0x2bf, UpdateKind::Weather, InitKind::WeatherVortex),
    // 27: FALLING_WEATHER — backward
    etama(0x2bf, UpdateKind::Weather, InitKind::WeatherBackward),
    // 28: SHOW_BORDER
    etama(0x2db, UpdateKind::NoOp, InitKind::None),
    // 29: UNK7 — burst over 30 frames
    etama(0x2b2, UpdateKind::Burst30, InitKind::RandomDir),
    // 30: FALLING_WEATHER — slow
    etama(0x2bf, UpdateKind::Weather, InitKind::WeatherSlow),
    // 31: FALLING_WEATHER — falling
    etama(0x2bf, UpdateKind::Weather, InitKind::WeatherFalling),
    // 32: RANDOM_CHERRY_PETAL
    etama(
        0x2c1,
        UpdateKind::BurstEaseOut30,
        InitKind::RandomDirWithSpeed,
    ),
    // 33: UNK6 — gather over 60 frames
    etama(0x2b1, UpdateKind::Gather60, InitKind::RandomDir),
];

/// Per-stage effect `.anm` loaded at `ANM_OFFSET_EFFECTS` (`AddedCallback`).
#[must_use]
pub fn stage_effect_anm(stage: i32) -> &'static str {
    match stage {
        1 => "eff01.anm",
        2 => "eff02.anm",
        3 => "eff03.anm",
        4 => "eff04.anm",
        5 | 6 => "eff05.anm",
        7 => "eff02.anm",  // EXTRASTAGE
        8 => "eff07.anm",  // PHANTASM
        _ => "eff01.anm",
    }
}

/// One `Effect` slot.
#[derive(Clone, Debug)]
pub struct Effect {
    pub vm: AnmVm,
    pub pos: [f32; 3],
    pub custom: [f32; 3],
    pub velocity: [f32; 3],
    pub accel: [f32; 3],
    pub base_pos: [f32; 3],
    pub emitter_pos: [f32; 3],
    pub direction: [f32; 3],
    pub radius: f32,
    pub angle_vel: f32,
    pub timer: i32,
    pub timer_sub: f32,
    pub update: UpdateKind,
    pub in_use: bool,
    pub effect_id: i32,
    pub is_fading_out: bool,
    pub fade_out_time: i8,
    pub draw_type: i32,
    pub anm_key: String,
}

impl Effect {
    fn empty() -> Self {
        Self {
            vm: AnmVm::default(),
            pos: [0.0; 3],
            custom: [0.0; 3],
            velocity: [0.0; 3],
            accel: [0.0; 3],
            base_pos: [0.0; 3],
            emitter_pos: [0.0; 3],
            direction: [0.0; 3],
            radius: 0.0,
            angle_vel: 0.0,
            timer: 0,
            timer_sub: 0.0,
            update: UpdateKind::None,
            in_use: false,
            effect_id: 0,
            is_fading_out: false,
            fade_out_time: 0,
            draw_type: 0,
            anm_key: String::new(),
        }
    }
}


/// `EffectManager`: the effect pool and the per-frame draw layers.
///
/// The original draws effect-init randomness from the global `g_Rng`, so
/// callers pass the active `Rng` into `spawn_*`/`on_update` instead of the
/// manager owning a separate stream.
pub struct EffectManager {
    pub effects: Vec<Effect>,
    next_index: usize,
    pub active_effects: i32,
    /// Effect slots per draw layer (0 = normal 2D, 1 = 3D/billboard weather,
    /// 2 = billboard 2D, 3 = additive 2D), rebuilt every update.
    pub layer: [Vec<usize>; 4],
    pub frame_counter: i32,
    /// `globalColorMultiplier{R,G,B,A}` (`ECL_SET_GLOBAL_EFFECT_COLOR_MUL`, 140).
    pub global_color_mul: [f32; 4],
    /// `g_Supervisor.effectiveFramerateMultiplier` used by effect init
    /// callbacks (`EffectManager.cpp:112-113,134-135,338-339,...`).
    pub framerate_multiplier: f32,
    pub stage_num: i32,
    pub stage_eff_anm: String,
    pub stage_bg_anm: String,
}

impl Default for EffectManager {
    fn default() -> Self {
        Self::new()
    }
}

impl EffectManager {
    #[must_use]
    pub fn new() -> Self {
        Self {
            effects: (0..MAX_EFFECTS).map(|_| Effect::empty()).collect(),
            next_index: 0,
            active_effects: 0,
            layer: [Vec::new(), Vec::new(), Vec::new(), Vec::new()],
            frame_counter: 0,
            global_color_mul: [1.0; 4],
            framerate_multiplier: 1.0,
            stage_num: 1,
            stage_eff_anm: stage_effect_anm(1).to_owned(),
            stage_bg_anm: "stg1bg.anm".to_owned(),
        }
    }

    /// `EffectManager::Reset` + `AddedCallback`: clears the pool and picks the
    /// per-stage effect/bg ANM files.
    pub fn reset_for_stage(&mut self, stage_num: i32) {
        for effect in &mut self.effects {
            *effect = Effect::empty();
        }
        self.next_index = 0;
        self.active_effects = 0;
        self.layer = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        self.frame_counter = 0;
        self.global_color_mul = [1.0; 4];
        self.framerate_multiplier = 1.0;
        self.stage_num = stage_num;
        self.stage_eff_anm = stage_effect_anm(stage_num).to_owned();
        self.stage_bg_anm = format!("stg{stage_num}bg.anm");
    }

    /// `EffectManager::AddedCallback` alias: resets and selects the stage's
    /// effect ANM set.
    pub fn added_callback(&mut self, stage_num: i32) {
        self.reset_for_stage(stage_num);
    }

    /// `EffectManager::DeletedCallback`: releases the active pool state.
    pub fn deleted_callback(&mut self) {
        for effect in &mut self.effects {
            *effect = Effect::empty();
        }
        self.active_effects = 0;
        self.layer = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    }

    fn anm_key_for(&self, src: AnmSource) -> &str {
        match src {
            AnmSource::Etama => "etama.anm",
            AnmSource::Eff => self.stage_eff_anm.as_str(),
            AnmSource::StageBg => self.stage_bg_anm.as_str(),
        }
    }

    pub fn effect_mut(&mut self, slot: usize) -> Option<&mut Effect> {
        self.effects.get_mut(slot)
    }

    pub fn set_effect_pos(&mut self, slot: usize, pos: [f32; 3]) {
        if let Some(effect) = self.effects.get_mut(slot) {
            effect.pos = pos;
        }
    }

    pub fn clear_effect(&mut self, slot: usize) {
        if let Some(effect) = self.effects.get_mut(slot) {
            effect.in_use = false;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &mut self,
        slot: usize,
        id: i32,
        pos: [f32; 3],
        custom: [f32; 3],
        color: u32,
        rng: &mut Rng,
        ctx: &EffectCtx,
        mgr: Option<&AnmManager>,
        z_write_disable: bool,
    ) {
        let info = EFFECT_MAPPING[id.clamp(0, 33) as usize];
        let key = self.anm_key_for(info.anm).to_owned();
        {
            let effect = &mut self.effects[slot];
            effect.vm = AnmVm::with_script(&key, info.script);
            // `SetAnmIdxAndExecuteScript` runs the script once immediately.
            if let Some(mgr) = mgr {
                effect.vm.tick_with_rng(mgr, rng);
            }
            effect.vm.z_write_disable = z_write_disable;
            effect.vm.color = color;
            effect.anm_key = key;
            effect.update = info.update;
            effect.in_use = true;
            effect.effect_id = id;
            effect.pos = pos;
            effect.custom = custom;
            effect.velocity = [0.0; 3];
            effect.accel = [0.0; 3];
            effect.base_pos = [0.0; 3];
            effect.emitter_pos = [0.0; 3];
            effect.direction = [0.0; 3];
            effect.radius = 0.0;
            effect.angle_vel = 0.0;
            effect.timer = 0;
            effect.timer_sub = 0.0;
            effect.is_fading_out = false;
            effect.fade_out_time = 0;
            effect.draw_type = 0;
        }
        self.run_init(slot, info.init, ctx, rng);
    }

    fn run_init(&mut self, slot: usize, kind: InitKind, ctx: &EffectCtx, rng: &mut Rng) {
        let mul = self.framerate_multiplier;
        let effect = &mut self.effects[slot];
        match kind {
            InitKind::None => {}
            InitKind::DeceleratingBurst => {
                effect.velocity = [
                    (rng.get_random_f32_in_range(256.0) - 128.0) * 4.0 / 33.0,
                    (rng.get_random_f32_in_range(256.0) - 128.0) * 4.0 / 33.0,
                    0.0,
                ];
                effect.accel = [
                    -effect.velocity[0] / 20.0,
                    -effect.velocity[1] / 20.0,
                    -effect.velocity[2] / 20.0,
                ];
                for k in 0..3 {
                    effect.velocity[k] *= mul;
                    effect.accel[k] *= mul;
                }
            }
            InitKind::DeceleratingBurstFast => {
                effect.velocity = [
                    (rng.get_random_f32_in_range(256.0) - 128.0) / 12.0,
                    (rng.get_random_f32_in_range(256.0) - 128.0) / 12.0,
                    0.0,
                ];
                effect.accel = [
                    -effect.velocity[0] / 19.0,
                    -effect.velocity[1] / 19.0,
                    -effect.velocity[2] / 19.0,
                ];
                for k in 0..3 {
                    effect.velocity[k] *= mul;
                    effect.accel[k] *= mul;
                }
            }
            InitKind::TwoD => effect.draw_type = 2,
            InitKind::RandomDir => {
                effect.emitter_pos = [effect.pos[0], effect.pos[1], 0.0];
                let angle = rng.get_random_f32_in_range(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                effect.direction = [angle.cos(), angle.sin(), 0.0];
            }
            InitKind::RandomDirWithSpeed => {
                let angle = if effect.custom[0] > -990.0 {
                    zun_math::reduce_angle(effect.custom[0])
                } else {
                    rng.get_random_f32_in_range(std::f32::consts::TAU)
                        - std::f32::consts::PI
                };
                effect.emitter_pos = [effect.pos[0], effect.pos[1], 0.0];
                let speed = rng.get_random_f32_in_range(1.5) + 1.0;
                effect.direction = [angle.cos() * speed, angle.sin() * speed, 0.0];
            }
            InitKind::WeatherForward => {
                weather_forward_init(effect, rng, ctx, mul);
            }
            InitKind::WeatherVortex | InitKind::WeatherBackward
            | InitKind::WeatherSlow | InitKind::WeatherFalling => {
                weather_spin_init(effect, kind, rng, ctx, mul);
            }
        }
    }

    /// `SpawnEffect`: up to `count` copies of effect `id`.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_effect(
        &mut self,
        id: i32,
        pos: [f32; 3],
        count: i32,
        color: u32,
        rng: &mut Rng,
        ctx: &EffectCtx,
        mgr: Option<&AnmManager>,
    ) -> Option<usize> {
        if id < 0 || id as usize >= EFFECT_MAPPING.len() || count <= 0 {
            return None;
        }
        // `EffectManager::SpawnEffect` (`effect.cpp:469-519`): one cyclic scan
        // of at most 400 slots total across all `count` spawns.
        let mut remaining = count;
        for _ in 0..MAX_NORMAL_EFFECTS {
            let slot = self.next_index;
            self.next_index = (self.next_index + 1) % MAX_NORMAL_EFFECTS;
            if self.effects[slot].in_use {
                continue;
            }
            self.prepare(slot, id, pos, [0.0; 3], color, rng, ctx, mgr, true);
            remaining -= 1;
            if remaining == 0 {
                return Some(slot);
            }
        }
        None
    }

    /// `EffectManager::SpawnEffectWithVelocity`: same as `SpawnEffect` with a
    /// starting velocity/custom vector and without the `0x1000` sprite flag.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_effect_with_velocity(
        &mut self,
        id: i32,
        pos: [f32; 3],
        velocity: [f32; 3],
        count: i32,
        color: u32,
        rng: &mut Rng,
        ctx: &EffectCtx,
        mgr: Option<&AnmManager>,
    ) -> Option<usize> {
        if id < 0 || id as usize >= EFFECT_MAPPING.len() || count <= 0 {
            return None;
        }
        // `EffectManager::SpawnEffectWithVelocity` (`effect.cpp:527-576`): one
        // cyclic scan of at most 400 slots total across all `count` spawns.
        let mut remaining = count;
        for _ in 0..MAX_NORMAL_EFFECTS {
            let slot = self.next_index;
            self.next_index = (self.next_index + 1) % MAX_NORMAL_EFFECTS;
            if self.effects[slot].in_use {
                continue;
            }
            self.prepare(slot, id, pos, velocity, color, rng, ctx, mgr, false);
            remaining -= 1;
            if remaining == 0 {
                return Some(slot);
            }
        }
        None
    }

    /// `EffectManager::SpawnReservedEffect`: fixed slot `slot` in the 8-slot
    /// reserved bank (`effects[slot + 400]`); `count` is unused in C++.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_reserved_effect(
        &mut self,
        id: i32,
        pos: [f32; 3],
        slot: i32,
        _count: i32,
        color: u32,
        rng: &mut Rng,
        ctx: &EffectCtx,
        mgr: Option<&AnmManager>,
    ) -> Option<usize> {
        if id < 0 || id as usize >= EFFECT_MAPPING.len() {
            return None;
        }
        let slot = MAX_NORMAL_EFFECTS + slot.clamp(0, 7) as usize;
        self.prepare(slot, id, pos, [0.0; 3], color, rng, ctx, mgr, true);
        Some(slot)
    }

    /// `EffectManager::ModifyEffect1eAcceleration` (`ExInsEffect1eAccel`, EX 9):
    /// accelerates falling weather effects (`effect_id == 30`) along `-Z`.
    pub fn modify_effect_1e_acceleration(&mut self) {
        for e in &mut self.effects[..MAX_NORMAL_EFFECTS] {
            if e.in_use && e.effect_id == 30 {
                e.accel[2] = -0.01;
            }
        }
    }

    /// `EffectManager::ShiftEffectsAfterCameraTeleport`: keeps weather layers
    /// aligned when a `.std` stage camera teleports.
    pub fn shift_effects_after_camera_teleport(&mut self, shift: [f32; 3]) {
        for e in &mut self.effects[..MAX_NORMAL_EFFECTS] {
            if e.in_use && (e.effect_id == 20 || e.effect_id == 31) {
                e.base_pos[0] += shift[0];
                e.base_pos[1] += shift[1];
                e.base_pos[2] += shift[2];
            }
        }
    }

    /// `EffectManager::OnUpdate`: run the per-type callback and the ANM script,
    /// retire finished effects and rebuild the draw layers.
    pub fn on_update(&mut self, mgr: &AnmManager, ctx: &EffectCtx, rng: &mut Rng) {
        self.layer = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        self.active_effects = 0;
        for i in 0..MAX_EFFECTS {
            if !self.effects[i].in_use {
                continue;
            }
            self.active_effects += 1;
            let kind = self.effects[i].update;
            let keep = update_effect(&mut self.effects[i], kind, ctx);
            if !keep {
                self.effects[i].in_use = false;
                continue;
            }
            self.effects[i].vm.tick_with_rng(mgr, rng);
            if self.effects[i].vm.finished {
                self.effects[i].in_use = false;
                continue;
            }
            let eff = &mut self.effects[i];
            crate::timer::tick_timer(
                &mut eff.timer,
                &mut eff.timer_sub,
                crate::timer::game_speed(),
            );
            let draw_type = self.effects[i].draw_type;
            let blend = self.effects[i].vm.blend_mode;
            let layer = if draw_type == 1 || draw_type == 3 {
                1
            } else if draw_type == 0 {
                if blend != 0 {
                    3
                } else {
                    0
                }
            } else {
                2
            };
            self.layer[layer].push(i);
        }
        self.frame_counter += 1;
    }

    /// Projects a 3D weather billboard (`draw_type == 1`) through the
    /// active stage camera onto playfield screen coordinates, returning
    /// `Some((screen_x, screen_y, perspective_scale))` when in front of camera.
    #[must_use]
    pub fn project_weather_billboard(
        world_pos: [f32; 3],
        cam_pos: [f32; 3],
        cam_look: [f32; 3],
    ) -> Option<(f32, f32, f32)> {
        use crate::gui::{PLAYFIELD_H, PLAYFIELD_W};
        let fwd = normalize3(cam_look);
        let fwd = if fwd[0] == 0.0 && fwd[1] == 0.0 && fwd[2] == 0.0 {
            [0.0, 0.0, 1.0]
        } else {
            fwd
        };
        let world_up = [0.0f32, 1.0, 0.0];
        let mut right = [
            world_up[1] * fwd[2] - world_up[2] * fwd[1],
            world_up[2] * fwd[0] - world_up[0] * fwd[2],
            world_up[0] * fwd[1] - world_up[1] * fwd[0],
        ];
        if right[0] * right[0] + right[1] * right[1] + right[2] * right[2] < 1e-6 {
            right = [1.0, 0.0, 0.0];
        } else {
            right = normalize3(right);
        }
        let cam_up = [
            fwd[1] * right[2] - fwd[2] * right[1],
            fwd[2] * right[0] - fwd[0] * right[2],
            fwd[0] * right[1] - fwd[1] * right[0],
        ];
        let rel = [
            world_pos[0] - cam_pos[0],
            world_pos[1] - cam_pos[1],
            world_pos[2] - cam_pos[2],
        ];
        let cz = rel[0] * fwd[0] + rel[1] * fwd[1] + rel[2] * fwd[2];
        if !(1.0..=900.0).contains(&cz) {
            return None;
        }
        let cx = rel[0] * right[0] + rel[1] * right[1] + rel[2] * right[2];
        let cy = rel[0] * cam_up[0] + rel[1] * cam_up[1] + rel[2] * cam_up[2];
        let focal = (PLAYFIELD_H * 0.5) / (std::f32::consts::FRAC_PI_6 * 0.5).tan();
        let inv_z = focal / cz;
        let sx = PLAYFIELD_X + PLAYFIELD_W * 0.5 + cx * inv_z;
        let sy = PLAYFIELD_Y + PLAYFIELD_H * 0.5 - cy * inv_z;
        if sx < PLAYFIELD_X - 48.0
            || sx > PLAYFIELD_X + PLAYFIELD_W + 48.0
            || sy < PLAYFIELD_Y - 48.0
            || sy > PLAYFIELD_Y + PLAYFIELD_H + 48.0
        {
            return None;
        }
        let scale = (120.0 / cz).clamp(0.2, 2.5);
        Some((sx, sy, scale))
    }

    /// `EffectManager::DrawLayer1Effects` colour multiplication for effect 20.
    fn weather_color(&self, e: &Effect) -> u32 {
        let mut color = e.vm.color;
        if e.effect_id == 20 {
            let mul = self.global_color_mul;
            let scale_ch = |shift: u32, m: f32| -> u32 {
                let c = ((color >> shift) & 0xff) as f32;
                (c * m).clamp(0.0, 255.0) as u32
            };
            let r = scale_ch(16, mul[0]);
            let g = scale_ch(8, mul[1]);
            let b = scale_ch(0, mul[2]);
            let a = scale_ch(24, mul[3]);
            color = (a << 24) | (r << 16) | (g << 8) | b;
        }
        color
    }

    /// `EffectManager::DrawLayer1Effects`:
    /// - `drawType == 1` billboards via `AnmManager::DrawBillboard`;
    /// - `drawType == 3` via `AnmManager::DrawProjected`.
    pub fn draw_layer1(&self, mgr: &AnmManager) {
        let (cam_pos, cam_look, cam_up, cam_fov) =
            crate::stage::global_camera_full();
        for &i in &self.layer[1] {
            let e = &self.effects[i];
            if e.vm.active_sprite_id < 0 || !e.vm.visible || !e.vm.active {
                continue;
            }
            if e.draw_type == 3 {
                // Stage 3 crescent: DrawProjected (256x256 world quad).
                draw_projected_effect(mgr, e, cam_pos, cam_look, cam_up, cam_fov);
            } else {
                draw_billboard_effect(
                    mgr,
                    e,
                    self.weather_color(e),
                    cam_pos,
                    cam_look,
                    cam_up,
                    cam_fov,
                );
            }
        }
    }

    /// `EffectManager::OnDraw`: draws layer 0 with `AnmManager::Draw`,
    /// layer 2 with `AnmManager::DrawBillboard`, then layer 3 with
    /// `AnmManager::Draw`.
    pub fn on_draw(&self, mgr: &AnmManager) {
        for &i in &self.layer[0] {
            let e = &self.effects[i];
            if e.vm.active_sprite_id < 0 || !e.vm.visible || !e.vm.active {
                continue;
            }
            let _ = mgr.draw_vm_screen_at(
                &e.vm,
                e.pos[0] + PLAYFIELD_X,
                e.pos[1] + PLAYFIELD_Y,
            );
        }
        if !self.layer[2].is_empty() {
            let (cam_pos, cam_look, cam_up, cam_fov) =
                crate::stage::global_camera_full();
            for &i in &self.layer[2] {
                let e = &self.effects[i];
                if e.vm.active_sprite_id < 0 || !e.vm.visible || !e.vm.active {
                    continue;
                }
                draw_billboard_effect(
                    mgr,
                    e,
                    e.vm.color,
                    cam_pos,
                    cam_look,
                    cam_up,
                    cam_fov,
                );
            }
        }
        for &i in &self.layer[3] {
            let e = &self.effects[i];
            if e.vm.active_sprite_id < 0 || !e.vm.visible || !e.vm.active {
                continue;
            }
            let _ = mgr.draw_vm_screen_at(
                &e.vm,
                e.pos[0] + PLAYFIELD_X,
                e.pos[1] + PLAYFIELD_Y,
            );
        }
    }
}



/// `AnmManager::CalcBillboardTransform` (`AnmManager.cpp:1188-1262`):
/// projects the effect's world position through the stage camera and sizes
/// the quad from the projected camera-right unit vector, then rotates it in
/// screen space around the projected centre.
#[allow(clippy::too_many_arguments)]
fn billboard_screen_quad(
    pos: [f32; 3],
    scale: [f32; 2],
    rot_z: f32,
    anchor: i32,
    sprite_w: f32,
    sprite_h: f32,
    cam_pos: [f32; 3],
    cam_look: [f32; 3],
    cam_up: [f32; 3],
    cam_fov: f32,
) -> Option<[[f32; 2]; 4]> {
    use crate::compat::d3dx::{
        d3dx_matrix_look_at_lh, d3dx_matrix_perspective_fov_lh, d3dx_vec3_cross,
        d3dx_vec3_normalize, d3dx_vec3_project, D3DXMATRIX, D3DVIEWPORT8, D3DXVECTOR3,
    };
    let eye = D3DXVECTOR3::new(cam_pos[0], cam_pos[1], cam_pos[2]);
    let at = D3DXVECTOR3::new(
        cam_pos[0] + cam_look[0],
        cam_pos[1] + cam_look[1],
        cam_pos[2] + cam_look[2],
    );
    let up = D3DXVECTOR3::new(cam_up[0], cam_up[1], cam_up[2]);
    let view = d3dx_matrix_look_at_lh(&eye, &at, &up);
    let proj = d3dx_matrix_perspective_fov_lh(
        cam_fov.clamp(0.15, 2.2),
        PLAYFIELD_W / PLAYFIELD_H,
        30.0,
        1800.0,
    );
    // `GameManager::OnUpdate` sets `g_App.viewport` to `arena`, the playfield
    // rectangle `(32, 16, 384, 448)`; `SpriteEngine::ProjectSprite` projects
    // against that viewport.
    let viewport = D3DVIEWPORT8 {
        x: PLAYFIELD_X as u32,
        y: PLAYFIELD_Y as u32,
        width: PLAYFIELD_W as u32,
        height: PLAYFIELD_H as u32,
        minZ: 0.0,
        maxZ: 1.0,
    };
    // Stage::UpdateCamera: cameraRight = normalize(camera.at x camera.up).
    let look_v = D3DXVECTOR3::new(cam_look[0], cam_look[1], cam_look[2]);
    let right_v = d3dx_vec3_normalize(&d3dx_vec3_cross(&look_v, &up));
    let right = D3DXVECTOR3::new(right_v.x, right_v.y, right_v.z);

    let mut world = D3DXMATRIX::identity();
    world.m[3][0] = pos[0];
    world.m[3][1] = pos[1];
    world.m[3][2] = pos[2];
    let origin = D3DXVECTOR3::new(0.0, 0.0, 0.0);
    let center = d3dx_vec3_project(&origin, &viewport, &proj, &view, &world);
    if center.z < 0.0 || center.z > 1.0 {
        return None;
    }
    let right_proj = d3dx_vec3_project(&right, &viewport, &proj, &view, &world);
    let dx = right_proj.x - center.x;
    let dy = right_proj.y - center.y;
    let half_length = (dx * dx + dy * dy).sqrt() * 0.5;
    let half_w = half_length * sprite_w * scale[0];
    let half_h = half_length * sprite_h * scale[1];
    let (sin_z, cos_z) = rot_z.sin_cos();
    let mut corners = [[0.0f32; 2]; 4];
    let local = [
        (-half_w, -half_h),
        (half_w, -half_h),
        (-half_w, half_h),
        (half_w, half_h),
    ];
    for (i, (w, h)) in local.iter().enumerate() {
        corners[i] = [
            w * cos_z - h * sin_z + center.x,
            w * sin_z + h * cos_z + center.y,
        ];
    }
    if anchor & 1 != 0 {
        for c in &mut corners {
            c[0] += half_w;
        }
    }
    if anchor & 2 != 0 {
        for c in &mut corners {
            c[1] += half_h;
        }
    }
    Some(corners)
}

/// `AnmManager::DrawBillboard` (`AnmManager.cpp:1265-1288`).
fn draw_billboard_effect(
    mgr: &AnmManager,
    e: &Effect,
    color: u32,
    cam_pos: [f32; 3],
    cam_look: [f32; 3],
    cam_up: [f32; 3],
    cam_fov: f32,
) {
    if (color >> 24) == 0 {
        return;
    }
    let color = mgr.modulate_color(color);
    let Some(sp) = mgr.get_sprite(&e.anm_key, e.vm.active_sprite_id) else {
        return;
    };
    let Some(corners) = billboard_screen_quad(
        e.pos,
        e.vm.scale,
        e.vm.rotation[2],
        e.vm.anchor,
        sp.width,
        sp.height,
        cam_pos,
        cam_look,
        cam_up,
        cam_fov,
    ) else {
        return;
    };
    // `SpriteEngine::DrawQuad` adds the global shake offset to every vertex.
    let [ox, oy] = mgr.offset();
    let corners = corners.map(|[x, y]| [x + ox, y + oy]);
    let u0 = sp.u0 + e.vm.uv_scroll[0];
    let v0 = sp.v0 + e.vm.uv_scroll[1];
    let u1 = sp.u1 + e.vm.uv_scroll[0];
    let v1 = sp.v1 + e.vm.uv_scroll[1];
    let uvs = [[u0, v0], [u1, v0], [u0, v1], [u1, v1]];
    crate::spriteengine::draw_textured_quad_corners(sp.texture_id, corners, uvs, color, e.vm.additive);
}

/// `AnmManager::DrawProjected` / `CalcProjectedTransform`: projects the
/// fixed `vertexBufferContents` quad (-128..128 in world units) through the
/// stage camera using the VM's scale/rotation/anchor.
fn draw_projected_effect(
    mgr: &AnmManager,
    e: &Effect,
    cam_pos: [f32; 3],
    cam_look: [f32; 3],
    cam_up: [f32; 3],
    cam_fov: f32,
) {
    use crate::compat::d3dx::{
        d3dx_matrix_look_at_lh, d3dx_matrix_multiply, d3dx_matrix_perspective_fov_lh,
        d3dx_matrix_rotation_x, d3dx_matrix_rotation_y, d3dx_matrix_rotation_z,
        d3dx_vec3_project, D3DXMATRIX, D3DVIEWPORT8, D3DXVECTOR3,
    };
    if (e.vm.color >> 24) == 0 {
        return;
    }
    let color = mgr.modulate_color(e.vm.color);
    let Some(sp) = mgr.get_sprite(&e.anm_key, e.vm.active_sprite_id) else {
        return;
    };
    let eye = D3DXVECTOR3::new(cam_pos[0], cam_pos[1], cam_pos[2]);
    let at = D3DXVECTOR3::new(
        cam_pos[0] + cam_look[0],
        cam_pos[1] + cam_look[1],
        cam_pos[2] + cam_look[2],
    );
    let up = D3DXVECTOR3::new(cam_up[0], cam_up[1], cam_up[2]);
    let view = d3dx_matrix_look_at_lh(&eye, &at, &up);
    let proj = d3dx_matrix_perspective_fov_lh(
        cam_fov.clamp(0.15, 2.2),
        PLAYFIELD_W / PLAYFIELD_H,
        30.0,
        1800.0,
    );
    // CalcProjectedTransform: scale, Rx, Ry, Rz, then overwrite translation.
    let mut world = D3DXMATRIX::identity();
    world.m[0][0] = e.vm.scale[0];
    world.m[1][1] = e.vm.scale[1];
    if e.vm.rotation[0] != 0.0 {
        world = d3dx_matrix_multiply(&world, &d3dx_matrix_rotation_x(e.vm.rotation[0]));
    }
    if e.vm.rotation[1] != 0.0 {
        world = d3dx_matrix_multiply(&world, &d3dx_matrix_rotation_y(e.vm.rotation[1]));
    }
    if e.vm.rotation[2] != 0.0 {
        world = d3dx_matrix_multiply(&world, &d3dx_matrix_rotation_z(e.vm.rotation[2]));
    }
    let tx = if e.vm.anchor & 1 != 0 {
        (sp.width * e.vm.scale[0]).abs() * 0.5 + e.pos[0]
    } else {
        e.pos[0]
    };
    let ty = if e.vm.anchor & 2 != 0 {
        (sp.height * e.vm.scale[1]).abs() * 0.5 + e.pos[1]
    } else {
        e.pos[1]
    };
    world.m[3][0] = tx;
    world.m[3][1] = ty;
    world.m[3][2] = e.pos[2];
    let viewport = D3DVIEWPORT8 {
        x: PLAYFIELD_X as u32,
        y: PLAYFIELD_Y as u32,
        width: PLAYFIELD_W as u32,
        height: PLAYFIELD_H as u32,
        minZ: 0.0,
        maxZ: 1.0,
    };
    let local = [
        D3DXVECTOR3::new(-128.0, -128.0, 0.0),
        D3DXVECTOR3::new(128.0, -128.0, 0.0),
        D3DXVECTOR3::new(-128.0, 128.0, 0.0),
        D3DXVECTOR3::new(128.0, 128.0, 0.0),
    ];
    let mut corners = [[0.0f32; 2]; 4];
    for (i, p) in local.iter().enumerate() {
        let q = d3dx_vec3_project(p, &viewport, &proj, &view, &world);
        corners[i] = [q.x, q.y];
    }
    let uvs = [
        [sp.u0, sp.v0],
        [sp.u1, sp.v0],
        [sp.u0, sp.v1],
        [sp.u1, sp.v1],
    ];
    crate::spriteengine::draw_textured_quad_corners(sp.texture_id, corners, uvs, color, e.vm.additive);
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-12 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0; 3]
    }
}

/// `EffectManager::InitWeatherForward`.
fn weather_forward_init(e: &mut Effect, rng: &mut Rng, ctx: &EffectCtx, mul: f32) {
    let inv = [-ctx.cam_look[0], -ctx.cam_look[1], -ctx.cam_look[2]];
    e.base_pos = [
        ctx.cam_look[0] + ctx.cam_pos[0] + rng.get_random_f32_in_range(120.0) - 60.0
            + inv[0] / 2.0,
        ctx.cam_look[1] + ctx.cam_pos[1] + rng.get_random_f32_in_range(200.0) - 100.0
            + inv[1] / 2.0,
        ctx.cam_look[2] + ctx.cam_pos[2] + rng.get_random_f32_in_range(100.0) - 100.0
            + inv[2] / 2.0,
    ];
    e.velocity = [
        rng.get_random_f32_in_range(0.06) - 0.03 + e.custom[0],
        rng.get_random_f32_in_range(0.06) - 0.03 + e.custom[1],
        rng.get_random_f32_in_range(0.1) + 0.03 + e.custom[2],
    ];
    e.accel = [
        rng.get_random_f32_in_range(0.0002) - 0.0001,
        rng.get_random_f32_in_range(0.0002) - 0.0001,
        0.0,
    ];
    for k in 0..3 {
        e.velocity[k] *= mul;
        e.accel[k] *= mul;
    }
    e.draw_type = 1;
    e.vm.rotation[2] =
        rng.get_random_f32_in_range(std::f32::consts::TAU) - std::f32::consts::PI;
    e.vm.rotation[0] =
        rng.get_random_f32_in_range(std::f32::consts::PI / 100.0) - std::f32::consts::PI / 200.0;
    weather_sprite(e, rng, ctx);
}

/// `InitWeather{Vortex,Backward,Slow,Falling}`: shared setup + per-variant
/// velocity.
fn weather_spin_init(e: &mut Effect, kind: InitKind, rng: &mut Rng, ctx: &EffectCtx, mul: f32) {
    match kind {
        InitKind::WeatherVortex => {
            e.base_pos = [
                rng.get_random_f32_in_range(160.0) - 80.0,
                rng.get_random_f32_in_range(160.0) - 80.0,
                rng.get_random_f32_in_range(100.0) - 50.0,
            ];
            let div = if e.custom[0].abs() > 1e-6 {
                e.custom[0]
            } else {
                1.0
            };
            e.velocity = [
                -e.base_pos[1] / div,
                e.base_pos[0] / div,
                rng.get_random_f32_in_range(0.1) + 0.09,
            ];
        }
        InitKind::WeatherBackward => {
            e.base_pos = [
                rng.get_random_f32_in_range(160.0) - 80.0,
                rng.get_random_f32_in_range(160.0) - 80.0,
                rng.get_random_f32_in_range(100.0) - 50.0,
            ];
            let div = if e.custom[0].abs() > 1e-6 {
                e.custom[0]
            } else {
                1.0
            };
            e.velocity = [
                -e.base_pos[1] / div,
                e.base_pos[0] / div,
                -rng.get_random_f32_in_range(0.2) - 0.06,
            ];
        }
        InitKind::WeatherSlow => {
            e.base_pos = [
                rng.get_random_f32_in_range(160.0) - 80.0,
                rng.get_random_f32_in_range(160.0) - 80.0,
                rng.get_random_f32_in_range(100.0) - 100.0,
            ];
            e.velocity = [
                rng.get_random_f32_in_range(0.06) - 0.03 + e.custom[0],
                rng.get_random_f32_in_range(0.06) - 0.03 + e.custom[1],
                rng.get_random_f32_in_range(0.02) + 0.01 + e.custom[2],
            ];
        }
        _ => {
            // WeatherFalling
            e.base_pos = [
                rng.get_random_f32_in_range(160.0) - 80.0,
                rng.get_random_f32_in_range(160.0) - 80.0,
                rng.get_random_f32_in_range(200.0),
            ];
            e.velocity = [
                rng.get_random_f32_in_range(0.06) - 0.03 + e.custom[0],
                rng.get_random_f32_in_range(0.06) - 0.03 + e.custom[1],
                -rng.get_random_f32_in_range(0.1) + e.custom[2],
            ];
        }
    }
    e.base_pos[0] += ctx.cam_look[0] / 2.0 + ctx.cam_pos[0];
    e.base_pos[1] += ctx.cam_look[1] / 2.0 + ctx.cam_pos[1];
    e.base_pos[2] += ctx.cam_look[2] / 2.0 + ctx.cam_pos[2];
    // `InitWeatherVortex/Backward/Falling` scale velocity; `WeatherSlow`
    // does not (`EffectManager.cpp:415-465`).
    if matches!(
        kind,
        InitKind::WeatherVortex | InitKind::WeatherBackward | InitKind::WeatherFalling
    ) {
        for v in &mut e.velocity {
            *v *= mul;
        }
    }
    e.draw_type = 1;
    e.vm.rotation[2] =
        rng.get_random_f32_in_range(std::f32::consts::TAU) - std::f32::consts::PI;
    e.vm.rotation[0] =
        rng.get_random_f32_in_range(std::f32::consts::PI / 50.0) - std::f32::consts::PI / 100.0;
    e.accel = [0.0; 3];
    if matches!(kind, InitKind::WeatherFalling) {
        e.vm.angle_vel[2] *= 2.0;
        e.accel[2] = -0.015;
    }
    if matches!(
        kind,
        InitKind::WeatherBackward | InitKind::WeatherSlow | InitKind::WeatherFalling
    ) {
        e.vm.active_sprite_id = CHERRY_PETAL_SPRITE;
        e.vm.color = (e.vm.color & 0xff00_0000) | 0x00ff_ffff;
    } else {
        weather_sprite(e, rng, ctx);
    }
}

/// Cherry-ratio chance that a weather particle is drawn as a petal.
fn weather_sprite(e: &mut Effect, rng: &mut Rng, ctx: &EffectCtx) {
    let chance = if ctx.cherry_max > 0 {
        ctx.cherry * 100 / ctx.cherry_max
    } else {
        0
    };
    if chance as u32 >= rng.get_random_u32_in_range(100) {
        e.vm.active_sprite_id = CHERRY_PETAL_SPRITE;
        e.vm.color = (e.vm.color & 0xff00_0000) | 0x00ff_ffff;
    }
}


/// Runs one effect's `updateCallback`. `false` retires the effect.
fn update_effect(e: &mut Effect, kind: UpdateKind, ctx: &EffectCtx) -> bool {
    match kind {
        UpdateKind::None | UpdateKind::NoOp => true,
        UpdateKind::Physics => {
            for k in 0..3 {
                e.pos[k] += e.velocity[k];
                e.velocity[k] += e.accel[k];
            }
            true
        }
        UpdateKind::Orbit => orbit_update(e),
        UpdateKind::Gather60 => {
            let distance = 256.0 - e.timer as f32 * 256.0 / 60.0;
            e.pos = [
                e.direction[0] * distance + e.emitter_pos[0],
                e.direction[1] * distance + e.emitter_pos[1],
                0.0,
            ];
            true
        }
        UpdateKind::Gather240 => {
            let distance = 256.0 - e.timer as f32 * 256.0 / 240.0;
            e.pos = [
                e.direction[0] * distance + e.emitter_pos[0],
                e.direction[1] * distance + e.emitter_pos[1],
                e.direction[2] * distance + e.emitter_pos[2],
            ];
            true
        }
        UpdateKind::Burst30 => {
            let distance = e.timer as f32 * 256.0 / 30.0;
            e.pos = [
                e.direction[0] * distance + e.emitter_pos[0],
                e.direction[1] * distance + e.emitter_pos[1],
                e.direction[2] * distance + e.emitter_pos[2],
            ];
            true
        }
        UpdateKind::BurstEaseOut30 => {
            let mut t = e.timer as f32 / 90.0;
            t = 1.0 - (1.0 - t) * (1.0 - t);
            e.pos = [
                e.direction[0] * t * 128.0 + e.emitter_pos[0],
                e.direction[1] * t * 128.0 + e.emitter_pos[1],
                0.0,
            ];
            true
        }
        UpdateKind::AttachCamera => {
            e.draw_type = 1;
            e.base_pos = [
                ctx.cam_look[0] + ctx.cam_pos[0],
                ctx.cam_look[1] + ctx.cam_pos[1],
                ctx.cam_look[2] + ctx.cam_pos[2],
            ];
            e.pos = e.base_pos;
            e.pos[2] = 0.0;
            e.draw_type = 3;
            true
        }
        UpdateKind::AttachPlayer => {
            if e.vm.finished {
                return false;
            }
            e.pos = [ctx.player_pos[0], ctx.player_pos[1], 0.0];
            true
        }
        UpdateKind::Weather => weather_update(e, ctx),
    }
}

/// `EffectManager::UpdateOrbitEffect` (Rodrigues rotation around `direction`).
fn orbit_update(e: &mut Effect) -> bool {
    let axis = normalize3(e.direction);
    let theta = 2.0 * e.angle_vel;
    let (sin_t, cos_t) = theta.sin_cos();

    // `EffectManager.cpp:168-179`: the degenerate branch assigns the unit
    // X axis to `orbitAxis` (unused afterwards) and leaves `orbitOffset`
    // unnormalised, so an axis parallel to Z produces a zero orbit radius.
    let offset_raw = [axis[1], -axis[0], 0.0];
    let offset = if offset_raw[0] * offset_raw[0] + offset_raw[1] * offset_raw[1] < 0.00001 {
        offset_raw
    } else {
        normalize3(offset_raw)
    };
    let v = [
        offset[0] * e.radius,
        offset[1] * e.radius,
        offset[2] * e.radius,
    ];
    let k = axis;
    let kxv = [
        k[1] * v[2] - k[2] * v[1],
        k[2] * v[0] - k[0] * v[2],
        k[0] * v[1] - k[1] * v[0],
    ];
    let kdv = k[0] * v[0] + k[1] * v[1] + k[2] * v[2];
    let rot = [
        v[0] * cos_t + kxv[0] * sin_t + k[0] * kdv * (1.0 - cos_t),
        v[1] * cos_t + kxv[1] * sin_t + k[1] * kdv * (1.0 - cos_t),
        v[2] * cos_t + kxv[2] * sin_t + k[2] * kdv * (1.0 - cos_t),
    ];
    e.pos = [
        rot[0] + e.emitter_pos[0],
        rot[1] + e.emitter_pos[1],
        rot[2] * 6.0 + e.emitter_pos[2],
    ];

    if e.is_fading_out {
        e.fade_out_time += 1;
        if e.fade_out_time >= 16 {
            return false;
        }
        let ratio = 1.0 - e.fade_out_time as f32 / 16.0;
        let alpha = (ratio * 255.0) as u32;
        e.vm.color = (e.vm.color & 0x00ff_ffff) | (alpha << 24);
        let scale = 2.0 - ratio;
        e.vm.scale = [scale, scale];
    }
    true
}

/// `EffectManager::UpdateWeatherPhysics`.
fn weather_update(e: &mut Effect, ctx: &EffectCtx) -> bool {
    for k in 0..3 {
        e.velocity[k] += e.accel[k];
        e.base_pos[k] += e.velocity[k];
    }
    e.pos = e.base_pos;
    let dir = normalize3([
        e.pos[0] - ctx.cam_pos[0],
        e.pos[1] - ctx.cam_pos[1],
        e.pos[2] - ctx.cam_pos[2],
    ]);
    let look = normalize3(ctx.cam_look);
    let dot = look[0] * dir[0] + look[1] * dir[1] + look[2] * dir[2];
    if dot < 0.94 {
        return false;
    }
    e.vm.rotation[2] = zun_math::reduce_angle(e.vm.rotation[2] + e.vm.rotation[0]);
    e.pos[2] < 0.0
}

/// The global `g_EffectManager`.
pub fn global_effects() -> &'static std::sync::Mutex<EffectManager> {
    static FX: std::sync::OnceLock<std::sync::Mutex<EffectManager>> = std::sync::OnceLock::new();
    FX.get_or_init(|| std::sync::Mutex::new(EffectManager::new()))
}


#[cfg(test)]
mod tests {
    use super::*;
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

    /// `AnmManager` with `etama.anm` holding the given scripts.
    fn manager_with_etama(scripts: Vec<(u32, Vec<AnmInstr>)>) -> AnmManager {
        let mut mgr = AnmManager::new();
        let mut anm = LoadedAnm {
            script_sprite_offsets: std::collections::HashMap::new(),
            name: "etama.anm".to_owned(),
            sprites: HashMap::new(),
            scripts: HashMap::new(),
            entries: Vec::new(),
            texture_ids: Vec::new(),
        };
        for (id, instrs) in scripts {
            anm.scripts.insert(id, instrs);
        }
        mgr.loaded.insert("etama.anm".to_owned(), anm);
        mgr
    }

    fn ctx() -> EffectCtx {
        EffectCtx::default()
    }

    #[test]
    fn mapping_uses_anm_offset_relative_script_ids() {
        assert_eq!(EFFECT_MAPPING[0].anm, AnmSource::Etama);
        assert_eq!(EFFECT_MAPPING[0].script, 0x2ab - 0x200);
        assert_eq!(EFFECT_MAPPING[13].script, 0x2bc - 0x200);
        assert_eq!(EFFECT_MAPPING[16].anm, AnmSource::Eff);
        assert_eq!(EFFECT_MAPPING[16].script, 0);
        assert_eq!(EFFECT_MAPPING[23].anm, AnmSource::StageBg);
        assert_eq!(EFFECT_MAPPING[23].script, 4);
        assert_eq!(EFFECT_MAPPING[25].script, 0x2da - 0x200);
        assert_eq!(EFFECT_MAPPING[28].script, 0x2db - 0x200);
        assert_eq!(EFFECT_MAPPING[3].update, UpdateKind::Physics);
        assert_eq!(EFFECT_MAPPING[3].init, InitKind::DeceleratingBurst);
    }

    #[test]
    fn spawn_initialises_physics_and_fills_the_pool() {
        // `0x2ae - ANM_OFFSET_BULLETS` = effect 3's `etama` script.
        let mgr = manager_with_etama(vec![(0xae, vec![instr(3, 0, &[1]), instr(20, 0, &[])])]);
        let mut fx = EffectManager::new();
        fx.reset_for_stage(1);
        let mut rng = Rng::new(0x7e57);
        let slot = fx
            .spawn_effect(3, [10.0, 20.0, 0.0], 2, 0xffff_ffff, &mut rng, &ctx(), Some(&mgr))
            .expect("two slots");
        assert_eq!(slot, 1, "the second particle lands in slot 1");
        assert!(fx.effects[0].in_use && fx.effects[1].in_use);
        assert_eq!(fx.effects[0].effect_id, 3);
        assert_eq!(fx.effects[0].anm_key, "etama.anm");
        assert!(fx.effects[0].velocity[0].abs() > 0.0, "burst velocity set");

        let vx = fx.effects[0].velocity[0];
        fx.on_update(&mgr, &ctx(), &mut rng);
        assert_eq!(fx.active_effects, 2);
        assert!(
            (fx.effects[0].pos[0] - (10.0 + vx)).abs() < 1e-4,
            "physics integrates pos += velocity"
        );
        assert!(
            fx.effects[0].velocity[0].abs() < vx.abs(),
            "accel decelerates the burst"
        );
        assert_eq!(fx.layer[0].len(), 2, "both draw in the 2D layer");
    }

    #[test]
    fn spawn_variants_match_z_write_disable_flags() {
        let mgr = manager_with_etama(vec![
            (0xae, vec![instr(3, 0, &[1]), instr(20, 0, &[])]),
            (0xda, vec![instr(3, 0, &[1]), instr(20, 0, &[])]),
        ]);
        let mut fx = EffectManager::new();
        fx.reset_for_stage(1);
        let mut rng = Rng::new(0x7e57);
        let normal = fx
            .spawn_effect(3, [0.0; 3], 1, 0xffff_ffff, &mut rng, &ctx(), Some(&mgr))
            .expect("normal slot");
        assert!(fx.effects[normal].vm.z_write_disable);
        let ex = fx
            .spawn_effect_with_velocity(
                3,
                [0.0; 3],
                [1.0; 3],
                1,
                0xffff_ffff,
                &mut rng,
                &ctx(),
                Some(&mgr),
            )
            .expect("ex slot");
        assert!(!fx.effects[ex].vm.z_write_disable);
        let special = fx
            .spawn_reserved_effect(
                25,
                [0.0; 3],
                1,
                0,
                0xffff_ffff,
                &mut rng,
                &ctx(),
                Some(&mgr),
            )
            .expect("special slot");
        assert!(fx.effects[special].vm.z_write_disable);
    }

    #[test]
    fn orbit_axis_parallel_to_z_matches_degenerate_cpp_fallback() {
        let mut degenerate = Effect {
            emitter_pos: [100.0, 200.0, 300.0],
            direction: [0.0, 0.0, 1.0],
            radius: 10.0,
            angle_vel: 0.5,
            ..Effect::empty()
        };
        assert!(orbit_update(&mut degenerate));
        assert_eq!(degenerate.pos, [100.0, 200.0, 300.0]);

        let mut lateral = Effect {
            emitter_pos: [100.0, 200.0, 300.0],
            direction: [1.0, 0.0, 0.0],
            radius: 10.0,
            angle_vel: 0.0,
            ..Effect::empty()
        };
        assert!(orbit_update(&mut lateral));
        assert!((lateral.pos[0] - 100.0).abs() < 1e-4);
        assert!((lateral.pos[1] - 190.0).abs() < 1e-4);
        assert!((lateral.pos[2] - 300.0).abs() < 1e-4);
    }

    #[test]
    fn special_effects_use_the_fixed_bank() {
        let mgr = manager_with_etama(vec![(0xda, vec![instr(3, 0, &[1]), instr(20, 0, &[])])]);
        let mut fx = EffectManager::new();
        fx.reset_for_stage(1);
        let mut rng = Rng::new(0x7e57);
        let slot = fx
            .spawn_reserved_effect(
                25,
                [0.0; 3],
                1,
                0,
                0xffff_ffff,
                &mut rng,
                &ctx(),
                Some(&mgr),
            )
            .expect("special slot");
        assert_eq!(slot, MAX_NORMAL_EFFECTS + 1);
        assert!(fx.effects[slot].in_use);
        fx.clear_effect(slot);
        assert!(!fx.effects[slot].in_use);
    }

    #[test]
    fn exited_script_retires_the_effect() {
        let mgr = manager_with_etama(vec![(0xae, vec![instr(3, 0, &[1]), instr(2, 0, &[])])]);
        let mut fx = EffectManager::new();
        fx.reset_for_stage(1);
        let mut rng = Rng::new(0x7e57);
        let slot = fx
            .spawn_effect(3, [0.0; 3], 1, 0xffff_ffff, &mut rng, &ctx(), Some(&mgr))
            .expect("slot");
        assert!(fx.effects[slot].vm.finished, "spawn executed ANM_EXIT");
        fx.on_update(&mgr, &ctx(), &mut rng);
        assert!(!fx.effects[slot].in_use, "finished effects leave the pool");
    }

    #[test]
    fn pool_exhaustion_returns_none() {
        let mgr = manager_with_etama(vec![(0xae, vec![instr(3, 0, &[1]), instr(20, 0, &[])])]);
        let mut fx = EffectManager::new();
        fx.reset_for_stage(1);
        let mut rng = Rng::new(0x7e57);
        for _ in 0..MAX_NORMAL_EFFECTS {
            assert!(fx
                .spawn_effect(3, [0.0; 3], 1, 0xffff_ffff, &mut rng, &ctx(), Some(&mgr))
                .is_some());
        }
        assert!(
            fx.spawn_effect(3, [0.0; 3], 1, 0xffff_ffff, &mut rng, &ctx(), Some(&mgr))
                .is_none(),
            "the normal bank is full"
        );
    }

    #[test]
    fn billboard_screen_quad_matches_camera_projection_and_rotation() {
        // Camera at origin looking +z, playfield viewport center is (224, 240).
        let quad = billboard_screen_quad(
            [0.0, 0.0, 100.0],
            [1.0, 1.0],
            0.0,
            0,
            64.0,
            64.0,
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0],
            std::f32::consts::FRAC_PI_3,
        )
        .expect("quad in front of camera");
        let cx = (quad[0][0] + quad[1][0]) * 0.5;
        let cy = (quad[0][1] + quad[2][1]) * 0.5;
        assert!((cx - (PLAYFIELD_X + PLAYFIELD_W * 0.5)).abs() < 1e-3);
        assert!((cy - (PLAYFIELD_Y + PLAYFIELD_H * 0.5)).abs() < 1e-3);
        let focal = (PLAYFIELD_H * 0.5) / (std::f32::consts::FRAC_PI_6).tan();
        let expected_half = focal / 100.0 * 32.0;
        assert!((quad[1][0] - quad[0][0]).abs() > 2.0 * expected_half * 0.95);
        assert!(
            billboard_screen_quad(
                [0.0, 0.0, -100.0],
                [1.0, 1.0],
                0.0,
                0,
                64.0,
                64.0,
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, 1.0, 0.0],
                std::f32::consts::FRAC_PI_3,
            )
            .is_none(),
            "behind-camera billboard is culled"
        );
    }

    #[test]
    fn weather_billboard_projection_maps_center_and_culls_behind_camera() {
        let cam_pos = [0.0, 0.0, 0.0];
        let cam_look = [0.0, 0.0, 1.0];
        let (sx, sy, scale) =
            EffectManager::project_weather_billboard([0.0, 0.0, 100.0], cam_pos, cam_look)
                .expect("point in front of camera projects");
        assert!((sx - (PLAYFIELD_X + 192.0)).abs() < 1e-3);
        assert!((sy - (PLAYFIELD_Y + 224.0)).abs() < 1e-3);
        assert!(scale > 0.2);
        assert!(
            EffectManager::project_weather_billboard([0.0, 0.0, -50.0], cam_pos, cam_look)
                .is_none(),
            "points behind the camera are culled"
        );
    }

    #[test]
    fn weather_spawn_batches_advance_shared_rng_without_repeating() {
        // `SpawnEffect` -> `EffectInitPetal20` draws from the global `g_Rng`.
        // Consecutive batches must consume that single stream so each batch
        // gets fresh positions and velocities instead of lining up in trails.
        let ctx = EffectCtx {
            cam_pos: [0.0, 0.0, -600.0],
            cam_look: [0.0, 0.0, 1.0],
            ..EffectCtx::default()
        };
        let mut fx = EffectManager::new();
        fx.reset_for_stage(1);
        let mut rng = Rng::new(0x1234);
        let before = rng.get_generated();
        fx.spawn_effect(20, [0.0; 3], 4, 0xffff_ffff, &mut rng, &ctx, None)
            .expect("first batch");
        let after_first = rng.get_generated();
        assert!(after_first > before, "effect init must consume the shared Rng");
        fx.spawn_effect(20, [0.0; 3], 4, 0xffff_ffff, &mut rng, &ctx, None)
            .expect("second batch");
        assert!(rng.get_generated() > after_first);

        for i in 0..4 {
            let a = &fx.effects[i];
            let b = &fx.effects[4 + i];
            assert_ne!(a.base_pos, b.base_pos);
            assert_ne!(a.velocity, b.velocity);
        }
    }

    #[test]
    fn modify_effect_1e_acceleration_targets_weather_id_30() {
        let mut fx = EffectManager::new();
        fx.reset_for_stage(1);
        let mut rng = Rng::new(0x7e57);
        let s30 = fx
            .spawn_effect(30, [0.0; 3], 1, 0xffff_ffff, &mut rng, &ctx(), None)
            .expect("slot 30");
        let s3 = fx
            .spawn_effect(3, [0.0; 3], 1, 0xffff_ffff, &mut rng, &ctx(), None)
            .expect("slot 3");
        fx.modify_effect_1e_acceleration();
        assert!((fx.effects[s30].accel[2] - (-0.01)).abs() < 1e-6);
        assert!(fx.effects[s3].accel[2].abs() < 1e-6);
    }

    #[test]
    fn effect_init_velocity_scales_with_framerate_multiplier() {
        let mut a = EffectManager::new();
        let mut b = EffectManager::new();
        b.framerate_multiplier = 2.0;
        let ctx = EffectCtx::default();
        let mut ra = Rng::new(0x7e57);
        let mut rb = Rng::new(0x7e57);
        a.spawn_effect(3, [0.0; 3], 1, 0xffff_ffff, &mut ra, &ctx, None);
        b.spawn_effect(3, [0.0; 3], 1, 0xffff_ffff, &mut rb, &ctx, None);
        let ea = &a.effects[0];
        let eb = &b.effects[0];
        assert!((eb.velocity[0] - ea.velocity[0] * 2.0).abs() < 1e-5);
        assert!((eb.velocity[1] - ea.velocity[1] * 2.0).abs() < 1e-5);
        assert!((eb.accel[0] - ea.accel[0] * 2.0).abs() < 1e-5);
        assert!((eb.accel[1] - ea.accel[1] * 2.0).abs() < 1e-5);

        let mut c = EffectManager::new();
        let mut d = EffectManager::new();
        d.framerate_multiplier = 2.0;
        let mut rc = Rng::new(0x7e57);
        let mut rd = Rng::new(0x7e57);
        c.spawn_effect(20, [0.0; 3], 1, 0xffff_ffff, &mut rc, &ctx, None);
        d.spawn_effect(20, [0.0; 3], 1, 0xffff_ffff, &mut rd, &ctx, None);
        let ec = &c.effects[0];
        let ed = &d.effects[0];
        assert!((ed.velocity[0] - ec.velocity[0] * 2.0).abs() < 1e-6);
        assert!((ed.velocity[1] - ec.velocity[1] * 2.0).abs() < 1e-6);
        assert!((ed.velocity[2] - ec.velocity[2] * 2.0).abs() < 1e-6);
        assert!((ed.accel[0] - ec.accel[0] * 2.0).abs() < 1e-8);
        assert!((ed.accel[1] - ec.accel[1] * 2.0).abs() < 1e-8);
    }
}

