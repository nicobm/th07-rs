#![allow(non_snake_case, non_upper_case_globals)]
//! Minimal stand-ins for the DirectSound 8 / WinMM surface used by `zwave.cpp`.
//!
//! The original talks to COM interfaces and to the multimedia I/O API. Keeping
//! small Rust objects with the same method names lets `zwave.rs` follow the C++
//! control flow while remaining buildable without Windows or external crates.
//! The audio hardware itself is of course not emulated: every method records
//! what would have happened with a `// TODO(port):` note and returns the same
//! `HRESULT` the original expects. `mmio_*` is the exception — it works over a
//! fully buffered, in-memory WAVE image so header parsing can be tested.

use crate::compat::{c_void, DWORD, HANDLE, HRESULT, HWND, LONG, LPCTSTR, S_OK, UINT};
use std::ffi::{c_char, CStr};

pub type ULONG = u32;
/// `LPTSTR` is `LPSTR` in the non-unicode build used by the decompilation.
pub type LPTSTR = crate::compat::LPSTR;
pub const E_INVALIDARG: HRESULT = 0x8007_0057u32 as i32;
pub type FOURCC = DWORD;
pub type HPSTR = *mut c_char;
pub type LPWAVEFORMATEX = *mut WAVEFORMATEX;
pub type LPDIRECTSOUND8 = *mut DirectSound8;
pub type LPDIRECTSOUND = LPDIRECTSOUND8;
pub type LPDIRECTSOUNDBUFFER = *mut DirectSoundBuffer;
pub type LPDIRECTSOUNDNOTIFY = *mut DirectSoundNotify;
pub type LPDIRECTSOUND3DBUFFER = *mut DirectSound3DBuffer;

// ---------------------------------------------------------------------------
// HRESULTs not present in compat::win32
// ---------------------------------------------------------------------------
pub const CO_E_NOTINITIALIZED: HRESULT = 0x8004_01F0u32 as i32;
pub const E_OUTOFMEMORY: HRESULT = 0x8007_000Eu32 as i32;
pub const E_NOTIMPL: HRESULT = 0x8000_4001u32 as i32;
pub const E_UNEXPECTED: HRESULT = 0x8000_FFFFu32 as i32;
pub const DSERR_BUFFERLOST: HRESULT = 0x8878_0096u32 as i32;

// ---------------------------------------------------------------------------
// DSound constants
// ---------------------------------------------------------------------------
pub const DSBCAPS_PRIMARYBUFFER: DWORD = 0x0000_0001;
pub const DSBCAPS_LOCSOFTWARE: DWORD = 0x0000_0008;
pub const DSBCAPS_CTRLVOLUME: DWORD = 0x0000_0080;
pub const DSBCAPS_CTRLPOSITIONNOTIFY: DWORD = 0x0000_0100;
pub const DSBCAPS_GLOBALFOCUS: DWORD = 0x0000_8000;
pub const DSBCAPS_GETCURRENTPOSITION2: DWORD = 0x0001_0000;
pub const DSBPLAY_LOOPING: DWORD = 0x0000_0001;
pub const DSBSTATUS_PLAYING: DWORD = 0x0000_0001;
pub const DSBSTATUS_BUFFERLOST: DWORD = 0x0000_0002;

pub const WAVE_FORMAT_PCM: u16 = 1;

// ---------------------------------------------------------------------------
// mmio constants
// ---------------------------------------------------------------------------
pub type MMRESULT = UINT;
pub const MMIO_READ: DWORD = 0x0000_0000;
pub const MMIO_ALLOCBUF: DWORD = 0x0001_0000;
pub const MMIO_FINDCHUNK: DWORD = 0x0000_0010;
pub const SEEK_SET: i32 = 0;
pub const SEEK_CUR: i32 = 1;
pub const SEEK_END: i32 = 2;

pub const MMIOERR_ACCESSDENIED: MMRESULT = crate::compat::mmio_fourcc(b'a', b'c', b'c', 0);
pub const MMIOERR_INVALIDFILE: MMRESULT = crate::compat::mmio_fourcc(b'f', b'i', b'l', 0);
pub const MMIOERR_PATHNOTFOUND: MMRESULT = crate::compat::mmio_fourcc(b'p', b't', b'h', 0);
pub const MMIOERR_SHARINGVIOLATION: MMRESULT = crate::compat::mmio_fourcc(b's', b'h', b'r', 0);
pub const MMIOERR_TOOMANYOPENFILES: MMRESULT = crate::compat::mmio_fourcc(b't', b'o', b'f', 0);
pub const MMIOERR_CANNOTSEEK: MMRESULT = crate::compat::mmio_fourcc(b'c', b's', b'k', 0);

pub const FOURCC_RIFF: FOURCC = crate::compat::mmio_fourcc(b'R', b'I', b'F', b'F');
pub const FOURCC_WAVE: FOURCC = crate::compat::mmio_fourcc(b'W', b'A', b'V', b'E');
pub const FOURCC_FMT: FOURCC = crate::compat::mmio_fourcc(b'f', b'm', b't', b' ');
pub const FOURCC_DATA: FOURCC = crate::compat::mmio_fourcc(b'd', b'a', b't', b'a');

// ---------------------------------------------------------------------------
// FFI-shaped data structures
// ---------------------------------------------------------------------------

/// `GUID` from `guiddef.h`; the field names mirror the Windows definition.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GUID {
    pub Data1: u32,
    pub Data2: u16,
    pub Data3: u16,
    pub Data4: [u8; 8],
}

pub const IID_IDirectSoundNotify: GUID = GUID {
    Data1: 0xB021_0789,
    Data2: 0x8000,
    Data3: 0x11D0,
    Data4: [0xAF, 0x82, 0x00, 0xA0, 0xC9, 0x11, 0xDC, 0x9B],
};
pub const IID_IDirectSound3DBuffer: GUID = GUID {
    Data1: 0x3B59_4124,
    Data2: 0x8E59,
    Data3: 0x11D3,
    Data4: [0xA0, 0x57, 0x00, 0x00, 0xF8, 0x1D, 0xFB, 0x73],
};

/// 14-byte `WAVEFORMAT` from `mmreg.h` (the header uses 1-byte packing).
#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WAVEFORMAT {
    pub wFormatTag: u16,
    pub nChannels: u16,
    pub nSamplesPerSec: DWORD,
    pub nAvgBytesPerSec: DWORD,
    pub nBlockAlign: u16,
}

/// 16-byte `PCMWAVEFORMAT` read by `CWaveFile::ReadMMIO` (packed).
#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PCMWAVEFORMAT {
    pub wf: WAVEFORMAT,
    pub wBitsPerSample: u16,
}

/// 18-byte `WAVEFORMATEX`; variable extra bytes follow `cbSize` (packed).
#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WAVEFORMATEX {
    pub wFormatTag: u16,
    pub nChannels: u16,
    pub nSamplesPerSec: DWORD,
    pub nAvgBytesPerSec: DWORD,
    pub nBlockAlign: u16,
    pub wBitsPerSample: u16,
    pub cbSize: u16,
}

/// `DSBUFFERDESC` from `dsound.h` (8/9-byte aligned, `GUID` last).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct DSBUFFERDESC {
    pub dwSize: DWORD,
    pub dwFlags: DWORD,
    pub dwBufferBytes: DWORD,
    pub dwReserved: DWORD,
    pub lpwfxFormat: LPWAVEFORMATEX,
    pub guid3DAlgorithm: GUID,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct DSBPOSITIONNOTIFY {
    pub dwOffset: DWORD,
    pub hEventNotify: HANDLE,
}

/// `MMCKINFO` from `mmsystem.h`. `cksize` is the (lowercase) decomp spelling.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MMCKINFO {
    pub ckid: FOURCC,
    pub cksize: DWORD,
    pub fccType: FOURCC,
    pub dwDataOffset: LONG,
    pub dwFlags: DWORD,
}

/// `MMIOINFO`: only `wErrorRet`, `pchNext` and `pchEndRead` are used by th07,
/// but the surrounding fields are kept so the structure stays FFI-shaped.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MMIOINFO {
    pub dwFlags: DWORD,
    pub fccIOProc: FOURCC,
    pub pIOProc: *mut c_void,
    pub wErrorRet: MMRESULT,
    pub htask: HANDLE,
    pub cchBuffer: LONG,
    pub pchBuffer: HPSTR,
    pub pchNext: HPSTR,
    pub pchEndRead: HPSTR,
    pub pchEndWrite: HPSTR,
    pub lBufOffset: LONG,
    pub lDiskOffset: LONG,
    pub adwInfo: [DWORD; 3],
    pub dwReserved1: DWORD,
    pub dwReserved2: DWORD,
    pub hmmio: HMMIO,
}

const _: () = assert!(std::mem::size_of::<WAVEFORMAT>() == 14);
const _: () = assert!(std::mem::size_of::<PCMWAVEFORMAT>() == 16);
const _: () = assert!(std::mem::size_of::<WAVEFORMATEX>() == 18);
const _: () = assert!(std::mem::size_of::<GUID>() == 16);

// ---------------------------------------------------------------------------
// mmio stand-in over an in-memory WAVE image
// ---------------------------------------------------------------------------

pub struct MmioFile {
    pub data: Vec<u8>,
    pub pos: usize,
    pub error: MMRESULT,
}

pub type HMMIO = *mut MmioFile;

fn read_u32(data: &[u8], at: usize) -> DWORD {
    DWORD::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

/// `mmioOpen`: loads the whole file so the rest of the MMIO API can be a
/// cursor over a byte slice.
pub fn mmio_open(file_name: LPCTSTR, info: *mut MMIOINFO, _flags: DWORD) -> HMMIO {
    if file_name.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: `file_name` is a null-terminated string supplied by the caller.
    let path = unsafe { CStr::from_ptr(file_name) };
    let path = match path.to_str() {
        Ok(p) => p,
        Err(_) => {
            if !info.is_null() {
                // SAFETY: caller supplied a valid MMIOINFO or null.
                unsafe { (*info).wErrorRet = MMIOERR_PATHNOTFOUND };
            }
            return std::ptr::null_mut();
        }
    };
    match std::fs::read(path) {
        Ok(data) => Box::into_raw(Box::new(MmioFile {
            data,
            pos: 0,
            error: 0,
        })),
        Err(_) => {
            if !info.is_null() {
                // SAFETY: caller supplied a valid MMIOINFO or null.
                unsafe { (*info).wErrorRet = MMIOERR_PATHNOTFOUND };
            }
            std::ptr::null_mut()
        }
    }
}

/// Wraps an in-memory image as an `HMMIO`. Used by the header tests.
#[must_use]
pub fn mmio_open_memory(data: Vec<u8>) -> HMMIO {
    Box::into_raw(Box::new(MmioFile {
        data,
        pos: 0,
        error: 0,
    }))
}

pub fn mmio_close(hmmio: HMMIO, _flags: UINT) -> MMRESULT {
    if hmmio.is_null() {
        return MMIOERR_INVALIDFILE;
    }
    // SAFETY: `hmmio` came from `mmio_open`/`mmio_open_memory`; the caller
    // must not use it again after this call, just like Windows `mmioClose`.
    unsafe { drop(Box::from_raw(hmmio)) };
    0
}

pub fn mmio_read(hmmio: HMMIO, buffer: HPSTR, count: usize) -> LONG {
    if hmmio.is_null() || buffer.is_null() {
        return -1;
    }
    // SAFETY: the handle is live and `count` is clamped to the buffered data.
    unsafe {
        let file = &mut *hmmio;
        let available = file.data.len().saturating_sub(file.pos);
        let n = count.min(available);
        std::ptr::copy_nonoverlapping(file.data.as_ptr().add(file.pos), buffer.cast::<u8>(), n);
        file.pos += n;
        n as LONG
    }
}

pub fn mmio_seek(hmmio: HMMIO, offset: LONG, origin: i32) -> LONG {
    if hmmio.is_null() {
        return -1;
    }
    // SAFETY: the handle is live; only the `pos` field is touched.
    unsafe {
        let file = &mut *hmmio;
        let base = match origin {
            SEEK_SET => 0i64,
            SEEK_CUR => file.pos as i64,
            SEEK_END => file.data.len() as i64,
            _ => return -1,
        };
        let target = base + offset as i64;
        if target < 0 || target as usize > file.data.len() {
            file.error = MMIOERR_CANNOTSEEK;
            return -1;
        }
        file.pos = target as usize;
        file.pos as LONG
    }
}

/// `mmioDescend`: when `flags` has `MMIO_FINDCHUNK`, scans forward for the
/// requested `ckid`; otherwise reads the chunk at the current offset.
pub fn mmio_descend(
    hmmio: HMMIO,
    ckinfo: *mut MMCKINFO,
    parent: *const MMCKINFO,
    flags: UINT,
) -> MMRESULT {
    if hmmio.is_null() || ckinfo.is_null() {
        return MMIOERR_INVALIDFILE;
    }
    // SAFETY: the handle and the caller's MMCKINFO pointers are live for the
    // duration of this call.
    unsafe {
        let file = &mut *hmmio;
        let limit = if parent.is_null() {
            file.data.len()
        } else {
            let p = &*parent;
            (p.dwDataOffset as i64 + p.cksize as i64).clamp(0, file.data.len() as i64) as usize
        };
        let find = (flags & MMIO_FINDCHUNK) != 0;
        let wanted = if find { (*ckinfo).ckid } else { 0 };
        let mut cur = file.pos;

        loop {
            if cur + 8 > limit {
                file.error = MMIOERR_INVALIDFILE;
                return MMIOERR_INVALIDFILE;
            }
            let ckid = read_u32(&file.data, cur);
            let raw_size = read_u32(&file.data, cur + 4);
            let is_riff = ckid == FOURCC_RIFF;
            if is_riff && cur + 12 > limit {
                file.error = MMIOERR_INVALIDFILE;
                return MMIOERR_INVALIDFILE;
            }
            let fccType = if is_riff {
                read_u32(&file.data, cur + 8)
            } else {
                0
            };
            // RIFF's `cksize` includes the four-byte form type; Windows keeps
            // it as-is and sets `dwDataOffset` to the form-type position.
            let cksize = raw_size;
            if !find || ckid == wanted {
                (*ckinfo).ckid = ckid;
                (*ckinfo).cksize = cksize;
                (*ckinfo).fccType = fccType;
                // Matches Windows: dwDataOffset points just past ckid+cksize.
                (*ckinfo).dwDataOffset = (cur + 8) as LONG;
                (*ckinfo).dwFlags = 0;
                // A RIFF chunk's payload starts after the four-byte form type;
                // Windows leaves the cursor there so FINDCHUNK scans chunks.
                file.pos = cur + if is_riff { 12 } else { 8 };
                return 0;
            }
            let next = cur + 8 + cksize as usize + (cksize as usize & 1);
            if next <= cur {
                file.error = MMIOERR_INVALIDFILE;
                return MMIOERR_INVALIDFILE;
            }
            cur = next;
        }
    }
}

pub fn mmio_ascend(hmmio: HMMIO, ckinfo: *mut MMCKINFO, _flags: UINT) -> MMRESULT {
    if hmmio.is_null() || ckinfo.is_null() {
        return MMIOERR_INVALIDFILE;
    }
    // SAFETY: the handle is live; we only move the cursor.
    unsafe {
        let file = &mut *hmmio;
        let end = (*ckinfo).dwDataOffset as i64 + (*ckinfo).cksize as i64;
        if end < 0 || end as usize > file.data.len() {
            return MMIOERR_CANNOTSEEK;
        }
        file.pos = end as usize;
    }
    0
}

pub fn mmio_get_info(hmmio: HMMIO, info: *mut MMIOINFO, _flags: UINT) -> MMRESULT {
    if hmmio.is_null() || info.is_null() {
        return MMIOERR_INVALIDFILE;
    }
    // SAFETY: the handle is live and the data Vec is heap allocated, so the
    // raw pointers stay valid until the handle is closed.
    unsafe {
        let file = &mut *hmmio;
        let base = file.data.as_mut_ptr();
        (*info).cchBuffer = file.data.len() as LONG;
        (*info).pchBuffer = base.cast::<c_char>();
        (*info).pchNext = base.add(file.pos).cast::<c_char>();
        (*info).pchEndRead = base.add(file.data.len()).cast::<c_char>();
        (*info).pchEndWrite = base.add(file.data.len()).cast::<c_char>();
        (*info).hmmio = hmmio;
    }
    0
}

pub fn mmio_set_info(hmmio: HMMIO, info: *mut MMIOINFO, _flags: UINT) -> MMRESULT {
    if hmmio.is_null() || info.is_null() {
        return MMIOERR_INVALIDFILE;
    }
    // SAFETY: `pchNext` was produced by `mmio_get_info` for this handle.
    unsafe {
        let file = &mut *hmmio;
        let used = (*info).pchNext.offset_from((*info).pchBuffer);
        if used < 0 || used as usize > file.data.len() {
            return MMIOERR_CANNOTSEEK;
        }
        file.pos = used as usize;
    }
    0
}

/// The buffered image is complete, so there is nothing to refill. `pchNext`
/// stays where it was; callers still detect end-of-data as in the original.
pub fn mmio_advance(hmmio: HMMIO, _info: *mut MMIOINFO, _flags: UINT) -> MMRESULT {
    if hmmio.is_null() {
        return MMIOERR_INVALIDFILE;
    }
    // SAFETY: the handle is live; only `pos` is read.
    let at_end = unsafe { (*hmmio).pos >= (*hmmio).data.len() };
    if at_end {
        MMIOERR_CANNOTSEEK
    } else {
        0
    }
}

// ---------------------------------------------------------------------------
// DirectSound COM shims
// ---------------------------------------------------------------------------

/// Allocates `new LPDIRECTSOUNDBUFFER[n]`-style storage for the buffer array.
#[must_use]
pub fn alloc_buffer_array(n: usize) -> *mut LPDIRECTSOUNDBUFFER {
    let mut v = vec![std::ptr::null_mut(); n].into_boxed_slice();
    let ptr = v.as_mut_ptr();
    std::mem::forget(v);
    ptr
}

/// Frees storage returned by [`alloc_buffer_array`].
pub fn free_buffer_array(ptr: *mut LPDIRECTSOUNDBUFFER, n: usize) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: `ptr` was produced by `alloc_buffer_array` with the same length.
    unsafe { drop(Box::from_raw(std::slice::from_raw_parts_mut(ptr, n))) }
}

/// `SAFE_RELEASE` / `SAFE_DELETE` for shim objects created with `Box::into_raw`.
pub fn safe_release<T>(pp: &mut *mut T) {
    if !(*pp).is_null() {
        // SAFETY: every shim interface pointer is produced by `Box::into_raw`
        // inside this module (or is a caller-owned object handed to the
        // matching `Box::from_raw` drop in `zwave.rs`).
        unsafe { drop(Box::from_raw(*pp)) };
        *pp = std::ptr::null_mut();
    }
}

/// `SAFE_DELETE` spelling used for `CWaveFile`/`CSound` owned by the C++ code.
pub fn safe_delete<T>(pp: &mut *mut T) {
    safe_release(pp);
}

#[must_use]
pub fn direct_sound_create8(
    _device: *const GUID,
    out: *mut LPDIRECTSOUND8,
    _outer: *mut c_void,
) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // TODO(port): no audio device; just hand back an inert interface.
    unsafe { *out = Box::into_raw(Box::new(DirectSound8)) };
    S_OK
}

pub struct DirectSound8;

impl DirectSound8 {
    // TODO(port): cooperative level has no meaning without a real device.
    pub fn SetCooperativeLevel(&mut self, _hWnd: HWND, _dwLevel: DWORD) -> HRESULT {
        S_OK
    }

    pub fn CreateSoundBuffer(
        &mut self,
        dsbd: *const DSBUFFERDESC,
        out: *mut LPDIRECTSOUNDBUFFER,
        _reserved: *mut c_void,
    ) -> HRESULT {
        if dsbd.is_null() || out.is_null() {
            return E_INVALIDARG;
        }
        // TODO(port): real DSound validates the format, alignment and caps.
        // Here we only size the backing buffer.
        unsafe {
            let size = (*dsbd).dwBufferBytes as usize;
            *out = Box::into_raw(Box::new(DirectSoundBuffer {
                data: vec![0u8; size],
            }));
        }
        S_OK
    }

    pub fn DuplicateSoundBuffer(
        &mut self,
        src: LPDIRECTSOUNDBUFFER,
        out: *mut LPDIRECTSOUNDBUFFER,
    ) -> HRESULT {
        if out.is_null() {
            return E_INVALIDARG;
        }
        // TODO(port): a real duplicate shares the buffer memory; copying the
        // initial contents is enough for the game's read-only use.
        unsafe {
            let data = if src.is_null() {
                Vec::new()
            } else {
                (*src).data.clone()
            };
            *out = Box::into_raw(Box::new(DirectSoundBuffer { data }));
        }
        S_OK
    }
}

pub struct DirectSoundBuffer {
    /// Backing store handed out by `Lock`.
    pub data: Vec<u8>,
}

impl DirectSoundBuffer {
    // TODO(port): SetFormat is a no-op; the format is remembered in `wfx`.
    pub fn SetFormat(&mut self, _pwfx: *const WAVEFORMATEX) -> HRESULT {
        S_OK
    }

    pub fn Lock(
        &mut self,
        dwOffset: DWORD,
        dwSize: DWORD,
        ppvAudioPtr1: *mut *mut c_void,
        pdwAudioBytes1: *mut DWORD,
        ppvAudioPtr2: *mut *mut c_void,
        pdwAudioBytes2: *mut DWORD,
        _dwFlags: DWORD,
    ) -> HRESULT {
        // TODO(port): real locking wraps the circular buffer and may return a
        // second region. Our whole buffer is contiguous in memory.
        unsafe {
            let start = (dwOffset as usize).min(self.data.len());
            let n = (dwSize as usize).min(self.data.len() - start);
            if !ppvAudioPtr1.is_null() {
                *ppvAudioPtr1 = self.data.as_mut_ptr().add(start).cast::<c_void>();
            }
            if !pdwAudioBytes1.is_null() {
                *pdwAudioBytes1 = n as DWORD;
            }
            if !ppvAudioPtr2.is_null() {
                *ppvAudioPtr2 = std::ptr::null_mut();
            }
            if !pdwAudioBytes2.is_null() {
                *pdwAudioBytes2 = 0;
            }
        }
        S_OK
    }

    // TODO(port): no real lock to release.
    pub fn Unlock(
        &mut self,
        _pvAudioPtr1: *mut c_void,
        _dwAudioBytes1: DWORD,
        _pvAudioPtr2: *mut c_void,
        _dwAudioBytes2: DWORD,
    ) -> HRESULT {
        S_OK
    }

    // TODO(port): buffers never get lost in the shim, so status is always 0.
    pub fn GetStatus(&mut self, lpdwStatus: *mut DWORD) -> HRESULT {
        if !lpdwStatus.is_null() {
            // SAFETY: caller supplied a valid out pointer.
            unsafe { *lpdwStatus = 0 };
        }
        S_OK
    }

    pub fn Restore(&mut self) -> HRESULT {
        S_OK
    }

    // TODO(port): playback position is not tracked.
    pub fn SetCurrentPosition(&mut self, _dwNewPosition: DWORD) -> HRESULT {
        S_OK
    }

    pub fn Play(&mut self, _dwReserved1: DWORD, _dwPriority: DWORD, _dwFlags: DWORD) -> HRESULT {
        // TODO(port): no device, so playback is a no-op but succeeds.
        S_OK
    }

    pub fn Stop(&mut self) -> HRESULT {
        S_OK
    }

    pub fn SetVolume(&mut self, _lVolume: i32) -> HRESULT {
        // TODO(port): volume is not applied without a device.
        S_OK
    }

    pub fn GetCurrentPosition(
        &mut self,
        lpdwCurrent: *mut DWORD,
        lpdwWrite: *mut DWORD,
    ) -> HRESULT {
        // TODO(port): always report position 0.
        unsafe {
            if !lpdwCurrent.is_null() {
                *lpdwCurrent = 0;
            }
            if !lpdwWrite.is_null() {
                *lpdwWrite = 0;
            }
        }
        S_OK
    }

    pub fn QueryInterface(&mut self, riid: GUID, ppvObj: *mut *mut c_void) -> HRESULT {
        if ppvObj.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: `ppvObj` is a valid out parameter supplied by the caller.
        unsafe {
            if riid == IID_IDirectSoundNotify {
                *ppvObj = Box::into_raw(Box::new(DirectSoundNotify)).cast::<c_void>();
            } else if riid == IID_IDirectSound3DBuffer {
                *ppvObj = Box::into_raw(Box::new(DirectSound3DBuffer)).cast::<c_void>();
            } else {
                *ppvObj = std::ptr::null_mut();
                return E_NOTIMPLEMENTED;
            }
        }
        S_OK
    }
}

/// `E_NOINTERFACE`, returned by `QueryInterface` for unknown IIDs.
const E_NOTIMPLEMENTED: HRESULT = 0x8000_4002u32 as i32;

pub struct DirectSoundNotify;

impl DirectSoundNotify {
    // TODO(port): notification events are never signalled without a device.
    pub fn SetNotificationPositions(
        &mut self,
        _cPositions: DWORD,
        _apositionNotify: *const DSBPOSITIONNOTIFY,
    ) -> HRESULT {
        S_OK
    }
}

pub struct DirectSound3DBuffer;
