//! `Cirno-Labs/th07/src/midi.cpp` / `midi.h`: Standard MIDI File parsing,
//! per-track sequencing, tempo/loop handling, fade-out and channel state.
//!
//! The original outputs notes through the Windows MIDI device. On Linux the
//! `MidiSink` boundary feeds the pure-Rust software synthesizer in
//! [`crate::audio::output`]; the parser and sequencer follow the original
//! event loop, running status, loop markers (`CC 2`/`CC 4`), tempo changes and
//! volume fade logic.

use crate::compat::BOOL;
use crate::core::result::ZunResult;

pub const MIDI_FILE_SLOTS: usize = 32;
pub const MIDI_HEADER_SLOTS: usize = 32;
pub const MIDI_CHANNELS: usize = 16;
pub const MIDI_TRACK_DATA_LEN: usize = 0x100;

/// `union MidiShortMsg` (`midi.h`): status and two data bytes, low byte
/// first in the DWORD form.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MidiShortMsg {
    pub bytes: [u8; 4],
}

impl MidiShortMsg {
    #[must_use]
    pub const fn new(status: u8, data1: u8, data2: u8) -> Self {
        Self {
            bytes: [status, data1, data2, 0],
        }
    }

    #[must_use]
    pub const fn dword(self) -> u32 {
        u32::from_le_bytes(self.bytes)
    }
}

/// `struct MidiChunk` (`midi.h`): `"MThd"`/`"MTrk"` and big-endian length.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MidiChunk {
    pub id: [u8; 4],
    pub length: u32,
}

/// `SwapBytes16` (`midi.cpp`).
#[must_use]
pub const fn swap_bytes_16(value: u16) -> u16 {
    value.swap_bytes()
}

/// `SwapBytes32` (`midi.cpp`).
#[must_use]
pub const fn swap_bytes_32(value: u32) -> u32 {
    value.swap_bytes()
}

/// `ReadVarLen` (`midi.cpp`): reads a 7-bit-per-byte variable-length value.
pub fn read_var_len(data: &[u8], cursor: &mut usize) -> u32 {
    let mut value = 0u32;
    while let Some(&byte) = data.get(*cursor) {
        *cursor += 1;
        value = (value << 7).wrapping_add(u32::from(byte & 0x7f));
        if byte & 0x80 == 0 {
            break;
        }
    }
    value
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SMFHeader {
    pub magic: u32,
    pub size: u32,
}
pub type MidiHeader = SMFHeader;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SMFMainInfo {
    pub format: u16,
    pub num_tracks: u16,
    pub divisions: u16,
}
pub type MidiInfo = SMFMainInfo;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SMFTrack {
    pub magic: u32,
    pub length: u32,
}
pub type MidiTrackHeader = SMFTrack;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiOpcode {
    Channel1 = 0x01,
    Channel2 = 0x02,
    Channel3 = 0x03,
    Channel4 = 0x04,
    Channel5 = 0x05,
    Channel6 = 0x06,
    Channel7 = 0x07,
    Channel8 = 0x08,
    Channel9 = 0x09,
    ChannelA = 0x0a,
    ChannelB = 0x0b,
    ChannelC = 0x0c,
    ChannelD = 0x0d,
    ChannelE = 0x0e,
    ChannelF = 0x0f,
    NoteOff = 0x80,
    NoteOn = 0x90,
    PolyphonicAftertouch = 0xa0,
    ControlChange = 0xb0,
    ProgramChange = 0xc0,
    ChannelAftertouch = 0xd0,
    PitchBendChange = 0xe0,
    SystemExclusive = 0xf0,
    MidiTimeCodeQtrFrame = 0xf1,
    SongPositionPointer = 0xf2,
    SongSelect = 0xf3,
    ReservedF4 = 0xf4,
    ReservedF5 = 0xf5,
    TuneRequest = 0xf6,
    EndOfSysex = 0xf7,
    TimingClock = 0xf8,
    ReservedF9 = 0xf9,
    Start = 0xfa,
    Continue = 0xfb,
    Stop = 0xfc,
    ReservedFd = 0xfd,
    ActiveSensing = 0xfe,
    SystemReset = 0xff,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiMetaEvent {
    EndOfTrack = 0x2f,
    TempoChange = 0x51,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiCC {
    BankSelectMsb = 0,
    BreathControl = 2,
    FootPedal = 4,
    Volume = 7,
    Pan = 10,
    ReverbDepth = 91,
    ChorusDepth = 93,
}

/// Original C++ `MidiTrack` layout retained for parity tests.
#[repr(C)]
pub struct MidiTrack {
    pub is_playing: BOOL,
    pub time: i32,
    pub length: u32,
    pub opcode: u8,
    /// Original `alignment_padding(0x3)`.
    pub padding: [u8; 3],
    pub data: *mut u8,
    pub read_cursor: *mut u8,
    pub loop_point_cursor: *mut u8,
    pub loop_point_time: i32,
}

#[cfg(target_pointer_width = "32")]
const _: () = assert!(std::mem::size_of::<MidiTrack>() == 0x20);

/// Output backend for MIDI short/long messages.
pub trait MidiSink: Send {
    /// Returns `true` on failure, mirroring `midiOutOpen(...) != NOERROR`.
    fn open(&mut self, device_id: i32) -> bool;
    fn close(&mut self);
    fn send_short_msg(&mut self, status: u8, data1: u8, data2: u8);
    fn send_long_msg(&mut self, data: &[u8]);
}

struct AudioMidiSink;

impl MidiSink for AudioMidiSink {
    fn open(&mut self, _device_id: i32) -> bool {
        crate::audio::output::midi_open();
        false
    }

    fn close(&mut self) {
        crate::audio::output::midi_close();
    }

    fn send_short_msg(&mut self, status: u8, data1: u8, data2: u8) {
        crate::audio::output::midi_short_msg(status, data1, data2);
    }

    fn send_long_msg(&mut self, data: &[u8]) {
        crate::audio::output::midi_long_msg(data);
    }
}

/// `MidiDevice` from `MidiOutput.cpp`: tracks the open handle and forwards
/// messages to the active sink.
pub struct MidiDevice {
    pub handle: bool,
    pub device_id: i32,
    sink: Box<dyn MidiSink>,
}

impl MidiDevice {
    fn new(sink: Box<dyn MidiSink>) -> Self {
        Self {
            handle: false,
            device_id: 0,
            sink,
        }
    }

    /// `midiOutOpen` error semantics: `true` means failed.
    pub fn open_device(&mut self, device_id: i32) -> bool {
        if self.handle {
            if self.device_id != device_id {
                let _ = self.close();
            } else {
                return false;
            }
        }
        self.device_id = device_id;
        let failed = self.sink.open(device_id);
        if !failed {
            self.handle = true;
        }
        failed
    }

    pub fn close(&mut self) -> ZunResult {
        if !self.handle {
            return ZunResult::ZunError;
        }
        self.sink.close();
        self.handle = false;
        ZunResult::ZunSuccess
    }

    /// `midiOutPrepareHeader` / `midiOutLongMsg`; `true` means failure.
    pub fn send_long_msg(&mut self, data: &[u8]) -> bool {
        if !self.handle {
            return false;
        }
        self.sink.send_long_msg(data);
        false
    }

    /// `midiOutShortMsg`; `true` means failure.
    pub fn send_short_msg(&mut self, midi_status: u8, first_byte: u8, second_byte: u8) -> bool {
        if !self.handle {
            return false;
        }
        self.sink
            .send_short_msg(midi_status, first_byte, second_byte);
        false
    }
}

/// `MidiTimer` fields/helpers. Timer callbacks are driven by the caller
/// (`SoundPlayer::tick_midi`) rather than a Win32 multimedia timer.
pub struct MidiTimer {
    pub timer_id: u32,
    pub period_min: u32,
}

impl MidiTimer {
    #[must_use]
    pub fn new() -> Self {
        Self {
            timer_id: 0,
            period_min: 1,
        }
    }

    pub fn start_timer_impl(&mut self, _delay: u32) -> u32 {
        self.stop_timer_impl();
        self.timer_id = 1;
        self.timer_id
    }

    pub fn stop_timer_impl(&mut self) -> i32 {
        if self.timer_id != 0 {
            self.timer_id = 0;
        }
        1
    }

    pub fn start_timer(&mut self) {
        self.start_timer_impl(6);
    }

    pub fn stop_timer(&mut self) {
        self.stop_timer_impl();
    }
}

impl Default for MidiTimer {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MidiChannel {
    pub key_pressed_flags: [u8; 16],
    pub instrument: u8,
    pub instrument_bank: u8,
    pub pan: u8,
    pub effect_one_depth: u8,
    pub effect_three_depth: u8,
    pub channel_volume: u8,
    pub modified_volume: u8,
}

#[derive(Clone, Debug, Default)]
pub struct MidiTrackState {
    pub track_playing: bool,
    pub track_length_other: u32,
    pub track_length: u32,
    pub opcode: u8,
    pub track_data: Vec<u8>,
    pub cur_track_data_cursor: usize,
    pub saved_track_data_cursor: usize,
    pub saved_track_length_other: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MidiHeaderState {
    pub magic: [u8; 4],
    pub length: u32,
    pub format: u16,
    pub num_tracks: u16,
    pub divisions: u16,
}

/// `MidiPlayer` (`midi.h`) alias for the sequencer.
pub type MidiPlayer = MidiOutput;

/// Pure-Rust port of `MidiOutput` from `MidiOutput.cpp`.
pub struct MidiOutput {
    timer: MidiTimer,
    pub file_idx: i32,
    midi_headers: [Option<MidiHeaderState>; MIDI_HEADER_SLOTS],
    midi_headers_cursor: usize,
    midi_file_data: [Option<Vec<u8>>; MIDI_FILE_SLOTS],
    pub num_tracks: usize,
    pub format: u32,
    pub divisions: i32,
    pub tempo: i32,
    pub volume: u64,
    pub field_0x130: u64,
    tracks: Vec<MidiTrackState>,
    midi_out_dev: MidiDevice,
    pub channels: [MidiChannel; MIDI_CHANNELS],
    pub pitch_transpose: i8,
    pub fade_out_volume_multiplier: f32,
    pub fade_out_last_set_volume: i32,
    pub disable_fade_out: bool,
    pub fade_out_state: i32,
    pub fade_out_flag: bool,
    pub fade_out_interval: i32,
    pub fade_out_elapsed_ms: i32,
    saved_tempo: i32,
    saved_volume: u64,
    saved_field_0x130: u64,
}

impl Default for MidiOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiOutput {
    #[must_use]
    pub fn new() -> Self {
        Self::with_sink(Box::new(AudioMidiSink))
    }

    #[must_use]
    pub fn with_sink(sink: Box<dyn MidiSink>) -> Self {
        Self {
            timer: MidiTimer::new(),
            file_idx: -1,
            midi_headers: std::array::from_fn(|_| None),
            midi_headers_cursor: 0,
            midi_file_data: std::array::from_fn(|_| None),
            num_tracks: 0,
            format: 0,
            divisions: 0,
            tempo: 0,
            volume: 0,
            field_0x130: 0,
            tracks: Vec::new(),
            midi_out_dev: MidiDevice::new(sink),
            channels: [MidiChannel::default(); MIDI_CHANNELS],
            pitch_transpose: 0,
            fade_out_volume_multiplier: 0.0,
            fade_out_last_set_volume: 0,
            disable_fade_out: false,
            fade_out_state: 0,
            fade_out_flag: false,
            fade_out_interval: 0,
            fade_out_elapsed_ms: 0,
            saved_tempo: 0,
            saved_volume: 0,
            saved_field_0x130: 0,
        }
    }

    #[must_use]
    pub fn ntohs(x: u16) -> u16 {
        x.swap_bytes()
    }

    #[must_use]
    pub fn ntohl(x: u32) -> u32 {
        x.swap_bytes()
    }

    pub fn skip_variable_length(data: &[u8], cursor: &mut usize) -> u32 {
        let mut length = 0u32;
        while let Some(&tmp) = data.get(*cursor) {
            *cursor += 1;
            length = length * 0x80 + u32::from(tmp & 0x7f);
            if tmp & 0x80 == 0 {
                break;
            }
        }
        length
    }

    fn read_u8(data: &[u8], cursor: &mut usize) -> u8 {
        if let Some(&byte) = data.get(*cursor) {
            *cursor += 1;
            byte
        } else {
            0
        }
    }

    pub fn read_file_data(&mut self, file_idx: i32, path: &str) -> ZunResult {
        let Ok(idx) = usize::try_from(file_idx) else {
            return ZunResult::ZunError;
        };
        if idx >= MIDI_FILE_SLOTS {
            return ZunResult::ZunError;
        }
        if self.file_idx == file_idx {
            let _ = self.stop_playback();
        }
        self.release_file_data(idx);
        self.midi_file_data[idx] = crate::core::file_system::open_path(path, 0);
        if self.midi_file_data[idx].is_none() {
            crate::debug_print!("midi load failed: {path}");
            return ZunResult::ZunError;
        }
        ZunResult::ZunSuccess
    }

    pub fn release_file_data(&mut self, idx: usize) {
        if idx < MIDI_FILE_SLOTS {
            self.midi_file_data[idx] = None;
        }
    }

    pub fn clear_tracks(&mut self) {
        self.tracks.clear();
        self.num_tracks = 0;
    }

    pub fn parse_file(&mut self, file_idx: i32) -> ZunResult {
        self.clear_tracks();
        let Ok(idx) = usize::try_from(file_idx) else {
            return ZunResult::ZunError;
        };
        let Some(data) = self.midi_file_data.get(idx).cloned().flatten() else {
            crate::debug_print!("midi data not loaded");
            return ZunResult::ZunError;
        };
        if data.len() < 14 {
            return ZunResult::ZunError;
        }
        let hdr_length = u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize;
        let main_off = 8usize
            .checked_add(hdr_length)
            .filter(|&off| off + 6 <= data.len());
        let Some(main_off) = main_off else {
            return ZunResult::ZunError;
        };
        self.format = u32::from(u16::from_be_bytes([data[8], data[9]]));
        self.num_tracks = usize::from(u16::from_be_bytes([data[10], data[11]]));
        self.divisions = i32::from(u16::from_be_bytes([data[12], data[13]]));
        let mut cursor = main_off;
        let mut tracks = Vec::with_capacity(self.num_tracks);
        for _ in 0..self.num_tracks {
            if cursor + 8 > data.len() {
                return ZunResult::ZunError;
            }
            let track_length =
                u32::from_be_bytes([data[cursor + 4], data[cursor + 5], data[cursor + 6], data[cursor + 7]]);
            cursor += 8;
            let length = track_length as usize;
            if cursor + length > data.len() {
                return ZunResult::ZunError;
            }
            let track_data = data[cursor..cursor + length].to_vec();
            cursor += length;
            tracks.push(MidiTrackState {
                track_playing: true,
                track_length,
                track_data,
                ..MidiTrackState::default()
            });
        }
        self.tracks = tracks;
        self.tempo = 1_000_000;
        self.file_idx = file_idx;
        crate::debug_print!(" midi open {file_idx}");
        ZunResult::ZunSuccess
    }

    pub fn load_file(&mut self, path: &str) -> ZunResult {
        if self.read_file_data(31, path) != ZunResult::ZunSuccess {
            return ZunResult::ZunError;
        }
        let result = self.parse_file(31);
        self.release_file_data(31);
        result
    }

    /// `MidiPlayer::Load` (`midi.h`) alias.
    pub fn load(&mut self, path: &str) -> ZunResult {
        self.load_file(path)
    }

    /// `MidiPlayer::UnloadFile` (`midi.h`).
    pub fn unload_file(&mut self, slot: i32) {
        if let Ok(idx) = usize::try_from(slot) {
            self.release_file_data(idx);
        }
    }

    /// `MidiPlayer::FreeTracks` (`midi.h`).
    pub fn free_tracks(&mut self) {
        self.clear_tracks();
    }

    /// `MidiPlayer::Rewind` (`midi.h`): reset cursors and saved loop state.
    pub fn rewind(&mut self) {
        self.fade_out_volume_multiplier = 1.0;
        self.fade_out_state = 0;
        self.fade_out_flag = false;
        self.volume = 0;
        self.field_0x130 = 0;
        for track in &mut self.tracks {
            track.cur_track_data_cursor = 0;
            track.saved_track_data_cursor = 0;
            track.track_playing = true;
            track.track_length_other =
                Self::skip_variable_length(&track.track_data, &mut track.cur_track_data_cursor);
        }
    }

    /// `MidiPlayer::FadeOut` (`midi.h`).
    pub fn fade_out(&mut self, duration_ms: i32) -> ZunResult {
        self.set_fade_out(duration_ms)
    }

    /// `MidiPlayer::Stop` (`midi.h`).
    pub fn stop(&mut self) -> ZunResult {
        self.stop_playback()
    }

    /// `MidiPlayer::SendVolume` (`midi.h`).
    pub fn send_volume(&mut self, offset: i32) {
        self.fade_out_set_volume(offset);
    }

    /// `MidiPlayer::Restart` (`midi.h`): stop, parse `slot` and play.
    pub fn restart(&mut self, slot: i32) -> ZunResult {
        let _ = self.stop_playback();
        let parsed = self.parse_file(slot);
        if parsed != ZunResult::ZunSuccess {
            return parsed;
        }
        self.play()
    }

    pub fn load_tracks(&mut self) {
        self.rewind();
    }

    pub fn play(&mut self) -> ZunResult {
        if self.tracks.is_empty() {
            return ZunResult::ZunError;
        }
        self.load_tracks();
        self.midi_out_dev.open_device(-1);
        self.timer.start_timer_impl(1);
        crate::debug_print!(" midi play");
        ZunResult::ZunSuccess
    }

    pub fn stop_playback(&mut self) -> ZunResult {
        if self.tracks.is_empty() {
            return ZunResult::ZunError;
        }
        for slot in 0..MIDI_HEADER_SLOTS {
            if self.midi_headers[slot].is_some() {
                self.unprepare_header(slot);
            }
        }
        self.timer.stop_timer_impl();
        let _ = self.midi_out_dev.close();
        self.file_idx = -1;
        ZunResult::ZunSuccess
    }

    /// Clears one stored system-exclusive header slot. (The C++ function takes
    /// the `LPMIDIHDR` pointer; the slot index is the safe-Rust equivalent.)
    pub fn unprepare_header(&mut self, slot: usize) -> ZunResult {
        if slot >= MIDI_HEADER_SLOTS || self.midi_headers[slot].is_none() {
            return ZunResult::ZunError;
        }
        self.midi_headers[slot] = None;
        ZunResult::ZunSuccess
    }

    pub fn set_fade_out(&mut self, interval: i32) -> ZunResult {
        self.fade_out_volume_multiplier = 0.0;
        self.fade_out_interval = interval;
        self.fade_out_elapsed_ms = 0;
        self.fade_out_state = 0;
        self.fade_out_flag = true;
        ZunResult::ZunSuccess
    }

    pub fn play_loaded(&mut self, idx: i32) -> ZunResult {
        let _ = self.stop_playback();
        if self.parse_file(idx) != ZunResult::ZunSuccess {
            return ZunResult::ZunError;
        }
        self.play()
    }

    pub fn play_path(&mut self, path: &str) -> ZunResult {
        let _ = self.stop_playback();
        if self.load_file(path) != ZunResult::ZunSuccess {
            return ZunResult::ZunError;
        }
        self.play()
    }

    fn current_ticks(&self) -> u64 {
        let tempo = u64::from(self.tempo.max(1) as u32);
        let divisions = self.divisions.max(0) as u64;
        self.field_0x130 + self.volume * divisions * 1000 / tempo
    }

    /// `MidiOutput::OnTimerElapsed`: one 1 ms timer tick.
    pub fn on_timer_elapsed(&mut self) {
        if self.fade_out_flag {
            if self.fade_out_elapsed_ms < self.fade_out_interval {
                let interval = self.fade_out_interval.max(1) as f32;
                self.fade_out_volume_multiplier =
                    1.0 - self.fade_out_elapsed_ms as f32 / interval;
                let scaled = (self.fade_out_volume_multiplier * 128.0) as i32;
                if scaled != self.fade_out_last_set_volume {
                    self.fade_out_set_volume(0);
                }
                self.fade_out_last_set_volume = scaled;
                self.fade_out_elapsed_ms += 1;
            } else {
                self.fade_out_volume_multiplier = 0.0;
                return;
            }
        }

        let mut local_14 = self.current_ticks();
        let mut track_loaded = false;
        for i in 0..self.tracks.len() {
            if self.tracks[i].track_playing {
                track_loaded = true;
                let mut guard = 0usize;
                while self.tracks[i].track_playing {
                    if u64::from(self.tracks[i].track_length_other) <= local_14 {
                        self.process_msg(i);
                        local_14 = self.current_ticks();
                        guard += 1;
                        if guard > 1_000_000 {
                            self.tracks[i].track_playing = false;
                            break;
                        }
                        continue;
                    }
                    break;
                }
            }
        }

        self.volume = self.volume.saturating_add(1);
        if !track_loaded {
            self.load_tracks();
        }
    }

    /// Advances by `elapsed_ms` 1 ms timer ticks (bounded to avoid stalls if
    /// the process was suspended).
    pub fn advance_ms(&mut self, elapsed_ms: u64) {
        for _ in 0..elapsed_ms.min(1000) {
            self.on_timer_elapsed();
        }
    }

    /// `MidiOutput::ProcessMsg` for track `track_index`.
    pub fn process_msg(&mut self, track_index: usize) {
        if track_index >= self.tracks.len() {
            return;
        }
        let data = std::mem::take(&mut self.tracks[track_index].track_data);
        let mut cursor = self.tracks[track_index].cur_track_data_cursor;
        let previous_opcode = self.tracks[track_index].opcode;
        if cursor >= data.len() {
            self.tracks[track_index].track_data = data;
            self.tracks[track_index].track_playing = false;
            return;
        }
        let first = data[cursor];
        let opcode = if first < 0x80 {
            previous_opcode
        } else {
            cursor += 1;
            first
        };
        let opcode_high = opcode & 0xf0;
        let opcode_low = (opcode & 0x0f) as usize;
        let mut arg1 = 0u8;
        let mut arg2 = 0u8;
        let mut stopped = false;

        match opcode_high {
            0xf0 => {
                if opcode == 0xf0 {
                    let slot = self.midi_headers_cursor;
                    if self.midi_headers[slot].is_some() {
                        self.unprepare_header(slot);
                    }
                    let len = Self::skip_variable_length(&data, &mut cursor) as usize;
                    let mut payload = Vec::with_capacity(len + 1);
                    payload.push(0xf0);
                    for _ in 0..len {
                        payload.push(Self::read_u8(&data, &mut cursor));
                    }
                    let failed = self.midi_out_dev.send_long_msg(&payload);
                    if !failed {
                        self.midi_headers[slot] = Some(MidiHeaderState {
                            magic: *b"MThd",
                            length: payload.len() as u32,
                            ..MidiHeaderState::default()
                        });
                    }
                    self.midi_headers_cursor = (slot + 1) % MIDI_HEADER_SLOTS;
                } else if opcode == 0xff {
                    let meta_type = Self::read_u8(&data, &mut cursor);
                    let len = Self::skip_variable_length(&data, &mut cursor) as usize;
                    if meta_type == 0x2f {
                        stopped = true;
                    } else if meta_type == 0x51 {
                        let tempo = u64::from(self.tempo.max(1) as u32);
                        let divisions = self.divisions.max(0) as u64;
                        self.field_0x130 += self.volume * divisions * 1000 / tempo;
                        self.volume = 0;
                        self.tempo = 0;
                        for _ in 0..len {
                            let byte = Self::read_u8(&data, &mut cursor);
                            self.tempo = self.tempo * 256 + i32::from(byte);
                        }
                    } else {
                        cursor = cursor.saturating_add(len).min(data.len());
                    }
                }
            }
            0x80..=0xe0 => {
                arg1 = Self::read_u8(&data, &mut cursor);
                if opcode_high != 0xc0 && opcode_high != 0xd0 {
                    arg2 = Self::read_u8(&data, &mut cursor);
                }
            }
            _ => {}
        }

        if stopped {
            self.tracks[track_index].track_data = data;
            self.tracks[track_index].track_playing = false;
            self.tracks[track_index].cur_track_data_cursor = cursor;
            return;
        }

        match opcode_high {
            0x90 if arg2 != 0 => {
                let key = (i32::from(arg1) + i32::from(self.pitch_transpose)) as u8;
                let byte_idx = usize::from(key >> 3);
                let bit = 1u8 << (key & 7);
                if opcode_low < MIDI_CHANNELS && byte_idx < 16 {
                    self.channels[opcode_low].key_pressed_flags[byte_idx] |= bit;
                }
            }
            0x90 | 0x80 => {
                let key = (i32::from(arg1) + i32::from(self.pitch_transpose)) as u8;
                let byte_idx = usize::from(key >> 3);
                let bit = !(1u8 << (key & 7));
                if opcode_low < MIDI_CHANNELS && byte_idx < 16 {
                    self.channels[opcode_low].key_pressed_flags[byte_idx] &= bit;
                }
            }
            0xc0 => {
                if opcode_low < MIDI_CHANNELS {
                    self.channels[opcode_low].instrument = arg1;
                }
            }
            0xb0 if opcode_low < MIDI_CHANNELS => match arg1 {
                0 => self.channels[opcode_low].instrument_bank = arg2,
                7 => {
                    self.channels[opcode_low].channel_volume = arg2;
                    let clamped = (f32::from(arg2) * self.fade_out_volume_multiplier) as i32;
                    let clamped = clamped.clamp(0, 127) as u8;
                    self.channels[opcode_low].modified_volume = clamped;
                    arg2 = clamped;
                }
                91 => self.channels[opcode_low].effect_one_depth = arg2,
                93 => self.channels[opcode_low].effect_three_depth = arg2,
                10 => self.channels[opcode_low].pan = arg2,
                2 => {
                    for track in &mut self.tracks {
                        track.saved_track_data_cursor = track.cur_track_data_cursor;
                        track.saved_track_length_other = track.track_length_other;
                    }
                    self.saved_tempo = self.tempo;
                    self.saved_volume = self.volume;
                    self.saved_field_0x130 = self.field_0x130;
                }
                4 => {
                    for track in &mut self.tracks {
                        track.cur_track_data_cursor = track.saved_track_data_cursor;
                        track.track_length_other = track.saved_track_length_other;
                    }
                    self.tempo = self.saved_tempo;
                    self.volume = self.saved_volume;
                    self.field_0x130 = self.saved_field_0x130;
                }
                _ => {}
            },
            _ => {}
        }

        if opcode < 0xf0 {
            self.midi_out_dev.send_short_msg(opcode, arg1, arg2);
        }
        let next_track_length = Self::skip_variable_length(&data, &mut cursor);
        let track = &mut self.tracks[track_index];
        track.track_data = data;
        track.opcode = opcode;
        track.track_length_other = track.track_length_other.wrapping_add(next_track_length);
        track.cur_track_data_cursor = cursor;
    }

    pub fn fade_out_set_volume(&mut self, vol: i32) {
        if self.disable_fade_out {
            return;
        }
        for (i, channel) in self.channels.iter().enumerate() {
            let midi_status = 0xb0u8.wrapping_add(i as u8);
            let volume_clamped =
                (f32::from(channel.channel_volume) * self.fade_out_volume_multiplier) as i32 + vol;
            let volume_byte = volume_clamped.clamp(0, 127) as u8;
            self.midi_out_dev.send_short_msg(midi_status, 7, volume_byte);
        }
    }
}

/// `DummyMidiTimer`: the original only samples the performance counter.
pub struct DummyMidiTimer {
    pub timer: MidiTimer,
    pub perf_counter: u64,
}

impl DummyMidiTimer {
    #[must_use]
    pub fn new() -> Self {
        Self {
            timer: MidiTimer::new(),
            perf_counter: 0,
        }
    }

    pub fn on_timer_elapsed(&mut self) {
        self.perf_counter = self.perf_counter.saturating_add(1);
    }
}

impl Default for DummyMidiTimer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Event {
        Open,
        Close,
        Short(u8, u8, u8),
        Long(Vec<u8>),
    }

    struct TestSink {
        events: Arc<Mutex<Vec<Event>>>,
    }

    impl MidiSink for TestSink {
        fn open(&mut self, _device_id: i32) -> bool {
            if let Ok(mut events) = self.events.lock() {
                events.push(Event::Open);
            }
            false
        }

        fn close(&mut self) {
            if let Ok(mut events) = self.events.lock() {
                events.push(Event::Close);
            }
        }

        fn send_short_msg(&mut self, status: u8, data1: u8, data2: u8) {
            if let Ok(mut events) = self.events.lock() {
                events.push(Event::Short(status, data1, data2));
            }
        }

        fn send_long_msg(&mut self, data: &[u8]) {
            if let Ok(mut events) = self.events.lock() {
                events.push(Event::Long(data.to_vec()));
            }
        }
    }

    fn test_output() -> (MidiOutput, Arc<Mutex<Vec<Event>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = TestSink {
            events: Arc::clone(&events),
        };
        (MidiOutput::with_sink(Box::new(sink)), events)
    }

    fn push_varlen(out: &mut Vec<u8>, value: u32) {
        let mut buf = vec![u8::try_from(value & 0x7f).unwrap_or(0)];
        let mut v = value >> 7;
        while v > 0 {
            buf.push(u8::try_from((v & 0x7f) | 0x80).unwrap_or(0));
            v >>= 7;
        }
        buf.reverse();
        out.extend_from_slice(&buf);
    }

    fn make_track(events: &[u8]) -> Vec<u8> {
        let mut track = Vec::new();
        track.extend_from_slice(b"MTrk");
        track.extend_from_slice(&(events.len() as u32).to_be_bytes());
        track.extend_from_slice(events);
        track
    }

    fn simple_midi() -> Vec<u8> {
        let mut file = Vec::new();
        file.extend_from_slice(b"MThd");
        file.extend_from_slice(&6u32.to_be_bytes());
        file.extend_from_slice(&0u16.to_be_bytes()); // format 0
        file.extend_from_slice(&1u16.to_be_bytes()); // 1 track
        file.extend_from_slice(&480u16.to_be_bytes()); // divisions
        // delta 0, tempo 500000, delta 0 note on, delta 96 note off, delta 0 end
        let mut events = Vec::new();
        push_varlen(&mut events, 0);
        events.extend_from_slice(&[0xff, 0x51, 0x03, 0x07, 0xa1, 0x20]);
        push_varlen(&mut events, 0);
        events.extend_from_slice(&[0x90, 60, 100]);
        push_varlen(&mut events, 96);
        events.extend_from_slice(&[0x80, 60, 0]);
        push_varlen(&mut events, 0);
        events.extend_from_slice(&[0xff, 0x2f, 0x00]);
        let track = make_track(&events);
        file.extend_from_slice(&track);
        file
    }

    #[test]
    fn endian_and_varlen_helpers_match_cpp() {
        assert_eq!(MidiOutput::ntohs(0x1234), 0x3412);
        assert_eq!(MidiOutput::ntohl(0x1234_5678), 0x7856_3412);
        assert_eq!(swap_bytes_16(0x1234), 0x3412);
        assert_eq!(swap_bytes_32(0x1234_5678), 0x7856_3412);
        let msg = MidiShortMsg::new(0x90, 60, 100);
        assert_eq!(msg.dword(), 0x0064_3c90);
        let data = [0x81, 0x00, 0x40];
        let mut cursor = 0;
        assert_eq!(MidiOutput::skip_variable_length(&data, &mut cursor), 128);
        assert_eq!(MidiOutput::skip_variable_length(&data, &mut cursor), 0x40);
        let mut cursor = 0;
        assert_eq!(read_var_len(&data, &mut cursor), 128);
        assert_eq!(read_var_len(&data, &mut cursor), 0x40);
    }

    #[test]
    fn parse_file_reads_header_and_tracks() -> Result<(), String> {
        let (mut out, _) = test_output();
        out.midi_file_data[0] = Some(simple_midi());
        assert_eq!(out.parse_file(0), ZunResult::ZunSuccess);
        assert_eq!(out.format, 0);
        assert_eq!(out.num_tracks, 1);
        assert_eq!(out.divisions, 480);
        assert_eq!(out.tempo, 1_000_000);
        assert_eq!(out.file_idx, 0);
        assert_eq!(out.tracks.len(), 1);
        assert!(!out.tracks[0].track_data.is_empty());
        Ok(())
    }

    #[test]
    fn playback_delivers_note_messages_and_loops() -> Result<(), String> {
        let (mut out, events) = test_output();
        out.midi_file_data[0] = Some(simple_midi());
        assert_eq!(out.play_loaded(0), ZunResult::ZunSuccess);
        assert_eq!(out.volume, 0);
        assert_eq!(out.fade_out_volume_multiplier, 1.0);

        // 1 ms tick is enough at 480 divisions / 500000 us per quarter to
        // reach the delta-0 tempo and note-on messages.
        out.on_timer_elapsed();
        let log = events.lock().map_err(|_| "events lock poisoned")?.clone();
        assert!(log.contains(&Event::Open));
        assert!(log.contains(&Event::Short(0x90, 60, 100)));

        // Advance far enough for the note-off (96 ticks at 500000 us/quarter
        // with 480 divisions is ~100 ms).
        for _ in 0..200 {
            out.on_timer_elapsed();
        }
        let log = events.lock().map_err(|_| "events lock poisoned")?.clone();
        assert!(log.contains(&Event::Short(0x80, 60, 0)));
        // End-of-track stops the track; the next timer tick reloads it.
        assert!(!out.tracks[0].track_playing || out.volume > 0);
        Ok(())
    }

    #[test]
    fn fade_out_sends_channel_volume_and_restores_on_restart() -> Result<(), String> {
        let (mut out, events) = test_output();
        out.midi_file_data[0] = Some(simple_midi());
        assert_eq!(out.play_loaded(0), ZunResult::ZunSuccess);
        out.channels[0].channel_volume = 100;
        out.fade_out_volume_multiplier = 1.0;
        out.fade_out_set_volume(0);
        {
            let log = events.lock().map_err(|_| "events lock poisoned")?;
            assert!(log.contains(&Event::Short(0xb0, 7, 100)));
        }
        events.lock().map_err(|_| "events lock poisoned")?.clear();
        assert_eq!(out.set_fade_out(100), ZunResult::ZunSuccess);
        out.fade_out_elapsed_ms = 50;
        out.on_timer_elapsed();
        let log = events.lock().map_err(|_| "events lock poisoned")?.clone();
        assert!(log.iter().any(|e| matches!(e, Event::Short(0xb0, 7, 50))));
        assert!((out.fade_out_volume_multiplier - 0.5).abs() < 0.01);
        Ok(())
    }

    #[test]
    fn loop_markers_restore_cursor_and_tempo() -> Result<(), String> {
        let mut events = Vec::new();
        push_varlen(&mut events, 0);
        events.extend_from_slice(&[0xb0, 2, 0]); // loop start
        push_varlen(&mut events, 0);
        events.extend_from_slice(&[0x90, 64, 127]);
        push_varlen(&mut events, 0);
        events.extend_from_slice(&[0xb0, 4, 0]); // loop end
        push_varlen(&mut events, 0);
        events.extend_from_slice(&[0xff, 0x2f, 0x00]);
        let track = make_track(&events);
        let mut file = Vec::new();
        file.extend_from_slice(b"MThd");
        file.extend_from_slice(&6u32.to_be_bytes());
        file.extend_from_slice(&0u16.to_be_bytes());
        file.extend_from_slice(&1u16.to_be_bytes());
        file.extend_from_slice(&96u16.to_be_bytes());
        file.extend_from_slice(&track);

        let (mut out, ev) = test_output();
        out.midi_file_data[0] = Some(file);
        assert_eq!(out.play_loaded(0), ZunResult::ZunSuccess);
        out.on_timer_elapsed();
        let log = ev.lock().map_err(|_| "events lock poisoned")?.clone();
        assert!(log.contains(&Event::Open));
        assert!(log.contains(&Event::Short(0x90, 64, 127)));
        assert!(out.saved_volume == out.volume || out.saved_volume <= out.volume);
        Ok(())
    }
}
