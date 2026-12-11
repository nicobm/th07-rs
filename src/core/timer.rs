//! `ZunTimer.hpp`

use std::sync::OnceLock;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ZunTimer {
    pub previous: i32,
    pub sub_frame: f32,
    pub current: i32,
}

const _: () = assert!(std::mem::size_of::<ZunTimer>() == 0xc);

/// The C++ calls `g_Supervisor.TickTimer`; the supervisor installs its ticker
/// here during initialization. Before that, a simple one-tick-per-call
/// implementation keeps standalone use predictable.
static TICK_TIMER: OnceLock<fn(&mut i32, &mut f32)> = OnceLock::new();

pub fn set_tick_timer(f: fn(&mut i32, &mut f32)) {
    let _ = TICK_TIMER.set(f);
}

fn default_tick_timer(current: &mut i32, sub_frame: &mut f32) {
    *current += 1;
    *sub_frame = 0.0;
}

impl ZunTimer {
    #[must_use]
    pub fn new() -> Self {
        let mut this = Self {
            previous: 0,
            sub_frame: 0.0,
            current: 0,
        };
        this.initialize();
        this
    }

    pub fn initialize(&mut self) {
        self.previous = -999;
        self.sub_frame = 0.0;
        self.current = 0;
    }

    pub fn increment(&mut self, value: i32) {
        self.previous = self.current;
        self.current = self.current.wrapping_add(value);
    }

    pub fn decrement(&mut self, value: i32) {
        self.previous = self.current;
        self.current = self.current.wrapping_sub(value);
    }

    pub fn tick(&mut self) -> i32 {
        self.previous = self.current;
        let ticker = TICK_TIMER.get().copied().unwrap_or(default_tick_timer);
        ticker(&mut self.current, &mut self.sub_frame);
        self.current
    }

    pub fn set_current(&mut self, value: i32) {
        self.current = value;
        self.sub_frame = 0.0;
        self.previous = -999;
    }

    #[must_use]
    pub fn has_ticked(&self) -> bool {
        self.current != self.previous
    }

    #[must_use]
    pub fn value_f32(&self) -> f32 {
        self.current as f32 + self.sub_frame
    }
}

impl Default for ZunTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq<i32> for ZunTimer {
    fn eq(&self, other: &i32) -> bool {
        self.current == *other
    }
}
impl PartialOrd<i32> for ZunTimer {
    fn partial_cmp(&self, other: &i32) -> Option<std::cmp::Ordering> {
        self.current.partial_cmp(other)
    }
}
impl std::ops::Rem<i32> for ZunTimer {
    type Output = i32;
    fn rem(self, divisor: i32) -> i32 {
        self.current % divisor
    }
}
impl std::ops::AddAssign<i32> for ZunTimer {
    fn add_assign(&mut self, value: i32) {
        self.increment(value);
    }
}
impl std::ops::SubAssign<i32> for ZunTimer {
    fn sub_assign(&mut self, value: i32) {
        self.decrement(value);
    }
}
impl From<ZunTimer> for f32 {
    fn from(timer: ZunTimer) -> Self {
        timer.value_f32()
    }
}
impl From<ZunTimer> for i32 {
    fn from(timer: ZunTimer) -> Self {
        timer.current
    }
}
