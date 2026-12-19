//! Touhou 07 `.end` ending/staff-roll script parser and fade effect helper,
//! translated from `some100/th07/src/th07/Ending.cpp`.

use crate::compat::shift_jis::decode_shift_jis;

/// Fade mode matching `Ending.cpp::FadingEffect`.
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

/// Official ending script paths (`Ending.cpp`).
pub const BAD_ENDING_PATHS: [&str; 3] = ["end00b.end", "end10b.end", "end20b.end"];
pub const NORMAL_ENDING_PATHS: [&str; 6] = [
    "end00.end",
    "end01.end",
    "end10.end",
    "end11.end",
    "end20.end",
    "end21.end",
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
    /// Dialogue/epilogue text line decoded from Shift-JIS.
    Text(String),
    /// Unrecognized `@` directive preserved verbatim for debugging.
    Unknown { op: char, rest: String },
}

fn parse_ints(arg: &str) -> Vec<i32> {
    arg.split_whitespace()
        .filter_map(|tok| tok.parse::<i32>().ok())
        .collect()
}

/// Parses a Touhou 07 `.end` file (Shift-JIS text with `@` directives) into commands.
#[must_use]
pub fn parse_end_script(data: &[u8]) -> Vec<EndCommand> {
    let text = decode_shift_jis(data);
    let mut cmds = Vec::new();

    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(body) = line.strip_prefix('@') {
            let mut chars = body.chars();
            let Some(op) = chars.next() else {
                continue;
            };
            let rest = chars.as_str().trim();
            match op {
                'b' => cmds.push(EndCommand::LoadBackground(rest.to_owned())),
                'a' => {
                    let nums = parse_ints(rest);
                    if nums.len() >= 3 {
                        cmds.push(EndCommand::SpawnAnm {
                            vm: nums[0],
                            script: nums[1],
                            sprite: nums[2],
                        });
                    }
                }
                'V' => {
                    let nums = parse_ints(rest);
                    if nums.len() >= 2 {
                        cmds.push(EndCommand::ScrollSpeed {
                            distance: nums[0],
                            duration: nums[1],
                        });
                    }
                }
                'v' => {
                    if let Some(&y) = parse_ints(rest).first() {
                        cmds.push(EndCommand::SetBgY(y));
                    }
                }
                'F' => cmds.push(EndCommand::ChainFile(rest.to_owned())),
                'R' => cmds.push(EndCommand::ResetSprites),
                'm' => cmds.push(EndCommand::PlayMusic(rest.to_owned())),
                'M' => {
                    if let Some(&frames) = parse_ints(rest).first() {
                        cmds.push(EndCommand::FadeOutMusic(frames as f32));
                    }
                }
                's' => {
                    let nums = parse_ints(rest);
                    if nums.len() >= 2 {
                        cmds.push(EndCommand::SetTextDelays {
                            line2: nums[0],
                            top_line: nums[1],
                        });
                    }
                }
                'c' => {
                    if let Some(tok) = rest.split_whitespace().next() {
                        if let Ok(col) = tok.parse::<u32>() {
                            cmds.push(EndCommand::SetTextColor(col));
                        }
                    }
                }
                'r' => {
                    let nums = parse_ints(rest);
                    if nums.len() >= 2 {
                        cmds.push(EndCommand::WaitAndReset {
                            frames: nums[0],
                            min_wait: nums[1],
                        });
                    }
                }
                'w' => {
                    let nums = parse_ints(rest);
                    if nums.len() >= 2 {
                        cmds.push(EndCommand::Wait {
                            frames: nums[0],
                            min_wait: nums[1],
                        });
                    }
                }
                _ => cmds.push(EndCommand::Unknown {
                    op,
                    rest: rest.to_owned(),
                }),
            }
        } else if !line.is_empty() {
            cmds.push(EndCommand::Text(line.to_owned()));
        }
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
    fn fade_overlay_matches_ending_cpp_bounds() {
        assert_eq!(EndingFadeKind::OutBlack.overlay_color(0, 10), (Some(0xff00_0000), false));
        assert_eq!(EndingFadeKind::OutBlack.overlay_color(10, 10), (None, true));
        assert_eq!(EndingFadeKind::InWhite.overlay_color(0, 10), (Some(0x00ff_ffff), false));
        assert_eq!(EndingFadeKind::InWhite.overlay_color(10, 10), (Some(0xffff_ffff), false));
    }
}
