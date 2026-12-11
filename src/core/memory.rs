//! `ZunMemory` from `Global.hpp`, plus the allocation macros as helpers.

use crate::compat::{BOOL, FALSE};
use std::alloc::{alloc, dealloc, Layout};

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

    /// `ZUN_ALLOC`. Returns null when `size` is negative or zero-sized.
    pub fn alloc(&self, size: i32) -> *mut u8 {
        if size <= 0 {
            return std::ptr::null_mut();
        }
        // SAFETY: `alloc` requires a non-zero layout; `size > 0` guarantees it.
        unsafe { alloc(Layout::from_size_align_unchecked(size as usize, 1)) }
    }

    pub fn free(&self, ptr: *mut u8, size: i32) {
        if ptr.is_null() || size <= 0 {
            return;
        }
        // SAFETY: `ptr` must come from `self.alloc(size)` with the same size.
        unsafe { dealloc(ptr, Layout::from_size_align_unchecked(size as usize, 1)) }
    }

    /// The original registry is a no-op; kept so call sites read like C++.
    pub fn add_to_registry<T>(&mut self, ptr: *mut T, _size: usize, _name: &str) -> *mut T {
        ptr
    }

    pub fn remove_from_registry<T>(&mut self, _ptr: *mut T) {}
}
