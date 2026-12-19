//! Parser for Touhou 07's `data/musiccmt.txt` (Shift-JIS), mirroring
//! `some100/th07/src/th07/MusicRoom.cpp`.

use crate::compat::shift_jis::decode_shift_jis;

/// Maximum number of comment lines displayed per track in the Music Room.
pub const MAX_COMMENT_LINES: usize = 8;

/// A single track entry parsed from `musiccmt.txt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackComment {
    /// Relative BGM path (e.g. `th07_01.wav`).
    pub path: String,
    /// Localized Japanese track title.
    pub title: String,
    /// Composer commentary lines (UTF-8 decoded from Shift-JIS).
    pub lines: Vec<String>,
}

/// Parses `musiccmt.txt` raw Shift-JIS bytes into track descriptors.
///
/// Format (`MusicRoom.cpp`):
/// ```text
/// @th07_01.wav
/// ♪妖々夢　～ Snow or Cherry Petal
/// comment line 1
/// comment line 2
/// ...
/// @th07_02.wav
/// ```
#[must_use]
pub fn parse_music_comments(data: &[u8]) -> Vec<TrackComment> {
    let text = decode_shift_jis(data);
    let mut tracks = Vec::new();
    let mut current: Option<TrackComment> = None;

    for line in text.lines() {
        if let Some(rest) = line.strip_prefix('@') {
            if let Some(prev) = current.take() {
                tracks.push(prev);
            }
            current = Some(TrackComment {
                path: rest.trim().to_owned(),
                title: String::new(),
                lines: Vec::new(),
            });
            continue;
        }
        if let Some(track) = current.as_mut() {
            if track.title.is_empty() {
                if !line.trim().is_empty() {
                    track.title = line.trim().to_owned();
                }
            } else if track.lines.len() < MAX_COMMENT_LINES {
                track.lines.push(line.to_owned());
            }
        }
    }

    if let Some(last) = current {
        tracks.push(last);
    }
    tracks
}

#[cfg(test)]
mod tests {
    use super::parse_music_comments;

    #[test]
    fn parses_multiple_tracks_and_comment_lines() {
        let raw = b"@th07_01.wav\r\nTitle One\r\nFirst line\r\nSecond line\r\n@th07_02.wav\nTitle Two\nOnly line\n";
        let tracks = parse_music_comments(raw);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].path, "th07_01.wav");
        assert_eq!(tracks[0].title, "Title One");
        assert_eq!(tracks[0].lines, vec!["First line", "Second line"]);
        assert_eq!(tracks[1].path, "th07_02.wav");
        assert_eq!(tracks[1].title, "Title Two");
        assert_eq!(tracks[1].lines, vec!["Only line"]);
    }

    #[test]
    fn empty_input_returns_empty_vec() {
        assert!(parse_music_comments(b"").is_empty());
    }
}
