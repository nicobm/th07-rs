//! `Chain.hpp` and the chain implementation from `Global.cpp`.
//!
//! This is an intrusive, priority-sorted linked list. The element layout is
//! kept byte-for-byte (0x20 bytes) so the rest of the game can port 1:1.

use crate::compat::c_void;
use crate::core::result::ZunResult;
use std::cell::UnsafeCell;

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainCallbackResult {
    ContinueAndRemoveJob = 0,
    Continue = 1,
    ExecuteAgain = 2,
    Break = 3,
    ExitGameSuccess = 4,
    ExitGameError = 5,
    RestartFromFirstJob = 6,
}

pub type ChainCallback = extern "C" fn(*mut c_void) -> ChainCallbackResult;
pub type ChainAddedCallback = extern "C" fn(*mut c_void) -> ZunResult;
pub type ChainDeletedCallback = extern "C" fn(*mut c_void) -> ZunResult;

#[repr(C)]
pub struct ChainElem {
    pub priority: i16,
    /// Original bitfield `u16 isHeapAllocated : 1`; the upper 15 bits were
    /// unnamed alignment padding.
    pub is_heap_allocated: u16,
    pub callback: Option<ChainCallback>,
    pub added_callback: Option<ChainAddedCallback>,
    pub deleted_callback: Option<ChainDeletedCallback>,
    pub prev: *mut ChainElem,
    pub next: *mut ChainElem,
    pub unk_ptr: *mut ChainElem,
    pub arg: *mut c_void,
}

// The original is a 32-bit binary; pointer widths change the in-memory size.
#[cfg(target_pointer_width = "32")]
const _: () = assert!(std::mem::size_of::<ChainElem>() == 0x20);

impl ChainElem {
    #[must_use]
    pub fn new() -> Self {
        Self {
            priority: 0,
            is_heap_allocated: 0,
            callback: None,
            added_callback: None,
            deleted_callback: None,
            prev: std::ptr::null_mut(),
            next: std::ptr::null_mut(),
            unk_ptr: std::ptr::null_mut(),
            arg: std::ptr::null_mut(),
        }
    }

    pub fn set_callback(&mut self, callback: ChainCallback) {
        self.callback = Some(callback);
        self.added_callback = None;
        self.deleted_callback = None;
    }

    fn reset(&mut self) {
        self.prev = std::ptr::null_mut();
        self.next = std::ptr::null_mut();
        self.callback = None;
        self.added_callback = None;
        self.deleted_callback = None;
    }
}

impl Default for ChainElem {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ChainElem {
    fn drop(&mut self) {
        if self.is_heap_allocated != 0 {
            if let Some(deleted) = self.deleted_callback {
                let _ = deleted(self.arg);
            }
        }
        self.reset();
    }
}

#[repr(C)]
pub struct Chain {
    pub calc_chain: ChainElem,
    pub draw_chain: ChainElem,
    pub midi_output_device_count: u32,
    pub unk: u32,
    /// Only the first 0x48 bytes of `Chain` were referenced by the game.
    pub unreferenced: [u8; 0x34],
}

#[cfg(target_pointer_width = "32")]
const _: () = assert!(std::mem::size_of::<Chain>() == 0x7c);

impl Chain {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            calc_chain: ChainElem {
                priority: 0,
                is_heap_allocated: 0,
                callback: None,
                added_callback: None,
                deleted_callback: None,
                prev: std::ptr::null_mut(),
                next: std::ptr::null_mut(),
                unk_ptr: std::ptr::null_mut(),
                arg: std::ptr::null_mut(),
            },
            draw_chain: ChainElem {
                priority: 0,
                is_heap_allocated: 0,
                callback: None,
                added_callback: None,
                deleted_callback: None,
                prev: std::ptr::null_mut(),
                next: std::ptr::null_mut(),
                unk_ptr: std::ptr::null_mut(),
                arg: std::ptr::null_mut(),
            },
            midi_output_device_count: 0,
            unk: 0,
            unreferenced: [0; 0x34],
        }
    }

    fn add_to_chain(
        root: *mut ChainElem,
        elem: *mut ChainElem,
        priority: i32,
        call_added_callback: bool,
    ) -> ZunResult {
        // SAFETY: the chain is a well-formed, non-owning intrusive list built
        // by these methods; `elem` is owned by the caller (or by `create_elem`).
        unsafe {
            let mut cur = root;
            (*elem).priority = priority as i16;

            while !(*cur).next.is_null() {
                if (*cur).priority > priority as i16 {
                    break;
                }
                cur = (*cur).next;
            }

            if (*cur).priority > priority as i16 {
                (*elem).next = cur;
                (*elem).prev = (*cur).prev;
                if !(*elem).prev.is_null() {
                    (*(*elem).prev).next = elem;
                }
                (*cur).prev = elem;
            } else {
                (*elem).next = std::ptr::null_mut();
                (*elem).prev = cur;
                (*cur).next = elem;
            }

            if call_added_callback {
                if let Some(added) = (*elem).added_callback {
                    let arg = (*elem).arg;
                    (*elem).added_callback = None;
                    return added(arg);
                }
            }
            ZunResult::ZunSuccess
        }
    }

    pub fn add_to_calc_chain(&mut self, elem: *mut ChainElem, priority: i32) -> ZunResult {
        Self::add_to_chain(&mut self.calc_chain, elem, priority, true)
    }

    pub fn add_to_draw_chain(&mut self, elem: *mut ChainElem, priority: i32) -> ZunResult {
        Self::add_to_chain(&mut self.draw_chain, elem, priority, true)
    }

    fn run_chain(root: *mut ChainElem, restartable: bool) -> i32 {
        let mut updated_count = 0i32;
        'restart: loop {
            // SAFETY: see `add_to_chain`; the caller holds `&mut self`.
            unsafe {
                let mut current = root;
                'walk: while !current.is_null() {
                    if let Some(callback) = (*current).callback {
                        let arg = (*current).arg;
                        'execute_again: loop {
                            match callback(arg) {
                                ChainCallbackResult::ContinueAndRemoveJob => {
                                    let old = current;
                                    current = (*current).next;
                                    if Self::find_in_chain(root, old) {
                                        Self::cut_from(old);
                                    }
                                    updated_count += 1;
                                    continue 'walk;
                                }
                                ChainCallbackResult::ExecuteAgain => continue 'execute_again,
                                ChainCallbackResult::ExitGameSuccess => return 0,
                                ChainCallbackResult::Break => return 1,
                                ChainCallbackResult::ExitGameError => return -1,
                                ChainCallbackResult::RestartFromFirstJob if restartable => {
                                    continue 'restart;
                                }
                                _ => break 'execute_again,
                            }
                        }
                        updated_count += 1;
                    }
                    current = (*current).next;
                }
            }
            return updated_count;
        }
    }

    pub fn run_calc_chain(&mut self) -> i32 {
        Self::run_chain(&mut self.calc_chain, true)
    }

    pub fn run_draw_chain(&mut self) -> i32 {
        Self::run_chain(&mut self.draw_chain, false)
    }

    /// `Cut`: removes `to_remove` from whichever chain contains it.
    pub fn cut(&mut self, to_remove: *mut ChainElem) {
        if to_remove.is_null() {
            return;
        }
        if Self::find_in_chain(&mut self.calc_chain, to_remove)
            || Self::find_in_chain(&mut self.draw_chain, to_remove)
        {
            Self::cut_from(to_remove);
        }
    }

    fn find_in_chain(root: *mut ChainElem, target: *mut ChainElem) -> bool {
        // SAFETY: non-owning traversal of a list owned by `self`.
        unsafe {
            let mut cur = root;
            while !cur.is_null() {
                if cur == target {
                    return true;
                }
                cur = (*cur).next;
            }
            false
        }
    }

    fn cut_from(to_remove: *mut ChainElem) {
        // SAFETY: `to_remove` is linked into `root`'s list (checked by caller).
        unsafe {
            if !(*to_remove).prev.is_null() {
                (*to_remove).callback = None;
                (*(*to_remove).prev).next = (*to_remove).next;
                if !(*to_remove).next.is_null() {
                    (*(*to_remove).next).prev = (*to_remove).prev;
                }
                (*to_remove).prev = std::ptr::null_mut();
                (*to_remove).next = std::ptr::null_mut();
                if (*to_remove).is_heap_allocated != 0 {
                    drop(Box::from_raw(to_remove));
                } else if let Some(deleted) = (*to_remove).deleted_callback {
                    let arg = (*to_remove).arg;
                    (*to_remove).deleted_callback = None;
                    let _ = deleted(arg);
                }
            } else {
                (*to_remove).callback = None;
                (*to_remove).deleted_callback = None;
            }
        }
    }

    fn release_single_chain(
        calc_root: *mut ChainElem,
        draw_root: *mut ChainElem,
        root: *mut ChainElem,
    ) {
        // SAFETY: Snapshot pointers up front, then verify each element is still
        // linked before cutting (matching C++ `Chain::ReleaseSingleChain` ->
        // `Chain::Cut`). Earlier `deleted_callback`s may cut and free later
        // heap-allocated siblings during teardown.
        unsafe {
            let mut snapshot: Vec<*mut ChainElem> = Vec::new();
            let mut current = root;
            while !current.is_null() {
                snapshot.push(current);
                current = (*current).next;
            }
            for elem in snapshot {
                if Self::find_in_chain(calc_root, elem) || Self::find_in_chain(draw_root, elem) {
                    Self::cut_from(elem);
                }
            }
        }
    }

    pub fn release(&mut self) {
        let calc_root: *mut ChainElem = &mut self.calc_chain;
        let draw_root: *mut ChainElem = &mut self.draw_chain;
        Self::release_single_chain(calc_root, draw_root, calc_root);
        Self::release_single_chain(calc_root, draw_root, draw_root);
    }

    /// `ZUN_NEW(ChainElem)` + `SetCallback`.
    #[must_use]
    pub fn create_elem(&self, callback: ChainCallback) -> *mut ChainElem {
        let mut elem = Box::new(ChainElem::new());
        elem.set_callback(callback);
        elem.is_heap_allocated = 1;
        Box::into_raw(elem)
    }
}

impl Default for Chain {
    fn default() -> Self {
        Self::new()
    }
}

struct GlobalChain(UnsafeCell<Chain>);

// SAFETY: the game is single-threaded and every caller holds the logical
// ownership of the chain while invoking callbacks, just like the C++ global.
unsafe impl Sync for GlobalChain {}

static G_FUNC_CHAIN: GlobalChain = GlobalChain(UnsafeCell::new(Chain::new()));

#[must_use]
pub fn func_chain() -> &'static mut Chain {
    // SAFETY: single-threaded access, see the `Sync` impl above.
    unsafe { &mut *G_FUNC_CHAIN.0.get() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;

    struct SiblingCutCtx {
        chain: *mut Chain,
        sibling: *mut ChainElem,
        deleted_calls: u32,
    }

    extern "C" fn noop_callback(_arg: *mut c_void) -> ChainCallbackResult {
        ChainCallbackResult::Continue
    }

    extern "C" fn cut_sibling_on_delete(arg: *mut c_void) -> ZunResult {
        // SAFETY: `arg` points to a stack-pinned `SiblingCutCtx` for the test.
        unsafe {
            let ctx = &mut *arg.cast::<SiblingCutCtx>();
            ctx.deleted_calls += 1;
            (*ctx.chain).cut(ctx.sibling);
        }
        ZunResult::ZunSuccess
    }

    #[test]
    fn release_skips_siblings_freed_by_earlier_deleted_callback() {
        let mut chain = Box::new(Chain::new());
        let sibling = chain.create_elem(noop_callback);

        let mut ctx = Box::new(SiblingCutCtx {
            chain: std::ptr::from_mut(&mut *chain),
            sibling,
            deleted_calls: 0,
        });

        let mut owner = Box::new(ChainElem::new());
        owner.set_callback(noop_callback);
        owner.deleted_callback = Some(cut_sibling_on_delete);
        owner.arg = std::ptr::from_mut(&mut *ctx).cast::<c_void>();

        chain.add_to_calc_chain(std::ptr::from_mut(&mut *owner), 1);
        chain.add_to_calc_chain(sibling, 2);

        // `owner` runs its `deleted_callback` first, cutting and freeing
        // `sibling` while `sibling` is still in `release_single_chain`'s snapshot.
        chain.release();

        assert_eq!(ctx.deleted_calls, 1);
        assert!(owner.prev.is_null() && owner.next.is_null());
    }
}
