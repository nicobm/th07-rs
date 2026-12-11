//! The subset of Win32 used by th06. Non-Windows builds use std-backed
//! equivalents so the game logic can be compiled and tested anywhere.

pub use std::ffi::c_void;
use std::ffi::{c_char, c_int, c_long};

pub type BOOL = c_int;
pub type BYTE = u8;
pub type WORD = u16;
pub type DWORD = u32;
pub type LONG = c_long;
pub type UINT = u32;
pub type HRESULT = i32;
pub type HANDLE = *mut c_void;
pub type HWND = *mut c_void;
pub type HINSTANCE = *mut c_void;
pub type HDC = *mut c_void;
pub type LPARAM = isize;
pub type WPARAM = usize;
pub type LRESULT = isize;
pub type LPSTR = *mut c_char;
pub type LPCTSTR = *const c_char;

pub const TRUE: BOOL = 1;
pub const FALSE: BOOL = 0;
pub const NULL: *mut c_void = std::ptr::null_mut();
pub const INVALID_HANDLE_VALUE: HANDLE = !0usize as *mut c_void;
pub const EOF: i32 = -1;

pub const GENERIC_READ: DWORD = 0x8000_0000;
pub const GENERIC_WRITE: DWORD = 0x4000_0000;
pub const FILE_SHARE_READ: DWORD = 0x0000_0001;
pub const FILE_SHARE_WRITE: DWORD = 0x0000_0002;
pub const CREATE_ALWAYS: DWORD = 2;
pub const OPEN_EXISTING: DWORD = 3;
pub const FILE_ATTRIBUTE_NORMAL: DWORD = 0x80;
pub const FILE_BEGIN: DWORD = 0;
pub const FILE_CURRENT: DWORD = 1;
pub const FILE_END: DWORD = 2;
pub const MAX_PATH: usize = 260;

pub const MB_ICONERROR: UINT = 0x10;
pub const PM_REMOVE: UINT = 0x0001;
pub const SPI_GETSCREENSAVEACTIVE: UINT = 0x0010;
pub const SPI_GETLOWPOWERACTIVE: UINT = 0x0053;
pub const SPI_GETPOWEROFFACTIVE: UINT = 0x0014;
pub const SPI_SETSCREENSAVEACTIVE: UINT = 0x0011;
pub const SPI_SETLOWPOWERACTIVE: UINT = 0x0055;
pub const SPI_SETPOWEROFFACTIVE: UINT = 0x0015;
pub const SPIF_SENDCHANGE: UINT = 0x0002;

pub const S_OK: HRESULT = 0;
pub const S_FALSE: HRESULT = 1;
pub const E_FAIL: HRESULT = 0x8000_4005u32 as i32;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct POINT {
    pub x: LONG,
    pub y: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct RECT {
    pub left: LONG,
    pub top: LONG,
    pub right: LONG,
    pub bottom: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[expect(non_snake_case, reason = "Win32 SDK field names are kept verbatim")]
pub struct FILETIME {
    pub dwLowDateTime: DWORD,
    pub dwHighDateTime: DWORD,
}

pub type LPFILETIME = *mut FILETIME;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
#[expect(non_snake_case, reason = "Win32 SDK field names are kept verbatim")]
pub struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt: POINT,
}

/// `mmioFOURCC('P', 'B', 'G', '3')`
#[must_use]
pub const fn mmio_fourcc(a: u8, b: u8, c: u8, d: u8) -> DWORD {
    (a as DWORD) | ((b as DWORD) << 8) | ((c as DWORD) << 16) | ((d as DWORD) << 24)
}

pub const PBG3_MAGIC: DWORD = mmio_fourcc(b'P', b'B', b'G', b'3');
pub const PBG_EOF: i32 = -1;

/// `HIWORD`/`LOWORD`, used by the window procedure and the MIDI code.
#[must_use]
pub const fn hiword(x: DWORD) -> WORD {
    (x >> 16) as WORD
}
#[must_use]
pub const fn loword(x: DWORD) -> WORD {
    x as WORD
}

#[must_use]
pub fn succeeded(hr: HRESULT) -> bool {
    hr >= 0
}
#[must_use]
pub fn failed(hr: HRESULT) -> bool {
    hr < 0
}
