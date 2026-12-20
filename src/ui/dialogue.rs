//! Touhou 07 `.msg` dialogue VM with `face_*.anm` character portraits and
//! pure-Rust `ab_glyph` Japanese TrueType text rasterization.

use std::sync::OnceLock;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

use crate::anm::{draw_solid_rect, global_anm};
use crate::core::button;
use crate::game::ShotType;
use crate::sound::global_sound;
use crate::ui::ascii_manager::draw_text_shadow;
use crate::ui::msg_parser::MsgFile;
use crate::ui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};

fn jp_font_bytes() -> Option<&'static [u8]> {
    static BYTES: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    BYTES
        .get_or_init(|| {
            const PATHS: &[&str] = &[
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/google-noto-sans-cjk-vf-fonts/NotoSansCJK-VF.ttc",
                "/usr/share/fonts/wqy-microhei-fonts/wqy-microhei.ttc",
                "/usr/share/fonts/google-droid-sans-fonts/DroidSansFallbackFull.ttf",
                "/usr/share/fonts/google-droid-sans-fonts/DroidSansJapanese.ttf",
                "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
            ];
            for &p in PATHS {
                if let Ok(b) = std::fs::read(p) {
                    if FontRef::try_from_slice(&b).is_ok() {
                        return Some(b);
                    }
                }
            }
            None
        })
        .as_deref()
}

/// Rasterizes a UTF-8 (Japanese + ASCII) string into an RGBA texture via `ab_glyph`.
pub(crate) fn rasterize_line_rgba(
    text: &str,
    px_size: f32,
    color: u32,
    width: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let bytes = jp_font_bytes()?;
    let font = FontRef::try_from_slice(bytes).ok()?;
    let scaled = font.as_scaled(PxScale::from(px_size));

    let height = (px_size.ceil() as u32 + 8).max(20);
    let mut rgba = vec![0u8; (width * height * 4) as usize];

    let cr = ((color >> 16) & 0xff) as u8;
    let cg = ((color >> 8) & 0xff) as u8;
    let cb = (color & 0xff) as u8;

    let mut caret_x = 4.0f32;
    let baseline_y = scaled.ascent() + 2.0;

    for ch in text.chars() {
        if ch.is_control() {
            continue;
        }
        let mut glyph = scaled.scaled_glyph(ch);
        glyph.position = ab_glyph::point(caret_x, baseline_y);
        let adv = scaled.h_advance(glyph.id);
        if let Some(outline) = scaled.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            let left = bounds.min.x.floor() as i32;
            let top = bounds.min.y.floor() as i32;
            outline.draw(|gx, gy, cov| {
                let px = left + gx as i32;
                let py = top + gy as i32;
                if px >= 0 && py >= 0 && px < width as i32 && py < height as i32 {
                    let idx = ((py as u32 * width + px as u32) * 4) as usize;
                    let a = (cov.clamp(0.0, 1.0) * 255.0) as u8;
                    if a > rgba[idx + 3] {
                        rgba[idx] = cr;
                        rgba[idx + 1] = cg;
                        rgba[idx + 2] = cb;
                        rgba[idx + 3] = a;
                    }
                }
            });
        }
        caret_x += adv;
        if caret_x > (width as f32 - px_size) {
            break;
        }
    }

    Some((width, height, rgba))
}

pub struct DialogueVm {
    pub msg_file: Option<MsgFile>,
    pub player_face_anm: String,
    pub boss_face_anm: String,
    pub active_script: Option<usize>,
    pub pc: usize,
    pub timer: i32,
    pub pause_frames: i32,
    pub lines: [String; 2],
    pub line_dirty: [bool; 2],
    pub line_dims: [(u32, u32); 2],
    pub left_portrait: Option<i32>,
    pub right_portrait: Option<i32>,
    pub active_speaker: u8,
}

impl DialogueVm {
    pub fn load(stage: i32, shot_type: ShotType) -> Self {
        let msg_name = format!("msg{stage}.dat");
        let msg_file = crate::assets::read_game_file(&msg_name)
            .ok()
            .and_then(|b| MsgFile::parse(&b).ok());

        let player_face_anm = match shot_type {
            ShotType::ReimuA | ShotType::ReimuB => "face_rm00.anm",
            ShotType::MarisaA | ShotType::MarisaB => "face_mr00.anm",
            ShotType::SakuyaA | ShotType::SakuyaB => "face_sk00.anm",
        }
        .to_owned();
        let boss_face_anm = format!("face_{stage:02}_00.anm");

        if let Ok(mut anm) = global_anm().lock() {
            let _ = anm.load_anm(&player_face_anm);
            let _ = anm.load_anm(&boss_face_anm);
        }

        Self {
            msg_file,
            player_face_anm,
            boss_face_anm,
            active_script: None,
            pc: 0,
            timer: 0,
            pause_frames: 0,
            lines: [String::new(), String::new()],
            line_dirty: [false, false],
            line_dims: [(0, 0), (0, 0)],
            left_portrait: None,
            right_portrait: None,
            active_speaker: 0,
        }
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active_script.is_some()
    }

    pub fn start(&mut self, script_idx: i32) {
        let idx = script_idx.max(0) as usize;
        if let Some(ref mf) = self.msg_file {
            if idx < mf.scripts.len() {
                self.active_script = Some(idx);
                self.pc = 0;
                self.timer = 0;
                self.pause_frames = 0;
                self.lines = [String::new(), String::new()];
                self.line_dirty = [true, true];
                self.left_portrait = None;
                self.right_portrait = None;
            }
        }
    }

    pub fn update(&mut self, input: u16, prev_input: u16) {
        let Some(script_idx) = self.active_script else {
            return;
        };
        let Some(mf) = self.msg_file.clone() else {
            self.active_script = None;
            return;
        };
        let Some(instrs) = mf.scripts.get(script_idx) else {
            self.active_script = None;
            return;
        };

        let confirm =
            (input & button::TH_BUTTON_SHOOT) != 0 && (prev_input & button::TH_BUTTON_SHOOT) == 0;
        let fast_skip = (input & button::TH_BUTTON_SKIP) != 0;

        if self.pause_frames > 0 {
            if confirm || fast_skip {
                self.pause_frames = 0;
            } else {
                self.pause_frames -= 1;
                return;
            }
        }

        while self.pc < instrs.len() {
            let ins = &instrs[self.pc];
            if i32::from(ins.time) > self.timer {
                break;
            }
            match ins.opcode {
                0 => {
                    // MSG_DELETE (`Gui.cpp:842-844`)
                    self.active_script = None;
                    self.left_portrait = None;
                    self.right_portrait = None;
                    self.lines = [String::new(), String::new()];
                    self.line_dims = [(0, 0), (0, 0)];
                    self.line_dirty = [false, false];
                    return;
                }
                1 => {
                    // MSG_SHOW_PORTRAIT (`Gui.cpp:845-866`): arg 2 is an ANM
                    // script index, not a face sprite ID. Only initialize the
                    // portrait slot to expression 0 if not yet shown.
                    let side = ins.arg_i16(0);
                    if side == 0 {
                        if self.left_portrait.is_none() {
                            self.left_portrait = Some(0);
                        }
                        self.active_speaker = 0;
                    } else {
                        if self.right_portrait.is_none() {
                            self.right_portrait = Some(0);
                        }
                        self.active_speaker = 1;
                    }
                }
                2 => {
                    // MSG_CHANGE_FACE (`Gui.cpp:867-874`)
                    let side = ins.arg_i16(0);
                    let expr = i32::from(ins.arg_i16(2)).max(0);
                    if side == 0 {
                        self.left_portrait = Some(expr);
                        self.active_speaker = 0;
                    } else {
                        self.right_portrait = Some(expr);
                        self.active_speaker = 1;
                    }
                }
                3 => {
                    // MSG_DIALOGUE (`Gui.cpp:897-924`): setting line 0 clears
                    // line 1 so old text does not linger beneath a 1-line box.
                    let line_idx = (ins.arg_i16(2).clamp(0, 1)) as usize;
                    if line_idx == 0 {
                        self.lines[1].clear();
                        self.line_dims[1] = (0, 0);
                        self.line_dirty[1] = true;
                    }
                    self.lines[line_idx] = ins.dialogue_text();
                    self.line_dirty[line_idx] = true;
                }
                4 => {
                    // MSG_PAUSE (`Gui.cpp:925-939`): flush dirty text lines
                    // before returning so dialogue text is visible during pause.
                    self.flush_dirty_lines();
                    self.pause_frames = ins.arg_i32(0).clamp(15, 360);
                    self.pc += 1;
                    return;
                }
                7 => {
                    // MSG_MUSIC
                    let track_idx = ins.arg_i32(0).max(0) as usize;
                    if let Ok(mut snd) = global_sound().lock() {
                        snd.play_bgm_index(track_idx);
                    }
                }
                12 => {
                    // MSG_FADEOUT_MUSIC
                    if let Ok(mut snd) = global_sound().lock() {
                        snd.fade_out_bgm(1.5);
                    }
                }
                _ => {}
            }
            self.pc += 1;
        }
        self.timer += if fast_skip { 4 } else { 1 };
        if self.pc >= instrs.len() {
            self.active_script = None;
            self.left_portrait = None;
            self.right_portrait = None;
        }

        self.flush_dirty_lines();
    }

    fn flush_dirty_lines(&mut self) {
        // Upload dirty Japanese text lines as GPU textures
        for i in 0..2 {
            if self.line_dirty[i] {
                self.line_dirty[i] = false;
                if self.lines[i].is_empty() {
                    self.line_dims[i] = (0, 0);
                    continue;
                }
                let key = format!("__msg_line_{i}");
                if let Some((w, h, rgba)) =
                    rasterize_line_rgba(&self.lines[i], 16.0, 0xffff_ffff, 360)
                {
                    if let Ok(mut anm) = global_anm().lock() {
                        anm.upload_dynamic_rgba(&key, w, h, rgba);
                    }
                    self.line_dims[i] = (w, h);
                }
            }
        }
    }

    pub fn draw(&self) {
        if !self.is_active() {
            return;
        }

        let anm_guard = global_anm().lock().ok();
        // Portraits
        if let Some(sp) = self.left_portrait {
            let tint = if self.active_speaker == 0 {
                0xffff_ffff
            } else {
                0xff88_8888
            };
            if let Some(ref anm) = anm_guard {
                let _ = anm.draw_sprite(
                    &self.player_face_anm,
                    sp,
                    PLAYFIELD_X + 96.0,
                    PLAYFIELD_Y + PLAYFIELD_H - 148.0,
                    0.85,
                    0.85,
                    0.0,
                    tint,
                    false,
                );
            }
        }
        if let Some(sp) = self.right_portrait {
            let tint = if self.active_speaker == 1 {
                0xffff_ffff
            } else {
                0xff88_8888
            };
            if let Some(ref anm) = anm_guard {
                let _ = anm.draw_sprite(
                    &self.boss_face_anm,
                    sp,
                    PLAYFIELD_X + PLAYFIELD_W - 96.0,
                    PLAYFIELD_Y + PLAYFIELD_H - 148.0,
                    0.85,
                    0.85,
                    0.0,
                    tint,
                    false,
                );
            }
        }
        drop(anm_guard);

        // Dialogue box
        let bx = PLAYFIELD_X + 10.0;
        let by = PLAYFIELD_Y + PLAYFIELD_H - 76.0;
        let bw = PLAYFIELD_W - 20.0;
        let bh = 66.0;
        draw_solid_rect(bx, by, bw, bh, 0xcc14_0a22, false);
        draw_solid_rect(bx, by, bw, 2.0, 0xffff_99cc, false);

        for i in 0..2 {
            let ly = by + 10.0 + i as f32 * 24.0;
            let (tw, th) = self.line_dims[i];
            if tw > 0 && th > 0 {
                if let Ok(anm) = global_anm().lock() {
                    let _ = anm.draw_texture_rect(
                        &format!("__msg_line_{i}"),
                        0,
                        bx + 6.0,
                        ly,
                        tw as f32,
                        th as f32,
                        0xffff_ffff,
                    );
                }
            } else if !self.lines[i].is_empty() {
                draw_text_shadow(&self.lines[i], bx + 8.0, ly + 4.0, 1.2, 0xffff_ffff);
            }
        }
    }
}
