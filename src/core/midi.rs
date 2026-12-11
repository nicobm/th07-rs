//! `MidiSub.hpp` — Standard MIDI File structures and opcode constants.

use crate::compat::BOOL;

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
