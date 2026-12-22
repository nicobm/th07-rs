//! `Cirno-Labs/th07/src/chain.h` and `chain.cpp`.
//!
//! This is a priority-sorted callback chain. The safe index-based arena keeps
//! zero `unsafe` code while following the C++ callback/remove/restart order;
//! the public `ChainElem` / `Chain` structs retain the legacy `#[repr(C)]`
//! layout used by the existing port.

use crate::compat::c_void;
use crate::core::result::ZunResult;
use std::cell::RefCell;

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
}

impl Default for ChainElem {
    fn default() -> Self {
        Self::new()
    }
}

#[repr(C)]
pub struct Chain {
    pub calc_chain: ChainElem,
    pub draw_chain: ChainElem,
    pub midi_output_device_count: u32,
    pub unk: u32,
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
}

impl Default for Chain {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChainList {
    Calc,
    Draw,
}

struct ChainSlot {
    generation: u32,
    priority: i16,
    callback: Option<ChainCallback>,
    added_callback: Option<ChainAddedCallback>,
    deleted_callback: Option<ChainDeletedCallback>,
    arg: *mut c_void,
    prev: Option<usize>,
    next: Option<usize>,
    list: Option<ChainList>,
}

const SLOT_INDEX_BITS: u32 = 20;
const SLOT_INDEX_MASK: usize = (1 << SLOT_INDEX_BITS) - 1;
const GEN_MASK: u32 = 0xfff;

fn encode_handle(idx: usize, generation: u32) -> *mut ChainElem {
    let raw = (((generation & GEN_MASK) as usize) << SLOT_INDEX_BITS) | ((idx + 1) & SLOT_INDEX_MASK);
    raw as *mut ChainElem
}

fn decode_handle(handle: *mut ChainElem) -> Option<(usize, u32)> {
    let raw = handle as usize;
    let idx = (raw & SLOT_INDEX_MASK).checked_sub(1)?;
    let generation = ((raw >> SLOT_INDEX_BITS) as u32) & GEN_MASK;
    Some((idx, generation))
}

#[derive(Default)]
struct ChainArena {
    slots: Vec<Option<ChainSlot>>,
    generations: Vec<u32>,
    calc_head: Option<usize>,
    draw_head: Option<usize>,
}

impl ChainArena {
    const fn new() -> Self {
        Self {
            slots: Vec::new(),
            generations: Vec::new(),
            calc_head: None,
            draw_head: None,
        }
    }

    fn head(&self, list: ChainList) -> Option<usize> {
        match list {
            ChainList::Calc => self.calc_head,
            ChainList::Draw => self.draw_head,
        }
    }

    fn head_mut(&mut self, list: ChainList) -> &mut Option<usize> {
        match list {
            ChainList::Calc => &mut self.calc_head,
            ChainList::Draw => &mut self.draw_head,
        }
    }

    fn alloc_slot(
        &mut self,
        callback: ChainCallback,
        arg: *mut c_void,
        added: Option<ChainAddedCallback>,
        deleted: Option<ChainDeletedCallback>,
    ) -> *mut ChainElem {
        if let Some(idx) = self.slots.iter().position(Option::is_none) {
            let generation = self.generations[idx].wrapping_add(1) & GEN_MASK;
            self.generations[idx] = generation;
            self.slots[idx] = Some(ChainSlot {
                generation,
                priority: 0,
                callback: Some(callback),
                added_callback: added,
                deleted_callback: deleted,
                arg,
                prev: None,
                next: None,
                list: None,
            });
            encode_handle(idx, generation)
        } else {
            let idx = self.slots.len();
            let generation = 1;
            self.generations.push(generation);
            self.slots.push(Some(ChainSlot {
                generation,
                priority: 0,
                callback: Some(callback),
                added_callback: added,
                deleted_callback: deleted,
                arg,
                prev: None,
                next: None,
                list: None,
            }));
            encode_handle(idx, generation)
        }
    }

    fn resolve_live(&self, handle: *mut ChainElem) -> Option<usize> {
        let (idx, generation) = decode_handle(handle)?;
        let slot = self.slots.get(idx)?.as_ref()?;
        (slot.generation == generation).then_some(idx)
    }

    fn link(
        &mut self,
        list: ChainList,
        handle: *mut ChainElem,
        priority: i32,
    ) -> Option<(Option<ChainAddedCallback>, *mut c_void)> {
        let idx = self.resolve_live(handle)?;
        let prio = priority as i16;
        if let Some(slot) = self.slots[idx].as_mut() {
            slot.priority = prio;
            slot.list = Some(list);
            slot.prev = None;
            slot.next = None;
        }

        let head = self.head(list);
        match head {
            None => {
                *self.head_mut(list) = Some(idx);
            }
            Some(first) => {
                let mut cur = first;
                loop {
                    let (cur_prio, cur_next) = {
                        let s = self.slots[cur].as_ref()?;
                        (s.priority, s.next)
                    };
                    if cur_prio > prio {
                        let prev = self.slots[cur].as_ref()?.prev;
                        if let Some(slot) = self.slots[idx].as_mut() {
                            slot.next = Some(cur);
                            slot.prev = prev;
                        }
                        if let Some(p) = prev {
                            if let Some(ps) = self.slots[p].as_mut() {
                                ps.next = Some(idx);
                            }
                        } else {
                            *self.head_mut(list) = Some(idx);
                        }
                        if let Some(cs) = self.slots[cur].as_mut() {
                            cs.prev = Some(idx);
                        }
                        break;
                    }
                    if let Some(next) = cur_next {
                        cur = next;
                    } else {
                        if let Some(slot) = self.slots[idx].as_mut() {
                            slot.prev = Some(cur);
                            slot.next = None;
                        }
                        if let Some(cs) = self.slots[cur].as_mut() {
                            cs.next = Some(idx);
                        }
                        break;
                    }
                }
            }
        }

        let slot = self.slots[idx].as_mut()?;
        // `Chain::AddToCalcChain` clears addedCallback after calling it;
        // `Chain::AddToDrawChain` leaves it installed (C++ quirk).
        let added = if list == ChainList::Calc {
            slot.added_callback.take()
        } else {
            slot.added_callback
        };
        let arg = slot.arg;
        Some((added, arg))
    }

    fn unlink_and_remove(
        &mut self,
        idx: usize,
    ) -> Option<(Option<ChainDeletedCallback>, *mut c_void)> {
        let slot = self.slots.get_mut(idx)?.take()?;
        if let Some(list) = slot.list {
            if let Some(prev) = slot.prev {
                if let Some(ps) = self.slots.get_mut(prev).and_then(Option::as_mut) {
                    ps.next = slot.next;
                }
            } else if *self.head_mut(list) == Some(idx) {
                *self.head_mut(list) = slot.next;
            }
            if let Some(next) = slot.next
                && let Some(ns) = self.slots.get_mut(next).and_then(Option::as_mut) {
                    ns.prev = slot.prev;
                }
        }
        Some((slot.deleted_callback, slot.arg))
    }

    fn snapshot_list(&self, list: ChainList) -> Vec<*mut ChainElem> {
        let mut out = Vec::new();
        let mut cur = self.head(list);
        while let Some(idx) = cur {
            if let Some(slot) = self.slots.get(idx).and_then(Option::as_ref) {
                out.push(encode_handle(idx, slot.generation));
                cur = slot.next;
            } else {
                break;
            }
        }
        out
    }
}

thread_local! {
    static G_CHAIN_ARENA: RefCell<ChainArena> = const { RefCell::new(ChainArena::new()) };
}

/// Safe facade for the thread-local game chain (`g_Chain`).
#[derive(Clone, Copy, Debug, Default)]
pub struct ChainFacade;

impl ChainFacade {
    #[must_use]
    pub fn create_elem(&self, callback: ChainCallback) -> *mut ChainElem {
        self.create_elem_with(callback, std::ptr::null_mut(), None, None)
    }

    #[must_use]
    pub fn create_elem_with(
        &self,
        callback: ChainCallback,
        arg: *mut c_void,
        added: Option<ChainAddedCallback>,
        deleted: Option<ChainDeletedCallback>,
    ) -> *mut ChainElem {
        G_CHAIN_ARENA.with(|arena| arena.borrow_mut().alloc_slot(callback, arg, added, deleted))
    }

    pub fn add_to_calc_chain(&self, elem: *mut ChainElem, priority: i32) -> ZunResult {
        self.add_to_list(ChainList::Calc, elem, priority)
    }

    pub fn add_to_draw_chain(&self, elem: *mut ChainElem, priority: i32) -> ZunResult {
        self.add_to_list(ChainList::Draw, elem, priority)
    }

    fn add_to_list(&self, list: ChainList, elem: *mut ChainElem, priority: i32) -> ZunResult {
        let cb = G_CHAIN_ARENA.with(|arena| arena.borrow_mut().link(list, elem, priority));
        if let Some((Some(added), arg)) = cb {
            return added(arg);
        }
        ZunResult::ZunSuccess
    }

    pub fn cut(&self, to_remove: *mut ChainElem) {
        let deleted = G_CHAIN_ARENA.with(|arena| {
            let mut a = arena.borrow_mut();
            let idx = a.resolve_live(to_remove)?;
            a.unlink_and_remove(idx)
        });
        if let Some((Some(cb), arg)) = deleted {
            let _ = cb(arg);
        }
    }

    fn run_list(&self, list: ChainList, restartable: bool) -> i32 {
        'restart: loop {
            // `Chain::RunCalcChain` jumps back to `restart`, which resets
            // updateCount to zero before starting over.
            let mut updated_count = 0i32;
            let mut current = G_CHAIN_ARENA.with(|arena| arena.borrow().head(list));
            'walk: while let Some(idx) = current {
                let entry = G_CHAIN_ARENA.with(|arena| {
                    let a = arena.borrow();
                    let slot = a.slots.get(idx)?.as_ref()?;
                    Some((slot.callback, slot.arg, slot.generation))
                });
                let Some((callback, arg, generation)) = entry else {
                    break;
                };
                if let Some(cb) = callback {
                    'execute_again: loop {
                        match cb(arg) {
                            ChainCallbackResult::ContinueAndRemoveJob => {
                                let next = G_CHAIN_ARENA.with(|arena| {
                                    arena
                                        .borrow()
                                        .slots
                                        .get(idx)
                                        .and_then(Option::as_ref)
                                        .and_then(|s| s.next)
                                });
                                self.cut(encode_handle(idx, generation));
                                current = next;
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
                current = G_CHAIN_ARENA.with(|arena| {
                    arena
                        .borrow()
                        .slots
                        .get(idx)
                        .and_then(Option::as_ref)
                        .and_then(|s| s.next)
                });
            }
            return updated_count;
        }
    }

    pub fn run_calc_chain(&self) -> i32 {
        self.run_list(ChainList::Calc, true)
    }

    pub fn run_draw_chain(&self) -> i32 {
        self.run_list(ChainList::Draw, false)
    }

    pub fn release(&self) {
        let snapshot_calc = G_CHAIN_ARENA.with(|arena| arena.borrow().snapshot_list(ChainList::Calc));
        for elem in snapshot_calc {
            self.cut(elem);
        }
        let snapshot_draw = G_CHAIN_ARENA.with(|arena| arena.borrow().snapshot_list(ChainList::Draw));
        for elem in snapshot_draw {
            self.cut(elem);
        }
    }
}

#[must_use]
pub fn func_chain() -> ChainFacade {
    ChainFacade
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        static TEST_SIBLING: Cell<*mut ChainElem> = const { Cell::new(std::ptr::null_mut()) };
        static TEST_DELETED_CALLS: Cell<u32> = const { Cell::new(0) };
    }

    extern "C" fn noop_callback(_arg: *mut c_void) -> ChainCallbackResult {
        ChainCallbackResult::Continue
    }

    extern "C" fn cut_sibling_on_delete(_arg: *mut c_void) -> ZunResult {
        TEST_DELETED_CALLS.with(|c| c.set(c.get() + 1));
        let sibling = TEST_SIBLING.with(Cell::get);
        func_chain().cut(sibling);
        ZunResult::ZunSuccess
    }

    thread_local! {
        static RESTART_CALLS: Cell<u32> = const { Cell::new(0) };
    }

    extern "C" fn restart_second(_arg: *mut c_void) -> ChainCallbackResult {
        let calls = RESTART_CALLS.with(|c| {
            let next = c.get() + 1;
            c.set(next);
            next
        });
        if calls == 2 {
            ChainCallbackResult::RestartFromFirstJob
        } else {
            ChainCallbackResult::Continue
        }
    }

    #[test]
    fn calc_restart_resets_update_count_like_cpp() {
        let chain = func_chain();
        chain.release();
        RESTART_CALLS.with(|c| c.set(0));
        let first = chain.create_elem(restart_second);
        let second = chain.create_elem(restart_second);
        let _ = chain.add_to_calc_chain(first, 1);
        let _ = chain.add_to_calc_chain(second, 2);
        assert_eq!(chain.run_calc_chain(), 2);
        assert_eq!(RESTART_CALLS.with(Cell::get), 4);
        chain.release();
    }

    #[test]
    fn release_skips_siblings_freed_by_earlier_deleted_callback() {
        let chain = func_chain();
        chain.release();
        TEST_DELETED_CALLS.with(|c| c.set(0));

        let sibling = chain.create_elem(noop_callback);
        TEST_SIBLING.with(|s| s.set(sibling));

        let owner = chain.create_elem_with(
            noop_callback,
            std::ptr::null_mut(),
            None,
            Some(cut_sibling_on_delete),
        );

        let _ = chain.add_to_calc_chain(owner, 1);
        let _ = chain.add_to_calc_chain(sibling, 2);

        chain.release();

        assert_eq!(TEST_DELETED_CALLS.with(Cell::get), 1);
        TEST_SIBLING.with(|s| s.set(std::ptr::null_mut()));
    }
}
