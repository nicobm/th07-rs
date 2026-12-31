//! `Cirno-Labs/th07/src/app.h` / `unsorted437903.cpp`: Touhou 07 `App` /
//! `Supervisor` state machine, timing/config/audio orchestration and the
//! 60 FPS Wayland + pure Vulkan or OpenGL/EGL main loop.

pub mod controller;

use std::time::Instant;
#[cfg(feature = "platform")]
use std::time::Duration;

use crate::spriteengine::draw_solid_rect;
use crate::enemy::CombatWorld;
use crate::core::button;
use crate::unsorted::Rng;
use crate::screeneffect::{ScreenEffect, ScreenEffectType};
use crate::gamemanager::{Difficulty, GameState, ShotType};
use crate::player::{Player, Stage};
use crate::replay::{ReplayController, Th07Config};
use crate::ending::EndingScreen;
use crate::mainmenu::{MainMenu, MenuAction};
use crate::resultscreen::{ResultScreen, ResultScreenAction, ScoreData};
use crate::sound::{global_sound, sfx};
use crate::ascii::{draw_text_centered, PopupManager};
use crate::gui::dialogue::DialogueVm;
use crate::ascii::pause_menu::{PauseMenu, PauseMenuOutcome};
use crate::ascii::continue_menu::{ContinueMenu, ContinueMenuOutcome};
use crate::gui::{draw_hud, GuiHud, SpellcardBannerStats};

/// Official Japanese window title (rendered natively via pure-Rust `ab_glyph`
/// with automatic CJK+Latin font selection on GNOME/Adwaita Wayland CSD).
/// Also used as the audio client name so PipeWire/PulseAudio volume mixers show
/// the game title instead of the `oxisound` library default.
pub const WINDOW_TITLE: &str = "東方妖々夢　～ Perfect Cherry Blossom.";

/// `App::stateFlags` bit 3: no score is recorded (`app.h:267`).
pub const APP_STATE_FLAG_NO_SCORE: u32 = 8;

#[cfg(feature = "platform")]
const STARTUP_FAILURE_LOG_LIMIT: usize = 8192;
#[cfg(feature = "platform")]
const STARTUP_AUDIO_LOG_LINES: usize = 32;
#[cfg(feature = "platform")]
const STARTUP_ENV_VARS: &[&str] = &[
    "XDG_RUNTIME_DIR",
    "WAYLAND_DISPLAY",
    "PULSE_SERVER",
    "XDG_DATA_HOME",
    "TH07_ASSETS_DIR",
    "TH07_HEADLESS",
    "TH07_FAST_FRAMES",
    "TH07_NO_AUDIO",
    "TH07_AUDIO_DEBUG",
    "TH07_DEBUG_GAMEPAD",
    "TH07_NO_GAMEPAD",
    "TH07_ALWAYS_ON_TOP",
    "TH07_VERIFY_START",
    "VK_ICD_FILENAMES",
    "VK_DRIVER_FILES",
    "LD_LIBRARY_PATH",
];

#[cfg(feature = "platform")]
fn format_env_value(value: Option<&std::ffi::OsStr>) -> String {
    match value {
        None => "<unset>".to_owned(),
        Some(value) if value.is_empty() => "<empty>".to_owned(),
        Some(value) => value.to_string_lossy().into_owned(),
    }
}

#[cfg(feature = "platform")]
fn format_env_var(name: &str) -> String {
    format_env_value(std::env::var_os(name).as_deref())
}

#[cfg(feature = "platform")]
fn status_line(tag: &str, text: &str) -> String {
    format!("[{tag:^4}] {text}")
}

#[cfg(feature = "platform")]
fn truncate_utf8_with_suffix(text: &str, max_bytes: usize, suffix: &str) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let keep = max_bytes.saturating_sub(suffix.len());
    let mut end = keep.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(end.saturating_add(suffix.len()));
    out.push_str(&text[..end]);
    out.push_str(suffix);
    out
}

#[cfg(feature = "platform")]
fn truncate_startup_log(text: &str) -> String {
    truncate_utf8_with_suffix(
        text,
        STARTUP_FAILURE_LOG_LIMIT,
        "\n... (truncated)",
    )
}

#[cfg(feature = "platform")]
fn recent_audio_log_lines() -> Vec<String> {
    let mut lines: Vec<String> = crate::audio::output::recent_audio_debug()
        .into_iter()
        .filter(|line| {
            !(line.contains("store_sfx_wav") && line.contains("loaded"))
        })
        .collect();
    if lines.len() > STARTUP_AUDIO_LOG_LINES {
        lines = lines.split_off(lines.len() - STARTUP_AUDIO_LOG_LINES);
    }
    lines
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupervisorState {
    MainMenu,
    InGame,
    Paused,
    Ending,
    Retry,
    Result,
    Exit,
}

pub struct Supervisor {
    pub state: SupervisorState,
    pub menu: MainMenu,
    pub ending: EndingScreen,
    pub scores: ScoreData,
    pub game: GameState,
    pub player: Player,
    pub stage: Option<Stage>,
    pub combat: Option<CombatWorld>,
    pub dialogue: Option<DialogueVm>,
    pub config: Th07Config,
    pub replay: ReplayController,
    pub popups: PopupManager,
    pub gui: GuiHud,
    pub pause_menu: PauseMenu,
    pub continue_menu: ContinueMenu,
    pub result_screen: ResultScreen,
    /// `g_GameManager.maxRetries` (`MainMenu.cpp:2555-2566`, 3/4/5).
    pub max_retries: i32,
    pub prev_input: u16,
    pub prev_game_input: u16,
    /// One-frame delayed hardware input for live gameplay (`g_PlayButtons` is
    /// updated by `ReplayManager::OnUpdateRecord` after the player callback,
    /// while playback writes the recorded frame before the player callback).
    pub live_input_delay: u16,
    pub stage_fade_frames: i32,
    pub frame: i32,
    pub fps: f32,
    /// `App::fastClockStreak` / `maxFastClockStreak` / `fastClockCycleCount`
    /// / `fastClockCycles` / `clockMeasurementPending` and `stateFlags`
    /// (`app.h:267-295`, `CheckClockDrift` in `unsorted437903.cpp:31-89`).
    pub fast_clock_streak: i32,
    pub max_fast_clock_streak: i32,
    pub fast_clock_cycle_count: i32,
    pub fast_clock_cycles: i32,
    pub clock_measurement_pending: i32,
    pub state_flags: u32,
    /// `App::roundedFps` / `fpsWarning` / `achievedFrames` / `expectedFrames`
    /// (`app.h:255-263`, updated by `DrawFps` in `unsorted437903.cpp:769-878`).
    pub rounded_fps: i16,
    pub fps_warning: i32,
    pub achieved_frames: f32,
    pub expected_frames: f32,
    /// Attract-mode demo playback (`g_GameManager.demo` / `demoFrames` /
    /// `demoIdx`, `GameManager.cpp:163-184`).
    pub demo_mode: bool,
    pub demo_frames: i32,
    pub demo_index: u8,
    pub demo_fade: Option<ScreenEffect>,
    /// `g_GameManager.bulletLagTime` / `slowModeSlowActive`
    /// (`GameManager.cpp:294-307`).
    pub bullet_lag_time: i32,
    pub slow_mode_slow_active: bool,
    /// Currently displayed boss/midboss name (`GuiImpl` enemy-name texture;
    /// starts as the stage midboss and switches to the stage boss on
    /// `MsgRead(msgIdx % 10 == 0)`).
    pub boss_name: &'static str,
    /// `g_GameManager.catkAgain` snapshot taken at run start; Slow Mode
    /// restores it instead of committing spellcard stats from that run.
    run_start_spellcards: Vec<crate::resultscreen::SpellcardStat>,
    /// Chain-level `ScreenEffect` instances (currently fullscreen fades).
    pub screen_effects: Vec<ScreenEffect>,
    /// Wall-clock marks backing `Supervisor::UpdateStartupTime` / `UpdateTime`.
    startup_time_mark: Instant,
    game_time_mark: Option<Instant>,
}

impl Default for Supervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl Supervisor {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: SupervisorState::MainMenu,
            menu: MainMenu::new(),
            ending: EndingScreen::new(),
            scores: ScoreData::default(),
            game: GameState::default(),
            player: Player::new(ShotType::ReimuA),
            stage: None,
            combat: None,
            dialogue: None,
            config: Th07Config::default(),
            replay: ReplayController::new(),
            popups: PopupManager::new(),
            gui: GuiHud::new(),
            pause_menu: PauseMenu::new(),
            continue_menu: ContinueMenu::new(),
            result_screen: ResultScreen::new(),
            max_retries: 3,
            prev_input: 0,
            prev_game_input: 0,
            live_input_delay: 0,
            stage_fade_frames: 0,
            frame: 0,
            fps: 60.0,
            fast_clock_streak: 0,
            max_fast_clock_streak: 0,
            fast_clock_cycle_count: 0,
            fast_clock_cycles: 0,
            clock_measurement_pending: 0,
            state_flags: 0,
            rounded_fps: 60,
            fps_warning: 0,
            achieved_frames: 0.0,
            expected_frames: 0.0,
            demo_mode: false,
            demo_frames: 0,
            demo_index: 0,
            demo_fade: None,
            bullet_lag_time: 0,
            slow_mode_slow_active: false,
            boss_name: CombatWorld::stage_midboss_name(1),
            run_start_spellcards: Vec::new(),
            screen_effects: Vec::new(),
            startup_time_mark: Instant::now(),
            game_time_mark: None,
        }
    }

    /// `GuiImpl::MsgRead` (`Gui.cpp:775-808`): a dialogue with
    /// `msgIdx % 10 == 0` switches the boss-name banner to the stage boss.
    fn boss_name_for_msg(stage: i32, msg_id: i32, current: &'static str) -> &'static str {
        if msg_id % 10 == 0 {
            CombatWorld::stage_boss_info(stage).0
        } else {
            current
        }
    }

    /// `GameManager::OnUpdate` slow-mode bullet-count cadence
    /// (`GameManager.cpp:297-305`).
    #[must_use]
    const fn slow_mode_lag(bullet_count: usize, lag_time: i32) -> bool {
        (bullet_count >= 320 && lag_time % 3 == 0)
            || (bullet_count < 320 && bullet_count >= 224 && lag_time % 4 == 0)
            || (bullet_count < 224 && bullet_count >= 128 && lag_time % 5 == 0)
    }

    /// `App::ResetClockDriftCounters` (`mainmenu.cpp:25-31`).
    pub fn reset_clock_drift_counters(&mut self) {
        self.fast_clock_streak = 0;
        self.max_fast_clock_streak = 0;
        self.clock_measurement_pending = 0;
        self.fast_clock_cycle_count = 0;
        self.fast_clock_cycles = 0;
    }

    /// `App::CheckClockDrift` (`unsorted437903.cpp:31-89`): compares wall-clock
    /// elapsed seconds (`clock_time`) against the performance-counter elapsed
    /// seconds (`counter_time`). Tracks streaks where the wall clock ran over
    /// 2.5x faster and raises [`APP_STATE_FLAG_NO_SCORE`] once the meddling is
    /// sustained.
    pub fn check_clock_drift(&mut self, counter_time: f64, clock_time: f64) {
        if self.clock_measurement_pending == 0 {
            return;
        }
        if counter_time >= 1.0 {
            if clock_time / counter_time > 2.5 {
                self.fast_clock_streak += 1;
                if self.max_fast_clock_streak < self.fast_clock_streak {
                    self.max_fast_clock_streak = self.fast_clock_streak;
                }
                if self.fast_clock_cycle_count < self.fast_clock_streak {
                    self.fast_clock_cycle_count = self.fast_clock_streak;
                }
                if self.fast_clock_cycle_count >= 10 {
                    self.fast_clock_cycles += 1;
                    self.fast_clock_cycle_count = 0;
                }
            } else if self.fast_clock_streak != 0 {
                self.fast_clock_streak -= 1;
            }
            self.clock_measurement_pending = 0;
        }
        if self.max_fast_clock_streak >= 40 || self.fast_clock_cycles >= 16 {
            self.state_flags |= APP_STATE_FLAG_NO_SCORE;
        } else {
            self.state_flags &= !APP_STATE_FLAG_NO_SCORE;
        }
    }

    /// `DrawFps` measurement branch (`unsorted437903.cpp:796-822`): updates
    /// the achieved/expected frame accumulators and rounded FPS used by replay
    /// headers and HUD display. `active && draw` corresponds to the original
    /// `stateFlags >> 2 & 1 && draw` gate.
    pub fn apply_fps_sample(&mut self, fps: f32, active: bool, draw: bool) {
        if !(active && draw) {
            return;
        }
        let target = 60.0f32;
        self.expected_frames += target;
        if target * 0.9 < fps {
            self.achieved_frames += target;
        } else if target * 0.7 < fps {
            self.achieved_frames += target * 0.8;
        } else if target * 0.5 < fps {
            self.achieved_frames += target * 0.6;
        } else {
            self.achieved_frames += target * 0.5;
        }
        self.rounded_fps = (fps + 0.5) as i16;
    }

    /// Demo playback limits from `GameManager::OnUpdate`
    /// (`GameManager.cpp:170-181`): `(fade_start_frame, exit_frame)`.
    #[must_use]
    const fn demo_frame_limits(index: u8) -> (i32, i32) {
        match index {
            0 => (8100, 8220),
            1 => (7020, 7140),
            _ => (4620, 4740),
        }
    }

    pub fn init(&mut self) {
        self.startup_time_mark = Instant::now();
        // Load persistent `Th07.cfg` (56 bytes) if present
        if let Some(cfg_path) = crate::assets::resolve_path("Th07.cfg")
            && let Ok(bytes) = std::fs::read(&cfg_path)
                && let Ok(cfg) = Th07Config::from_bytes(&bytes) {
                    self.config = cfg;
                }
        if let Some(score_path) = crate::assets::resolve_path("score.dat") {
            self.scores = ScoreData::load_from_path(&score_path);
        }
        self.max_retries = self.scores.max_retries();
        crate::audio::output::audio_debug(format_args!(
            "Supervisor::init config music_mode={} play_sounds={} assets_root={}",
            self.config.music_mode,
            self.config.play_sounds,
            crate::assets::asset_root().display()
        ));
        if let Ok(mut snd) = global_sound().lock() {
            snd.set_music_mode(self.config.music_mode);
            snd.sfx_enabled = self.config.play_sounds != 0;
            snd.init();
        }
        if let Ok(mut anm) = crate::spriteengine::global_anm().lock() {
            let _ = anm.load_anm("ascii.anm");
            let _ = anm.load_anm("front.anm");
            let _ = anm.load_anm("text.anm");
        }
        self.menu.enter();
    }

    /// `MainMenu::AddedCallback` recomputes `maxRetries` from `plst.gameHours`
    /// whenever the title scene is entered (`MainMenu.cpp:2555-2566`).
    fn enter_main_menu(&mut self) {
        self.max_retries = self.scores.max_retries();
        self.replay.stop();
        self.demo_mode = false;
        self.demo_frames = 0;
        self.demo_fade = None;
        self.slow_mode_slow_active = false;
        self.reset_clock_drift_counters();
        self.menu.enter();
        self.state = SupervisorState::MainMenu;
    }

    /// `Supervisor::curState = SUPERVISOR_STATE_RESULTSCREEN_FROM_GAME`:
    /// `ResultScreen::RegisterChain(1)` enters name entry for normal runs or
    /// the replay-save prompt for practice.
    fn enter_result_screen(&mut self, practice: bool, finished: bool) {
        self.pause_game_time();
        self.update_startup_time();
        if finished {
            self.game.finished = true;
        }
        self.result_screen
            .begin_from_game(practice, &self.game, &mut self.scores);
        self.state = SupervisorState::Result;
    }

    /// `GameManager::AddedCallback`: Extra/Phantasm force 2 lives and Practice
    /// forces 8, otherwise `g_Supervisor.cfg.lifeCount` is used.
    fn effective_life_count(config_life_count: u8, difficulty: Difficulty, practice: bool) -> u8 {
        if practice {
            8
        } else if matches!(difficulty, Difficulty::Extra | Difficulty::Phantasm) {
            2
        } else {
            config_life_count
        }
    }

    fn current_life_count(&self) -> u8 {
        Self::effective_life_count(
            self.config.life_count,
            self.game.difficulty,
            self.game.practice,
        )
    }

    fn initial_bombs(&self) -> i32 {
        self.player.sht_header.as_ref().map_or(
            self.game.shot_type.initial_bombs(),
            |h| h.initial_bombs.round() as i32,
        )
    }

    /// `ReplayManager::OnUpdateRecord` + `OnUpdateRng`: store this frame's
    /// input/event flags, then clear the per-frame flags. Slow mode disables
    /// input recording (Extra/Phantasm force slowMode = 0).
    fn record_live_frame(&mut self, input: u16) {
        if self.replay.is_recording() {
            let flags = self.game.replay_event_flags;
            let slow = self.config.slow_mode != 0
                && !matches!(
                    self.game.difficulty,
                    Difficulty::Extra | Difficulty::Phantasm
                );
            if !slow {
                self.replay.record_frame_with_clock(
                    input,
                    flags,
                    self.rounded_fps,
                    self.fast_clock_streak != 0,
                );
            }
        }
        self.game.last_replay_event_flags = self.game.replay_event_flags;
        self.game.replay_event_flags = 0;
    }

    /// Human-readable name for the configured BGM playback mode.
    #[cfg(feature = "platform")]
    #[must_use]
    const fn music_mode_label(mode: u8) -> &'static str {
        match mode {
            0 => "OFF",
            1 => "WAV",
            2 => "MIDI",
            _ => "UNKNOWN",
        }
    }

    /// Prints a compact startup status summary to the terminal (seven lines),
    /// and writes a bounded technical `startup-failure.log` if any check failed.
    #[cfg(feature = "platform")]
    fn print_startup_status(supervisor: &Supervisor) {
        use std::fmt::Write as _;
        use std::io::Write as _;

        let cfg_path = crate::assets::resolve_path("Th07.cfg");
        let cfg_present = cfg_path.as_ref().is_some_and(|path| path.exists());
        let (tracks, sfx) = (
            global_sound().lock().map_or(0, |snd| snd.tracks.len()),
            crate::audio::output::sfx_clip_count(),
        );
        let (dat_path, bgm_path) = crate::assets::with_assets(|idx| {
            (idx.th07_dat.clone(), idx.thbgm_dat.clone())
        })
        .unwrap_or((None, None));
        let dat_ok = dat_path.as_ref().is_some_and(|path| path.exists());
        let bgm_ok = bgm_path.as_ref().is_some_and(|path| path.exists());
        let audio_status = crate::audio::output::audio_status();
        let video_adapter =
            crate::platform::video_adapter_info().unwrap_or("Wayland surface ready");
        let gamepad_disabled = std::env::var_os("TH07_NO_GAMEPAD").is_some();
        let gamepads = if gamepad_disabled {
            0
        } else {
            crate::app::controller::connected_device_count()
        };
        let cfg_source = if cfg_present { "Th07.cfg" } else { "defaults" };
        let music_label = Supervisor::music_mode_label(supervisor.config.music_mode);
        let sfx_label = if supervisor.config.play_sounds != 0 {
            "ON"
        } else {
            "OFF"
        };

        let mut lines = Vec::with_capacity(7);
        let mut failed_checks: Vec<&'static str> = Vec::new();

        lines.push(format!(
            "{} — {} (v1.00b)",
            crate::version::label(),
            WINDOW_TITLE
        ));
        lines.push(status_line(
            "OK",
            &format!("Video: {} — {video_adapter}", crate::platform::VIDEO_BACKEND_NAME),
        ));

        let audio_tag = match &audio_status {
            Ok(_) if tracks > 0 && sfx > 0 => "OK",
            Ok(_) => "FAIL",
            Err(err) if err.contains("TH07_NO_AUDIO") => "SKIP",
            Err(_) => "FAIL",
        };
        if audio_tag == "FAIL" {
            failed_checks.push("Audio");
        }
        let audio_text = match &audio_status {
            Ok(description) if tracks > 0 && sfx > 0 => {
                format!("Audio: {description}")
            }
            Ok(description) => format!(
                "Audio: {description} — {tracks} BGM tracks, {sfx} SFX loaded"
            ),
            Err(err) => format!("Audio: {err}"),
        };
        lines.push(status_line(audio_tag, &audio_text));

        let input_text = if gamepad_disabled {
            "Input: Wayland keyboard/mouse — gamepad disabled by TH07_NO_GAMEPAD".to_owned()
        } else {
            format!(
                "Input: Wayland keyboard/mouse + gamepad hotplug — {gamepads} gamepad(s) detected"
            )
        };
        lines.push(status_line("OK", &input_text));

        let assets_tag = if dat_ok && bgm_ok { "OK" } else { "FAIL" };
        if assets_tag == "FAIL" {
            failed_checks.push("Assets");
        }
        lines.push(status_line(
            assets_tag,
            &format!(
                "Assets: Th07.dat {}, Thbgm.dat {} — {tracks} BGM tracks, {sfx} SFX loaded",
                if dat_ok { "OK" } else { "MISSING" },
                if bgm_ok { "OK" } else { "MISSING" },
            ),
        ));

        let config_tag = if supervisor.config.music_mode != 0
            || supervisor.config.play_sounds != 0
        {
            "OK"
        } else {
            "WARN"
        };
        lines.push(status_line(
            config_tag,
            &format!(
                "Config: {cfg_source} — music={music_label}, SFX={sfx_label}, lives={}",
                supervisor.config.life_count,
            ),
        ));
        lines.push(status_line(
            "OK",
            "Startup complete — opening title screen",
        ));

        for line in &lines {
            println!("{line}");
        }

        if !failed_checks.is_empty() {
            let cwd = std::env::current_dir().map_or_else(
                |err| format!("<unavailable: {err}>"),
                |path| path.display().to_string(),
            );
            let timestamp_unix = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_secs());
            let format_asset = |name: &str, path: &Option<std::path::PathBuf>| {
                let (state, where_text) = match path {
                    Some(path) if path.exists() => ("OK", path.display().to_string()),
                    Some(path) => ("MISSING", path.display().to_string()),
                    None => ("MISSING", "<path unavailable>".to_owned()),
                };
                format!("  {name}: {state} ({where_text})")
            };
            let cfg_path_text = cfg_path
                .as_ref()
                .map_or_else(|| "<none>".to_owned(), |path| path.display().to_string());
            let audio_detail = match &audio_status {
                Ok(description) => description.clone(),
                Err(err) => err.clone(),
            };
            let mut log = String::new();
            let _ = writeln!(log, "{} — {} (v1.00b)", crate::version::label(), WINDOW_TITLE);
            let _ = writeln!(
                log,
                "target: {}-{}",
                std::env::consts::OS,
                std::env::consts::ARCH
            );
            let _ = writeln!(log, "timestamp_unix: {timestamp_unix}");
            let _ = writeln!(log, "cwd: {cwd}");
            let _ = writeln!(log, "\nstartup_report:");
            for line in &lines {
                let _ = writeln!(log, "  {line}");
            }
            let _ = writeln!(log, "failed_checks: {}", failed_checks.join(", "));
            let _ = writeln!(log, "\nvideo:");
            let _ = writeln!(log, "  backend: {}", crate::platform::VIDEO_BACKEND_NAME);
            let _ = writeln!(log, "  adapter: {video_adapter}");
            let _ = writeln!(log, "  error: none");
            let _ = writeln!(log, "\naudio:");
            let _ = writeln!(log, "  status: {audio_tag}");
            let _ = writeln!(log, "  detail: {audio_detail}");
            let _ = writeln!(log, "  bgm_tracks: {tracks}");
            let _ = writeln!(log, "  sfx_clips: {sfx}");
            let _ = writeln!(log, "\nassets:");
            let _ = writeln!(log, "{}", format_asset("Th07.dat", &dat_path));
            let _ = writeln!(log, "{}", format_asset("Thbgm.dat", &bgm_path));
            let _ = writeln!(log, "\ninput:");
            let _ = writeln!(log, "  gamepads_detected: {gamepads}");
            let _ = writeln!(log, "  gamepad_disabled_by_env: {gamepad_disabled}");
            let _ = writeln!(log, "\nconfig:");
            let _ = writeln!(log, "  source: {cfg_source}");
            let _ = writeln!(log, "  path: {cfg_path_text}");
            let _ = writeln!(log, "  music_mode: {music_label}");
            let _ = writeln!(log, "  sfx: {sfx_label}");
            let _ = writeln!(log, "  lives: {}", supervisor.config.life_count);
            let _ = writeln!(log, "  bombs: {}", supervisor.config.bomb_count);
            let _ = writeln!(log, "\nenvironment:");
            for name in STARTUP_ENV_VARS {
                let _ = writeln!(log, "  {name}={}", format_env_var(name));
            }
            let recent_audio = recent_audio_log_lines();
            let _ = writeln!(
                log,
                "\nrecent audio log ({} lines):",
                recent_audio.len()
            );
            if recent_audio.is_empty() {
                let _ = writeln!(log, "  <none>");
            } else {
                for line in recent_audio {
                    let _ = writeln!(log, "  {line}");
                }
            }

            let log_path = crate::assets::asset_root().join("startup-failure.log");
            let bounded = truncate_startup_log(&log);
            match std::fs::write(&log_path, bounded.as_bytes()) {
                Ok(()) => {
                    let saved_path =
                        std::fs::canonicalize(&log_path).unwrap_or_else(|_| log_path.clone());
                    println!(
                        "[INFO] Startup diagnostics saved to: {}",
                        saved_path.display()
                    );
                }
                Err(err) => {
                    println!("[WARN] Could not save startup diagnostics: {err}");
                }
            }
        }
        let _ = std::io::stdout().flush();
    }

fn save_config(&mut self) {
        if let Ok(snd) = global_sound().lock() {
            if !snd.bgm_enabled {
                self.config.music_mode = 0;
            } else if self.config.music_mode == 0 {
                self.config.music_mode = 1;
            }
            self.config.play_sounds = u8::from(snd.sfx_enabled);
        }
        #[cfg(feature = "platform")]
        {
            self.config.windowed = u8::from(!crate::platform::is_fullscreen());
        }
        if let Some(cfg_path) = crate::assets::resolve_path("Th07.cfg") {
            let _ = std::fs::write(cfg_path, self.config.to_bytes());
        }
    }

    fn update_startup_time(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.startup_time_mark).as_millis() as u64;
        self.scores.add_total_time_ms(elapsed);
        self.startup_time_mark = now;
    }

    fn pause_game_time(&mut self) {
        if let Some(mark) = self.game_time_mark.take() {
            self.scores
                .add_game_time_ms(mark.elapsed().as_millis() as u64);
        }
    }

    fn resume_game_time(&mut self) {
        if self.game_time_mark.is_none() {
            self.game_time_mark = Some(Instant::now());
        }
    }

    fn save_scores(&mut self) {
        // `ResultScreen::SaveScore` calls `UpdateStartupTime` before writing Plst.
        self.update_startup_time();
        if let Some(score_path) = crate::assets::resolve_path("score.dat") {
            let _ = self.scores.save_to_path(&score_path);
        }
    }

    fn apply_saved_high_score(
        game: &mut GameState,
        scores: &ScoreData,
        difficulty: Difficulty,
        shot_type: ShotType,
        stage_num: i32,
        practice: bool,
    ) {
        if practice {
            let stage_zero = (stage_num.max(1) - 1) as usize;
            let score = ScoreData::practice_index(shot_type, stage_zero, difficulty)
                .and_then(|idx| scores.practice_scores.get(idx))
                .map_or(0, |p| (p.score.max(0) as u64) * 10);
            game.hi_score = score;
            game.high_score_num_continues = 0;
        } else {
            let top = scores.top_for(difficulty, shot_type).into_iter().next();
            if let Some(entry) = top {
                game.hi_score = if entry.score > 1_000_000 {
                    entry.score
                } else {
                    1_000_000
                };
                game.high_score_num_continues = entry.num_retries.max(0) as u32;
            } else {
                game.hi_score = 1_000_000;
                game.high_score_num_continues = 0;
            }
        }
    }

    /// `Supervisor.cpp:272-288` + `GameManager::AddedCallback`: pause-menu
    /// restart starts a fresh run at stage 1 for normal difficulties, but
    /// keeps the current stage for practice and Extra/Phantasm.
    fn pause_restart_stage(difficulty: Difficulty, stage: i32, practice: bool) -> i32 {
        if !practice && !matches!(difficulty, Difficulty::Extra | Difficulty::Phantasm) {
            1
        } else {
            stage
        }
    }

    fn start_stage(&mut self, difficulty: Difficulty, shot_type: ShotType, stage_num: i32, practice: bool) {
        self.demo_mode = false;
        self.demo_frames = 0;
        self.demo_fade = None;
        self.slow_mode_slow_active = false;
        // `GameManager::AddedCallback` (`gamemanager.cpp:465`) and
        // `Gui::MsgRead` stage-change path (`gui.cpp:837`).
        self.clock_measurement_pending = 0;
        let mut game = GameState::new(difficulty, shot_type, stage_num, practice);
        Self::apply_saved_high_score(&mut game, &self.scores, difficulty, shot_type, stage_num, practice);
        game.lives = i32::from(Self::effective_life_count(
            self.config.life_count,
            difficulty,
            practice,
        ));
        self.game = game;
        self.run_start_spellcards.clone_from(&self.scores.spellcards);
        self.player = Player::new(shot_type);
        self.stage = Some(Stage::load(stage_num));
        self.boss_name = CombatWorld::stage_midboss_name(stage_num);
        Self::reset_stage_effects(stage_num);
        let combat = CombatWorld::new(stage_num);
        let seed = combat.rng.get_seed();
        crate::core::global::init_rng(seed);
        self.combat = Some(combat);
        self.dialogue = Some(DialogueVm::load(stage_num, shot_type));
        self.popups.clear();
        self.gui.configure_stage(shot_type, stage_num);
        {
            let anm = crate::spriteengine::global_anm().lock().ok();
            self.gui.reset_for_stage(true, anm.as_deref());
        }
        self.replay.begin_recording(difficulty, shot_type, self.config);
        self.replay.begin_stage_recording(stage_num, &self.game, seed);
        self.prev_game_input = 0;
        self.live_input_delay = 0;
        self.game_time_mark = Some(Instant::now());
        self.state = SupervisorState::InGame;
    }

    pub fn start_replay_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (difficulty, shot_type, stage_num) = self.replay.load_for_playback(bytes)?;
        self.demo_mode = false;
        self.demo_frames = 0;
        self.demo_fade = None;
        self.load_playback_stage(difficulty, shot_type, stage_num);
        Ok(())
    }

    /// `MainMenu::OnUpdatePreInput` demo handoff + `GameManager::AddedCallback`
    /// replay path (`MainMenu.cpp:285-318`, `GameManager.cpp:725-732`): starts
    /// playing one of the built-in `data/demo/demorpy*.rpy` attract replays.
    fn start_demo_bytes(&mut self, index: u8, bytes: &[u8]) -> Result<(), String> {
        let (difficulty, shot_type, stage_num) = self.replay.load_for_playback(bytes)?;
        self.load_playback_stage(difficulty, shot_type, stage_num);
        self.demo_mode = true;
        self.demo_frames = 0;
        self.demo_index = index;
        self.demo_fade = None;
        Ok(())
    }

    fn start_replay_file(&mut self, filename: &str) {
        let Some(replay_dir) = crate::assets::resolve_path("replay") else {
            return;
        };
        let path = replay_dir.join(filename);
        if let Ok(bytes) = std::fs::read(&path) {
            let _ = self.start_replay_bytes(&bytes);
        }
    }

    fn load_playback_stage(&mut self, difficulty: Difficulty, shot_type: ShotType, stage_num: i32) {
        self.clock_measurement_pending = 0;
        let mut game = GameState::new(difficulty, shot_type, stage_num, false);
        Self::apply_saved_high_score(&mut game, &self.scores, difficulty, shot_type, stage_num, false);
        self.game = game;
        self.player = Player::new(shot_type);
        let mut combat = CombatWorld::new(stage_num);
        // `GameManager::AddedCallback` (`gamemanager.cpp:676-682`):
        // `ReplayManager::RegisterChain(1)` seeds `g_Rng` BEFORE
        // `Stage::RegisterChain`, `BulletManager`, `EnemyManager`,
        // `EffectManager`, and `Gui` run their `AddedCallback`s.
        if let Some(seed) = self
            .replay
            .apply_stage_playback_snapshot(stage_num, &mut self.game)
        {
            crate::core::global::init_rng(seed);
        } else {
            crate::core::global::init_rng(combat.rng.get_seed());
        }
        self.stage = Some(Stage::load(stage_num));
        self.boss_name = CombatWorld::stage_midboss_name(stage_num);
        combat.init_drop_table_from_global_rng();
        Self::reset_stage_effects(stage_num);
        // `ReplayManager::PlayAddedCallback` (`replay.cpp:337-343`): if the
        // stage starts with cherry+ >= 50,000, clamp and enter Border immediately.
        if self.game.cherry_plus >= 50_000 {
            self.game.cherry_plus = 50_000;
            let anm = crate::spriteengine::global_anm().lock().ok();
            self.player
                .try_activate_border_with_mgr(&mut self.game, false, anm.as_deref());
        }
        self.combat = Some(combat);
        self.dialogue = Some(DialogueVm::load(stage_num, shot_type));
        self.popups.clear();
        self.gui.configure_stage(shot_type, stage_num);
        {
            let anm = crate::spriteengine::global_anm().lock().ok();
            self.gui.reset_for_stage(true, anm.as_deref());
        }
        self.prev_game_input = 0;
        self.live_input_delay = 0;
        self.game_time_mark = None;
        self.state = SupervisorState::InGame;
    }

    /// `EffectManager::Reset`/`AddedCallback`: clear the pool and load the
    /// per-stage effect ANM (plus `etama.anm`, which holds the effect scripts).
    fn reset_stage_effects(stage_num: i32) {
        // Lock order everywhere is ANM -> effects; keep it here too.
        if let Ok(mut anm) = crate::spriteengine::global_anm().lock() {
            let _ = anm.load_anm(crate::effect::stage_effect_anm(stage_num));
            let _ = anm.load_anm("etama.anm");
            let _ = anm.load_anm(&format!("std{stage_num}txt.anm"));
            for file in crate::stage::spellcard_anm_files(stage_num) {
                let _ = anm.load_anm(file);
            }
        }
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            fx.reset_for_stage(stage_num);
        }
        crate::stage::reset_spellcard_runtime(stage_num);
    }

    fn advance_next_stage(&mut self) {
        if self.replay.is_playing() {
            if let Some(next_stage) = self
                .replay
                .next_recorded_stage(self.game.stage, self.game.difficulty)
            {
                let d = self.game.difficulty;
                let s = self.game.shot_type;
                self.load_playback_stage(d, s, next_stage);
            } else {
                self.replay.stop();
                self.enter_main_menu();
            }
            return;
        }
        let next = self.game.stage + 1;
        if self.game.practice {
            self.replay.commit_active_recording(self.game.score);
            self.enter_result_screen(true, false);
            return;
        }
        if self.game.stage >= 7 {
            // Extra / Phantasm clears go straight to ResultScreen from game
            // (`Gui.cpp:1049-1064`).
            self.game.finished = true;
            self.scores.mark_extra_clear(self.game.shot_type, self.game.difficulty);
            self.replay.commit_active_recording(self.game.score);
            self.enter_result_screen(false, true);
            return;
        }
        if next > 6 {
            // Normal stage 6 clear: Ending first, then ResultScreen
            // (`Gui.cpp:1066-1071`, `Ending.cpp:519`).
            self.game.finished = true;
            self.scores.mark_ending_clear(
                self.game.shot_type,
                self.game.difficulty,
                self.game.num_retries,
            );
            self.scores.increment_no_continue_clear(self.game.difficulty);
            self.replay.commit_active_recording(self.game.score);
            self.pause_game_time();
            self.ending.enter_for_shot(self.game.shot_type);
            self.state = SupervisorState::Ending;
            return;
        }
        self.scores.update_clrd_stage_clear(
            self.game.shot_type,
            self.game.difficulty,
            self.game.num_retries,
            next,
        );
        self.game.stage = next;
        self.game.stage_frame = 0;
        self.clock_measurement_pending = 0;
        self.game.subrank = 0;
        self.game.graze_in_stage = 0;
        self.game.point_items_stage = 0;
        // `GameManager::AddedCallback` NEXT_STAGE branch (`GameManager.cpp:669-672`):
        // guiScore takes the current internal score and the roll diff resets.
        let displayed = (self.game.score / 10).min(999_999_999) as u32;
        self.game.gui_score = displayed;
        self.game.gui_score_difference = 0;
        self.prev_game_input = 0;
        self.live_input_delay = 0;
        self.player.reset_stage_shots();
        self.player.active_bomb = None;
        self.player.bomb_timer = 0;
        self.player.is_bombing = false;
        self.player.effective_framerate_multiplier = 1.0;
        self.stage = Some(Stage::load(next));
        self.boss_name = CombatWorld::stage_midboss_name(next);
        Self::reset_stage_effects(next);
        let combat = CombatWorld::new(next);
        let seed = combat.rng.get_seed();
        crate::core::global::init_rng(seed);
        self.combat = Some(combat);
        self.dialogue = Some(DialogueVm::load(next, self.game.shot_type));
        self.popups.clear();
        self.gui.configure_stage(self.game.shot_type, next);
        {
            let anm = crate::spriteengine::global_anm().lock().ok();
            self.gui.reset_for_stage(false, anm.as_deref());
        }
        self.stage_fade_frames = 45;
        self.replay.begin_stage_recording(next, &self.game, seed);
    }

    pub fn tick(&mut self, input: u16) {
        // Flush any sounds queued by an early-returning previous frame and
        // advance the 1 ms MIDI timer callback (`MidiOutput::OnTimerElapsed`).
        if let Ok(mut snd) = global_sound().lock() {
            snd.process_sfx_queue();
            snd.tick_midi();
        }
        self.frame += 1;
        if self.stage_fade_frames > 0 {
            self.stage_fade_frames -= 1;
        }
        let pressed = |bit: u16| (input & bit) != 0 && (self.prev_input & bit) == 0;

        match self.state {
            SupervisorState::MainMenu => {
                let default_difficulty = Difficulty::ALL
                    .get(self.config.default_difficulty as usize)
                    .copied()
                    .unwrap_or(Difficulty::Normal);
                match self.menu.update(
                    input,
                    self.prev_input,
                    &self.scores,
                    default_difficulty,
                    &mut self.config,
                ) {
                    MenuAction::None => {}
                    MenuAction::StartGame {
                        difficulty,
                        shot_type,
                        stage,
                        practice,
                    } => {
                        self.scores.increment_play_counts(
                            difficulty,
                            shot_type,
                            practice,
                            false,
                        );
                        if practice {
                            let stage_zero = (stage.max(1) - 1) as usize;
                            self.scores.increment_practice_play_count(
                                shot_type,
                                stage_zero,
                                difficulty,
                            );
                        }
                        self.start_stage(difficulty, shot_type, stage, practice);
                    }
                    MenuAction::PlayReplay(filename) => {
                        self.start_replay_file(&filename);
                    }
                    MenuAction::PlayDemo { index, bytes } => {
                        if self.start_demo_bytes(index, &bytes).is_err() {
                            self.enter_main_menu();
                        }
                    }
                    MenuAction::OpenResult => {
                        self.result_screen.begin_from_menu(&self.scores);
                        self.state = SupervisorState::Result;
                    }
                    MenuAction::SaveConfig => {
                        self.save_config();
                    }
                    MenuAction::Quit => {
                        self.state = SupervisorState::Exit;
                    }
                }
            }
            SupervisorState::InGame => {
                if self.demo_mode {
                    // `GameManager::OnUpdate` demo block (`GameManager.cpp:163-184`):
                    // any raw button edge returns to the title screen, and the
                    // per-demo frame limits fade the playfield/music then exit.
                    if input != 0 && input != self.prev_input {
                        self.enter_main_menu();
                        self.prev_input = input;
                        return;
                    }
                    self.demo_frames += 1;
                    let (fade_at, exit_at) = Self::demo_frame_limits(self.demo_index);
                    if self.demo_frames == fade_at {
                        self.demo_fade = Some(ScreenEffect::new(
                            ScreenEffectType::FadeOut,
                            120,
                            0,
                            0,
                            0,
                        ));
                        if let Ok(mut snd) = global_sound().lock() {
                            snd.fade_out_bgm(3.0);
                        }
                    }
                    if self.demo_frames >= exit_at {
                        self.enter_main_menu();
                        self.prev_input = input;
                        return;
                    }
                    if let Some(fade) = self.demo_fade.as_mut() {
                        let mut rng = Rng::new(1);
                        if !fade.update(false, self.game.stage_frame, &mut rng) {
                            self.demo_fade = None;
                        }
                    }
                }
                if !self.demo_mode
                    && !self.slow_mode_slow_active
                    && pressed(button::TH_BUTTON_MENU)
                {
                    self.pause_game_time();
                    self.state = SupervisorState::Paused;
                    self.pause_menu.begin();
                    self.game.replay_event_flags |= crate::replay::replay_event::PAUSED;
                    if let Ok(snd) = global_sound().lock() {
                        if self.game.stage != 6 || self.gui.frame_counter >= 300 {
                            snd.pause_bgm();
                        }
                        snd.play_sfx(sfx::PAUSED);
                    }
                } else {
                    // `EnemyManager::OnUpdate` (`EnemyManager.cpp:625-635`):
                    // totalPlayTime only advances when no dialogue message is
                    // currently active.
                    let msg_before_update = self
                        .dialogue
                        .as_ref()
                        .is_some_and(|d| d.is_active());
                    if !msg_before_update {
                        self.game.total_play_time = self.game.total_play_time.saturating_add(1);
                    }
                    self.game.update_gui_score();
                    if let Ok(anm) = crate::spriteengine::global_anm().lock() {
                        self.gui.tick_ascii_vms(&anm);
                    }
                    if self.config.slow_mode != 0 {
                        self.slow_mode_slow_active = false;
                        self.bullet_lag_time += 1;
                        let bullet_count = self
                            .combat
                            .as_ref()
                            .map_or(0, |c| c.bullets.iter().filter(|b| b.active).count());
                        if Self::slow_mode_lag(bullet_count, self.bullet_lag_time) {
                            self.slow_mode_slow_active = true;
                            self.prev_input = input;
                            return;
                        }
                        if bullet_count < 128 {
                            self.bullet_lag_time = 0;
                        }
                    }
                    let live_delayed_input = self.live_input_delay;
                    self.live_input_delay = input;
                    let game_input = if self.replay.is_playing() {
                        match self.replay.next_playback_frame() {
                            Some((recorded, fps_sample)) => {
                                if let Some((rounded, warning)) = fps_sample {
                                    self.rounded_fps = rounded;
                                    self.fps_warning = i32::from(warning);
                                }
                                recorded
                            }
                            None => {
                                self.advance_next_stage();
                                self.prev_input = input;
                                return;
                            }
                        }
                    } else {
                        live_delayed_input
                    };
                    let prev_game_input = self.prev_game_input;
                    let dialogue_active = self
                        .dialogue
                        .as_ref()
                        .is_some_and(|d| d.is_active());
                    let msg_wait = self
                        .dialogue
                        .as_ref()
                        .is_some_and(|d| d.msg_wait());
                    // `Stage::OnUpdate` (calc chain priority 7) runs before
                    // `Player::OnUpdate` (priority 8).
                    if let Some(st) = &mut self.stage {
                        st.update();
                    }
                    self.player.effective_framerate_multiplier = self
                        .combat
                        .as_ref()
                        .map_or(1.0, |c| c.effective_framerate_multiplier);
                    let bomb = self.player.update_with_msg(
                        game_input,
                        prev_game_input,
                        &mut self.game,
                        dialogue_active,
                    );
                    if let Some((sprite, name)) = self.player.pending_bomb_banner.take() {
                        let guard = crate::spriteengine::global_anm().lock().ok();
                        self.gui
                            .show_bomb_name(sprite, &name, guard.as_deref());
                    }
                    if self.player.pending_end_bomb_banner {
                        self.player.pending_end_bomb_banner = false;
                        self.gui.end_bomb_name();
                    }
                    self.prev_game_input = game_input;
                    self.gui.update_ui_fade(
                        self.player.x - crate::gui::PLAYFIELD_X,
                        self.player.y - crate::gui::PLAYFIELD_Y,
                    );
                    let mut game_over = false;
                    let mut stage_done = false;
                    let mut popup_requests = Vec::new();
                    let mut framerate_multiplier = 1.0;
                    let mut boss_marker_updates = Vec::new();
                    let mut pending_spellcard_begin = None;
                    let mut pending_spellcard_capture = None;
                    let mut pending_end_spellcard_banner = false;
                    let mut spellcard_seconds = None;
                    if let Some(combat) = &mut self.combat {
                        combat.rng = crate::core::global::get_rng();
                        game_over = combat.update(&mut self.player, &mut self.game, bomb, msg_wait);
                        crate::core::global::set_rng(combat.rng);
                        spellcard_seconds = combat.spellcard_seconds_remaining;
                        popup_requests = std::mem::take(&mut combat.pending_popups);
                        pending_spellcard_begin = combat.pending_spellcard_begin.take();
                        pending_spellcard_capture = combat.pending_spellcard_capture.take();
                        pending_end_spellcard_banner = combat.pending_end_spellcard_banner;
                        combat.pending_end_spellcard_banner = false;
                        framerate_multiplier = combat.effective_framerate_multiplier;
                        for e in &combat.enemies {
                            if e.active && e.is_boss && (0..4).contains(&e.boss_id) {
                                let marker_x = if e.hidden { -999.0 } else { e.x };
                                boss_marker_updates.push((
                                    e.boss_id as usize,
                                    marker_x,
                                    i32::from(e.use_color2),
                                ));
                            }
                        }
                        if let Some(msg_id) = combat.pending_msg.take() {
                            // `GuiImpl::MsgRead`: `clear_for_msg` already ran
                            // inline in `CombatWorld::update` when timeline
                            // opcode 8 fired; here we start the dialogue VM.
                            self.boss_name = Self::boss_name_for_msg(
                                self.game.stage,
                                msg_id,
                                self.boss_name,
                            );
                            popup_requests.extend(std::mem::take(&mut combat.pending_popups));
                            crate::stage::ack_msg_read(msg_id);
                            if let Some(dlg) = &mut self.dialogue {
                                dlg.start(msg_id);
                            }
                        }
                        if combat.stage_cleared && combat.clear_timer == 0 {
                            stage_done = true;
                        }
                    }
                    // `Gui::OnUpdate` / `GuiImpl::RunMsg` (calc chain priority
                    // 13, after `EnemyManager`/`EffectManager`/`BulletManager`):
                    // step dialogue, break any active Border, and recollect items.
                    let mut next_level = false;
                    let mut stage_results = false;
                    let mut stage_music_text = None;
                    let mut fade_in_fullscreen = false;
                    if let Some(dlg) = &mut self.dialogue {
                        dlg.update(game_input, prev_game_input);
                        next_level = dlg.next_level;
                        stage_results = dlg.stage_results;
                        dlg.stage_results = false;
                        stage_music_text = dlg.stage_music_text.take();
                        fade_in_fullscreen = dlg.fade_in_fullscreen;
                        dlg.fade_in_fullscreen = false;
                    }
                    if fade_in_fullscreen {
                        self.screen_effects.push(ScreenEffect::new(
                            ScreenEffectType::FadeOutFullscreen,
                            0x192,
                            0x00ff_ffff,
                            0,
                            0,
                        ));
                    }
                    if let Some(idx) = stage_music_text {
                        let guard = crate::spriteengine::global_anm().lock().ok();
                        self.gui.show_stage_music_text(
                            idx,
                            self.game.stage == 6,
                            guard.as_deref(),
                        );
                    }
                    if stage_results {
                        // `MSG_STAGERESULTS` (`Gui.cpp:999-1014`): stage 6 and
                        // Extra/Phantasm disable further point-item extends.
                        if self.game.stage >= 6 {
                            self.game.extends_from_points = -1;
                        }
                        self.gui.begin_stage_results(&self.game);
                    }
                    if next_level {
                        self.record_live_frame(input);
                        self.advance_next_stage();
                        self.prev_input = input;
                        return;
                    }
                    let run_msg = self
                        .dialogue
                        .as_ref()
                        .is_some_and(|d| d.is_active());
                    if run_msg {
                        if self.player.border_state != crate::player::BorderState::None {
                            self.player.break_border_naturally(&mut self.game);
                        }
                        if self.player.player_state != crate::player::PlayerState::Dead
                            && let Some(combat) = &mut self.combat
                        {
                            combat.remove_all_items();
                        }
                    }
                    if let Some((idx, portrait, name, raw_name)) = pending_spellcard_begin {
                        if !self.replay.is_playing() {
                            let shot_idx = self.game.shot_type as usize;
                            self.scores.begin_spellcard_attempt(
                                idx,
                                &name,
                                &raw_name,
                                shot_idx,
                            );
                        }
                        let guard = crate::spriteengine::global_anm().lock().ok();
                        self.gui.show_spell_card_name(portrait, &name, guard.as_deref());
                    }
                    if pending_end_spellcard_banner {
                        self.gui.end_spell_card_name();
                    }
                    if !self.replay.is_playing() {
                        let shot_idx = self.game.shot_type as usize;
                        if let Some((idx, score)) = pending_spellcard_capture {
                            self.scores.complete_spellcard_capture(idx, score, shot_idx);
                            self.scores.recompute_unlocks();
                        }
                    }
                    for request in popup_requests {
                        self.popups.apply_request(request);
                    }
                    self.popups.update(framerate_multiplier);
                    if let Some((idx, interrupt)) = self
                        .combat
                        .as_mut()
                        .and_then(|c| c.pending_boss_marker_interrupt.take())
                    {
                        self.gui.set_boss_marker_interrupt(idx, interrupt);
                    }
                    for (idx, marker_x, damage_tint) in boss_marker_updates {
                        self.gui
                            .set_boss_marker(idx, marker_x, 472.0, damage_tint);
                    }
                    if let Some((arg, popup_type)) = self.game.pending_status_popup.take() {
                        self.gui.show_full_power_popup(arg, popup_type);
                    }
                    if let Some(score) = self
                        .combat
                        .as_mut()
                        .and_then(|c| c.pending_gui_bonus_score.take())
                    {
                        self.gui.show_bonus_popup(score);
                    }
                    if let Some(score) = self
                        .combat
                        .as_mut()
                        .and_then(|c| c.pending_gui_spellcard_bonus.take())
                    {
                        self.gui.show_spell_card_bonus(score);
                    }
                    if let Some(combat) = self.combat.as_mut() {
                        let ops = std::mem::take(&mut combat.pending_boss_health_ops);
                        for op in ops {
                            match op {
                                crate::enemy::BossHealthOp::ClearSegments => {
                                    self.gui.clear_boss_health();
                                }
                                crate::enemy::BossHealthOp::Set {
                                    idx,
                                    eased,
                                    health,
                                    color,
                                } => {
                                    self.gui.set_boss_health(idx, eased, health, color);
                                }
                            }
                        }
                    }
                    let boss_present = self
                        .combat
                        .as_ref()
                        .is_some_and(|c| c.boss_spawned);
                    let boss_hp = self
                        .combat
                        .as_ref()
                        .and_then(|c| c.active_boss())
                        .map(|b| b.hp as f32 / b.max_hp.max(1) as f32);
                    let life_count = self.current_life_count();
                    let hide_stage6_lives_bonus =
                        self.replay.is_playing() && !self.replay.has_stage5_recording();
                    if let Some(secs) = spellcard_seconds {
                        self.gui.set_spellcard_seconds_remaining(secs);
                    }
                    let msg_active = self
                        .dialogue
                        .as_ref()
                        .is_some_and(|d| d.is_active());
                    self.gui.advance(
                        &mut self.game,
                        boss_present,
                        boss_hp.unwrap_or(0.0),
                        life_count,
                        hide_stage6_lives_bonus,
                        msg_active,
                    );
                    if !msg_active && (boss_present || self.gui.boss_bar_state > 0) {
                        self.gui.check_low_spell_time_warning();
                    }
                    if let Ok(anm) = crate::spriteengine::global_anm().lock() {
                        self.gui.tick_vms(&anm);
                    }
                    self.record_live_frame(input);
                    if game_over {
                        // `Player::UpdateDeath` sets isInContinueMenu when
                        // livesRemaining <= 0; the chain freezes gameplay
                        // while AsciiManager updates ContinueMenu.
                        self.pause_game_time();
                        self.state = SupervisorState::Retry;
                        self.continue_menu.begin();
                    } else if stage_done {
                        self.advance_next_stage();
                    }
                }
            }
            SupervisorState::Ending => {
                self.ending.update(input, self.prev_input);
                if self.ending.finished {
                    self.replay.commit_active_recording(self.game.score);
                    self.enter_result_screen(false, true);
                }
            }
            SupervisorState::Paused => {
                let anm_guard = crate::spriteengine::global_anm().lock().ok();
                let allow_audio_unpause = self.game.stage != 6 || self.gui.frame_counter >= 300;
                let outcome = self.pause_menu.update_pause_menu(
                    input,
                    self.prev_input,
                    &self.game,
                    self.config.slow_mode,
                    self.replay.is_playing(),
                    allow_audio_unpause,
                    anm_guard.as_deref(),
                );
                drop(anm_guard);
                match outcome {
                    PauseMenuOutcome::Continue => {}
                    PauseMenuOutcome::Unpause => {
                        self.resume_game_time();
                        self.state = SupervisorState::InGame;
                    }
                    PauseMenuOutcome::ReturnToMenu => {
                        self.replay.stop();
                        self.enter_main_menu();
                    }
                    PauseMenuOutcome::RestartStage => {
                        let d = self.game.difficulty;
                        let s = self.game.shot_type;
                        let st = self.game.stage;
                        let p = self.game.practice;
                        self.scores.increment_play_counts(d, s, p, true);
                        if p {
                            let stage_zero = (st.max(1) - 1) as usize;
                            self.scores.increment_practice_play_count(s, stage_zero, d);
                        }
                        let restart_stage = Self::pause_restart_stage(d, st, p);
                        self.start_stage(d, s, restart_stage, p);
                    }
                }
            }
            SupervisorState::Retry => {
                let anm_guard = crate::spriteengine::global_anm().lock().ok();
                let is_replay = self.replay.is_playing();
                let life_count = self.current_life_count();
                let initial_bombs = self.initial_bombs();
                let max_retries = self.max_retries;
                let outcome = self.continue_menu.update_continue_menu(
                    input,
                    self.prev_input,
                    &mut self.game,
                    is_replay,
                    life_count,
                    initial_bombs,
                    max_retries,
                    anm_guard.as_deref(),
                );
                drop(anm_guard);
                match outcome {
                    ContinueMenuOutcome::Continue => {}
                    ContinueMenuOutcome::ContinueGame => {
                        self.scores.increment_continue_counts(
                            self.game.difficulty,
                            self.game.shot_type,
                        );
                        self.resume_game_time();
                        self.state = SupervisorState::InGame;
                    }
                    ContinueMenuOutcome::ResultFromGame => {
                        self.replay.commit_active_recording(self.game.score);
                        let practice = self.game.practice;
                        self.enter_result_screen(practice, false);
                    }
                    ContinueMenuOutcome::ReplayEnd => {
                        self.replay.stop();
                        self.enter_main_menu();
                    }
                }
            }
            SupervisorState::Result => {
                // `DrawStats` refreshes the startup timer while overall stats
                // are on screen (`ResultScreen.cpp:1740,1974`).
                self.update_startup_time();
                if self.config.slow_mode != 0
                    && self.result_screen.state
                        == crate::resultscreen::RESULT_STATE_ENTER_NAME
                {
                    self.scores
                        .spellcards
                        .clone_from(&self.run_start_spellcards);
                }
                let action = self.result_screen.update(
                    input,
                    self.prev_input,
                    &mut self.game,
                    &mut self.scores,
                    self.config.slow_mode != 0,
                );
                match action {
                    ResultScreenAction::None => {}
                    ResultScreenAction::SaveReplay { slot, name, date } => {
                        if let Some(replay_dir) = crate::assets::resolve_path("replay") {
                            self.replay.set_slowdown_from_frame_counts(
                                self.achieved_frames,
                                self.expected_frames,
                            );
                            let _ = self.replay.save_to_slot(
                                &replay_dir,
                                slot,
                                &name,
                                self.game.score,
                                &date,
                            );
                        }
                    }
                    ResultScreenAction::ExitToMainMenu => {
                        self.save_scores();
                        self.replay.stop();
                        self.enter_main_menu();
                    }
                }
            }
            SupervisorState::Exit => {}
        }

        // `ScreenEffect::OnUpdate` (calc chain priority 15, after `Gui`).
        let stage_frame = self.game.stage_frame;
        self.screen_effects.retain_mut(|effect| {
            crate::core::global::with_rng(|rng| effect.update(false, stage_frame, rng))
        });

        if let Ok(snd) = global_sound().lock() {
            snd.process_sfx_queue();
        }
        self.prev_input = input;
    }

    pub fn draw(&mut self) {
        // `Supervisor::OnUpdate` (`Supervisor.cpp:150-160`) resets the ANM
        // global color to neutral `0x80808080` with color multiplication off
        // at the start of every frame.
        if let Ok(anm) = crate::spriteengine::global_anm().lock() {
            anm.set_color(0x8080_8080);
            anm.set_offset([0.0, 0.0]);
        }
        match self.state {
            SupervisorState::MainMenu => {
                self.menu.draw(&self.scores, &self.config);
            }
            SupervisorState::Ending => {
                self.ending.draw(&self.game);
            }
            SupervisorState::Result => {
                self.result_screen.draw(&self.game, &self.scores);
            }
            SupervisorState::InGame | SupervisorState::Paused | SupervisorState::Retry => {
                let shake = self
                    .combat
                    .as_ref()
                    .map_or([0.0, 0.0], |c| c.shake_offset);
                if let Ok(anm) = crate::spriteengine::global_anm().lock() {
                    anm.set_offset(shake);
                }
                if let Some(st) = &self.stage {
                    st.draw(self.frame);
                }
                if let Ok(anm) = crate::spriteengine::global_anm().lock() {
                    // `Stage.cpp:646-675`: DrawLayer1Effects then the
                    // spellcard transition square / background VMs.
                    if crate::stage::spellcard_state()
                        <= crate::stage::SPELLCARD_STATE_STARTING
                        && let Ok(fx) = crate::effect::global_effects().lock() {
                            fx.draw_layer1(&anm);
                        }
                    crate::stage::draw_spellcard_phase(&anm);
                    // `Stage::OnDrawLowPrio` tail (`Stage.cpp:684-688`):
                    // normal frames restore neutral ANM color before
                    // player/enemy/effect draws; bomb darkening keeps it set.
                    if crate::stage::finish_stage_color() {
                        anm.set_color(0x8080_8080);
                    }
                    if let Ok(fx) = crate::effect::global_effects().lock() {
                        fx.on_draw(&anm);
                    }
                }
                if let Some(combat) = &mut self.combat {
                    combat.draw();
                }
                if self.state == SupervisorState::Retry {
                    self.player.draw_in_continue_menu(&self.game, self.frame);
                } else {
                    self.player.draw(&self.game, self.frame);
                }
                self.popups.draw(
                    self.player.x - crate::gui::PLAYFIELD_X,
                    self.player.y - crate::gui::PLAYFIELD_Y,
                );
                if let Some(dlg) = &self.dialogue {
                    dlg.draw();
                }
                if self.stage_fade_frames > 0 {
                    let alpha = ((self.stage_fade_frames as f32 / 45.0).clamp(0.0, 1.0) * 255.0) as u32;
                    draw_solid_rect(32.0, 16.0, 384.0, 448.0, alpha << 24, false);
                }

                let spellcard_active = self
                    .combat
                    .as_ref()
                    .is_some_and(|c| c.spellcard_active());
                let (b_name, b_hp, sc_name) = match self
                    .combat
                    .as_ref()
                    .and_then(|c| c.active_boss())
                {
                    Some(boss) => (
                        Some(self.boss_name),
                        Some(boss.hp as f32 / boss.max_hp.max(1) as f32),
                        boss.spellcard.as_deref().filter(|_| spellcard_active),
                    ),
                    None => (None, None, None),
                };
                let boss_present = self
                    .combat
                    .as_ref()
                    .is_some_and(|c| c.boss_spawned);
                let spellcard_stats = self.combat.as_ref().map(|combat| {
                    let shot_idx = self.game.shot_type as usize;
                    let (idx, bonus) = combat.ecl_globals.lock().map_or((0, 0), |g| {
                        (
                            g.spellcard_idx,
                            if g.spellcard_capturing {
                                g.spellcard_capture_score + g.graze_bonus_score
                            } else {
                                0
                            },
                        )
                    });
                    let stat = self.scores.spellcards.get(idx);
                    SpellcardBannerStats {
                        remaining_bonus: bonus,
                        successes: stat.map_or(0, |s| i32::from(s.num_successes_per_shot[shot_idx])),
                        attempts: stat.map_or(0, |s| i32::from(s.num_attempts_per_shot[shot_idx])),
                    }
                });
                let msg_active = self
                    .dialogue
                    .as_ref()
                    .is_some_and(|d| d.is_active());
                draw_hud(
                    &self.gui,
                    &self.game,
                    boss_present,
                    b_name,
                    b_hp,
                    sc_name,
                    Some(self.gui.spellcard_seconds_remaining),
                    self.player.x,
                    self.player.border_state,
                    self.current_life_count(),
                    self.replay.is_playing() && !self.replay.has_stage5_recording(),
                    spellcard_stats,
                    msg_active,
                );
                if self.replay.is_playing() {
                    draw_text_centered("REPLAY", 76.0, 26.0, 1.3, 0xffaa_eeff);
                }

                if self.state == SupervisorState::Paused {
                    draw_solid_rect(32.0, 16.0, 384.0, 448.0, 0xaa10_0818, false);
                    if let Ok(anm) = crate::spriteengine::global_anm().lock() {
                        self.pause_menu.draw_pause_menu(&anm);
                    }
                } else if self.state == SupervisorState::Retry {
                    draw_solid_rect(32.0, 16.0, 384.0, 448.0, 0xaa10_0818, false);
                    if let Ok(anm) = crate::spriteengine::global_anm().lock() {
                        self.continue_menu.draw_continue_menu(&anm);
                    }
                }
                if let Some(fade) = &self.demo_fade {
                    fade.draw();
                }
            }
            SupervisorState::Exit => {}
        }
        for effect in &self.screen_effects {
            effect.draw();
        }
    }
}

/// Runs the native Wayland + pure Vulkan or OpenGL/EGL 60 FPS game loop.
#[cfg(feature = "platform")]
pub fn run_game_loop() -> Result<(), String> {
    if let Some(status) = crate::platform::reexec_with_csd_fontconfig(WINDOW_TITLE) {
        return if status.success() {
            Ok(())
        } else {
            Err(format!("child process exited with {status}"))
        };
    }
    crate::platform::init(
        crate::platform::DEFAULT_WINDOW_WIDTH,
        crate::platform::DEFAULT_WINDOW_HEIGHT,
        WINDOW_TITLE,
    )?;
    let mut supervisor = Supervisor::new();
    supervisor.init();
    Supervisor::print_startup_status(&supervisor);
    // Harness-only direct start state for long-progression screens that need
    // real assets/scripts without replaying the full game beforehand. Normal
    // runs leave `TH07_VERIFY_START` unset.
    if let Ok(start) = std::env::var("TH07_VERIFY_START") {
        match start.as_str() {
            "ending" => {
                supervisor.game.finished = true;
                supervisor.ending.enter_for_shot(supervisor.game.shot_type);
                supervisor.state = SupervisorState::Ending;
            }
            "staff_roll" => {
                supervisor.game.finished = true;
                supervisor.ending.enter_for_shot(supervisor.game.shot_type);
                supervisor.ending.enter_staff_roll();
                supervisor.state = SupervisorState::Ending;
            }
            _ => {}
        }
    }

    // `TH07_TRACE_FRAMES=1` prints one line per second of game time. If the
    // loop ever stalls, the last line names the exact frame/state/subsystem
    // counts, which is the quickest way to tell a deadlock (frame stops
    // advancing) from a slow frame (frame advances, fps collapses).
    let trace = std::env::var_os("TH07_TRACE_FRAMES").is_some();
    let trace_replay = std::env::var_os("TH07_TRACE_REPLAY").is_some();
    let skip_frame_sleep = std::env::var_os("TH07_FAST_FRAMES").is_some();

    let frame_dur = Duration::from_nanos(16_666_667);
    let mut fps_timer = Instant::now();
    let mut fps_frames = 0u32;

    while supervisor.state != SupervisorState::Exit && !crate::platform::is_closing() {
        let start = Instant::now();
        let pad_mapping = controller::mapping_from_cfg(supervisor.config.controller_mapping);
        let pad_bits = controller::poll_input_bits(
            pad_mapping,
            supervisor.config.pad_axis_x,
            supervisor.config.pad_axis_y,
        );
        let input = crate::platform::raw_input_bits() | pad_bits;
        supervisor.tick(input);

        if trace_replay {
            let (enemies, bullets, lasers, items, shots) = supervisor
                .combat
                .as_ref()
                .map(|c| {
                    (
                        c.enemies.iter().filter(|e| e.active).count(),
                        c.bullets.iter().filter(|b| b.active).count(),
                        c.lasers.len(),
                        c.items.iter().filter(|i| i.active).count(),
                        supervisor.player.bullets.len(),
                    )
                })
                .unwrap_or((0, 0, 0, 0, 0));
            let boss = supervisor
                .combat
                .as_ref()
                .and_then(|c| c.active_boss())
                .map(|b| format!("{}:{}:{}:{:.1}:{:.1}", b.boss_id, b.hp, b.max_hp, b.x, b.y))
                .unwrap_or_else(|| "-".to_owned());
            let rng = crate::core::global::get_rng();
            let (combat_seed, combat_gen) = supervisor
                .combat
                .as_ref()
                .map_or((0, 0), |c| (c.rng.get_seed(), c.rng.get_generated()));
            eprintln!(
                "[trace] frame={} state={:?} stage={} sframe={} raw={:#06x} applied={:#06x} score={} lives={} bombs={} power={} graze={} items={} cherry={} cmax={} cplus={} rank={} sub={} px={:.2} py={:.2} pstate={:?} bstate={:?} invuln={} bomb_t={} deathbomb={} bombing={} enemies={} bullets={} lasers={} items_active={} shots={} rng={}:{} crng={}:{} boss={}",
                supervisor.frame,
                supervisor.state,
                supervisor.game.stage,
                supervisor.game.stage_frame,
                input,
                supervisor.prev_game_input,
                supervisor.game.score,
                supervisor.game.lives,
                supervisor.game.bombs,
                supervisor.game.power,
                supervisor.game.graze,
                supervisor.game.point_items,
                supervisor.game.cherry,
                supervisor.game.cherry_max,
                supervisor.game.cherry_plus,
                supervisor.game.rank,
                supervisor.game.subrank,
                supervisor.player.x,
                supervisor.player.y,
                supervisor.player.player_state,
                supervisor.player.border_state,
                supervisor.player.invuln_timer,
                supervisor.player.bomb_timer,
                supervisor.player.deathbomb_timer,
                supervisor.player.is_bombing,
                enemies,
                bullets,
                lasers,
                items,
                shots,
                rng.get_seed(),
                rng.get_generated(),
                combat_seed,
                combat_gen,
                boss
            );
        }

        if trace && supervisor.frame % 60 == 0 {
            let (enemies, bullets, items) = supervisor
                .combat
                .as_ref()
                .map(|c| (c.enemies.len(), c.bullets.len(), c.items.len()))
                .unwrap_or((0, 0, 0));
            eprintln!(
                "[th07] frame={} state={:?} stage={} enemies={} bullets={} items={} score={} lives={} bombs={} player=({:.1},{:.1}) replay={} fps={:.1}",
                supervisor.frame,
                supervisor.state,
                supervisor.game.stage,
                enemies,
                bullets,
                items,
                supervisor.game.score,
                supervisor.game.lives,
                supervisor.game.bombs,
                supervisor.player.x,
                supervisor.player.y,
                supervisor.replay.is_playing(),
                supervisor.fps
            );
        }

        crate::platform::begin_frame();
        crate::platform::clear(1, 0xff0d_0618);
        supervisor.draw();
        crate::platform::end_frame();

        fps_frames += 1;
        let elapsed_fps = fps_timer.elapsed();
        if elapsed_fps >= Duration::from_millis(500) {
            supervisor.fps = fps_frames as f32 / elapsed_fps.as_secs_f32();
            if !skip_frame_sleep {
                let active = matches!(
                    supervisor.state,
                    SupervisorState::InGame
                        | SupervisorState::Paused
                        | SupervisorState::Retry
                );
                supervisor.apply_fps_sample(supervisor.fps, active, true);
            }
            fps_frames = 0;
            fps_timer = Instant::now();
        }

        if !skip_frame_sleep {
            let spent = start.elapsed();
            if spent < frame_dur {
                std::thread::sleep(frame_dur - spent);
            }
        }
    }

    if let Ok(mut snd) = global_sound().lock() {
        snd.stop_bgm();
    }
    Ok(())
}

#[cfg(not(feature = "platform"))]
pub fn run_game_loop() -> Result<(), String> {
    Err("th07 was built without the `platform` feature".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boss_name_starts_at_midboss_and_switches_on_boss_msg() {
        assert_eq!(CombatWorld::stage_midboss_name(1), "Cirno");
        assert_eq!(CombatWorld::stage_midboss_name(2), "Chen");
        assert_eq!(CombatWorld::stage_midboss_name(4), "Lily White");
        assert_eq!(CombatWorld::stage_midboss_name(7), "Chen");
        assert_eq!(CombatWorld::stage_midboss_name(8), "Ran Yakumo");
        let mid = CombatWorld::stage_midboss_name(1);
        assert_eq!(mid, "Cirno");
        assert_eq!(
            Supervisor::boss_name_for_msg(1, 5, mid),
            "Cirno",
            "non-boss dialogue keeps midboss name"
        );
        assert_eq!(Supervisor::boss_name_for_msg(1, 0, mid), "Letty Whiterock");
    }

    #[test]
    fn slow_mode_lag_cadence_matches_game_manager_cpp() {
        assert!(Supervisor::slow_mode_lag(320, 3));
        assert!(!Supervisor::slow_mode_lag(320, 4));
        assert!(Supervisor::slow_mode_lag(224, 4));
        assert!(!Supervisor::slow_mode_lag(224, 5));
        assert!(Supervisor::slow_mode_lag(128, 5));
        assert!(!Supervisor::slow_mode_lag(128, 6));
        assert!(!Supervisor::slow_mode_lag(127, 5));
    }

    #[test]
    fn pause_restart_stage_matches_supervisor_cpp() {
        assert_eq!(
            Supervisor::pause_restart_stage(Difficulty::Normal, 4, false),
            1
        );
        assert_eq!(
            Supervisor::pause_restart_stage(Difficulty::Hard, 6, false),
            1
        );
        assert_eq!(
            Supervisor::pause_restart_stage(Difficulty::Normal, 4, true),
            4
        );
        assert_eq!(
            Supervisor::pause_restart_stage(Difficulty::Extra, 7, false),
            7
        );
        assert_eq!(
            Supervisor::pause_restart_stage(Difficulty::Phantasm, 8, false),
            8
        );
    }

    #[test]
    fn demo_frame_limits_match_game_manager_cpp() {
        assert_eq!(Supervisor::demo_frame_limits(0), (8100, 8220));
        assert_eq!(Supervisor::demo_frame_limits(1), (7020, 7140));
        assert_eq!(Supervisor::demo_frame_limits(2), (4620, 4740));
    }

    #[test]
    fn clock_drift_streak_and_cycle_accounting_matches_app_cpp() {
        let mut sup = Supervisor::new();
        assert_eq!(sup.state_flags & APP_STATE_FLAG_NO_SCORE, 0);
        // Pending clear: no measurement is taken.
        sup.check_clock_drift(1.0, 10.0);
        assert_eq!(sup.fast_clock_streak, 0);
        // Short measurement (< 1s counter time) leaves the pending bit set.
        sup.clock_measurement_pending = 1;
        sup.check_clock_drift(0.5, 10.0);
        assert_eq!(sup.clock_measurement_pending, 1);
        assert_eq!(sup.fast_clock_streak, 0);
        // Ratio > 2.5 increments streak, max, and cycle count; clears pending.
        sup.check_clock_drift(2.0, 6.0);
        assert_eq!(sup.clock_measurement_pending, 0);
        assert_eq!(sup.fast_clock_streak, 1);
        assert_eq!(sup.max_fast_clock_streak, 1);
        assert_eq!(sup.fast_clock_cycle_count, 1);
        // Ratio <= 2.5 decrements a non-zero streak.
        sup.clock_measurement_pending = 1;
        sup.check_clock_drift(2.0, 4.0);
        assert_eq!(sup.fast_clock_streak, 0);
        assert_eq!(sup.max_fast_clock_streak, 1);
    }

    #[test]
    fn clock_drift_sets_no_score_flag_at_thresholds() {
        let mut sup = Supervisor::new();
        sup.fast_clock_streak = 39;
        sup.max_fast_clock_streak = 39;
        sup.clock_measurement_pending = 1;
        sup.check_clock_drift(1.0, 3.0);
        assert_eq!(sup.max_fast_clock_streak, 40);
        assert_ne!(sup.state_flags & APP_STATE_FLAG_NO_SCORE, 0);

        // At 10 consecutive fast measurements a cycle is counted; 16 cycles
        // raises the same no-score flag.
        let mut sup = Supervisor::new();
        sup.fast_clock_streak = 9;
        sup.fast_clock_cycle_count = 9;
        sup.fast_clock_cycles = 15;
        sup.clock_measurement_pending = 1;
        sup.check_clock_drift(1.0, 3.0);
        assert_eq!(sup.fast_clock_cycles, 16);
        assert_eq!(sup.fast_clock_cycle_count, 0);
        assert_ne!(sup.state_flags & APP_STATE_FLAG_NO_SCORE, 0);

        // `ResetClockDriftCounters` clears the counters (title menu entry).
        sup.reset_clock_drift_counters();
        assert_eq!(sup.fast_clock_streak, 0);
        assert_eq!(sup.max_fast_clock_streak, 0);
        assert_eq!(sup.fast_clock_cycle_count, 0);
        assert_eq!(sup.fast_clock_cycles, 0);
        assert_eq!(sup.clock_measurement_pending, 0);
    }

    #[test]
    fn fps_measurement_weights_and_rounding_match_draw_fps_cpp() {
        let mut sup = Supervisor::new();
        sup.apply_fps_sample(59.6, true, true);
        assert_eq!(sup.rounded_fps, 60);
        assert_eq!(sup.expected_frames, 60.0);
        assert_eq!(sup.achieved_frames, 60.0);

        sup.apply_fps_sample(45.0, true, true); // > 42 (0.7*60): 0.8 weight
        assert_eq!(sup.rounded_fps, 45);
        assert_eq!(sup.expected_frames, 120.0);
        assert!((sup.achieved_frames - (60.0 + 48.0)).abs() < 1e-4);

        sup.apply_fps_sample(35.0, true, true); // > 30 (0.5*60): 0.6 weight
        assert!((sup.achieved_frames - (60.0 + 48.0 + 36.0)).abs() < 1e-4);

        sup.apply_fps_sample(20.0, true, true); // <= 30: 0.5 weight
        assert!((sup.achieved_frames - (60.0 + 48.0 + 36.0 + 30.0)).abs() < 1e-4);

        let before = (sup.achieved_frames, sup.expected_frames, sup.rounded_fps);
        sup.apply_fps_sample(10.0, false, true);
        assert_eq!(before, (sup.achieved_frames, sup.expected_frames, sup.rounded_fps));
    }

    #[test]
    fn window_title_follows_touhou_title_convention() {
        let title = WINDOW_TITLE;
        assert_eq!(title, "東方妖々夢　～ Perfect Cherry Blossom.");
        let chars: Vec<char> = title.chars().collect();
        assert_eq!(chars[5], '\u{3000}');
        assert_eq!(chars[6], '\u{ff5e}');
        assert_eq!(chars[7], ' ');
        assert!(title.ends_with('.'));
        assert!(!title.contains('\u{301c}'));
        assert!(!title.contains(" ~ "));
    }

    #[test]
    fn supervisor_start_stage_uses_config_and_mode_life_counts() {
        let mut sup = Supervisor::new();
        sup.config.life_count = 4;
        sup.start_stage(Difficulty::Normal, ShotType::ReimuA, 1, false);
        assert_eq!(sup.game.lives, 4);
        sup.start_stage(Difficulty::Normal, ShotType::ReimuA, 1, true);
        assert_eq!(sup.game.lives, 8);
        sup.start_stage(Difficulty::Extra, ShotType::ReimuA, 7, false);
        assert_eq!(sup.game.lives, 2);
    }

    #[test]
    fn supervisor_start_stage_seeds_shared_global_rng_from_stage_seed() {
        let mut sup = Supervisor::new();
        sup.start_stage(Difficulty::Normal, ShotType::ReimuA, 1, false);
        let combat_seed = sup.combat.as_ref().expect("combat").rng.get_seed();
        let global_seed = crate::core::global::with_rng(|rng| rng.get_seed());
        assert_eq!(global_seed, combat_seed);
    }

    #[test]
    fn supervisor_title_menu_skips_locked_extra_start_until_cleared() {
        let mut sup = Supervisor::new();
        sup.menu.enter();
        sup.menu.cursor = 0;
        sup.tick(button::TH_BUTTON_DOWN);
        assert_eq!(sup.menu.cursor, 2, "Extra Start is skipped while locked");
        sup.scores.clear_data[0].difficulty_cleared_with_retries[1] = 99;
        sup.scores.recompute_unlocks();
        sup.menu.cursor = 0;
        sup.prev_input = 0;
        sup.tick(button::TH_BUTTON_DOWN);
        assert_eq!(sup.menu.cursor, 1, "Extra Start unlocks after a clear");
    }

    #[test]
    fn supervisor_title_result_menu_opens_full_result_screen() {
        let mut sup = Supervisor::new();
        sup.menu.enter();
        sup.menu.cursor = 4;
        sup.tick(button::TH_BUTTON_SHOOT);
        assert_eq!(sup.state, SupervisorState::Result);
        assert_eq!(
            sup.result_screen.state,
            crate::resultscreen::RESULT_STATE_INIT
        );
    }

    #[test]
    fn supervisor_retry_continue_resumes_game_and_practice_goes_to_result() {
        let mut sup = Supervisor::new();
        sup.config.life_count = 3;
        sup.game = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        sup.player = Player::new(ShotType::ReimuA);
        sup.state = SupervisorState::Retry;
        sup.continue_menu.begin();
        sup.tick(0);
        assert_eq!(sup.continue_menu.cur_state, 2);
        for _ in 0..29 {
            sup.tick(0);
        }
        sup.tick(button::TH_BUTTON_UP);
        assert_eq!(sup.continue_menu.cur_state, 1);
        sup.tick(0);
        sup.tick(button::TH_BUTTON_SHOOT);
        assert_eq!(sup.continue_menu.cur_state, 3);
        for _ in 0..30 {
            sup.tick(0);
        }
        assert_eq!(sup.state, SupervisorState::InGame);
        assert_eq!(sup.game.num_retries, 1);
        assert_eq!(sup.game.lives, 3);
        assert_eq!(sup.game.score, 10);
        assert_eq!(sup.game.power, 0);

        let mut practice = Supervisor::new();
        practice.game = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, true);
        practice.state = SupervisorState::Retry;
        practice.continue_menu.begin();
        practice.tick(0);
        assert_eq!(practice.state, SupervisorState::Result);
        assert_eq!(
            practice.result_screen.state,
            crate::resultscreen::RESULT_STATE_REPLAY_SAVE_PROMPT
        );
        assert_eq!(practice.game.num_retries, 0);
    }

    #[test]
    fn supervisor_advances_stage_when_dialogue_reaches_next_level() {
        use crate::gui::msg_parser::{MsgFile, MsgInstr};

        let mut sup = Supervisor::new();
        sup.state = SupervisorState::InGame;
        sup.game = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        sup.player = Player::new(ShotType::ReimuA);
        sup.stage = Some(Stage::load(1));
        sup.combat = Some(CombatWorld::new(1));
        let mut dlg = DialogueVm::load(1, ShotType::ReimuA);
        dlg.msg_file = Some(MsgFile {
            scripts: vec![vec![MsgInstr {
                time: 0,
                opcode: 11, // MSG_NEXT_LEVEL
                args: vec![],
            }]],
        });
        dlg.start(0);
        sup.dialogue = Some(dlg);
        sup.game.subrank = 77;
        sup.game.score = 12_340;
        sup.game.gui_score = 1;
        sup.game.gui_score_difference = 99;
        sup.player.x = 50.0;
        sup.player.y = 60.0;
        sup.player.bomb_timer = 5;
        sup.player.move_dir = 1;
        sup.player.focused = true;

        sup.tick(0);
        assert_eq!(sup.state, SupervisorState::InGame);
        assert_eq!(sup.game.stage, 2);
        assert_eq!(sup.game.subrank, 0);
        assert_eq!(sup.game.gui_score, 1_234);
        assert_eq!(sup.game.gui_score_difference, 0);
        assert_eq!(sup.player.x, 224.0);
        assert_eq!(sup.player.y, 400.0);
        assert_eq!(sup.player.bomb_timer, 0);
        assert_eq!(sup.player.move_dir, 0);
        assert!(!sup.player.focused);
    }

    #[test]
    fn msg_fade_in_effect_registers_fullscreen_white_fade() {
        use crate::gui::msg_parser::{MsgFile, MsgInstr};

        let mut sup = Supervisor::new();
        sup.state = SupervisorState::InGame;
        sup.game = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        sup.player = Player::new(ShotType::ReimuA);
        sup.stage = Some(Stage::load(1));
        sup.combat = Some(CombatWorld::new(1));
        let mut dlg = DialogueVm::load(1, ShotType::ReimuA);
        dlg.msg_file = Some(MsgFile {
            scripts: vec![vec![MsgInstr {
                time: 0,
                opcode: 14, // MSG_FADE_IN_EFFECT
                args: vec![],
            }]],
        });
        dlg.start(0);
        sup.dialogue = Some(dlg);
        sup.tick(0);
        assert_eq!(sup.screen_effects.len(), 1);
        let fade = &sup.screen_effects[0];
        assert_eq!(fade.kind, ScreenEffectType::FadeOutFullscreen);
        assert_eq!(fade.duration, 0x192);
        assert_eq!(fade.arg1, 0x00ff_ffff);
        assert!(!sup.dialogue.as_ref().expect("dlg").fade_in_fullscreen);
    }

    #[test]
    fn supervisor_stage_results_disables_point_extends_on_stage_six() {
        use crate::gui::msg_parser::{MsgFile, MsgInstr};

        let mut sup = Supervisor::new();
        sup.state = SupervisorState::InGame;
        sup.game = GameState::new(Difficulty::Normal, ShotType::ReimuA, 6, false);
        sup.player = Player::new(ShotType::ReimuA);
        sup.stage = Some(Stage::load(6));
        sup.combat = Some(CombatWorld::new(6));
        let mut dlg = DialogueVm::load(6, ShotType::ReimuA);
        dlg.msg_file = Some(MsgFile {
            scripts: vec![vec![MsgInstr {
                time: 0,
                opcode: 9, // MSG_STAGERESULTS
                args: vec![],
            }]],
        });
        dlg.start(0);
        sup.dialogue = Some(dlg);

        sup.tick(0);
        assert_eq!(sup.game.extends_from_points, -1);
        assert_eq!(sup.gui.clear_cherry_max, 200_000);
        assert_eq!(sup.gui.finished_stage, 2);
    }

    #[test]
    fn active_dialogue_breaks_border_naturally_and_recollects_items() {
        use crate::gamemanager::{Item, ItemKind, ItemState};
        use crate::player::BorderState;
        use crate::gui::msg_parser::{MsgFile, MsgInstr};

        let mut sup = Supervisor::new();
        sup.state = SupervisorState::InGame;
        sup.game = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        sup.game.cherry = 10_000;
        sup.game.border_timer = 540;
        sup.player = Player::new(ShotType::ReimuA);
        sup.player.player_state = crate::player::PlayerState::Border;
        sup.player.border_state = BorderState::Active;
        sup.player.border_timer = 540;
        sup.player.invuln_timer = 540;
        sup.stage = Some(Stage::load(1));
        let mut combat = CombatWorld::new(1);
        combat
            .items
            .push(Item::new(ItemKind::Point, 100.0, 100.0));
        sup.combat = Some(combat);
        let mut dlg = DialogueVm::load(1, ShotType::ReimuA);
        dlg.msg_file = Some(MsgFile {
            scripts: vec![vec![
                MsgInstr {
                    time: 0,
                    opcode: 3, // MSG_DIALOGUE with empty text
                    args: vec![0, 0, 0, 0, 0],
                },
                MsgInstr {
                    time: 0,
                    opcode: 4, // MSG_PAUSE keeps the dialogue active
                    args: 100i32.to_le_bytes().to_vec(),
                },
            ]],
        });
        dlg.start(0);
        sup.dialogue = Some(dlg);

        sup.tick(0);
        assert_eq!(sup.player.border_state, BorderState::None);
        assert_eq!(sup.game.border_timer, 0);
        assert_eq!(sup.game.cherry_max, 210_000);
        assert_eq!(sup.game.cherry, 20_000);
        assert_eq!(sup.game.score, 200_000);
        assert_eq!(
            sup.combat.as_ref().expect("combat").items[0].state,
            ItemState::AutoCollect
        );
        assert_eq!(
            sup.game.total_play_time, 0,
            "totalPlayTime pauses while dialogue is active"
        );
    }

    #[test]
    fn supervisor_records_and_replays_player_movement_deterministically() {
        let mut sup = Supervisor::new();
        sup.start_stage(Difficulty::Normal, ShotType::ReimuA, 1, false);
        assert!(sup.replay.is_recording());

        // Move right for 10 frames, then up-left with focus for 10 frames.
        for _ in 0..10 {
            sup.tick(button::TH_BUTTON_RIGHT);
        }
        for _ in 0..10 {
            sup.tick(button::TH_BUTTON_UP | button::TH_BUTTON_LEFT | button::TH_BUTTON_FOCUS);
        }
        let recorded_x = sup.player.x;
        let recorded_y = sup.player.y;

        let bytes = sup
            .replay
            .export_recorded_bytes(sup.game.score)
            .expect("recorded T7RP bytes");

        let mut replay_sup = Supervisor::new();
        replay_sup
            .start_replay_bytes(&bytes)
            .expect("load recorded replay");
        assert!(replay_sup.replay.is_playing());

        // Feed zero live inputs: playback must drive the player to the exact same position.
        for _ in 0..20 {
            replay_sup.tick(0);
        }
        assert!(
            (replay_sup.player.x - recorded_x).abs() < 1e-4
                && (replay_sup.player.y - recorded_y).abs() < 1e-4,
            "replay position ({}, {}) must match recorded ({}, {})",
            replay_sup.player.x,
            replay_sup.player.y,
            recorded_x,
            recorded_y
        );

        // Drain the last delayed hardware frame plus the two empty stage-end /
        // save markers, then the exhausted stream returns to MainMenu.
        for _ in 0..4 {
            replay_sup.tick(0);
        }
        assert_eq!(replay_sup.state, SupervisorState::MainMenu);
        assert!(!replay_sup.replay.is_playing());
    }

    #[cfg(feature = "platform")]
    #[test]
    fn startup_failure_log_helpers_format_environment_bounds_and_truncate_utf8() {
        use std::ffi::OsStr;

        assert_eq!(format_env_value(None), "<unset>");
        assert_eq!(format_env_value(Some(OsStr::new(""))), "<empty>");
        assert_eq!(
            format_env_value(Some(OsStr::new("/run/user/1000"))),
            "/run/user/1000"
        );

        let ascii = "x".repeat(STARTUP_FAILURE_LOG_LIMIT + 100);
        let truncated = truncate_startup_log(&ascii);
        assert!(truncated.len() <= STARTUP_FAILURE_LOG_LIMIT);
        assert!(truncated.ends_with("... (truncated)"));

        // Multi-byte UTF-8 must never be split at the 8192-byte boundary.
        let utf8 = format!("{}tail", "é".repeat(STARTUP_FAILURE_LOG_LIMIT));
        let truncated = truncate_startup_log(&utf8);
        assert!(truncated.len() <= STARTUP_FAILURE_LOG_LIMIT);
        assert!(truncated.ends_with("... (truncated)"));
        assert!(truncated.is_char_boundary(truncated.len()));
    }

    #[cfg(feature = "platform")]
    #[test]
    fn startup_music_mode_labels_match_config_modes() {
        assert_eq!(Supervisor::music_mode_label(0), "OFF");
        assert_eq!(Supervisor::music_mode_label(1), "WAV");
        assert_eq!(Supervisor::music_mode_label(2), "MIDI");
        assert_eq!(Supervisor::music_mode_label(99), "UNKNOWN");
    }
}
