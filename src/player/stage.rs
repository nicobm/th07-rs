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
            fov: 0.523_598_8, // 30 deg
        }
    }
}

pub struct Stage {
    pub stage_num: i32,
    pub bg_anm: String,
    pub std_file: Option<StdFile>,
    pub quad_vms: Vec<AnmVm>,
    pub script_frame: i32,
    pub script_idx: usize,
    pub stage_pos: [f32; 3],
    pub pos_start: [f32; 3],
    pub pos_end: [f32; 3],
    pub pos_t0: i32,
    pub pos_t1: i32,
    pub cam: CamState,
    pub cam_start: CamState,
    pub cam_end: CamState,
    pub cam_timers: [i32; 4],
    pub cam_timers_max: [i32; 4],
    pub fog_color: u32,
    pub fog_near: f32,
    pub fog_far: f32,
    pub fog_start: (u32, f32, f32),
    pub fog_end: (u32, f32, f32),
    pub fog_timer: i32,
    pub fog_duration: i32,
    pub scroll: f32,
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
            script_frame: 0,
            script_idx: 0,
            stage_pos: [0.0; 3],
            pos_start: [0.0; 3],
            pos_end: [0.0; 3],
            pos_t0: 0,
            pos_t1: 0,
            cam: CamState::default(),
            cam_start: CamState::default(),
            cam_end: CamState::default(),
            cam_timers: [0; 4],
            cam_timers_max: [0; 4],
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
        let Some(sf) = &self.std_file else {
            return;
        };
        let mut halted = false;
        while self.script_idx < sf.script.len() {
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
                    halted = true;
                    break;
                }
                4 => {
                    // STD_JUMP: jump to frame
                    let target_frame = ins.arg_i32(0);
                    self.script_frame = target_frame;
                    self.script_idx = sf
                        .script
                        .iter()
                        .position(|n| n.frame >= target_frame)
                        .unwrap_or(0);
                    continue;
                }
                5 => {
                    // STD_CAM_POS
                    self.cam.pos = [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)];
                }
                6 => {
                    // STD_CAM_POS_INTERP
                    self.cam_timers_max[0] = ins.arg_i32(0).max(1);
                    self.cam_timers[0] = 0;
                    self.cam_start.pos = self.cam.pos;
                    if let Some(n) = sf.script[self.script_idx + 1..].iter().find(|n| n.opcode == 5) {
                        self.cam_end.pos = [n.arg_f32(0), n.arg_f32(1), n.arg_f32(2)];
                    }
                }
                7 => {
                    // STD_CAM_LOOKAT (direction vector in TH07)
                    self.cam.look_at = [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)];
                }
                8 => {
                    // STD_CAM_LOOKAT_INTERP
                    self.cam_timers_max[1] = ins.arg_i32(0).max(1);
                    self.cam_timers[1] = 0;
                    self.cam_start.look_at = self.cam.look_at;
                    if let Some(n) = sf.script[self.script_idx + 1..].iter().find(|n| n.opcode == 7) {
                        self.cam_end.look_at = [n.arg_f32(0), n.arg_f32(1), n.arg_f32(2)];
                    }
                }
                9 => {
                    // STD_CAM_UP
                    self.cam.up = [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)];
                }
                11 => {
                    // STD_CAM_FOV
                    let fov = ins.arg_f32(0);
                    if fov > 0.05 && fov < 3.0 {
                        self.cam.fov = fov;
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

        // Interpolate camera pos/lookAt
        if self.cam_timers_max[0] > 0 {
            self.cam_timers[0] += 1;
            let t = (self.cam_timers[0] as f32 / self.cam_timers_max[0] as f32).clamp(0.0, 1.0);
            for i in 0..3 {
                self.cam.pos[i] = self.cam_start.pos[i] + (self.cam_end.pos[i] - self.cam_start.pos[i]) * t;
            }
            if self.cam_timers[0] >= self.cam_timers_max[0] {
                self.cam_timers_max[0] = 0;
            }
        }
        if self.cam_timers_max[1] > 0 {
            self.cam_timers[1] += 1;
            let t = (self.cam_timers[1] as f32 / self.cam_timers_max[1] as f32).clamp(0.0, 1.0);
            for i in 0..3 {
                self.cam.look_at[i] =
                    self.cam_start.look_at[i] + (self.cam_end.look_at[i] - self.cam_start.look_at[i]) * t;
            }
            if self.cam_timers[1] >= self.cam_timers_max[1] {
                self.cam_timers_max[1] = 0;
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

        if let Ok(mgr) = global_anm().lock() {
            for vm in &mut self.quad_vms {
                vm.tick(&mgr);
            }
        }
    }

    pub fn draw(&self, frame: i32) {
        // Fill playfield with fog color (sky backdrop)
        draw_solid_rect(PLAYFIELD_X, PLAYFIELD_Y, PLAYFIELD_W, PLAYFIELD_H, self.fog_color, false);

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
        for inst in &sf.instances {
            let obj_idx = inst.id as usize;
            let Some(obj) = sf.objects.get(obj_idx) else {
                continue;
            };
            let base_vm = obj_vm_offsets[obj_idx];

            // Coarse distance cull matching Stage.cpp
            let cx = obj.pos[0] + inst.pos[0] - self.stage_pos[0] + obj.size[0] * 0.5 - self.cam.pos[0];
            let cy = obj.pos[1] + inst.pos[1] - self.stage_pos[1] + obj.size[1] * 0.5 - self.cam.pos[1];
            let cz = obj.pos[2] + inst.pos[2] - self.stage_pos[2] + obj.size[2] * 0.5 - self.cam.pos[2];
            if cx * cx + cy * cy + cz * cz > 2_500_000.0 {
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

        drew_any
    }
}
