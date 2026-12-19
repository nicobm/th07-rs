//! Byte-exact pure-Rust parser for Touhou 07 `.sht` player shot tables
//! (`data/ply00a.sht`..`data/ply02bs.sht`), matching `ShtData` and `ShtEntry`
//! in `some100/th07/src/th07/Player.hpp`.

/// Official unfocused `.sht` filenames indexed by `ShotType as usize`.
pub const SHOOTER_FILES: [&str; 6] = [
    "ply00a.sht",
    "ply00b.sht",
    "ply01a.sht",
    "ply01b.sht",
    "ply02a.sht",
    "ply02b.sht",
];

/// Official focused `.sht` filenames indexed by `ShotType as usize`.
pub const SHOOTER_FILES_FOCUS: [&str; 6] = [
    "ply00as.sht",
    "ply00bs.sht",
    "ply01as.sht",
    "ply01bs.sht",
    "ply02as.sht",
    "ply02bs.sht",
];

/// Header parameters matching `struct ShtData` (`0x34` bytes before `levels[]`).
#[derive(Clone, Debug, PartialEq)]
pub struct ShtHeader {
    pub num_levels: u16,
    pub initial_bombs: f32,
    pub initial_respawn_timer: i32,
    pub hitbox_radius: f32,
    pub grab_item_radius: f32,
    pub item_collect_speed: f32,
    pub item_collect_radius: f32,
    pub cherry_penalty_multiplier: f32,
    pub poc_y: f32,
    pub speed: f32,
    pub speed_focus: f32,
    pub speed_diagonal: f32,
    pub speed_diagonal_focus: f32,
}

/// Parsed `.sht` file header + power level entries.
#[derive(Clone, Debug)]
pub struct ShtFile {
    pub header: ShtHeader,
    /// `(entry_offset, required_power)` pairs matching `struct ShtLevel`.
    pub levels: Vec<(u32, i32)>,
}

fn r_u16(d: &[u8], o: usize) -> Option<u16> {
    let b = d.get(o..o + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn r_u32(d: &[u8], o: usize) -> Option<u32> {
    let b = d.get(o..o + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn r_i32(d: &[u8], o: usize) -> Option<i32> {
    r_u32(d, o).map(|v| v as i32)
}

fn r_f32(d: &[u8], o: usize) -> Option<f32> {
    r_u32(d, o).map(f32::from_bits)
}

impl ShtFile {
    /// Parses a Touhou 07 `.sht` binary buffer without any `unsafe` code.
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() < 0x34 {
            return Err("SHT file too small for header".to_owned());
        }
        let num_levels = r_u16(data, 0x02).ok_or("missing num_levels")?;
        let header = ShtHeader {
            num_levels,
            initial_bombs: r_f32(data, 0x04).ok_or("missing initial_bombs")?,
            initial_respawn_timer: r_i32(data, 0x08).ok_or("missing initial_respawn_timer")?,
            hitbox_radius: r_f32(data, 0x0c).ok_or("missing hitbox_radius")?,
            grab_item_radius: r_f32(data, 0x10).ok_or("missing grab_item_radius")?,
            item_collect_speed: r_f32(data, 0x14).ok_or("missing item_collect_speed")?,
            item_collect_radius: r_f32(data, 0x18).ok_or("missing item_collect_radius")?,
            cherry_penalty_multiplier: r_f32(data, 0x1c)
                .ok_or("missing cherry_penalty_multiplier")?,
            poc_y: r_f32(data, 0x20).ok_or("missing poc_y")?,
            speed: r_f32(data, 0x24).ok_or("missing speed")?,
            speed_focus: r_f32(data, 0x28).ok_or("missing speed_focus")?,
            speed_diagonal: r_f32(data, 0x2c).ok_or("missing speed_diagonal")?,
            speed_diagonal_focus: r_f32(data, 0x30).ok_or("missing speed_diagonal_focus")?,
        };

        let mut levels = Vec::with_capacity(usize::from(num_levels));
        for i in 0..usize::from(num_levels) {
            let off = 0x34 + i * 8;
            let Some(entry_off) = r_u32(data, off) else {
                break;
            };
            let Some(req_power) = r_i32(data, off + 4) else {
                break;
            };
            levels.push((entry_off, req_power));
        }

        Ok(Self { header, levels })
    }
}

#[cfg(test)]
mod tests {
    use super::{ShtFile, SHOOTER_FILES, SHOOTER_FILES_FOCUS};

    #[test]
    fn parses_synthetic_sht_header_and_levels() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0u16.to_le_bytes()); // unused
        buf.extend_from_slice(&2u16.to_le_bytes()); // num_levels
        buf.extend_from_slice(&3.0f32.to_le_bytes()); // initial_bombs
        buf.extend_from_slice(&120i32.to_le_bytes()); // initial_respawn_timer
        buf.extend_from_slice(&2.5f32.to_le_bytes()); // hitbox_radius
        buf.extend_from_slice(&24.0f32.to_le_bytes()); // grab_item_radius
        buf.extend_from_slice(&8.0f32.to_le_bytes()); // item_collect_speed
        buf.extend_from_slice(&40.0f32.to_le_bytes()); // item_collect_radius
        buf.extend_from_slice(&0.5f32.to_le_bytes()); // cherry_penalty_multiplier
        buf.extend_from_slice(&128.0f32.to_le_bytes()); // poc_y
        buf.extend_from_slice(&4.5f32.to_le_bytes()); // speed
        buf.extend_from_slice(&2.0f32.to_le_bytes()); // speed_focus
        buf.extend_from_slice(&3.18f32.to_le_bytes()); // speed_diagonal
        buf.extend_from_slice(&1.41f32.to_le_bytes()); // speed_diagonal_focus
        // 2 ShtLevel entries
        buf.extend_from_slice(&0x44u32.to_le_bytes());
        buf.extend_from_slice(&0i32.to_le_bytes());
        buf.extend_from_slice(&0x80u32.to_le_bytes());
        buf.extend_from_slice(&8i32.to_le_bytes());

        let parsed = ShtFile::parse(&buf).expect("valid synthetic SHT");
        assert_eq!(parsed.header.num_levels, 2);
        assert_eq!(parsed.header.initial_bombs, 3.0);
        assert_eq!(parsed.header.speed, 4.5);
        assert_eq!(parsed.header.speed_focus, 2.0);
        assert_eq!(parsed.header.poc_y, 128.0);
        assert_eq!(parsed.levels, vec![(0x44, 0), (0x80, 8)]);
        assert_eq!(SHOOTER_FILES[0], "ply00a.sht");
        assert_eq!(SHOOTER_FILES_FOCUS[5], "ply02bs.sht");
    }

    #[test]
    fn rejects_truncated_sht_header() {
        assert!(ShtFile::parse(&[0u8; 16]).is_err());
    }
}
