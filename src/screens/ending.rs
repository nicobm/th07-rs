//! Touhou 07 Ending & Staff Roll screen (`Ending.cpp`), driving official
//! `.end` scripts (`end00.end` / `end10.end` / `end20.end`) with Shift-JIS
//! Japanese dialogue, `end*.jpg` / `staff00.jpg` backgrounds, `staff01.anm`
//! scrolling credits, and `th07_19.wav` / `th07_20.wav` BGM.

use crate::anm::{draw_solid_rect, global_anm};
use crate::core::button;
use crate::game::{GameState, ShotType};
use crate::screens::end_script::{
    parse_end_script, EndCommand, EndingFadeKind, NORMAL_ENDING_PATHS,
};
use crate::sound::global_sound;
use crate::ui::ascii_manager::draw_text_centered;

const STAFF_CREDITS: &[&str] = &[
    "TOUHOU YOUYOUMU",
    "~ PERFECT CHERRY BLOSSOM ~",
    "",
    "ORIGINAL GAME & MUSIC",
    "TEAM SHANGHAI ALICE (ZUN)",
    "",
    "MATCHING DECOMPILATIONS",
    "SOME100/TH07 & CIRNO-LABS/TH07",
    "",
    "100% PURE-RUST PORT",
    "TH07-RS (WAYLAND / VULKAN / OXISOUND)",
    "",
    "THANK YOU FOR PLAYING!",
    "SPRING HAS FINALLY ARRIVED IN GENSOKYO.",
];

pub struct EndingScreen {
    pub frame: i32,
    pub phase: u8, // 0 = epilogue (.end script), 1 = staff roll
    pub finished: bool,
    commands: Vec<EndCommand>,
    pc: usize,
    wait_timer: i32,
    bg_name: String,
    bg_y: f32,
    bg_scroll_speed: f32,
    text_color: u32,
    lines: Vec<String>,
    line_dims: Vec<(u32, u32)>,
    clear_lines_after_wait: bool,
    fade_kind: EndingFadeKind,
    fade_elapsed: i32,
    fade_duration: i32,
}

impl Default for EndingScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl EndingScreen {
    #[must_use]
    pub fn new() -> Self {
        Self {
            frame: 0,
            phase: 0,
            finished: false,
            commands: Vec::new(),
            pc: 0,
            wait_timer: 0,
            bg_name: "end00.jpg".to_owned(),
            bg_y: 0.0,
            bg_scroll_speed: 0.0,
            text_color: 0xffff_ffff,
            lines: Vec::new(),
            line_dims: Vec::new(),
            clear_lines_after_wait: false,
            fade_kind: EndingFadeKind::OutBlack,
            fade_elapsed: 0,
            fade_duration: 30,
        }
    }

    pub fn enter(&mut self) {
        self.enter_for_shot(ShotType::ReimuA);
    }

    /// Starts the ending sequence using the official `.end` script for `shot_type`.
    pub fn enter_for_shot(&mut self, shot_type: ShotType) {
        self.frame = 0;
        self.phase = 0;
        self.finished = false;
        self.pc = 0;
        self.wait_timer = 0;
        self.bg_y = 0.0;
        self.bg_scroll_speed = 0.0;
        self.text_color = 0xffff_ffff;
        self.lines.clear();
        self.line_dims.clear();
        self.clear_lines_after_wait = false;
        self.fade_kind = EndingFadeKind::OutBlack;
        self.fade_elapsed = 0;
        self.fade_duration = 30;

        let script_idx = match shot_type {
            ShotType::ReimuA => 0,
            ShotType::ReimuB => 1,
            ShotType::MarisaA => 2,
            ShotType::MarisaB => 3,
            ShotType::SakuyaA => 4,
            ShotType::SakuyaB => 5,
        };
        let end_path = NORMAL_ENDING_PATHS[script_idx];
        self.commands = crate::assets::read_game_file(end_path)
            .ok()
            .map(|b| parse_end_script(&b))
            .unwrap_or_default();
        self.bg_name = format!("end{:02}.jpg", script_idx / 2 * 10 + script_idx % 2);

        if let Ok(mut anm) = global_anm().lock() {
            let _ = anm.load_image(&self.bg_name);
            let _ = anm.load_image("staff00.jpg");
            let _ = anm.load_anm("staff01.anm");
        }
        if let Ok(mut snd) = global_sound().lock() {
            snd.play_bgm_by_name("th07_19.wav");
        }
        if !self.commands.is_empty() {
            self.step_script();
        }
    }

    fn upload_line(&mut self, slot: usize, text: &str) {
        if let Some((w, h, rgba)) =
            crate::ui::text_helper::rasterize_line_rgba(text, 15.0, self.text_color, 560)
        {
            if let Ok(mut anm) = global_anm().lock() {
                anm.upload_dynamic_rgba(&format!("__end_line_{slot}"), w, h, rgba);
            }
            if slot < self.line_dims.len() {
                self.line_dims[slot] = (w, h);
            } else {
                self.line_dims.push((w, h));
            }
        }
    }

    fn step_script(&mut self) {
        while self.pc < self.commands.len() {
            let cmd = self.commands[self.pc].clone();
            self.pc += 1;
            match cmd {
                EndCommand::LoadBackground(name) => {
                    if !name.is_empty() {
                        if let Ok(mut anm) = global_anm().lock() {
                            let _ = anm.load_image(&name);
                        }
                        self.bg_name = name;
                    }
                }
                EndCommand::PlayMusic(name) => {
                    // `Ending.cpp:299-302`: `LoadAudio(0, path)` then
                    // `PlayLoadedAudio(0)`.
                    if let Ok(mut snd) = global_sound().lock() {
                        snd.load_audio(0, &name);
                        snd.play_loaded_audio(0);
                    }
                }
                EndCommand::FadeOutMusic(seconds) => {
                    // `Ending.cpp:303-306`: `FadeOutMusic(musicFadeFrames)`;
                    // `CStreamingSound::FadeOut` treats the value as seconds.
                    if let Ok(mut snd) = global_sound().lock() {
                        snd.fade_out_bgm(seconds);
                    }
                }
                EndCommand::SetBgY(y) => self.bg_y = y as f32,
                EndCommand::ScrollSpeed { distance, duration } => {
                    self.bg_scroll_speed = if duration > 0 {
                        distance as f32 / duration as f32
                    } else {
                        0.0
                    };
                }
                EndCommand::SetTextColor(col) => {
                    self.text_color = 0xff00_0000 | (col & 0x00ff_ffff);
                }
                EndCommand::Fade { kind, frames } => {
                    self.fade_kind = kind;
                    self.fade_elapsed = 0;
                    self.fade_duration = frames.max(1);
                }
                EndCommand::End => {
                    self.finished = true;
                    return;
                }
                EndCommand::Wait { frames, .. } => {
                    self.wait_timer = frames.max(30);
                    self.clear_lines_after_wait = false;
                    return;
                }
                EndCommand::WaitAndReset { frames, .. } => {
                    self.wait_timer = frames.max(30);
                    self.clear_lines_after_wait = true;
                    return;
                }
                EndCommand::ResetSprites => {
                    self.lines.clear();
                    self.line_dims.clear();
                }
                EndCommand::Text(line) => {
                    if self.lines.len() >= 3 {
                        self.lines.clear();
                        self.line_dims.clear();
                    }
                    let slot = self.lines.len();
                    self.lines.push(line.clone());
                    self.upload_line(slot, &line);
                }
                EndCommand::ChainFile(_) => {
                    self.enter_staff_roll();
                    return;
                }
                EndCommand::SpawnAnm { .. }
                | EndCommand::SetTextDelays { .. }
                | EndCommand::Unknown { .. } => {}
            }
        }
        self.enter_staff_roll();
    }

    /// Starts the staff roll phase directly (harness/lifecycle entry point).
    pub fn enter_staff_roll(&mut self) {
        self.phase = 1;
        self.frame = 0;
        self.lines.clear();
        self.line_dims.clear();
        self.fade_kind = EndingFadeKind::OutBlack;
        self.fade_elapsed = 0;
        self.fade_duration = 30;
        if let Ok(mut snd) = global_sound().lock() {
            snd.play_bgm_by_name("th07_20.wav");
        }
    }

    pub fn update(&mut self, input: u16, prev_input: u16) {
        self.frame += 1;
        self.fade_elapsed += 1;
        let pressed = |b: u16| (input & b) != 0 && (prev_input & b) == 0;
        let advance = pressed(button::TH_BUTTON_SHOOT) || pressed(button::TH_BUTTON_ENTER);
        let cancel = pressed(button::TH_BUTTON_MENU);

        if cancel {
            self.finished = true;
            return;
        }
        if self.phase == 0 {
            self.bg_y += self.bg_scroll_speed;
            if self.commands.is_empty() {
                if advance || self.frame > 300 {
                    self.enter_staff_roll();
                }
            } else if advance {
                self.wait_timer = 0;
                if self.clear_lines_after_wait {
                    self.lines.clear();
                    self.line_dims.clear();
                    self.clear_lines_after_wait = false;
                }
                self.step_script();
            } else if self.wait_timer > 0 {
                self.wait_timer -= 1;
                if self.wait_timer == 0 {
                    if self.clear_lines_after_wait {
                        self.lines.clear();
                        self.line_dims.clear();
                        self.clear_lines_after_wait = false;
                    }
                    self.step_script();
                }
            }
        } else if self.phase == 1 && (advance || self.frame > 720) {
            self.finished = true;
        }
    }

    pub fn draw(&self, game: &GameState) {
        draw_solid_rect(0.0, 0.0, 640.0, 480.0, 0xff1a_0d26, false);
        let bg = if self.phase == 0 {
            self.bg_name.as_str()
        } else {
            "staff00.jpg"
        };
        let drew_bg = global_anm()
            .lock()
            .ok()
            .is_some_and(|anm| anm.draw_full_texture(bg, 0, 0xffff_ffff));
        if drew_bg {
            draw_solid_rect(0.0, 0.0, 640.0, 480.0, 0x6612_081a, false);
        }
        // Drifting cherry blossom petals
        for i in 0..36 {
            let fi = i as f32;
            let x = (fi * 37.0 + self.frame as f32 * 0.8) % 640.0;
            let y = (fi * 29.0 + self.frame as f32 * 1.1) % 480.0;
            draw_solid_rect(x, y, 4.0, 4.0, 0xaaff_bbee, true);
        }

        if self.phase == 0 {
            if !self.lines.is_empty() {
                draw_solid_rect(28.0, 358.0, 584.0, 102.0, 0xbb12_081e, false);
                draw_solid_rect(28.0, 358.0, 584.0, 2.0, 0xffff_99cc, false);
                if let Ok(anm) = global_anm().lock() {
                    for (i, &(w, h)) in self.line_dims.iter().enumerate() {
                        if w > 0 && h > 0 {
                            let _ = anm.draw_texture_rect(
                                &format!("__end_line_{i}"),
                                0,
                                40.0,
                                370.0 + i as f32 * 28.0,
                                w as f32,
                                h as f32,
                                0xffff_ffff,
                            );
                        }
                    }
                }
            } else {
                draw_text_centered("ALL CLEAR!", 320.0, 120.0, 3.0, 0xffff_ccff);
                draw_text_centered(
                    &format!("CHARACTER: {}", game.shot_type.label()),
                    320.0,
                    190.0,
                    1.6,
                    0xffff_eeff,
                );
                draw_text_centered(
                    &format!("DIFFICULTY: {}", game.difficulty.name()),
                    320.0,
                    224.0,
                    1.6,
                    0xffaa_eeff,
                );
                draw_text_centered(
                    &format!("FINAL SCORE: {:09}", game.score / 10),
                    320.0,
                    258.0,
                    1.8,
                    0xffff_ee77,
                );
                draw_text_centered(
                    "PRESS J / ENTER FOR STAFF ROLL",
                    320.0,
                    380.0,
                    1.3,
                    0xffdd_ccee,
                );
            }
        } else {
            let scroll_y = 460.0 - self.frame as f32 * 0.75;
            let has_staff_anm = global_anm()
                .lock()
                .ok()
                .is_some_and(|anm| anm.get_entry_sprite("staff01.anm", 0, 0).is_some());
            if has_staff_anm {
                if let Ok(anm) = global_anm().lock() {
                    let mut y = scroll_y;
                    for sp_id in 0..15i32 {
                        let h = if sp_id == 7 { 48.0 } else { 32.0 };
                        if y > -h && y < 480.0 + h {
                            let _ = anm.draw_entry_sprite(
                                "staff01.anm",
                                0,
                                sp_id,
                                320.0,
                                y,
                                1.0,
                                1.0,
                                0.0,
                                0xffff_ffff,
                                false,
                            );
                        }
                        y += h + 12.0;
                    }
                }
            } else {
                for (i, line) in STAFF_CREDITS.iter().enumerate() {
                    let y = scroll_y + i as f32 * 30.0;
                    if y > -20.0 && y < 500.0 {
                        let col = if i < 2 || i == STAFF_CREDITS.len() - 2 {
                            0xffff_ccff
                        } else {
                            0xffee_ddff
                        };
                        draw_text_centered(line, 320.0, y, 1.5, col);
                    }
                }
            }
        }

        if let (Some(col), _done) = self
            .fade_kind
            .overlay_color(self.fade_elapsed, self.fade_duration)
        {
            draw_solid_rect(0.0, 0.0, 640.0, 480.0, col, false);
        }
    }
}
