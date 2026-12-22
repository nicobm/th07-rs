//! `Cirno-Labs/th07/src/musicscreen.cpp` music room tune list, parser and
//! state machine. The existing UI keeps its renderer/texture integration and
//! uses this module as the source of truth for the data and update rules.

use crate::compat::shift_jis::decode_shift_jis;

/// `MusicScreen::titles[0x1f]` (`musicscreen.h`).
pub const TITLE_SPRITE_COUNT: usize = 0x1f;
/// `MusicScreen::comment[8]` (`musicscreen.h`).
pub const COMMENT_SPRITE_COUNT: usize = 8;
/// `MusicScreen::AddedCallback`: `new MusicTune[0x20]`.
pub const MAX_MUSIC_TUNES: usize = 0x20;
/// `MusicScreen::OnDraw`: shows ten list rows.
pub const VISIBLE_TUNE_ROWS: i32 = 10;
/// Legacy parser/UI constant name.
pub const MAX_COMMENT_LINES: usize = COMMENT_SPRITE_COUNT;

/// `struct MusicTune` fields (`musicscreen.h`): MIDI path, title and eight
/// comment rows. Bytes are kept as-is (Shift-JIS) to match the C++ copies.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MusicTune {
    pub path: Vec<u8>,
    pub title: Vec<u8>,
    pub comment: [Vec<u8>; COMMENT_SPRITE_COUNT],
}

/// Decoded compatibility view used by the existing UI / tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackComment {
    /// Relative BGM path (e.g. `th07_01.wav`).
    pub path: String,
    /// Track title.
    pub title: String,
    /// Comment rows, including the empty row after the title that the C++
    /// parser intentionally keeps.
    pub lines: Vec<String>,
}

/// Parses `data/musiccmt.txt` exactly like `MusicScreen::AddedCallback`
/// (`musicscreen.cpp`). Each tune starts at `@`, then a path line, title line
/// and up to eight comment rows. The C++ source has an impossible
/// `while (*rp == '\n' && *rp == '\r')` after the title, so the first comment
/// row is always empty and the first real comment lands in row 1; that quirk
/// is preserved here.
#[must_use]
pub fn parse_music_cmt(data: &[u8]) -> Vec<MusicTune> {
    let mut tunes: Vec<MusicTune> = Vec::new();
    let len = data.len();
    let mut rp = 0usize;

    while rp < len {
        if data[rp] != b'@' {
            rp += 1;
            continue;
        }
        rp += 1;
        if tunes.len() >= MAX_MUSIC_TUNES {
            break;
        }

        let mut tune = MusicTune::default();

        // Path line.
        while rp < len && data[rp] != b'\n' && data[rp] != b'\r' {
            tune.path.push(data[rp]);
            rp += 1;
            if rp >= len {
                tunes.push(tune);
                return tunes;
            }
        }
        while rp < len && (data[rp] == b'\n' || data[rp] == b'\r') {
            rp += 1;
            if rp >= len {
                tunes.push(tune);
                return tunes;
            }
        }

        // Title line.
        while rp < len && data[rp] != b'\n' && data[rp] != b'\r' {
            tune.title.push(data[rp]);
            rp += 1;
            if rp >= len {
                tunes.push(tune);
                return tunes;
            }
        }

        // The original has:
        //   while (*rp == '\n' && *rp == '\r') { ... }
        // which can never be true, so the newline stays and stamps row 0 empty.

        for row in 0..COMMENT_SPRITE_COUNT {
            if rp >= len {
                tunes.push(tune);
                return tunes;
            }
            if data[rp] == b'@' {
                break;
            }
            let mut line = Vec::new();
            while rp < len && data[rp] != b'\n' && data[rp] != b'\r' {
                line.push(data[rp]);
                rp += 1;
                if rp >= len {
                    tune.comment[row] = line;
                    tunes.push(tune);
                    return tunes;
                }
            }
            tune.comment[row] = line;
            while rp < len && (data[rp] == b'\n' || data[rp] == b'\r') {
                rp += 1;
                if rp >= len {
                    tunes.push(tune);
                    return tunes;
                }
            }
        }
        tunes.push(tune);
    }
    tunes
}

/// Compatibility wrapper for the existing UI: decodes the raw Shift-JIS
/// fields into strings while preserving the exact comment row layout.
#[must_use]
pub fn parse_music_comments(data: &[u8]) -> Vec<TrackComment> {
    parse_music_cmt(data)
        .into_iter()
        .map(|tune| TrackComment {
            path: decode_shift_jis(&tune.path),
            title: decode_shift_jis(&tune.title),
            lines: tune
                .comment
                .iter()
                .map(|line| decode_shift_jis(line))
                .collect(),
        })
        .collect()
}

/// `WAS_PRESSED(mask)` from `unsorted.h`.
#[must_use]
pub const fn was_pressed(buttons: u16, previous_buttons: u16, mask: u16) -> bool {
    let current = buttons & mask;
    current != 0 && current != (previous_buttons & mask)
}

/// Side effects requested by one `MusicScreen::OnUpdate` step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicScreenAction {
    None,
    /// `App::PlayMusic(tunes[playing].path)`.
    PlayTune(usize),
    /// `g_App.scene = 1` (`UpdateList` returned 1, so `OnUpdate` returns 0).
    Exit,
}

/// Return value of `MusicScreen::OnUpdate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MusicScreenUpdate {
    pub keep_running: bool,
    pub action: MusicScreenAction,
}

/// Pure-Rust mirror of `class MusicScreen` (`musicscreen.h`), excluding the
/// D3D sprite engine fields that are rendered by `screens::mod`.
#[derive(Clone, Debug)]
pub struct MusicScreen {
    /// Frames spent in `state`.
    pub state_frames: i32,
    pub state: i32,
    /// The tune under the cursor.
    pub cursor: i32,
    /// The tune playing.
    pub playing: i32,
    /// First tune shown by the list (ten rows).
    pub list_top: i32,
    pub tune_count: i32,
    pub tunes: Vec<MusicTune>,
    /// Pending sprite interrupts set by `UpdateIntro`/`UpdateList`.
    pub title_interrupts: [u8; TITLE_SPRITE_COUNT],
    pub comment_interrupts: [u8; COMMENT_SPRITE_COUNT],
    /// Whether each comment sprite should render its line.
    pub comment_visible: [bool; COMMENT_SPRITE_COUNT],
}

impl Default for MusicScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl MusicScreen {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state_frames: 0,
            state: 0,
            cursor: 0,
            playing: 0,
            list_top: 0,
            tune_count: 0,
            tunes: Vec::new(),
            title_interrupts: [0; TITLE_SPRITE_COUNT],
            comment_interrupts: [0; COMMENT_SPRITE_COUNT],
            comment_visible: [false; COMMENT_SPRITE_COUNT],
        }
    }

    /// `MusicScreen::AddedCallback` data/state portion; returns 0 or -1 when
    /// `data/musiccmt.txt` could not be loaded.
    pub fn added_callback(&mut self, data: Option<&[u8]>) -> i32 {
        let Some(data) = data else {
            return -1;
        };
        self.tunes = parse_music_cmt(data);
        self.tune_count = self.tunes.len() as i32;
        self.state_frames = 0;
        self.refresh_comment_sprites_for_playing();
        self.comment_interrupts.fill(0);
        0
    }

    /// `MusicScreen::DeletedCallback` data/state portion.
    pub fn deleted_callback(&mut self) -> i32 {
        self.tunes.clear();
        self.tune_count = 0;
        0
    }

    fn refresh_comment_sprites_for_playing(&mut self) {
        let Some(tune) = self.tunes.get(self.playing.max(0) as usize) else {
            self.comment_visible = [false; COMMENT_SPRITE_COUNT];
            return;
        };
        for (i, line) in tune.comment.iter().enumerate() {
            self.comment_visible[i] = !line.is_empty();
        }
    }

    /// `MusicScreen::UpdateIntro` (state 0).
    pub fn update_intro(&mut self) -> i32 {
        if self.state_frames == 0 {
            for (i, interrupt) in self.title_interrupts.iter_mut().enumerate() {
                *interrupt = if self.cursor == i as i32 { 1 } else { 2 };
            }
            self.comment_interrupts.fill(1);
        }
        if self.state_frames >= 8 {
            self.state = 1;
        }
        0
    }

    /// `MusicScreen::UpdateList` (state 1). `buttons`/`previous_buttons` are
    /// the raw input words used by `WAS_PRESSED`.
    pub fn update_list(
        &mut self,
        buttons: u16,
        previous_buttons: u16,
        preload_bgm: bool,
    ) -> MusicScreenAction {
        let mut action = MusicScreenAction::None;

        if was_pressed(buttons, previous_buttons, 0x10) {
            self.cursor -= 1;
            if self.cursor < 0 {
                self.cursor = self.tune_count - 1;
                self.list_top = self.tune_count - VISIBLE_TUNE_ROWS;
                if self.list_top < 0 {
                    self.list_top = 0;
                }
            } else if self.list_top > self.cursor {
                self.list_top = self.cursor;
            }
            self.set_title_interrupts();
        }
        if was_pressed(buttons, previous_buttons, 0x20) {
            self.cursor += 1;
            if self.cursor >= self.tune_count {
                self.cursor = 0;
                self.list_top = 0;
            } else if self.list_top <= self.cursor - VISIBLE_TUNE_ROWS {
                self.list_top = self.cursor - (VISIBLE_TUNE_ROWS - 1);
            }
            self.set_title_interrupts();
        }
        if was_pressed(buttons, previous_buttons, 0x1001) {
            self.playing = self.cursor;
            let _ = preload_bgm;
            if self.playing >= 0 {
                action = MusicScreenAction::PlayTune(self.playing as usize);
            }
            self.refresh_comment_sprites_for_playing();
            self.comment_interrupts.fill(1);
        }
        if was_pressed(buttons, previous_buttons, 0xa) {
            action = MusicScreenAction::Exit;
        }
        action
    }

    fn set_title_interrupts(&mut self) {
        for (i, interrupt) in self.title_interrupts.iter_mut().enumerate() {
            *interrupt = if self.cursor == i as i32 { 1 } else { 2 };
        }
    }

    /// `MusicScreen::OnUpdate`: runs the current state, updates `state_frames`
    /// and returns 0 (stop) or 1 (keep running).
    pub fn on_update(
        &mut self,
        buttons: u16,
        previous_buttons: u16,
        preload_bgm: bool,
    ) -> MusicScreenUpdate {
        let old_state = self.state;
        let mut action = MusicScreenAction::None;
        match self.state {
            0 => {
                // `UpdateIntro` always returns 0, so the `goto again` in C++
                // is never taken; the state change is observed next frame.
                self.update_intro();
            }
            1 => {
                action = self.update_list(buttons, previous_buttons, preload_bgm);
                if action == MusicScreenAction::Exit {
                    return MusicScreenUpdate {
                        keep_running: false,
                        action,
                    };
                }
            }
            _ => {}
        }
        if old_state != self.state {
            self.state_frames = 0;
        } else {
            self.state_frames += 1;
        }
        MusicScreenUpdate {
            keep_running: true,
            action,
        }
    }

    /// Title row position from `MusicScreen::OnDraw`:
    /// `x = 93, y = 104 + (i + 1 - listTop) * 18 - 20`.
    #[must_use]
    pub fn draw_title_position(&self, i: i32) -> [f32; 2] {
        [
            93.0,
            104.0 + (i + 1 - self.list_top) as f32 * 18.0 - 20.0,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MusicScreen, MusicScreenAction, COMMENT_SPRITE_COUNT, parse_music_cmt,
        parse_music_comments,
    };

    #[test]
    fn parses_multiple_tracks_and_comment_lines() {
        let raw = b"@th07_01.wav\r\nTitle One\r\nFirst line\r\nSecond line\r\n@th07_02.wav\nTitle Two\nOnly line\n";
        let tunes = parse_music_cmt(raw);
        assert_eq!(tunes.len(), 2);
        assert_eq!(tunes[0].path, b"th07_01.wav");
        assert_eq!(tunes[0].title, b"Title One");
        // Exact C++ quirk: the title newline becomes empty comment row 0.
        assert_eq!(tunes[0].comment[0], b"");
        assert_eq!(tunes[0].comment[1], b"First line");
        assert_eq!(tunes[0].comment[2], b"Second line");
        assert!(tunes[0].comment[3..].iter().all(Vec::is_empty));
        assert_eq!(tunes[1].path, b"th07_02.wav");
        assert_eq!(tunes[1].title, b"Title Two");
        assert_eq!(tunes[1].comment[0], b"");
        assert_eq!(tunes[1].comment[1], b"Only line");

        let tracks = parse_music_comments(raw);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].path, "th07_01.wav");
        assert_eq!(tracks[0].title, "Title One");
        assert_eq!(tracks[0].lines[0], "");
        assert_eq!(tracks[0].lines[1], "First line");
        assert_eq!(tracks[0].lines[2], "Second line");
        assert_eq!(tracks[0].lines.len(), COMMENT_SPRITE_COUNT);
    }

    #[test]
    fn empty_input_returns_empty_vec() {
        assert!(parse_music_comments(b"").is_empty());
        assert!(parse_music_cmt(b"").is_empty());
    }

    #[test]
    fn update_intro_and_list_follow_cirno_order() {
        let mut screen = MusicScreen::new();
        assert_eq!(screen.added_callback(Some(b"@a.wav\nT\nC\n")), 0);
        screen.cursor = 1;
        screen.tune_count = 12;
        screen.tunes = (0..12)
            .map(|i| super::MusicTune {
                path: format!("t{i}.wav").into_bytes(),
                title: format!("Track {i}").into_bytes(),
                comment: std::array::from_fn(|row| {
                    if row == 1 {
                        format!("comment {i}").into_bytes()
                    } else {
                        Vec::new()
                    }
                }),
            })
            .collect();

        // State 0 sets interrupts on frame 0 and enters state 1 after 8 frames.
        let out = screen.on_update(0, 0, false);
        assert!(out.keep_running);
        assert_eq!(screen.title_interrupts[1], 1);
        assert_eq!(screen.title_interrupts[0], 2);
        assert_eq!(screen.comment_interrupts, [1; COMMENT_SPRITE_COUNT]);
        for _ in 0..8 {
            let _ = screen.on_update(0, 0, false);
        }
        assert_eq!(screen.state, 1);
        assert_eq!(screen.state_frames, 0);

        // Down moves cursor and scrolls after ten rows.
        for _ in 0..10 {
            let _ = screen.on_update(0x20, 0, false);
        }
        assert_eq!(screen.cursor, 11);
        assert_eq!(screen.list_top, 2);
        assert_eq!(screen.title_interrupts[11], 1);

        // Up at row 0 wraps to the last tune and clamps listTop.
        screen.cursor = 0;
        let _ = screen.on_update(0x10, 0, false);
        assert_eq!(screen.cursor, 11);
        assert_eq!(screen.list_top, 2);

        // Shoot/Enter selects and plays the cursor tune and refreshes comments.
        let out = screen.on_update(0x1, 0, false);
        assert_eq!(out.action, MusicScreenAction::PlayTune(11));
        assert_eq!(screen.playing, 11);
        assert!(!screen.comment_visible[0]);
        assert!(screen.comment_visible[1]);
        assert_eq!(screen.comment_interrupts, [1; COMMENT_SPRITE_COUNT]);

        // Bomb/Menu combo (0xa) exits and stops updating.
        let out = screen.on_update(0xa, 0, false);
        assert!(!out.keep_running);
        assert_eq!(out.action, MusicScreenAction::Exit);
    }
}
