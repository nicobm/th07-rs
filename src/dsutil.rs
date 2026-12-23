//! `Cirno-Labs/th07/src/dsutil.cpp` / `dsutil.h` / `sound.h` (`BgmFormat`):
//! `thbgm.fmt` parser and PCM track reader for `Thbgm.dat` (`ThBgmFormat`,
//! `sizeof == 0x34`).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const THBGM_FMT_RECORD_SIZE: usize = 0x34; // 52 bytes

/// One 52-byte (`0x34`) track entry from `thbgm.fmt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThBgmFormat {
    pub name: String,
    pub start_offset: u32,
    pub preload_alloc_size: u32,
    pub intro_length: u32,
    pub total_length: u32,
    pub format_tag: u16,
    pub channels: u16,
    pub sample_rate: u32,
    pub avg_bytes_per_sec: u32,
    pub block_align: u16,
    pub bits_per_sample: u16,
}

impl ThBgmFormat {
    /// Parses all track entries from `thbgm.fmt` bytes.
    #[must_use]
    pub fn parse_table(data: &[u8]) -> Vec<Self> {
        let mut tracks = Vec::new();
        for chunk in data.as_chunks::<THBGM_FMT_RECORD_SIZE>().0 {
            if chunk[0] == 0 {
                break;
            }
            let nul = chunk[0..16].iter().position(|&b| b == 0).unwrap_or(16);
            let name = String::from_utf8_lossy(&chunk[0..nul]).into_owned();
            let start_offset = u32::from_le_bytes([chunk[16], chunk[17], chunk[18], chunk[19]]);
            let preload_alloc_size =
                u32::from_le_bytes([chunk[20], chunk[21], chunk[22], chunk[23]]);
            let intro_length = u32::from_le_bytes([chunk[24], chunk[25], chunk[26], chunk[27]]);
            let total_length = u32::from_le_bytes([chunk[28], chunk[29], chunk[30], chunk[31]]);
            let format_tag = u16::from_le_bytes([chunk[32], chunk[33]]);
            let channels = u16::from_le_bytes([chunk[34], chunk[35]]);
            let sample_rate = u32::from_le_bytes([chunk[36], chunk[37], chunk[38], chunk[39]]);
            let avg_bytes_per_sec =
                u32::from_le_bytes([chunk[40], chunk[41], chunk[42], chunk[43]]);
            let block_align = u16::from_le_bytes([chunk[44], chunk[45]]);
            let bits_per_sample = u16::from_le_bytes([chunk[46], chunk[47]]);

            tracks.push(Self {
                name,
                start_offset,
                preload_alloc_size,
                intro_length,
                total_length,
                format_tag,
                channels,
                sample_rate,
                avg_bytes_per_sec,
                block_align,
                bits_per_sample,
            });
        }
        tracks
    }

    /// Reads the raw PCM bytes for this track from `Thbgm.dat`.
    pub fn read_pcm<P: AsRef<Path>>(&self, thbgm_dat_path: P) -> Result<Vec<u8>, String> {
        let mut file = File::open(thbgm_dat_path.as_ref())
            .map_err(|e| format!("{}: {e}", thbgm_dat_path.as_ref().display()))?;
        file.seek(SeekFrom::Start(u64::from(self.start_offset)))
            .map_err(|e| format!("seek Thbgm.dat: {e}"))?;
        let mut buf = vec![0u8; self.total_length as usize];
        file.read_exact(&mut buf)
            .map_err(|e| format!("read Thbgm.dat track {}: {e}", self.name))?;
        Ok(buf)
    }

    /// Loop start sample frame index (stereo 16-bit = 4 bytes/frame).
    #[must_use]
    pub fn loop_start_frame(&self) -> usize {
        let align = usize::from(self.block_align.max(4));
        (self.intro_length as usize) / align
    }

    /// Total sample frame count.
    #[must_use]
    pub fn total_frames(&self) -> usize {
        let align = usize::from(self.block_align.max(4));
        (self.total_length as usize) / align
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_single_thbgm_record() {
        let mut raw = [0u8; THBGM_FMT_RECORD_SIZE * 2];
        raw[..11].copy_from_slice(b"th07_01.wav");
        raw[16..20].copy_from_slice(&0x10u32.to_le_bytes());
        raw[24..28].copy_from_slice(&176_400u32.to_le_bytes());
        raw[28..32].copy_from_slice(&705_600u32.to_le_bytes());
        raw[32..34].copy_from_slice(&1u16.to_le_bytes()); // PCM
        raw[34..36].copy_from_slice(&2u16.to_le_bytes()); // stereo
        raw[36..40].copy_from_slice(&44_100u32.to_le_bytes());
        raw[44..46].copy_from_slice(&4u16.to_le_bytes());
        raw[46..48].copy_from_slice(&16u16.to_le_bytes());

        let tracks = ThBgmFormat::parse_table(&raw);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].name, "th07_01.wav");
        assert_eq!(tracks[0].sample_rate, 44_100);
        assert_eq!(tracks[0].channels, 2);
        assert_eq!(tracks[0].loop_start_frame(), 44_100);
        assert_eq!(tracks[0].total_frames(), 176_400);
    }

    #[test]
    fn parse_table_stops_at_empty_record_and_ignores_partial_tail() {
        let mut raw = vec![0u8; THBGM_FMT_RECORD_SIZE * 2 + 5];
        raw[..11].copy_from_slice(b"th07_01.wav");
        raw[THBGM_FMT_RECORD_SIZE + 1..THBGM_FMT_RECORD_SIZE + 12]
            .copy_from_slice(b"th07_02.wav");
        let tracks = ThBgmFormat::parse_table(&raw);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].name, "th07_01.wav");
    }

    #[test]
    fn frame_helpers_use_block_align_with_stereo_pcm_floor() {
        let mut track = ThBgmFormat {
            name: "track".to_owned(),
            start_offset: 0,
            preload_alloc_size: 0,
            intro_length: 10,
            total_length: 25,
            format_tag: 1,
            channels: 1,
            sample_rate: 22_050,
            avg_bytes_per_sec: 0,
            block_align: 1,
            bits_per_sample: 8,
        };
        assert_eq!(track.loop_start_frame(), 2);
        assert_eq!(track.total_frames(), 6);
        track.block_align = 4;
        track.intro_length = 40;
        track.total_length = 80;
        assert_eq!(track.loop_start_frame(), 10);
        assert_eq!(track.total_frames(), 20);
        track.block_align = 6;
        track.intro_length = 60;
        track.total_length = 120;
        assert_eq!(track.loop_start_frame(), 10);
        assert_eq!(track.total_frames(), 20);
    }

    #[test]
    fn read_pcm_reads_start_offset_and_total_length() {
        let path = std::env::temp_dir().join(format!(
            "th07-bgm-read-pcm-{}.bin",
            std::process::id()
        ));
        let data = b"HEADER0123456789TAIL";
        std::fs::write(&path, data).expect("write temp bgm");
        let track = ThBgmFormat {
            name: "slice".to_owned(),
            start_offset: 6,
            preload_alloc_size: 0,
            intro_length: 4,
            total_length: 10,
            format_tag: 1,
            channels: 2,
            sample_rate: 44_100,
            avg_bytes_per_sec: 0,
            block_align: 4,
            bits_per_sample: 16,
        };
        let pcm = track.read_pcm(&path).expect("read track slice");
        assert_eq!(pcm, b"0123456789");
        let _ = std::fs::remove_file(&path);
    }
}
