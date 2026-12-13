//! Touhou 07 ANM v2 animation engine, multi-entry sprite/script registry,
//! 2D sprite emitter, and 3D perspective/fog quad emitter.

pub mod parser;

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
    /// Per-entry breakdown preserving local sprite/script IDs.
    pub entries: Vec<LoadedAnmEntry>,
    pub texture_ids: Vec<i32>,
}

/// Live animation VM instance (mirroring `AnmVm` in `some100/th07/src/th07/AnmManager.hpp`).
#[derive(Clone, Debug)]
pub struct AnmVm {
    pub anm_key: String,
    pub script_id: u32,
    pub active_sprite_id: i32,
    pub pc: usize,
    pub time: i32,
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
    pub finished: bool,
    /// `AnmVm::isStopped`: `ANM_STOP` / `ANM_STOP_HIDE` halted the script but a
    /// pending interrupt can still revive it (see [`AnmVm::tick`]).
    pub stopped: bool,
    /// `AnmVm::pendingInterrupt`: `ECL_SET_PRIMARY_VM_INTERRUPT` (128) and
    /// `ECL_SET_VM_INTERRUPT` (129) arm a jump to `ANM_INTERRUPT_LABEL` (21).
    pub pending_interrupt: i32,
    /// `AnmVm::waitTimer`: `ANM_WAIT` (79) pauses the script for N frames.
    pub wait_timer: i32,
    pub vars_i: [i32; 6],
    pub vars_f: [f32; 4],
}

impl Default for AnmVm {
    fn default() -> Self {
        Self {
            anm_key: String::new(),
            script_id: 0,
            active_sprite_id: -1,
            pc: 0,
            time: 0,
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
            finished: false,
            stopped: false,
            pending_interrupt: 0,
            wait_timer: 0,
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
            visible: true,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_sprite(anm_key: &str, sprite_id: i32) -> Self {
        Self {
            anm_key: anm_key.to_owned(),
            active_sprite_id: sprite_id,
            visible: true,
            ..Self::default()
        }
    }

    /// Advances the ANM script VM by one 60 FPS frame.
    pub fn tick(&mut self, mgr: &AnmManager) {
        if self.finished {
            return;
        }
        if let Some(anm) = mgr.get(&self.anm_key) {
            if let Some(instrs) = anm.scripts.get(&self.script_id) {
                // `ExecuteScript` handles a pending interrupt first, even on a
                // stopped VM (`ANM_STOP` + `ECL_SET_VM_INTERRUPT`).
                if self.pending_interrupt != 0 {
                    self.handle_interrupt(instrs);
                    if self.finished {
                        return;
                    }
                }
                let mut steps = 0usize;
                while !self.stopped && self.pc < instrs.len() && steps < 64 {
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
                            self.handle_interrupt(instrs);
                            if self.stopped || self.finished {
                                break;
                            }
                            continue;
                        }
                        3 => {
                            self.active_sprite_id = ins.arg_i32(0);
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
                            self.pos = [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)];
                        }
                        7 => {
                            self.scale = [ins.arg_f32(0), ins.arg_f32(1)];
                        }
                        8 => {
                            let a = (ins.arg_i32(0).clamp(0, 255) as u32) << 24;
                            self.color = (self.color & 0x00ff_ffff) | a;
                        }
                        9 => {
                            let r = (ins.arg_i32(0).clamp(0, 255) as u32) << 16;
                            let g = (ins.arg_i32(1).clamp(0, 255) as u32) << 8;
                            let b = ins.arg_i32(2).clamp(0, 255) as u32;
                            self.color = (self.color & 0xff00_0000) | r | g | b;
                        }
                        10 => self.scale[0] = -self.scale[0],
                        11 => self.scale[1] = -self.scale[1],
                        12 => {
                            self.rotation = [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)];
                        }
                        13 => {
                            self.angle_vel = [ins.arg_f32(0), ins.arg_f32(1), ins.arg_f32(2)];
                        }
                        14 => {
                            self.scale_vel = [ins.arg_f32(0), ins.arg_f32(1)];
                        }
                        16 => {
                            self.additive = ins.arg_i32(0) != 0;
                        }
                        26 => self.uv_scroll[0] = ins.arg_f32(0),
                        27 => self.uv_scroll[1] = ins.arg_f32(0),
                        28 => self.visible = ins.arg_i32(0) != 0,
                        79 => {
                            // ANM_WAIT: hold the script for N frames (`goto stop`
                            // keeps the clock from advancing while it waits).
                            if self.wait_timer == 0 {
                                self.wait_timer = self.anm_int_arg(ins, 0);
                            } else {
                                self.wait_timer -= 1;
                            }
                            if self.wait_timer > 0 {
                                self.time -= 1;
                                break;
                            }
                            self.wait_timer = 0;
                        }
                        80 => self.uv_scroll_vel[0] = ins.arg_f32(0),
                        81 => self.uv_scroll_vel[1] = ins.arg_f32(0),
                        _ => {}
                    }
                    self.pc += 1;
                }
            }
        }
        self.scale[0] += self.scale_vel[0];
        self.scale[1] += self.scale_vel[1];
        self.rotation[0] += self.angle_vel[0];
        self.rotation[1] += self.angle_vel[1];
        self.rotation[2] += self.angle_vel[2];
        self.uv_scroll[0] += self.uv_scroll_vel[0];
        self.uv_scroll[1] += self.uv_scroll_vel[1];
        self.time += 1;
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
    }

    /// `AnmManager::ExecuteScript`'s `handle_interrupt` block: jump to the
    /// `ANM_INTERRUPT_LABEL` (21) whose argument matches `pending_interrupt`,
    /// falling back to the `0xffffffff` default label.
    fn handle_interrupt(&mut self, instrs: &[AnmInstr]) {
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
            self.visible = true;
        }
    }
}

pub struct AnmManager {
    loaded: HashMap<String, LoadedAnm>,
    next_tex_id: i32,
    texture_generations: HashMap<i32, u64>,
    textures_rgba: HashMap<i32, AnmTextureData>,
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
        let mut entries_out = Vec::with_capacity(parsed.entries.len());
        let mut texture_ids = Vec::new();
        let mut sprite_base: i32 = 0;
        let mut script_base: u32 = 0;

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
            let entry_sprite_count = entry.sprites.len() as i32;
            for sp in entry.sprites {
                let loaded_sp = LoadedSprite {
                    texture_id: tex_id,
                    u0: sp.x / tw,
                    v0: sp.y / th,
                    u1: (sp.x + sp.width) / tw,
                    v1: (sp.y + sp.height) / th,
                    width: sp.width,
                    height: sp.height,
                };
                local_sprites.insert(sp.id, loaded_sp.clone());
                all_sprites.insert(sprite_base.wrapping_add(sp.id), loaded_sp);
            }

            let mut local_scripts = HashMap::new();
            let entry_script_count = entry.scripts.len() as u32;
            for sc in entry.scripts {
                local_scripts.insert(sc.id, sc.instrs.clone());
                all_scripts.insert(script_base.wrapping_add(sc.id), sc.instrs);
            }

            entries_out.push(LoadedAnmEntry {
                texture_id: tex_id,
                sprite_offset: sprite_base,
                script_offset: script_base,
                sprites: local_sprites,
                scripts: local_scripts,
            });
            sprite_base += entry_sprite_count;
            script_base += entry_script_count;
        }

        self.loaded.insert(
            key.to_owned(),
            LoadedAnm {
                name: key.to_owned(),
                sprites: all_sprites,
                scripts: all_scripts,
                entries: entries_out,
                texture_ids,
            },
        );
        Ok(())
    }

    fn upload_gpu_texture(&mut self, tex_id: i32, td: &AnmTextureData) {
        let gen = self.texture_generations.entry(tex_id).or_insert(0);
        *gen += 1;
        #[cfg(feature = "vulkan")]
        crate::platform::sync_texture(
            crate::platform::TextureKey::Anm(tex_id),
            *gen,
            td.width,
            td.height,
            &td.rgba,
        );
        #[cfg(not(feature = "vulkan"))]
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

    /// Draws a sprite centered at `(cx, cy)` by cumulative sprite ID.
    /// Returns `true` if the sprite existed and was drawn.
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
        draw_textured_quad(
            sp.texture_id,
            cx,
            cy,
            sp.width * scale_x,
            sp.height * scale_y,
            rot_z,
            [sp.u0, sp.v0, sp.u1, sp.v1],
            color,
            additive,
        );
        true
    }

    /// Draws a sprite from a specific entry `(entry_idx, local_sprite_id)` centered at `(cx, cy)`.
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
        draw_textured_quad(
            sp.texture_id,
            cx,
            cy,
            sp.width * scale_x,
            sp.height * scale_y,
            rot_z,
            [sp.u0, sp.v0, sp.u1, sp.v1],
            color,
            additive,
        );
        true
    }

    /// Draws a sprite from its top-left corner `(x, y)` stretched to `(w, h)`.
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
        draw_textured_quad(
            sp.texture_id,
            x + w * 0.5,
            y + h * 0.5,
            w,
            h,
            0.0,
            [sp.u0, sp.v0, sp.u1, sp.v1],
            color,
            additive,
        );
        true
    }

    /// Draws an entire uploaded texture stretched to `(x, y, w, h)`.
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
        draw_textured_quad(
            tex_id,
            x + w * 0.5,
            y + h * 0.5,
            w,
            h,
            0.0,
            [0.0, 0.0, 1.0, 1.0],
            color,
            false,
        );
        true
    }

    /// Draws an entire uploaded texture filling the 640x480 canvas.
    pub fn draw_full_texture(&self, anm_key: &str, tex_idx: usize, color: u32) -> bool {
        self.draw_texture_rect(anm_key, tex_idx, 0.0, 0.0, 640.0, 480.0, color)
    }

    /// Draws an `AnmVm` at its current position/scale/rotation/color.
    pub fn draw_vm(&self, vm: &AnmVm) {
        if !vm.visible || vm.active_sprite_id < 0 {
            return;
        }
        let _ = self.draw_sprite(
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

/// Converts logical 640x480 screen coordinates to Vulkan/wgpu NDC clip coordinates.
#[inline]
fn to_ndc(x: f32, y: f32) -> [f32; 4] {
    [(x / 320.0) - 1.0, 1.0 - (y / 240.0), 0.0, 1.0]
}

/// Submits a textured 2D quad in 640x480 logical coordinates to the GPU backend.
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
    #[cfg(feature = "vulkan")]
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
    #[cfg(not(feature = "vulkan"))]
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
    #[cfg(feature = "vulkan")]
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
    #[cfg(not(feature = "vulkan"))]
    let _ = (texture_id, clip_corners, uvs, color, fog_rgb, fog_factors, additive);
}

/// Submits a solid colored rectangle in 640x480 logical coordinates.
pub fn draw_solid_rect(x: f32, y: f32, w: f32, h: f32, color: u32, additive: bool) {
    #[cfg(feature = "vulkan")]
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
    #[cfg(not(feature = "vulkan"))]
    let _ = (x, y, w, h, color, additive);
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

        vm.pending_interrupt = 3;
        vm.tick(&mgr);
        assert_eq!(vm.pending_interrupt, 0, "the request is consumed");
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
}
