//! Real-time stereo audio output via pure-Rust [`oxisound_pulse`] + [`oxisound_core`].
//!
//! 100% safe, pure Rust with **zero** C audio libraries (`no alsa-lib`,
//! `no libpulse`, `no cpal`, `no pkg-config`): `oxisound-pulse` speaks the
//! PulseAudio native IPC protocol directly over Unix sockets, supporting both
//! PipeWire (`pipewire-pulse`) and PulseAudio out of the box.
//!
//! Provides both the blocking `play_pcm_i16` / `play_asset_sfx` helpers used
//! by `tools/play_sfx.rs` and a real-time stereo mixer used by
//! [`crate::sound::sound_player::SoundPlayer`] for BGM (`.wav` + `.pos` loop
//! points and fade-out) and polyphonic SFX.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use oxisound_core::{OutputStream, OxiSoundError, StreamConfig};
use oxisound_pulse::{PULSE_COOKIE_LENGTH, PulseDevice, PulseDeviceRole};

const MAX_SFX_SLOTS: usize = 38;
const MAX_ACTIVE_SFX_VOICES: usize = 32;
const MIXER_SAMPLE_RATE: u32 = 44_100;
const CHUNK_FRAMES: usize = 512;
const STREAM_BUFFER_SECS: f32 = 0.08;

const AUDIO_DEBUG_HISTORY_LIMIT: usize = 96;
static AUDIO_DEBUG_HISTORY: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn push_debug_history(history: &mut Vec<String>, line: String, limit: usize) {
    if limit == 0 {
        return;
    }
    if history.len() >= limit {
        history.remove(0);
    }
    history.push(line);
}

/// Prints audio-backend diagnostics to `stderr` when `TH07_AUDIO_DEBUG=1` and
/// always keeps a bounded in-memory tail for startup failure reports.
pub(crate) fn audio_debug(args: std::fmt::Arguments<'_>) {
    let line = format!("[audio] {args}");
    if std::env::var_os("TH07_AUDIO_DEBUG").is_some() {
        eprintln!("{line}");
    }
    if let Ok(mut history) = AUDIO_DEBUG_HISTORY
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
    {
        push_debug_history(&mut history, line, AUDIO_DEBUG_HISTORY_LIMIT);
    }
}

/// Returns the bounded recent audio diagnostic history for failure reports.
#[must_use]
pub fn recent_audio_debug() -> Vec<String> {
    AUDIO_DEBUG_HISTORY
        .get()
        .and_then(|history| history.lock().ok())
        .map(|history| history.clone())
        .unwrap_or_default()
}

fn fallback_cookie_path(
    pulse_cookie: Option<&str>,
    xdg_config_home: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    if let Some(path) = pulse_cookie.filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(path));
    }
    if let Some(config_home) = xdg_config_home.filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(config_home).join("pulse/cookie"));
    }
    home.filter(|s| !s.is_empty())
        .map(|home| PathBuf::from(home).join(".config/pulse/cookie"))
}

fn new_pulse_cookie_bytes() -> [u8; PULSE_COOKIE_LENGTH] {
    use std::io::Read as _;
    let mut bytes = [0u8; PULSE_COOKIE_LENGTH];
    if let Ok(mut random) = std::fs::File::open("/dev/urandom")
        && random.read_exact(&mut bytes).is_err()
    {
        bytes.fill(0);
    }
    bytes
}

fn write_pulse_cookie_file(path: &Path) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(&new_pulse_cookie_bytes())
}

/// `pipewire-pulse` rejects the zero-length cookie that `oxisound-pulse`
/// sends when no `~/.config/pulse/cookie` file exists. Ensure a 256-byte
/// cookie exists at the standard location before opening the default sink.
fn ensure_pulse_cookie_file() {
    let existing = oxisound_pulse::resolve_cookie_path(&oxisound_pulse::ProcessEnv);
    let valid_existing = existing.as_ref().is_some_and(|path| {
        std::fs::metadata(path).is_ok_and(|meta| meta.len() == PULSE_COOKIE_LENGTH as u64)
    });
    if valid_existing {
        return;
    }
    let path = existing.or_else(|| {
        fallback_cookie_path(
            std::env::var("PULSE_COOKIE").ok().as_deref(),
            std::env::var("XDG_CONFIG_HOME").ok().as_deref(),
            std::env::var("HOME").ok().as_deref(),
        )
    });
    let Some(path) = path else {
        audio_debug(format_args!(
            "PulseAudio cookie missing and no fallback path available"
        ));
        return;
    };
    audio_debug(format_args!(
        "ensuring 256-byte PulseAudio cookie at {}",
        path.display()
    ));
    if let Err(err) = write_pulse_cookie_file(&path) {
        audio_debug(format_args!(
            "could not write PulseAudio cookie {}: {err}",
            path.display()
        ));
    }
}

/// Opens a PulseAudio/PipeWire output stream using the pure-Rust
/// `oxisound-pulse` native-protocol backend directly (no `oxisound` facade /
/// `cpal`/`alsa`/`libpulse` path can ever be pulled in).
fn pulse_output(config: StreamConfig) -> Result<Box<dyn OutputStream>, OxiSoundError> {
    ensure_pulse_cookie_file();
    let device = PulseDevice::open_default(PulseDeviceRole::Sink, crate::app::WINDOW_TITLE)?;
    let stream = device.open_output_concrete(config)?;
    Ok(Box::new(stream))
}

/// Plays interleaved 16-bit PCM via pure-Rust `oxisound-pulse` and waits for
/// playback to finish.
pub fn play_pcm_i16(samples: &[i16], sample_rate: u32, channels: u16) -> Result<(), String> {
    if samples.is_empty() || sample_rate == 0 || channels == 0 {
        return Ok(());
    }
    let config = StreamConfig::builder()
        .sample_rate(sample_rate)
        .channels(channels)
        .buffer_capacity_secs(0.5)
        .build();
    let mut stream =
        pulse_output(config).map_err(|e| format!("oxisound-pulse open failed: {e}"))?;
    let floats: Vec<f32> = samples.iter().map(|&s| f32::from(s) / 32768.0).collect();
    let chunk_samples = CHUNK_FRAMES * usize::from(channels);
    for chunk in floats.chunks(chunk_samples) {
        loop {
            match stream.write(chunk) {
                Ok(()) => break,
                Err(OxiSoundError::Overrun(_)) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => return Err(format!("oxisound-pulse write failed: {e}")),
            }
        }
    }
    let total_frames = samples.len() / usize::from(channels);
    let duration_ms = ((total_frames as u64) * 1000 / u64::from(sample_rate)).max(50) + 100;
    std::thread::sleep(Duration::from_millis(duration_ms));
    Ok(())
}

fn le_u16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn le_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Parses the 8/16-bit PCM WAVs shipped inside the game's PBG3 archives.
#[must_use]
pub fn parse_pcm_wav(bytes: &[u8]) -> Option<(u32, u16, Vec<i16>)> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut fmt = None;
    let mut data = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = le_u32(bytes, pos + 4) as usize;
        let start = pos + 8;
        if start + size > bytes.len() {
            break;
        }
        if id == b"fmt " && size >= 16 {
            fmt = Some((
                le_u32(bytes, start + 4),
                le_u16(bytes, start + 2),
                le_u16(bytes, start + 14),
            ));
        } else if id == b"data" {
            data = Some(start..start + size);
        }
        pos = start + size + (size & 1);
    }
    let (sample_rate, channels, bits) = fmt?;
    let range = data?;
    let bytes = &bytes[range];
    let samples: Vec<i16> = match bits {
        16 => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| i16::from_le_bytes(pair))
            .collect(),
        8 => bytes
            .iter()
            .map(|&byte| (i16::from(byte) - 128) << 8)
            .collect(),
        _ => return None,
    };
    Some((sample_rate, channels, samples))
}

#[derive(Clone)]
struct StereoClip {
    sample_rate: u32,
    frames: usize,
    /// Interleaved stereo `f32` in `[-1.0, 1.0]`.
    samples: Arc<[f32]>,
}

impl StereoClip {
    fn from_wav_bytes(bytes: &[u8]) -> Option<Self> {
        let (rate, channels, pcm) = parse_pcm_wav(bytes)?;
        if rate == 0 || channels == 0 {
            return None;
        }
        let ch = channels as usize;
        let frames = pcm.len() / ch;
        let mut stereo = Vec::with_capacity(frames * 2);
        for f in 0..frames {
            let base = f * ch;
            let l = f32::from(pcm[base]) / 32768.0;
            let r = if ch > 1 {
                f32::from(pcm[base + 1]) / 32768.0
            } else {
                l
            };
            stereo.push(l);
            stereo.push(r);
        }
        Some(Self {
            sample_rate: rate,
            frames,
            samples: Arc::from(stereo),
        })
    }

    #[inline]
    fn sample_at(&self, frame_pos: f64) -> (f32, f32) {
        if self.frames == 0 {
            return (0.0, 0.0);
        }
        let idx = (frame_pos as usize).min(self.frames - 1);
        let next = (idx + 1).min(self.frames - 1);
        let frac = (frame_pos - idx as f64) as f32;
        let i0 = idx * 2;
        let i1 = next * 2;
        let l = self.samples[i0] + (self.samples[i1] - self.samples[i0]) * frac;
        let r = self.samples[i0 + 1] + (self.samples[i1 + 1] - self.samples[i0 + 1]) * frac;
        (l, r)
    }
}

struct BgmState {
    clip: Option<StereoClip>,
    playing: bool,
    paused: bool,
    looping: bool,
    loop_start: usize,
    loop_end: usize,
    cursor: f64,
    gain: f32,
    fade_step_per_sample: f32,
}

impl Default for BgmState {
    fn default() -> Self {
        Self {
            clip: None,
            playing: false,
            paused: false,
            looping: false,
            loop_start: 0,
            loop_end: 0,
            cursor: 0.0,
            gain: 1.0,
            fade_step_per_sample: 0.0,
        }
    }
}

impl BgmState {
    /// `CStreamingSound::UpdateFadeOut` replacement: convert a fade duration
    /// in seconds into a per-output-sample gain step that reaches zero after
    /// `seconds * output_rate` samples.
    fn begin_fade_out(&mut self, seconds: f32, output_rate: u32) {
        if !self.playing {
            return;
        }
        if seconds <= 0.0 {
            self.playing = false;
            self.gain = 0.0;
            self.fade_step_per_sample = 0.0;
            return;
        }
        let samples = (f64::from(seconds) * f64::from(output_rate.max(8000))).max(1.0);
        self.fade_step_per_sample = (f64::from(self.gain) / samples) as f32;
    }
}

/// `CWaveFile::OpenFromMemory` + `CStreamingSound::HandleWaveStreamNotification`
/// PCM staging: converts interleaved 16-bit PCM frames to stereo floats and
/// duplicates mono channels like the DirectSound mixer path.
fn decode_pcm16_stereo(pcm: &[u8], channels: u16) -> Option<(usize, Vec<f32>)> {
    let ch = usize::from(channels.max(1));
    let bytes_per_frame = ch * 2;
    let frames = pcm.len() / bytes_per_frame;
    if frames == 0 {
        return None;
    }
    let mut samples = Vec::with_capacity(frames * 2);
    for frame in pcm.chunks_exact(bytes_per_frame) {
        let l = i16::from_le_bytes([frame[0], frame[1]]) as f32 / 32768.0;
        let r = if ch >= 2 {
            i16::from_le_bytes([frame[2], frame[3]]) as f32 / 32768.0
        } else {
            l
        };
        samples.push(l);
        samples.push(r);
    }
    Some((frames, samples))
}

/// Clamps loop points stored by `CWaveFile::ResetFile(true)` to the track
/// frame range; invalid ranges loop the whole track.
fn normalize_loop_bounds(frames: usize, loop_start: usize, loop_end: usize) -> (usize, usize) {
    let start = loop_start.min(frames);
    let end = if loop_end > start && loop_end <= frames {
        loop_end
    } else {
        frames
    };
    (start, end)
}

/// DirectSound `SetVolume` millibel attenuation: `10^(mb / 2000)`, clamped to
/// the linear `[0.0, 1.0]` mixer range.
fn millibel_to_gain(volume_mb: i32) -> f32 {
    10.0f32.powf(volume_mb as f32 / 2000.0).clamp(0.0, 1.0)
}

struct SfxVoice {
    clip: StereoClip,
    cursor: f64,
    gain: f32,
}

const MIDI_MAX_VOICES: usize = 64;
const MIDI_CHANNELS: usize = 16;

#[derive(Clone, Copy, Debug)]
struct MidiChannelState {
    program: u8,
    volume: u8,
    pan: u8,
    pitch_bend: i16,
}

impl Default for MidiChannelState {
    fn default() -> Self {
        Self {
            program: 0,
            volume: 100,
            pan: 64,
            pitch_bend: 0,
        }
    }
}

struct MidiVoice {
    channel: usize,
    key: u8,
    program: u8,
    phase: f32,
    frequency: f32,
    velocity: f32,
    envelope: f32,
    releasing: bool,
    age: u32,
}

/// Pure-Rust software MIDI synthesizer backend used by [`crate::midi`].
///
/// The original game sends MIDI messages to the Windows GS Wavetable Synth.
/// This backend implements the same note/channel/control semantics with a
/// safe, dependency-free oscillator synth so MIDI mode is playable on Linux.
struct MidiSynthState {
    channels: [MidiChannelState; MIDI_CHANNELS],
    voices: Vec<MidiVoice>,
}

impl Default for MidiSynthState {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiSynthState {
    fn new() -> Self {
        Self {
            channels: [MidiChannelState::default(); MIDI_CHANNELS],
            voices: Vec::with_capacity(MIDI_MAX_VOICES),
        }
    }

    fn reset(&mut self) {
        self.channels = [MidiChannelState::default(); MIDI_CHANNELS];
        self.voices.clear();
    }

    fn all_notes_off(&mut self) {
        for voice in &mut self.voices {
            voice.releasing = true;
        }
    }

    fn handle_long_msg(&mut self, data: &[u8]) {
        // GM System On / Reset (`F0 7E .. 09 01 F7`): release/reset channels.
        if data.len() >= 5
            && data[0] == 0xf0
            && data[1] == 0x7e
            && data[3] == 0x09
            && (data[4] == 0x01 || data[4] == 0x02)
        {
            self.reset();
        }
    }

    fn handle_short_msg(&mut self, status: u8, data1: u8, data2: u8) {
        let kind = status & 0xf0;
        let channel = usize::from(status & 0x0f);
        if channel >= MIDI_CHANNELS {
            return;
        }
        match kind {
            0x80 => self.note_off(channel, data1),
            0x90 => {
                if data2 == 0 {
                    self.note_off(channel, data1);
                } else {
                    self.note_on(channel, data1, data2);
                }
            }
            0xb0 => match data1 {
                7 => self.channels[channel].volume = data2.min(127),
                10 => self.channels[channel].pan = data2.min(127),
                120 | 123 => self.all_notes_off(),
                121 => {
                    self.channels[channel].volume = 100;
                    self.channels[channel].pan = 64;
                    self.channels[channel].pitch_bend = 0;
                }
                _ => {}
            },
            0xc0 => self.channels[channel].program = data1,
            0xe0 => {
                let value = (i32::from(data2) << 7) | i32::from(data1);
                self.channels[channel].pitch_bend = (value - 8192).clamp(-8192, 8191) as i16;
            }
            _ => {}
        }
    }

    fn note_on(&mut self, channel: usize, key: u8, velocity: u8) {
        self.voices.retain(|v| !(v.channel == channel && v.key == key));
        if self.voices.len() >= MIDI_MAX_VOICES {
            self.voices.remove(0);
        }
        let ch = self.channels[channel];
        let note = f32::from(key) + f32::from(ch.pitch_bend) / 8192.0 * 2.0;
        let frequency = 440.0 * 2.0f32.powf((note - 69.0) / 12.0);
        let age = self.voices.iter().map(|v| v.age).max().unwrap_or(0) + 1;
        self.voices.push(MidiVoice {
            channel,
            key,
            program: ch.program,
            phase: 0.0,
            frequency,
            velocity: f32::from(velocity) / 127.0,
            envelope: 0.0,
            releasing: false,
            age,
        });
    }

    fn note_off(&mut self, channel: usize, key: u8) {
        for voice in &mut self.voices {
            if voice.channel == channel && voice.key == key && !voice.releasing {
                voice.releasing = true;
            }
        }
    }

    fn waveform(program: u8, phase: f32) -> f32 {
        let family = program / 8;
        match family {
            // Piano / chromatic percussion / pads / FX: sine with a soft 2nd harmonic.
            0 | 1 | 8 | 15 => phase.sin() + 0.25 * (phase * 2.0).sin(),
            // Organ / reed: hollow square-ish tone.
            2 | 9 => phase.sin().signum() * 0.55 + 0.25 * phase.sin(),
            // Guitar / bass / ethnic / percussive: triangle.
            3 | 4 | 11 | 12 | 13 => {
                let p = phase.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
                (4.0 * (p - 0.5).abs() - 1.0) * 0.8
            }
            // Strings / brass / synth lead: bright saw-like waveform.
            5 | 6 | 7 | 10 | 14 => {
                let p = phase.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
                (2.0 * p - 1.0) * 0.55 + 0.2 * phase.sin()
            }
            _ => phase.sin(),
        }
    }

    fn mix(&mut self, output_rate: u32) -> (f32, f32) {
        let rate = output_rate.max(8000) as f32;
        let attack_step = 1.0 / (rate * 0.004);
        let release_step = 1.0 / (rate * 0.12);
        let mut out_l = 0.0f32;
        let mut out_r = 0.0f32;
        let mut i = 0usize;
        while i < self.voices.len() {
            let voice = &mut self.voices[i];
            if voice.releasing {
                voice.envelope -= release_step;
                if voice.envelope <= 0.0 {
                    self.voices.swap_remove(i);
                    continue;
                }
            } else if voice.envelope < 0.75 {
                voice.envelope = (voice.envelope + attack_step).min(0.75);
            }

            let ch = self.channels[voice.channel];
            let note = f32::from(voice.key)
                + f32::from(ch.pitch_bend) / 8192.0 * 2.0;
            let frequency = 440.0 * 2.0f32.powf((note - 69.0) / 12.0);
            voice.frequency = frequency;
            let sample = Self::waveform(voice.program, voice.phase);
            let gain = voice.envelope * voice.velocity * f32::from(ch.volume) / 127.0;
            let sample = sample * gain;
            let pan = f32::from(ch.pan) / 127.0;
            out_l += sample * (1.0 - pan * 0.7);
            out_r += sample * (0.3 + pan * 0.7);

            voice.phase += std::f32::consts::TAU * voice.frequency / rate;
            if voice.phase > std::f32::consts::TAU * 1024.0 {
                voice.phase %= std::f32::consts::TAU;
            }
            voice.age = voice.age.saturating_add(1);
            i += 1;
        }
        (out_l, out_r)
    }
}

struct MixerState {
    output_rate: u32,
    bgm: BgmState,
    sfx_clips: [Option<StereoClip>; MAX_SFX_SLOTS],
    voices: Vec<SfxVoice>,
    midi: MidiSynthState,
}

impl MixerState {
    fn new(output_rate: u32) -> Self {
        Self {
            output_rate: output_rate.max(8000),
            bgm: BgmState::default(),
            sfx_clips: [const { None }; MAX_SFX_SLOTS],
            voices: Vec::with_capacity(MAX_ACTIVE_SFX_VOICES),
            midi: MidiSynthState::new(),
        }
    }

    /// Starts one cached SFX buffer, evicting the oldest voice when the
    /// `MAX_ACTIVE_SFX_VOICES` pool is full (`CSound` buffer selection).
    fn trigger_sfx(&mut self, file_idx: usize, volume_mb: i32) {
        let Some(clip) = self.sfx_clips.get(file_idx).cloned().flatten() else {
            return;
        };
        if self.voices.len() >= MAX_ACTIVE_SFX_VOICES {
            self.voices.remove(0);
        }
        self.voices.push(SfxVoice {
            clip,
            cursor: 0.0,
            gain: millibel_to_gain(volume_mb),
        });
    }

    fn mix_stereo_frame(&mut self) -> (f32, f32) {
        let mut out_l = 0.0f32;
        let mut out_r = 0.0f32;
        let out_rate = f64::from(self.output_rate.max(8000));

        if self.bgm.playing && !self.bgm.paused
            && let Some(clip) = &self.bgm.clip {
                if clip.frames > 0 {
                    let (l, r) = clip.sample_at(self.bgm.cursor);
                    out_l += l * self.bgm.gain;
                    out_r += r * self.bgm.gain;
                    if self.bgm.fade_step_per_sample > 0.0 {
                        self.bgm.gain -= self.bgm.fade_step_per_sample;
                        if self.bgm.gain <= 0.0 {
                            self.bgm.gain = 0.0;
                            self.bgm.playing = false;
                            self.bgm.fade_step_per_sample = 0.0;
                        }
                    }
                    self.bgm.cursor += f64::from(clip.sample_rate) / out_rate;
                    let loop_end = if self.bgm.loop_end > self.bgm.loop_start
                        && self.bgm.loop_end <= clip.frames
                    {
                        self.bgm.loop_end
                    } else {
                        clip.frames
                    };
                    if self.bgm.cursor >= loop_end as f64 {
                        if self.bgm.looping {
                            let span = (loop_end - self.bgm.loop_start).max(1) as f64;
                            self.bgm.cursor = self.bgm.loop_start as f64
                                + ((self.bgm.cursor - loop_end as f64) % span);
                        } else {
                            self.bgm.playing = false;
                        }
                    }
                } else {
                    self.bgm.playing = false;
                }
            }

        let mut i = 0usize;
        while i < self.voices.len() {
            let v = &mut self.voices[i];
            if v.cursor >= v.clip.frames as f64 {
                self.voices.swap_remove(i);
                continue;
            }
            let (l, r) = v.clip.sample_at(v.cursor);
            out_l += l * v.gain;
            out_r += r * v.gain;
            v.cursor += f64::from(v.clip.sample_rate) / out_rate;
            if v.cursor >= v.clip.frames as f64 {
                self.voices.swap_remove(i);
            } else {
                i += 1;
            }
        }

        let (midi_l, midi_r) = self.midi.mix(self.output_rate);
        out_l += midi_l;
        out_r += midi_r;

        (out_l.clamp(-1.0, 1.0), out_r.clamp(-1.0, 1.0))
    }
}

struct AudioEngine {
    mixer: Arc<Mutex<MixerState>>,
}

static ENGINE: OnceLock<AudioEngine> = OnceLock::new();
static AUDIO_STATUS: OnceLock<Result<String, String>> = OnceLock::new();

/// Returns the result of opening the real-time audio stream, for startup
/// diagnostics and local troubleshooting.
pub fn audio_status() -> Result<String, String> {
    match AUDIO_STATUS.get() {
        Some(Ok(description)) => Ok(description.clone()),
        Some(Err(err)) => Err(err.clone()),
        None => Err("audio backend not initialized".to_owned()),
    }
}

/// Number of decoded sound-effect buffers currently resident in the mixer.
#[must_use]
pub fn sfx_clip_count() -> usize {
    ENGINE
        .get()
        .and_then(|engine| engine.mixer.lock().ok())
        .map_or(0, |mixer| {
            mixer.sfx_clips.iter().filter(|clip| clip.is_some()).count()
        })
}

fn start_audio_thread(mixer: Arc<Mutex<MixerState>>) {
    if cfg!(test) {
        audio_debug(format_args!("audio thread skipped in test build"));
        return;
    }
    if std::env::var_os("TH07_NO_AUDIO").is_some() {
        let _ = AUDIO_STATUS.set(Err("disabled by TH07_NO_AUDIO".to_owned()));
        audio_debug(format_args!("audio disabled by TH07_NO_AUDIO"));
        return;
    }
    let runtime_dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "<unset>".to_owned());
    audio_debug(format_args!(
        "opening default Pulse/PipeWire sink (XDG_RUNTIME_DIR={runtime_dir})"
    ));
    let config = StreamConfig::builder()
        .sample_rate(MIXER_SAMPLE_RATE)
        .channels(2)
        .buffer_size(CHUNK_FRAMES as u32)
        .buffer_capacity_secs(STREAM_BUFFER_SECS)
        .build();
    let mut stream = match pulse_output(config) {
        Ok(stream) => {
            audio_debug(format_args!("Pulse/PipeWire output stream opened"));
            stream
        }
        Err(err) => {
            let message = format!("Pulse/PipeWire open failed: {err}");
            let _ = AUDIO_STATUS.set(Err(message.clone()));
            audio_debug(format_args!("{message}"));
            return;
        }
    };
    let spawn_result = std::thread::Builder::new()
        .name("th07-audio".to_owned())
        .spawn(move || {
            let mut buf = [0.0f32; CHUNK_FRAMES * 2];
            loop {
                if let Ok(mut guard) = mixer.lock() {
                    for frame in buf.as_chunks_mut::<2>().0 {
                        let (l, r) = guard.mix_stereo_frame();
                        frame[0] = l;
                        frame[1] = r;
                    }
                } else {
                    buf.fill(0.0);
                }
                // `oxisound-pulse`'s `OutputStream::write` is non-blocking and
                // returns `OxiSoundError::Overrun` when its ring buffer is full.
                // Pace the producer by sleeping briefly and retrying the same
                // chunk so no audio frames are ever dropped.
                loop {
                    match stream.write(&buf) {
                        Ok(()) => break,
                        Err(OxiSoundError::Overrun(_)) => {
                            std::thread::sleep(Duration::from_millis(4));
                        }
                        Err(err) => {
                            audio_debug(format_args!(
                                "audio stream write failed; thread exiting: {err}"
                            ));
                            return;
                        }
                    }
                }
            }
        });
    if let Err(err) = spawn_result {
        let message = format!("failed to spawn audio thread: {err}");
        let _ = AUDIO_STATUS.set(Err(message.clone()));
        audio_debug(format_args!("{message}"));
        return;
    }
    let _ = AUDIO_STATUS.set(Ok(
        "PipeWire/PulseAudio via oxisound-pulse (44.1 kHz stereo)".to_owned(),
    ));
    audio_debug(format_args!("audio thread started"));
}

fn engine() -> &'static AudioEngine {
    ENGINE.get_or_init(|| {
        let mixer = Arc::new(Mutex::new(MixerState::new(MIXER_SAMPLE_RATE)));
        start_audio_thread(Arc::clone(&mixer));
        AudioEngine { mixer }
    })
}

/// Starts the background non-blocking pure-Rust `oxisound-pulse` mixer thread (idempotent).
pub fn init_mixer() {
    let _ = engine();
}

/// `MidiDevice::OpenDevice` backend: create/reset the software synth.
pub fn midi_open() {
    let eng = engine();
    if let Ok(mut guard) = eng.mixer.lock() {
        guard.midi.reset();
    }
}

/// `MidiDevice::Close` backend: silence and release synth voices.
pub fn midi_close() {
    if let Some(eng) = ENGINE.get()
        && let Ok(mut guard) = eng.mixer.lock()
    {
        guard.midi.all_notes_off();
    }
}

/// `MidiDevice::SendShortMsg` backend.
pub fn midi_short_msg(status: u8, data1: u8, data2: u8) {
    if let Some(eng) = ENGINE.get()
        && let Ok(mut guard) = eng.mixer.lock()
    {
        guard.midi.handle_short_msg(status, data1, data2);
    }
}

/// `MidiDevice::SendLongMsg` backend (system-exclusive / GM reset).
pub fn midi_long_msg(data: &[u8]) {
    if let Some(eng) = ENGINE.get()
        && let Ok(mut guard) = eng.mixer.lock()
    {
        guard.midi.handle_long_msg(data);
    }
}

/// Decodes and stages a WAV track for BGM playback.
pub fn load_bgm_wav(path: &str) -> bool {
    let bytes = crate::assets::resolve_path(path)
        .and_then(|p| std::fs::read(p).ok())
        .or_else(|| crate::core::file_system::open_path(path, 0))
        .or_else(|| std::fs::read(path).ok());
    let Some(bytes) = bytes else {
        return false;
    };
    let Some(clip) = StereoClip::from_wav_bytes(&bytes) else {
        return false;
    };
    let frames = clip.frames;
    if let Ok(mut guard) = engine().mixer.lock() {
        guard.bgm.clip = Some(clip);
        guard.bgm.playing = false;
        guard.bgm.paused = false;
        guard.bgm.looping = false;
        guard.bgm.loop_start = 0;
        guard.bgm.loop_end = frames;
        guard.bgm.cursor = 0.0;
        guard.bgm.gain = 1.0;
        guard.bgm.fade_step_per_sample = 0.0;
    }
    true
}

/// Installs `.pos` loop sample-frame points for the staged BGM track.
pub fn set_bgm_loop(loop_start_frames: i32, loop_end_frames: i32) {
    if let Ok(mut guard) = engine().mixer.lock() {
        let total = guard.bgm.clip.as_ref().map(|c| c.frames).unwrap_or(0);
        let start = loop_start_frames.max(0) as usize;
        let end = loop_end_frames.max(0) as usize;
        let (start, end) = normalize_loop_bounds(total, start, end);
        guard.bgm.loop_start = start;
        guard.bgm.loop_end = end;
    }
}

/// Stages raw 16-bit little-endian PCM bytes (e.g. from `Thbgm.dat`) for
/// seamless looping BGM playback.
pub fn load_bgm_pcm(
    pcm: &[u8],
    sample_rate: u32,
    channels: u16,
    loop_start: usize,
    loop_end: usize,
) -> bool {
    let Some((frames, samples)) = decode_pcm16_stereo(pcm, channels) else {
        audio_debug(format_args!(
            "load_bgm_pcm: decode failed ({} bytes, rate={sample_rate}, channels={channels})",
            pcm.len()
        ));
        return false;
    };
    let (loop_start, loop_end) = normalize_loop_bounds(frames, loop_start, loop_end);
    audio_debug(format_args!(
        "load_bgm_pcm: staged {frames} frames rate={sample_rate} ch={channels} loop={loop_start}..{loop_end}"
    ));
    let clip = StereoClip {
        samples: samples.into(),
        frames,
        sample_rate: sample_rate.max(8000),
    };
    if let Ok(mut guard) = engine().mixer.lock() {
        guard.bgm.clip = Some(clip);
        guard.bgm.playing = false;
        guard.bgm.paused = false;
        guard.bgm.looping = true;
        guard.bgm.loop_start = loop_start;
        guard.bgm.loop_end = loop_end;
        guard.bgm.cursor = 0.0;
        guard.bgm.gain = 1.0;
        guard.bgm.fade_step_per_sample = 0.0;
    }
    true
}

/// Begins playing the staged BGM track from the start.
pub fn play_bgm(is_looping: bool) {
    if let Ok(mut guard) = engine().mixer.lock() {
        if guard.bgm.clip.is_some() {
            guard.bgm.playing = true;
            guard.bgm.paused = false;
            guard.bgm.looping = is_looping;
            guard.bgm.cursor = 0.0;
            guard.bgm.gain = 1.0;
            guard.bgm.fade_step_per_sample = 0.0;
            audio_debug(format_args!("play_bgm: playback started looping={is_looping}"));
        } else {
            audio_debug(format_args!("play_bgm: ignored (no staged BGM clip)"));
        }
    }
}

/// Stops BGM playback immediately.
pub fn stop_bgm() {
    if let Some(eng) = ENGINE.get()
        && let Ok(mut guard) = eng.mixer.lock() {
            guard.bgm.playing = false;
            guard.bgm.paused = false;
            guard.bgm.fade_step_per_sample = 0.0;
        }
}

/// `AUDIO_PAUSE`: freezes BGM playback without changing its cursor/gain.
pub fn pause_bgm() {
    if let Some(eng) = ENGINE.get()
        && let Ok(mut guard) = eng.mixer.lock() {
            guard.bgm.paused = true;
        }
}

/// `AUDIO_UNPAUSE`: resumes frozen BGM playback.
pub fn unpause_bgm() {
    if let Some(eng) = ENGINE.get()
        && let Ok(mut guard) = eng.mixer.lock() {
            guard.bgm.paused = false;
        }
}

/// Smoothly fades out BGM over `seconds`.
pub fn fade_out_bgm(seconds: f32) {
    if let Some(eng) = ENGINE.get()
        && let Ok(mut guard) = eng.mixer.lock()
    {
        let output_rate = guard.output_rate;
        guard.bgm.begin_fade_out(seconds, output_rate);
    }
}

/// Decodes and caches a WAV sound effect in slot `file_idx`.
pub fn store_sfx_wav(file_idx: usize, wav_bytes: &[u8]) {
    if file_idx >= MAX_SFX_SLOTS {
        return;
    }
    let Some(clip) = StereoClip::from_wav_bytes(wav_bytes) else {
        audio_debug(format_args!(
            "store_sfx_wav({file_idx}): WAV decode failed ({} bytes)",
            wav_bytes.len()
        ));
        return;
    };
    if let Ok(mut guard) = engine().mixer.lock() {
        guard.sfx_clips[file_idx] = Some(clip);
    }
}

/// Triggers a cached SFX clip using DirectSound millibel attenuation.
pub fn play_sfx(file_idx: usize, volume_mb: i32) {
    if file_idx >= MAX_SFX_SLOTS {
        return;
    }
    let Some(eng) = ENGINE.get() else {
        return;
    };
    if let Ok(mut guard) = eng.mixer.lock() {
        guard.trigger_sfx(file_idx, volume_mb);
    }
}

/// Loads a SFX from the asset index and plays it on the default output device.
pub fn play_asset_sfx(path: &str) -> Result<(), String> {
    let bytes = crate::assets::read_game_file(path)?;
    let (rate, channels, samples) =
        parse_pcm_wav(&bytes).ok_or_else(|| format!("{path} is not 8/16-bit PCM"))?;
    play_pcm_i16(&samples, rate, channels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_pcm16_wav(samples: &[i16], rate: u32, channels: u16) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let riff_len = 36 + data_len;
        let byte_rate = rate * u32::from(channels) * 2;
        let block_align = channels * 2;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_len.to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    #[test]
    fn pulse_cookie_fallback_path_prefers_env_then_xdg_then_home() {
        assert_eq!(
            fallback_cookie_path(Some("/tmp/cookie"), Some("/xdg"), Some("/home/u")),
            Some(PathBuf::from("/tmp/cookie"))
        );
        assert_eq!(
            fallback_cookie_path(Some(""), Some("/xdg"), Some("/home/u")),
            Some(PathBuf::from("/xdg/pulse/cookie"))
        );
        assert_eq!(
            fallback_cookie_path(None, None, Some("/home/u")),
            Some(PathBuf::from("/home/u/.config/pulse/cookie"))
        );
        assert_eq!(fallback_cookie_path(Some(""), Some(""), Some("")), None);
    }

    #[test]
    fn pulse_cookie_writer_creates_a_256_byte_file() {
        let root = std::env::temp_dir().join(format!(
            "th07-pulse-cookie-test-{}",
            std::process::id()
        ));
        let path = root.join("pulse/cookie");
        let _ = std::fs::remove_dir_all(&root);
        write_pulse_cookie_file(&path).expect("write fallback cookie");
        let bytes = std::fs::read(&path).expect("read fallback cookie");
        assert_eq!(bytes.len(), PULSE_COOKIE_LENGTH);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn debug_history_keeps_only_the_newest_bounded_lines() {
        let mut history = Vec::new();
        for i in 0..100 {
            push_debug_history(&mut history, format!("line {i}"), 96);
        }
        assert_eq!(history.len(), 96);
        assert_eq!(history.first().map(String::as_str), Some("line 4"));
        assert_eq!(history.last().map(String::as_str), Some("line 99"));
        let mut empty = Vec::new();
        push_debug_history(&mut empty, "ignored".to_owned(), 0);
        assert!(empty.is_empty());
    }

    #[test]
    fn sfx_slot_capacity_covers_all_th07_sound_ids() {
        assert_eq!(MAX_SFX_SLOTS, 38);
        assert_eq!(crate::sound::SOUND_BUFFER_IDX_VOL.len(), 38);
    }

    #[test]
    fn midi_note_on_produces_samples_and_note_off_releases_voices() {
        let mut mixer = MixerState::new(44_100);
        mixer.midi.handle_short_msg(0x90, 69, 127);
        let mut peak = 0.0f32;
        for _ in 0..64 {
            let (l, r) = mixer.mix_stereo_frame();
            peak = peak.max(l.abs()).max(r.abs());
        }
        assert!(peak > 0.001, "note on should produce audible samples");
        mixer.midi.handle_short_msg(0x80, 69, 0);
        for _ in 0..10_000 {
            let _ = mixer.mix_stereo_frame();
            if mixer.midi.voices.is_empty() {
                break;
            }
        }
        assert!(mixer.midi.voices.is_empty(), "note off should release the voice");
    }

    #[test]
    fn midi_volume_control_changes_synth_gain() {
        let mut mixer = MixerState::new(44_100);
        mixer.midi.handle_short_msg(0xb0, 7, 0);
        mixer.midi.handle_short_msg(0x90, 60, 127);
        let (quiet_l, quiet_r) = (0..32).fold((0.0f32, 0.0f32), |acc, _| {
            let (l, r) = mixer.mix_stereo_frame();
            (acc.0.max(l.abs()), acc.1.max(r.abs()))
        });
        assert!(quiet_l < 0.001 && quiet_r < 0.001);
        let mut mixer = MixerState::new(44_100);
        mixer.midi.handle_short_msg(0x90, 60, 127);
        let (loud_l, loud_r) = (0..32).fold((0.0f32, 0.0f32), |acc, _| {
            let (l, r) = mixer.mix_stereo_frame();
            (acc.0.max(l.abs()), acc.1.max(r.abs()))
        });
        assert!(loud_l > 0.001 || loud_r > 0.001);
    }

    #[test]
    fn parses_pcm16_wav_and_mixes_stereo() {
        let wav = synthetic_pcm16_wav(&[16_384, -16_384, 8_192, -8_192], 44_100, 2);
        let clip = StereoClip::from_wav_bytes(&wav).expect("valid synthetic WAV");
        assert_eq!(clip.sample_rate, 44_100);
        assert_eq!(clip.frames, 2);

        let mut mixer = MixerState::new(44_100);
        mixer.bgm.clip = Some(clip);
        mixer.bgm.playing = true;
        mixer.bgm.loop_end = 2;
        let (l, r) = mixer.mix_stereo_frame();
        assert!((l - 0.5).abs() < 0.01);
        assert!((r + 0.5).abs() < 0.01);
    }

    fn clip_from_frames(frames: &[[f32; 2]], sample_rate: u32) -> StereoClip {
        let mut samples = Vec::with_capacity(frames.len() * 2);
        for [l, r] in frames {
            samples.push(*l);
            samples.push(*r);
        }
        StereoClip {
            sample_rate,
            frames: frames.len(),
            samples: samples.into(),
        }
    }

    #[test]
    fn wav_parser_reads_8bit_mono_with_junk_and_rejects_unsupported_depth() {
        let mut raw = Vec::new();
        raw.extend_from_slice(b"RIFF");
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(b"WAVE");
        raw.extend_from_slice(b"JUNK");
        raw.extend_from_slice(&3u32.to_le_bytes());
        raw.extend_from_slice(&[1, 2, 3, 0]);
        raw.extend_from_slice(b"fmt ");
        raw.extend_from_slice(&16u32.to_le_bytes());
        raw.extend_from_slice(&1u16.to_le_bytes());
        raw.extend_from_slice(&1u16.to_le_bytes());
        raw.extend_from_slice(&22_050u32.to_le_bytes());
        raw.extend_from_slice(&22_050u32.to_le_bytes());
        raw.extend_from_slice(&1u16.to_le_bytes());
        raw.extend_from_slice(&8u16.to_le_bytes());
        raw.extend_from_slice(b"data");
        raw.extend_from_slice(&3u32.to_le_bytes());
        raw.extend_from_slice(&[0, 128, 255]);

        let (rate, channels, samples) = parse_pcm_wav(&raw).expect("8-bit mono WAV");
        assert_eq!((rate, channels), (22_050, 1));
        assert_eq!(samples, vec![-32768, 0, 32512]);
        let clip = StereoClip::from_wav_bytes(&raw).expect("mono clip duplicated to stereo");
        assert_eq!(clip.frames, 3);
        let (l, r) = clip.sample_at(0.0);
        assert!((l + 1.0).abs() < 1e-4);
        assert!((r + 1.0).abs() < 1e-4);

        let mut unsupported = synthetic_pcm16_wav(&[1, 2], 44_100, 1);
        unsupported[34..36].copy_from_slice(&24u16.to_le_bytes());
        assert!(parse_pcm_wav(&unsupported).is_none());
        assert!(parse_pcm_wav(b"RIFF\x00\x00\x00\x00WAVE").is_none());
    }

    #[test]
    fn streaming_pcm_decoder_and_loop_bounds_match_cwavefile_contract() {
        let stereo = [0x00, 0x40, 0x00, 0xc0, 0x00, 0x80, 0x00, 0x40];
        let (frames, samples) = decode_pcm16_stereo(&stereo, 2).expect("stereo PCM");
        assert_eq!(frames, 2);
        assert_eq!(samples, vec![0.5, -0.5, -1.0, 0.5]);

        let mono = [0x00, 0x40, 0x00, 0xc0];
        let (frames, samples) = decode_pcm16_stereo(&mono, 1).expect("mono PCM");
        assert_eq!(frames, 2);
        assert_eq!(samples, vec![0.5, 0.5, -0.5, -0.5]);
        assert!(decode_pcm16_stereo(&[0, 0, 0], 2).is_none());

        assert_eq!(normalize_loop_bounds(100, 30, 80), (30, 80));
        assert_eq!(normalize_loop_bounds(100, 30, 100), (30, 100));
        assert_eq!(normalize_loop_bounds(100, 30, 20), (30, 100));
        assert_eq!(normalize_loop_bounds(100, 300, 80), (100, 100));
    }

    #[test]
    fn streaming_bgm_loops_after_intro_and_stops_when_not_looping() {
        let clip = clip_from_frames(
            &[[0.0, 0.0], [0.25, 0.25], [0.5, 0.5], [0.75, 0.75]],
            8000,
        );
        let mut looping = MixerState::new(8000);
        looping.bgm.clip = Some(clip.clone());
        looping.bgm.playing = true;
        looping.bgm.looping = true;
        looping.bgm.loop_start = 1;
        looping.bgm.loop_end = 4;
        let looped: Vec<f32> = (0..7).map(|_| looping.mix_stereo_frame().0).collect();
        assert_eq!(looped, vec![0.0, 0.25, 0.5, 0.75, 0.25, 0.5, 0.75]);

        let mut once = MixerState::new(8000);
        once.bgm.clip = Some(clip);
        once.bgm.playing = true;
        once.bgm.looping = false;
        once.bgm.loop_start = 0;
        once.bgm.loop_end = 4;
        let single: Vec<f32> = (0..6).map(|_| once.mix_stereo_frame().0).collect();
        assert_eq!(single, vec![0.0, 0.25, 0.5, 0.75, 0.0, 0.0]);
        assert!(!once.bgm.playing);
    }

    #[test]
    fn streaming_bgm_fade_out_decrements_gain_and_stops() {
        let clip = clip_from_frames(&[[1.0, 1.0]; 100], 8000);
        let mut mixer = MixerState::new(8000);
        mixer.bgm.clip = Some(clip);
        mixer.bgm.playing = true;
        mixer.bgm.looping = true;
        mixer.bgm.loop_end = 100;
        mixer.bgm.begin_fade_out(10.0 / 8000.0, 8000);
        assert!((mixer.bgm.fade_step_per_sample - 0.1).abs() < 1e-6);
        for i in 0..10 {
            let (l, _) = mixer.mix_stereo_frame();
            assert!((l - (1.0 - i as f32 * 0.1)).abs() < 1e-4);
            if i < 9 {
                assert!(mixer.bgm.playing);
            }
        }
        assert!(!mixer.bgm.playing);
        assert_eq!(mixer.bgm.gain, 0.0);
        assert_eq!(mixer.bgm.fade_step_per_sample, 0.0);

        let mut immediate = BgmState {
            playing: true,
            gain: 1.0,
            ..Default::default()
        };
        immediate.begin_fade_out(0.0, 44_100);
        assert!(!immediate.playing);
        assert_eq!(immediate.gain, 0.0);
    }

    #[test]
    fn sfx_millibel_gain_and_voice_pool_match_dsound_limits() {
        assert!((millibel_to_gain(0) - 1.0).abs() < 1e-6);
        assert!((millibel_to_gain(-2000) - 0.1).abs() < 1e-5);
        assert!((millibel_to_gain(-1000) - 10f32.powf(-0.5)).abs() < 1e-5);
        assert_eq!(millibel_to_gain(500), 1.0);

        let mut mixer = MixerState::new(44_100);
        mixer.sfx_clips[0] = Some(clip_from_frames(&[[0.5, 0.5]; 4], 44_100));
        for _ in 0..40 {
            mixer.trigger_sfx(0, -2000);
        }
        assert_eq!(mixer.voices.len(), MAX_ACTIVE_SFX_VOICES);
        assert!((mixer.voices[0].gain - 0.1).abs() < 1e-5);
        mixer.trigger_sfx(1, 0);
        assert_eq!(mixer.voices.len(), MAX_ACTIVE_SFX_VOICES);
    }
}
