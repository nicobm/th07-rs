//! `Cirno-Labs/th07/src/spriteengine.cpp` / `sprite.h`: ANM v2 animation
//! engine, multi-entry sprite/script registry, 2D sprite emitter, 3D
//! perspective/fog quad emitter and VM.

pub mod parser;

pub type SpriteEngine = AnmManager;
pub type Sprite = AnmVm;

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub use parser::{AnmEntryData, AnmFile, AnmInstr, AnmScriptDef, AnmSpriteDef, AnmTextureData};

#[derive(Clone, Debug)]
pub struct LoadedSprite {
    pub texture_id: i32,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub struct LoadedAnmEntry {
    pub texture_id: i32,
    pub sprite_offset: i32,
    pub script_offset: u32,
    pub sprites: HashMap<i32, LoadedSprite>,
    pub scripts: HashMap<u32, Vec<AnmInstr>>,
}

#[derive(Clone, Debug)]
pub struct LoadedAnm {
    pub name: String,
    /// Cumulative sprite table across all entries in the `.anm` file
    /// (matches `AnmIdx.hpp` offsets such as `etama.anm` entries 0..3).
    pub sprites: HashMap<i32, LoadedSprite>,
    /// Cumulative script table across all entries in the `.anm` file.
    pub scripts: HashMap<u32, Vec<AnmInstr>>,
    /// `AnmManager::spriteIndices`: per-script sprite-table base offset, so
    /// `ANM_SET_ACTIVE_SPRITE` arguments stay entry-relative.
    pub script_sprite_offsets: HashMap<u32, i32>,
    /// Per-entry breakdown preserving local sprite/script IDs.
    pub entries: Vec<LoadedAnmEntry>,
    pub texture_ids: Vec<i32>,
}

/// Live animation VM instance (mirroring `AnmVm` in `some100/th07/src/th07/AnmManager.hpp`).
#[derive(Clone, Debug)]
pub struct AnmVm {
    pub anm_key: String,
    /// Optional separate ANM file used for sprite lookup (C++ VMs can run a
    /// script from one loaded ANM file while displaying a sprite from another,
    /// e.g. Gui enemy spellcard portraits).
    pub sprite_anm_key: Option<String>,
    pub script_id: u32,
    pub active_sprite_id: i32,
    /// `AnmVm::baseSpriteIdx`: saved by `ExecuteVmsAnms` after selecting the
    /// initial script sprite.
    pub base_sprite_id: i32,
    /// `AnmVm::fontWidth` / `fontHeight` (default 15 after `ExecuteAnmIdx`).
    pub font_width: u8,
    pub font_height: u8,
    pub pc: usize,
    pub time: i32,
    pub time_sub: f32,
    pub pos: [f32; 3],
    pub scale: [f32; 2],
    pub scale_vel: [f32; 2],
    pub rotation: [f32; 3],
    pub angle_vel: [f32; 3],
    pub uv_scroll: [f32; 2],
    pub uv_scroll_vel: [f32; 2],
    pub color: u32,
    pub additive: bool,
    pub visible: bool,
    /// `AnmVm::active` (flag bit 1): draw-time gate separate from
    /// `visible`; enemy-owned effects toggle it via `hasNoCollision`.
    pub active: bool,
    pub finished: bool,
    /// `AnmVm::isStopped`: `ANM_STOP` / `ANM_STOP_HIDE` halted the script but a
    /// pending interrupt can still revive it (see [`AnmVm::tick`]).
    pub stopped: bool,
    /// `AnmVm::pendingInterrupt`: `ECL_SET_PRIMARY_VM_INTERRUPT` (128) and
    /// `ECL_SET_VM_INTERRUPT` (129) arm a jump to `ANM_INTERRUPT_LABEL` (21).
    pub pending_interrupt: i32,
    /// `AnmVm::waitTimer`: `ANM_WAIT` (79) pauses the script for N frames.
    pub wait_timer: i32,
    pub wait_timer_sub: f32,
    /// `AnmVm::useOffset` / `offset` (`ANM_SET_USE_OFFSET` 24, translation 6).
    pub use_offset: bool,
    pub offset: [f32; 3],
    /// `AnmVm::autoRotate` (`ANM_SET_AUTO_ROTATE` 25).
    pub auto_rotate: i32,
    /// `AnmVm::blendMode` (`ANM_SET_BLEND` 16).
    pub blend_mode: i32,
    /// `AnmVm::anchor` (`ANM_22` sets 3).
    pub anchor: i32,
    /// `AnmVm::zWriteDisable` / `cameraMode` (`ANM_SET_ZWRITE_DISABLE` 30,
    /// `ANM_SET_CAMERA_MODE` 31); stored for parity, the 2D renderer ignores them.
    pub z_write_disable: bool,
    pub camera_mode: i32,
    /// `AnmVm::interpStartTimes` / `interpEndTimes` / `easeModes`: five channels
    /// (0 = pos, 1 = colour, 2 = alpha, 3 = rotation, 4 = scale).
    pub interp_start: [i32; 5],
    pub interp_end: [i32; 5],
    pub interp_ease: [i32; 5],
    pub pos_interp_initial: [f32; 3],
    pub pos_interp_final: [f32; 3],
    pub rotate_interp_initial: [f32; 3],
    pub rotate_interp_final: [f32; 3],
    pub scale_interp_initial: [f32; 2],
    pub scale_interp_final: [f32; 2],
    pub color_interp_initial: u32,
    pub color_interp_final: u32,
    pub vars_i: [i32; 6],
    pub vars_f: [f32; 4],
}

impl Default for AnmVm {
    fn default() -> Self {
        Self {
            anm_key: String::new(),
            sprite_anm_key: None,
            script_id: 0,
            active_sprite_id: -1,
            base_sprite_id: -1,
            font_width: 0,
            font_height: 0,
            pc: 0,
            time: 0,
            time_sub: 0.0,
            pos: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0],
            scale_vel: [0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            angle_vel: [0.0, 0.0, 0.0],
            uv_scroll: [0.0, 0.0],
            uv_scroll_vel: [0.0, 0.0],
            color: 0xffff_ffff,
            additive: false,
            visible: true,
            active: true,
            finished: false,
            stopped: false,
            pending_interrupt: 0,
            wait_timer: 0,
            wait_timer_sub: 0.0,
            use_offset: false,
            offset: [0.0; 3],
            auto_rotate: 0,
            blend_mode: 0,
            anchor: 0,
            z_write_disable: false,
            camera_mode: 0,
            interp_start: [0; 5],
            interp_end: [0; 5],
            interp_ease: [0; 5],
            pos_interp_initial: [0.0; 3],
            pos_interp_final: [0.0; 3],
            rotate_interp_initial: [0.0; 3],
            rotate_interp_final: [0.0; 3],
            scale_interp_initial: [1.0; 2],
            scale_interp_final: [1.0; 2],
            color_interp_initial: 0xffff_ffff,
            color_interp_final: 0xffff_ffff,
            vars_i: [0; 6],
            vars_f: [0.0; 4],
        }
    }
}

impl AnmVm {
    #[must_use]
    pub fn with_script(anm_key: &str, script_id: u32) -> Self {
        Self {
            anm_key: anm_key.to_owned(),
            script_id,
            font_width: 15,
            font_height: 15,
            // `AnmManager::SetAndExecuteScript` calls `AnmVm::Initialize`
            // (`flags = 7` -> visible) and then clears `vm->visible = 0`
            // before executing the script. Scripts reveal the VM with
            // `ANM_SET_ACTIVE_SPRITE` (3) or `ANM_SET_VISIBILITY` (28); a
            // script that skips both must not render a sprite-less quad.
            visible: false,
            ..Self::default()
        }
    }

    /// `SpriteEngine::StartScript` (`sprite.h:579-583`, `spriteengine.cpp:596-613`):
    /// resets the `SpriteBase` fields (`vm->Initialize()`) and arms `script_id`,
    /// preserving the post-`SpriteBase` fields (`active_sprite_id`, `base_sprite_id`,
    /// `pos`, `offset`, `font_width`, `font_height`). Callers follow up with
    /// `tick_with_rng` to execute frame 0 immediately.
    pub fn start_script(&mut self, anm_key: &str, script_id: u32) {
        let prev_sprite_id = self.active_sprite_id;
        let prev_base_sprite_id = self.base_sprite_id;
        let prev_sprite_anm_key = if self.sprite_anm_key.is_some() {
            self.sprite_anm_key.take()
        } else if prev_sprite_id >= 0 && !self.anm_key.is_empty() && self.anm_key != anm_key {
            Some(std::mem::take(&mut self.anm_key))
        } else {
            None
        };
        let prev_pos = self.pos;
        let prev_offset = self.offset;
        let prev_font_width = self.font_width;
        let prev_font_height = self.font_height;
        *self = Self::with_script(anm_key, script_id);
        self.active_sprite_id = prev_sprite_id;
        self.base_sprite_id = prev_base_sprite_id;
        self.sprite_anm_key = prev_sprite_anm_key;
        self.pos = prev_pos;
        self.offset = prev_offset;
        self.font_width = prev_font_width;
        self.font_height = prev_font_height;
    }

    #[must_use]
    pub fn with_sprite(anm_key: &str, sprite_id: i32) -> Self {
        Self {
            anm_key: anm_key.to_owned(),
            active_sprite_id: sprite_id,
            base_sprite_id: sprite_id,
            font_width: 15,
            font_height: 15,
            visible: true,
            ..Self::default()
        }
    }

    /// Advances the ANM script VM by one 60 FPS frame.
    pub fn tick(&mut self, mgr: &AnmManager) {
        // `SpriteEngine` uses the shared global `g_Rng` for ANM random opcodes
        // (`spriteengine.cpp:1739-1742`).
        crate::core::global::with_rng(|rng| self.tick_with_rng(mgr, rng));
    }

    /// Advances the ANM script VM by one 60 FPS frame at `game_speed = 1.0`,
    /// matching `BulletManager::AddedCallback` (`bullet.cpp:1194-1198`) where
    /// bullet sprite templates are initialised at stage load before any
    /// mid-stage slowdown (`StartSlowdown`) changes `g_App.gameSpeed`.
    pub fn tick_at_normal_speed(&mut self, mgr: &AnmManager) {
        crate::core::global::with_rng(|rng| self.tick_with_rng_and_speed(mgr, rng, 1.0));
    }

    /// Advances the ANM script VM by one 60 FPS frame using `rng` for
    /// `ANM_RAND` / `ANM_RAND_FLOAT`, matching the original's shared `g_Rng`.
    pub fn tick_with_rng(&mut self, mgr: &AnmManager, rng: &mut crate::unsorted::Rng) {
        let spd = crate::timer::game_speed();
        self.tick_with_rng_and_speed(mgr, rng, spd);
    }

    fn tick_with_rng_and_speed(
        &mut self,
        mgr: &AnmManager,
        rng: &mut crate::unsorted::Rng,
        spd: f32,
    ) {
        if self.finished {
            return;
        }
        if let Some(anm) = mgr.get(&self.anm_key)
            && let Some(instrs) = anm.scripts.get(&self.script_id) {
                let sprite_base = anm
                    .script_sprite_offsets
                    .get(&self.script_id)
                    .copied()
                    .unwrap_or(0);
                // `ExecuteScript` handles a pending interrupt first, even on a
                // stopped VM (`ANM_STOP` + `ECL_SET_VM_INTERRUPT`).
                let mut skip_loop = false;
                if self.pending_interrupt != 0 {
                    if !self.handle_interrupt(instrs) {
                        crate::timer::sub_timer_one(&mut self.time, &mut self.time_sub, spd);
                        skip_loop = true;
                    }
                    if self.finished {
                        return;
                    }
                }
                let mut steps = 0usize;
                while !skip_loop && !self.stopped && self.pc < instrs.len() && steps < 64 {
                    let ins = &instrs[self.pc];
                    if i32::from(ins.time) > self.time {
                        break;
                    }
                    steps += 1;
                    match ins.opcode {
                        -1 | 1 => {
                            self.visible = false;
                            self.finished = true;
                            return;
                        }
                        2 => {
                            // ANM_EXIT: the script is gone for good.
                            self.finished = true;
                            return;
                        }
                        20 | 23 => {
                            // ANM_STOP / ANM_STOP_HIDE: halt the script, but a
                            // pending interrupt can still revive it.
                            if ins.opcode == 23 {
                                self.visible = false;
                            }
                            if self.pending_interrupt == 0 {
                                self.stopped = true;
                                break;
                            }
                            if !self.handle_interrupt(instrs) {
                                crate::timer::sub_timer_one(
                                    &mut self.time,
                                    &mut self.time_sub,
                                    spd,
                                );
                                break;
                            }
                            if self.stopped || self.finished {
                                break;
                            }
                            continue;
                        }
                        3 => {
                            // `AnmManager.cpp:1674`: the sprite argument is
                            // added to `spriteIndices[vm->anmFileIdx]`.
                            self.active_sprite_id = self.anm_int_arg(ins, 0) + sprite_base;
                            self.visible = true;
                        }
                        4 => {
                            // ANM_JUMP: jump to byte offset args[0] and script
                            // time args[1] (relative to the script start).
                            let target = ins.arg_i32(0).max(0) as usize;
                            let time = ins.arg_i32(1);
                            self.goto_offset(instrs, target, time);
                            continue;
                        }
                        5 => {
                            // ANM_DEC_JUMP: decrement the int variable args[0];
                            // jump to args[1] / time args[2] while it stays > 0.
                            let var = ins.arg_i32(0);
                            let is_var = (ins.flags & 1) != 0;
                            let value = if is_var {
                                let v = self.anm_var_value(var).wrapping_sub(1);
                                self.anm_set_int_var(var, v);
                                v
                            } else {
                                // `GET_INT_PTR` returns the instruction argument
                                // itself when the mask bit is clear.
                                var.wrapping_sub(1)
                            };
                            if value > 0 {
                                let target = ins.arg_i32(1).max(0) as usize;
                                let time = ins.arg_i32(2);
                                self.goto_offset(instrs, target, time);
                                continue;
                            }
                        }
                        6 => {
                            // ANM_SET_TRANSLATION: pos, or offset when armed.
                            let v = [
                                self.anm_float_arg(ins, 0),
                                self.anm_float_arg(ins, 1),
                                self.anm_float_arg(ins, 2),
                            ];
                            if self.use_offset {
                                self.offset = v;
                            } else {
                                self.pos = v;
                            }
                        }
                        15 => {
                            // ANM_FADE: alpha from the current value to args[0].b[0].
                            let a0 = (self.color >> 24) & 0xff;
                            self.color_interp_initial =
                                (self.color & 0x00ff_ffff) | (a0 << 24);
                            let af = (ins.arg_i32(0) & 0xff) as u32;
                            self.color_interp_final =
                                (self.color & 0x00ff_ffff) | (af << 24);
                            self.interp_start[2] = 0;
                            self.interp_end[2] = self.anm_int_arg(ins, 1);
                            self.interp_ease[2] = 0;
                        }
                        17..=19 => {
                            // ANM_POS_TIME_{LINEAR,DECEL,ACCEL}: ease 0 / out-quad
                            // / out-quart (Stage.cpp ANM_EASE_* values).
                            self.interp_ease[0] = match ins.opcode {
                                17 => 0,
                                18 => 4,
                                _ => 6,
                            };
                            self.pos_interp_initial =
                                if self.use_offset { self.offset } else { self.pos };
                            self.pos_interp_final = [
                                self.anm_float_arg(ins, 0),
                                self.anm_float_arg(ins, 1),
                                self.anm_float_arg(ins, 2),
                            ];
                            self.interp_end[0] = self.anm_int_arg(ins, 3);
                            self.interp_start[0] = 0;
                        }
                        24 => self.use_offset = ins.arg_i32(0) != 0,
                        25 => self.auto_rotate = ins.arg_i32(0) & 0xffff,
                        29 => {
                            // ANM_INTERP_SCALE: linear scale to args[0..2].
                            self.interp_start[4] = 0;
                            self.interp_end[4] = self.anm_int_arg(ins, 2);
                            self.interp_ease[4] = 0;
                            self.scale_interp_initial = self.scale;
                            self.scale_interp_final =
                                [self.anm_float_arg(ins, 0), self.anm_float_arg(ins, 1)];
                        }
                        7 => {
                            // `ANM_SET_SCALE` resolves flagged float variables
                            // (Stage 1's effect17 snowflakes use
                            // `flags=3` to scale from float var 10004).
                            self.scale = [
                                self.anm_float_arg(ins, 0),
                                self.anm_float_arg(ins, 1),
                            ];
                        }
                        8 => {
                            let a = (ins.arg_i32(0).clamp(0, 255) as u32) << 24;
                            self.color = (self.color & 0x00ff_ffff) | a;
                        }
                        9 => {
                            // `ANM_SET_COLOR` packs 0xRRGGBB into args[0].
                            let rgb = (ins.arg_i32(0) as u32) & 0x00ff_ffff;
                            self.color = (self.color & 0xff00_0000) | rgb;
                        }
                        10 => self.scale[0] = -self.scale[0],
                        11 => self.scale[1] = -self.scale[1],
                        12 => {
                            self.rotation = [
                                self.anm_float_arg(ins, 0),
                                self.anm_float_arg(ins, 1),
                                self.anm_float_arg(ins, 2),
                            ];
                        }
                        13 => {
                            self.angle_vel = [
                                self.anm_float_arg(ins, 0),
                                self.anm_float_arg(ins, 1),
                                self.anm_float_arg(ins, 2),
                            ];
                        }
                        14 => {
                            self.scale_vel = [
                                self.anm_float_arg(ins, 0),
                                self.anm_float_arg(ins, 1),
                            ];
                        }
                        16 => {
                            // ANM_SET_BLEND
                            self.blend_mode = ins.arg_i32(0);
                            self.additive = self.blend_mode != 0;
                        }
                        22 => self.anchor = 3,
                        30 => self.z_write_disable = ins.arg_i32(0) != 0,
                        31 => self.camera_mode = ins.arg_i32(0),
                        32..=36 => {
                            // ANM_INTERP_{POS,COLOR,ALPHA,ROTATE,SCALE_2}:
                            // `end = GET_INT_VALUE(0)`, easing = args[1].b[0].
                            let channel = (ins.opcode - 32) as usize;
                            if channel == 4 {
                                self.interp_start[4] = 0;
                                self.interp_end[4] = self.anm_int_arg(ins, 0);
                                self.interp_ease[4] = ins.arg_i32(1) & 0xff;
                                self.scale_interp_initial = self.scale;
                                self.scale_interp_final = [
                                    self.anm_float_arg(ins, 2),
                                    self.anm_float_arg(ins, 3),
                                ];
                            } else {
                                self.interp_start[channel] = 0;
                                self.interp_end[channel] = self.anm_int_arg(ins, 0);
                                self.interp_ease[channel] = ins.arg_i32(1) & 0xff;
                                match channel {
                                    0 => {
                                        self.pos_interp_initial = if self.use_offset {
                                            self.offset
                                        } else {
                                            self.pos
                                        };
                                        self.pos_interp_final = [
                                            self.anm_float_arg(ins, 2),
                                            self.anm_float_arg(ins, 3),
                                            self.anm_float_arg(ins, 4),
                                        ];
                                    }
                                    1 => {
                                        self.color_interp_initial = self.color;
                                        let c = ins.arg_i32(2);
                                        let r = ((c & 0xff) as u32) << 16;
                                        let g = (((c >> 8) & 0xff) as u32) << 8;
                                        let b = ((c >> 16) & 0xff) as u32;
                                        self.color_interp_final =
                                            (self.color & 0xff00_0000) | r | g | b;
                                    }
                                    2 => {
                                        self.color_interp_initial = self.color;
                                        let af = (ins.arg_i32(2) & 0xff) as u32;
                                        self.color_interp_final =
                                            (self.color & 0x00ff_ffff) | (af << 24);
                                    }
                                    _ => {
                                        self.rotate_interp_initial = self.rotation;
                                        self.rotate_interp_final = [
                                            self.anm_float_arg(ins, 2),
                                            self.anm_float_arg(ins, 3),
                                            self.anm_float_arg(ins, 4),
                                        ];
                                    }
                                }
                            }
                        }
                        37 => {
                            // ANM_MOV
                            let v = self.anm_int_arg(ins, 1);
                            self.anm_set_int_var(ins.arg_i32(0), v);
                        }
                        38 => {
                            // ANM_MOV_FLOAT
                            let v = self.anm_float_arg(ins, 1);
                            self.anm_set_float_var(ins.arg_f32(0), v);
                        }
                        39..=48 => {
                            // In-place arithmetic: dst = dst OP args[1].
                            match ins.opcode {
                                39 | 41 | 43 | 45 | 47 => {
                                    let a = self.anm_int_arg(ins, 0);
                                    let b = self.anm_int_arg(ins, 1);
                                    let r = match ins.opcode {
                                        39 => a.wrapping_add(b),
                                        41 => a.wrapping_sub(b),
                                        43 => a.wrapping_mul(b),
                                        45 => if b != 0 { a / b } else { 0 },
                                        _ => if b != 0 { a % b } else { 0 },
                                    };
                                    self.anm_set_int_var(ins.arg_i32(0), r);
                                }
                                _ => {
                                    let a = self.anm_float_arg(ins, 0);
                                    let b = self.anm_float_arg(ins, 1);
                                    let r = match ins.opcode {
                                        40 => a + b,
                                        42 => a - b,
                                        44 => a * b,
                                        46 => if b.abs() > 1e-12 { a / b } else { 0.0 },
                                        _ => if b.abs() > 1e-12 { a % b } else { 0.0 },
                                    };
                                    self.anm_set_float_var(ins.arg_f32(0), r);
                                }
                            }
                        }
                        49..=58 => {
                            // dst = args[1] OP args[2].
                            match ins.opcode {
                                49 | 51 | 53 | 55 | 57 => {
                                    let a = self.anm_int_arg(ins, 1);
                                    let b = self.anm_int_arg(ins, 2);
                                    let r = match ins.opcode {
                                        49 => a.wrapping_add(b),
                                        51 => a.wrapping_sub(b),
                                        53 => a.wrapping_mul(b),
                                        55 => if b != 0 { a / b } else { 0 },
                                        _ => if b != 0 { a % b } else { 0 },
                                    };
                                    self.anm_set_int_var(ins.arg_i32(0), r);
                                }
                                _ => {
                                    let a = self.anm_float_arg(ins, 1);
                                    let b = self.anm_float_arg(ins, 2);
                                    let r = match ins.opcode {
                                        50 => a + b,
                                        52 => a - b,
                                        54 => a * b,
                                        56 => if b.abs() > 1e-12 { a / b } else { 0.0 },
                                        _ => if b.abs() > 1e-12 { a % b } else { 0.0 },
                                    };
                                    self.anm_set_float_var(ins.arg_f32(0), r);
                                }
                            }
                        }
                        59 => {
                            // ANM_RAND
                            let max = self.anm_int_arg(ins, 1).max(0) as u32;
                            let v = rng.get_random_u32_in_range(max) as i32;
                            self.anm_set_int_var(ins.arg_i32(0), v);
                        }
                        60 => {
                            // ANM_RAND_FLOAT
                            let range = self.anm_float_arg(ins, 1);
                            let v = rng.get_random_f32_in_range(range);
                            self.anm_set_float_var(ins.arg_f32(0), v);
                        }
                        61..=66 => {
                            let a = self.anm_float_arg(ins, 1);
                            let v = match ins.opcode {
                                61 => a.sin(),
                                62 => a.cos(),
                                63 => a.tan(),
                                64 => a.acos(),
                                65 => a.atan(),
                                _ => crate::core::zun_math::reduce_angle(
                                    self.anm_float_arg(ins, 0),
                                ),
                            };
                            self.anm_set_float_var(ins.arg_f32(0), v);
                        }
                        67..=78 => {
                            let is_float = matches!(ins.opcode, 68 | 70 | 72 | 74 | 76 | 78);
                            let cond = if is_float {
                                let a = self.anm_float_arg(ins, 0);
                                let b = self.anm_float_arg(ins, 1);
                                match ins.opcode {
                                    68 => a == b,
                                    70 => a != b,
                                    72 => a < b,
                                    74 => a <= b,
                                    76 => a > b,
                                    _ => a >= b,
                                }
                            } else {
                                let a = self.anm_int_arg(ins, 0);
                                let b = self.anm_int_arg(ins, 1);
                                match ins.opcode {
                                    67 => a == b,
                                    69 => a != b,
                                    71 => a < b,
                                    73 => a <= b,
                                    75 => a > b,
                                    _ => a >= b,
                                }
                            };
                            if cond {
                                let target = ins.arg_i32(2).max(0) as usize;
                                let time = ins.arg_i32(3);
                                self.goto_offset(instrs, target, time);
                                continue;
                            }
                        }
                        26 => {
                            // ANM_SET_SCROLL_POS_X: add and wrap into [0, 1).
                            self.uv_scroll[0] += self.anm_float_arg(ins, 0);
                            if self.uv_scroll[0] >= 1.0 {
                                self.uv_scroll[0] -= 1.0;
                            } else if self.uv_scroll[0] < 0.0 {
                                self.uv_scroll[0] += 1.0;
                            }
                        }
                        27 => {
                            // ANM_SET_SCROLL_POS_Y
                            self.uv_scroll[1] += self.anm_float_arg(ins, 0);
                            if self.uv_scroll[1] >= 1.0 {
                                self.uv_scroll[1] -= 1.0;
                            } else if self.uv_scroll[1] < 0.0 {
                                self.uv_scroll[1] += 1.0;
                            }
                        }
                        28 => self.visible = ins.arg_i32(0) != 0,
                        79 => {
                            // ANM_WAIT: hold the script for N frames (`goto stop`
                            // keeps the clock from advancing while it waits).
                            if self.wait_timer == 0 {
                                self.wait_timer = self.anm_int_arg(ins, 0);
                                self.wait_timer_sub = 0.0;
                            } else {
                                crate::timer::sub_timer_one(
                                    &mut self.wait_timer,
                                    &mut self.wait_timer_sub,
                                    spd,
                                );
                            }
                            if self.wait_timer > 0 {
                                crate::timer::sub_timer_one(
                                    &mut self.time,
                                    &mut self.time_sub,
                                    spd,
                                );
                                break;
                            }
                            self.wait_timer = 0;
                            self.wait_timer_sub = 0.0;
                        }
                        80 => self.uv_scroll_vel[0] = self.anm_float_arg(ins, 0),
                        81 => self.uv_scroll_vel[1] = self.anm_float_arg(ins, 0),
                        _ => {}
                    }
                    self.pc += 1;
                }
            }
        // `stop:` label order from `AnmManager::ExecuteScript`: angular
        // velocity, interpolations, scale growth, UV scroll, then the clock.
        for i in 0..3 {
            if self.angle_vel[i] != 0.0 {
                self.rotation[i] = crate::core::zun_math::reduce_angle(
                    self.rotation[i] + self.angle_vel[i] * spd,
                );
            }
        }
        self.update_interps();
        self.scale[0] += self.scale_vel[0] * spd;
        self.scale[1] += self.scale_vel[1] * spd;
        for i in 0..2 {
            self.uv_scroll[i] += self.uv_scroll_vel[i];
            if self.uv_scroll[i] >= 1.0 {
                self.uv_scroll[i] -= 1.0;
            } else if self.uv_scroll[i] < 0.0 {
                self.uv_scroll[i] += 1.0;
            }
        }
        crate::timer::tick_timer(&mut self.time, &mut self.time_sub, spd);
    }

    /// `AnmVm::GetFloatVarValue`: resolve an ANM float argument.
    fn anm_float_value(&self, id: f32) -> f32 {
        match id as i32 {
            10000..=10003 => self.vars_i[(id as i32 - 10000) as usize] as f32,
            10004..=10007 => self.vars_f[(id as i32 - 10004) as usize],
            10008 | 10009 => self.vars_i[(id as i32 - 10008 + 4) as usize] as f32,
            _ => id,
        }
    }

    /// `GET_FLOAT_VALUE(idx)`.
    fn anm_float_arg(&self, ins: &AnmInstr, idx: usize) -> f32 {
        let raw = ins.arg_f32(idx);
        if (ins.flags & (1 << idx)) == 0 {
            raw
        } else {
            self.anm_float_value(raw)
        }
    }

    /// `*GET_FLOAT_PTR(id)`: `GetFloatVar` only maps the float bank.
    fn anm_set_float_var(&mut self, id: f32, value: f32) {
        let key = id as i32;
        if (10004..=10007).contains(&key) {
            self.vars_f[(key - 10004) as usize] = value;
        }
    }

    /// `ANM_EASE_*` applied to the normalized interpolation factor.
    fn anm_ease(mode: i32, t: f32) -> f32 {
        match mode {
            1 => t * t,
            2 => t * t * t,
            3 => {
                let u = t * t;
                u * u
            }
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
                let u2 = u * u;
                1.0 - u2 * u2
            }
            _ => t,
        }
    }

    /// The per-frame interpolation block of `ExecuteScript` (`interpEndTimes`).
    fn update_interps(&mut self) {
        for i in 0..5 {
            if self.interp_end[i] <= 0 {
                continue;
            }
            self.interp_start[i] += 1;
            let t = if self.interp_start[i] >= self.interp_end[i] {
                self.interp_end[i] = 0;
                1.0
            } else {
                self.interp_start[i] as f32 / self.interp_end[i] as f32
            };
            let t = Self::anm_ease(self.interp_ease[i], t);
            match i {
                0 => {
                    let start = self.pos_interp_initial;
                    let end = self.pos_interp_final;
                    let target = if self.use_offset {
                        &mut self.offset
                    } else {
                        &mut self.pos
                    };
                    for k in 0..3 {
                        target[k] = (end[k] - start[k]) * t + start[k];
                    }
                }
                1 => {
                    let mix = |s: u32, e: u32| -> u32 {
                        (s as f32 + (e as f32 - s as f32) * t).clamp(0.0, 255.0) as u32
                    };
                    let li = self.color_interp_initial;
                    let lf = self.color_interp_final;
                    let r = mix((li >> 16) & 0xff, (lf >> 16) & 0xff) << 16;
                    let g = mix((li >> 8) & 0xff, (lf >> 8) & 0xff) << 8;
                    let b = mix(li & 0xff, lf & 0xff);
                    self.color = (self.color & 0xff00_0000) | r | g | b;
                }
                2 => {
                    let a0 = (self.color_interp_initial >> 24) & 0xff;
                    let a1 = (self.color_interp_final >> 24) & 0xff;
                    let a = (a0 as f32 + (a1 as f32 - a0 as f32) * t)
                        .clamp(0.0, 255.0) as u32;
                    self.color = (self.color & 0x00ff_ffff) | (a << 24);
                }
                3 => {
                    let start = self.rotate_interp_initial;
                    let end = self.rotate_interp_final;
                    for k in 0..3 {
                        self.rotation[k] = crate::core::zun_math::reduce_angle(
                            (end[k] - start[k]) * t + start[k],
                        );
                    }
                }
                _ => {
                    let start = self.scale_interp_initial;
                    let end = self.scale_interp_final;
                    for k in 0..2 {
                        self.scale[k] = (end[k] - start[k]) * t + start[k];
                    }
                }
            }
        }
    }

    /// `AnmVm::GetVarValue`: resolve an ANM int argument (`10000..=10009`).
    fn anm_var_value(&self, id: i32) -> i32 {
        match id {
            10000..=10003 => self.vars_i[(id - 10000) as usize],
            10004..=10007 => self.vars_f[(id - 10004) as usize] as i32,
            10008 | 10009 => self.vars_i[(id - 10008 + 4) as usize],
            other => other,
        }
    }

    /// `GET_INT_VALUE(idx)`: args[idx], or its resolved variable value when the
    /// instruction's flag bit `idx` is set.
    fn anm_int_arg(&self, ins: &AnmInstr, idx: usize) -> i32 {
        let raw = ins.arg_i32(idx);
        if (ins.flags & (1 << idx)) == 0 {
            raw
        } else {
            self.anm_var_value(raw)
        }
    }

    /// `*GET_INT_PTR(id)`: write an ANM int variable (`GetVar` only supports the
    /// two int banks, like the original).
    fn anm_set_int_var(&mut self, id: i32, value: i32) {
        match id {
            10000..=10003 => self.vars_i[(id - 10000) as usize] = value,
            10008 | 10009 => self.vars_i[(id - 10008 + 4) as usize] = value,
            _ => {}
        }
    }

    /// `currentInstruction = beginningOfScript + offset` + `currentTimeInScript = time`.
    fn goto_offset(&mut self, instrs: &[AnmInstr], target: usize, time: i32) {
        self.pc = instrs
            .iter()
            .position(|ins| ins.offset >= target)
            .unwrap_or(instrs.len());
        self.time = time;
        self.time_sub = 0.0;
    }

    /// `AnmManager::ExecuteScript`'s `handle_interrupt` block: jump to the
    /// `ANM_INTERRUPT_LABEL` (21) whose argument matches `pending_interrupt`,
    /// falling back to the `0xffffffff` default label. Returns `false` when
    /// neither label exists (`spriteengine.cpp:1564-1567`).
    fn handle_interrupt(&mut self, instrs: &[AnmInstr]) -> bool {
        let pending = self.pending_interrupt;
        self.pending_interrupt = 0;
        self.stopped = false;
        let mut found = None;
        let mut fallback = None;
        for (i, ins) in instrs.iter().enumerate() {
            if ins.opcode == -1 {
                break;
            }
            if ins.opcode == 21 {
                if ins.arg_i32(0) == pending {
                    found = Some(i);
                    break;
                }
                if ins.arg_i32(0) == -1 {
                    fallback = Some(i);
                }
            }
        }
        if let Some(i) = found.or(fallback) {
            self.pc = i + 1;
            self.time = instrs.get(i + 1).map_or(0, |next| i32::from(next.time));
            self.time_sub = 0.0;
            self.visible = true;
            true
        } else {
            false
        }
    }
}

pub struct AnmManager {
    pub(crate) loaded: HashMap<String, LoadedAnm>,
    next_tex_id: i32,
    texture_generations: HashMap<i32, u64>,
    textures_rgba: HashMap<i32, AnmTextureData>,
    /// `g_Rng` for the `ANM_RAND` / `ANM_RAND_FLOAT` opcodes. `Cell` because
    /// `AnmVm::tick` only borrows the manager immutably.
    pub rng: std::cell::Cell<crate::unsorted::Rng>,
    /// `AnmManager::color` / `colorMulEnabled` (`AnmManager.hpp:467-477`,
    /// `:618-619`): global vertex-color modulation used by `Stage` and
    /// `Player` darkening (`SetColor` vs `SetColorWithMulEnabled`).
    color: std::cell::Cell<u32>,
    color_mul_enabled: std::cell::Cell<bool>,
    /// `AnmManager::offset` (`AnmManager.hpp`): global 2D screen offset used
    /// by `ScreenEffect` shakes and applied to every AnmManager draw.
    offset: std::cell::Cell<[f32; 2]>,
}

impl Default for AnmManager {
    fn default() -> Self {
        Self::new()
    }
}

impl AnmManager {
    #[must_use]
    pub fn new() -> Self {
        Self {
            loaded: HashMap::new(),
            next_tex_id: 1,
            texture_generations: HashMap::new(),
            textures_rgba: HashMap::new(),
            rng: std::cell::Cell::new(crate::unsorted::Rng::new(0x1d07)),
            color: std::cell::Cell::new(0),
            color_mul_enabled: std::cell::Cell::new(false),
            offset: std::cell::Cell::new([0.0, 0.0]),
        }
    }

    /// `AnmManager::SetColor` (`AnmManager.hpp:467-471`): select the global
    /// color and disable vertex-color multiplication.
    pub fn set_color(&self, color: u32) {
        self.color_mul_enabled.set(false);
        self.color.set(color);
    }

    /// `AnmManager::SetColorWithMulEnabled` (`AnmManager.hpp:473-477`):
    /// select the global multiplier and enable modulation of subsequent draws.
    pub fn set_color_with_mul_enabled(&self, color: u32) {
        self.color_mul_enabled.set(true);
        self.color.set(color);
    }

    #[must_use]
    pub fn color_mul_enabled(&self) -> bool {
        self.color_mul_enabled.get()
    }

    #[must_use]
    pub fn global_color(&self) -> u32 {
        self.color.get()
    }

    pub fn set_offset(&self, offset: [f32; 2]) {
        self.offset.set(offset);
    }

    #[must_use]
    pub fn offset(&self) -> [f32; 2] {
        self.offset.get()
    }

    /// Applies the active global color multiplier (`colorMulEnabled`) to a
    /// per-vertex ARGB color, matching `SetRenderStateForVm` / `DrawInner`.
    #[must_use]
    pub fn modulate_color(&self, color: u32) -> u32 {
        if self.color_mul_enabled.get() {
            crate::core::zun_color::multiply_color(color, self.color.get())
        } else {
            color
        }
    }

    /// Loads a standalone `.jpg` / `.png` image from `Th07.dat` as a texture.
    pub fn load_image(&mut self, key: &str) -> Result<(), String> {
        if self.loaded.contains_key(key) {
            return Ok(());
        }
        let raw = crate::assets::read_game_file(key)?;
        let td = parser::decode_image_bytes(&raw)?;
        let tex_id = self.next_tex_id;
        self.next_tex_id += 1;
        self.upload_gpu_texture(tex_id, &td);
        self.textures_rgba.insert(tex_id, td);
        self.loaded.insert(
            key.to_owned(),
            LoadedAnm {
                name: key.to_owned(),
                sprites: HashMap::new(),
                scripts: HashMap::new(),
                script_sprite_offsets: HashMap::new(),
                entries: Vec::new(),
                texture_ids: vec![tex_id],
            },
        );
        Ok(())
    }

    /// Uploads a dynamically rasterized RGBA texture (e.g. Japanese text) under `key`.
    pub fn upload_dynamic_rgba(&mut self, key: &str, width: u32, height: u32, rgba: Vec<u8>) -> i32 {
        let tex_id = if let Some(existing) = self.loaded.get(key).and_then(|a| a.texture_ids.first().copied()) {
            existing
        } else {
            let id = self.next_tex_id;
            self.next_tex_id += 1;
            id
        };
        let td = AnmTextureData {
            width,
            height,
            rgba,
        };
        self.upload_gpu_texture(tex_id, &td);
        self.textures_rgba.insert(tex_id, td);
        self.loaded.insert(
            key.to_owned(),
            LoadedAnm {
                name: key.to_owned(),
                sprites: HashMap::new(),
                scripts: HashMap::new(),
                script_sprite_offsets: HashMap::new(),
                entries: Vec::new(),
                texture_ids: vec![tex_id],
            },
        );
        tex_id
    }

    /// Loads a `.anm` file from `Th07.dat` and uploads all its textures to the GPU.
    /// Multi-entry `.anm` files preserve both cumulative sprite/script offsets
    /// (matching `AnmIdx.hpp`) and per-entry local IDs.
    pub fn load_anm(&mut self, key: &str) -> Result<(), String> {
        if self.loaded.contains_key(key) {
            return Ok(());
        }
        let raw = crate::assets::read_game_file(key)?;
        let parsed = AnmFile::parse(&raw)?;

        let mut all_sprites = HashMap::new();
        let mut all_scripts = HashMap::new();
        let mut script_sprite_offsets = HashMap::new();
        let mut entries_out = Vec::with_capacity(parsed.entries.len());
        let mut texture_ids = Vec::new();
        // C++ `LoadAnms` shares one offset base for sprites and scripts per
        // entry and advances by `max_id + 1` (AnmManager.cpp:396-554).
        let mut entry_base: i32 = 0;

        for entry in parsed.entries {
            let tex_data = if let Some(emb) = entry.embedded_texture {
                Some(emb)
            } else if !entry.name.is_empty() && !entry.name.starts_with('@') {
                crate::assets::read_game_file(&entry.name)
                    .ok()
                    .and_then(|b| parser::decode_image_bytes(&b).ok())
            } else {
                None
            };

            let tex_id = self.next_tex_id;
            self.next_tex_id += 1;
            let (tw, th) = if let Some(td) = tex_data {
                let w = td.width.max(1);
                let h = td.height.max(1);
                self.upload_gpu_texture(tex_id, &td);
                self.textures_rgba.insert(tex_id, td);
                texture_ids.push(tex_id);
                (w as f32, h as f32)
            } else {
                (entry.width.max(1) as f32, entry.height.max(1) as f32)
            };

            let mut local_sprites = HashMap::new();
            let mut max_id: i32 = 0;
            for sp in entry.sprites {
                if sp.id > max_id {
                    max_id = sp.id;
                }
                // Half-texel inset for atlas sub-rectangles prevents bilinear
                // filtering from bleeding adjacent sprite rows/columns (e.g.
                // the top row of frame N+1 appearing below the player sprite).
                // Full-texture tiles remain exact so repeating 3D geometry stays seamless.
                let pad_u = if sp.width < tw && sp.width > 1.0 { 0.5 } else { 0.0 };
                let pad_v = if sp.height < th && sp.height > 1.0 { 0.5 } else { 0.0 };
                let loaded_sp = LoadedSprite {
                    texture_id: tex_id,
                    u0: (sp.x + pad_u) / tw,
                    v0: (sp.y + pad_v) / th,
                    u1: (sp.x + sp.width - pad_u) / tw,
                    v1: (sp.y + sp.height - pad_v) / th,
                    width: sp.width,
                    height: sp.height,
                };
                local_sprites.insert(sp.id, loaded_sp.clone());
                all_sprites.insert(entry_base.wrapping_add(sp.id), loaded_sp);
            }

            let mut local_scripts = HashMap::new();
            for sc in entry.scripts {
                if sc.id as i32 > max_id {
                    max_id = sc.id as i32;
                }
                let global_script = entry_base.wrapping_add(sc.id as i32) as u32;
                local_scripts.insert(sc.id, sc.instrs.clone());
                script_sprite_offsets.insert(global_script, entry_base);
                all_scripts.insert(global_script, sc.instrs);
            }

            entries_out.push(LoadedAnmEntry {
                texture_id: tex_id,
                sprite_offset: entry_base,
                script_offset: entry_base as u32,
                sprites: local_sprites,
                scripts: local_scripts,
            });
            entry_base += max_id + 1;
        }

        self.loaded.insert(
            key.to_owned(),
            LoadedAnm {
                name: key.to_owned(),
                sprites: all_sprites,
                scripts: all_scripts,
                script_sprite_offsets,
                entries: entries_out,
                texture_ids,
            },
        );
        Ok(())
    }

    fn upload_gpu_texture(&mut self, tex_id: i32, td: &AnmTextureData) {
        let generation = self.texture_generations.entry(tex_id).or_insert(0);
        *generation += 1;
        #[cfg(feature = "platform")]
        crate::platform::sync_texture(
            crate::platform::TextureKey::Anm(tex_id),
            *generation,
            td.width,
            td.height,
            &td.rgba,
        );
        #[cfg(not(feature = "platform"))]
        let _ = (tex_id, td);
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&LoadedAnm> {
        self.loaded.get(key)
    }

    /// Looks up a sprite by cumulative ID across all entries in `anm_key`.
    #[must_use]
    pub fn get_sprite(&self, anm_key: &str, sprite_id: i32) -> Option<&LoadedSprite> {
        self.loaded.get(anm_key)?.sprites.get(&sprite_id)
    }

    /// Looks up a sprite by `(entry_idx, local_sprite_id)`.
    #[must_use]
    pub fn get_entry_sprite(
        &self,
        anm_key: &str,
        entry_idx: usize,
        local_sprite_id: i32,
    ) -> Option<&LoadedSprite> {
        self.loaded
            .get(anm_key)?
            .entries
            .get(entry_idx)?
            .sprites
            .get(&local_sprite_id)
    }

    /// Returns the cumulative sprite-table base for an ANM entry.
    #[must_use]
    pub fn entry_sprite_offset(&self, anm_key: &str, entry_idx: usize) -> Option<i32> {
        self.loaded
            .get(anm_key)?
            .entries
            .get(entry_idx)
            .map(|entry| entry.sprite_offset)
    }

    /// Draws a sprite centered at `(cx, cy)` by cumulative sprite ID.
    /// Returns `true` if the sprite existed and was drawn.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_sprite(
        &self,
        anm_key: &str,
        sprite_id: i32,
        cx: f32,
        cy: f32,
        scale_x: f32,
        scale_y: f32,
        rot_z: f32,
        color: u32,
        additive: bool,
    ) -> bool {
        let Some(sp) = self.get_sprite(anm_key, sprite_id) else {
            return false;
        };
        let [ox, oy] = self.offset.get();
        draw_textured_quad(
            sp.texture_id,
            cx + ox,
            cy + oy,
            sp.width * scale_x,
            sp.height * scale_y,
            rot_z,
            [sp.u0, sp.v0, sp.u1, sp.v1],
            self.modulate_color(color),
            additive,
        );
        true
    }

    /// Draws a sprite from a specific entry `(entry_idx, local_sprite_id)` centered at `(cx, cy)`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_entry_sprite(
        &self,
        anm_key: &str,
        entry_idx: usize,
        local_sprite_id: i32,
        cx: f32,
        cy: f32,
        scale_x: f32,
        scale_y: f32,
        rot_z: f32,
        color: u32,
        additive: bool,
    ) -> bool {
        let Some(sp) = self.get_entry_sprite(anm_key, entry_idx, local_sprite_id) else {
            return false;
        };
        let [ox, oy] = self.offset.get();
        draw_textured_quad(
            sp.texture_id,
            cx + ox,
            cy + oy,
            sp.width * scale_x,
            sp.height * scale_y,
            rot_z,
            [sp.u0, sp.v0, sp.u1, sp.v1],
            self.modulate_color(color),
            additive,
        );
        true
    }

    /// Draws a sprite from its top-left corner `(x, y)` stretched to `(w, h)`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_sprite_rect(
        &self,
        anm_key: &str,
        sprite_id: i32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: u32,
        additive: bool,
    ) -> bool {
        let Some(sp) = self.get_sprite(anm_key, sprite_id) else {
            return false;
        };
        let [ox, oy] = self.offset.get();
        draw_textured_quad(
            sp.texture_id,
            x + w * 0.5 + ox,
            y + h * 0.5 + oy,
            w,
            h,
            0.0,
            [sp.u0, sp.v0, sp.u1, sp.v1],
            self.modulate_color(color),
            additive,
        );
        true
    }

    /// Draws an entire uploaded texture stretched to `(x, y, w, h)`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_texture_rect(
        &self,
        anm_key: &str,
        tex_idx: usize,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: u32,
    ) -> bool {
        let Some(anm) = self.loaded.get(anm_key) else {
            return false;
        };
        let Some(&tex_id) = anm.texture_ids.get(tex_idx) else {
            return false;
        };
        let [ox, oy] = self.offset.get();
        draw_textured_quad(
            tex_id,
            x + w * 0.5 + ox,
            y + h * 0.5 + oy,
            w,
            h,
            0.0,
            [0.0, 0.0, 1.0, 1.0],
            self.modulate_color(color),
            false,
        );
        true
    }

    /// Draws an entire uploaded texture filling the 640x480 canvas.
    pub fn draw_full_texture(&self, anm_key: &str, tex_idx: usize, color: u32) -> bool {
        self.draw_texture_rect(anm_key, tex_idx, 0.0, 0.0, 640.0, 480.0, color)
    }

    /// Draws an arbitrary 4-corner textured quad using `sprite_id`'s texture
    /// and a sub-slice `[v_frac0..=v_frac1]` of its UV range (used for
    /// triangle-strip enemy trail ribbons).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_sprite_ribbon_quad(
        &self,
        anm_key: &str,
        sprite_id: i32,
        corners: [[f32; 2]; 4],
        v_frac0: f32,
        v_frac1: f32,
        color: u32,
        additive: bool,
    ) -> bool {
        let Some(sp) = self.get_sprite(anm_key, sprite_id) else {
            return false;
        };
        let dv = sp.v1 - sp.v0;
        let va = sp.v0 + dv * v_frac0;
        let vb = sp.v0 + dv * v_frac1;
        let [ox, oy] = self.offset.get();
        let corners = corners.map(|[x, y]| [x + ox, y + oy]);
        draw_textured_quad_corners(
            sp.texture_id,
            corners,
            [[sp.u0, va], [sp.u1, va], [sp.u0, vb], [sp.u1, vb]],
            self.modulate_color(color),
            additive,
        );
        true
    }

    /// Draws an `AnmVm` at `(x, y)` with explicit rotation/scale/color overrides
    /// while preserving anchor bits, sprite selection, UV scroll, and additive
    /// state (`AnmManager::Draw` / `DrawNoRotation`).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_vm_screen_transformed(
        &self,
        vm: &AnmVm,
        x: f32,
        y: f32,
        rot_z: f32,
        scale: [f32; 2],
        color: u32,
    ) -> bool {
        if !vm.visible || !vm.active || vm.active_sprite_id < 0 || (color >> 24) == 0 {
            return false;
        }
        let sprite_key = vm.sprite_anm_key.as_deref().unwrap_or(&vm.anm_key);
        let Some(sp) = self.get_sprite(sprite_key, vm.active_sprite_id) else {
            return false;
        };
        let color = self.modulate_color(color);
        let [ox, oy] = self.offset.get();
        let x = x + ox;
        let y = y + oy;
        let hw = sp.width * scale[0] * 0.5;
        let hh = sp.height * scale[1] * 0.5;
        let u0 = sp.u0 + vm.uv_scroll[0];
        let v0 = sp.v0 + vm.uv_scroll[1];
        let u1 = sp.u1 + vm.uv_scroll[0];
        let v1 = sp.v1 + vm.uv_scroll[1];
        let uvs = [[u0, v0], [u1, v0], [u0, v1], [u1, v1]];
        let mut corners = [[0.0f32; 2]; 4];
        if rot_z == 0.0 {
            let left = if vm.anchor & 1 == 0 { x - hw } else { x };
            let right = if vm.anchor & 1 == 0 { x + hw } else { x + hw * 2.0 };
            let top = if vm.anchor & 2 == 0 { y - hh } else { y };
            let bottom = if vm.anchor & 2 == 0 { y + hh } else { y + hh * 2.0 };
            corners = [
                [left, top],
                [right, top],
                [left, bottom],
                [right, bottom],
            ];
        } else {
            let (sin_z, cos_z) = rot_z.sin_cos();
            let local = [(-hw, -hh), (hw, -hh), (-hw, hh), (hw, hh)];
            for (i, (lx, ly)) in local.iter().enumerate() {
                let [mut px, mut py] =
                    Self::translate_rotation(*lx, *ly, sin_z, cos_z, x, y);
                if vm.anchor & 1 != 0 {
                    px += hw;
                }
                if vm.anchor & 2 != 0 {
                    py += hh;
                }
                corners[i] = [px, py];
            }
        }
        draw_textured_quad_corners(sp.texture_id, corners, uvs, color, vm.additive);
        true
    }

    /// `AnmManager::TranslateRotation`: rotates a local quad vertex around
    /// `(x_offset, y_offset)` (`AnmManager.cpp:1050-1056`).
    #[must_use]
    pub fn translate_rotation(
        width: f32,
        height: f32,
        sine: f32,
        cosine: f32,
        x_offset: f32,
        y_offset: f32,
    ) -> [f32; 2] {
        [
            width * cosine - height * sine + x_offset,
            width * sine + height * cosine + y_offset,
        ]
    }

    /// `AnmManager::SetInterruptActiveVms`: arm `interrupt` on every VM
    /// whose active sprite resolves to a loaded texture.
    pub fn set_interrupt_active_vms(&self, vms: &mut [AnmVm], interrupt: i16) {
        for vm in vms {
            let sprite_key = vm.sprite_anm_key.as_deref().unwrap_or(&vm.anm_key);
            let has_sprite = vm.active_sprite_id >= 0
                && self.get_sprite(sprite_key, vm.active_sprite_id).is_some();
            if has_sprite {
                vm.pending_interrupt = i32::from(interrupt);
            }
        }
    }

    /// `AnmManager::ExecuteScripts`: tick every VM with a bound ANM file.
    pub fn execute_scripts(&self, vms: &mut [AnmVm]) {
        for vm in vms {
            if !vm.anm_key.is_empty() {
                vm.tick(self);
            }
        }
    }

    /// `AnmManager::ExecuteVmsAnms`: bind consecutive scripts `start..` of
    /// `anm_key` to the VMs and save each selected `baseSpriteIdx`.
    pub fn execute_vms_anms(&self, vms: &mut [AnmVm], anm_key: &str, start_script: u32) {
        for (i, vm) in vms.iter_mut().enumerate() {
            *vm = AnmVm::with_script(anm_key, start_script + i as u32);
            vm.base_sprite_id = vm.active_sprite_id;
        }
    }

    /// Draws an `AnmVm` at `(x, y)` matching `AnmManager::Draw` /
    /// `AnmManager::DrawNoRotation`: honours anchor bits, rotated corners and
    /// `uvScrollPos`.
    pub fn draw_vm_screen_at(&self, vm: &AnmVm, x: f32, y: f32) -> bool {
        self.draw_vm_screen_transformed(vm, x, y, vm.rotation[2], vm.scale, vm.color)
    }

    /// `AnmManager::DrawNoRotation` (`AnmManager.cpp:986-1047`): identical to
    /// `Draw` but ignores `vm->rotation.z`.
    pub fn draw_vm_screen_no_rotation(&self, vm: &AnmVm, x: f32, y: f32) -> bool {
        self.draw_vm_screen_transformed(vm, x, y, 0.0, vm.scale, vm.color)
    }

    /// Draws an `AnmVm` at its current position/scale/rotation/color.
    pub fn draw_vm(&self, vm: &AnmVm) -> bool {
        self.draw_vm_screen_at(vm, vm.pos[0], vm.pos[1])
    }

    /// Draws an `AnmVm` with an override ARGB tint (used by the HUD's
    /// distance/damage-tinted boss markers and border-active cherry gauge).
    pub fn draw_vm_colored(&self, vm: &AnmVm, color: u32) -> bool {
        self.draw_vm_screen_transformed(vm, vm.pos[0], vm.pos[1], vm.rotation[2], vm.scale, color)
    }
}

/// Converts logical 640x480 screen coordinates to Vulkan/wgpu NDC clip coordinates.
#[cfg(feature = "platform")]
#[inline]
fn to_ndc(x: f32, y: f32) -> [f32; 4] {
    [(x / 320.0) - 1.0, 1.0 - (y / 240.0), 0.0, 1.0]
}

/// Submits a textured 2D quad with arbitrary screen-space corners
/// (`[TL, TR, BL, BR]`) and UVs directly to the GPU backend.
pub fn draw_textured_quad_corners(
    texture_id: i32,
    corners: [[f32; 2]; 4],
    uvs: [[f32; 2]; 4],
    color: u32,
    additive: bool,
) {
    #[cfg(feature = "platform")]
    {
        use crate::platform::{decode_argb, DrawQuad, GpuVertex, PipelineKey, TextureKey};
        let col = decode_argb(color);
        let mut verts = [GpuVertex::default(); 4];
        for i in 0..4 {
            verts[i] = GpuVertex {
                clip_pos: to_ndc(corners[i][0], corners[i][1]),
                uv: uvs[i],
                color: col,
                fog_color_op: [0.0, 0.0, 0.0, 0.0],
                fog_factor: 1.0,
                _pad: 0.0,
            };
        }
        crate::platform::queue_quad(DrawQuad {
            vertices: verts,
            texture: TextureKey::Anm(texture_id),
            pipeline: PipelineKey {
                additive,
                z_write: false,
                z_test: false,
            },
            is_3d: false,
            viewport: [0.0, 0.0, 640.0, 480.0, 0.0, 1.0],
        });
    }
    #[cfg(not(feature = "platform"))]
    {
        let _ = (texture_id, corners, uvs, color, additive);
    }
}

/// Submits a textured 2D quad in 640x480 logical coordinates to the GPU backend.
#[allow(clippy::too_many_arguments)]
pub fn draw_textured_quad(
    texture_id: i32,
    cx: f32,
    cy: f32,
    w: f32,
    h: f32,
    rot_z: f32,
    uv: [f32; 4],
    color: u32,
    additive: bool,
) {
    #[cfg(feature = "platform")]
    {
        use crate::platform::{decode_argb, DrawQuad, GpuVertex, PipelineKey, TextureKey};
        let hw = w * 0.5;
        let hh = h * 0.5;
        let (s, c) = rot_z.sin_cos();
        let corners = [(-hw, -hh), (hw, -hh), (-hw, hh), (hw, hh)];
        let uvs = [
            [uv[0], uv[1]],
            [uv[2], uv[1]],
            [uv[0], uv[3]],
            [uv[2], uv[3]],
        ];
        let col = decode_argb(color);
        let mut verts = [GpuVertex::default(); 4];
        for i in 0..4 {
            let rx = corners[i].0 * c - corners[i].1 * s + cx;
            let ry = corners[i].0 * s + corners[i].1 * c + cy;
            verts[i] = GpuVertex {
                clip_pos: to_ndc(rx, ry),
                uv: uvs[i],
                color: col,
                fog_color_op: [0.0, 0.0, 0.0, 0.0],
                fog_factor: 1.0,
                _pad: 0.0,
            };
        }
        crate::platform::queue_quad(DrawQuad {
            vertices: verts,
            texture: TextureKey::Anm(texture_id),
            pipeline: PipelineKey {
                additive,
                z_write: false,
                z_test: false,
            },
            is_3d: false,
            viewport: [0.0, 0.0, 640.0, 480.0, 0.0, 1.0],
        });
    }
    #[cfg(not(feature = "platform"))]
    let _ = (texture_id, cx, cy, w, h, rot_z, uv, color, additive);
}

/// Submits a 3D perspective-projected textured quad clipped to the playfield
/// viewport `(32, 16, 384, 448)` with linear distance fog.
#[allow(clippy::too_many_arguments)]
pub fn draw_quad_3d(
    texture_id: i32,
    clip_corners: [[f32; 4]; 4],
    uvs: [[f32; 2]; 4],
    color: u32,
    fog_rgb: [f32; 3],
    fog_factors: [f32; 4],
    additive: bool,
) {
    #[cfg(feature = "platform")]
    {
        use crate::platform::{decode_argb, DrawQuad, GpuVertex, PipelineKey, TextureKey};
        let col = decode_argb(color);
        let mut verts = [GpuVertex::default(); 4];
        for i in 0..4 {
            verts[i] = GpuVertex {
                clip_pos: clip_corners[i],
                uv: uvs[i],
                color: col,
                fog_color_op: [fog_rgb[0], fog_rgb[1], fog_rgb[2], 0.0],
                fog_factor: fog_factors[i],
                _pad: 0.0,
            };
        }
        crate::platform::queue_quad(DrawQuad {
            vertices: verts,
            texture: TextureKey::Anm(texture_id),
            pipeline: PipelineKey {
                additive,
                z_write: !additive,
                z_test: true,
            },
            is_3d: true,
            viewport: [32.0, 16.0, 384.0, 448.0, 0.0, 1.0],
        });
    }
    #[cfg(not(feature = "platform"))]
    let _ = (texture_id, clip_corners, uvs, color, fog_rgb, fog_factors, additive);
}

/// Submits a solid colored rectangle in 640x480 logical coordinates.
pub fn draw_solid_rect(x: f32, y: f32, w: f32, h: f32, color: u32, additive: bool) {
    #[cfg(feature = "platform")]
    {
        use crate::platform::{decode_argb, DrawQuad, GpuVertex, PipelineKey, TextureKey};
        let col = decode_argb(color);
        let pts = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)];
        let mut verts = [GpuVertex::default(); 4];
        for i in 0..4 {
            verts[i] = GpuVertex {
                clip_pos: to_ndc(pts[i].0, pts[i].1),
                uv: [0.5, 0.5],
                color: col,
                fog_color_op: [0.0, 0.0, 0.0, 0.0],
                fog_factor: 1.0,
                _pad: 0.0,
            };
        }
        crate::platform::queue_quad(DrawQuad {
            vertices: verts,
            texture: TextureKey::SolidWhite,
            pipeline: PipelineKey {
                additive,
                z_write: false,
                z_test: false,
            },
            is_3d: false,
            viewport: [0.0, 0.0, 640.0, 480.0, 0.0, 1.0],
        });
    }
    #[cfg(not(feature = "platform"))]
    let _ = (x, y, w, h, color, additive);
}

/// Submits a solid colored quad with per-corner ARGB colors (matching
/// `ScreenEffect::DrawColoredQuad` / the colored power/boss-bar vertices).
#[allow(clippy::too_many_arguments)]
pub fn draw_colored_quad(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    top_left: u32,
    top_right: u32,
    bottom_left: u32,
    bottom_right: u32,
) {
    #[cfg(feature = "platform")]
    {
        use crate::platform::{decode_argb, DrawQuad, GpuVertex, PipelineKey, TextureKey};
        let pts = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
        let cols = [top_left, top_right, bottom_left, bottom_right];
        let mut verts = [GpuVertex::default(); 4];
        for i in 0..4 {
            verts[i] = GpuVertex {
                clip_pos: to_ndc(pts[i].0, pts[i].1),
                uv: [0.5, 0.5],
                color: decode_argb(cols[i]),
                fog_color_op: [0.0, 0.0, 0.0, 0.0],
                fog_factor: 1.0,
                _pad: 0.0,
            };
        }
        crate::platform::queue_quad(DrawQuad {
            vertices: verts,
            texture: TextureKey::SolidWhite,
            pipeline: PipelineKey {
                additive: false,
                z_write: false,
                z_test: false,
            },
            is_3d: false,
            viewport: [0.0, 0.0, 640.0, 480.0, 0.0, 1.0],
        });
    }
    #[cfg(not(feature = "platform"))]
    let _ = (x0, y0, x1, y1, top_left, top_right, bottom_left, bottom_right);
}

pub fn global_anm() -> &'static Mutex<AnmManager> {
    static ANM: OnceLock<Mutex<AnmManager>> = OnceLock::new();
    ANM.get_or_init(|| Mutex::new(AnmManager::new()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn instr_at(offset: usize, flags: u16, opcode: i16, time: i16, args: &[i32]) -> AnmInstr {
        let mut bytes = Vec::new();
        for a in args {
            bytes.extend_from_slice(&a.to_le_bytes());
        }
        AnmInstr {
            opcode,
            size: 8 + bytes.len() as u16,
            time,
            flags,
            offset,
            args: bytes,
        }
    }

    fn instr(opcode: i16, time: i16, args: &[i32]) -> AnmInstr {
        instr_at(0, 0, opcode, time, args)
    }

    /// A manager holding one synthetic `.anm` whose script 0 is `script`.
    fn manager_with_script(script: Vec<AnmInstr>) -> AnmManager {
        let mut mgr = AnmManager::new();
        let mut anm = LoadedAnm {
            script_sprite_offsets: HashMap::new(),
            name: "test.anm".to_owned(),
            sprites: HashMap::new(),
            scripts: HashMap::new(),
            entries: Vec::new(),
            texture_ids: Vec::new(),
        };
        anm.scripts.insert(0, script);
        mgr.loaded.insert("test.anm".to_owned(), anm);
        mgr
    }

    #[test]
    fn anm_vm_group_helpers_match_cpp_contract() {
        let mut mgr = manager_with_script(vec![instr_at(0, 0, 3, 0, &[0])]);
        let script = vec![
            instr_at(0, 0, 3, 0, &[0]),
            instr_at(12, 0, 28, 0, &[1]),
            instr_at(24, 0, 20, 0, &[]),
        ];
        if let Some(anm) = mgr.loaded.get_mut("test.anm") {
            anm.scripts.insert(0, script.clone());
            anm.scripts.insert(1, script.clone());
            anm.scripts.insert(2, script);
            let sp = LoadedSprite {
                texture_id: 1,
                u0: 0.0,
                v0: 0.0,
                u1: 1.0,
                v1: 1.0,
                width: 16.0,
                height: 16.0,
            };
            anm.sprites.insert(0, sp);
        }
        let mut vms = vec![AnmVm::default(), AnmVm::default(), AnmVm::default()];
        mgr.execute_vms_anms(&mut vms, "test.anm", 0);
        assert_eq!(vms[0].script_id, 0);
        assert_eq!(vms[2].script_id, 2);
        assert_eq!(vms[0].font_width, 15);
        assert_eq!(vms[0].font_height, 15);
        assert_eq!(vms[0].base_sprite_id, -1);

        mgr.execute_scripts(&mut vms);
        // Frame 0 runs ANM_SET_ACTIVE_SPRITE 0 and reveals each VM.
        assert!(vms.iter().all(|vm| vm.visible && vm.active_sprite_id == 0));
        mgr.set_interrupt_active_vms(&mut vms, 7);
        assert!(vms.iter().all(|vm| vm.pending_interrupt == 7));

        let [x, y] = AnmManager::translate_rotation(2.0, 0.0, 1.0, 0.0, 10.0, 20.0);
        assert!((x - 10.0).abs() < 1e-6);
        assert!((y - 22.0).abs() < 1e-6);
        let [x, y] = AnmManager::translate_rotation(0.0, 2.0, 1.0, 0.0, 10.0, 20.0);
        assert!((x - 8.0).abs() < 1e-6);
        assert!((y - 20.0).abs() < 1e-6);
    }

    #[test]
    fn anm_global_color_mul_matches_set_color_modes() {
        let mgr = AnmManager::new();
        mgr.set_color_with_mul_enabled(0x8040_2040);
        assert!(mgr.color_mul_enabled());
        let src = 0xff80_4020;
        assert_eq!(mgr.modulate_color(src), 0xff40_1010);
        mgr.set_color(0x8080_8080);
        assert!(!mgr.color_mul_enabled());
        assert_eq!(mgr.modulate_color(src), src, "SetColor disables multiplication");
        mgr.set_color_with_mul_enabled(0x8080_8080);
        assert_eq!(mgr.modulate_color(src), src, "0x80808080 is the neutral factor");
    }

    #[test]
    fn script_vm_starts_hidden_until_a_sprite_is_set() {
        let mgr = manager_with_script(vec![
            instr_at(0, 0, 3, 0, &[7]),  // ANM_SET_ACTIVE_SPRITE 7
            instr_at(12, 0, 20, 0, &[]), // ANM_STOP
        ]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        assert!(!vm.visible, "SetAndExecuteScript clears visible before running");
        vm.tick(&mgr);
        assert_eq!(vm.active_sprite_id, 7);
        assert!(vm.visible, "ANM_SET_ACTIVE_SPRITE reveals the VM");
    }

    #[test]
    fn script_vm_that_skips_sprite_setup_stays_hidden() {
        // Mirrors `stg1enm.anm` script 11's unreachable-sprite branch: the
        // jump lands past the ANM_SET_ACTIVE_SPRITE block, so the VM must
        // stay hidden instead of becoming a sprite-less square.
        let mgr = manager_with_script(vec![
            instr_at(0, 0, 4, 0, &[28, 0]), // ANM_JUMP to offset 28
            instr_at(16, 0, 3, 0, &[7]),     // skipped sprite
            instr_at(28, 0, 20, 0, &[]),     // ANM_STOP
        ]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.tick(&mgr);
        assert_eq!(vm.active_sprite_id, -1);
        assert!(!vm.visible, "no sprite was selected, so nothing is drawn");
        assert!(vm.stopped);
    }

    #[test]
    fn stop_freezes_until_a_pending_interrupt() {
        let mgr = manager_with_script(vec![
            instr(3, 0, &[7]),  // ANM_SET_ACTIVE_SPRITE 7
            instr(20, 0, &[]),  // ANM_STOP
            instr(21, 0, &[5]), // ANM_INTERRUPT_LABEL 5
            instr(3, 0, &[9]),  // sprite 9 after the label
        ]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.tick(&mgr);
        assert_eq!(vm.active_sprite_id, 7);
        assert!(vm.stopped, "ANM_STOP freezes the script");
        assert!(!vm.finished, "a stopped VM can still be revived");

        vm.pending_interrupt = 5;
        vm.tick(&mgr);
        assert!(!vm.stopped, "the interrupt resumes the script");
        assert_eq!(vm.active_sprite_id, 9);
        assert_eq!(vm.pending_interrupt, 0);
    }

    #[test]
    fn interrupt_falls_back_to_the_default_label() {
        let mgr = manager_with_script(vec![
            instr(20, 0, &[]),     // ANM_STOP
            instr(21, 0, &[-1]),   // default interrupt label
            instr(3, 0, &[4]),     // sprite 4
        ]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.tick(&mgr);
        assert!(vm.stopped);

        vm.pending_interrupt = 3; // no label 3 -> default label
        vm.tick(&mgr);
        assert_eq!(vm.active_sprite_id, 4);
    }

    #[test]
    fn interrupt_does_not_revive_an_exited_vm() {
        let mgr = manager_with_script(vec![
            instr(2, 0, &[]),     // ANM_EXIT
            instr(21, 0, &[5]),   // label 5
            instr(3, 0, &[9]),
        ]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.tick(&mgr);
        assert!(vm.finished);

        vm.pending_interrupt = 5;
        vm.tick(&mgr);
        assert!(vm.finished, "ANM_EXIT is terminal (`currentInstruction = NULL`)");
        assert_eq!(vm.active_sprite_id, -1);
    }

    #[test]
    fn interrupt_without_a_label_leaves_the_vm_stopped() {
        let mgr = manager_with_script(vec![instr(20, 0, &[])]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.tick(&mgr);
        assert!(vm.stopped);
        let stopped_time = vm.time;

        // `spriteengine.cpp:1557-1567`: missing interrupt label clears both
        // `pendingInterrupt` and `stopped`, decrements `scriptTime` (cancelled
        // by the trailing tick), and skips the instruction loop for this frame;
        // on the next frame `ANM_STOP` executes again and re-stops the VM.
        vm.pending_interrupt = 3;
        vm.tick(&mgr);
        assert_eq!(vm.pending_interrupt, 0, "the request is consumed");
        assert!(!vm.stopped, "missing label clears stopped for the skipped frame");
        assert_eq!(vm.time, stopped_time, "scriptTime does not advance on missing label");

        vm.tick(&mgr);
        assert!(vm.stopped, "no label -> re-executing ANM_STOP keeps it stopped");
    }

    #[test]
    fn anm_jump_uses_the_byte_offset_and_time() {
        // Sizes: sprite (1 arg) = 12 bytes, JUMP (2 args) = 16 bytes, so the
        // third instruction lives at offset 28.
        let mgr = manager_with_script(vec![
            instr_at(0, 0, 3, 0, &[1]),      // sprite 1
            instr_at(12, 0, 4, 0, &[28, 0]), // ANM_JUMP to offset 28, script time 0
            instr_at(28, 0, 3, 5, &[2]),     // sprite 2 at script time 5
        ]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.tick(&mgr);
        assert_eq!(vm.active_sprite_id, 1, "sprite 2 is not due yet");
        assert_eq!(vm.pc, 2, "the jump landed on the instruction at offset 28");
        assert_eq!(vm.time, 1, "the jump resets the script clock to args[1]");

        for _ in 0..5 {
            vm.tick(&mgr);
        }
        assert_eq!(vm.active_sprite_id, 2, "sprite 2 runs once time reaches 5");
    }

    #[test]
    fn anm_dec_jump_loops_while_the_counter_is_positive() {
        // sprite (12 bytes) then DEC_JUMP (3 args = 20 bytes) back to offset 0.
        let mgr = manager_with_script(vec![
            instr_at(0, 0, 3, 0, &[1]),
            instr_at(12, 1, 5, 0, &[10000, 0, 0]), // flags bit 0: args[0] is a var
        ]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.vars_i[0] = 2;
        vm.tick(&mgr);
        assert_eq!(vm.vars_i[0], 0, "the loop ran until the counter hit zero");
        assert_eq!(vm.active_sprite_id, 1);
        assert_eq!(vm.pc, 2, "control falls past DEC_JUMP when the counter ends");
    }

    #[test]
    fn anm_wait_pauses_the_script_for_n_frames() {
        let mgr = manager_with_script(vec![
            instr_at(0, 0, 79, 0, &[2]), // ANM_WAIT 2
            instr_at(12, 0, 3, 0, &[5]), // sprite 5
        ]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.tick(&mgr);
        assert_eq!(vm.active_sprite_id, -1, "the wait holds the script");
        assert_eq!(vm.pc, 0);
        vm.tick(&mgr);
        assert_eq!(vm.active_sprite_id, -1);
        vm.tick(&mgr);
        assert_eq!(vm.active_sprite_id, 5, "the script resumes after the wait");
        assert_eq!(vm.wait_timer, 0);
    }

    #[test]
    fn anm_pos_time_linear_interpolates_over_the_duration() {
        // ANM_POS_TIME_LINEAR: target (10, 0, 0) over 2 frames.
        let mgr = manager_with_script(vec![instr_at(
            0,
            0,
            17,
            0,
            &[10.0f32.to_bits() as i32, 0, 0, 2],
        )]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.tick(&mgr);
        assert!((vm.pos[0] - 5.0).abs() < 1e-4, "halfway on frame 1: {}", vm.pos[0]);
        vm.tick(&mgr);
        assert!((vm.pos[0] - 10.0).abs() < 1e-4, "reaches the target on frame 2");
        vm.tick(&mgr);
        assert!((vm.pos[0] - 10.0).abs() < 1e-4, "the interpolation stays finished");
    }

    #[test]
    fn anm_scale_interp_and_arithmetic_ops() {
        // ANM_INTERP_SCALE_2 (36) to (2, 3) over 2 frames, then ADD_2 (49).
        let mgr = manager_with_script(vec![
            instr_at(
                0,
                0,
                36,
                0,
                &[2, 0, 2.0f32.to_bits() as i32, 3.0f32.to_bits() as i32],
            ),
            instr_at(20, 0, 49, 0, &[10000, 7, 5]), // int var 10000 = 7 + 5
        ]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.tick(&mgr);
        assert!((vm.scale[0] - 1.5).abs() < 1e-4, "scale x halfway: {}", vm.scale[0]);
        assert!((vm.scale[1] - 2.0).abs() < 1e-4, "scale y halfway: {}", vm.scale[1]);
        vm.tick(&mgr);
        assert!((vm.scale[0] - 2.0).abs() < 1e-4);
        assert_eq!(vm.vars_i[0], 12, "ADD_2 writes int var 10000");
    }

    #[test]
    fn anm_flagged_float_operands_resolve_variables() {
        // Stage 1 effect17 script 7: RAND_FLOAT var10004; var += 1.5;
        // SET_SCALE(flags=3) uses float var 10004 for both axes.
        let mgr = manager_with_script(vec![
            instr_at(0, 0, 60, 0, &[10004.0f32.to_bits() as i32, 1.0f32.to_bits() as i32]),
            instr_at(
                12,
                3,
                50,
                0,
                &[
                    10004.0f32.to_bits() as i32,
                    10004.0f32.to_bits() as i32,
                    1.5f32.to_bits() as i32,
                ],
            ),
            instr_at(
                32,
                3,
                7,
                0,
                &[10004.0f32.to_bits() as i32, 10004.0f32.to_bits() as i32],
            ),
        ]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.tick(&mgr);
        assert!(
            (1.5..=2.5).contains(&vm.scale[0]) && vm.scale[0] == vm.scale[1],
            "flagged scale must resolve var10004, got {:?}",
            vm.scale
        );
    }

    #[test]
    fn tick_with_rng_draws_from_the_caller_stream() {
        let mgr = manager_with_script(vec![instr_at(
            0,
            0,
            60,
            0,
            &[10004.0f32.to_bits() as i32, 1.0f32.to_bits() as i32],
        )]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        let mut rng = crate::unsorted::Rng::new(7);
        let before = rng.get_generated();
        let mgr_before = mgr.rng.get().get_generated();
        vm.tick_with_rng(&mgr, &mut rng);
        assert!(rng.get_generated() > before, "caller Rng must advance");
        assert_eq!(
            mgr.rng.get().get_generated(),
            mgr_before,
            "manager Rng must stay untouched by tick_with_rng"
        );
    }

    #[test]
    fn anm_flagged_translation_rotation_and_velocities_resolve_variables() {
        let f = |v: f32| v.to_bits() as i32;
        let mgr = manager_with_script(vec![
            instr_at(0, 0x7, 6, 0, &[f(10004.0), f(10005.0), f(10006.0)]),
            instr_at(20, 0x7, 12, 0, &[f(10007.0), f(10004.0), f(10005.0)]),
            instr_at(40, 0x7, 13, 0, &[f(10004.0), f(10005.0), f(10006.0)]),
            instr_at(60, 0x3, 14, 0, &[f(10006.0), f(10007.0)]),
        ]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.vars_f[0] = 0.125;
        vm.vars_f[1] = 0.25;
        vm.vars_f[2] = 0.375;
        vm.vars_f[3] = 0.5;
        vm.tick(&mgr);
        assert_eq!(vm.pos, [0.125, 0.25, 0.375]);
        assert_eq!(vm.angle_vel, [0.125, 0.25, 0.375]);
        assert_eq!(vm.scale_vel, [0.375, 0.5]);
        // The end-of-tick angle velocity integration runs after SET_ROTATION.
        assert!((vm.rotation[0] - 0.625).abs() < 1e-5);
        assert!((vm.rotation[1] - 0.375).abs() < 1e-5);
        assert!((vm.rotation[2] - 0.625).abs() < 1e-5);
    }

    #[test]
    fn anm_packed_color_and_scroll_pos_match_cpp() {
        let mgr = manager_with_script(vec![
            instr_at(0, 0, 9, 0, &[0x0011_2233]),
            instr_at(12, 0, 26, 0, &[0.75f32.to_bits() as i32]),
            instr_at(24, 0, 26, 0, &[0.5f32.to_bits() as i32]),
        ]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.tick(&mgr);
        assert_eq!(vm.color & 0x00ff_ffff, 0x0011_2233);
        assert!((vm.scale[0] - 1.0).abs() < 1e-4);
        assert!((vm.uv_scroll[0] - 0.25).abs() < 1e-4, "scroll accumulated and wrapped: {}", vm.uv_scroll[0]);
    }

    #[test]
    fn anm_draw_vm_honours_anchor_and_uv_scroll() {
        let mut mgr = AnmManager::new();
        let mut anm = LoadedAnm {
            script_sprite_offsets: HashMap::new(),
            name: "test.anm".to_owned(),
            sprites: HashMap::new(),
            scripts: HashMap::new(),
            entries: Vec::new(),
            texture_ids: Vec::new(),
        };
        anm.sprites.insert(
            0,
            LoadedSprite {
                texture_id: 0,
                u0: 0.1,
                v0: 0.2,
                u1: 0.3,
                v1: 0.4,
                width: 384.0,
                height: 448.0,
            },
        );
        mgr.loaded.insert("test.anm".to_owned(), anm);
        let mut vm = AnmVm::with_sprite("test.anm", 0);
        vm.anchor = 3;
        vm.pos = [32.0, 16.0, 0.0];
        assert!(mgr.draw_vm(&vm));
        assert!((vm.pos[0] - 32.0).abs() < 1e-6);
    }

    #[test]
    fn anm_fade_dims_the_alpha() {
        // ANM_FADE to alpha 0 over 2 frames.
        let mgr = manager_with_script(vec![instr_at(0, 0, 15, 0, &[0, 2])]);
        let mut vm = AnmVm::with_script("test.anm", 0);
        assert_eq!((vm.color >> 24) & 0xff, 0xff);
        vm.tick(&mgr);
        let a = (vm.color >> 24) & 0xff;
        assert!((120..=135).contains(&a), "alpha halfway was {a}");
        vm.tick(&mgr);
        assert_eq!((vm.color >> 24) & 0xff, 0, "the fade reaches alpha 0");
    }

    #[test]
    fn start_script_preserves_sprite_when_new_script_skips_set_sprite() {
        // `SpriteEngine::StartScript` (`sprite.h:579-583`, `spriteengine.cpp:596-613`)
        // only clears `SpriteBase`, keeping `spriteData` / `spriteIndex` intact
        // when the new script does not run `ANM_SET_ACTIVE_SPRITE` (as happens
        // on 1/4 of Stage 1 `stg1enm.anm` script 11 snow enemies).
        let mut mgr = AnmManager::new();
        let mut anm = LoadedAnm {
            script_sprite_offsets: HashMap::new(),
            name: "test.anm".to_owned(),
            sprites: HashMap::new(),
            scripts: HashMap::new(),
            entries: Vec::new(),
            texture_ids: Vec::new(),
        };
        anm.scripts.insert(0, vec![instr_at(0, 0, 3, 0, &[7])]);
        anm.scripts.insert(1, vec![instr_at(0, 0, 8, 0, &[0])]);
        mgr.loaded.insert("test.anm".to_owned(), anm);

        let mut vm = AnmVm::with_script("test.anm", 0);
        vm.tick(&mgr);
        assert_eq!(vm.active_sprite_id, 7);

        vm.start_script("test.anm", 1);
        vm.tick(&mgr);
        assert_eq!(
            vm.active_sprite_id, 7,
            "start_script preserves the prior sprite when the new script skips SetSprite"
        );
        assert_eq!((vm.color >> 24) & 0xff, 0);
    }
}
