//! `Cirno-Labs/th07/src/unsorted.h` / `unsorted.cpp` helpers.
//!
//! Currently contains `Rng`, `AddNormalizeAngle` and `Rotate2D`; more
//! unsorted.cpp helpers (logging/file helpers) will land here as the rewrite
//! progresses.

use crate::compat::D3DXVECTOR3;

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
}
