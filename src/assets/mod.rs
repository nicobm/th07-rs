//! Asset discovery and lookup for Touhou 07 (`東方妖々夢 ～ Perfect Cherry Blossom`).
//!
//! Resolves `Th07.dat` (PBG4), `Thbgm.dat`, `Th07.cfg`, `score.dat`, and
//! `replay/` from:
//! 1. `--assets <DIR>`
//! 2. `TH07_ASSETS_DIR`
//! 3. `$XDG_DATA_HOME/th07-rs` (or `~/.local/share/th07-rs`)
//! 4. Current working directory (`.`)

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::pbg4::Pbg4Archive;

/// Canonical asset files for Touhou 07 v1.00b.
pub const REQUIRED_DATA_ARCHIVE: &str = "Th07.dat";
pub const REQUIRED_BGM_ARCHIVE: &str = "Thbgm.dat";
pub const OPTIONAL_REFERENCE_EXE: &str = "Th07.exe";

/// Official v1.00b Japanese SHA-256 checksums.
pub const SHA256_TH07_DAT: &str =
    "5fe8d772191505bf208f966da8070ee0a9e0d0ee8567a8827ef3a362bcb0c287";
pub const SHA256_THBGM_DAT: &str =
    "e4ac97b24ffa46d0bf769e6d202b697625d7318bd8e2590ad7a8bf569d8759c5";
pub const SHA256_TH07_EXE: &str =
    "35467eaf8dc7fc85f024f16fb2037255f151cefda33cf4867bc9122aaa2e80ca";

#[derive(Clone, Debug)]
pub struct AssetIndex {
    pub root: PathBuf,
    pub th07_dat: Option<PathBuf>,
    pub thbgm_dat: Option<PathBuf>,
    pub th07_exe: Option<PathBuf>,
    loose_files: HashMap<String, PathBuf>,
}

impl AssetIndex {
    /// Scans `root` (and up to 2 nested subdirectories, e.g. `yym/`) for TH07 assets.
    #[must_use]
    pub fn scan<P: AsRef<Path>>(root: P) -> Self {
        let root = root.as_ref().to_path_buf();
        let mut index = Self {
            root: root.clone(),
            th07_dat: None,
            thbgm_dat: None,
            th07_exe: None,
            loose_files: HashMap::new(),
        };
        index.scan_dir(&root, 0);
        index
    }

    fn scan_dir(&mut self, dir: &Path, depth: usize) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut subdirs = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < 2 {
                    subdirs.push(path);
                }
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            // Prioritize clean Japanese `th07.dat` over fan-patched `th07e.dat`.
            if lower == "th07.dat" {
                self.th07_dat = Some(path.clone());
            } else if lower == "th07e.dat" && self.th07_dat.is_none() {
                self.th07_dat = Some(path.clone());
            } else if lower == "thbgm.dat" {
                self.thbgm_dat = Some(path.clone());
            } else if lower == "th07.exe" {
                self.th07_exe = Some(path.clone());
            }
            self.loose_files.entry(lower).or_insert(path);
        }
        for sub in subdirs {
            self.scan_dir(&sub, depth + 1);
        }
    }

    #[must_use]
    pub fn has_required_archives(&self) -> bool {
        self.th07_dat.is_some()
    }

    /// Resolves a loose file path (e.g. `Th07.cfg`, `score.dat`, `replay/...`).
    #[must_use]
    pub fn loose_path(&self, name: &str) -> PathBuf {
        let clean = name.trim_start_matches("./").trim_start_matches('/');
        if let Some(found) = self.loose_files.get(&clean.to_ascii_lowercase()) {
            return found.clone();
        }
        if let Some(dat) = &self.th07_dat {
            if let Some(parent) = dat.parent() {
                return parent.join(clean);
            }
        }
        self.root.join(clean)
    }

    /// Reads an asset from `Th07.dat` or loose file on disk.
    #[must_use]
    pub fn open(&self, path: &str) -> Option<Vec<u8>> {
        read_game_file(path).ok()
    }
}

/// Executes `f` with the global `AssetIndex`, if initialized.
pub fn with_assets<R>(f: impl FnOnce(&AssetIndex) -> R) -> Option<R> {
    global_assets()
        .lock()
        .ok()
        .and_then(|g| g.index.as_ref().map(f))
}

/// Resolves a loose file path if assets are initialized.
#[must_use]
pub fn resolve_path(path: &str) -> Option<PathBuf> {
    with_assets(|idx| idx.loose_path(path))
}

/// Returns `$XDG_DATA_HOME/th07-rs` or `~/.local/share/th07-rs`.
#[must_use]
pub fn default_data_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("th07-rs");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".local/share/th07-rs");
    }
    PathBuf::from(".")
}

/// Discovers the best TH07 assets directory using the standard priority order.
#[must_use]
pub fn discover_assets(cli_override: Option<&Path>) -> Option<AssetIndex> {
    if let Some(dir) = cli_override {
        let idx = AssetIndex::scan(dir);
        if idx.has_required_archives() {
            return Some(idx);
        }
    }
    if let Ok(env_dir) = std::env::var("TH07_ASSETS_DIR") {
        if !env_dir.is_empty() {
            let idx = AssetIndex::scan(&env_dir);
            if idx.has_required_archives() {
                return Some(idx);
            }
        }
    }
    let xdg = default_data_dir();
    let idx = AssetIndex::scan(&xdg);
    if idx.has_required_archives() {
        return Some(idx);
    }
    let cwd = AssetIndex::scan(".");
    if cwd.has_required_archives() {
        return Some(cwd);
    }
    None
}

struct GlobalAssets {
    index: Option<AssetIndex>,
    archive: Option<Pbg4Archive>,
}

fn global_assets() -> &'static Mutex<GlobalAssets> {
    static ASSETS: OnceLock<Mutex<GlobalAssets>> = OnceLock::new();
    ASSETS.get_or_init(|| {
        Mutex::new(GlobalAssets {
            index: None,
            archive: None,
        })
    })
}

/// Initializes the global asset index and opens `Th07.dat`.
pub fn init_assets(index: AssetIndex) -> Result<(), String> {
    let archive = match &index.th07_dat {
        Some(path) => Some(Pbg4Archive::open(path)?),
        None => None,
    };
    let mut guard = global_assets()
        .lock()
        .map_err(|_| "assets mutex poisoned".to_owned())?;
    guard.index = Some(index);
    guard.archive = archive;
    Ok(())
}

/// Reads a file from `Th07.dat` (or falls back to loose file on disk).
pub fn read_game_file(path: &str) -> Result<Vec<u8>, String> {
    let clean = path.trim_start_matches("./").trim_start_matches('/');
    let guard = global_assets()
        .lock()
        .map_err(|_| "assets mutex poisoned".to_owned())?;

    if let Some(arc) = &guard.archive {
        if let Ok(data) = arc.read_entry(clean) {
            return Ok(data);
        }
        // Try basename fallback if a path like `data/foo.anm` was requested
        if let Some(base) = Path::new(clean).file_name().and_then(|s| s.to_str()) {
            if let Ok(data) = arc.read_entry(base) {
                return Ok(data);
            }
        }
    }

    if let Some(idx) = &guard.index {
        let loose = idx.loose_path(clean);
        if loose.exists() {
            return std::fs::read(&loose).map_err(|e| format!("{}: {e}", loose.display()));
        }
    }

    Err(format!("TH07 asset not found: {path}"))
}

/// Returns the path to `Thbgm.dat` if discovered.
#[must_use]
pub fn bgm_archive_path() -> Option<PathBuf> {
    global_assets()
        .lock()
        .ok()
        .and_then(|g| g.index.as_ref().and_then(|i| i.thbgm_dat.clone()))
}

/// Returns the active asset root directory.
#[must_use]
pub fn asset_root() -> PathBuf {
    global_assets()
        .lock()
        .ok()
        .and_then(|g| g.index.as_ref().map(|i| i.root.clone()))
        .unwrap_or_else(|| PathBuf::from("."))
}
