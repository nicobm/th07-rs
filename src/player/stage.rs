//! Touhou 07 3D `.std` stage background renderer, translated from
//! `some100/th07/src/th07/Stage.cpp`.
//!
//! Parses `stage{N}.std` + `stg{N}bg.anm`, runs the `.std` camera/fog script,
//! ticks each quad's `AnmVm`, projects world-space quads through a left-handed
//! D3D perspective camera, and submits them with linear distance fog.

use crate::anm::{draw_quad_3d, draw_solid_rect, global_anm, AnmVm};
use crate::compat::{
    d3dx_matrix_look_at_lh, d3dx_matrix_multiply, d3dx_matrix_perspective_fov_lh, D3DXVECTOR3,
};
use crate::player::std_parser::StdFile;
use crate::sound::global_sound;
use crate::ui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};

/// `Stage.cpp::InterpCubic(p0, p1, p2, p3, t)`: cubic Hermite curve from
/// `p0` to `p1` with `p2` / `p3` as the start / end tangents.
fn interp_cubic(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let v0 = (t - 1.0) * (t - 1.0) * (2.0 * t + 1.0);
    let v2 = t * t * (3.0 - 2.0 * t);
    let v1 = (1.0 - t) * (1.0 - t) * t;
    let v3 = (t - 1.0) * t * t;
    v0 * p0 + v2 * p1 + v1 * p2 + v3 * p3
}

#[derive(Clone, Copy, Debug)]
pub struct CamState {
    pos: [f32; 3],
    look_at: [f32; 3],
    up: [f32; 3],
    fov: f32,
}

impl Default for CamState {
    fn default() -> Self {
        Self {
            pos: [0.0, 0.0, 0.0],
            look_at: [0.0, 0.0, 1.0],
            up: [0.0, 1.0, 0.0],
            fov: std::f32::consts::FRAC_PI_6, // 30 deg
        }
    }
}

pub struct Stage {
    pub stage_num: i32,
    pub bg_anm: String,
    pub std_file: Option<StdFile>,
    pub quad_vms: Vec<AnmVm>,
    /// `Stage::vm1` / `vm2`: screen-space stage background sprites driven by
    /// `STD_BG_SCRIPT1/2` (script ids `0x300 + arg` in `stg{N}bg.anm`).
    pub vm1: Option<AnmVm>,
    pub vm2: Option<AnmVm>,
    pub script_frame: i32,
    pub script_idx: usize,
    /// `StdRawInstr`-driven script reached `STD_HALT`.
    pub script_halted: bool,
    pub stage_pos: [f32; 3],
    pub pos_start: [f32; 3],
    pub pos_end: [f32; 3],
    pub pos_t0: i32,
    pub pos_t1: i32,
    pub cam: CamState,
    pub cam_start: CamState,
    pub cam_end: CamState,
    /// `camTangentStart` / `camTangentEnd`: cubic (Bezier) control points.
    pub cam_tan_start: CamState,
    pub cam_tan_end: CamState,
    pub cam_timers: [i32; 4],
    pub cam_timers_max: [i32; 4],
    /// `StageEaseMode` per interpolated channel (pos, look-at, up, fov).
    pub cam_ease: [i32; 4],
    pub fog_color: u32,
    pub fog_near: f32,
    pub fog_far: f32,
    pub fog_start: (u32, f32, f32),
    pub fog_end: (u32, f32, f32),
    pub fog_timer: i32,
    pub fog_duration: i32,
    pub scroll: f32,
}

/// `g_Stage.scriptWaitTime` (`ECL_SET_SCRIPT_WAIT_TIME`, opcode 125). The
/// combat VM arms it and the stage script consumes it at `STD_HALT`.
static STAGE_SCRIPT_WAIT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Last stage camera (`pos`, `look_at`) copied for the effect manager, which
/// runs outside `Stage` (weather effects read the camera).
static STAGE_CAMERA: std::sync::OnceLock<std::sync::Mutex<([f32; 3], [f32; 3])>> =
    std::sync::OnceLock::new();

fn camera_slot() -> &'static std::sync::Mutex<([f32; 3], [f32; 3])> {
    STAGE_CAMERA.get_or_init(|| std::sync::Mutex::new(([0.0; 3], [0.0, 0.0, 1.0])))
}

/// Publishes the current stage camera for other managers.
pub fn set_global_camera(pos: [f32; 3], look_at: [f32; 3]) {
    if let Ok(mut slot) = camera_slot().lock() {
        *slot = (pos, look_at);
    }
}

/// Returns the camera last published by [`Stage::update`].
#[must_use]
pub fn global_camera() -> ([f32; 3], [f32; 3]) {
    camera_slot().lock().map_or(([0.0; 3], [0.0, 0.0, 1.0]), |c| *c)
}

/// Adds to `g_Stage.scriptWaitTime` (`ECL_SET_SCRIPT_WAIT_TIME`).
pub fn add_stage_script_wait(amount: i32) {
    STAGE_SCRIPT_WAIT.fetch_add(amount, std::sync::atomic::Ordering::Relaxed);
}

/// Consumes `g_Stage.scriptWaitTime`, returning the accumulated value.
fn take_stage_script_wait() -> i32 {
    STAGE_SCRIPT_WAIT.swap(0, std::sync::atomic::Ordering::Relaxed)
}

impl Stage {
    pub fn load(stage_num: i32) -> Self {
        let std_name = format!("stage{stage_num}.std");
        let bg_anm = format!("stg{stage_num}bg.anm");

        if let Ok(mut anm) = global_anm().lock() {
            let _ = anm.load_anm(&bg_anm);
        }

        let std_file = crate::assets::read_game_file(&std_name)
            .ok()
            .and_then(|bytes| StdFile::parse(&bytes).ok());

        let mut quad_vms = Vec::new();
        if let Some(sf) = &std_file {
            let anm_guard = global_anm().lock().ok();
            for obj in &sf.objects {
                for q in &obj.quads {
                    let mut vm = AnmVm::with_script(&bg_anm, q.anm_script.max(0) as u32);
                    if let Some(ref mgr) = anm_guard {
                        vm.tick(mgr);
                    }
                    quad_vms.push(vm);
                }
            }
        }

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

        let mut stage = Self {
            stage_num,
            bg_anm,
            std_file,
            quad_vms,
            vm1: None,
            vm2: None,
            script_frame: 0,
            script_idx: 0,
            script_halted: false,
            stage_pos: [0.0; 3],
            pos_start: [0.0; 3],
            pos_end: [0.0; 3],
            pos_t0: 0,
            pos_t1: 0,
            cam: CamState::default(),
            cam_start: CamState::default(),
            cam_end: CamState::default(),
            cam_tan_start: CamState::default(),
            cam_tan_end: CamState::default(),
            cam_timers: [0; 4],
            cam_timers_max: [0; 4],
            cam_ease: [0; 4],
            fog_color: 0xff14_1c34,
            fog_near: 200.0,
            fog_far: 900.0,
            fog_start: (0xff14_1c34, 200.0, 900.0),
            fog_end: (0xff14_1c34, 200.0, 900.0),
            fog_timer: 0,
            fog_duration: 0,
            scroll: 0.0,
        };
        // Execute frame-0 setup instructions immediately
        stage.step_script();
        stage
    }

    fn step_script(&mut self) {
        if self.script_halted {
            return;
        }
        let Some(sf) = &self.std_file else {
            return;
        };
        let mut halted = false;
        // Defensive budget: a malformed jump (`STD_JUMP` to an index past the
        // end of the script) would otherwise re-scan from index 0 forever.
        let mut executed = 0usize;
        let budget = sf.script.len().saturating_add(64);
        while self.script_idx < sf.script.len() {
            executed += 1;
            if executed > budget {
                break;
            }
            let ins = &sf.script[self.script_idx];
            if ins.frame > self.script_frame {
                break;
            }
            match ins.opcode {
                0 => {
                    // STD_CAM_POS_KEY: keyframe for stage scroll position
                    let next_pos = [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)];
                    self.pos_start = next_pos;
                    self.pos_t0 = ins.frame;
                    self.stage_pos = next_pos;
                    // Look ahead for next opcode 0 keyframe
                    if let Some(next_key) = sf.script[self.script_idx + 1..]
                        .iter()
                        .find(|n| n.opcode == 0)
                    {
                        self.pos_end = [
                            next_key.arg_f32(0),
                            next_key.arg_f32(1),
                            next_key.arg_f32(2),
                        ];
                        self.pos_t1 = next_key.frame;
                    } else {
                        self.pos_end = next_pos;
                        self.pos_t1 = ins.frame;
                    }
                }
                1 => {
                    // STD_FOG: color, near, far
                    self.fog_color = ins.args[0] | 0xff00_0000;
                    self.fog_near = ins.arg_f32(1);
                    self.fog_far = ins.arg_f32(2);
                }
                2 => {
                    // STD_FOG_INTERP: duration
                    self.fog_duration = ins.arg_i32(0).max(1);
                    self.fog_timer = 0;
                    self.fog_start = (self.fog_color, self.fog_near, self.fog_far);
                    if let Some(next_fog) = sf.script[self.script_idx + 1..]
                        .iter()
                        .find(|n| n.opcode == 1)
                    {
                        self.fog_end = (
                            next_fog.args[0] | 0xff00_0000,
                            next_fog.arg_f32(1),
                            next_fog.arg_f32(2),
                        );
                    }
                }
                3 => {
                    // STD_HALT: `ECL_SET_SCRIPT_WAIT_TIME` may defer the halt
                    // by one frame (`Stage.cpp`): the wait is consumed instead.
                    if take_stage_script_wait() != 0 {
                        // Keep the script running next frame.
                    } else {
                        self.script_halted = true;
                        halted = true;
                        break;
                    }
                }
                4 => {
                    // STD_JUMP: `args[0]` is the new instruction index and
                    // `args[1]` the new script time (`Stage.cpp`).
                    let target_idx = ins.arg_i32(0).max(0) as usize;
                    self.script_frame = ins.arg_i32(1);
                    self.cam_timers_max[0] = 0;
                    if target_idx < sf.script.len() {
                        self.script_idx = target_idx;
                    } else {
                        // Out-of-range jump: stop instead of restarting the
                        // whole script (that used to loop forever).
                        self.script_halted = true;
                        halted = true;
                        break;
                    }
                    continue;
                }
                5 => {
                    // STD_CAM_POS
                    self.cam_start.pos = self.cam_end.pos;
                    self.cam_end.pos = [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)];
                    if self.cam_timers_max[0] == 0 {
                        self.cam.pos = self.cam_end.pos;
                    }
                }
                6 => {
                    // STD_CAM_POS_INTERP: duration, ease mode
                    self.cam_timers_max[0] = ins.arg_i32(0).max(1);
                    self.cam_timers[0] = 0;
                    self.cam_ease[0] = ins.arg_i32(1);
                }
                7 => {
                    // STD_CAM_LOOKAT (direction vector in TH07)
                    self.cam_start.look_at = self.cam_end.look_at;
                    self.cam_end.look_at = [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)];
                    if self.cam_timers_max[1] == 0 {
                        self.cam.look_at = self.cam_end.look_at;
                    }
                }
                8 => {
                    // STD_CAM_LOOKAT_INTERP
                    self.cam_timers_max[1] = ins.arg_i32(0).max(1);
                    self.cam_timers[1] = 0;
                    self.cam_ease[1] = ins.arg_i32(1);
                }
                9 => {
                    // STD_CAM_UP
                    self.cam_start.up = self.cam_end.up;
                    self.cam_end.up = [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)];
                    if self.cam_timers_max[2] == 0 {
                        self.cam.up = self.cam_end.up;
                    }
                }
                10 => {
                    // STD_CAM_UP_INTERP
                    self.cam_timers_max[2] = ins.arg_i32(0).max(1);
                    self.cam_timers[2] = 0;
                    self.cam_ease[2] = ins.arg_i32(1);
                }
                11 => {
                    // STD_CAM_FOV
                    self.cam_start.fov = self.cam_end.fov;
                    self.cam_end.fov = ins.arg_f32(0);
                    if self.cam_timers_max[3] == 0 {
                        self.cam.fov = self.cam_end.fov;
                    }
                }
                12 => {
                    // STD_CAM_FOV_INTERP
                    self.cam_timers_max[3] = ins.arg_i32(0).max(1);
                    self.cam_timers[3] = 0;
                    self.cam_ease[3] = ins.arg_i32(1);
                }
                13 => {
                    // STD_COLOR: backdrop tint, unused by this renderer.
                }
                14 => self.cam_start.pos = Self::vec3(ins),
                15 => self.cam_end.pos = Self::vec3(ins),
                16 => self.cam_tan_start.pos = Self::vec3(ins),
                17 => self.cam_tan_end.pos = Self::vec3(ins),
                18 => {
                    // STD_CAM_POS_INTERP_BEZIER: arm the cubic camera channel.
                    self.cam_timers_max[0] = ins.arg_i32(0);
                    self.cam_timers[0] = 0;
                    self.cam_ease[0] = 7; // STAGE_EASE_CUBIC_INTERP
                }
                19 => self.cam_start.look_at = Self::vec3(ins),
                20 => self.cam_end.look_at = Self::vec3(ins),
                21 => self.cam_tan_start.look_at = Self::vec3(ins),
                22 => self.cam_tan_end.look_at = Self::vec3(ins),
                23 => {
                    self.cam_timers_max[1] = ins.arg_i32(0);
                    self.cam_timers[1] = 0;
                    self.cam_ease[1] = 7;
                }
                24 => self.cam_start.up = Self::vec3(ins),
                25 => self.cam_end.up = Self::vec3(ins),
                26 => self.cam_tan_start.up = Self::vec3(ins),
                27 => self.cam_tan_end.up = Self::vec3(ins),
                28 => {
                    self.cam_timers_max[2] = ins.arg_i32(0);
                    self.cam_timers[2] = 0;
                    self.cam_ease[2] = 7;
                }
                29 => {
                    // STD_BG_SCRIPT1: `ExecuteAnmIdx(&vm1, arg + 0x300)` or
                    // `vm1.activeSpriteIdx = -1` when the argument is negative.
                    let idx = ins.arg_i32(0);
                    if idx >= 0 {
                        self.vm1 =
                            Some(AnmVm::with_script(&self.bg_anm, (idx + 0x300) as u32));
                        // `ExecuteAnmIdx` runs the script once immediately.
                        if let Some(vm) = &mut self.vm1 {
                            if let Ok(mgr) = global_anm().lock() {
                                vm.tick(&mgr);
                            }
                        }
                    } else if let Some(vm) = &mut self.vm1 {
                        vm.active_sprite_id = -1;
                        vm.finished = true;
                    }
                }
                30 => {
                    // STD_BG_SCRIPT2. The original's negative branch clears
                    // `vm1` instead of `vm2` (`Stage.cpp`, upstream bug);
                    // mirrored here for fidelity.
                    let idx = ins.arg_i32(0);
                    if idx >= 0 {
                        self.vm2 =
                            Some(AnmVm::with_script(&self.bg_anm, (idx + 0x300) as u32));
                        if let Some(vm) = &mut self.vm2 {
                            if let Ok(mgr) = global_anm().lock() {
                                vm.tick(&mgr);
                            }
                        }
                    } else if let Some(vm) = &mut self.vm1 {
                        vm.active_sprite_id = -1;
                        vm.finished = true;
                    }
                }
                _ => {}
            }
            self.script_idx += 1;
        }
        if !halted {
            self.script_frame += 1;
        }
    }

    /// `StageEaseMode` applied to the normalized interpolation factor.
    fn ease_t(mode: i32, t: f32) -> f32 {
        match mode {
            1 => {
                let u = 1.0 - t;
                1.0 - u * u
            }
            2 => {
                let u = 1.0 - t;
                1.0 - u * u * u
            }
            3 => {
                let u = 1.0 - t;
                1.0 - u * u * u * u
            }
            4 => t * t,
            5 => t * t * t,
            6 => t * t * t * t,
            _ => t,
        }
    }

    fn lerp3(out: &mut [f32; 3], start: &[f32; 3], end: &[f32; 3], t: f32) {
        for i in 0..3 {
            out[i] = start[i] + (end[i] - start[i]) * t;
        }
    }

    /// `Stage.cpp::InterpCubic(p0, p1, p2, p3, t)`: cubic Hermite defined by
    /// `start`, `end` and the two tangents.
    fn cubic3(
        out: &mut [f32; 3],
        start: &[f32; 3],
        end: &[f32; 3],
        tan_start: &[f32; 3],
        tan_end: &[f32; 3],
        t: f32,
    ) {
        for i in 0..3 {
            out[i] = interp_cubic(start[i], end[i], tan_start[i], tan_end[i], t);
        }
    }

    fn vec3(ins: &crate::player::std_parser::StdInstr) -> [f32; 3] {
        [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)]
    }

    fn draw_bg_vms(&self) {
        let Ok(anm) = global_anm().lock() else {
            return;
        };
        for vm in [self.vm1.as_ref(), self.vm2.as_ref()].into_iter().flatten() {
            // The original only draws/drives VMs whose `activeSpriteIdx > 0`.
            if vm.active_sprite_id > 0 && vm.visible && !vm.finished {
                let _ = anm.draw_sprite(
                    &vm.anm_key,
                    vm.active_sprite_id,
                    vm.pos[0],
                    vm.pos[1],
                    vm.scale[0],
                    vm.scale[1],
                    vm.rotation[2],
                    vm.color,
                    vm.additive,
                );
            }
        }
    }

    pub fn update(&mut self) {
        self.scroll = (self.scroll + 1.2) % 64.0;
        self.step_script();

        // Interpolate stage scroll position between keyframes
        if self.pos_t1 > self.pos_t0 {
            let t = ((self.script_frame - self.pos_t0) as f32
                / (self.pos_t1 - self.pos_t0) as f32)
                .clamp(0.0, 1.0);
            for i in 0..3 {
                self.stage_pos[i] = self.pos_start[i] + (self.pos_end[i] - self.pos_start[i]) * t;
            }
        }

        // Interpolate every camera channel (`UpdateScriptAndCamera`):
        // 0 = pos, 1 = look-at, 2 = up, 3 = fov, each with its `StageEaseMode`.
        for idx in 0..4usize {
            let max = self.cam_timers_max[idx];
            if max == 0 {
                continue;
            }
            let t = if self.cam_timers[idx] < max {
                self.cam_timers[idx] += 1;
                self.cam_timers[idx] as f32 / max as f32
            } else {
                self.cam_timers[idx] = max;
                self.cam_timers_max[idx] = 0;
                1.0
            };
            let t = Self::ease_t(self.cam_ease[idx], t);
            if self.cam_ease[idx] == 7 {
                // STAGE_EASE_CUBIC_INTERP: `InterpCubic(start, end, control1,
                // control2, t)` with the tangent vectors as control points.
                match idx {
                    0 => Self::cubic3(
                        &mut self.cam.pos,
                        &self.cam_start.pos,
                        &self.cam_end.pos,
                        &self.cam_tan_start.pos,
                        &self.cam_tan_end.pos,
                        t,
                    ),
                    1 => Self::cubic3(
                        &mut self.cam.look_at,
                        &self.cam_start.look_at,
                        &self.cam_end.look_at,
                        &self.cam_tan_start.look_at,
                        &self.cam_tan_end.look_at,
                        t,
                    ),
                    _ => Self::cubic3(
                        &mut self.cam.up,
                        &self.cam_start.up,
                        &self.cam_end.up,
                        &self.cam_tan_start.up,
                        &self.cam_tan_end.up,
                        t,
                    ),
                }
                continue;
            }
            match idx {
                0 => Self::lerp3(&mut self.cam.pos, &self.cam_start.pos, &self.cam_end.pos, t),
                1 => Self::lerp3(
                    &mut self.cam.look_at,
                    &self.cam_start.look_at,
                    &self.cam_end.look_at,
                    t,
                ),
                2 => Self::lerp3(&mut self.cam.up, &self.cam_start.up, &self.cam_end.up, t),
                _ => {
                    self.cam.fov = self.cam_start.fov + (self.cam_end.fov - self.cam_start.fov) * t;
                }
            }
        }

        // Interpolate fog
        if self.fog_duration > 0 {
            self.fog_timer += 1;
            let t = (self.fog_timer as f32 / self.fog_duration as f32).clamp(0.0, 1.0);
            self.fog_near = self.fog_start.1 + (self.fog_end.1 - self.fog_start.1) * t;
            self.fog_far = self.fog_start.2 + (self.fog_end.2 - self.fog_start.2) * t;
            let lerp_ch = |shift: u32| -> u32 {
                let a = ((self.fog_start.0 >> shift) & 0xff) as f32;
                let b = ((self.fog_end.0 >> shift) & 0xff) as f32;
                ((a + (b - a) * t).clamp(0.0, 255.0) as u32) << shift
            };
            self.fog_color = 0xff00_0000 | lerp_ch(16) | lerp_ch(8) | lerp_ch(0);
            if self.fog_timer >= self.fog_duration {
                self.fog_duration = 0;
            }
        }

        // Publish the camera for the effect manager (weather reads it).
        set_global_camera(self.cam.pos, self.cam.look_at);

        if let Ok(mgr) = global_anm().lock() {
            for vm in &mut self.quad_vms {
                vm.tick(&mgr);
            }
            // `Stage::OnUpdate`: `vm1` / `vm2` run only while a sprite is set.
            if let Some(vm) = &mut self.vm1 {
                if vm.active_sprite_id > 0 {
                    vm.tick(&mgr);
                }
            }
            if let Some(vm) = &mut self.vm2 {
                if vm.active_sprite_id > 0 {
                    vm.tick(&mgr);
                }
            }
        }
    }

    pub fn draw(&self, frame: i32) {
        // Fill playfield with fog color (sky backdrop)
        draw_solid_rect(PLAYFIELD_X, PLAYFIELD_Y, PLAYFIELD_W, PLAYFIELD_H, self.fog_color, false);

        // `OnDrawHighPrio` draws the stage background VMs before the 3D scene.
        self.draw_bg_vms();

        // Render real 3D `.std` geometry using `stg{N}bg.anm`
        let drawn_3d = self.draw_std_3d();

        // Subtle falling snow / sakura petals overlay
        for i in 0..20 {
            let fi = i as f32;
            let px = PLAYFIELD_X
                + ((fi * 53.0 + frame as f32 * (0.6 + (i % 3) as f32 * 0.3)) % PLAYFIELD_W);
            let py = PLAYFIELD_Y
                + ((fi * 37.0 + frame as f32 * (1.2 + (i % 4) as f32 * 0.4)) % PLAYFIELD_H);
            let col = if self.stage_num >= 5 || i % 3 == 0 {
                0x88ff_bbee
            } else {
                0x77ee_f6ff
            };
            draw_solid_rect(px, py, 3.0, 3.0, col, true);
        }

        if !drawn_3d {
            // Fallback scrolling grid if no `.std` geometry was in view
            let mut y = PLAYFIELD_Y + self.scroll;
            while y < PLAYFIELD_Y + PLAYFIELD_H {
                draw_solid_rect(PLAYFIELD_X, y, PLAYFIELD_W, 1.0, 0x3399_ccff, false);
                y += 32.0;
            }
        }
    }

    fn draw_std_3d(&self) -> bool {
        let Some(sf) = &self.std_file else {
            return false;
        };
        let Ok(anm) = global_anm().lock() else {
            return false;
        };
        if anm.get(&self.bg_anm).is_none() {
            return false;
        }

        let eye = D3DXVECTOR3::new(self.cam.pos[0], self.cam.pos[1], self.cam.pos[2]);
        let at = D3DXVECTOR3::new(
            self.cam.pos[0] + self.cam.look_at[0],
            self.cam.pos[1] + self.cam.look_at[1],
            self.cam.pos[2] + self.cam.look_at[2],
        );
        let up_len = (self.cam.up[0] * self.cam.up[0]
            + self.cam.up[1] * self.cam.up[1]
            + self.cam.up[2] * self.cam.up[2])
            .sqrt();
        let up = if up_len > 0.001 {
            D3DXVECTOR3::new(self.cam.up[0], self.cam.up[1], self.cam.up[2])
        } else {
            D3DXVECTOR3::new(0.0, 1.0, 0.0)
        };

        let view = d3dx_matrix_look_at_lh(&eye, &at, &up);
        let proj = d3dx_matrix_perspective_fov_lh(
            self.cam.fov.clamp(0.15, 2.2),
            PLAYFIELD_W / PLAYFIELD_H,
            10.0,
            2400.0,
        );
        let vp = d3dx_matrix_multiply(&view, &proj);

        let fog_rgb = [
            ((self.fog_color >> 16) & 0xff) as f32 / 255.0,
            ((self.fog_color >> 8) & 0xff) as f32 / 255.0,
            (self.fog_color & 0xff) as f32 / 255.0,
        ];
        let fog_span = (self.fog_far - self.fog_near).max(1.0);

        // Build flat offset table from object index -> first quad_vm index
        let mut obj_vm_offsets = Vec::with_capacity(sf.objects.len());
        let mut running = 0usize;
        for obj in &sf.objects {
            obj_vm_offsets.push(running);
            running += obj.quads.len();
        }

        let mut drew_any = false;
        // Match `Stage.cpp` draw order: render z-level 0, then 1, 2, 3.
        for z_level in 0i8..=3 {
            for inst in &sf.instances {
                let obj_idx = inst.id as usize;
                let Some(obj) = sf.objects.get(obj_idx) else {
                    continue;
                };
                if obj.z_level != z_level {
                    continue;
                }
            let base_vm = obj_vm_offsets[obj_idx];

            // Coarse distance cull matching Stage.cpp:993 (1300^2).
            let cx = obj.pos[0] + inst.pos[0] - self.stage_pos[0] + obj.size[0] * 0.5 - self.cam.pos[0];
            let cy = obj.pos[1] + inst.pos[1] - self.stage_pos[1] + obj.size[1] * 0.5 - self.cam.pos[1];
            let cz = obj.pos[2] + inst.pos[2] - self.stage_pos[2] + obj.size[2] * 0.5 - self.cam.pos[2];
            if cx * cx + cy * cy + cz * cz > 1_690_000.0 {
                continue;
            }

            for (qi, q) in obj.quads.iter().enumerate() {
                let Some(vm) = self.quad_vms.get(base_vm + qi) else {
                    continue;
                };
                if !vm.visible {
                    continue;
                }
                let sprite_id = if vm.active_sprite_id >= 0 {
                    vm.active_sprite_id
                } else {
                    0
                };
                let Some(sp) = anm.get_sprite(&self.bg_anm, sprite_id) else {
                    continue;
                };

                let w = if q.size[0] != 0.0 { q.size[0] } else { sp.width };
                let h = if q.size[1] != 0.0 { q.size[1] } else { sp.height };
                let hw = w * 0.5;
                let hh = h * 0.5;

                let qx = vm.pos[0] + q.pos[0] + inst.pos[0] - self.stage_pos[0];
                let qy = vm.pos[1] + q.pos[1] + inst.pos[1] - self.stage_pos[1];
                let qz = vm.pos[2] + q.pos[2] + inst.pos[2] - self.stage_pos[2];

                let (sx, cx_r) = vm.rotation[0].sin_cos();
                let (sy, cy_r) = vm.rotation[1].sin_cos();
                let (sz, cz_r) = vm.rotation[2].sin_cos();

                let local = [(-hw, -hh), (hw, -hh), (-hw, hh), (hw, hh)];
                let mut clip = [[0.0f32; 4]; 4];
                let mut fogs = [1.0f32; 4];
                let mut behind_camera = true;

                for i in 0..4 {
                    let (lx, ly) = local[i];
                    // Rotate Z -> X -> Y (matching D3D ANM quad rotation)
                    let x1 = lx * cz_r - ly * sz;
                    let y1 = lx * sz + ly * cz_r;
                    let z1 = 0.0f32;

                    let y2 = y1 * cx_r - z1 * sx;
                    let z2 = y1 * sx + z1 * cx_r;

                    let x3 = x1 * cy_r + z2 * sy;
                    let z3 = -x1 * sy + z2 * cy_r;

                    let wx = x3 + qx;
                    let wy = y2 + qy;
                    let wz = z3 + qz;

                    let vw = wx * vp.m[0][3] + wy * vp.m[1][3] + wz * vp.m[2][3] + vp.m[3][3];
                    if vw > 1.0 {
                        behind_camera = false;
                    }
                    let vx = wx * vp.m[0][0] + wy * vp.m[1][0] + wz * vp.m[2][0] + vp.m[3][0];
                    let vy = wx * vp.m[0][1] + wy * vp.m[1][1] + wz * vp.m[2][1] + vp.m[3][1];
                    let vz = wx * vp.m[0][2] + wy * vp.m[1][2] + wz * vp.m[2][2] + vp.m[3][2];

                    clip[i] = [vx, vy, vz, vw.max(0.001)];
                    let dist = ((wx - self.cam.pos[0]).powi(2)
                        + (wy - self.cam.pos[1]).powi(2)
                        + (wz - self.cam.pos[2]).powi(2))
                    .sqrt();
                    fogs[i] = ((self.fog_far - dist) / fog_span).clamp(0.0, 1.0);
                }

                if behind_camera {
                    continue;
                }

                let u0 = sp.u0 + vm.uv_scroll[0];
                let v0 = sp.v0 + vm.uv_scroll[1];
                let u1 = sp.u1 + vm.uv_scroll[0];
                let v1 = sp.v1 + vm.uv_scroll[1];
                let uvs = [[u0, v0], [u1, v0], [u0, v1], [u1, v1]];

                draw_quad_3d(
                    sp.texture_id,
                    clip,
                    uvs,
                    vm.color,
                    fog_rgb,
                    fogs,
                    vm.additive,
                );
                drew_any = true;
            }
        }
        }

        drew_any
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::std_parser::{StdFile, StdInstr};

    fn synth_std(script: Vec<StdInstr>) -> StdFile {
        StdFile {
            stage_name: "test".to_owned(),
            bgm_names: Default::default(),
            bgm_paths: Default::default(),
            quad_count: 0,
            objects: Vec::new(),
            instances: Vec::new(),
            script,
        }
    }

    /// A `STD_JUMP` to an out-of-range instruction index used to reset
    /// `script_idx` to 0 and re-run the whole script (including the jump)
    /// forever inside one frame, which froze the game.
    #[test]
    fn out_of_range_jump_halts_instead_of_restarting() {
        let mut stage = Stage::load(1);
        stage.std_file = Some(synth_std(vec![StdInstr {
            frame: 0,
            opcode: 4, // STD_JUMP
            size: 12,
            args: [999_999, 0, 0],
        }]));
        stage.script_idx = 0;
        stage.script_frame = 0;
        stage.script_halted = false;

        stage.step_script();
        assert!(stage.script_halted, "the script must halt, not restart");

        // Repeated updates stay halted instead of re-running the jump.
        stage.update();
        assert!(stage.script_halted);
        assert_eq!(stage.script_idx, 0);
    }

    /// `STD_JUMP` carries an instruction index and the new script time, not a
    /// frame number (`Stage.cpp`).
    #[test]
    fn jump_uses_instruction_index_and_time() {
        let mut stage = Stage::load(1);
        stage.std_file = Some(synth_std(vec![
            StdInstr {
                frame: 0,
                opcode: 4, // STD_JUMP → index 2, time 5
                size: 12,
                args: [2, 5, 0],
            },
            StdInstr {
                frame: 0,
                opcode: 13, // STD_COLOR (ignored)
                size: 12,
                args: [0, 0, 0],
            },
            StdInstr {
                frame: 5,
                opcode: 13,
                size: 12,
                args: [0, 0, 0],
            },
        ]));
        stage.script_idx = 0;
        stage.script_frame = 0;
        stage.script_halted = false;

        stage.step_script();
        assert_eq!(stage.script_idx, 3, "jump lands after the target instruction");
        assert_eq!(stage.script_frame, 6, "script time restarts at args[1]");
    }

    fn f32_args(x: f32, y: f32, z: f32) -> [u32; 3] {
        [x.to_bits(), y.to_bits(), z.to_bits()]
    }

    #[test]
    fn interp_cubic_matches_the_decompiled_coefficients() {
        // t=0 -> p0, t=1 -> p1; at t=0.5 the weights are 0.5 / 0.5 / 0.125 / -0.125.
        assert!((interp_cubic(1.0, 5.0, 9.0, 13.0, 0.0) - 1.0).abs() < 1e-5);
        assert!((interp_cubic(1.0, 5.0, 9.0, 13.0, 1.0) - 5.0).abs() < 1e-5);
        let mid = interp_cubic(1.0, 5.0, 9.0, 13.0, 0.5);
        let expected = 0.5 * (1.0 + 5.0) + 0.125 * (9.0 - 13.0);
        assert!((mid - expected).abs() < 1e-5, "mid was {mid}");
    }

    #[test]
    fn bezier_camera_channel_uses_the_tangents() {
        let mut stage = Stage::load(1);
        stage.std_file = Some(synth_std(vec![
            StdInstr {
                frame: 0,
                opcode: 14, // STD_CAM_POS_INTERP_START
                size: 12,
                args: f32_args(0.0, 0.0, 0.0),
            },
            StdInstr {
                frame: 0,
                opcode: 15, // STD_CAM_POS_INTERP_END
                size: 12,
                args: f32_args(10.0, 0.0, 0.0),
            },
            StdInstr {
                frame: 0,
                opcode: 16, // STD_CAM_POS_INTERP_TAN_START
                size: 12,
                args: f32_args(0.0, 30.0, 0.0),
            },
            StdInstr {
                frame: 0,
                opcode: 17, // STD_CAM_POS_INTERP_TAN_END
                size: 12,
                args: f32_args(10.0, 0.0, 0.0),
            },
            StdInstr {
                frame: 0,
                opcode: 18, // STD_CAM_POS_INTERP_BEZIER, 2 frames
                size: 12,
                args: [2, 0, 0],
            },
        ]));
        stage.script_idx = 0;
        stage.script_frame = 0;
        stage.script_halted = false;

        stage.update(); // executes the setup and evaluates t = 0.5
        assert_eq!(stage.cam_ease[0], 7, "bezier mode arms the cubic channel");
        let expected_x = interp_cubic(0.0, 10.0, 0.0, 10.0, 0.5);
        assert!(
            (stage.cam.pos[0] - expected_x).abs() < 1e-4,
            "x was {} (expected {expected_x})",
            stage.cam.pos[0]
        );
        // The asymmetric start tangent bends y away from the straight 0 line.
        let expected_y = interp_cubic(0.0, 0.0, 30.0, 0.0, 0.5);
        assert!(
            (stage.cam.pos[1] - expected_y).abs() < 1e-4,
            "y was {} (expected {expected_y})",
            stage.cam.pos[1]
        );
        assert!(expected_y.abs() > 1.0, "the curve must leave the straight line");
    }

    #[test]
    fn bg_script_opcodes_install_stage_background_vms() {
        let mut stage = Stage::load(1);
        stage.std_file = Some(synth_std(vec![
            StdInstr {
                frame: 0,
                opcode: 29, // STD_BG_SCRIPT1
                size: 12,
                args: [4, 0, 0],
            },
            StdInstr {
                frame: 0,
                opcode: 30, // STD_BG_SCRIPT2
                size: 12,
                args: [5, 0, 0],
            },
        ]));
        stage.script_idx = 0;
        stage.script_frame = 0;
        stage.script_halted = false;
        stage.step_script();
        assert_eq!(stage.vm1.as_ref().expect("vm1 installed").script_id, 0x304);
        assert_eq!(stage.vm2.as_ref().expect("vm2 installed").script_id, 0x305);
    }

    #[test]
    fn bg_script_negative_argument_turns_the_vm_off() {
        let mut stage = Stage::load(1);
        stage.std_file = Some(synth_std(vec![
            StdInstr {
                frame: 0,
                opcode: 29,
                size: 12,
                args: [4, 0, 0],
            },
            StdInstr {
                frame: 0,
                opcode: 29,
                size: 12,
                args: [-1i32 as u32, 0, 0],
            },
        ]));
        stage.script_idx = 0;
        stage.script_frame = 0;
        stage.script_halted = false;
        stage.step_script();
        let vm = stage.vm1.as_ref().expect("vm1 stays allocated");
        assert_eq!(vm.active_sprite_id, -1, "negative arg clears the VM sprite");
        assert!(vm.finished);
    }
}
