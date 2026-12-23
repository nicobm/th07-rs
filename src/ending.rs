//! `Cirno-Labs/th07/src/ending.cpp` / `ending.h`: `.end` ending/staff-roll
//! script parser, ending file tables and fade helpers.

use crate::ascii::draw_text_centered;
use crate::compat::shift_jis::decode_shift_jis;
use crate::core::button;
use crate::gamemanager::{GameState, ShotType};
use crate::sound::global_sound;
use crate::spriteengine::{draw_solid_rect, global_anm};

/// `Ending::Ending` default line delay (`ending.h`).
pub const DEFAULT_LINE_DELAY: i32 = 8;
/// `Ending::sprites[0x10]`; `OnUpdate`/`OnDraw` step the first 15.
pub const ENDING_SPRITES: usize = 0x10;
pub const ENDING_ACTIVE_SPRITES: usize = 0xf;

/// Fade mode matching `Ending::fadeType` values 1..=4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EndingFadeKind {
    #[default]
    None,
    OutBlack,
    InBlack,
    OutWhite,
    InWhite,
}

impl EndingFadeKind {
    /// Computes the ARGB fullscreen overlay color for `elapsed / duration`.
    /// Returns `None` once the fade completes cleanly (matching `fadeType = 0`).
    #[must_use]
    pub fn overlay_color(self, elapsed: i32, duration: i32) -> (Option<u32>, bool) {
        let dur = duration.max(1);
        match self {
            Self::None => (None, true),
            Self::OutBlack => {
                if elapsed >= dur {
                    (None, true)
                } else {
                    let a = (255 - elapsed.max(0) * 255 / dur).clamp(0, 255) as u32;
                    (Some(a << 24), false)
                }
            }
            Self::InBlack => {
                if elapsed >= dur {
                    (Some(0xff00_0000), false)
                } else {
                    let a = (elapsed.max(0) * 255 / dur).clamp(0, 255) as u32;
                    (Some(a << 24), false)
                }
            }
            Self::OutWhite => {
                if elapsed >= dur {
                    (None, true)
                } else {
                    let a = (255 - elapsed.max(0) * 255 / dur).clamp(0, 255) as u32;
                    (Some((a << 24) | 0x00ff_ffff), false)
                }
            }
            Self::InWhite => {
                if elapsed >= dur {
                    (Some(0xffff_ffff), false)
                } else {
                    let a = (elapsed.max(0) * 255 / dur).clamp(0, 255) as u32;
                    (Some((a << 24) | 0x00ff_ffff), false)
                }
            }
        }
    }
}

/// `g_EndingFiles` from `Ending::AddedCallback` (`ending.cpp`).
pub const NORMAL_ENDING_PATHS: [&str; 6] = [
    "data/end00.end",
    "data/end01.end",
    "data/end10.end",
    "data/end11.end",
    "data/end20.end",
    "data/end21.end",
];

/// `g_BadEndingFiles` from `Ending::AddedCallback` (`ending.cpp`).
pub const BAD_ENDING_PATHS: [&str; 3] = [
    "data/end00b.end",
    "data/end10b.end",
    "data/end20b.end",
];

/// A parsed command from a Touhou 07 `.end` script.
#[derive(Clone, Debug, PartialEq)]
pub enum EndCommand {
    /// `@b<filename>`: load background image surface (e.g. `end00.jpg`).
    LoadBackground(String),
    /// `@a <vm> <script> <sprite>`: start a staff/ending ANM VM.
    SpawnAnm { vm: i32, script: i32, sprite: i32 },
    /// `@V <distance> <duration>`: set vertical background scroll speed.
    ScrollSpeed { distance: i32, duration: i32 },
    /// `@v <y>`: jump background Y position.
    SetBgY(i32),
    /// `@F <filename>`: chain to another `.end` script (and reset sprites).
    ChainFile(String),
    /// `@R`: reset all ending ANM sprite VMs.
    ResetSprites,
    /// `@m<filename>`: load and play ending BGM.
    PlayMusic(String),
    /// `@M <frames>`: fade out BGM over `frames`.
    FadeOutMusic(f32),
    /// `@s <line2_delay> <top_line_delay>`: configure text timing delays.
    SetTextDelays { line2: i32, top_line: i32 },
    /// `@c <color>`: set ARGB/RGB dialogue text color.
    SetTextColor(u32),
    /// `@r <frames> <min_wait>`: wait and then reset sprite VMs via interrupt 2.
    WaitAndReset { frames: i32, min_wait: i32 },
    /// `@w <frames> <min_wait>`: pause script progression.
    Wait { frames: i32, min_wait: i32 },
    /// `@0`..`@3`: set fade mode and duration in frames.
    Fade { kind: EndingFadeKind, frames: i32 },
    /// `@z`: ending script explicitly terminates.
    End,
    /// Dialogue/epilogue text line decoded from Shift-JIS.
    Text(String),
    /// Unrecognized `@` directive preserved verbatim for debugging.
    Unknown { op: char, rest: String },
}

fn skip_param_separators(chars: &[char], i: &mut usize) {
    while *i < chars.len() && matches!(chars[*i], '\0' | ' ' | '\t') {
        *i += 1;
    }
}

fn read_i32(chars: &[char], i: &mut usize) -> Option<i32> {
    skip_param_separators(chars, i);
    if *i >= chars.len() {
        return None;
    }
    let mut sign = 1i64;
    if chars[*i] == '-' {
        sign = -1;
        *i += 1;
    } else if chars[*i] == '+' {
        *i += 1;
    }
    let start = *i;
    let mut value = 0i64;
    while *i < chars.len() && chars[*i].is_ascii_digit() {
        value = (value * 10 + i64::from(chars[*i] as u8 - b'0')).min(i64::from(i32::MAX));
        *i += 1;
    }
    if *i == start {
        return None;
    }
    Some((value * sign).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

fn read_path(chars: &[char], i: &mut usize) -> String {
    let start = *i;
    while *i < chars.len() && !matches!(chars[*i], '\0' | '\n' | '\r') {
        *i += 1;
    }
    chars[start..*i].iter().collect::<String>().trim().to_owned()
}

/// Parses a Touhou 07 `.end` file (Shift-JIS text with NUL-terminated `@`
/// directive parameters) into commands.
#[must_use]
pub fn parse_end_script(data: &[u8]) -> Vec<EndCommand> {
    let text = decode_shift_jis(data);
    let chars: Vec<char> = text.chars().collect();
    let mut cmds = Vec::new();
    let mut line_text = String::new();
    let mut i = 0usize;

    while i < chars.len() {
        let ch = chars[i];
        if ch == '@' {
            i += 1;
            if i >= chars.len() {
                break;
            }
            let op = chars[i];
            i += 1;
            match op {
                'b' => {
                    let path = read_path(&chars, &mut i);
                    if !path.is_empty() {
                        cmds.push(EndCommand::LoadBackground(path));
                    }
                }
                'a' => {
                    let vm = read_i32(&chars, &mut i);
                    let script = read_i32(&chars, &mut i);
                    let sprite = read_i32(&chars, &mut i);
                    if let (Some(vm), Some(script), Some(sprite)) = (vm, script, sprite) {
                        cmds.push(EndCommand::SpawnAnm { vm, script, sprite });
                    }
                }
                'V' => {
                    let distance = read_i32(&chars, &mut i);
                    let duration = read_i32(&chars, &mut i);
                    if let (Some(distance), Some(duration)) = (distance, duration) {
                        cmds.push(EndCommand::ScrollSpeed { distance, duration });
                    }
                }
                'v' => {
                    if let Some(y) = read_i32(&chars, &mut i) {
                        cmds.push(EndCommand::SetBgY(y));
                    }
                }
                'F' => {
                    cmds.push(EndCommand::ChainFile(read_path(&chars, &mut i)));
                    // C++ case 'F' falls through into case 'R', resetting
                    // every ending sprite's scriptIndex.
                    cmds.push(EndCommand::ResetSprites);
                }
                'R' => cmds.push(EndCommand::ResetSprites),
                'm' => cmds.push(EndCommand::PlayMusic(read_path(&chars, &mut i))),
                'M' => {
                    if let Some(seconds) = read_i32(&chars, &mut i) {
                        cmds.push(EndCommand::FadeOutMusic(seconds as f32));
                    }
                }
                's' => {
                    let line2 = read_i32(&chars, &mut i);
                    let top = read_i32(&chars, &mut i);
                    if let (Some(line2), Some(top)) = (line2, top) {
                        cmds.push(EndCommand::SetTextDelays {
                            line2,
                            top_line: top,
                        });
                    }
                }
                'c' => {
                    if let Some(col) = read_i32(&chars, &mut i) {
                        cmds.push(EndCommand::SetTextColor(col as u32));
                    }
                }
                'r' => {
                    let frames = read_i32(&chars, &mut i);
                    let min_wait = read_i32(&chars, &mut i);
                    if let (Some(frames), Some(min_wait)) = (frames, min_wait) {
                        cmds.push(EndCommand::WaitAndReset { frames, min_wait });
                    }
                }
                'w' => {
                    let frames = read_i32(&chars, &mut i);
                    let min_wait = read_i32(&chars, &mut i);
                    if let (Some(frames), Some(min_wait)) = (frames, min_wait) {
                        cmds.push(EndCommand::Wait { frames, min_wait });
                    }
                }
                '0'..='3' => {
                    if let Some(frames) = read_i32(&chars, &mut i) {
                        let kind = match op {
                            '0' => EndingFadeKind::OutBlack,
                            '1' => EndingFadeKind::InBlack,
                            '2' => EndingFadeKind::OutWhite,
                            _ => EndingFadeKind::InWhite,
                        };
                        cmds.push(EndCommand::Fade { kind, frames });
                    }
                }
                'z' => cmds.push(EndCommand::End),
                _ => cmds.push(EndCommand::Unknown {
                    op,
                    rest: read_path(&chars, &mut i),
                }),
            }
            while i < chars.len() && chars[i] != '\n' && chars[i] != '\r' {
                i += 1;
            }
            while i < chars.len() && (chars[i] == '\n' || chars[i] == '\r') {
                i += 1;
            }
        } else if matches!(ch, '\0' | '\n' | '\r') {
            if !line_text.is_empty() {
                cmds.push(EndCommand::Text(std::mem::take(&mut line_text)));
            }
            while i < chars.len() && matches!(chars[i], '\0' | '\n' | '\r') {
                i += 1;
            }
        } else {
            line_text.push(ch);
            i += 1;
        }
    }
    if !line_text.is_empty() {
        cmds.push(EndCommand::Text(line_text));
    }
    cmds
}


pub struct EndingScreen {
    pub frame: i32,
    pub phase: u8, // 0 = epilogue (.end script), 1 = staff roll
    pub finished: bool,
    /// Set when the shot's ending was already seen; holding skip runs the
    /// script up to five times per frame.
    pub can_skip: bool,
    commands: Vec<EndCommand>,
    pc: usize,
    wait_timer: i32,
    wait_min_frames: i32,
    line_timer: i32,
    line_min_frames: i32,
    line_delay: i32,
    line_delay_fast: i32,
    line: i32,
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
            can_skip: false,
            commands: Vec::new(),
            pc: 0,
            wait_timer: 0,
            wait_min_frames: 0,
            line_timer: 0,
            line_min_frames: 0,
            line_delay: DEFAULT_LINE_DELAY,
            line_delay_fast: 0,
            line: 0,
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
        self.can_skip = false;
        self.wait_timer = 0;
        self.wait_min_frames = 0;
        self.line_timer = 0;
        self.line_min_frames = 0;
        self.line_delay = DEFAULT_LINE_DELAY;
        self.line_delay_fast = 0;
        self.line = 0;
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
            crate::gdisurface::rasterize_line_rgba(text, 15.0, self.text_color, 560)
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
                        snd.preload_bgm(0, &name);
                        let _ = snd.play_preloaded_bgm(0);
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
                    self.text_color = col;
                }
                EndCommand::Fade { kind, frames } => {
                    self.fade_kind = kind;
                    self.fade_elapsed = 0;
                    self.fade_duration = frames;
                }
                EndCommand::End => {
                    self.finished = true;
                    return;
                }
                EndCommand::Wait { frames, min_wait } => {
                    // `@w`: sets lineTimer/lineMinFrames and yields to done.
                    self.line_timer = frames;
                    self.line_min_frames = min_wait;
                    return;
                }
                EndCommand::WaitAndReset { frames, min_wait } => {
                    // `@r`: sets waitTimer/waitMinFrames and yields.
                    self.wait_timer = frames;
                    self.wait_min_frames = min_wait;
                    self.clear_lines_after_wait = true;
                    return;
                }
                EndCommand::ResetSprites => {
                    self.line = 0;
                    self.lines.clear();
                    self.line_dims.clear();
                }
                EndCommand::SetTextDelays { line2, top_line } => {
                    // `@s`: lineDelay = ReadInt(); lineDelayFast = ReadInt().
                    self.line_delay = line2;
                    self.line_delay_fast = top_line;
                }
                EndCommand::Text(line) => {
                    if self.lines.len() >= 3 {
                        self.lines.clear();
                        self.line_dims.clear();
                    }
                    let slot = self.lines.len();
                    self.lines.push(line.clone());
                    self.upload_line(slot, &line);
                    self.line += 1;
                    let delay = if self.line_delay_fast != 0 {
                        self.line_delay_fast
                    } else {
                        self.line_delay
                    };
                    self.line_timer = delay;
                    self.line_min_frames = delay;
                    return;
                }
                EndCommand::ChainFile(_) => {
                    self.enter_staff_roll();
                    return;
                }
                EndCommand::SpawnAnm { .. } | EndCommand::Unknown { .. } => {}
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
        let skip_held = self.can_skip && (input & button::TH_BUTTON_SKIP) != 0;

        if cancel {
            self.finished = true;
            return;
        }
        if self.phase == 0 {
            // `Ending::RunScript`: waitTimer has priority over lineTimer.
            if self.wait_timer > 0 {
                self.wait_timer -= 1;
                if self.wait_min_frames != 0 {
                    self.wait_min_frames -= 1;
                } else if advance || skip_held {
                    self.wait_timer = 0;
                }
                if self.wait_timer > 0 {
                    self.finish_script_frame();
                    return;
                }
                if self.clear_lines_after_wait {
                    self.lines.clear();
                    self.line_dims.clear();
                    self.clear_lines_after_wait = false;
                }
                self.line = 0;
            }
            if self.line_timer > 0 {
                self.line_timer -= 1;
                if self.line_min_frames != 0 {
                    self.line_min_frames -= 1;
                } else if advance || skip_held {
                    self.line_timer = 0;
                }
                self.finish_script_frame();
                return;
            }
            if self.commands.is_empty() {
                if advance || self.frame > 300 {
                    self.enter_staff_roll();
                }
                self.finish_script_frame();
                return;
            }
            // `OnUpdate` repeats RunScript up to 5 times while skipping.
            let mut iterations = 0;
            loop {
                self.step_script();
                iterations += 1;
                if !(skip_held && iterations < 5) {
                    break;
                }
                if self.phase != 0 || self.wait_timer > 0 || self.line_timer > 0 {
                    break;
                }
            }
            self.finish_script_frame();
        } else if self.phase == 1 && (advance || self.frame > 720) {
            self.finished = true;
        }
    }

    fn finish_script_frame(&mut self) {
        // `done:` in `Ending::RunScript`: tick timer and scroll the background.
        self.bg_y -= self.bg_scroll_speed;
        if self.bg_y <= 0.0 {
            self.bg_y = 0.0;
            self.bg_scroll_speed = 0.0;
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
            if let Ok(anm) = global_anm().lock()
                && anm.get_entry_sprite("staff01.anm", 0, 0).is_some()
            {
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
        }

        if let (Some(col), _done) = self
            .fade_kind
            .overlay_color(self.fade_elapsed, self.fade_duration)
        {
            draw_solid_rect(0.0, 0.0, 640.0, 480.0, col, false);
        }
    }
}

/// `Ending::AddedCallback` script selection (`ending.cpp`): a continued run
/// uses `g_BadEndingFiles[character]`, otherwise `g_EndingFiles[shotIndex]`.
#[must_use]
pub fn ending_script_path(shot_index: u8, character: u8, continues_used: u8) -> &'static str {
    if continues_used != 0 {
        BAD_ENDING_PATHS.get(character as usize).copied().unwrap_or(BAD_ENDING_PATHS[0])
    } else {
        NORMAL_ENDING_PATHS
            .get(shot_index as usize)
            .copied()
            .unwrap_or(NORMAL_ENDING_PATHS[0])
    }
}

/// `Ending::AddedCallback` clear-flag update: marks the stage cleared and
/// returns `canSkip` (1 when it was already cleared before, 0 otherwise).
pub fn update_ending_clear_flags(
    cleared_no_continue: &mut [[u8; 6]; 6],
    cleared: &mut [[u8; 6]; 6],
    shot_index: usize,
    difficulty: usize,
    continues_used: u8,
) -> i32 {
    let mut can_skip = 0;
    let shot = shot_index.min(5);
    let diff = difficulty.min(5);
    if continues_used == 0 {
        if cleared_no_continue[shot][diff] == b'c' {
            can_skip = 1;
        }
        cleared_no_continue[shot][diff] = b'c';
    } else if cleared[shot][diff] == b'c' {
        can_skip = 1;
    }
    cleared[shot][diff] = b'c';
    can_skip
}

/// `Ending::ReadInt` (`ending.cpp`): parses the integer at `cursor` like
/// `atoi`, advances to the NUL terminator, then past consecutive NULs.
pub fn read_ending_int(data: &[u8], cursor: &mut usize) -> i32 {
    let mut i = *cursor;
    while i < data.len() && data[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut sign = 1i64;
    if i < data.len() && (data[i] == b'-' || data[i] == b'+') {
        if data[i] == b'-' {
            sign = -1;
        }
        i += 1;
    }
    let mut value = 0i64;
    while i < data.len() && data[i].is_ascii_digit() {
        value = (value * 10 + i64::from(data[i] - b'0')).min(i64::from(i32::MAX));
        i += 1;
    }
    while i < data.len() && data[i] != 0 {
        i += 1;
    }
    while i < data.len() && data[i] == 0 {
        i += 1;
    }
    *cursor = i;
    (value * sign).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

#[cfg(test)]
mod tests {
    use super::{parse_end_script, EndCommand, EndingFadeKind};


    #[test]
    fn parses_core_end_script_directives_and_text() {
        let raw = b"@bend00.jpg\n@mth07_19.wav\n@a 0 1 2\n@w 60 10\nSpring arrived.\n@r 30 5\n@R\n";
        let cmds = parse_end_script(raw);
        assert_eq!(
            cmds,
            vec![
                EndCommand::LoadBackground("end00.jpg".to_owned()),
                EndCommand::PlayMusic("th07_19.wav".to_owned()),
                EndCommand::SpawnAnm {
                    vm: 0,
                    script: 1,
                    sprite: 2,
                },
                EndCommand::Wait {
                    frames: 60,
                    min_wait: 10,
                },
                EndCommand::Text("Spring arrived.".to_owned()),
                EndCommand::WaitAndReset {
                    frames: 30,
                    min_wait: 5,
                },
                EndCommand::ResetSprites,
            ]
        );
    }

    #[test]
    fn parses_nul_terminated_directives_paths_and_fades() {
        let raw = b"@mdata/a.mid\0\n@s70\x0012\0\n@bdata/end/end00.jpg\0\n@230000\0\n@w120\x00120\0\nHello\0\n@r1200\x004\0\n@z\n";
        let cmds = parse_end_script(raw);
        assert_eq!(
            cmds,
            vec![
                EndCommand::PlayMusic("data/a.mid".to_owned()),
                EndCommand::SetTextDelays {
                    line2: 70,
                    top_line: 12,
                },
                EndCommand::LoadBackground("data/end/end00.jpg".to_owned()),
                EndCommand::Fade {
                    kind: EndingFadeKind::OutWhite,
                    frames: 30000,
                },
                EndCommand::Wait {
                    frames: 120,
                    min_wait: 120,
                },
                EndCommand::Text("Hello".to_owned()),
                EndCommand::WaitAndReset {
                    frames: 1200,
                    min_wait: 4,
                },
                EndCommand::End,
            ]
        );
    }

    #[test]
    fn fade_overlay_matches_ending_cpp_bounds() {
        assert_eq!(EndingFadeKind::OutBlack.overlay_color(0, 10), (Some(0xff00_0000), false));
        assert_eq!(EndingFadeKind::OutBlack.overlay_color(10, 10), (None, true));
        assert_eq!(EndingFadeKind::InWhite.overlay_color(0, 10), (Some(0x00ff_ffff), false));
        assert_eq!(EndingFadeKind::InWhite.overlay_color(10, 10), (Some(0xffff_ffff), false));
    }

    #[test]
    fn ending_added_callback_selection_clear_flags_and_read_int() {
        assert_eq!(
            super::ending_script_path(3, 1, 0),
            "data/end11.end"
        );
        assert_eq!(
            super::ending_script_path(3, 1, 2),
            "data/end10b.end"
        );
        let mut no_continue = [[0u8; 6]; 6];
        let mut cleared = [[0u8; 6]; 6];
        assert_eq!(
            super::update_ending_clear_flags(&mut no_continue, &mut cleared, 2, 1, 0),
            0
        );
        assert_eq!(no_continue[2][1], b'c');
        assert_eq!(cleared[2][1], b'c');
        assert_eq!(
            super::update_ending_clear_flags(&mut no_continue, &mut cleared, 2, 1, 0),
            1
        );
        assert_eq!(
            super::update_ending_clear_flags(&mut no_continue, &mut cleared, 2, 2, 1),
            0
        );
        assert_eq!(
            super::update_ending_clear_flags(&mut no_continue, &mut cleared, 2, 2, 1),
            1
        );

        let data = b"  -123\0\0abc";
        let mut cursor = 0;
        assert_eq!(super::read_ending_int(data, &mut cursor), -123);
        assert_eq!(cursor, 8);
    }

    #[test]
    fn ending_screen_directives_follow_run_script_timers() {
        let mut screen = super::EndingScreen::new();
        screen.commands = vec![
            EndCommand::SetTextDelays {
                line2: 5,
                top_line: 3,
            },
            EndCommand::SetTextColor(0xff11_2233),
            EndCommand::Wait {
                frames: 4,
                min_wait: 2,
            },
        ];
        screen.update(0, 0);
        assert_eq!(screen.line_delay, 5);
        assert_eq!(screen.line_delay_fast, 3);
        assert_eq!(screen.text_color, 0xff11_2233);
        assert_eq!(screen.line_timer, 4);
        assert_eq!(screen.line_min_frames, 2);

        // lineMinFrames counts down before an advance press may skip.
        screen.update(0, 0);
        assert_eq!(screen.line_timer, 3);
        assert_eq!(screen.line_min_frames, 1);
        screen.update(0, 0);
        assert_eq!(screen.line_timer, 2);
        assert_eq!(screen.line_min_frames, 0);
        screen.update(crate::core::button::TH_BUTTON_SHOOT, 0);
        assert_eq!(screen.line_timer, 0);
        screen.update(0, 0);
        assert_eq!(screen.phase, 1, "script with no more commands starts staff roll");
    }
}
