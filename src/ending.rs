//! `Cirno-Labs/th07/src/ending.cpp` / `ending.h`: `.end` ending/staff-roll
//! script parser, ending file tables and fade helpers.

use crate::compat::shift_jis::decode_shift_jis;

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
}
