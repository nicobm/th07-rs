//! End-to-end headless Wayland + Vulkan/GL verifier for `th07`.
//!
//! Launches the compiled `th07` binary against real Touhou 07 assets, drives
//! scripted inputs from the Title Screen into Stage 1 gameplay, dumps PNG
//! frames via `TH07_DUMP_FRAME`, and verifies rich non-blank rendering.
//!
//! Automated harness environment (never set for human play/debug sessions):
//! `TH07_HEADLESS=1` hides the Wayland toplevel without fullscreen mapping,
//! `TH07_FAST_FRAMES=1` advances 60 Hz logic without wall-clock sleep and
//! skips swapchain presentation except for an offscreen capture at
//! `TH07_DUMP_AT_FRAME`, and `TH07_NO_AUDIO=1` disables live audio output.
//! `TH07_VERIFY_START=ending|staff_roll` is a harness-only direct start state
//! for long-progression ending screens; normal runs leave it unset.

use std::collections::HashSet;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use oxisound_core::{InputStream, StreamConfig};
use oxisound_pulse::{PulseDevice, PulseDeviceRole};

const CASE_TITLE_VULKAN: &str = "title_vulkan";
const CASE_MENU_OPEN: &str = "menu_open";
const CASE_OPTIONS_KEY_CONFIG: &str = "options_and_key_config_screens";
const CASE_OPTIONS_SAVE: &str = "options_save";
const CASE_MUSIC_ROOM: &str = "music_room_navigation";
const CASE_PAUSE_MENU: &str = "pause_menu";
const CASE_RESULT_MENU: &str = "result_menu_navigation";
const CASE_DEMO_REPLAY: &str = "demo_replay_playback";
const CASE_STAGE1_VULKAN: &str = "stage1_vulkan";
const CASE_RETRY_FLOW: &str = "retry_flow";
const CASE_STAGES_EXTRA: &str = "stages_2_to_6_and_extra_phantasm";
const CASE_ALL_SHOTS_DIFFS: &str = "all_shot_types_and_difficulties";
const CASE_REPLAY_BROWSER: &str = "replay_browser_playback";
const CASE_STAGE1_BOSS: &str = "stage1_boss_and_spellcard";
const CASE_OPTIONS_KEY_REMAP: &str = "options_key_remap";
const CASE_RESULT_NAME_ENTRY: &str = "result_name_entry_live";
const CASE_REPLAY_RECORD: &str = "replay_record_and_playback";
const CASE_ENDING: &str = "ending_playback";
const CASE_LIVE_AUDIO: &str = "live_audio_bgm_sfx";
const CASE_GL_ZINK_FALLBACK: &str = "gl_zink_fallback";

fn link_asset(src: &Path, dst: &Path) -> Result<(), String> {
    if std::fs::hard_link(src, dst).is_ok() {
        return Ok(());
    }
    if std::os::unix::fs::symlink(src, dst).is_ok() {
        return Ok(());
    }
    std::fs::copy(src, dst)
        .map(|_| ())
        .map_err(|e| format!("copy {} -> {}: {e}", src.display(), dst.display()))
}

/// Temporary asset sandbox for cases that write `Th07.cfg`, `score.dat` or
/// `replay/`. Real assets are linked read-only; the user's asset directory is
/// never modified.
struct SandboxDir {
    path: PathBuf,
}

impl SandboxDir {
    fn for_assets(assets_dir: &Path) -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!(
            "th07_verify_sandbox_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)
            .map_err(|e| format!("create sandbox {}: {e}", path.display()))?;
        let index = th07::assets::AssetIndex::scan(assets_dir);
        let dat = index
            .th07_dat
            .ok_or_else(|| format!("Th07.dat not found under {}", assets_dir.display()))?;
        if let Err(error) = link_asset(&dat, &path.join("Th07.dat")) {
            let _ = std::fs::remove_dir_all(&path);
            return Err(error);
        }
        if let Some(bgm) = index.thbgm_dat
            && let Err(error) = link_asset(&bgm, &path.join("Thbgm.dat"))
        {
            let _ = std::fs::remove_dir_all(&path);
            return Err(error);
        }
        Ok(Self { path })
    }

    fn for_unlocked_gameplay(assets_dir: &Path) -> Result<Self, String> {
        let sandbox = Self::for_assets(assets_dir)?;
        let mut scores = th07::resultscreen::ScoreData::default();
        for clear in &mut scores.clear_data {
            clear.difficulty_cleared_with_retries = [99; 6];
            clear.difficulty_cleared_without_retries = [99; 6];
        }
        scores.recompute_unlocks();
        let score_bytes = scores.to_bytes();
        std::fs::write(sandbox.path.join("score.dat"), score_bytes)
            .map_err(|e| format!("write sandbox score.dat: {e}"))?;
        Ok(sandbox)
    }

    fn for_stage1_boss(assets_dir: &Path) -> Result<Self, String> {
        let sandbox = Self::for_assets(assets_dir)?;
        let config = th07::replay::Th07Config {
            life_count: 4,
            ..Default::default()
        };
        std::fs::write(
            sandbox.path.join("Th07.cfg"),
            config.to_bytes(),
        )
        .map_err(|e| format!("write sandbox Th07.cfg: {e}"))?;
        Ok(sandbox)
    }

    fn for_clean_scores(assets_dir: &Path, with_player_name: bool) -> Result<Self, String> {
        let sandbox = Self::for_assets(assets_dir)?;
        let mut scores = th07::resultscreen::ScoreData::default();
        for entry in &mut scores.high_scores {
            entry.score = 0;
        }
        if with_player_name {
            scores.set_player_name("TH07");
        }
        std::fs::write(sandbox.path.join("score.dat"), scores.to_bytes())
            .map_err(|e| format!("write sandbox score.dat: {e}"))?;
        Ok(sandbox)
    }

    fn for_live_audio(assets_dir: &Path, with_bgm_tone: bool) -> Result<Self, String> {
        let sandbox = Self::for_assets(assets_dir)?;
        let bgm_path = sandbox.path.join("Thbgm.dat");
        let _ = std::fs::remove_file(&bgm_path);
        if with_bgm_tone {
            let index = th07::assets::AssetIndex::scan(assets_dir);
            let dat = index
                .th07_dat
                .ok_or_else(|| "Th07.dat missing for audio sandbox".to_owned())?;
            let archive = th07::archive::Pbg4Archive::open(&dat)
                .map_err(|e| format!("open archive for audio fmt: {e}"))?;
            let fmt_bytes = archive
                .read_entry("thbgm.fmt")
                .map_err(|e| format!("read thbgm.fmt: {e}"))?;
            let tracks = th07::sound::ThBgmFormat::parse_table(&fmt_bytes);
            let track = tracks
                .iter()
                .find(|track| track.name.eq_ignore_ascii_case("th07_01.wav"))
                .or_else(|| tracks.first())
                .ok_or_else(|| "no BGM tracks in thbgm.fmt".to_owned())?;
            let start = u64::from(track.start_offset);
            let total = u64::from(track.total_length).max(4);
            let rate = track.sample_rate.max(8000);
            let channels = usize::from(track.channels.max(1));
            let mut file = std::fs::File::create(&bgm_path)
                .map_err(|e| format!("create synthetic Thbgm.dat: {e}"))?;
            file.set_len(start + total)
                .map_err(|e| format!("size synthetic Thbgm.dat: {e}"))?;
            file.seek(SeekFrom::Start(start))
                .map_err(|e| format!("seek synthetic Thbgm.dat: {e}"))?;
            let frames = rate * 2;
            let mut pcm = Vec::with_capacity(frames as usize * channels * 2);
            for frame in 0..frames {
                let sample =
                    (frame as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5;
                let value = (sample * 32767.0) as i16;
                for _ in 0..channels {
                    pcm.extend_from_slice(&value.to_le_bytes());
                }
            }
            file.write_all(&pcm)
                .map_err(|e| format!("write synthetic Thbgm.dat: {e}"))?;
        }
        Ok(sandbox)
    }

    fn for_replay_playback(assets_dir: &Path) -> Result<Self, String> {
        let sandbox = Self::for_assets(assets_dir)?;
        let replay_dir = sandbox.path.join("replay");
        std::fs::create_dir_all(&replay_dir)
            .map_err(|e| format!("create sandbox replay dir: {e}"))?;
        let mut recorder = th07::replay::ReplayController::new();
        recorder.begin_recording(
            th07::gamemanager::Difficulty::Normal,
            th07::gamemanager::ShotType::ReimuA,
            th07::replay::Th07Config::default(),
        );
        let state = th07::gamemanager::GameState::new(
            th07::gamemanager::Difficulty::Normal,
            th07::gamemanager::ShotType::ReimuA,
            1,
            false,
        );
        recorder.begin_stage_recording(1, &state, 1);
        for frame in 0..300u32 {
            let input = if (10..300).contains(&frame) {
                th07::core::button::TH_BUTTON_SHOOT
            } else {
                0
            };
            recorder.record_frame(input, 0, 60.0);
        }
        let bytes = recorder
            .export_recorded_bytes(0)
            .ok_or_else(|| "failed to build synthetic replay bytes".to_owned())?;
        std::fs::write(replay_dir.join("th7_01.rpy"), bytes)
            .map_err(|e| format!("write sandbox replay: {e}"))?;
        Ok(sandbox)
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SandboxDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn inspect_png(path: &Path) -> Result<(u32, u32, usize), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder.read_info().map_err(|e| format!("png info: {e}"))?;
    let mut buf = vec![0u8; reader.output_buffer_size().unwrap_or(0)];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("png frame: {e}"))?;
    let bytes = &buf[..info.buffer_size()];
    let stride = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        _ => 4,
    };
    let mut unique = HashSet::new();
    for px in bytes.chunks_exact(stride).step_by(7) {
        unique.insert((px[0] >> 3, px[1] >> 3, px[2] >> 3));
    }
    Ok((info.width, info.height, unique.len()))
}

#[allow(clippy::too_many_arguments)]
fn run_capture_env(
    bin: &Path,
    assets_dir: &Path,
    out_png: &Path,
    dump_frame: u32,
    exit_frame: u32,
    script: &str,
    backend: Option<&str>,
    extra_env: &[(&str, Option<&str>)],
) -> Result<(u32, u32, usize), String> {
    let _ = std::fs::remove_file(out_png);
    let mut cmd = Command::new(bin);
    cmd.arg("--assets")
        .arg(assets_dir)
        .env("TH07_HEADLESS", "1")
        .env("TH07_FAST_FRAMES", "1")
        .env("TH07_FAST_BOOT", "1")
        .env("TH07_NO_AUDIO", "1")
        .env("TH07_DUMP_FRAME", out_png)
        .env("TH07_DUMP_AT_FRAME", dump_frame.to_string())
        .env("TH07_EXIT_AFTER_FRAMES", exit_frame.to_string())
        .env_remove("TH07_SCRIPT_KEYS")
        .env_remove("TH07_BACKEND");
    if !script.is_empty() {
        cmd.env("TH07_SCRIPT_KEYS", script);
    }
    if let Some(b) = backend {
        cmd.env("TH07_BACKEND", b);
    }
    for (key, value) in extra_env {
        match value {
            Some(value) => {
                cmd.env(key, value);
            }
            None => {
                cmd.env_remove(key);
            }
        }
    }
    let status = cmd
        .status()
        .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
    if !status.success() {
        return Err(format!("th07 exited with {status}"));
    }
    inspect_png(out_png)
}

fn run_capture(
    bin: &Path,
    assets_dir: &Path,
    out_png: &Path,
    dump_frame: u32,
    exit_frame: u32,
    script: &str,
    backend: Option<&str>,
) -> Result<(u32, u32, usize), String> {
    run_capture_env(
        bin,
        assets_dir,
        out_png,
        dump_frame,
        exit_frame,
        script,
        backend,
        &[],
    )
}

type PulseMonitorHandle = (Arc<AtomicBool>, std::thread::JoinHandle<(f32, usize)>);

fn spawn_pulse_monitor() -> Result<PulseMonitorHandle, String> {
    let descriptors = PulseDevice::enumerate_details("th07_verify_audio")
        .map_err(|e| format!("enumerate Pulse/PipeWire devices: {e}"))?;
    let monitor = descriptors
        .iter()
        .find(|desc| desc.role == PulseDeviceRole::Source && desc.is_monitor)
        .ok_or_else(|| "no Pulse/PipeWire monitor source available".to_owned())?;
    let device = PulseDevice::open_named(
        &monitor.name,
        PulseDeviceRole::Source,
        "th07_verify_audio",
    )
    .map_err(|e| format!("open audio monitor {}: {e}", monitor.name))?;
    let mut input = device
        .open_input_concrete(StreamConfig::stereo_44k())
        .map_err(|e| format!("open audio monitor stream: {e}"))?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let handle = std::thread::spawn(move || {
        let mut buf = [0.0f32; 1024];
        let mut peak = 0.0f32;
        let mut samples = 0usize;
        while !stop_thread.load(Ordering::Relaxed) {
            match input.read(&mut buf) {
                Ok(n) => {
                    for &sample in &buf[..n] {
                        peak = peak.max(sample.abs());
                    }
                    samples += n;
                }
                Err(_) => break,
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        (peak, samples)
    });
    Ok((stop, handle))
}

#[allow(clippy::too_many_arguments)]
fn run_capture_with_audio_monitor(
    bin: &Path,
    assets_dir: &Path,
    out_png: &Path,
    dump_frame: u32,
    exit_frame: u32,
    script: &str,
    extra_env: &[(&str, Option<&str>)],
) -> Result<(u32, u32, usize, f32, usize), String> {
    let (stop, handle) = spawn_pulse_monitor()?;
    let capture = run_capture_env(
        bin,
        assets_dir,
        out_png,
        dump_frame,
        exit_frame,
        script,
        None,
        extra_env,
    );
    stop.store(true, Ordering::Relaxed);
    let (peak, samples) = handle
        .join()
        .map_err(|_| "audio monitor thread panicked".to_owned())?;
    let (w, h, colors) = capture?;
    Ok((w, h, colors, peak, samples))
}

fn png_digest(path: &Path) -> Result<u64, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    Ok(hash)
}

fn main() {
    let assets_dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .expect("usage: verify_gameplay <TH07_ASSETS_DIR>"),
    );
    let bin = PathBuf::from("target/debug/th07");
    assert!(
        bin.exists(),
        "build `cargo build --bin th07` before running verify_gameplay"
    );

    let tmp = std::env::temp_dir();
    let title_png = tmp.join("th07_verify_title.png");
    let menu_png = tmp.join("th07_verify_menu.png");
    let options_png = tmp.join("th07_verify_options.png");
    let keyconfig_png = tmp.join("th07_verify_keyconfig.png");
    let options_save_png = tmp.join("th07_verify_options_save.png");
    let music_list_png = tmp.join("th07_verify_music_list.png");
    let music_comment_png = tmp.join("th07_verify_music_comment.png");
    let pause_png = tmp.join("th07_verify_pause.png");
    let pause_control_png = tmp.join("th07_verify_pause_control.png");
    let result_difficulty_png = tmp.join("th07_verify_result_difficulty.png");
    let result_scores_png = tmp.join("th07_verify_result_scores.png");
    let demo_png = tmp.join("th07_verify_demo.png");
    let stage1_png = tmp.join("th07_verify_stage1.png");
    let retry_png = tmp.join("th07_verify_retry.png");
    let gl_png = tmp.join("th07_verify_gl.png");

    println!("[1/20] {CASE_TITLE_VULKAN}: Capturing Title Screen (Vulkan)...");
    let (tw, th, t_colors) = run_capture(&bin, &assets_dir, &title_png, 25, 35, "", None)
        .expect("title screen capture failed");
    println!("  OK: {tw}x{th}, {t_colors} quantized colors ({})", title_png.display());
    assert!(t_colors > 40, "title screen looks blank ({t_colors} colors)");

    println!("[2/20] {CASE_MENU_OPEN}: Capturing Difficulty Select menu after scripted confirm...");
    let (mw, mh, m_colors) =
        run_capture(&bin, &assets_dir, &menu_png, 45, 55, "20-23:z", None)
            .expect("menu open capture failed");
    println!("  OK: {mw}x{mh}, {m_colors} quantized colors ({})", menu_png.display());
    assert!(m_colors > 40, "menu screen looks blank ({m_colors} colors)");

    println!("[3/20] {CASE_OPTIONS_KEY_CONFIG}: Capturing Options and Key Config screens...");
    let options_script = "20-23:s,30-33:s,40-43:s,50-53:s,60-63:s,70-73:z";
    let (ow, oh, o_colors) =
        run_capture(&bin, &assets_dir, &options_png, 90, 100, options_script, None)
            .expect("options menu capture failed");
    println!("  OK options: {ow}x{oh}, {o_colors} quantized colors");
    assert!(o_colors > 40, "options screen looks blank ({o_colors} colors)");
    let keyconfig_script = format!(
        "{options_script},90-93:s,100-103:s,110-113:s,120-123:s,130-133:s,140-143:s,150-153:s,160-163:z"
    );
    let (kw, kh, k_colors) =
        run_capture(&bin, &assets_dir, &keyconfig_png, 185, 195, &keyconfig_script, None)
            .expect("key config capture failed");
    println!("  OK key config: {kw}x{kh}, {k_colors} quantized colors");
    assert!(k_colors > 40, "key config screen looks blank ({k_colors} colors)");
    assert_ne!(
        png_digest(&options_png).expect("options digest"),
        png_digest(&keyconfig_png).expect("key config digest"),
        "key config screen should differ from options screen"
    );

    println!("[4/20] {CASE_OPTIONS_SAVE}: Changing Initial Lives and verifying Th07.cfg save...");
    let sandbox = SandboxDir::for_assets(&assets_dir).expect("create config sandbox");
    let base_config = th07::replay::Th07Config::default();
    let expected_lives = {
        let current = base_config.life_count.min(4);
        if current >= 4 { 0 } else { current + 1 }
    };
    let options_save_script = "20-23:s,30-33:s,40-43:s,50-53:s,60-63:s,70-73:z,90-93:d";
    let (osw, osh, os_colors) = run_capture(
        &bin,
        sandbox.path(),
        &options_save_png,
        130,
        140,
        options_save_script,
        None,
    )
    .expect("options save capture failed");
    println!("  OK options save: {osw}x{osh}, {os_colors} quantized colors");
    assert!(os_colors > 40, "options save frame looks blank");
    let cfg_path = sandbox.path().join("Th07.cfg");
    let saved_bytes =
        std::fs::read(&cfg_path).expect("options change should write Th07.cfg in sandbox");
    assert_eq!(saved_bytes.len(), th07::replay::CFG_SIZE);
    let saved_config = th07::replay::Th07Config::from_bytes(&saved_bytes)
        .expect("saved Th07.cfg should parse");
    assert_eq!(
        saved_config.life_count, expected_lives,
        "saved Th07.cfg should reflect the changed Initial Lives value"
    );
    drop(sandbox);

    println!("[5/20] {CASE_MUSIC_ROOM}: Capturing Music Room list and selected-track comment...");
    let music_script = "20-23:s,30-33:s,40-43:s,50-53:s,60-63:z";
    let (mlw, mlh, ml_colors) =
        run_capture(&bin, &assets_dir, &music_list_png, 150, 160, music_script, None)
            .expect("music room list capture failed");
    println!("  OK music list: {mlw}x{mlh}, {ml_colors} quantized colors");
    assert!(ml_colors > 40, "music room list looks blank ({ml_colors} colors)");
    let music_select_script =
        "20-23:s,30-33:s,40-43:s,50-53:s,60-63:z,90-93:s,110-113:z";
    let (mcw, mch, mc_colors) =
        run_capture(&bin, &assets_dir, &music_comment_png, 150, 160, music_select_script, None)
            .expect("music comment capture failed");
    println!("  OK music comment: {mcw}x{mch}, {mc_colors} quantized colors");
    assert!(mc_colors > 40, "music comment screen looks blank ({mc_colors} colors)");
    assert_ne!(
        png_digest(&music_list_png).expect("music list digest"),
        png_digest(&music_comment_png).expect("music comment digest"),
        "selecting a track should change the music room frame"
    );

    println!("[6/20] {CASE_PAUSE_MENU}: Capturing pause menu during Stage 1...");
    let stage_enter_script = "20-23:z,40-43:z,60-63:z";
    let (pcw, pch, pc_colors) = run_capture(
        &bin,
        &assets_dir,
        &pause_control_png,
        165,
        175,
        stage_enter_script,
        None,
    )
    .expect("stage1 pause control capture failed");
    println!("  OK control: {pcw}x{pch}, {pc_colors} quantized colors");
    assert!(pc_colors > 40, "stage1 control frame looks blank");
    let pause_script = "20-23:z,40-43:z,60-63:z,130-133:esc";
    let (pw, ph, p_colors) =
        run_capture(&bin, &assets_dir, &pause_png, 165, 175, pause_script, None)
            .expect("pause menu capture failed");
    println!("  OK pause: {pw}x{ph}, {p_colors} quantized colors");
    assert!(p_colors > 40, "pause screen looks blank ({p_colors} colors)");
    assert_ne!(
        png_digest(&pause_control_png).expect("pause control digest"),
        png_digest(&pause_png).expect("pause digest"),
        "pause menu overlay should change the stage frame"
    );

    println!("[7/20] {CASE_RESULT_MENU}: Capturing Result menu difficulty select and score page...");
    let result_script = "20-23:s,30-33:s,40-43:s,50-53:z";
    let (rdw, rdh, rd_colors) =
        run_capture(&bin, &assets_dir, &result_difficulty_png, 150, 160, result_script, None)
            .expect("result difficulty capture failed");
    println!("  OK result difficulty: {rdw}x{rdh}, {rd_colors} quantized colors");
    assert!(rd_colors > 40, "result difficulty screen looks blank");
    let result_scores_script = "20-23:s,30-33:s,40-43:s,50-53:z,140-143:z";
    let (rsw, rsh, rs_colors) =
        run_capture(&bin, &assets_dir, &result_scores_png, 210, 220, result_scores_script, None)
            .expect("result score capture failed");
    println!("  OK result scores: {rsw}x{rsh}, {rs_colors} quantized colors");
    assert!(rs_colors > 40, "result score screen looks blank");
    assert_ne!(
        png_digest(&result_difficulty_png).expect("result difficulty digest"),
        png_digest(&result_scores_png).expect("result scores digest"),
        "selecting a difficulty should open a different result page"
    );

    println!("[8/20] {CASE_DEMO_REPLAY}: Letting the title idle into built-in demo replay playback...");
    let (dw, dh, d_colors) =
        run_capture(&bin, &assets_dir, &demo_png, 920, 940, "", None)
            .expect("demo replay capture failed");
    println!("  OK demo: {dw}x{dh}, {d_colors} quantized colors");
    assert!(d_colors > 40, "demo replay frame looks blank ({d_colors} colors)");
    assert_ne!(
        png_digest(&title_png).expect("title digest"),
        png_digest(&demo_png).expect("demo digest"),
        "auto-demo replay playback should leave the title screen"
    );

    println!("[9/20] {CASE_STAGE1_VULKAN}: Capturing Stage 1 Gameplay (3D STD + ECL + ANM sprites)...");
    let script = "20-23:z,40-43:z,60-63:z,90-240:z,150-240:shift";
    let (sw, sh, s_colors) =
        run_capture(&bin, &assets_dir, &stage1_png, 220, 235, script, None)
            .expect("stage 1 capture failed");
    println!("  OK: {sw}x{sh}, {s_colors} quantized colors ({})", stage1_png.display());
    assert!(s_colors > 40, "stage 1 frame looks blank ({s_colors} colors)");

    println!("[10/20] {CASE_RETRY_FLOW}: Idling Stage 1 until the retry/continue menu appears...");
    let (rw, rh, r_colors) = run_capture(
        &bin,
        &assets_dir,
        &retry_png,
        2800,
        2820,
        stage_enter_script,
        None,
    )
    .expect("retry flow capture failed");
    println!("  OK retry: {rw}x{rh}, {r_colors} quantized colors");
    assert!(r_colors > 40, "retry menu frame looks blank ({r_colors} colors)");
    assert_ne!(
        png_digest(&stage1_png).expect("stage1 digest"),
        png_digest(&retry_png).expect("retry digest"),
        "retry menu should differ from active Stage 1 gameplay"
    );

    println!("[11/20] {CASE_STAGES_EXTRA}: Capturing Practice stages 2-6 and Extra/Phantasm...");
    let stage_sandbox =
        SandboxDir::for_unlocked_gameplay(&assets_dir).expect("create unlocked score sandbox");
    let mut stage_digests = HashSet::new();
    for stage in 2..=6usize {
        let mut stage_script = String::from("20-23:s,30-33:s,40-43:z,60-63:z,80-83:z");
        for press in 0..(stage - 1) {
            let frame = 100 + press * 10;
            stage_script.push_str(&format!(",{frame}-{}:s", frame + 3));
        }
        stage_script.push_str(",170-173:z");
        let png = tmp.join(format!("th07_verify_stage_{stage}.png"));
        let (w, h, colors) = run_capture(
            &bin,
            stage_sandbox.path(),
            &png,
            290,
            305,
            &stage_script,
            None,
        )
        .expect("practice stage capture failed");
        println!("  OK practice stage {stage}: {w}x{h}, {colors} quantized colors");
        assert!(colors > 40, "practice stage {stage} looks blank");
        assert!(
            stage_digests.insert(png_digest(&png).expect("stage digest")),
            "practice stage {stage} should differ from earlier stages"
        );
    }
    for (label, difficulty_key, stage_num) in [
        ("extra", "", 7usize),
        ("phantasm", ",60-63:s", 8usize),
    ] {
        let extra_script = format!("20-23:s,40-43:z{difficulty_key},80-83:z,120-123:z");
        let png = tmp.join(format!("th07_verify_stage_{stage_num}.png"));
        let (w, h, colors) = run_capture(
            &bin,
            stage_sandbox.path(),
            &png,
            290,
            305,
            &extra_script,
            None,
        )
        .expect("extra difficulty capture failed");
        println!("  OK {label} stage {stage_num}: {w}x{h}, {colors} quantized colors");
        assert!(colors > 40, "{label} stage {stage_num} looks blank");
        assert!(
            stage_digests.insert(png_digest(&png).expect("extra stage digest")),
            "{label} stage should differ from earlier stages"
        );
    }
    drop(stage_sandbox);

    println!(
        "[12/20] {CASE_ALL_SHOTS_DIFFS}: Capturing all 6 shot types x 6 difficulties in Stage 1..."
    );
    let matrix_sandbox =
        SandboxDir::for_unlocked_gameplay(&assets_dir).expect("create matrix score sandbox");
    let mut matrix_digests = HashSet::new();
    let difficulties = ["easy", "normal", "hard", "lunatic", "extra", "phantasm"];
    for (difficulty_idx, difficulty_label) in difficulties.iter().enumerate() {
        for shot in 0..6usize {
            let (script, capture_frame, exit_frame) = if difficulty_idx < 4 {
                // Title cursor starts on Start (0) and Difficulty Select starts
                // on Normal (1); pressing Down advances through 0..3 circularly.
                let text_frames = 20usize;
                let down_count = (difficulty_idx + 3) % 4;
                let mut script = String::from("20-23:z");
                for press in 0..down_count {
                    let frame = 30 + press * 10;
                    script.push_str(&format!(",{frame}-{}:s", frame + 3));
                }
                script.push_str(&format!(",{}:z", text_frames + 50));
                let mut shot_script = script;
                let shot_start = 90usize;
                for press in 0..shot {
                    let frame = shot_start + press * 10;
                    shot_script.push_str(&format!(",{frame}-{}:s", frame + 3));
                }
                let confirm_frame = 160usize;
                shot_script.push_str(&format!(",{confirm_frame}-{}:z", confirm_frame + 3));
                (shot_script, 240u32, 255u32)
            } else {
                // Extra is title item 1 (one Down when unlocked); Phantasm is
                // the second Extra-mode difficulty option.
                let mut script = String::from("20-23:s,40-43:z");
                if difficulty_idx == 5 {
                    script.push_str(",60-63:s");
                }
                script.push_str(",80-83:z");
                let shot_start = 100usize;
                for press in 0..shot {
                    let frame = shot_start + press * 10;
                    script.push_str(&format!(",{frame}-{}:s", frame + 3));
                }
                let confirm_frame = 170usize;
                script.push_str(&format!(",{confirm_frame}-{}:z", confirm_frame + 3));
                (script, 250u32, 265u32)
            };
            let png = tmp.join(format!(
                "th07_verify_matrix_{difficulty_label}_shot{shot}.png"
            ));
            let (w, h, colors) = run_capture(
                &bin,
                matrix_sandbox.path(),
                &png,
                capture_frame,
                exit_frame,
                &script,
                None,
            )
            .expect("shot/difficulty matrix capture failed");
            assert!(
                colors > 40,
                "{difficulty_label} shot {shot} frame looks blank ({w}x{h}, {colors} colors)"
            );
            let digest = png_digest(&png).expect("matrix digest");
            assert!(
                digest != png_digest(&title_png).expect("title digest"),
                "{difficulty_label} shot {shot} should leave the title screen"
            );
            matrix_digests.insert(digest);
            println!(
                "  OK {difficulty_label} shot {shot}: {w}x{h}, {colors} quantized colors"
            );
        }
    }
    println!("  Matrix distinct frames: {}/36", matrix_digests.len());
    assert!(
        matrix_digests.len() >= 12,
        "shot/difficulty matrix produced too few distinct frames ({}/36)",
        matrix_digests.len()
    );
    drop(matrix_sandbox);

    println!("[13/20] {CASE_REPLAY_BROWSER}: Playing a sandbox .rpy through the Replay Browser...");
    let replay_sandbox =
        SandboxDir::for_replay_playback(&assets_dir).expect("create replay sandbox");
    let replay_png = tmp.join("th07_verify_replay.png");
    let replay_script = "20-23:s,30-33:s,40-43:z,70-73:z";
    let (rpw, rph, rp_colors) =
        run_capture(&bin, replay_sandbox.path(), &replay_png, 180, 195, replay_script, None)
            .expect("replay browser playback capture failed");
    println!("  OK replay playback: {rpw}x{rph}, {rp_colors} quantized colors");
    assert!(rp_colors > 40, "replay playback frame looks blank");
    assert_ne!(
        png_digest(&title_png).expect("title digest"),
        png_digest(&replay_png).expect("replay digest"),
        "replay playback should leave the title screen"
    );
    drop(replay_sandbox);

    println!("[14/20] {CASE_STAGE1_BOSS}: Capturing Stage 1 Cirno boss spellcard with 4-life sandbox...");
    let boss_sandbox =
        SandboxDir::for_stage1_boss(&assets_dir).expect("create stage1 boss sandbox");
    let boss_png = tmp.join("th07_verify_stage1_boss.png");
    let (bw, bh, b_colors) = run_capture(
        &bin,
        boss_sandbox.path(),
        &boss_png,
        3500,
        3520,
        stage_enter_script,
        None,
    )
    .expect("stage1 boss capture failed");
    println!("  OK boss: {bw}x{bh}, {b_colors} quantized colors");
    assert!(b_colors > 40, "stage1 boss frame looks blank ({b_colors} colors)");
    assert_ne!(
        png_digest(&stage1_png).expect("stage1 digest"),
        png_digest(&boss_png).expect("boss digest"),
        "boss spellcard frame should differ from early Stage 1 gameplay"
    );
    drop(boss_sandbox);

    println!("[15/20] {CASE_OPTIONS_KEY_REMAP}: Remapping Shoot to Q through Key Config...");
    let remap_sandbox = SandboxDir::for_assets(&assets_dir).expect("create remap sandbox");
    let remap_png = tmp.join("th07_verify_key_remap.png");
    let remap_script = "20-23:s,30-33:s,40-43:s,50-53:s,60-63:s,70-73:z,90-93:s,100-103:s,110-113:s,120-123:s,130-133:s,140-143:s,150-153:s,160-163:z,180-183:z,200-203:q,230-233:esc";
    let (rmw, rmh, rm_colors) =
        run_capture(&bin, remap_sandbox.path(), &remap_png, 222, 260, remap_script, None)
            .expect("key remap capture failed");
    println!("  OK key remap: {rmw}x{rmh}, {rm_colors} quantized colors");
    assert!(rm_colors > 40, "key remap frame looks blank");
    assert_ne!(
        png_digest(&keyconfig_png).expect("keyconfig digest"),
        png_digest(&remap_png).expect("remap digest"),
        "remapped Key Config label should differ from the default binding screen"
    );
    let remap_cfg_path = remap_sandbox.path().join("Th07.cfg");
    let remap_cfg = std::fs::read(&remap_cfg_path)
        .expect("exiting Key Config should write Th07.cfg in sandbox");
    assert_eq!(remap_cfg.len(), th07::replay::CFG_SIZE);
    th07::replay::Th07Config::from_bytes(&remap_cfg)
        .expect("saved remap Th07.cfg should parse");
    drop(remap_sandbox);

    println!("[16/20] {CASE_RESULT_NAME_ENTRY}: Capturing Result name-entry alphabet grid...");
    let name_sandbox =
        SandboxDir::for_clean_scores(&assets_dir, false).expect("create name-entry sandbox");
    let name_png = tmp.join("th07_verify_result_name_entry.png");
    let name_script = "20-23:z,40-43:z,60-63:z,2800-2803:z";
    let (nw, nh, n_colors) =
        run_capture(&bin, name_sandbox.path(), &name_png, 2900, 2920, name_script, None)
            .expect("result name-entry capture failed");
    println!("  OK name entry: {nw}x{nh}, {n_colors} quantized colors");
    assert!(n_colors > 40, "result name-entry frame looks blank");
    assert_ne!(
        png_digest(&name_png).expect("name-entry digest"),
        png_digest(&result_scores_png).expect("result scores digest"),
        "name entry should differ from the Result score page"
    );
    drop(name_sandbox);

    println!(
        "[17/20] {CASE_REPLAY_RECORD}: Recording, saving and replaying a live Stage 1 run..."
    );
    let record_sandbox = SandboxDir::for_clean_scores(&assets_dir, true)
        .expect("create replay-record sandbox");
    let record_png = tmp.join("th07_verify_replay_saved.png");
    let record_script = "20-23:z,40-43:z,60-63:z,2800-2803:z,2950-2953:esc,3060-3063:z,3140-3143:z,3180-3183:z,3230-3233:z";
    let (rcw, rch, rc_colors) = run_capture(
        &bin,
        record_sandbox.path(),
        &record_png,
        3120,
        3320,
        record_script,
        None,
    )
    .expect("replay record/save capture failed");
    println!("  OK replay save prompt: {rcw}x{rch}, {rc_colors} quantized colors");
    assert!(rc_colors > 40, "replay save prompt frame looks blank");
    let replay_path = record_sandbox.path().join("replay").join("th7_01.rpy");
    let replay_bytes =
        std::fs::read(&replay_path).expect("Result replay save should write th7_01.rpy");
    let bundle =
        th07::replay::parse_replay(&replay_bytes).expect("saved T7RP replay should parse");
    assert!(
        bundle.stages.iter().any(|stage| {
            stage.as_ref().is_some_and(|s| !s.inputs.is_empty())
        }),
        "saved replay should contain recorded stage inputs"
    );
    let played_png = tmp.join("th07_verify_replay_recorded_play.png");
    let replay_script = "20-23:s,30-33:s,40-43:z,70-73:z";
    let (rpw, rph, rp_colors) = run_capture(
        &bin,
        record_sandbox.path(),
        &played_png,
        180,
        195,
        replay_script,
        None,
    )
    .expect("recorded replay playback capture failed");
    println!("  OK recorded replay playback: {rpw}x{rph}, {rp_colors} quantized colors");
    assert!(rp_colors > 40, "recorded replay playback frame looks blank");
    assert_ne!(
        png_digest(&title_png).expect("title digest"),
        png_digest(&played_png).expect("recorded replay digest"),
        "recorded replay playback should leave the title screen"
    );
    drop(record_sandbox);

    println!("[18/20] {CASE_ENDING}: Capturing ending epilogue and staff roll from real .end assets...");
    let ending_png = tmp.join("th07_verify_ending.png");
    let (ew, eh, e_colors) = run_capture_env(
        &bin,
        &assets_dir,
        &ending_png,
        420,
        440,
        "",
        None,
        &[("TH07_VERIFY_START", Some("ending"))],
    )
    .expect("ending epilogue capture failed");
    println!("  OK ending epilogue: {ew}x{eh}, {e_colors} quantized colors");
    assert!(e_colors > 40, "ending epilogue frame looks blank");
    assert_ne!(
        png_digest(&title_png).expect("title digest"),
        png_digest(&ending_png).expect("ending digest"),
        "ending epilogue should differ from the title screen"
    );
    let staff_png = tmp.join("th07_verify_staff_roll.png");
    let (stfw, stfh, stf_colors) = run_capture_env(
        &bin,
        &assets_dir,
        &staff_png,
        180,
        200,
        "",
        None,
        &[("TH07_VERIFY_START", Some("staff_roll"))],
    )
    .expect("staff roll capture failed");
    println!("  OK staff roll: {stfw}x{stfh}, {stf_colors} quantized colors");
    assert!(stf_colors > 40, "staff roll frame looks blank");
    assert_ne!(
        png_digest(&ending_png).expect("ending digest"),
        png_digest(&staff_png).expect("staff roll digest"),
        "staff roll should differ from the ending epilogue"
    );

    println!("[19/20] {CASE_LIVE_AUDIO}: Verifying live Pulse/PipeWire BGM and SFX output...");
    let bgm_sandbox =
        SandboxDir::for_live_audio(&assets_dir, true).expect("create live BGM sandbox");
    let bgm_png = tmp.join("th07_verify_audio_bgm.png");
    let (aw, ah, a_colors, bgm_peak, bgm_samples) = run_capture_with_audio_monitor(
        &bin,
        bgm_sandbox.path(),
        &bgm_png,
        60,
        100,
        "",
        &[("TH07_NO_AUDIO", None), ("TH07_FAST_FRAMES", None)],
    )
    .expect("live BGM audio capture failed");
    println!(
        "  OK live BGM: {aw}x{ah}, {a_colors} colors, monitor peak {bgm_peak:.4} ({bgm_samples} samples)"
    );
    assert!(a_colors > 40, "live BGM frame looks blank");
    assert!(
        bgm_peak > 0.01 && bgm_samples > 0,
        "live BGM monitor heard only silence (peak {bgm_peak}, samples {bgm_samples})"
    );
    drop(bgm_sandbox);
    let sfx_sandbox =
        SandboxDir::for_live_audio(&assets_dir, false).expect("create live SFX sandbox");
    let sfx_png = tmp.join("th07_verify_audio_sfx.png");
    let (sw2, sh2, s2_colors, sfx_peak, sfx_samples) = run_capture_with_audio_monitor(
        &bin,
        sfx_sandbox.path(),
        &sfx_png,
        50,
        80,
        "20-23:z",
        &[("TH07_NO_AUDIO", None), ("TH07_FAST_FRAMES", None)],
    )
    .expect("live SFX audio capture failed");
    println!(
        "  OK live SFX: {sw2}x{sh2}, {s2_colors} colors, monitor peak {sfx_peak:.4} ({sfx_samples} samples)"
    );
    assert!(s2_colors > 40, "live SFX frame looks blank");
    assert!(
        sfx_peak > 0.01 && sfx_samples > 0,
        "live SFX monitor heard only silence (peak {sfx_peak}, samples {sfx_samples})"
    );
    drop(sfx_sandbox);

    println!("[20/20] {CASE_GL_ZINK_FALLBACK}: Capturing Title Screen via OpenGL / Mesa Zink fallback...");
    let (gw, gh, g_colors) =
        run_capture(&bin, &assets_dir, &gl_png, 25, 35, "", Some("gl"))
            .expect("OpenGL fallback capture failed");
    println!("  OK: {gw}x{gh}, {g_colors} quantized colors ({})", gl_png.display());
    assert!(g_colors > 40, "GL fallback frame looks blank ({g_colors} colors)");

    println!("All live Wayland gameplay verifications passed!");
}
