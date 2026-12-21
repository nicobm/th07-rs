//! Touhou 07 `.msg` dialogue VM with `face_*.anm` character portraits and
//! pure-Rust `ab_glyph` Japanese TrueType text rasterization.

use std::sync::OnceLock;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

use crate::anm::{draw_solid_rect, global_anm};
use crate::core::button;
use crate::game::ShotType;
use crate::sound::global_sound;
use crate::ui::ascii_manager::{draw_text_shadow, draw_text_shadow_with_anm};
use crate::ui::msg_parser::MsgFile;
use crate::ui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};

fn jp_font_bytes() -> Option<&'static [u8]> {
    static BYTES: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    BYTES
        .get_or_init(|| {
            const PATHS: &[&str] = &[
                "/usr/share/fonts/wqy-microhei-fonts/wqy-microhei.ttc",
                "/usr/share/fonts/google-noto-sans-cjk-vf-fonts/NotoSansCJK-VF.ttc",
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/google-droid-sans-fonts/DroidSansFallbackFull.ttf",
                "/usr/share/fonts/google-droid-sans-fonts/DroidSansJapanese.ttf",
                "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
            ];
            for &p in PATHS {
                if let Ok(b) = std::fs::read(p)
                    && FontRef::try_from_slice(&b).is_ok() {
                        return Some(b);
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
    rasterize_line_impl(text, px_size, color, width, false)
}

/// Rasterizes a line horizontally centered inside `width` (used by the boss
/// title/name `MSG_TEXT_INTRODUCE` lines).
pub(crate) fn rasterize_line_centered_rgba(
    text: &str,
    px_size: f32,
    color: u32,
    width: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    rasterize_line_impl(text, px_size, color, width, true)
}

fn rasterize_line_impl(
    text: &str,
    px_size: f32,
    color: u32,
    width: u32,
    centered: bool,
) -> Option<(u32, u32, Vec<u8>)> {
    let bytes = jp_font_bytes()?;
    let font = FontRef::try_from_slice(bytes).ok()?;
    let scaled = font.as_scaled(PxScale::from(px_size));

    let height = (px_size.ceil() as u32 + 8).max(20);
    let mut rgba = vec![0u8; (width * height * 4) as usize];

    let cr = ((color >> 16) & 0xff) as u8;
    let cg = ((color >> 8) & 0xff) as u8;
    let cb = (color & 0xff) as u8;

    let start_x = if centered {
        let total: f32 = text
            .chars()
            .filter(|ch| !ch.is_control())
            .map(|ch| scaled.h_advance(scaled.scaled_glyph(ch).id))
            .sum();
        ((width as f32 - total) * 0.5).max(2.0)
    } else {
        4.0
    };
    let mut caret_x = start_x;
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
    /// `GuiMsgVm::framesElapsedDuringPause`.
    pub frames_elapsed_during_pause: i32,
    /// `GuiMsgVm::ignoreWaitCounter` (`MSG_APPEAR_ENEMY` lets the ECL
    /// timeline advance for one frame while dialogue is still displayed).
    pub ignore_wait_counter: i32,
    /// `GuiMsgVm::dialogueSkippable` (`MSG_ALLOW_SKIP`).
    pub dialogue_skippable: bool,
    pub lines: [String; 2],
    pub line_dirty: [bool; 2],
    pub line_dims: [(u32, u32); 2],
    pub intro_lines: [String; 2],
    pub intro_dirty: [bool; 2],
    pub intro_dims: [(u32, u32); 2],
    pub intro_timer: i32,
    /// Set by `MSG_NEXT_LEVEL` (11) so the supervisor advances the stage.
    pub next_level: bool,
    /// Set by `MSG_STAGERESULTS` (9) to trigger stage-clear bookkeeping.
    pub stage_results: bool,
    /// Set by `MSG_MUSIC` (7) so Supervisor can update `stageTextVm[0]`.
    pub stage_music_text: Option<i32>,
    /// Set by `MSG_FADE_IN_EFFECT` (14): registers the 402-frame white
    /// fullscreen fade-in ScreenEffect.
    pub fade_in_fullscreen: bool,
    pub left_portrait: Option<i32>,
    pub right_portrait: Option<i32>,
    pub active_speaker: u8,
    /// `g_Stage.stdData->bgmPaths[4]` for `MSG_MUSIC` fallback paths.
    pub bgm_paths: [String; 4],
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
        let bgm_paths = crate::assets::read_game_file(&format!("stage{stage}.std"))
            .ok()
            .and_then(|b| crate::player::std_parser::StdFile::parse(&b).ok())
            .map_or_else(Default::default, |std| std.bgm_paths);

        Self {
            msg_file,
            player_face_anm,
            boss_face_anm,
            active_script: None,
            pc: 0,
            timer: 0,
            frames_elapsed_during_pause: 0,
            ignore_wait_counter: 0,
            dialogue_skippable: true,
            lines: [String::new(), String::new()],
            line_dirty: [false, false],
            line_dims: [(0, 0), (0, 0)],
            intro_lines: [String::new(), String::new()],
            intro_dirty: [false, false],
            intro_dims: [(0, 0), (0, 0)],
            intro_timer: 0,
            next_level: false,
            stage_results: false,
            stage_music_text: None,
            fade_in_fullscreen: false,
            left_portrait: None,
            right_portrait: None,
            active_speaker: 0,
            bgm_paths,
        }
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active_script.is_some()
    }

    /// `Gui::MsgWait()`: true while a message is active and the script is not
    /// currently in an `MSG_APPEAR_ENEMY` ignore window.
    #[must_use]
    pub fn msg_wait(&self) -> bool {
        self.active_script.is_some() && self.ignore_wait_counter == 0
    }

    pub fn start(&mut self, script_idx: i32) {
        let idx = script_idx.max(0) as usize;
        if let Some(ref mf) = self.msg_file
            && idx < mf.scripts.len() {
                self.active_script = Some(idx);
                self.pc = 0;
                self.timer = 0;
                self.frames_elapsed_during_pause = 0;
                self.ignore_wait_counter = 0;
                self.dialogue_skippable = true;
                self.lines = [String::new(), String::new()];
                self.line_dirty = [true, true];
                self.line_dims = [(0, 0), (0, 0)];
                self.intro_lines = [String::new(), String::new()];
                self.intro_dirty = [false, false];
                self.intro_dims = [(0, 0), (0, 0)];
                self.intro_timer = 0;
                self.next_level = false;
                self.stage_results = false;
                self.stage_music_text = None;
                self.fade_in_fullscreen = false;
                self.left_portrait = None;
                self.right_portrait = None;
            }
    }

    fn finish(&mut self) {
        self.active_script = None;
        self.left_portrait = None;
        self.right_portrait = None;
        self.lines = [String::new(), String::new()];
        self.line_dirty = [false, false];
        self.line_dims = [(0, 0), (0, 0)];
        self.intro_lines = [String::new(), String::new()];
        self.intro_dirty = [false, false];
        self.intro_dims = [(0, 0), (0, 0)];
    }

    pub fn update(&mut self, input: u16, prev_input: u16) {
        let Some(script_idx) = self.active_script else {
            return;
        };
        self.intro_timer = self.intro_timer.saturating_add(1);
        let Some(mf) = self.msg_file.clone() else {
            self.finish();
            return;
        };
        let Some(instrs) = mf.scripts.get(script_idx) else {
            self.finish();
            return;
        };

        if self.ignore_wait_counter > 0 {
            self.ignore_wait_counter -= 1;
        }

        let shoot_pressed =
            (input & button::TH_BUTTON_SHOOT) != 0 && (prev_input & button::TH_BUTTON_SHOOT) == 0;
        let skip_held = (input & button::TH_BUTTON_SKIP) != 0;
        let fast_skip = skip_held && self.dialogue_skippable;

        while self.pc < instrs.len() {
            let ins = &instrs[self.pc];
            if i32::from(ins.time) > self.timer {
                break;
            }
            match ins.opcode {
                0 => {
                    // MSG_DELETE (`Gui.cpp:842-844`)
                    self.finish();
                    return;
                }
                1 => {
                    // MSG_SHOW_PORTRAIT (`Gui.cpp:845-866`)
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
                    // MSG_DIALOGUE (`Gui.cpp:897-924`)
                    let line_idx = ins.arg_i16(2).clamp(0, 1) as usize;
                    if line_idx == 0 {
                        self.lines[1].clear();
                        self.line_dims[1] = (0, 0);
                        self.line_dirty[1] = true;
                    }
                    self.lines[line_idx] = ins.dialogue_text();
                    self.line_dirty[line_idx] = true;
                    self.frames_elapsed_during_pause = 0;
                }
                4 => {
                    // MSG_PAUSE (`Gui.cpp:925-939`)
                    let duration = ins.arg_i32(0).max(0);
                    let can_skip_with_skip = self.dialogue_skippable && skip_held;
                    let can_skip_with_shoot =
                        shoot_pressed && self.frames_elapsed_during_pause >= 12;
                    if !can_skip_with_skip && !can_skip_with_shoot {
                        if self.frames_elapsed_during_pause >= duration {
                            // Pause finished: fall through and advance.
                        } else {
                            self.frames_elapsed_during_pause += 1;
                            self.flush_dirty_lines();
                            return;
                        }
                    }
                    self.pc += 1;
                    continue;
                }
                5 => {
                    // MSG_SWITCH: arms portrait/text ANSM interrupts; the
                    // text renderer draws both lines directly.
                }
                6 => {
                    // MSG_APPEAR_ENEMY: let the ECL timeline continue for a
                    // frame while the dialogue remains on screen.
                    self.ignore_wait_counter += 1;
                }
                7 => {
                    // MSG_MUSIC (`Gui.cpp:956-978`): `PlayLoadedAudio(idx)` and,
                    // if that slot is unavailable, `PlayAudio(std::bgmPaths[idx])`.
                    self.stage_music_text = Some(ins.arg_i32(0));
                    let track_idx = ins.arg_i32(0).max(0) as usize;
                    if let Ok(mut snd) = global_sound().lock()
                        && !snd.play_loaded_audio(track_idx)
                            && let Some(path) = self.bgm_paths.get(track_idx) {
                                snd.play_audio(path);
                            }
                }
                8 => {
                    // MSG_TEXT_INTRODUCE (`Gui.cpp:978-989`): boss title and
                    // name lines rendered above the dialogue box.
                    let line_idx = ins.arg_i16(2).clamp(0, 1) as usize;
                    self.intro_lines[line_idx] = ins.dialogue_text();
                    self.intro_dirty[line_idx] = true;
                    self.intro_timer = 0;
                    self.frames_elapsed_during_pause = 0;
                }
                9 => {
                    // MSG_STAGERESULTS (`Gui.cpp:991-1015`): capture the
                    // clear stats and start the stage bonus sequence.
                    self.stage_results = true;
                }
                10 => {
                    // MSG_FREEZE: stop on this instruction without advancing
                    // the script timer (`Gui.cpp:1040-1041`).
                    self.flush_dirty_lines();
                    return;
                }
                11 => {
                    // MSG_NEXT_LEVEL (`Gui.cpp:1026-1076`)
                    self.next_level = true;
                    self.frames_elapsed_during_pause = 0;
                    self.flush_dirty_lines();
                    return;
                }
                12 => {
                    // MSG_FADEOUT_MUSIC
                    if let Ok(mut snd) = global_sound().lock() {
                        snd.fade_out_bgm(4.0);
                    }
                }
                13 => {
                    // MSG_ALLOW_SKIP (`Gui.cpp:1085-1086`)
                    self.dialogue_skippable = ins.args.first().copied().unwrap_or(0) != 0;
                }
                14 => {
                    // MSG_FADE_IN_EFFECT (`Gui.cpp:1021-1024`): Supervisor
                    // registers SCREEN_EFFECT_FADE_IN_FULLSCREEN(0x192, white).
                    self.fade_in_fullscreen = true;
                }
                _ => {}
            }
            self.pc += 1;
        }
        self.timer += if fast_skip { 4 } else { 1 };
        if self.pc >= instrs.len() {
            self.finish();
            return;
        }

        self.flush_dirty_lines();
    }

    fn flush_dirty_lines(&mut self) {
        for i in 0..2 {
            if self.line_dirty[i] {
                self.line_dirty[i] = false;
                if self.lines[i].is_empty() {
                    self.line_dims[i] = (0, 0);
                    continue;
                }
                let key = format!("__msg_line_{i}");
                if let Some((w, h, rgba)) =
                    rasterize_line_rgba(&self.lines[i], 15.0, 0xffff_ffff, 360)
                {
                    if let Ok(mut anm) = global_anm().lock() {
                        anm.upload_dynamic_rgba(&key, w, h, rgba);
                    }
                    self.line_dims[i] = (w, h);
                }
            }
            if self.intro_dirty[i] {
                self.intro_dirty[i] = false;
                if self.intro_lines[i].is_empty() {
                    self.intro_dims[i] = (0, 0);
                    continue;
                }
                let key = format!("__msg_intro_{i}");
                if let Some((w, h, rgba)) =
                    rasterize_line_centered_rgba(&self.intro_lines[i], 15.0, 0xffff_ffff, 256)
                {
                    if let Ok(mut anm) = global_anm().lock() {
                        anm.upload_dynamic_rgba(&key, w, h, rgba);
                    }
                    self.intro_dims[i] = (w, h);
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

        // Dialogue box (`GuiImpl::DrawDialogue`: x=48..400, y=384, height
        // grows from 0 to 48 over the first 60 frames).
        let bx = PLAYFIELD_X + 16.0;
        let by = PLAYFIELD_Y + PLAYFIELD_H - 80.0;
        let bw = PLAYFIELD_W - 32.0;
        let bh = if self.timer < 60 {
            self.timer.max(0) as f32 * 48.0 / 60.0
        } else {
            48.0
        };
        if bh > 0.0 {
            draw_solid_rect(bx, by, bw, bh, 0xcc08_0410, false);
            draw_solid_rect(bx, by, bw, 1.0, 0x99ff_99cc, false);
        }

        for i in 0..2 {
            let (tw, th) = self.line_dims[i];
            let lx = 68.0;
            let ly = 384.0 + i as f32 * 20.0;
            if tw > 0 && th > 0 {
                if let Some(ref anm) = anm_guard {
                    let _ = anm.draw_texture_rect(
                        &format!("__msg_line_{i}"),
                        0,
                        lx + 1.0,
                        ly + 1.0,
                        tw as f32,
                        th as f32,
                        0xcc00_0000,
                    );
                    let _ = anm.draw_texture_rect(
                        &format!("__msg_line_{i}"),
                        0,
                        lx,
                        ly,
                        tw as f32,
                        th as f32,
                        0xffff_ffff,
                    );
                }
            } else if !self.lines[i].is_empty() {
                if let Some(ref anm) = anm_guard {
                    draw_text_shadow_with_anm(
                        anm,
                        &self.lines[i],
                        72.0,
                        ly + 6.0,
                        1.2,
                        0xffff_ffff,
                    );
                } else {
                    draw_text_shadow(&self.lines[i], 72.0, ly + 6.0, 1.2, 0xffff_ffff);
                }
            }
        }

        // Boss title/name lines introduced by `MSG_TEXT_INTRODUCE`.
        if self.intro_timer < 420 {
            let alpha = if self.intro_timer < 360 {
                240u32
            } else {
                let t = (self.intro_timer - 360) as f32 / 60.0;
                ((1.0 - t.clamp(0.0, 1.0)) * 240.0) as u32
            };
            let color = (alpha << 24) | 0x00ff_f0f8;
            let shadow = (alpha * 3 / 4) << 24;
            for i in 0..2 {
                let (tw, th) = self.intro_dims[i];
                if tw == 0 || th == 0 || self.intro_lines[i].is_empty() {
                    continue;
                }
                if let Some(ref anm) = anm_guard {
                    let ix = 272.0 - tw as f32 * 0.5;
                    let iy = 352.0 + i as f32 * 16.0 - th as f32 * 0.5;
                    let _ = anm.draw_texture_rect(
                        &format!("__msg_intro_{i}"),
                        0,
                        ix + 1.0,
                        iy + 1.0,
                        tw as f32,
                        th as f32,
                        shadow,
                    );
                    let _ = anm.draw_texture_rect(
                        &format!("__msg_intro_{i}"),
                        0,
                        ix,
                        iy,
                        tw as f32,
                        th as f32,
                        color,
                    );
                }
            }
        }
        drop(anm_guard);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::msg_parser::MsgInstr;

    fn msg_instr(time: u16, opcode: u8, args: Vec<u8>) -> MsgInstr {
        MsgInstr { time, opcode, args }
    }

    fn dialogue_args(text_color: i16, line: i16, text: &str) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&text_color.to_le_bytes());
        v.extend_from_slice(&line.to_le_bytes());
        v.extend_from_slice(text.as_bytes());
        v.push(0);
        v
    }

    fn vm_with(script: Vec<MsgInstr>) -> DialogueVm {
        let mut vm = DialogueVm::load(1, ShotType::ReimuA);
        vm.msg_file = Some(MsgFile {
            scripts: vec![script],
        });
        vm.start(0);
        vm
    }

    #[test]
    fn msg_pause_uses_the_full_duration_and_can_be_skipped() {
        let script = vec![
            msg_instr(0, 4, 900i32.to_le_bytes().to_vec()),
            msg_instr(0, 11, vec![]),
        ];
        let mut vm = vm_with(script.clone());
        for _ in 0..360 {
            vm.update(0, 0);
        }
        assert!(!vm.next_level, "pause duration must not be clamped to 360");
        for _ in 360..900 {
            vm.update(0, 0);
        }
        assert!(!vm.next_level);
        vm.update(0, 0);
        assert!(vm.next_level, "MSG_NEXT_LEVEL runs after the full 900 frames");

        // A shoot edge before 12 frames is ignored; after 12 it skips.
        let mut vm = vm_with(script.clone());
        vm.update(0, 0);
        vm.update(button::TH_BUTTON_SHOOT, 0);
        assert!(!vm.next_level, "shoot cannot skip the first 12 pause frames");
        for _ in 0..10 {
            vm.update(0, 0);
        }
        vm.update(button::TH_BUTTON_SHOOT, 0);
        assert!(vm.next_level);

        // Holding skip bypasses a skippable pause immediately.
        let mut vm = vm_with(script);
        vm.update(button::TH_BUTTON_SKIP, 0);
        assert!(vm.next_level);
    }

    #[test]
    fn msg_intro_lines_appear_enemy_and_freeze_match_gui_cpp() {
        let script = vec![
            msg_instr(0, 8, dialogue_args(1, 0, "BOSS")),
            msg_instr(0, 6, vec![]),
            msg_instr(0, 10, vec![]),
            msg_instr(0, 11, vec![]),
        ];
        let mut vm = vm_with(script);
        vm.update(0, 0);
        assert_eq!(vm.intro_lines[0], "BOSS");
        assert_eq!(vm.intro_timer, 0);
        assert_eq!(vm.ignore_wait_counter, 1);
        assert!(!vm.msg_wait(), "MSG_APPEAR_ENEMY opens a MsgWait window");
        assert_eq!(vm.pc, 2, "MSG_FREEZE holds on the freeze instruction");
        assert_eq!(vm.timer, 0, "MSG_FREEZE skips the timer increment");
        assert!(!vm.next_level);

        vm.update(0, 0);
        assert_eq!(vm.ignore_wait_counter, 0);
        assert!(vm.msg_wait());
        assert_eq!(vm.pc, 2);
        assert_eq!(vm.timer, 0);
    }

    #[test]
    fn msg_next_level_sets_flag_without_advancing_timer() {
        let mut vm = vm_with(vec![msg_instr(0, 11, vec![])]);
        vm.update(0, 0);
        assert!(vm.next_level);
        assert!(vm.msg_wait());
        assert_eq!(vm.timer, 0);
    }
}
