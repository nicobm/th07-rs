//! `Rng` from `Global.hpp` / `Global.cpp`.

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Rng {
    pub seed: u16,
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

    pub fn initialize(&mut self, seed: u16) {
        self.seed = seed;
        self.generation_count = 0;
    }

    pub fn reset_generation_count(&mut self) {
        self.generation_count = 0;
    }

    #[must_use]
    pub const fn get_seed(&self) -> u16 {
        self.seed
    }

    pub fn get_random_u16(&mut self) -> u16 {
        let a = (self.seed ^ 0x9630).wrapping_sub(0x6553);
        self.seed = (((a & 0xc000) >> 14).wrapping_add(a.wrapping_mul(4))) & 0xffff;
        self.generation_count = self.generation_count.wrapping_add(1);
        self.seed
    }

    pub fn get_random_u32(&mut self) -> u32 {
        ((self.get_random_u16() as u32) << 16) | self.get_random_u16() as u32
    }

    pub fn get_random_f32(&mut self) -> f32 {
        self.get_random_u32() as f32 / 0xffff_ffffu32 as f32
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_seed_sequence() {
        let mut rng = Rng::new(0);
        assert_eq!(rng.get_random_u16(), 0xc374);
        assert_eq!(rng.generation_count, 1);
    }
}
