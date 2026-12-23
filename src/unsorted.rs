//! `Cirno-Labs/th07/src/unsorted.h` / `unsorted.cpp` helpers.
//!
//! Currently contains `Rng`, `AddNormalizeAngle` and `Rotate2D`; more
//! unsorted.cpp helpers (logging/file helpers) will land here as the rewrite
//! progresses.

use std::io::Write as _;

use crate::compat::D3DXVECTOR3;

/// `struct Log` buffer size (`unsorted.h`).
pub const LOG_BUFFER_CAPACITY: usize = 0x2000;

/// Safe version of `unsorted.h`'s `Log`.
#[derive(Clone, Debug)]
pub struct Log {
    pub buffer: Vec<u8>,
    pub has_error: bool,
}

impl Default for Log {
    fn default() -> Self {
        Self::new()
    }
}

impl Log {
    #[must_use]
    pub fn new() -> Self {
        let mut log = Self {
            buffer: Vec::with_capacity(LOG_BUFFER_CAPACITY),
            has_error: false,
        };
        log.print("東方動作記録 --------------------------------------------- \r\n");
        log
    }

    /// `LogPrintf`: appends while the buffer still has room for a NUL byte.
    pub fn print(&mut self, text: &str) -> usize {
        if self.buffer.len() + text.len() < LOG_BUFFER_CAPACITY - 1 {
            self.buffer.extend_from_slice(text.as_bytes());
        }
        text.len()
    }

    /// `LogError`: appends and sets `has_error`.
    pub fn error(&mut self, text: &str) -> usize {
        self.has_error = true;
        self.print(text)
    }

    /// `Log::Flush`: writes `./log.txt` after appending the closing line when
    /// anything was logged.
    pub fn flush(&mut self) {
        if !self.buffer.is_empty() {
            self.print("---------------------------------------------------------- \r\n");
            let _ = std::fs::write("./log.txt", &self.buffer);
        }
    }
}

/// `FileExists`: returns 1 when `path` can be opened for reading.
#[must_use]
pub fn file_exists(path: &str) -> i32 {
    i32::from(std::fs::File::open(path).is_ok())
}

/// `WriteToFile`: 0 on success, -1 when creation fails, -2 when writing fails.
pub fn write_to_file(path: &str, data: &[u8]) -> i32 {
    let Ok(mut file) = std::fs::File::create(path) else {
        return -1;
    };
    match file.write_all(data) {
        Ok(()) => 0,
        Err(_) => -2,
    }
}

/// `LoadFileData`: archive lookup when `is_external == 0`, otherwise a loose
/// file read. Returns the decoded bytes or `None` on failure.
#[must_use]
pub fn load_file_data(path: &str, is_external: i32) -> Option<Vec<u8>> {
    if is_external == 0 {
        crate::assets::read_game_file(path).ok()
    } else {
        std::fs::read(path).ok()
    }
}

/// `struct Vector2` with `SetPolar` from `item.cpp`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector2 {
    pub x: f32,
    pub y: f32,
}

impl Vector2 {
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// `Vector2::SetPolar(angle, radius)` using one `sin_cos`.
    pub fn set_polar(&mut self, angle: f32, radius: f32) {
        let (sin, cos) = angle.sin_cos();
        self.x = cos * radius;
        self.y = sin * radius;
    }
}

/// `SetButtonFromDirectInput`: ORs `bit` into `buttons` when byte `button`
/// has bit 0x80 set; negative buttons are unmapped.
pub fn set_button_from_direct_input(
    buttons: &mut u16,
    button: i16,
    bit: u16,
    rgb_buttons: &[u8],
) -> i32 {
    if button < 0 {
        return 0;
    }
    let down = rgb_buttons
        .get(button as usize)
        .is_some_and(|state| (state & 0x80) != 0);
    if down {
        *buttons |= bit;
        i32::from(bit)
    } else {
        0
    }
}

/// `SetButtonFromJoystick`: ORs `bit` into `buttons` when `joy_buttons` has
/// bit `button` set; negative buttons are unmapped.
pub fn set_button_from_joystick(
    buttons: &mut u16,
    button: i16,
    bit: u16,
    joy_buttons: u32,
) -> i32 {
    if button < 0 {
        return 0;
    }
    let mask = 1u32.checked_shl(button as u32).unwrap_or(0);
    if (joy_buttons & mask) != 0 {
        *buttons |= bit;
        i32::from(bit)
    } else {
        0
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Rng {
    pub seed: u16,
    /// C++ `Rng::generated`: how many times the generator was advanced.
    pub generation_count: u32,
}

impl Rng {
    #[must_use]
    pub const fn new(seed: u16) -> Self {
        Self {
            seed,
            generation_count: 0,
        }
    }

    /// Legacy initializer; resets the generation counter like the existing
    /// port's `init_rng`.
    pub fn initialize(&mut self, seed: u16) {
        self.seed = seed;
        self.generation_count = 0;
    }

    /// `Rng::SetSeed`: unlike the legacy `initialize`, this leaves
    /// `generated` untouched.
    pub fn set_seed(&mut self, seed: u16) {
        self.seed = seed;
    }

    pub fn reset_generation_count(&mut self) {
        self.generation_count = 0;
    }

    #[must_use]
    pub const fn get_seed(&self) -> u16 {
        self.seed
    }

    #[must_use]
    pub const fn get_generated(&self) -> u32 {
        self.generation_count
    }

    pub fn get_random_u16(&mut self) -> u16 {
        let a = (self.seed ^ 0x9630).wrapping_sub(0x6553);
        self.seed = ((a & 0xc000) >> 14).wrapping_add(a.wrapping_mul(4));
        self.generation_count = self.generation_count.wrapping_add(1);
        self.seed
    }

    pub fn get_random_u32(&mut self) -> u32 {
        (u32::from(self.get_random_u16()) << 16) | u32::from(self.get_random_u16())
    }

    pub fn get_random_f32(&mut self) -> f32 {
        self.get_random_u32() as f32 / 4_294_967_296.0_f32
    }

    pub fn get_random_u16_in_range(&mut self, range: u16) -> u16 {
        if range != 0 {
            self.get_random_u16() % range
        } else {
            0
        }
    }

    pub fn get_random_u32_in_range(&mut self, range: u32) -> u32 {
        if range != 0 {
            self.get_random_u32() % range
        } else {
            0
        }
    }

    pub fn get_random_f32_in_range(&mut self, range: f32) -> f32 {
        self.get_random_f32() * range
    }
}

/// `AddNormalizeAngle`: adds `b` to `a` and wraps by 2π, giving up after
/// the C++ counter passes 16 (up to 18 subtractions/additions).
#[must_use]
pub fn add_normalize_angle(a: f32, b: f32) -> f32 {
    let mut angle = a + b;
    let mut i = 0i32;
    while angle > std::f32::consts::PI {
        angle -= std::f32::consts::TAU;
        let previous = i;
        i += 1;
        if previous > 16 {
            break;
        }
    }
    while angle < -std::f32::consts::PI {
        angle += std::f32::consts::TAU;
        let previous = i;
        i += 1;
        if previous > 16 {
            break;
        }
    }
    angle
}

/// `Rotate2D`: rotates `input` by `angle` in the xy plane; z is untouched.
pub fn rotate_2d(out: &mut D3DXVECTOR3, input: &D3DXVECTOR3, angle: f32) {
    let s = angle.sin();
    let c = angle.cos();
    out.x = c * input.x + s * input.y;
    out.y = c * input.y - s * input.x;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_seed_sequence() {
        let mut rng = Rng::new(0);
        assert_eq!(rng.get_random_u16(), 0xc374);
        assert_eq!(rng.generation_count, 1);
    }

    #[test]
    fn float_range_and_set_seed_match_cirno_labs() {
        let mut rng = Rng::new(0);
        let value = rng.get_random_u32();
        let mut same = Rng::new(0);
        assert_eq!(same.get_random_f32(), value as f32 / 4_294_967_296.0_f32);

        let mut seeded = Rng::new(123);
        seeded.get_random_u16();
        let generated = seeded.generation_count;
        seeded.set_seed(456);
        assert_eq!(seeded.seed, 456);
        assert_eq!(seeded.generation_count, generated);
    }

    #[test]
    fn add_normalize_angle_and_rotate_2d_match_cirno_labs() {
        assert!(
            (add_normalize_angle(3.0, 1.0) - (4.0 - std::f32::consts::TAU)).abs() < 1e-5
        );
        assert!(
            (add_normalize_angle(-3.0, -1.0) - (-4.0 + std::f32::consts::TAU)).abs() < 1e-5
        );

        let mut out = D3DXVECTOR3::new(9.0, 9.0, 5.0);
        rotate_2d(
            &mut out,
            &D3DXVECTOR3::new(1.0, 0.0, 2.0),
            std::f32::consts::FRAC_PI_2,
        );
        assert!(out.x.abs() < 1e-6);
        assert!((out.y + 1.0).abs() < 1e-6);
        assert_eq!(out.z, 5.0);
    }

    #[test]
    fn input_helpers_and_log_match_unsorted_cpp() {
        let mut buttons = 0u16;
        let pad = [0x00, 0x80, 0x7f];
        assert_eq!(set_button_from_direct_input(&mut buttons, 1, 0x2, &pad), 2);
        assert_eq!(buttons, 0x2);
        assert_eq!(set_button_from_direct_input(&mut buttons, 2, 0x4, &pad), 0);
        assert_eq!(set_button_from_direct_input(&mut buttons, -1, 0x8, &pad), 0);
        assert_eq!(set_button_from_joystick(&mut buttons, 3, 0x10, 0b1000), 0x10);
        assert_eq!(buttons, 0x12);
        assert_eq!(set_button_from_joystick(&mut buttons, 4, 0x20, 0b1000), 0);

        let mut log = Log::new();
        let initial = log.buffer.len();
        assert_eq!(log.print("hello"), 5);
        assert_eq!(log.buffer.len(), initial + 5);
        assert_eq!(log.error("bad"), 3);
        assert!(log.has_error);
        assert!(log.buffer.ends_with(b"hellobad"));

        let mut v = Vector2::new(0.0, 0.0);
        v.set_polar(std::f32::consts::FRAC_PI_2, 3.0);
        assert!(v.x.abs() < 1e-5);
        assert!((v.y - 3.0).abs() < 1e-5);
    }
}
