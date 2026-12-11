#![allow(non_snake_case)]
//! `src/zwave.hpp` / `src/zwave.cpp` — Microsoft's DirectSound framework as
//! used by th07 (`CSoundManager`, `CSound`, `CStreamingSound`, `CWaveFile`).
//!
//! Class/struct names, field order and control flow follow the C++ source.
//! COM calls go through the inert objects in [`crate::audio::dsound_shim`].

use crate::audio::dsound_shim::*;
use crate::compat::{
    c_void, failed, mmio_fourcc, BOOL, DWORD, E_FAIL, FALSE, HANDLE, HRESULT, HWND, LONG, S_FALSE,
    S_OK, TRUE,
};
use std::ffi::c_char;
use std::ptr::{null, null_mut};

pub const WAVEFILE_READ: DWORD = 1;
pub const WAVEFILE_WRITE: DWORD = 2;

/// `DSUtil_StopSound(s)`
pub fn DSUtil_StopSound(s: *mut CSound) {
    if !s.is_null() {
        // SAFETY: the caller owns a live `CSound` or passes null.
        unsafe { (*s).Stop() };
    }
}

/// `DSUtil_PlaySound(s)`
pub fn DSUtil_PlaySound(s: *mut CSound) {
    if !s.is_null() {
        // SAFETY: the caller owns a live `CSound` or passes null.
        unsafe { (*s).Play(0, 0) };
    }
}

/// `DSUtil_PlaySoundLooping(s)`
pub fn DSUtil_PlaySoundLooping(s: *mut CSound) {
    if !s.is_null() {
        // SAFETY: the caller owns a live `CSound` or passes null.
        unsafe { (*s).Play(0, DSBPLAY_LOOPING) };
    }
}

/// `DXTRACE_ERR` only emits a debug message and then returns the HRESULT.
fn dxtrace_err(name: &str, hr: HRESULT) -> HRESULT {
    crate::debug_print!("DXTRACE_ERR({name}) failed: {hr:#x}");
    hr
}

fn dxtrace_err_no_msgbox(name: &str, hr: HRESULT) -> HRESULT {
    crate::debug_print!("DXTRACE_ERR_NOMSGBOX({name}) failed: {hr:#x}");
    hr
}

fn rand() -> i32 {
    // TODO(port): MSVCRT `rand()`. A tiny LCG keeps GetFreeBuffer's fallback
    // deterministic without depending on a crt or an external crate.
    use std::sync::atomic::{AtomicU32, Ordering};
    static STATE: AtomicU32 = AtomicU32::new(1);
    let state = STATE.load(Ordering::Relaxed);
    STATE.store(
        state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223),
        Ordering::Relaxed,
    );
    ((state >> 16) & 0x7fff) as i32
}

// ---------------------------------------------------------------------------
// WAV header parsing helpers
// ---------------------------------------------------------------------------

fn read_u32_le(bytes: &[u8], at: usize) -> DWORD {
    DWORD::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn read_u16_le(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

/// Parses the `sizeof(PCMWAVEFORMAT)` (16) bytes read from a `fmt ` chunk.
#[must_use]
pub fn parse_pcm_wave_format(raw: &[u8]) -> Option<PCMWAVEFORMAT> {
    if raw.len() < std::mem::size_of::<PCMWAVEFORMAT>() {
        return None;
    }
    Some(PCMWAVEFORMAT {
        wf: WAVEFORMAT {
            wFormatTag: read_u16_le(raw, 0),
            nChannels: read_u16_le(raw, 2),
            nSamplesPerSec: read_u32_le(raw, 4),
            nAvgBytesPerSec: read_u32_le(raw, 8),
            nBlockAlign: read_u16_le(raw, 12),
        },
        wBitsPerSample: read_u16_le(raw, 14),
    })
}

/// The result of scanning a complete in-memory RIFF/WAVE image for `fmt `.
#[derive(Debug)]
pub struct WaveFmt<'a> {
    pub pcm: PCMWAVEFORMAT,
    /// Bytes after the 16-byte `PCMWAVEFORMAT` (the `cbSize` word is excluded).
    pub extra: &'a [u8],
}

/// Mirrors the checks in `CWaveFile::ReadMMIO` without going through `mmio`:
/// verifies the RIFF/WAVE header, finds `fmt ` and decodes its `cbSize` tail.
#[must_use]
pub fn parse_wave_fmt_chunk(bytes: &[u8]) -> Option<WaveFmt<'_>> {
    if bytes.len() < 12
        || read_u32_le(bytes, 0) != FOURCC_RIFF
        || read_u32_le(bytes, 8) != FOURCC_WAVE
    {
        return None;
    }
    let end = (8u64 + read_u32_le(bytes, 4) as u64).min(bytes.len() as u64) as usize;
    let mut pos = 12usize;
    while pos + 8 <= end {
        let ckid = read_u32_le(bytes, pos);
        let size = read_u32_le(bytes, pos + 4) as usize;
        let data = pos + 8;
        if data + size > end {
            return None;
        }
        if ckid == FOURCC_FMT {
            let chunk = &bytes[data..data + size];
            let pcm = parse_pcm_wave_format(chunk)?;
            let extra = if pcm.wf.wFormatTag == WAVE_FORMAT_PCM {
                &chunk[16..16]
            } else {
                if chunk.len() < 18 {
                    return None;
                }
                let cb = read_u16_le(chunk, 16) as usize;
                if chunk.len() < 18 + cb {
                    return None;
                }
                &chunk[18..18 + cb]
            };
            return Some(WaveFmt { pcm, extra });
        }
        pos = data + size + (size & 1);
    }
    None
}

/// The `new CHAR[sizeof(WAVEFORMATEX) + cbExtraBytes]` allocation from
/// `ReadMMIO`. Free it with [`free_waveformatex`].
#[must_use]
pub fn alloc_waveformatex(pcm: &PCMWAVEFORMAT, extra: &[u8]) -> *mut WAVEFORMATEX {
    let total = std::mem::size_of::<WAVEFORMATEX>() + extra.len();
    let mut bytes = vec![0u8; total];
    let wfx = WAVEFORMATEX {
        wFormatTag: pcm.wf.wFormatTag,
        nChannels: pcm.wf.nChannels,
        nSamplesPerSec: pcm.wf.nSamplesPerSec,
        nAvgBytesPerSec: pcm.wf.nAvgBytesPerSec,
        nBlockAlign: pcm.wf.nBlockAlign,
        wBitsPerSample: pcm.wBitsPerSample,
        cbSize: extra.len() as u16,
    };
    // SAFETY: `bytes` is at least `size_of::<WAVEFORMATEX>()` long.
    unsafe {
        std::ptr::write(bytes.as_mut_ptr().cast::<WAVEFORMATEX>(), wfx);
        if !extra.is_empty() {
            let tail = bytes.as_mut_ptr().add(std::mem::size_of::<WAVEFORMATEX>());
            std::ptr::copy_nonoverlapping(extra.as_ptr(), tail, extra.len());
        }
    }
    let ptr = bytes.as_mut_ptr();
    std::mem::forget(bytes);
    ptr.cast::<WAVEFORMATEX>()
}

/// Frees an allocation made by [`alloc_waveformatex`].
pub fn free_waveformatex(p: *mut WAVEFORMATEX) {
    if p.is_null() {
        return;
    }
    // SAFETY: `p` came from `alloc_waveformatex`; its `cbSize` gives back the
    // same `Vec<u8>` length that was leaked there.
    unsafe {
        let len = std::mem::size_of::<WAVEFORMATEX>() + (*p).cbSize as usize;
        drop(Vec::from_raw_parts(p.cast::<u8>(), len, len));
    }
}

// ---------------------------------------------------------------------------
// class CSoundManager
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct CSoundManager {
    pub m_pDS: LPDIRECTSOUND8,
}

impl Default for CSoundManager {
    fn default() -> Self {
        Self::new()
    }
}

impl CSoundManager {
    #[must_use]
    pub const fn new() -> Self {
        Self { m_pDS: null_mut() }
    }

    pub fn Initialize(
        &mut self,
        hWnd: HWND,
        dwCoopLevel: DWORD,
        dwPrimaryChannels: DWORD,
        dwPrimaryFreq: DWORD,
        dwPrimaryBitRate: DWORD,
    ) -> HRESULT {
        let mut hr;

        safe_release(&mut self.m_pDS);

        // TODO(port): DirectSoundCreate8 no longer opens a device.
        hr = direct_sound_create8(null(), &mut self.m_pDS, null_mut());
        if failed(hr) {
            return dxtrace_err("DirectSoundCreate8", hr);
        }

        // SAFETY: `m_pDS` was just created above (or the call returned early).
        hr = unsafe { (*self.m_pDS).SetCooperativeLevel(hWnd, dwCoopLevel) };
        if failed(hr) {
            return dxtrace_err("SetCooperativeLevel", hr);
        }

        // The original discards this HRESULT and always reports S_OK.
        self.SetPrimaryBufferFormat(dwPrimaryChannels, dwPrimaryFreq, dwPrimaryBitRate);

        S_OK
    }

    #[must_use]
    pub fn GetDirectSound(&self) -> LPDIRECTSOUND {
        self.m_pDS
    }

    pub fn SetPrimaryBufferFormat(
        &mut self,
        dwPrimaryChannels: DWORD,
        dwPrimaryFreq: DWORD,
        dwPrimaryBitRate: DWORD,
    ) -> HRESULT {
        let mut pDSBPrimary: LPDIRECTSOUNDBUFFER = null_mut();

        if self.m_pDS.is_null() {
            return CO_E_NOTINITIALIZED;
        }

        let mut dsbd = DSBUFFERDESC::default();
        dsbd.dwSize = std::mem::size_of::<DSBUFFERDESC>() as DWORD;
        dsbd.dwFlags = DSBCAPS_PRIMARYBUFFER;
        dsbd.dwBufferBytes = 0;
        dsbd.lpwfxFormat = null_mut();

        // SAFETY: `m_pDS` is non-null and `pDSBPrimary` is a valid out param.
        let hr = unsafe { (*self.m_pDS).CreateSoundBuffer(&dsbd, &mut pDSBPrimary, null_mut()) };
        if failed(hr) {
            return dxtrace_err("CreateSoundBuffer", hr);
        }

        let mut wfx = WAVEFORMATEX::default();
        wfx.wFormatTag = WAVE_FORMAT_PCM;
        wfx.nChannels = dwPrimaryChannels as u16;
        wfx.nSamplesPerSec = dwPrimaryFreq;
        wfx.wBitsPerSample = dwPrimaryBitRate as u16;
        wfx.nBlockAlign = wfx.wBitsPerSample / 8 * wfx.nChannels;
        wfx.nAvgBytesPerSec = wfx.nSamplesPerSec * wfx.nBlockAlign as DWORD;

        // SAFETY: the primary buffer was created just above and is still live.
        let hr = unsafe { (*pDSBPrimary).SetFormat(&wfx) };
        if failed(hr) {
            return dxtrace_err("SetFormat", hr);
        }

        safe_release(&mut pDSBPrimary);

        S_OK
    }

    pub fn Create(
        &mut self,
        ppSound: *mut *mut CSound,
        strWaveFileName: LPTSTR,
        dwCreationFlags: DWORD,
        guid3DAlgorithm: GUID,
        dwNumBuffers: DWORD,
    ) -> HRESULT {
        let count = dwNumBuffers as usize;
        let apDSBuffer = alloc_buffer_array(count);
        let pWaveFile = Box::into_raw(Box::new(CWaveFile::new()));

        // SAFETY: the wave file object was just allocated and the file name is
        // supplied by the caller (null is handled by `CWaveFile::Open`).
        unsafe { (*pWaveFile).Open(strWaveFileName, null_mut(), WAVEFILE_READ) };
        let dwDSBufferSize = unsafe { (*pWaveFile).GetSize() };

        let mut dsbd = DSBUFFERDESC::default();
        dsbd.dwSize = std::mem::size_of::<DSBUFFERDESC>() as DWORD;
        dsbd.dwFlags = dwCreationFlags;
        dsbd.dwBufferBytes = dwDSBufferSize;
        dsbd.guid3DAlgorithm = guid3DAlgorithm;
        // SAFETY: `pWaveFile` is live and `Open` may have filled `m_pwfx`.
        dsbd.lpwfxFormat = unsafe { (*pWaveFile).m_pwfx };

        // SAFETY: `m_pDS` is assumed live just like the original; the temporary
        // array owns the returned interface pointers until CSound copies them.
        unsafe {
            let ds = &mut *self.m_pDS;
            ds.CreateSoundBuffer(&dsbd, apDSBuffer, null_mut());
            for i in 1..count {
                ds.DuplicateSoundBuffer(*apDSBuffer, apDSBuffer.add(i));
            }
            *ppSound = Box::into_raw(Box::new(CSound::new(
                apDSBuffer,
                dwDSBufferSize,
                dwNumBuffers,
                pWaveFile,
            )));
        }
        free_buffer_array(apDSBuffer, count);

        S_OK
    }

    pub fn CreateFromMemory(
        &mut self,
        ppSound: *mut *mut CSound,
        pbData: *mut u8,
        ulDataSize: ULONG,
        pwfx: LPWAVEFORMATEX,
        dwCreationFlags: DWORD,
        guid3DAlgorithm: GUID,
        dwNumBuffers: DWORD,
    ) -> HRESULT {
        let count = dwNumBuffers as usize;
        let apDSBuffer = alloc_buffer_array(count);
        let pWaveFile = Box::into_raw(Box::new(CWaveFile::new()));

        // SAFETY: `pbData`/`pwfx` are supplied by the caller and must remain
        // valid for the lifetime of the returned CSound, as in the original.
        unsafe { (*pWaveFile).OpenFromMemory(pbData, ulDataSize, pwfx, WAVEFILE_READ) };

        let mut dsbd = DSBUFFERDESC::default();
        dsbd.dwSize = std::mem::size_of::<DSBUFFERDESC>() as DWORD;
        dsbd.dwFlags = dwCreationFlags;
        dsbd.dwBufferBytes = ulDataSize;
        dsbd.guid3DAlgorithm = guid3DAlgorithm;
        dsbd.lpwfxFormat = pwfx;

        // SAFETY: see `Create`; the array is transferred to `CSound::new`.
        unsafe {
            let ds = &mut *self.m_pDS;
            ds.CreateSoundBuffer(&dsbd, apDSBuffer, null_mut());
            for i in 1..count {
                ds.DuplicateSoundBuffer(*apDSBuffer, apDSBuffer.add(i));
            }
            *ppSound = Box::into_raw(Box::new(CSound::new(
                apDSBuffer,
                ulDataSize,
                dwNumBuffers,
                pWaveFile,
            )));
        }
        free_buffer_array(apDSBuffer, count);

        S_OK
    }

    pub fn CreateStreaming(
        &mut self,
        ppStreamingSound: *mut *mut CStreamingSound,
        strWaveFileName: LPTSTR,
        dwCreationFlags: DWORD,
        guid3DAlgorithm: GUID,
        dwNotifyCount: DWORD,
        dwNotifySize: DWORD,
        hNotifyEvent: HANDLE,
    ) -> HRESULT {
        if self.m_pDS.is_null() {
            return CO_E_NOTINITIALIZED;
        }

        let mut pDSBuffer: LPDIRECTSOUNDBUFFER = null_mut();
        let mut pDSNotify: LPDIRECTSOUNDNOTIFY = null_mut();
        let mut pWaveFile = Box::into_raw(Box::new(CWaveFile::new()));
        let count = dwNotifyCount as usize;
        let mut aPosNotify: Vec<DSBPOSITIONNOTIFY> = Vec::new();
        let hr;

        // SAFETY: freshly allocated wave file; the caller's file name may be null.
        unsafe { (*pWaveFile).Open(strWaveFileName, null_mut(), WAVEFILE_READ) };

        let dwDSBufferSize = dwNotifySize * dwNotifyCount;

        let mut dsbd = DSBUFFERDESC::default();
        dsbd.dwSize = std::mem::size_of::<DSBUFFERDESC>() as DWORD;
        dsbd.dwFlags = dwCreationFlags
            | DSBCAPS_CTRLPOSITIONNOTIFY
            | DSBCAPS_GLOBALFOCUS
            | DSBCAPS_GETCURRENTPOSITION2
            | DSBCAPS_CTRLVOLUME
            | DSBCAPS_LOCSOFTWARE;
        dsbd.dwBufferBytes = dwDSBufferSize;
        dsbd.guid3DAlgorithm = guid3DAlgorithm;
        // SAFETY: `pWaveFile` is live.
        dsbd.lpwfxFormat = unsafe { (*pWaveFile).m_pwfx };

        // SAFETY: `m_pDS` is non-null (checked above); out params are locals.
        let create_hr =
            unsafe { (*self.m_pDS).CreateSoundBuffer(&dsbd, &mut pDSBuffer, null_mut()) };
        if failed(create_hr) {
            safe_delete(&mut pWaveFile);
            return E_FAIL;
        }

        // SAFETY: `pDSBuffer` was just created; QueryInterface writes a shim
        // pointer through the void** out parameter.
        let qi_hr = unsafe {
            (*pDSBuffer).QueryInterface(
                IID_IDirectSoundNotify,
                (&mut pDSNotify as *mut LPDIRECTSOUNDNOTIFY).cast::<*mut c_void>(),
            )
        };
        if failed(qi_hr) {
            safe_release(&mut pDSBuffer);
            safe_delete(&mut pWaveFile);
            return E_FAIL;
        }

        if aPosNotify.try_reserve_exact(count).is_err() {
            safe_release(&mut pDSNotify);
            safe_release(&mut pDSBuffer);
            safe_delete(&mut pWaveFile);
            return E_OUTOFMEMORY;
        }
        for i in 0..count {
            aPosNotify.push(DSBPOSITIONNOTIFY {
                dwOffset: (dwNotifySize * i as DWORD) + dwNotifySize - 1,
                hEventNotify: hNotifyEvent,
            });
        }

        // SAFETY: `pDSNotify` is live and `aPosNotify` has `count` entries.
        hr = unsafe { (*pDSNotify).SetNotificationPositions(dwNotifyCount, aPosNotify.as_ptr()) };
        if failed(hr) {
            safe_release(&mut pDSNotify);
            aPosNotify.clear();
            safe_release(&mut pDSBuffer);
            safe_delete(&mut pWaveFile);
            return E_FAIL;
        }

        safe_release(&mut pDSNotify);
        aPosNotify.clear();

        // SAFETY: `CStreamingSound::new` takes over `pDSBuffer` and `pWaveFile`.
        unsafe {
            *ppStreamingSound = Box::into_raw(Box::new(CStreamingSound::new(
                pDSBuffer,
                dwDSBufferSize,
                pWaveFile,
                dwNotifySize,
            )));
        }

        S_OK
    }
}

impl Drop for CSoundManager {
    fn drop(&mut self) {
        safe_release(&mut self.m_pDS);
    }
}

// ---------------------------------------------------------------------------
// class CSound
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct CSound {
    pub m_apDSBuffer: *mut LPDIRECTSOUNDBUFFER,
    pub m_dwDSBufferSize: DWORD,
    pub m_pWaveFile: *mut CWaveFile,
    pub m_dwNumBuffers: DWORD,

    // th07 extensions for fadeout
    pub m_dwCurFadeoutProgress: i32,
    pub m_dwTotalFadeout: i32,
    pub m_dwIsFadingOut: BOOL,
}

impl CSound {
    #[must_use]
    pub fn new(
        apDSBuffer: *mut LPDIRECTSOUNDBUFFER,
        dwDSBufferSize: DWORD,
        dwNumBuffers: DWORD,
        pWaveFile: *mut CWaveFile,
    ) -> Self {
        let count = dwNumBuffers as usize;
        let m_apDSBuffer = alloc_buffer_array(count);
        // SAFETY: the caller supplies an array of at least `dwNumBuffers`
        // interface pointers; our freshly allocated array has the same size.
        unsafe {
            for i in 0..count {
                *m_apDSBuffer.add(i) = *apDSBuffer.add(i);
            }
        }

        let mut sound = Self {
            m_apDSBuffer,
            m_dwDSBufferSize: dwDSBufferSize,
            m_pWaveFile: pWaveFile,
            m_dwNumBuffers: dwNumBuffers,
            m_dwCurFadeoutProgress: 0,
            m_dwTotalFadeout: 0,
            m_dwIsFadingOut: FALSE,
        };

        // SAFETY: the first slot was copied above; missing buffers are skipped
        // by the defensive checks in the called methods.
        let first = unsafe { *m_apDSBuffer };
        sound.FillBufferWithSound(first, FALSE);

        // Make DirectSound do pre-processing on sound effects.
        // SAFETY: the array contains `count` live interface pointers.
        unsafe {
            for i in 0..count {
                let buffer = *m_apDSBuffer.add(i);
                if !buffer.is_null() {
                    (*buffer).SetCurrentPosition(0);
                }
            }
        }

        sound
    }

    /// The original assumes a valid wave file format; guard against the
    /// failed `Open` case so a missing WAV cannot dereference null here.
    fn fill_byte(&self) -> u8 {
        if self.m_pWaveFile.is_null() {
            return 0;
        }
        // SAFETY: `m_pWaveFile` was checked; `m_pwfx` may still be null when
        // CWaveFile::Open failed, in which case we fall back to 0.
        unsafe {
            let pwfx = (*self.m_pWaveFile).m_pwfx;
            if pwfx.is_null() || (*pwfx).wBitsPerSample != 8 {
                0
            } else {
                128
            }
        }
    }

    pub fn FillBufferWithSound(
        &mut self,
        pDSB: LPDIRECTSOUNDBUFFER,
        bRepeatWavIfBufferLarger: BOOL,
    ) -> HRESULT {
        let mut pDSLockedBuffer: *mut c_void = null_mut();
        let mut dwDSLockedBufferSize: DWORD = 0;
        let mut dwWavDataRead: DWORD = 0;

        if pDSB.is_null() {
            return CO_E_NOTINITIALIZED;
        }

        // SAFETY: `pDSB` is non-null; `RestoreBuffer` tolerates a null out param.
        let mut hr = unsafe { self.RestoreBuffer(pDSB, null_mut()) };
        if failed(hr) {
            return dxtrace_err("RestoreBuffer", hr);
        }

        // SAFETY: the buffer is live and the out params are local variables.
        hr = unsafe {
            (*pDSB).Lock(
                0,
                self.m_dwDSBufferSize,
                &mut pDSLockedBuffer,
                &mut dwDSLockedBufferSize,
                null_mut(),
                null_mut(),
                0,
            )
        };
        if failed(hr) {
            return dxtrace_err("Lock", hr);
        }

        // Reset the wave file to the beginning.
        // SAFETY: `m_pWaveFile` is assumed live as in the original.
        unsafe { (*self.m_pWaveFile).ResetFile(false) };

        // SAFETY: the locked region is `dwDSLockedBufferSize` bytes long.
        hr = unsafe {
            (*self.m_pWaveFile).Read(
                pDSLockedBuffer.cast::<u8>(),
                dwDSLockedBufferSize,
                &mut dwWavDataRead,
            )
        };
        if failed(hr) {
            return dxtrace_err("Read", hr);
        }

        if dwWavDataRead == 0 {
            // Wav is blank, so just fill with silence.
            // SAFETY: `pDSLockedBuffer` points to the locked region.
            unsafe {
                std::ptr::write_bytes(
                    pDSLockedBuffer.cast::<u8>(),
                    self.fill_byte(),
                    dwDSLockedBufferSize as usize,
                );
            }
        } else if dwWavDataRead < dwDSLockedBufferSize {
            if bRepeatWavIfBufferLarger != 0 {
                // Reset the file and fill the buffer with wav data.
                let mut dwReadSoFar = dwWavDataRead;
                while dwReadSoFar < dwDSLockedBufferSize {
                    // SAFETY: wave file and locked buffer are live for this loop.
                    unsafe {
                        hr = (*self.m_pWaveFile).ResetFile(false);
                        if failed(hr) {
                            return dxtrace_err("ResetFile", hr);
                        }
                        hr = (*self.m_pWaveFile).Read(
                            pDSLockedBuffer.cast::<u8>().add(dwReadSoFar as usize),
                            dwDSLockedBufferSize - dwReadSoFar,
                            &mut dwWavDataRead,
                        );
                    }
                    if failed(hr) {
                        return dxtrace_err("Read", hr);
                    }
                    // The original adds the bytes read; a zero-length read on a
                    // malformed file would spin forever there too.
                    dwReadSoFar = dwReadSoFar.wrapping_add(dwWavDataRead);
                    if dwWavDataRead == 0 {
                        break;
                    }
                }
            } else {
                // Don't repeat the wav file, just fill in silence.
                // SAFETY: the tail of the locked region is writable.
                unsafe {
                    std::ptr::write_bytes(
                        pDSLockedBuffer.cast::<u8>().add(dwWavDataRead as usize),
                        self.fill_byte(),
                        (dwDSLockedBufferSize - dwWavDataRead) as usize,
                    );
                }
            }
        }

        // Unlock the buffer, we don't need it anymore.
        // SAFETY: these are exactly the pointers returned by `Lock` above.
        unsafe { (*pDSB).Unlock(pDSLockedBuffer, dwDSLockedBufferSize, null_mut(), 0) };

        S_OK
    }

    /// # Safety
    /// `pDSB` must be a live DirectSound buffer; `pbWasRestored`, if non-null,
    /// must point to a writable `BOOL`.
    pub unsafe fn RestoreBuffer(
        &self,
        pDSB: LPDIRECTSOUNDBUFFER,
        pbWasRestored: *mut BOOL,
    ) -> HRESULT {
        if pDSB.is_null() {
            return CO_E_NOTINITIALIZED;
        }
        if !pbWasRestored.is_null() {
            *pbWasRestored = FALSE;
        }

        let mut dwStatus: DWORD = 0;
        let mut hr = (*pDSB).GetStatus(&mut dwStatus);
        if failed(hr) {
            return dxtrace_err("GetStatus", hr);
        }

        if (dwStatus & DSBSTATUS_BUFFERLOST) != 0 {
            // Since the app could have just been activated, DirectSound may not
            // be giving us control yet; sleep and retry as the original does.
            loop {
                hr = (*pDSB).Restore();
                if hr == DSERR_BUFFERLOST {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                // The C++ `while (hr = pDSB->Restore())` calls Restore again.
                hr = (*pDSB).Restore();
                if hr == 0 {
                    break;
                }
            }

            if !pbWasRestored.is_null() {
                *pbWasRestored = TRUE;
            }
            S_OK
        } else {
            S_FALSE
        }
    }

    #[must_use]
    pub fn GetFreeBuffer(&self) -> LPDIRECTSOUNDBUFFER {
        if self.m_apDSBuffer.is_null() {
            return null_mut();
        }

        let count = self.m_dwNumBuffers as usize;
        if count == 0 {
            return null_mut();
        }

        let mut i = 0usize;
        // SAFETY: `m_apDSBuffer` has `count` slots, each possibly null.
        unsafe {
            while i < count {
                let buffer = *self.m_apDSBuffer.add(i);
                if !buffer.is_null() {
                    let mut dwStatus = 0;
                    (*buffer).GetStatus(&mut dwStatus);
                    if (dwStatus & DSBSTATUS_PLAYING) == 0 {
                        break;
                    }
                }
                i += 1;
            }

            if i != count {
                *self.m_apDSBuffer.add(i)
            } else {
                *self.m_apDSBuffer.add((rand() as usize) % count)
            }
        }
    }

    #[must_use]
    pub fn GetBuffer(&self, dwIndex: DWORD) -> LPDIRECTSOUNDBUFFER {
        if self.m_apDSBuffer.is_null() || dwIndex >= self.m_dwNumBuffers {
            return null_mut();
        }
        // SAFETY: `dwIndex` was checked against the array length.
        unsafe { *self.m_apDSBuffer.add(dwIndex as usize) }
    }

    pub fn Get3DBufferInterface(
        &self,
        dwIndex: DWORD,
        ppDS3DBuffer: *mut LPDIRECTSOUND3DBUFFER,
    ) -> HRESULT {
        if self.m_apDSBuffer.is_null() {
            return CO_E_NOTINITIALIZED;
        }
        if dwIndex >= self.m_dwNumBuffers {
            return E_INVALIDARG;
        }

        if !ppDS3DBuffer.is_null() {
            // SAFETY: the out param is writable.
            unsafe { *ppDS3DBuffer = null_mut() };
        }

        // SAFETY: the index was checked and the shim writes the 3D interface.
        unsafe {
            let buffer = *self.m_apDSBuffer.add(dwIndex as usize);
            if buffer.is_null() {
                return CO_E_NOTINITIALIZED;
            }
            (*buffer).QueryInterface(
                IID_IDirectSound3DBuffer,
                (ppDS3DBuffer as *mut LPDIRECTSOUND3DBUFFER).cast::<*mut c_void>(),
            )
        }
    }

    pub fn Play(&mut self, dwPriority: DWORD, dwFlags: DWORD) -> HRESULT {
        if self.m_apDSBuffer.is_null() {
            return CO_E_NOTINITIALIZED;
        }

        let pDSB = self.GetFreeBuffer();
        if pDSB.is_null() {
            return dxtrace_err("GetFreeBuffer", E_FAIL);
        }

        let mut bRestored: BOOL = FALSE;
        // SAFETY: `pDSB` is non-null and `bRestored` is a local.
        let mut hr = unsafe { self.RestoreBuffer(pDSB, &mut bRestored) };
        if failed(hr) {
            return dxtrace_err("RestoreBuffer", hr);
        }

        if bRestored != 0 {
            hr = self.FillBufferWithSound(pDSB, FALSE);
            if failed(hr) {
                return dxtrace_err("FillBufferWithSound", hr);
            }
            self.Reset();
        }

        self.m_dwIsFadingOut = FALSE;
        self.m_dwCurFadeoutProgress = 0;
        self.m_dwTotalFadeout = 0;

        // SAFETY: `pDSB` is a live buffer returned by GetFreeBuffer.
        unsafe { (*pDSB).Play(0, dwPriority, dwFlags) }
    }

    pub fn Stop(&mut self) -> HRESULT {
        if self.m_apDSBuffer.is_null() {
            return CO_E_NOTINITIALIZED;
        }

        let mut hr: HRESULT = 0;
        crate::debug_print!("CSound::Stop ");

        // SAFETY: the array holds `m_dwNumBuffers` live interface pointers.
        unsafe {
            for i in 0..self.m_dwNumBuffers as usize {
                crate::debug_print!("{} ", i);
                hr |= (*(*self.m_apDSBuffer.add(i))).Stop();
            }
        }

        crate::debug_print!("\n");
        self.m_dwIsFadingOut = FALSE;

        hr
    }

    pub fn Reset(&mut self) -> HRESULT {
        if self.m_apDSBuffer.is_null() {
            return CO_E_NOTINITIALIZED;
        }

        let mut hr: HRESULT = 0;
        // SAFETY: the array holds `m_dwNumBuffers` live interface pointers.
        unsafe {
            for i in 0..self.m_dwNumBuffers as usize {
                hr |= (*(*self.m_apDSBuffer.add(i))).SetCurrentPosition(0);
            }
        }
        hr
    }

    #[must_use]
    pub fn IsSoundPlaying(&self) -> BOOL {
        let mut bIsPlaying: BOOL = FALSE;

        if self.m_apDSBuffer.is_null() {
            return FALSE;
        }

        // SAFETY: the array holds `m_dwNumBuffers` possibly-null slots.
        unsafe {
            for i in 0..self.m_dwNumBuffers as usize {
                let buffer = *self.m_apDSBuffer.add(i);
                if !buffer.is_null() {
                    let mut dwStatus = 0;
                    (*buffer).GetStatus(&mut dwStatus);
                    bIsPlaying |= ((dwStatus & DSBSTATUS_PLAYING) != 0) as BOOL;
                }
            }
        }

        bIsPlaying
    }

    #[must_use]
    pub fn GetWaveFile(&self) -> *mut CWaveFile {
        self.m_pWaveFile
    }
}

impl Drop for CSound {
    fn drop(&mut self) {
        let count = self.m_dwNumBuffers as usize;
        // SAFETY: the array was allocated by `alloc_buffer_array` in `new`
        // and owns one shim interface pointer per slot.
        unsafe {
            for i in 0..count {
                let slot = self.m_apDSBuffer.add(i);
                let mut buffer = *slot;
                safe_release(&mut buffer);
                *slot = buffer;
            }
            if !self.m_apDSBuffer.is_null() {
                free_buffer_array(self.m_apDSBuffer, count);
            }
            safe_delete(&mut self.m_pWaveFile);
        }
    }
}

// ---------------------------------------------------------------------------
// class CStreamingSound : public CSound
// ---------------------------------------------------------------------------

/// `CSound` is the first field so the in-memory layout matches C++ inheritance.
#[repr(C)]
pub struct CStreamingSound {
    pub base: CSound,
    pub m_dwLastPlayPos: DWORD,
    pub m_dwPlayProgress: DWORD,
    pub m_dwNotifySize: DWORD,
    pub m_dwNextWriteOffset: DWORD,
    pub m_bFillNextNotificationWithSilence: BOOL,
}

impl CStreamingSound {
    #[must_use]
    pub fn new(
        pDSBuffer: LPDIRECTSOUNDBUFFER,
        dwDSBufferSize: DWORD,
        pWaveFile: *mut CWaveFile,
        dwNotifySize: DWORD,
    ) -> Self {
        let mut one = [pDSBuffer];
        Self {
            base: CSound::new(one.as_mut_ptr(), dwDSBufferSize, 1, pWaveFile),
            m_dwLastPlayPos: 0,
            m_dwPlayProgress: 0,
            m_dwNotifySize: dwNotifySize,
            m_dwNextWriteOffset: 0,
            m_bFillNextNotificationWithSilence: FALSE,
        }
    }

    pub fn UpdateFadeOut(&mut self) -> HRESULT {
        if self.base.m_dwIsFadingOut != 0 {
            self.base.m_dwCurFadeoutProgress = self.base.m_dwCurFadeoutProgress.wrapping_sub(1);
            if self.base.m_dwCurFadeoutProgress <= 0 {
                self.base.m_dwIsFadingOut = FALSE;
                // SAFETY: the streaming buffer is slot 0 of the base array.
                unsafe {
                    let buffer = *self.base.m_apDSBuffer;
                    if !buffer.is_null() {
                        (*buffer).Stop();
                    }
                }
                return 1;
            }
            let total = self.base.m_dwTotalFadeout;
            if total != 0 {
                let vol = (self.base.m_dwCurFadeoutProgress.wrapping_mul(5000) / total) - 5000;
                // SAFETY: slot 0 is the live streaming buffer.
                unsafe {
                    let buffer = *self.base.m_apDSBuffer;
                    if !buffer.is_null() {
                        let _res = (*buffer).SetVolume(vol);
                    }
                }
            }
        }
        0
    }

    /// #pragma var_order(dwDSLockedBufferSize2, pDSLockedBuffer,
    /// dwBytesWrittenToBuffer, pDSLockedBuffer2, bRestored, dwPlayDelta, hr,
    /// dwDSLockedBufferSize, dwCurrentPlayPos)
    pub fn HandleWaveStreamNotification(&mut self, bLoopedPlay: BOOL) -> HRESULT {
        let mut dwCurrentPlayPos: DWORD = 0;
        let dwPlayDelta: DWORD;
        let mut dwBytesWrittenToBuffer: DWORD = 0;
        let mut pDSLockedBuffer: *mut c_void = null_mut();
        let mut pDSLockedBuffer2: *mut c_void = null_mut();
        let mut dwDSLockedBufferSize: DWORD = 0;
        let mut _dwDSLockedBufferSize2: DWORD = 0;

        if self.base.m_apDSBuffer.is_null() || self.base.m_pWaveFile.is_null() {
            return CO_E_NOTINITIALIZED;
        }

        // Restore the buffer if it was lost.
        let mut bRestored: BOOL = FALSE;
        // SAFETY: slot 0 is live; `bRestored` is a local out param.
        let mut hr = unsafe {
            self.base
                .RestoreBuffer(*self.base.m_apDSBuffer, &mut bRestored)
        };
        if failed(hr) {
            crate::debug_print!("error : RestoreBuffer in HandleWaveStreamNotification\n");
            return dxtrace_err("RestoreBuffer", hr);
        }

        if bRestored != 0 {
            // The buffer was restored, so we need to fill it with new data.
            // SAFETY: slot 0 is live.
            hr = unsafe {
                self.base
                    .FillBufferWithSound(*self.base.m_apDSBuffer, FALSE)
            };
            if failed(hr) {
                crate::debug_print!(
                    "error : FillBufferWithSound in HandleWaveStreamNotification\n"
                );
                return dxtrace_err("FillBufferWithSound", hr);
            }
            return S_OK;
        }

        // Lock the DirectSound buffer.
        // SAFETY: slot 0 is live; all out params are locals.
        hr = unsafe {
            (*(*self.base.m_apDSBuffer)).Lock(
                self.m_dwNextWriteOffset,
                self.m_dwNotifySize,
                &mut pDSLockedBuffer,
                &mut dwDSLockedBufferSize,
                &mut pDSLockedBuffer2,
                &mut _dwDSLockedBufferSize2,
                0,
            )
        };
        if failed(hr) {
            crate::debug_print!("error : Buffer->Lock in HandleWaveStreamNotification\n");
            return dxtrace_err("Lock", hr);
        }

        // m_dwDSBufferSize and m_dwNextWriteOffset are both multiples of
        // m_dwNotifySize, so the second buffer should never be valid.
        if !pDSLockedBuffer2.is_null() {
            return E_UNEXPECTED;
        }

        // SAFETY: the wave file is live and the locked region has
        // `dwDSLockedBufferSize` writable bytes.
        unsafe {
            if self.m_bFillNextNotificationWithSilence == 0 {
                hr = (*self.base.m_pWaveFile).Read(
                    pDSLockedBuffer.cast::<u8>(),
                    dwDSLockedBufferSize,
                    &mut dwBytesWrittenToBuffer,
                );
                if failed(hr) {
                    crate::debug_print!(
                        "error : m_pWaveFile->Read in HandleWaveStreamNotification\n"
                    );
                    return dxtrace_err("Read", hr);
                }
            } else {
                let fill = if (*(*self.base.m_pWaveFile).m_pwfx).wBitsPerSample == 8 {
                    128
                } else {
                    0
                };
                std::ptr::write_bytes(
                    pDSLockedBuffer.cast::<u8>(),
                    fill,
                    dwDSLockedBufferSize as usize,
                );
                dwBytesWrittenToBuffer = dwDSLockedBufferSize;
            }

            // If we read less than requested, the file is short.
            if dwBytesWrittenToBuffer < dwDSLockedBufferSize {
                if bLoopedPlay == 0 {
                    let fill = if (*(*self.base.m_pWaveFile).m_pwfx).wBitsPerSample == 8 {
                        128
                    } else {
                        0
                    };
                    std::ptr::write_bytes(
                        pDSLockedBuffer
                            .cast::<u8>()
                            .add(dwBytesWrittenToBuffer as usize),
                        fill,
                        (dwDSLockedBufferSize - dwBytesWrittenToBuffer) as usize,
                    );
                    self.m_bFillNextNotificationWithSilence = TRUE;
                } else {
                    let mut dwReadSoFar = dwBytesWrittenToBuffer;
                    while dwReadSoFar < dwDSLockedBufferSize {
                        hr = (*self.base.m_pWaveFile).ResetFile(true);
                        if failed(hr) {
                            crate::debug_print!(
                                "error : m_pWaveFile->ResetFile in HandleWaveStreamNotification\n"
                            );
                            return dxtrace_err("ResetFile", hr);
                        }
                        hr = (*self.base.m_pWaveFile).Read(
                            pDSLockedBuffer.cast::<u8>().add(dwReadSoFar as usize),
                            dwDSLockedBufferSize - dwReadSoFar,
                            &mut dwBytesWrittenToBuffer,
                        );
                        if failed(hr) {
                            crate::debug_print!(
                                "error : m_pWaveFile->Read(+) in HandleWaveStreamNotification\n"
                            );
                            return dxtrace_err("Read", hr);
                        }
                        dwReadSoFar = dwReadSoFar.wrapping_add(dwBytesWrittenToBuffer);
                        if dwBytesWrittenToBuffer == 0 {
                            break;
                        }
                    }
                }
            }

            (*(*self.base.m_apDSBuffer)).Unlock(
                pDSLockedBuffer,
                dwDSLockedBufferSize,
                null_mut(),
                0,
            );

            // Figure out how much data has been played so far.
            hr = (*(*self.base.m_apDSBuffer)).GetCurrentPosition(&mut dwCurrentPlayPos, null_mut());
            if failed(hr) {
                crate::debug_print!(
                    "error : m_apDSBuffer[0]->GetCurrentPosition in HandleWaveStreamNotification\n"
                );
                return dxtrace_err("GetCurrentPosition", hr);
            }
        }

        if dwCurrentPlayPos < self.m_dwLastPlayPos {
            dwPlayDelta = (self.base.m_dwDSBufferSize - self.m_dwLastPlayPos) + dwCurrentPlayPos;
        } else {
            dwPlayDelta = dwCurrentPlayPos - self.m_dwLastPlayPos;
        }

        self.m_dwPlayProgress = self.m_dwPlayProgress.wrapping_add(dwPlayDelta);
        self.m_dwLastPlayPos = dwCurrentPlayPos;

        if self.m_bFillNextNotificationWithSilence != 0 {
            // Don't cut the sound off before it's done playing.
            // SAFETY: the wave file is live.
            if self.m_dwPlayProgress >= unsafe { (*self.base.m_pWaveFile).GetSize() } {
                // SAFETY: slot 0 is live.
                unsafe {
                    let buffer = *self.base.m_apDSBuffer;
                    if !buffer.is_null() {
                        (*buffer).Stop();
                    }
                }
            }
        }

        self.m_dwNextWriteOffset += dwDSLockedBufferSize;
        if self.base.m_dwDSBufferSize != 0 {
            self.m_dwNextWriteOffset %= self.base.m_dwDSBufferSize;
        }

        S_OK
    }

    pub fn Reset(&mut self) -> HRESULT {
        if self.base.m_apDSBuffer.is_null()
            || self.base.m_pWaveFile.is_null()
            // SAFETY: the array pointer was checked just above.
            || unsafe { (*self.base.m_apDSBuffer).is_null() }
        {
            return CO_E_NOTINITIALIZED;
        }

        self.m_dwLastPlayPos = 0;
        self.m_dwPlayProgress = 0;
        self.m_dwNextWriteOffset = 0;
        self.m_bFillNextNotificationWithSilence = FALSE;

        let mut bRestored: BOOL = FALSE;
        // SAFETY: checked slot 0 and local out param above.
        let mut hr = unsafe {
            self.base
                .RestoreBuffer(*self.base.m_apDSBuffer, &mut bRestored)
        };
        if failed(hr) {
            return dxtrace_err("RestoreBuffer", hr);
        }

        if bRestored != 0 {
            // SAFETY: checked slot 0 above.
            hr = unsafe {
                self.base
                    .FillBufferWithSound(*self.base.m_apDSBuffer, FALSE)
            };
            if failed(hr) {
                return dxtrace_err("FillBufferWithSound", hr);
            }
        }

        // SAFETY: wave file is live.
        unsafe { (*self.base.m_pWaveFile).ResetFile(false) };

        // SAFETY: checked slot 0 above.
        unsafe { (*(*self.base.m_apDSBuffer)).SetCurrentPosition(0) }
    }

    pub fn StartFadeOut(&mut self, seconds: f32) {
        self.base.m_dwIsFadingOut = TRUE;
        self.base.m_dwCurFadeoutProgress = (seconds * 60.0) as i32;
        self.base.m_dwTotalFadeout = self.base.m_dwCurFadeoutProgress;
    }
}

// ---------------------------------------------------------------------------
// class CWaveFile
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct CWaveFile {
    pub m_pwfx: LPWAVEFORMATEX,
    pub m_hmmio: HMMIO,
    pub m_ck: MMCKINFO,
    pub m_ckRiff: MMCKINFO,
    pub m_dwSize: DWORD,
    pub m_mmioinfoOut: MMIOINFO,
    pub m_dwFlags: DWORD,
    pub m_bIsReadingFromMemory: BOOL,
    pub m_pbData: *mut u8,
    pub m_pbDataCur: *mut u8,
    pub m_ulDataSize: ULONG,

    // Zun extensions
    pub m_loopStartPoint: i32,
    pub m_loopEndPoint: i32,
}

impl Default for CWaveFile {
    fn default() -> Self {
        Self::new()
    }
}

impl CWaveFile {
    #[must_use]
    pub fn new() -> Self {
        Self {
            m_pwfx: null_mut(),
            m_hmmio: null_mut(),
            // The C++ constructor leaves these uninitialised; zeroing them is
            // observable only for invalid files and avoids undefined reads.
            m_ck: MMCKINFO::default(),
            m_ckRiff: MMCKINFO::default(),
            m_dwSize: 0,
            m_mmioinfoOut: MMIOINFO::default(),
            m_dwFlags: 0,
            m_bIsReadingFromMemory: FALSE,
            m_pbData: null_mut(),
            m_pbDataCur: null_mut(),
            m_ulDataSize: 0,
            m_loopEndPoint: 0,
            m_loopStartPoint: 0,
        }
    }

    pub fn SetLoopPoints(&mut self, start: i32, end: i32) {
        self.m_loopStartPoint = start;
        self.m_loopEndPoint = end;
    }

    pub fn Open(&mut self, strFileName: LPTSTR, pwfx: LPWAVEFORMATEX, dwFlags: DWORD) -> HRESULT {
        let mut hr = S_OK;

        self.m_dwFlags = dwFlags;
        self.m_bIsReadingFromMemory = FALSE;

        if self.m_dwFlags == WAVEFILE_READ {
            if strFileName.is_null() {
                return E_INVALIDARG;
            }
            free_waveformatex(self.m_pwfx);
            self.m_pwfx = null_mut();

            let mut mmioInfo = MMIOINFO::default();
            self.m_hmmio = mmio_open(strFileName, &mut mmioInfo, MMIO_ALLOCBUF | MMIO_READ);
            if self.m_hmmio.is_null() {
                match mmioInfo.wErrorRet {
                    MMIOERR_ACCESSDENIED => {
                        crate::debug_print!("The file is protected and cannot be opened. \n")
                    }
                    MMIOERR_INVALIDFILE => crate::debug_print!(
                        "Another failure condition occurred. This is the default error for an open-file failure. \n"
                    ),
                    MMIOERR_PATHNOTFOUND => {
                        crate::debug_print!("The directory specification is incorrect. \n")
                    }
                    MMIOERR_SHARINGVIOLATION => crate::debug_print!(
                        "The file is being used by another application and is unavailable. \n"
                    ),
                    MMIOERR_TOOMANYOPENFILES => crate::debug_print!("too Meny Open Files \n"),
                    _ => {}
                }
                crate::debug_print!("error : mmioOpen in CWaveFile::Open()\n");
                return E_FAIL;
            }

            hr = self.ReadMMIO();
            if failed(hr) {
                mmio_close(self.m_hmmio, 0);
                self.m_hmmio = null_mut();
                crate::debug_print!("error : ReadOpen in CWaveFile::Open()\n");
                return E_FAIL;
            }

            hr = self.ResetFile(false);
            if failed(hr) {
                crate::debug_print!("error : ResetFile in CWaveFile::Open()\n");
                return E_FAIL;
            }

            // After the reset, the size of the wav file is m_ck.cksize.
            self.m_dwSize = self.m_ck.cksize;
        }

        let _ = pwfx; // unused by the original READ path
        hr
    }

    pub fn OpenFromMemory(
        &mut self,
        pbData: *mut u8,
        ulDataSize: ULONG,
        pwfx: LPWAVEFORMATEX,
        dwFlags: DWORD,
    ) -> HRESULT {
        self.m_pwfx = pwfx;
        self.m_ulDataSize = ulDataSize;
        self.m_pbData = pbData;
        self.m_pbDataCur = pbData;
        self.m_bIsReadingFromMemory = TRUE;

        if dwFlags != WAVEFILE_READ {
            return E_NOTIMPL;
        }

        S_OK
    }

    /// Support function for reading a multimedia I/O stream. `m_hmmio` must be
    /// valid before calling. `protected` in C++.
    pub fn ReadMMIO(&mut self) -> HRESULT {
        let mut ckIn = MMCKINFO::default();
        let pcmWaveFormat: PCMWAVEFORMAT;

        self.m_pwfx = null_mut();

        if mmio_descend(self.m_hmmio, &mut self.m_ckRiff, null(), 0) != 0 {
            return dxtrace_err("mmioDescend", E_FAIL);
        }

        // Check to make sure this is a valid wave file.
        if self.m_ckRiff.ckid != FOURCC_RIFF || self.m_ckRiff.fccType != FOURCC_WAVE {
            return dxtrace_err_no_msgbox("mmioFOURCC", E_FAIL);
        }

        // Search the input file for the 'fmt ' chunk.
        ckIn.ckid = mmio_fourcc(b'f', b'm', b't', b' ');
        if mmio_descend(
            self.m_hmmio,
            &mut ckIn,
            &self.m_ckRiff as *const MMCKINFO,
            MMIO_FINDCHUNK,
        ) != 0
        {
            return dxtrace_err("mmioDescend", E_FAIL);
        }

        // Expect the 'fmt' chunk to be at least as large as PCMWAVEFORMAT.
        if ckIn.cksize < std::mem::size_of::<PCMWAVEFORMAT>() as DWORD {
            return dxtrace_err("sizeof(PCMWAVEFORMAT)", E_FAIL);
        }

        // Read the 'fmt ' chunk into `pcmWaveFormat`.
        let mut raw = [0u8; std::mem::size_of::<PCMWAVEFORMAT>()];
        if mmio_read(self.m_hmmio, raw.as_mut_ptr().cast::<c_char>(), raw.len())
            != raw.len() as LONG
        {
            return dxtrace_err("mmioRead", E_FAIL);
        }
        // SAFETY: `raw` is exactly sizeof(PCMWAVEFORMAT) bytes.
        pcmWaveFormat = match parse_pcm_wave_format(&raw) {
            Some(pcm) => pcm,
            None => return E_FAIL,
        };

        // Allocate WAVEFORMATEX, reading the extra byte count for non-PCM data.
        if pcmWaveFormat.wf.wFormatTag == WAVE_FORMAT_PCM {
            self.m_pwfx = alloc_waveformatex(&pcmWaveFormat, &[]);
            if self.m_pwfx.is_null() {
                return dxtrace_err("m_pwfx", E_FAIL);
            }
        } else {
            let mut cb_extra_bytes = [0u8; 2];
            if mmio_read(
                self.m_hmmio,
                cb_extra_bytes.as_mut_ptr().cast::<c_char>(),
                2,
            ) != 2
            {
                return dxtrace_err("mmioRead", E_FAIL);
            }
            let cb = read_u16_le(&cb_extra_bytes, 0) as usize;
            let mut extra = vec![0u8; cb];
            if mmio_read(
                self.m_hmmio,
                extra.as_mut_ptr().cast::<c_char>(),
                extra.len(),
            ) != extra.len() as LONG
            {
                free_waveformatex(self.m_pwfx);
                self.m_pwfx = null_mut();
                return dxtrace_err("mmioRead", E_FAIL);
            }
            self.m_pwfx = alloc_waveformatex(&pcmWaveFormat, &extra);
            if self.m_pwfx.is_null() {
                return dxtrace_err("new", E_FAIL);
            }
        }

        // Ascend the input file out of the 'fmt ' chunk.
        if mmio_ascend(self.m_hmmio, &mut ckIn, 0) != 0 {
            free_waveformatex(self.m_pwfx);
            self.m_pwfx = null_mut();
            return dxtrace_err("mmioAscend", E_FAIL);
        }

        S_OK
    }

    #[must_use]
    pub fn GetSize(&self) -> DWORD {
        self.m_dwSize
    }

    pub fn ResetFile(&mut self, loop_: bool) -> HRESULT {
        if self.m_bIsReadingFromMemory != 0 {
            self.m_pbDataCur = self.m_pbData;
        } else {
            if self.m_hmmio.is_null() {
                crate::debug_print!("error : m_hmmio\t== NULL in CWaveFile::ResetFile\n");
                return CO_E_NOTINITIALIZED;
            }

            if self.m_dwFlags == WAVEFILE_READ {
                // Seek to the data, then search for the 'data' chunk.
                if mmio_seek(
                    self.m_hmmio,
                    self.m_ckRiff.dwDataOffset + std::mem::size_of::<FOURCC>() as LONG,
                    SEEK_SET,
                ) == -1
                {
                    crate::debug_print!("error : mmioSeek in CWaveFile::ResetFile\n");
                    return dxtrace_err("mmioSeek", E_FAIL);
                }

                self.m_ck.ckid = mmio_fourcc(b'd', b'a', b't', b'a');
                let res = mmio_descend(
                    self.m_hmmio,
                    &mut self.m_ck,
                    &self.m_ckRiff as *const MMCKINFO,
                    MMIO_FINDCHUNK,
                );
                if res != 0 {
                    crate::debug_print!("error : mmioDescend in CWaveFile::ResetFile\n");
                    return dxtrace_err("mmioDescend", E_FAIL);
                }

                if 0 < self.m_loopEndPoint {
                    self.m_ck.cksize = self.m_loopEndPoint as DWORD;
                }
                if loop_ && 0 < self.m_loopStartPoint {
                    let mut mmioinfoIn = MMIOINFO::default();
                    if mmio_get_info(self.m_hmmio, &mut mmioinfoIn, 0) != 0 {
                        crate::debug_print!("error : mmioGetInfo in CWaveFile::ResetFile\n");
                        return E_FAIL;
                    }
                    for _ in 0..self.m_loopStartPoint {
                        if mmioinfoIn.pchNext == mmioinfoIn.pchEndRead {
                            if mmio_advance(self.m_hmmio, &mut mmioinfoIn, 0) != 0 {
                                crate::debug_print!(
                                    "error : mmioAdvance in CWaveFile::ResetFile\n"
                                );
                                return E_FAIL;
                            }
                            if mmioinfoIn.pchNext == mmioinfoIn.pchEndRead {
                                crate::debug_print!("error : mmioinfoIn.pchNext == mmioinfoIn.pchEndRead in CWaveFile::ResetFile\n");
                                return E_FAIL;
                            }
                        }
                        // SAFETY: `pchNext` points into the buffered data and
                        // the loop is bounded by the loop-start offset.
                        unsafe { mmioinfoIn.pchNext = mmioinfoIn.pchNext.add(1) };
                    }
                    self.m_ck.cksize = self
                        .m_ck
                        .cksize
                        .wrapping_sub(self.m_loopStartPoint as DWORD);
                    if mmio_set_info(self.m_hmmio, &mut mmioinfoIn, 0) != 0 {
                        crate::debug_print!("error : mmioSetInfo in CWaveFile::ResetFile\n");
                        return E_FAIL;
                    }
                }
            }
        }

        S_OK
    }

    pub fn Read(
        &mut self,
        pBuffer: *mut u8,
        dwSizeToRead: DWORD,
        pdwSizeRead: *mut DWORD,
    ) -> HRESULT {
        // SAFETY: out parameter is either null or writable, as in the original.
        unsafe {
            if self.m_bIsReadingFromMemory != 0 {
                if self.m_pbDataCur.is_null() {
                    return CO_E_NOTINITIALIZED;
                }
                if !pdwSizeRead.is_null() {
                    *pdwSizeRead = 0;
                }

                let used = self.m_pbDataCur.offset_from(self.m_pbData);
                if used < 0 {
                    return CO_E_NOTINITIALIZED;
                }
                let available = (self.m_ulDataSize as isize - used).max(0) as usize;
                let mut n = dwSizeToRead as usize;
                if n > available {
                    n = available;
                }
                std::ptr::copy_nonoverlapping(self.m_pbDataCur, pBuffer, n);
                if !pdwSizeRead.is_null() {
                    *pdwSizeRead = n as DWORD;
                }
                // The original does not advance m_pbDataCur here; keep that
                // behaviour (ResetFile is the only thing that moves it).
                return S_OK;
            }

            if self.m_hmmio.is_null() {
                return CO_E_NOTINITIALIZED;
            }
            if pBuffer.is_null() || pdwSizeRead.is_null() {
                return E_INVALIDARG;
            }

            *pdwSizeRead = 0;

            let mut mmioinfoIn = MMIOINFO::default();
            if mmio_get_info(self.m_hmmio, &mut mmioinfoIn, 0) != 0 {
                crate::debug_print!("error :\t{}:{}\n", file!(), line!());
                return dxtrace_err("mmioGetInfo", E_FAIL);
            }

            let mut cbDataIn = dwSizeToRead;
            if cbDataIn > self.m_ck.cksize {
                cbDataIn = self.m_ck.cksize;
            }
            self.m_ck.cksize -= cbDataIn;

            for cT in 0..cbDataIn {
                if mmioinfoIn.pchNext == mmioinfoIn.pchEndRead {
                    if mmio_advance(self.m_hmmio, &mut mmioinfoIn, MMIO_READ) != 0 {
                        crate::debug_print!("error :\t{}:{}\n", file!(), line!());
                        return dxtrace_err("mmioAdvance", E_FAIL);
                    }
                    if mmioinfoIn.pchNext == mmioinfoIn.pchEndRead {
                        crate::debug_print!("error :\t{}:{}\n", file!(), line!());
                        return dxtrace_err("mmioinfoIn.pchNext", E_FAIL);
                    }
                }

                *pBuffer.add(cT as usize) = *mmioinfoIn.pchNext.cast::<u8>();
                mmioinfoIn.pchNext = mmioinfoIn.pchNext.add(1);
            }

            if mmio_set_info(self.m_hmmio, &mut mmioinfoIn, 0) != 0 {
                crate::debug_print!("error :\t{}:{}\n", file!(), line!());
                return dxtrace_err("mmioSetInfo", E_FAIL);
            }

            *pdwSizeRead = cbDataIn;
            S_OK
        }
    }

    pub fn Close(&mut self) -> HRESULT {
        if self.m_dwFlags == WAVEFILE_READ {
            mmio_close(self.m_hmmio, 0);
            self.m_hmmio = null_mut();
        }
        S_OK
    }

    #[must_use]
    pub fn GetFormat(&self) -> LPWAVEFORMATEX {
        self.m_pwfx
    }
}

impl Drop for CWaveFile {
    fn drop(&mut self) {
        self.Close();
        if self.m_bIsReadingFromMemory == FALSE {
            free_waveformatex(self.m_pwfx);
            self.m_pwfx = null_mut();
        }
    }
}

// ---------------------------------------------------------------------------
// Tests for the WAV header parsing helpers
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn make_wave(fmt_tag: u16, extra: &[u8]) -> Vec<u8> {
        // 16-byte PCMWAVEFORMAT, then (for non-PCM) cbSize + extra bytes.
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&fmt_tag.to_le_bytes());
        fmt.extend_from_slice(&2u16.to_le_bytes());
        fmt.extend_from_slice(&44_100u32.to_le_bytes());
        fmt.extend_from_slice(&176_400u32.to_le_bytes());
        fmt.extend_from_slice(&4u16.to_le_bytes());
        fmt.extend_from_slice(&16u16.to_le_bytes());
        if fmt_tag != WAVE_FORMAT_PCM {
            fmt.extend_from_slice(&(extra.len() as u16).to_le_bytes());
            fmt.extend_from_slice(extra);
        }

        let data_size: DWORD = 32;
        let fmt_size = fmt.len() as DWORD;
        let riff_size = 4 + (8 + fmt_size) + (8 + data_size);
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&riff_size.to_le_bytes());
        v.extend_from_slice(b"WAVE");
        v.extend_from_slice(b"fmt ");
        v.extend_from_slice(&fmt_size.to_le_bytes());
        v.extend_from_slice(&fmt);
        v.extend_from_slice(b"data");
        v.extend_from_slice(&data_size.to_le_bytes());
        v.extend_from_slice(&vec![0x80u8; data_size as usize]);
        v
    }

    #[test]
    fn parse_pcm_wave_format_reads_every_field() {
        let wave = make_wave(WAVE_FORMAT_PCM, &[]);
        let chunk = &wave[20..36];
        let pcm = parse_pcm_wave_format(chunk).expect("16-byte fmt chunk");
        // Copy each field out of the packed struct: `assert_eq!` would take a
        // reference to a potentially unaligned field.
        assert!(pcm.wf.wFormatTag == WAVE_FORMAT_PCM);
        assert!(pcm.wf.nChannels == 2);
        assert!(pcm.wf.nSamplesPerSec == 44_100);
        assert!(pcm.wf.nAvgBytesPerSec == 176_400);
        assert!(pcm.wf.nBlockAlign == 4);
        assert!(pcm.wBitsPerSample == 16);
    }

    #[test]
    fn parse_pcm_wave_format_rejects_short_chunk() {
        assert!(parse_pcm_wave_format(&[0u8; 15]).is_none());
        assert!(parse_pcm_wave_format(&[]).is_none());
    }

    #[test]
    fn parse_wave_fmt_chunk_handles_extra_bytes() {
        let wave = make_wave(3, &[1, 2, 3, 4]);
        let parsed = parse_wave_fmt_chunk(&wave).expect("fmt chunk in RIFF/WAVE");
        assert!(parsed.pcm.wf.wFormatTag == 3);
        assert_eq!(parsed.extra, &[1, 2, 3, 4]);

        let pcm_wave = make_wave(WAVE_FORMAT_PCM, &[]);
        let parsed = parse_wave_fmt_chunk(&pcm_wave).expect("pcm fmt chunk");
        assert!(parsed.extra.is_empty());

        let bad = make_wave(WAVE_FORMAT_PCM, &[]);
        assert!(parse_wave_fmt_chunk(&bad[4..]).is_none());
    }

    #[test]
    fn read_mmio_parses_pcm_header() {
        let mut wave = CWaveFile::new();
        wave.m_dwFlags = WAVEFILE_READ;
        wave.m_hmmio = mmio_open_memory(make_wave(WAVE_FORMAT_PCM, &[]));
        assert_eq!(wave.ReadMMIO(), S_OK);
        // SAFETY: ReadMMIO allocated a WAVEFORMATEX with alloc_waveformatex.
        unsafe {
            let wfx = std::ptr::read_unaligned(wave.m_pwfx);
            assert!(wfx.wFormatTag == WAVE_FORMAT_PCM);
            assert!(wfx.nChannels == 2);
            assert!(wfx.nSamplesPerSec == 44_100);
            assert!(wfx.wBitsPerSample == 16);
            assert!(wfx.cbSize == 0);
        }
    }

    #[test]
    fn read_mmio_parses_non_pcm_extra_bytes() {
        let mut wave = CWaveFile::new();
        wave.m_dwFlags = WAVEFILE_READ;
        wave.m_hmmio = mmio_open_memory(make_wave(0x0055, &[0xAA, 0xBB]));
        assert_eq!(wave.ReadMMIO(), S_OK);
        // SAFETY: ReadMMIO allocated a WAVEFORMATEX with two extra bytes.
        unsafe {
            let wfx = std::ptr::read_unaligned(wave.m_pwfx);
            assert!(wfx.wFormatTag == 0x0055);
            assert!(wfx.cbSize == 2);
            let tail = (wave.m_pwfx as *const u8).add(std::mem::size_of::<WAVEFORMATEX>());
            assert_eq!(*tail, 0xAA);
            assert_eq!(*tail.add(1), 0xBB);
        }
    }

    #[test]
    fn reset_file_finds_data_chunk_and_reads_it() {
        let mut wave = CWaveFile::new();
        wave.m_dwFlags = WAVEFILE_READ;
        wave.m_hmmio = mmio_open_memory(make_wave(WAVE_FORMAT_PCM, &[]));
        assert_eq!(wave.ReadMMIO(), S_OK);
        assert_eq!(wave.ResetFile(false), S_OK);
        let mut out = [0u8; 32];
        let mut read = 0;
        assert_eq!(wave.Read(out.as_mut_ptr(), 32, &mut read), S_OK);
        assert_eq!(read, 32);
        assert!(out.iter().all(|b| *b == 0x80));
    }
}
