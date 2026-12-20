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

/// Fire callback IDs matching `g_ShtFireFuncs[6]` in `Player.cpp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ShtFireFunc {
    None = 0,
    Default = 1,
    OrbUnfocused = 2,
    OrbFocused = 3,
    Homing = 4,
    RotatingOrb = 5,
}

impl ShtFireFunc {
    pub const fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Default,
            2 => Self::OrbUnfocused,
            3 => Self::OrbFocused,
            4 => Self::Homing,
            5 => Self::RotatingOrb,
            _ => Self::None,
        }
    }
}

/// Update callback IDs matching `g_ShtUpdateFuncs[6]` in `Player.cpp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ShtUpdateFunc {
    None = 0,
    Homing = 1,
    HomingFocused = 2,
    UpwardAccelerating = 3,
    OrbLaser = 4,
    PlayerLaser = 5,
}

impl ShtUpdateFunc {
    pub const fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Homing,
            2 => Self::HomingFocused,
            3 => Self::UpwardAccelerating,
            4 => Self::OrbLaser,
            5 => Self::PlayerLaser,
            _ => Self::None,
        }
    }
}

/// Draw callback IDs matching `g_ShtDrawFuncs[2]` in `Player.cpp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ShtDrawFunc {
    None = 0,
    WithTrail = 1,
}

impl ShtDrawFunc {
    pub const fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::WithTrail,
            _ => Self::None,
        }
    }
}

/// Hit callback IDs matching `g_ShtHitFuncs[4]` in `Player.cpp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ShtHitFunc {
    None = 0,
    OnMissileHit = 1,
    SpawnHitParticles = 2,
    /// Sentinel value `0x00000001` in `g_ShtHitFuncs[3]`.
    Landmine = 3,
}

impl ShtHitFunc {
    pub const fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::OnMissileHit,
            2 => Self::SpawnHitParticles,
            3 => Self::Landmine,
            _ => Self::None,
        }
    }
}

/// Byte size of one serialized `struct ShtEntry` (`0x34` bytes).
pub const SHT_ENTRY_SIZE: usize = 0x34;

/// Parsed bullet emitter entry matching `struct ShtEntry` in `Player.hpp`.
#[derive(Clone, Debug, PartialEq)]
pub struct ShtEntry {
    pub fire_interval: i16,
    pub fire_offset: i16,
    pub offset: [f32; 2],
    pub hitbox_size: [f32; 2],
    pub angle: f32,
    pub speed: f32,
    pub damage: i16,
    pub option: i8,
    pub bullet_state2: i8,
    pub anm_file_idx: i16,
    pub sound_idx: i16,
    pub fire_callback: ShtFireFunc,
    pub update_callback: ShtUpdateFunc,
    pub draw_callback: ShtDrawFunc,
    pub hit_callback: ShtHitFunc,
}

/// Parsed power level matching `struct ShtLevel` and its terminated entries.
#[derive(Clone, Debug, PartialEq)]
pub struct ShtLevel {
    pub entry_offset: u32,
    pub required_power: i32,
    pub entries: Vec<ShtEntry>,
}

/// Parsed `.sht` file header + power level entries.
#[derive(Clone, Debug)]
pub struct ShtFile {
    pub header: ShtHeader,
    pub levels: Vec<ShtLevel>,
}

fn r_i8(d: &[u8], o: usize) -> Option<i8> {
    d.get(o).map(|&b| b as i8)
}

fn r_i16(d: &[u8], o: usize) -> Option<i16> {
    r_u16(d, o).map(|v| v as i16)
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

fn parse_entry(data: &[u8], o: usize) -> Option<ShtEntry> {
    let fire_interval = r_i16(data, o)?;
    if fire_interval < 0 {
        return None;
    }
    Some(ShtEntry {
        fire_interval,
        fire_offset: r_i16(data, o + 0x02)?,
        offset: [r_f32(data, o + 0x04)?, r_f32(data, o + 0x08)?],
        hitbox_size: [r_f32(data, o + 0x0c)?, r_f32(data, o + 0x10)?],
        angle: r_f32(data, o + 0x14)?,
        speed: r_f32(data, o + 0x18)?,
        damage: r_i16(data, o + 0x1c)?,
        option: r_i8(data, o + 0x1e)?,
        bullet_state2: r_i8(data, o + 0x1f)?,
        anm_file_idx: r_i16(data, o + 0x20)?,
        sound_idx: r_i16(data, o + 0x22)?,
        fire_callback: ShtFireFunc::from_u32(r_u32(data, o + 0x24)?),
        update_callback: ShtUpdateFunc::from_u32(r_u32(data, o + 0x28)?),
        draw_callback: ShtDrawFunc::from_u32(r_u32(data, o + 0x2c)?),
        hit_callback: ShtHitFunc::from_u32(r_u32(data, o + 0x30)?),
    })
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
            let Some(entry_offset) = r_u32(data, off) else {
                break;
            };
            let Some(required_power) = r_i32(data, off + 4) else {
                break;
            };
            let mut entries = Vec::new();
            let mut cursor = entry_offset as usize;
            while let Some(entry) = parse_entry(data, cursor) {
                entries.push(entry);
                let Some(next) = cursor.checked_add(SHT_ENTRY_SIZE) else {
                    break;
                };
                cursor = next;
            }
            levels.push(ShtLevel {
                entry_offset,
                required_power,
                entries,
            });
        }

        Ok(Self { header, levels })
    }

    /// Selects the active power level the way `Player::SpawnBullets` does:
    /// `while (power >= level->requiredPower) level++;` so each level's
    /// `required_power` is the threshold of the *next* tier (e.g. a power of 0
    /// uses the level whose `required_power` is 8).
    pub fn level_for_power(&self, power: i32) -> Option<&ShtLevel> {
        self.levels
            .iter()
            .find(|lvl| power < lvl.required_power)
            .or_else(|| self.levels.last())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ShtDrawFunc, ShtEntry, ShtFile, ShtFireFunc, ShtHitFunc, ShtUpdateFunc, SHOOTER_FILES,
        SHOOTER_FILES_FOCUS,
    };

    fn push_entry(buf: &mut Vec<u8>, e: &ShtEntry) {
        buf.extend_from_slice(&e.fire_interval.to_le_bytes());
        buf.extend_from_slice(&e.fire_offset.to_le_bytes());
        buf.extend_from_slice(&e.offset[0].to_le_bytes());
        buf.extend_from_slice(&e.offset[1].to_le_bytes());
        buf.extend_from_slice(&e.hitbox_size[0].to_le_bytes());
        buf.extend_from_slice(&e.hitbox_size[1].to_le_bytes());
        buf.extend_from_slice(&e.angle.to_le_bytes());
        buf.extend_from_slice(&e.speed.to_le_bytes());
        buf.extend_from_slice(&e.damage.to_le_bytes());
        buf.push(e.option as u8);
        buf.push(e.bullet_state2 as u8);
        buf.extend_from_slice(&e.anm_file_idx.to_le_bytes());
        buf.extend_from_slice(&e.sound_idx.to_le_bytes());
        buf.extend_from_slice(&(e.fire_callback as u32).to_le_bytes());
        buf.extend_from_slice(&(e.update_callback as u32).to_le_bytes());
        buf.extend_from_slice(&(e.draw_callback as u32).to_le_bytes());
        buf.extend_from_slice(&(e.hit_callback as u32).to_le_bytes());
    }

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
        // 2 ShtLevel entries pointing to 0x44 and 0xac
        buf.extend_from_slice(&0x44u32.to_le_bytes());
        buf.extend_from_slice(&8i32.to_le_bytes());
        buf.extend_from_slice(&0xacu32.to_le_bytes());
        buf.extend_from_slice(&16i32.to_le_bytes());
        // Level 0: 1 entry + terminator (-1)
        assert_eq!(buf.len(), 0x44);
        push_entry(
            &mut buf,
            &ShtEntry {
                fire_interval: 4,
                fire_offset: 0,
                offset: [8.0, -4.0],
                hitbox_size: [6.0, 12.0],
                angle: -1.57,
                speed: 24.0,
                damage: 16,
                option: 0,
                bullet_state2: 1,
                anm_file_idx: 2,
                sound_idx: 13,
                fire_callback: ShtFireFunc::Default,
                update_callback: ShtUpdateFunc::None,
                draw_callback: ShtDrawFunc::None,
                hit_callback: ShtHitFunc::SpawnHitParticles,
            },
        );
        push_entry(
            &mut buf,
            &ShtEntry {
                fire_interval: -1,
                fire_offset: 0,
                offset: [0.0, 0.0],
                hitbox_size: [0.0, 0.0],
                angle: 0.0,
                speed: 0.0,
                damage: 0,
                option: 0,
                bullet_state2: 0,
                anm_file_idx: 0,
                sound_idx: -1,
                fire_callback: ShtFireFunc::None,
                update_callback: ShtUpdateFunc::None,
                draw_callback: ShtDrawFunc::None,
                hit_callback: ShtHitFunc::None,
            },
        );
        // Level 1: 1 homing entry + terminator (-1)
        assert_eq!(buf.len(), 0xac);
        push_entry(
            &mut buf,
            &ShtEntry {
                fire_interval: 6,
                fire_offset: 2,
                offset: [0.0, 0.0],
                hitbox_size: [10.0, 10.0],
                angle: -1.57,
                speed: 12.0,
                damage: 10,
                option: 1,
                bullet_state2: 0,
                anm_file_idx: 3,
                sound_idx: -1,
                fire_callback: ShtFireFunc::Homing,
                update_callback: ShtUpdateFunc::Homing,
                draw_callback: ShtDrawFunc::WithTrail,
                hit_callback: ShtHitFunc::OnMissileHit,
            },
        );
        buf.extend_from_slice(&(-1i16).to_le_bytes());

        let parsed = ShtFile::parse(&buf).expect("valid synthetic SHT");
        assert_eq!(parsed.header.num_levels, 2);
        assert_eq!(parsed.header.initial_bombs, 3.0);
        assert_eq!(parsed.header.speed, 4.5);
        assert_eq!(parsed.header.speed_focus, 2.0);
        assert_eq!(parsed.header.poc_y, 128.0);
        assert_eq!(parsed.levels.len(), 2);
        assert_eq!(parsed.levels[0].entry_offset, 0x44);
        assert_eq!(parsed.levels[0].required_power, 8);
        assert_eq!(parsed.levels[0].entries.len(), 1);
        let e0 = &parsed.levels[0].entries[0];
        assert_eq!(e0.fire_interval, 4);
        assert_eq!(e0.damage, 16);
        assert_eq!(e0.fire_callback, ShtFireFunc::Default);
        assert_eq!(e0.hit_callback, ShtHitFunc::SpawnHitParticles);
        let e1 = &parsed.levels[1].entries[0];
        assert_eq!(e1.fire_callback, ShtFireFunc::Homing);
        assert_eq!(e1.update_callback, ShtUpdateFunc::Homing);
        assert_eq!(e1.draw_callback, ShtDrawFunc::WithTrail);
        assert_eq!(e1.hit_callback, ShtHitFunc::OnMissileHit);
        assert_eq!(parsed.level_for_power(4).map(|l| l.required_power), Some(8));
        assert_eq!(parsed.level_for_power(8).map(|l| l.required_power), Some(16));
        assert_eq!(parsed.level_for_power(100).map(|l| l.required_power), Some(16));
        assert_eq!(SHOOTER_FILES[0], "ply00a.sht");
        assert_eq!(SHOOTER_FILES_FOCUS[5], "ply02bs.sht");
    }

    #[test]
    fn rejects_truncated_sht_header() {
        assert!(ShtFile::parse(&[0u8; 16]).is_err());
    }
}
