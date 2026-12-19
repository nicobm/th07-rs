//! `ZunMemory` from `Global.hpp`, plus the allocation registry helpers.

use crate::compat::{BOOL, FALSE};

#[repr(C)]
pub struct ZunMemory {
    pub b_registry_in_use: BOOL,
}

impl Default for ZunMemory {
    fn default() -> Self {
        Self::new()
    }
}

impl ZunMemory {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            b_registry_in_use: FALSE,
        }
    }

    /// The original registry is a no-op; kept so call sites read like C++.
    pub fn add_to_registry<T>(&mut self, ptr: *mut T, _size: usize, _name: &str) -> *mut T {
        ptr
    }

    pub fn remove_from_registry<T>(&mut self, _ptr: *mut T) {}
}
