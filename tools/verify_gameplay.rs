//! End-to-end live Wayland + Vulkan/GL verifier for `th07`.
//!
//! Launches the compiled `th07` binary against real Touhou 07 assets, drives
//! scripted inputs from the Title Screen into Stage 1 gameplay, dumps PNG
//! frames via `TH07_DUMP_FRAME`, and verifies rich non-blank rendering.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

const CASE_TITLE_VULKAN: &str = "title_vulkan";
const CASE_MENU_OPEN: &str = "menu_open";
const CASE_STAGE1_VULKAN: &str = "stage1_vulkan";
const CASE_GL_ZINK_FALLBACK: &str = "gl_zink_fallback";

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

fn run_capture(
    bin: &Path,
    assets_dir: &Path,
    out_png: &Path,
    dump_frame: u32,
    exit_frame: u32,
    script: &str,
    backend: Option<&str>,
) -> Result<(u32, u32, usize), String> {
    let _ = std::fs::remove_file(out_png);
    let mut cmd = Command::new(bin);
    cmd.arg("--assets")
        .arg(assets_dir)
        .env("TH07_NO_AUDIO", "1")
        .env("TH07_DUMP_FRAME", out_png)
        .env("TH07_DUMP_AT_FRAME", dump_frame.to_string())
        .env("TH07_EXIT_AFTER_FRAMES", exit_frame.to_string());
    if !script.is_empty() {
        cmd.env("TH07_SCRIPT_KEYS", script);
    }
    if let Some(b) = backend {
        cmd.env("TH07_BACKEND", b);
    }
    let status = cmd
        .status()
        .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
    if !status.success() {
        return Err(format!("th07 exited with {status}"));
    }
    inspect_png(out_png)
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
    let stage1_png = tmp.join("th07_verify_stage1.png");
    let gl_png = tmp.join("th07_verify_gl.png");

    println!("[1/4] {CASE_TITLE_VULKAN}: Capturing Title Screen (Vulkan)...");
    let (tw, th, t_colors) = run_capture(&bin, &assets_dir, &title_png, 25, 35, "", None)
        .expect("title screen capture failed");
    println!("  OK: {tw}x{th}, {t_colors} quantized colors ({})", title_png.display());
    assert!(t_colors > 40, "title screen looks blank ({t_colors} colors)");

    println!("[2/4] {CASE_MENU_OPEN}: Capturing Difficulty Select menu after scripted confirm...");
    let (mw, mh, m_colors) =
        run_capture(&bin, &assets_dir, &menu_png, 45, 55, "20-23:z", None)
            .expect("menu open capture failed");
    println!("  OK: {mw}x{mh}, {m_colors} quantized colors ({})", menu_png.display());
    assert!(m_colors > 40, "menu screen looks blank ({m_colors} colors)");

    println!("[3/4] {CASE_STAGE1_VULKAN}: Capturing Stage 1 Gameplay (3D STD + ECL + ANM sprites)...");
    let script = "20-23:z,40-43:z,60-63:z,90-240:z,150-240:shift";
    let (sw, sh, s_colors) =
        run_capture(&bin, &assets_dir, &stage1_png, 220, 235, script, None)
            .expect("stage 1 capture failed");
    println!("  OK: {sw}x{sh}, {s_colors} quantized colors ({})", stage1_png.display());
    assert!(s_colors > 40, "stage 1 frame looks blank ({s_colors} colors)");

    println!("[4/4] {CASE_GL_ZINK_FALLBACK}: Capturing Title Screen via OpenGL / Mesa Zink fallback...");
    let (gw, gh, g_colors) =
        run_capture(&bin, &assets_dir, &gl_png, 25, 35, "", Some("gl"))
            .expect("OpenGL fallback capture failed");
    println!("  OK: {gw}x{gh}, {g_colors} quantized colors ({})", gl_png.display());
    assert!(g_colors > 40, "GL fallback frame looks blank ({g_colors} colors)");

    println!("All live Wayland gameplay verifications passed!");
}
