//! Touhou 07 3D `.std` stage background renderer, ported from
//! `Cirno-Labs/th07/src/stage.cpp` / `stage.h`.
//!
//! Parses `stage{N}.std` + `stg{N}bg.anm`, runs the `.std` camera/fog script,
//! ticks each quad's `AnmVm`, projects world-space quads through a left-handed
//! D3D perspective camera, and submits them with linear distance fog.

pub mod std_parser;

use crate::spriteengine::{draw_quad_3d, draw_solid_rect, global_anm, AnmManager, AnmVm};
use crate::compat::{
    d3dx_matrix_look_at_lh, d3dx_matrix_multiply, d3dx_matrix_perspective_fov_lh,
    d3dx_vec3_normalize, D3DXVECTOR3,
};
use crate::sound::global_sound;
use crate::stage::std_parser::StdFile;
use crate::gui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};

/// `HermiteInterpolate(p0, p1, m0, m1, t)` (`stage.cpp`): cubic Hermite
/// curve from `p0` to `p1` with `m0` / `m1` as the start / end tangents.
#[must_use]
pub fn hermite_interpolate(p0: f32, p1: f32, m0: f32, m1: f32, t: f32) -> f32 {
    let f00 = (t - 1.0) * (t - 1.0) * (2.0 * t + 1.0);
    let f01 = t * t * (3.0 - 2.0 * t);
    let f10 = (1.0 - t) * (1.0 - t) * t;
    let f11 = (t - 1.0) * t * t;
    f00 * p0 + f01 * p1 + f10 * m0 + f11 * m1
}

/// `UpdateEasedVector` (`stage.cpp`): interpolate one 3D vector for a camera
/// fade channel using `mode` (1..3 ease out, 4..6 ease in, 7 Hermite), ticking
/// `timer` and clearing `frames` once complete.
#[allow(clippy::too_many_arguments)]
pub fn update_eased_vector(
    out: &mut [f32; 3],
    from: &[f32; 3],
    to: &[f32; 3],
    m0: &[f32; 3],
    m1: &[f32; 3],
    timer: &mut i32,
    frames: &mut i32,
    mode: i32,
) {
    let mut t = if *timer < *frames {
        *timer += 1;
        *timer as f32 / *frames as f32
    } else {
        *timer = *frames;
        *frames = 0;
        1.0
    };
    t = match mode {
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
    };
    if mode != 7 {
        for i in 0..3 {
            out[i] = (to[i] - from[i]) * t + from[i];
        }
    } else {
        for i in 0..3 {
            out[i] = hermite_interpolate(from[i], to[i], m0[i], m1[i], t);
        }
    }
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
        // `Stage::Stage()` / `Stage::AddedCallback` (`Stage.cpp:76-81`, `783-788`).
        Self {
            pos: [0.0, 0.0, 1000.0],
            look_at: [0.0, 0.0, 0.0],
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
    pub script_frame_sub: f32,
    pub script_idx: usize,
    /// `StdRawInstr`-driven script reached `STD_HALT`.
    pub script_halted: bool,
    /// `Stage::cameraTeleported`: armed by `STD_JUMP` and consumed by the
    /// next `STD_CAM_POS` to shift weather effects with the camera.
    pub camera_teleported: bool,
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
    pub cam_timers_sub: [f32; 4],
    pub cam_timers_max: [i32; 4],
    /// `StageEaseMode` per interpolated channel (pos, look-at, up, fov).
    pub cam_ease: [i32; 4],
    pub fog_color: u32,
    pub fog_near: f32,
    pub fog_far: f32,
    pub fog_start: (u32, f32, f32),
    pub fog_end: (u32, f32, f32),
    pub fog_timer: i32,
    pub fog_timer_sub: f32,
    pub fog_duration: i32,
    /// `Stage::color` (`STD_COLOR`, opcode 13): backdrop clear colour.
    pub color: u32,
    pub scroll: f32,
}

// `g_Stage.scriptWaitTime` (`ECL_SET_SCRIPT_WAIT_TIME`, opcode 125). The
// combat VM arms it and the stage script synchronizes to the opcode-31 marker
// with the matching value on the next `Stage::OnUpdate`.
thread_local! {
    static STAGE_SCRIPT_WAIT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// `g_Stage.color2` / `g_Stage.isDarkening` (`Stage.hpp:216-217`). The
/// original `g_Stage` is global; keeping this small state global lets
/// `Player::UpdateState` / `Player::OnDrawHighPrio` queue the next frame's
/// background blend without threading `&mut Stage` through every player path.
#[derive(Clone, Copy, Debug)]
struct StageBlendState {
    color2: u32,
    is_darkening: bool,
}

static STAGE_BLEND: std::sync::OnceLock<std::sync::Mutex<StageBlendState>> =
    std::sync::OnceLock::new();

fn stage_blend_slot() -> &'static std::sync::Mutex<StageBlendState> {
    STAGE_BLEND.get_or_init(|| {
        std::sync::Mutex::new(StageBlendState {
            color2: 0,
            is_darkening: false,
        })
    })
}

/// `Stage::RegisterChain` memsets `g_Stage` (clears `color2`/`isDarkening`).
pub fn reset_stage_blend() {
    if let Ok(mut blend) = stage_blend_slot().lock() {
        blend.color2 = 0;
        blend.is_darkening = false;
    }
}

/// Pure `Stage::SmoothBlendColor` channel step: when the stored target has no
/// alpha yet the new color replaces it; otherwise each channel is averaged.
fn smooth_blend_color_value(old: u32, color: u32) -> u32 {
    if (old >> 24) == 0 {
        color
    } else {
        let avg = |shift: u32| -> u32 {
            ((((color >> shift) & 0xff) + ((old >> shift) & 0xff)) >> 1) & 0xff
        };
        (avg(24) << 24) | (avg(16) << 16) | (avg(8) << 8) | avg(0)
    }
}

/// `Stage::SmoothBlendColor` (`Stage.cpp:511-531`): first color replaces the
/// target, subsequent calls average each channel with the previous value.
pub fn smooth_blend_color(color: u32) {
    if let Ok(mut blend) = stage_blend_slot().lock() {
        blend.color2 = smooth_blend_color_value(blend.color2, color);
    }
}

/// `BombData::DarkenViewport` tail (`BombData.cpp:57-60`): resets the ANM
/// global color, queues the viewport blend and keeps the multiply active for
/// the rest of this frame's draw chains.
pub fn darken_viewport(anm: &AnmManager, color: u32) {
    anm.set_color(0x8080_8080);
    smooth_blend_color(color);
    if let Ok(mut blend) = stage_blend_slot().lock() {
        blend.is_darkening = true;
    }
}

/// `Stage::OnDrawHighPrio` start: returns `color2` for this frame and resets
/// the pending blend to transparent `0x00808080` (`Stage.cpp:565-572`).
pub fn take_stage_color2() -> u32 {
    if let Ok(mut blend) = stage_blend_slot().lock() {
        let color = blend.color2;
        blend.color2 = 0x0080_8080;
        color
    } else {
        0
    }
}

/// `Stage::OnDrawLowPrio` tail: clears `isDarkening` and reports whether the
/// global color multiply should be disabled (`SetColor(0x80808080)`).
pub fn finish_stage_color() -> bool {
    if let Ok(mut blend) = stage_blend_slot().lock() {
        let was_darkening = blend.is_darkening;
        blend.is_darkening = false;
        !was_darkening
    } else {
        true
    }
}

/// `Stage::spellCardState` values (`Stage.hpp:20-25`).
pub const SPELLCARD_STATE_INACTIVE: i32 = 0;
pub const SPELLCARD_STATE_STARTING: i32 = 1;
pub const SPELLCARD_STATE_ACTIVE: i32 = 2;

struct SpellcardVm {
    vm: AnmVm,
}

struct SpellcardRuntime {
    stage_num: i32,
    state: i32,
    ticks_since_started: i32,
    vms_idx: usize,
    num_vms: usize,
    vms: Vec<SpellcardVm>,
}

impl Default for SpellcardRuntime {
    fn default() -> Self {
        Self {
            stage_num: 1,
            state: SPELLCARD_STATE_INACTIVE,
            ticks_since_started: 0,
            vms_idx: 0,
            num_vms: 1,
            vms: Vec::new(),
        }
    }
}

static SPELLCARD_RUNTIME: std::sync::OnceLock<std::sync::Mutex<SpellcardRuntime>> =
    std::sync::OnceLock::new();

fn spellcard_slot() -> &'static std::sync::Mutex<SpellcardRuntime> {
    SPELLCARD_RUNTIME.get_or_init(|| std::sync::Mutex::new(SpellcardRuntime::default()))
}

/// `EffectManager::AddedCallback` / `GuiImpl::MsgRead` spellcard ANM files
/// needed for each stage (loaded at the same global script offsets in C++).
#[must_use]
pub fn spellcard_anm_files(stage_num: i32) -> &'static [&'static str] {
    match stage_num {
        1 => &["eff01.anm"],
        2 => &["eff02.anm"],
        3 => &["eff03.anm"],
        4 => &["eff04.anm", "eff04b.anm"],
        5 => &["eff05.anm"],
        6 => &["eff05.anm", "eff06.anm"],
        7 => &["eff02.anm", "eff07.anm"],
        8 => &["eff07.anm", "eff08.anm"],
        _ => &["eff01.anm"],
    }
}

/// Initialises `g_Stage.numSpellcardVms` / `spellcardVmsIdx` for a stage and
/// clears any active spellcard background (`EffectManager::AddedCallback`).
pub fn reset_spellcard_runtime(stage_num: i32) {
    if let Ok(mut rt) = spellcard_slot().lock() {
        rt.stage_num = stage_num;
        rt.state = SPELLCARD_STATE_INACTIVE;
        rt.ticks_since_started = 0;
        rt.vms_idx = 0;
        rt.num_vms = match stage_num {
            4 | 5 | 6 | 8 => 2,
            _ => 1,
        };
        rt.vms.clear();
    }
}

/// `GuiImpl::MsgRead` adjustments for stages 6 / Extra / Phantasm.
pub fn ack_msg_read(msg_id: i32) {
    if msg_id % 10 != 0 {
        return;
    }
    if let Ok(mut rt) = spellcard_slot().lock() {
        match rt.stage_num {
            6 => rt.vms_idx = 2,
            7 => {
                rt.vms_idx = 1;
                rt.num_vms = 2;
            }
            8 => rt.vms_idx = 2,
            _ => {}
        }
    }
}

/// `(anm key, relative script id)` for the active spellcard background VMs.
fn spellcard_vm_specs(stage_num: i32, vms_idx: usize) -> Vec<(&'static str, u32)> {
    match stage_num {
        1 => vec![("eff01.anm", 0)],
        2 => vec![("eff02.anm", 0)],
        3 => vec![("eff03.anm", 0)],
        4 => vec![("eff04.anm", 0), ("eff04b.anm", 0)],
        5 => vec![("eff05.anm", 0), ("eff05.anm", 1)],
        6 => {
            if vms_idx >= 2 {
                vec![("eff06.anm", 0), ("eff06.anm", 1)]
            } else {
                vec![("eff05.anm", 0), ("eff05.anm", 1)]
            }
        }
        7 => {
            if vms_idx >= 1 {
                vec![("eff07.anm", 0), ("eff07.anm", 1)]
            } else {
                vec![("eff02.anm", 0)]
            }
        }
        8 => {
            if vms_idx >= 2 {
                vec![("eff08.anm", 0), ("eff08.anm", 1)]
            } else {
                vec![("eff07.anm", 0), ("eff07.anm", 1)]
            }
        }
        _ => vec![("eff01.anm", 0)],
    }
}

#[must_use]
pub fn spellcard_state() -> i32 {
    spellcard_slot()
        .lock()
        .map_or(SPELLCARD_STATE_INACTIVE, |rt| rt.state)
}

/// `EclManager::BeginSpellcard` (`EclManager.cpp:661-710`): start the
/// 60-frame fade and install the `eff0X.anm` spellcard background VMs.
pub fn begin_spellcard(mgr: Option<&AnmManager>) {
    if let Ok(mut rt) = spellcard_slot().lock() {
        rt.state = SPELLCARD_STATE_STARTING;
        rt.ticks_since_started = 0;
        let specs = spellcard_vm_specs(rt.stage_num, rt.vms_idx);
        let count = rt.num_vms.min(specs.len());
        rt.vms.clear();
        for &(key, script_id) in specs.iter().take(count) {
            let mut vm = AnmVm::with_script(key, script_id);
            if let Some(m) = mgr {
                vm.tick(m);
            }
            rt.vms.push(SpellcardVm { vm });
        }
    }
}

/// `ExInsYoumuSetGameSpeed` / `ExInsYoumuRestoreGameSpeed`
/// (`EnemyEclInstr.cpp:562-563, 615-616`): arm interrupts on the active
/// spellcard-background VMs.
pub fn set_spellcard_vm_interrupts(interrupt: i32) {
    if let Ok(mut rt) = spellcard_slot().lock() {
        for sv in &mut rt.vms {
            sv.vm.pending_interrupt = interrupt;
        }
    }
}

/// `EclManager::EndSpellcard`: return the stage to `SPELLCARD_STATE_INACTIVE`.
pub fn end_spellcard() {
    if let Ok(mut rt) = spellcard_slot().lock() {
        rt.state = SPELLCARD_STATE_INACTIVE;
        rt.ticks_since_started = 0;
    }
}

/// `Stage::OnUpdate` spellcard timer / VM step (`Stage.cpp:479-490`).
pub fn update_spellcard(mgr: &AnmManager) {
    if let Ok(mut rt) = spellcard_slot().lock()
        && rt.state >= SPELLCARD_STATE_STARTING {
            if rt.ticks_since_started == 60 {
                rt.state += 1;
            }
            rt.ticks_since_started += 1;
            for sv in &mut rt.vms {
                sv.vm.tick(mgr);
            }
        }
}

/// `Stage::OnDrawLowPrio` spellcard transition square and background VMs
/// (`Stage.cpp:647-675`).
pub fn draw_spellcard_phase(mgr: &AnmManager) {
    let Ok(rt) = spellcard_slot().lock() else {
        return;
    };
    if rt.state == SPELLCARD_STATE_STARTING {
        let alpha = (rt.ticks_since_started * 255 / 60).clamp(0, 255) as u32;
        draw_solid_rect(
            PLAYFIELD_X,
            PLAYFIELD_Y,
            PLAYFIELD_W,
            PLAYFIELD_H,
            alpha << 24,
            false,
        );
    }
    if rt.state >= SPELLCARD_STATE_STARTING {
        for sv in &rt.vms {
            let _ = mgr.draw_vm(&sv.vm);
        }
    }
}

/// Last stage camera copied for the effect manager, which runs outside
/// `Stage` (weather and stage background effects read the camera).
type GlobalCameraState = ([f32; 3], [f32; 3], [f32; 3], f32);
static STAGE_CAMERA: std::sync::OnceLock<std::sync::Mutex<GlobalCameraState>> =
    std::sync::OnceLock::new();

fn camera_slot() -> &'static std::sync::Mutex<GlobalCameraState> {
    STAGE_CAMERA.get_or_init(|| {
        std::sync::Mutex::new((
            [0.0; 3],
            [0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0],
            std::f32::consts::FRAC_PI_6,
        ))
    })
}

/// Publishes the current stage camera for other managers.
pub fn set_global_camera(pos: [f32; 3], look_at: [f32; 3], up: [f32; 3], fov: f32) {
    if let Ok(mut slot) = camera_slot().lock() {
        *slot = (pos, look_at, up, fov);
    }
}

/// Returns the camera last published by [`Stage::update`].
#[must_use]
pub fn global_camera() -> ([f32; 3], [f32; 3]) {
    camera_slot()
        .lock()
        .map_or(([0.0; 3], [0.0, 0.0, 1.0]), |c| (c.0, c.1))
}

/// Returns `(pos, look_at, up, fov)` as published by [`Stage::update`].
#[must_use]
pub fn global_camera_full() -> ([f32; 3], [f32; 3], [f32; 3], f32) {
    camera_slot()
        .lock()
        .map_or(([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], std::f32::consts::FRAC_PI_6), |c| *c)
}

/// `ECL_SET_SCRIPT_WAIT_TIME` (125): assigns `g_Stage.scriptWaitTime`.
pub fn set_stage_script_wait(value: i32) {
    STAGE_SCRIPT_WAIT.with(|slot| slot.set(value));
}

/// Reads `g_Stage.scriptWaitTime` without consuming it.
fn peek_stage_script_wait() -> i32 {
    STAGE_SCRIPT_WAIT.with(std::cell::Cell::get)
}

/// Consumes `g_Stage.scriptWaitTime`, returning its previous value.
fn take_stage_script_wait() -> i32 {
    STAGE_SCRIPT_WAIT.with(|slot| slot.replace(0))
}

impl Stage {
    pub fn load(stage_num: i32) -> Self {
        reset_stage_blend();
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

        // `GameManager.cpp:777-787`: load the stage theme/boss theme from
        // `stdData->bgmPaths[0..1]`. Stage 6 starts silent and preloads
        // `bgm/th07_13b.mid` in slot 2 for `ExInsYuyukoPlayResurrectionButterflyBgm`.
        if let Some(sf) = &std_file
            && let Ok(mut snd) = global_sound().lock() {
                snd.preload_bgm(0, &sf.bgm_paths[0]);
                snd.preload_bgm(1, &sf.bgm_paths[1]);
                if stage_num != 6 {
                    let _ = snd.play_preloaded_bgm(0);
                } else {
                    snd.stop_bgm();
                    snd.preload_bgm(2, "bgm/th07_13b.mid");
                }
            }

        let stage = Self {
            stage_num,
            bg_anm,
            std_file,
            quad_vms,
            vm1: None,
            vm2: None,
            script_frame: 0,
            script_frame_sub: 0.0,
            script_idx: 0,
            script_halted: false,
            camera_teleported: false,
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
            cam_timers_sub: [0.0; 4],
            cam_timers_max: [0; 4],
            cam_ease: [0; 4],
            fog_color: 0xff00_0000,
            fog_near: 200.0,
            fog_far: 500.0,
            fog_start: (0xff00_0000, 200.0, 500.0),
            fog_end: (0xff00_0000, 200.0, 500.0),
            fog_timer: 0,
            fog_timer_sub: 0.0,
            fog_duration: 0,
            color: 0,
            scroll: 0.0,
        };
        // The script executes starting on the first `OnUpdate` (`Stage.cpp:185`).
        // `Stage::Initialize` resets `scriptWaitTime` with the new stage.
        let _ = take_stage_script_wait();
        reset_spellcard_runtime(stage_num);
        stage
    }

    fn step_script(&mut self) {
        let Some(sf) = &self.std_file else {
            return;
        };
        self.script_halted = false;
        // `Stage::OnUpdate` (`Stage.cpp:165-183`): ECL_SET_SCRIPT_WAIT_TIME
        // jumps the stage script to the opcode-31 marker carrying that value.
        let wait = peek_stage_script_wait();
        if wait != 0 {
            self.script_idx = 0;
            if let Some(idx) = sf
                .script
                .iter()
                .position(|ins| ins.opcode == 31 && ins.arg_i32(0) == wait)
            {
                self.script_idx = idx + 1;
                self.script_frame = sf.script[idx].frame;
                self.script_frame_sub = 0.0;
                take_stage_script_wait();
            }
        }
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
                    // STD_FOG (`Stage.cpp:215-220`): updates `skyFog` and
                    // snapshots `fogStart`.
                    self.fog_color = ins.args[0];
                    self.fog_near = ins.arg_f32(1);
                    self.fog_far = ins.arg_f32(2);
                    self.fog_start = (self.fog_color, self.fog_near, self.fog_far);
                }
                2 => {
                    // STD_FOG_INTERP (`Stage.cpp:221-225`): snapshot the
                    // current fog as `fogEnd`; the next STD_FOG supplies
                    // `fogStart`. The interpolation runs from `fogEnd` at
                    // t=0 to `fogStart` at t=1.
                    self.fog_end = (self.fog_color, self.fog_near, self.fog_far);
                    self.fog_duration = ins.arg_i32(0);
                    self.fog_timer = 0;
                    self.fog_timer_sub = 0.0;
                }
                3 => {
                    // STD_HALT (`Stage.cpp:287-293`): if a wait value is armed,
                    // consume it and continue past the halt; otherwise stay on
                    // this instruction without advancing script time.
                    if peek_stage_script_wait() != 0 {
                        take_stage_script_wait();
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
                    self.script_frame_sub = 0.0;
                    self.cam_timers_max[0] = 0;
                    self.camera_teleported = true;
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
                    // STD_CAM_POS (`Stage.cpp:226-238`)
                    let next_pos = [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)];
                    if self.camera_teleported {
                        let diff = [
                            next_pos[0] - self.cam_end.pos[0],
                            next_pos[1] - self.cam_end.pos[1],
                            next_pos[2] - self.cam_end.pos[2],
                        ];
                        if let Ok(mut fx) = crate::effect::global_effects().lock() {
                            fx.shift_effects_after_camera_teleport(diff);
                        }
                        self.camera_teleported = false;
                    }
                    self.cam_start.pos = self.cam_end.pos;
                    self.cam_end.pos = next_pos;
                    if self.cam_timers_max[0] == 0 {
                        self.cam.pos = self.cam_end.pos;
                    }
                }
                6 => {
                    // STD_CAM_POS_INTERP: duration, ease mode (`stage.cpp:190`)
                    self.cam_timers_max[0] = ins.arg_i32(0).max(0);
                    self.cam_timers[0] = 0;
                    self.cam_timers_sub[0] = 0.0;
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
                    // STD_CAM_LOOKAT_INTERP (`stage.cpp:203`)
                    self.cam_timers_max[1] = ins.arg_i32(0).max(0);
                    self.cam_timers[1] = 0;
                    self.cam_timers_sub[1] = 0.0;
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
                    // STD_CAM_UP_INTERP (`stage.cpp:215`)
                    self.cam_timers_max[2] = ins.arg_i32(0).max(0);
                    self.cam_timers[2] = 0;
                    self.cam_timers_sub[2] = 0.0;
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
                    // STD_CAM_FOV_INTERP (`stage.cpp:228`)
                    self.cam_timers_max[3] = ins.arg_i32(0).max(0);
                    self.cam_timers[3] = 0;
                    self.cam_timers_sub[3] = 0.0;
                    self.cam_ease[3] = ins.arg_i32(1);
                }
                13 => {
                    // STD_COLOR (`Stage.cpp:284-286`): backdrop clear colour.
                    self.color = ins.args[0];
                }
                14 => self.cam_start.pos = Self::vec3(ins),
                15 => self.cam_end.pos = Self::vec3(ins),
                16 => self.cam_tan_start.pos = Self::vec3(ins),
                17 => self.cam_tan_end.pos = Self::vec3(ins),
                18 => {
                    // STD_CAM_POS_INTERP_BEZIER: arm the cubic camera channel.
                    self.cam_timers_max[0] = ins.arg_i32(0);
                    self.cam_timers[0] = 0;
                    self.cam_timers_sub[0] = 0.0;
                    self.cam_ease[0] = 7; // STAGE_EASE_CUBIC_INTERP
                }
                19 => self.cam_start.look_at = Self::vec3(ins),
                20 => self.cam_end.look_at = Self::vec3(ins),
                21 => self.cam_tan_start.look_at = Self::vec3(ins),
                22 => self.cam_tan_end.look_at = Self::vec3(ins),
                23 => {
                    self.cam_timers_max[1] = ins.arg_i32(0);
                    self.cam_timers[1] = 0;
                    self.cam_timers_sub[1] = 0.0;
                    self.cam_ease[1] = 7;
                }
                24 => self.cam_start.up = Self::vec3(ins),
                25 => self.cam_end.up = Self::vec3(ins),
                26 => self.cam_tan_start.up = Self::vec3(ins),
                27 => self.cam_tan_end.up = Self::vec3(ins),
                28 => {
                    self.cam_timers_max[2] = ins.arg_i32(0);
                    self.cam_timers[2] = 0;
                    self.cam_timers_sub[2] = 0.0;
                    self.cam_ease[2] = 7;
                }
                29 => {
                    // STD_BG_SCRIPT1: `ExecuteAnmIdx(&vm1, arg + 0x300)` or
                    // `vm1.activeSpriteIdx = -1` when the argument is negative.
                    // The Rust ANM manager stores `stg{N}bg.anm` scripts with
                    // per-file indices starting at 0 (the original's `+0x300`
                    // is only the global script-table base offset).
                    let idx = ins.arg_i32(0);
                    if idx >= 0 {
                        self.vm1 = Some(AnmVm::with_script(&self.bg_anm, idx as u32));
                        // `ExecuteAnmIdx` runs the script once immediately.
                        if let Some(vm) = &mut self.vm1
                            && let Ok(mgr) = global_anm().lock() {
                                vm.tick(&mgr);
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
                        self.vm2 = Some(AnmVm::with_script(&self.bg_anm, idx as u32));
                        if let Some(vm) = &mut self.vm2
                            && let Ok(mgr) = global_anm().lock() {
                                vm.tick(&mgr);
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
            crate::timer::tick_timer(
                &mut self.script_frame,
                &mut self.script_frame_sub,
                crate::timer::game_speed(),
            );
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
            out[i] = hermite_interpolate(start[i], end[i], tan_start[i], tan_end[i], t);
        }
    }

    fn vec3(ins: &crate::stage::std_parser::StdInstr) -> [f32; 3] {
        [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)]
    }

    fn draw_bg_vms(&self) {
        let Ok(anm) = global_anm().lock() else {
            return;
        };
        for vm in [self.vm1.as_ref(), self.vm2.as_ref()].into_iter().flatten() {
            // The original only draws/drives VMs whose `activeSpriteIdx > 0`.
            if vm.active_sprite_id > 0 && vm.visible && !vm.finished {
                // `SetupCameraStageBackground` maps this 2D camera 1:1 onto the
                // playfield viewport `(32, 16, 384, 448)`.
                let _ = anm.draw_sprite(
                    &vm.anm_key,
                    vm.active_sprite_id,
                    PLAYFIELD_X + vm.pos[0],
                    PLAYFIELD_Y + vm.pos[1],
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
        let game_speed = crate::timer::game_speed();
        for idx in 0..4usize {
            let max = self.cam_timers_max[idx];
            if max == 0 {
                continue;
            }
            let t = if self.cam_timers[idx] < max {
                crate::timer::tick_timer(
                    &mut self.cam_timers[idx],
                    &mut self.cam_timers_sub[idx],
                    game_speed,
                );
                (self.cam_timers[idx] as f32 + self.cam_timers_sub[idx]) / max as f32
            } else {
                self.cam_timers[idx] = max;
                self.cam_timers_sub[idx] = 0.0;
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

        // Interpolate fog (`Stage.cpp:445-473`): `skyFog = (fogStart - fogEnd)
        // * t + fogEnd`, with t = timer / duration clamped to 1.
        if self.fog_duration != 0 {
            crate::timer::tick_timer(
                &mut self.fog_timer,
                &mut self.fog_timer_sub,
                game_speed,
            );
            let t = ((self.fog_timer as f32 + self.fog_timer_sub) / self.fog_duration as f32)
                .min(1.0);
            let lerp_ch = |shift: u32| -> u32 {
                let start = ((self.fog_start.0 >> shift) & 0xff) as f32;
                let end = ((self.fog_end.0 >> shift) & 0xff) as f32;
                (((start - end) * t + end).clamp(0.0, 255.0) as u32) << shift
            };
            self.fog_color = lerp_ch(24) | lerp_ch(16) | lerp_ch(8) | lerp_ch(0);
            self.fog_near = (self.fog_start.1 - self.fog_end.1) * t + self.fog_end.1;
            self.fog_far = (self.fog_start.2 - self.fog_end.2) * t + self.fog_end.2;
            if self.fog_timer >= self.fog_duration {
                self.fog_duration = 0;
            }
        }

        // Publish the camera for the effect manager (weather reads it).
        set_global_camera(self.cam.pos, self.cam.look_at, self.cam.up, self.cam.fov);

        if let Ok(mgr) = global_anm().lock() {
            for vm in &mut self.quad_vms {
                vm.tick(&mgr);
            }
            // `Stage.cpp:479-490`: spellcard transition timer and background
            // VMs run after UpdateObjects and before vm1/vm2.
            update_spellcard(&mgr);
            // `Stage::OnUpdate`: `vm1` / `vm2` run only while a sprite is set.
            if let Some(vm) = &mut self.vm1
                && vm.active_sprite_id > 0 {
                    vm.tick(&mgr);
                }
            if let Some(vm) = &mut self.vm2
                && vm.active_sprite_id > 0 {
                    vm.tick(&mgr);
                }
        }
    }

    pub fn draw(&self, _frame: i32) {
        // `Stage.cpp:565-572`: install pending `color2` (border/bomb blend)
        // and reset it to transparent `0x00808080` for the next frame.
        if let Ok(anm) = global_anm().lock() {
            let color2 = take_stage_color2();
            if (color2 >> 24) != 0 {
                anm.set_color_with_mul_enabled(color2);
            }
        }
        // `Supervisor.cpp:637/644` clears the render target to black each
        // frame; the stage background is drawn by the 3D scene itself.
        draw_solid_rect(PLAYFIELD_X, PLAYFIELD_Y, PLAYFIELD_W, PLAYFIELD_H, 0xff00_0000, false);

        // `Stage.cpp`: the stage background objects / VMs are skipped once a
        // spellcard becomes ACTIVE (the eff0X spellcard background replaces
        // them); during STARTING they remain visible under the black fade.
        if spellcard_state() > SPELLCARD_STATE_STARTING {
            return;
        }

        // `OnDrawHighPrio` draws the stage background VMs before the 3D scene.
        self.draw_bg_vms();

        // `STD_COLOR` (opcode 13): clear the target with the backdrop colour
        // when nonzero (`Stage.cpp:587-591`).
        if self.color != 0 {
            draw_solid_rect(
                PLAYFIELD_X,
                PLAYFIELD_Y,
                PLAYFIELD_W,
                PLAYFIELD_H,
                self.color | 0xff00_0000,
                false,
            );
        }

        // Render real 3D `.std` geometry using `stg{N}bg.anm`
        let _ = self.draw_std_3d();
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

        let cam_pos = self.cam.pos;
        let eye = D3DXVECTOR3::new(cam_pos[0], cam_pos[1], cam_pos[2]);
        let look_v = D3DXVECTOR3::new(self.cam.look_at[0], self.cam.look_at[1], self.cam.look_at[2]);
        let look_dir_v = d3dx_vec3_normalize(&look_v);
        let look_dir = [look_dir_v.x, look_dir_v.y, look_dir_v.z];
        let at = eye + look_dir_v;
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
        // `Stage::DrawLayer` (`Stage.cpp:945-948`): the projected width of an
        // `autoRotate == 2` quad is measured along `(viewMatrix._11, _12, _13)`.
        let right_v = d3dx_vec3_normalize(&D3DXVECTOR3::new(
            view.m[0][0],
            view.m[0][1],
            view.m[0][2],
        ));
        let right = [right_v.x, right_v.y, right_v.z];
        let proj = d3dx_matrix_perspective_fov_lh(
            self.cam.fov.clamp(0.15, 2.2),
            PLAYFIELD_W / PLAYFIELD_H,
            30.0,
            1800.0,
        );
        let vp = d3dx_matrix_multiply(&view, &proj);

        // Projects a world-space point through the stage camera into
        // `(screen_x, screen_y, ndc_z)` matching `D3DXVec3Project`.
        let project = |p: [f32; 3]| -> Option<(f32, f32, f32)> {
            let vx = p[0] * vp.m[0][0] + p[1] * vp.m[1][0] + p[2] * vp.m[2][0] + vp.m[3][0];
            let vy = p[0] * vp.m[0][1] + p[1] * vp.m[1][1] + p[2] * vp.m[2][1] + vp.m[3][1];
            let vz = p[0] * vp.m[0][2] + p[1] * vp.m[1][2] + p[2] * vp.m[2][2] + vp.m[3][2];
            let vw = p[0] * vp.m[0][3] + p[1] * vp.m[1][3] + p[2] * vp.m[2][3] + vp.m[3][3];
            if vw <= 0.0 {
                return None;
            }
            let nx = vx / vw;
            let ny = vy / vw;
            let nz = vz / vw;
            // `GameManager::OnUpdate` sets `g_App.viewport` to the playfield
            // arena `(32, 16, 384, 448)`; `Stage::DrawLayer` projects against it.
            Some((
                PLAYFIELD_X + (nx + 1.0) * 0.5 * PLAYFIELD_W,
                PLAYFIELD_Y + (1.0 - ny) * 0.5 * PLAYFIELD_H,
                nz,
            ))
        };

        // `Stage.cpp:598-610`: the stage fog color is multiplied by the
        // active `AnmManager` global color when `colorMulEnabled` is set.
        let fog_argb = anm.modulate_color(0xff00_0000 | (self.fog_color & 0x00ff_ffff));
        let fog_rgb = [
            ((fog_argb >> 16) & 0xff) as f32 / 255.0,
            ((fog_argb >> 8) & 0xff) as f32 / 255.0,
            (fog_argb & 0xff) as f32 / 255.0,
        ];
        let fog_span = self.fog_far - self.fog_near;
        let fog_span = if fog_span.abs() > 0.001 { fog_span } else { 1.0 };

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

                // Coarse distance cull matching Stage.cpp:987-996.
                let cx = obj.pos[0] + inst.pos[0] - self.stage_pos[0]
                    + obj.size[0] * 0.5
                    - cam_pos[0];
                let cy = obj.pos[1] + inst.pos[1] - self.stage_pos[1]
                    + obj.size[1] * 0.5
                    - cam_pos[1];
                let cz = obj.pos[2] + inst.pos[2] - self.stage_pos[2]
                    + obj.size[2] * 0.5
                    - cam_pos[2];
                if cx * cx + cy * cy + cz * cz > 1_690_000.0 {
                    continue;
                }
                // View-direction frustum cull (`Stage.cpp:998-1004`).
                let dot = cx * look_dir[0] + cy * look_dir[1] + cz * look_dir[2];
                let radius = ((obj.size[0] * obj.size[0]
                    + obj.size[1] * obj.size[1]
                    + obj.size[2] * obj.size[2])
                    .sqrt())
                    * 0.5
                    + 880.0;
                if dot > radius || dot < 60.0 {
                    continue;
                }

                for (qi, q) in obj.quads.iter().enumerate() {
                    let Some(vm) = self.quad_vms.get(base_vm + qi) else {
                        continue;
                    };
                    if !vm.visible || vm.active_sprite_id < 0 {
                        continue;
                    }
                    let sprite_id = vm.active_sprite_id;
                    let Some(sp) = anm.get_sprite(&self.bg_anm, sprite_id) else {
                        continue;
                    };

                    // `Stage.cpp:1014-1025`: the VM position is overwritten
                    // every frame from `offset + quad.pos + instance.pos - stage.pos`.
                    let [screen_ox, screen_oy] = anm.offset();
                    let qx = vm.offset[0] + q.pos[0] + inst.pos[0] - self.stage_pos[0]
                        + screen_ox;
                    let qy = vm.offset[1] + q.pos[1] + inst.pos[1] - self.stage_pos[1]
                        + screen_oy;
                    let qz = vm.offset[2] + q.pos[2] + inst.pos[2] - self.stage_pos[2];
                    let scale_x = if q.size[0] != 0.0 {
                        q.size[0] / sp.width.max(1.0)
                    } else {
                        vm.scale[0]
                    };
                    let scale_y = if q.size[1] != 0.0 {
                        q.size[1] / sp.height.max(1.0)
                    } else {
                        vm.scale[1]
                    };

                    // `Stage.cpp:1027-1097`: `autoRotate == 2` quads are
                    // camera-facing billboards projected to screen space with
                    // manual fog/alpha fading (drawn with fog disabled).
                    if vm.auto_rotate == 2 {
                        // `DrawFacingCamera` calls `DrawInner`, which adds the
                        // AnmManager offset after projection; do not add it to
                        // the projected world coordinate.
                        let center = [qx - screen_ox, qy - screen_oy, qz];
                        let Some((sx, sy, depth)) = project(center) else {
                            continue;
                        };
                        if !(0.0..=1.0).contains(&depth) {
                            continue;
                        }
                        let var_98 = if q.size[0] != 0.0 { q.size[0] } else { sp.width };
                        let px_off = var_98 * scale_x;
                        let p2 = [
                            center[0] + right[0] * px_off,
                            center[1] + right[1] * px_off,
                            center[2] + right[2] * px_off,
                        ];
                        let Some((sx2, sy2, _)) = project(p2) else {
                            continue;
                        };
                        let proj_len = ((sx2 - sx) * (sx2 - sx) + (sy2 - sy) * (sy2 - sy)).sqrt();
                        let new_scale_x = if var_98.abs() > 0.001 {
                            proj_len / var_98
                        } else {
                            0.0
                        };
                        let new_scale_y = new_scale_x;

                        let fog_dist = ((center[0] - cam_pos[0]).powi(2)
                            + (center[1] - cam_pos[1]).powi(2)
                            + (center[2] - cam_pos[2]).powi(2))
                        .sqrt();
                        let mut color = vm.color;
                        if self.fog_near < fog_dist {
                            let denom = self.fog_near - self.fog_far;
                            if denom.abs() < 0.001 {
                                continue;
                            }
                            let t = (self.fog_near - fog_dist) / denom;
                            if t >= 1.0 {
                                continue;
                            }
                            let a = ((color >> 24) & 0xff) as f32;
                            let r = ((color >> 16) & 0xff) as f32;
                            let g = ((color >> 8) & 0xff) as f32;
                            let b = (color & 0xff) as f32;
                            let fr = ((self.fog_color >> 16) & 0xff) as f32;
                            let fg = ((self.fog_color >> 8) & 0xff) as f32;
                            let fb = (self.fog_color & 0xff) as f32;
                            let mix = |c: f32, f: f32| -> u32 {
                                (c - (c - f) * t).clamp(0.0, 255.0) as u32
                            };
                            let na = (a * (1.0 - t)).clamp(0.0, 255.0) as u32;
                            color = (na << 24)
                                | (mix(r, fr) << 16)
                                | (mix(g, fg) << 8)
                                | mix(b, fb);
                        }
                        let mut draw_x = sx;
                        let mut draw_y = sy;
                        // `DrawFacingCamera` (`AnmManager.cpp:1126-1183`).
                        if vm.anchor & 1 != 0 {
                            draw_x += sp.width * new_scale_x * 0.5;
                        }
                        if vm.anchor & 2 != 0 {
                            draw_y += sp.height * new_scale_y * 0.5;
                        }
                        let _ = anm.draw_sprite(
                            &self.bg_anm,
                            sprite_id,
                            draw_x,
                            draw_y,
                            new_scale_x,
                            new_scale_y,
                            vm.rotation[2],
                            color,
                            vm.additive,
                        );
                        drew_any = true;
                        continue;
                    }

                    // Normal 3D quad (`AnmManager::Draw3`).
                    let hw = sp.width * scale_x * 0.5;
                    let hh = sp.height * scale_y * 0.5;
                    let mut tx = qx;
                    let mut ty = qy;
                    let tz = qz;
                    // Anchor bits shift the quad centre by half its size so the
                    // quad starts at the VM position (`AnmManager.cpp:1446-1462`).
                    if vm.anchor & 1 != 0 {
                        tx += hw;
                    }
                    if vm.anchor & 2 != 0 {
                        ty += hh;
                    }

                    let (sx_rot, cx_rot) = vm.rotation[0].sin_cos();
                    let (sy_rot, cy_rot) = vm.rotation[1].sin_cos();
                    let (sz_rot, cz_rot) = vm.rotation[2].sin_cos();

                    let local = [(-hw, -hh), (hw, -hh), (-hw, hh), (hw, hh)];
                    let mut clip = [[0.0f32; 4]; 4];
                    let mut fogs = [1.0f32; 4];
                    let mut all_behind = true;

                    for i in 0..4 {
                        let (lx, ly) = local[i];
                        // D3D row-vector transform: S -> Rx -> Ry -> Rz.
                        let x1 = lx;
                        let y1 = ly * cx_rot;
                        let z1 = ly * sx_rot;
                        let x2 = x1 * cy_rot + z1 * sy_rot;
                        let y2 = y1;
                        let z2 = -x1 * sy_rot + z1 * cy_rot;
                        let x3 = x2 * cz_rot - y2 * sz_rot;
                        let y3 = x2 * sz_rot + y2 * cz_rot;

                        let wx = x3 + tx;
                        let wy = y3 + ty;
                        let wz = z2 + tz;

                        let vw = wx * vp.m[0][3] + wy * vp.m[1][3] + wz * vp.m[2][3] + vp.m[3][3];
                        if vw > 0.001 {
                            all_behind = false;
                        }
                        let vx = wx * vp.m[0][0] + wy * vp.m[1][0] + wz * vp.m[2][0] + vp.m[3][0];
                        let vy = wx * vp.m[0][1] + wy * vp.m[1][1] + wz * vp.m[2][1] + vp.m[3][1];
                        let vz = wx * vp.m[0][2] + wy * vp.m[1][2] + wz * vp.m[2][2] + vp.m[3][2];

                        clip[i] = [vx, vy, vz, vw.max(0.001)];
                        // D3D vertex fog uses view-space depth (`w` = view z).
                        fogs[i] = ((self.fog_far - vw) / fog_span).clamp(0.0, 1.0);
                    }

                    if all_behind {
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
                        anm.modulate_color(vm.color),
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
    #[test]
    fn spellcard_background_specs_cover_stage_variants() {
        use super::spellcard_vm_specs;
        assert_eq!(spellcard_vm_specs(1, 0), vec![("eff01.anm", 0)]);
        assert_eq!(
            spellcard_vm_specs(4, 0),
            vec![("eff04.anm", 0), ("eff04b.anm", 0)]
        );
        assert_eq!(
            spellcard_vm_specs(5, 0),
            vec![("eff05.anm", 0), ("eff05.anm", 1)]
        );
        assert_eq!(
            spellcard_vm_specs(6, 2),
            vec![("eff06.anm", 0), ("eff06.anm", 1)]
        );
        assert_eq!(
            spellcard_vm_specs(8, 2),
            vec![("eff08.anm", 0), ("eff08.anm", 1)]
        );
    }
    use super::*;
    use crate::stage::std_parser::{StdFile, StdInstr};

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

    #[test]
    fn script_wait_time_syncs_to_opcode31_marker_and_consumes_halt() {
        let mut stage = Stage::load(1);
        stage.std_file = Some(synth_std(vec![
            StdInstr {
                frame: 0,
                opcode: 3, // STD_HALT
                size: 12,
                args: [0, 0, 0],
            },
            StdInstr {
                frame: 10,
                opcode: 31, // script-time wait marker
                size: 12,
                args: [77, 0, 0],
            },
            StdInstr {
                frame: 10,
                opcode: 13, // STD_COLOR after marker
                size: 12,
                args: [0x1234_5678, 0, 0],
            },
        ]));
        stage.script_idx = 0;
        stage.script_frame = 0;
        stage.script_halted = false;

        stage.step_script();
        assert!(stage.script_halted, "STD_HALT stops without a wait");
        assert_eq!(stage.script_idx, 0);

        // Arming the wait marker revives the halted script and advances time
        // to the marker frame so the following instruction executes.
        set_stage_script_wait(77);
        stage.step_script();
        assert_eq!(peek_stage_script_wait(), 0);
        assert_eq!(stage.script_idx, 3);
        assert_eq!(stage.script_frame, 11);
        assert_eq!(stage.color, 0x1234_5678);
    }

    #[test]
    fn jump_camera_teleport_is_armed_until_next_cam_pos() {
        let mut stage = Stage::load(1);
        stage.std_file = Some(synth_std(vec![
            StdInstr {
                frame: 0,
                opcode: 4, // STD_JUMP to index 1, time 0
                size: 12,
                args: [1, 0, 0],
            },
            StdInstr {
                frame: 5,
                opcode: 5, // STD_CAM_POS later at frame 5
                size: 20,
                args: f32_args(50.0, 0.0, 0.0),
            },
        ]));
        stage.cam_end.pos = [0.0, 0.0, 1000.0];
        stage.cam.pos = [0.0, 0.0, 1000.0];
        stage.script_idx = 0;
        stage.script_frame = 0;
        stage.camera_teleported = false;
        stage.step_script();
        assert!(stage.camera_teleported, "STD_JUMP arms cameraTeleported");
        assert_eq!(stage.cam_end.pos, [0.0, 0.0, 1000.0]);
        stage.script_frame = 5;
        stage.step_script();
        assert!(!stage.camera_teleported, "STD_CAM_POS consumes teleport flag");
        assert_eq!(stage.cam_end.pos, [50.0, 0.0, 0.0]);
        assert_eq!(stage.cam.pos, [50.0, 0.0, 0.0]);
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
    fn smooth_blend_color_replaces_then_averages_like_cpp() {
        let first = smooth_blend_color_value(0x0080_8080, 0x8030_3030);
        assert_eq!(first, 0x8030_3030, "transparent old target is replaced");
        let second = smooth_blend_color_value(first, 0x8080_8080);
        assert_eq!(second, 0x8058_5858, "subsequent calls average channels");
        let third = smooth_blend_color_value(second, 0x0000_0000);
        assert_eq!(third, 0x402c_2c2c);
    }

    #[test]
    fn update_eased_vector_matches_stage_camera_channel() {
        let from = [0.0, 10.0, -2.0];
        let to = [10.0, 20.0, 2.0];
        let m0 = [0.0, 30.0, 0.0];
        let m1 = [10.0, 0.0, 0.0];
        let mut out = [0.0; 3];
        let mut timer = 0;
        let mut frames = 2;
        update_eased_vector(&mut out, &from, &to, &m0, &m1, &mut timer, &mut frames, 0);
        assert_eq!(timer, 1);
        assert_eq!(frames, 2);
        assert!((out[0] - 5.0).abs() < 1e-5);
        update_eased_vector(&mut out, &from, &to, &m0, &m1, &mut timer, &mut frames, 0);
        assert_eq!(timer, 2);
        assert!((out[0] - 10.0).abs() < 1e-5);
        update_eased_vector(&mut out, &from, &to, &m0, &m1, &mut timer, &mut frames, 0);
        assert_eq!(frames, 0);
        assert!((out[0] - 10.0).abs() < 1e-5);

        let mut timer = 0;
        let mut frames = 2;
        update_eased_vector(&mut out, &from, &to, &m0, &m1, &mut timer, &mut frames, 7);
        let expected_y = hermite_interpolate(10.0, 20.0, 30.0, 0.0, 0.5);
        assert!((out[1] - expected_y).abs() < 1e-4);
    }

    #[test]
    fn hermite_interpolate_matches_the_decompiled_coefficients() {
        // t=0 -> p0, t=1 -> p1; at t=0.5 the weights are 0.5 / 0.5 / 0.125 / -0.125.
        assert!((hermite_interpolate(1.0, 5.0, 9.0, 13.0, 0.0) - 1.0).abs() < 1e-5);
        assert!((hermite_interpolate(1.0, 5.0, 9.0, 13.0, 1.0) - 5.0).abs() < 1e-5);
        let mid = hermite_interpolate(1.0, 5.0, 9.0, 13.0, 0.5);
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
        let expected_x = hermite_interpolate(0.0, 10.0, 0.0, 10.0, 0.5);
        assert!(
            (stage.cam.pos[0] - expected_x).abs() < 1e-4,
            "x was {} (expected {expected_x})",
            stage.cam.pos[0]
        );
        // The asymmetric start tangent bends y away from the straight 0 line.
        let expected_y = hermite_interpolate(0.0, 0.0, 30.0, 0.0, 0.5);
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
        assert_eq!(stage.vm1.as_ref().expect("vm1 installed").script_id, 4);
        assert_eq!(stage.vm2.as_ref().expect("vm2 installed").script_id, 5);
    }

    #[test]
    fn fog_interp_matches_stage_cpp_order() {
        // Sequence from stage1.std: STD_FOG(A), STD_FOG_INTERP(300),
        // STD_FOG(B) interpolates skyFog from A at t=0 to B at t=1.
        let fog_a = 0xffff_ffffu32;
        let fog_b = 0xffb0_b0d0u32;
        let mut stage = Stage::load(1);
        stage.std_file = Some(synth_std(vec![
            StdInstr {
                frame: 0,
                opcode: 1,
                size: 20,
                args: [fog_a, 200.0f32.to_bits(), 800.0f32.to_bits()],
            },
            StdInstr {
                frame: 0,
                opcode: 2,
                size: 20,
                args: [300, 0, 0],
            },
            StdInstr {
                frame: 0,
                opcode: 1,
                size: 20,
                args: [fog_b, 500.0f32.to_bits(), 800.0f32.to_bits()],
            },
        ]));
        stage.script_idx = 0;
        stage.script_frame = 0;
        stage.script_halted = false;
        stage.update();
        // t = 1/300 -> almost A.
        assert!(stage.fog_near < 202.0 && stage.fog_near > 200.0);
        assert_eq!(stage.fog_far, 800.0);
        assert_eq!(stage.fog_color, 0xfffe_fefe);
        for _ in 0..299 {
            stage.update();
        }
        assert_eq!(stage.fog_color, fog_b);
        assert_eq!(stage.fog_near, 500.0);
        assert_eq!(stage.fog_duration, 0);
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

    #[test]
    fn spellcard_vm_interrupts_apply_to_active_background_vms() {
        reset_spellcard_runtime(1);
        begin_spellcard(None);
        set_spellcard_vm_interrupts(2);
        {
            let rt = spellcard_slot().lock().expect("spellcard runtime");
            assert_eq!(rt.vms.len(), 1);
            assert_eq!(rt.vms[0].vm.pending_interrupt, 2);
        }
        set_spellcard_vm_interrupts(1);
        let rt = spellcard_slot().lock().expect("spellcard runtime");
        assert_eq!(rt.vms[0].vm.pending_interrupt, 1);
    }
}
