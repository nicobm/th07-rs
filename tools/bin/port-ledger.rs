//! Translation ledger: computes C++ -> Rust coverage and verification metrics
//! from the bundled C++ function snapshot and the Rust module ledger.
//!
//! The primary TH07 reference repository (`Cirno-Labs/th07`, pinned commit
//! `a67fa3569ed179490c3385fe02b05deedaf83d7a`) publishes its function
//! inventory in `config/symbols.csv` (`address,size,name,symbol`). Game-code
//! entries with a non-empty size below the first library entry at
//! `0x00461a90` are grouped into modules by owner class/source unit and summed
//! using their exact recorded code sizes.
//! See `docs/TRANSLATION_LEDGER.md` for the full methodology and limitations.
//!
//! Usage:
//!   port-ledger                  print the ledger summary
//!   port-ledger --write          regenerate README.md and docs/TRANSLATION_LEDGER.md
//!   port-ledger --check          verify those generated sections are up to date
//!   port-ledger --reference DIR  validate the snapshot against a th07 C++ checkout

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const README_START: &str = "<!-- PORT-LEDGER:START -->";
const README_END: &str = "<!-- PORT-LEDGER:END -->";
const DOC_START: &str = "<!-- TRANSLATION-LEDGER:START -->";
const DOC_END: &str = "<!-- TRANSLATION-LEDGER:END -->";

/// First imported/library entry in `Cirno-Labs/th07/config/symbols.csv`
/// (`DirectInput8Create` at `0x00461a90`). Game functions have a non-empty size
/// and an address below this threshold.
const FIRST_LIBRARY_ADDRESS: u64 = 0x0046_1a90;

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Stat {
    functions: u64,
    bytes: u64,
}

impl Stat {
    fn add(&mut self, other: Stat) {
        self.functions += other.functions;
        self.bytes += other.bytes;
    }
}

#[derive(Clone, Debug)]
struct LedgerRow {
    cxx_module: String,
    rust_targets: Vec<String>,
    status: String,
    notes: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Print,
    Write,
    Check,
}

fn parse_csv(input: &str) -> Result<Vec<Vec<String>>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        match ch {
            '"' => in_quotes = true,
            ',' => {
                row.push(std::mem::take(&mut field));
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                if !row.iter().all(String::is_empty) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            '\n' => {
                row.push(std::mem::take(&mut field));
                if !row.iter().all(String::is_empty) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            _ => field.push(ch),
        }
    }
    if in_quotes {
        return Err("unterminated quoted CSV field".to_owned());
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        if !row.iter().all(String::is_empty) {
            rows.push(row);
        }
    }
    Ok(rows)
}

fn parse_u64(text: &str) -> Result<u64> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).map_err(|e| format!("invalid number {text}: {e}"))
    } else {
        text.parse::<u64>()
            .map_err(|e| format!("invalid number {text}: {e}"))
    }
}

fn parse_address(text: &str) -> Result<u64> {
    let text = text.trim();
    let hex = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    u64::from_str_radix(hex, 16).map_err(|e| format!("invalid address {text}: {e}"))
}

fn parse_snapshot(path: &Path) -> Result<BTreeMap<String, Stat>> {
    let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let rows = parse_csv(&raw)?;
    let Some(header) = rows.first() else {
        return Err(format!("{} is empty", path.display()));
    };
    let module_col = header
        .iter()
        .position(|h| h == "module")
        .ok_or_else(|| "missing module column".to_owned())?;
    let funcs_col = header
        .iter()
        .position(|h| h == "functions")
        .ok_or_else(|| "missing functions column".to_owned())?;
    let bytes_col = header
        .iter()
        .position(|h| h == "bytes")
        .ok_or_else(|| "missing bytes column".to_owned())?;
    let mut out = BTreeMap::new();
    for (index, row) in rows.iter().enumerate().skip(1) {
        let module = row
            .get(module_col)
            .ok_or_else(|| format!("row {} missing module", index + 1))?
            .clone();
        let functions = parse_u64(
            row.get(funcs_col)
                .ok_or_else(|| format!("row {} missing functions", index + 1))?,
        )?;
        let bytes = parse_u64(
            row.get(bytes_col)
                .ok_or_else(|| format!("row {} missing bytes", index + 1))?,
        )?;
        if out.insert(module.clone(), Stat { functions, bytes }).is_some() {
            return Err(format!("duplicate snapshot module {module}"));
        }
    }
    Ok(out)
}

fn parse_ledger(path: &Path) -> Result<Vec<LedgerRow>> {
    let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut lines = raw.lines();
    let header = lines.next().ok_or_else(|| "ledger is empty".to_owned())?;
    if header != "cxx_module\trust_targets\tstatus\tnotes" {
        return Err(format!("unexpected ledger header: {header}"));
    }
    let mut rows = Vec::new();
    for (index, line) in lines.enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != 4 {
            return Err(format!(
                "ledger line {}: expected 4 tab-separated fields",
                index + 2
            ));
        }
        let rust_targets = if fields[1] == "-" {
            Vec::new()
        } else {
            fields[1].split(';').map(str::to_owned).collect()
        };
        rows.push(LedgerRow {
            cxx_module: fields[0].to_owned(),
            rust_targets,
            status: fields[2].to_owned(),
            notes: fields[3].to_owned(),
        });
    }
    Ok(rows)
}

fn validate_snapshot(snapshot: &BTreeMap<String, Stat>, ledger: &[LedgerRow]) -> Result<()> {
    let mut seen = BTreeMap::<String, ()>::new();
    for row in ledger {
        if seen.insert(row.cxx_module.clone(), ()).is_some() {
            return Err(format!("duplicate ledger row for {}", row.cxx_module));
        }
        if !matches!(
            row.status.as_str(),
            "verified" | "ported" | "partial" | "excluded"
        ) {
            return Err(format!("{}: unknown status {}", row.cxx_module, row.status));
        }
        if !snapshot.contains_key(&row.cxx_module) {
            return Err(format!(
                "ledger row {} is not in the C++ snapshot",
                row.cxx_module
            ));
        }
        if row.status == "excluded" {
            if !row.rust_targets.is_empty() {
                return Err(format!(
                    "{} is excluded but has Rust targets",
                    row.cxx_module
                ));
            }
        } else if row.rust_targets.is_empty() {
            return Err(format!("{} has no Rust targets", row.cxx_module));
        }
    }
    for module in snapshot.keys() {
        if !seen.contains_key(module) {
            return Err(format!("C++ module {module} is missing from the ledger"));
        }
    }
    Ok(())
}

fn validate_targets(root: &Path, ledger: &[LedgerRow]) -> Result<()> {
    for row in ledger {
        if row.status == "excluded" {
            continue;
        }
        let mut has_test = false;
        for target in &row.rust_targets {
            let path = root.join(target);
            if !path.is_file() {
                return Err(format!(
                    "{}: missing Rust target {}",
                    row.cxx_module, target
                ));
            }
            if let Ok(text) = fs::read_to_string(&path)
                && (text.contains("#[test]") || text.contains("#[cfg(test)]"))
            {
                has_test = true;
            }
        }
        if row.status == "verified" && !has_test {
            return Err(format!(
                "{}: status verified requires a Rust test in one of {:?}",
                row.cxx_module, row.rust_targets
            ));
        }
    }
    Ok(())
}

/// Maps a TH07 C++ function name from `Cirno-Labs/th07/config/symbols.csv` to
/// its module. Cirno-Labs uses demangled descriptive names and splits some
/// legacy classes across source files; owner classes map to the closest Rust
/// module, and free functions map by the `.cpp` translation unit that defines
/// them.
fn classify_module(name: &str) -> Option<&'static str> {
    if name.starts_with("Lzss") {
        return Some("Lzss");
    }
    if name.starts_with("EffectInit") || name.starts_with("EffectUpdate") {
        return Some("EffectManager");
    }
    match name {
        // `bullet.cpp`
        "AccelerateAlongVelocity" | "BounceOffWalls" | "DrawBullet" | "RunBulletCommands"
        | "ShowSpawnSprite" | "SlowBulletStart" | "StopTurnAndRestart" | "StopTurnToAngle"
        | "StopTurnToPlayer" | "TurnAndAccelerate" => return Some("BulletManager"),
        // `unsorted417af0.cpp` (EnemyEclInstr EX helpers)
        "AimTurnedBulletsAtPlayer"
        | "BurstBulletsByDifficulty"
        | "BurstBulletsFixedCount"
        | "CopyBossMoveStart"
        | "CountUnturnedBullets"
        | "DeflectBulletsOffLasers"
        | "EndSlowdown"
        | "FireAimedBulletPattern1"
        | "FireAimedBulletPattern2"
        | "FireBackFromUnturned"
        | "FireBackwardFans"
        | "FlashScreen"
        | "NoOp"
        | "PointInRotatedBox"
        | "ReplaceBulletsWithEnemies"
        | "ReplaceTallBulletWithEffect"
        | "ScriptFadeOutMusic"
        | "ScriptPlayMusic"
        | "ShakeAndSpinBullets"
        | "ShakeAndStartFallingPetals"
        | "SpawnFansFromNearbyBullets"
        | "StartSlowdown"
        | "TurnNearbyBullets"
        | "UpdateLaserEdgeBullets"
        | "WarpToBoss" => return Some("EnemyEclInstr"),
        // `bomb.cpp`
        "DimPlayAreaForBomb" | "SetBombDrain" | "SpawnBombAura" => return Some("BombData"),
        "DrawMarisaABomb"
        | "DrawMarisaABombFocused"
        | "DrawMarisaBBomb"
        | "DrawMarisaBBombFocused"
        | "DrawReimuABomb"
        | "DrawReimuABombFocused"
        | "DrawReimuBBomb"
        | "DrawReimuBBombFocused"
        | "DrawSakuyaABomb"
        | "DrawSakuyaABombFocused"
        | "DrawSakuyaBBomb"
        | "DrawSakuyaBBombFocused"
        | "UpdateMarisaABomb"
        | "UpdateMarisaABombFocused"
        | "UpdateMarisaBBomb"
        | "UpdateMarisaBBombFocused"
        | "UpdateReimuABomb"
        | "UpdateReimuABombFocused"
        | "UpdateReimuBBomb"
        | "UpdateReimuBBombFocused"
        | "UpdateSakuyaABomb"
        | "UpdateSakuyaABombFocused"
        | "UpdateSakuyaBBomb"
        | "UpdateSakuyaBBombFocused" => return Some("BombData"),
        // `player.cpp`
        "BurstHitEffect" | "DrawBullets" | "DrawHitBullets" | "DrawTrailLaserBullet"
        | "FireAimedShot" | "FireHomingShot" | "FireLaser" | "FireShot" | "FireShots"
        | "FireTrailLaser" | "HandleInput" | "LoadShotTypeFile" | "ResetHomingAndText"
        | "StartBombState" | "TryFireShot" | "UpdateAcceleratingBullet" | "UpdateBombShot"
        | "UpdateBombState" | "UpdateBullets" | "UpdateDyingState" | "UpdateFiring"
        | "UpdateHitAreas" | "UpdateHomingOrb" | "UpdateHomingOrbFast"
        | "UpdateInvulnerability" | "UpdateLaserBullet" | "UpdateRespawningState"
        | "UpdateTrailLaserBullet" => return Some("Player"),
        // `mainmenu.cpp`
        "SetUpTitleScene" => return Some("MainMenu"),
        // `gui.cpp`
        "CopySpriteToTexture" => return Some("Gui"),
        // `stage.cpp`
        "HermiteInterpolate" | "UpdateEasedVector" => return Some("Stage"),
        // `effect.cpp`
        "OffsetPetalEffects" | "StartPetalsFalling" => return Some("EffectManager"),
        // `screeneffect.cpp`
        "ClearScreen" | "ClearViewport" | "DrawColorRect" | "DrawGradientRect" => {
            return Some("ScreenEffect");
        }
        // `gamemanager.cpp`
        "ChecksumBytes" | "DrawLoadingScreen" | "IncrementStatCounter" | "LoadScoreFile"
        | "RegisterGameManagerChain" | "RemoveGameManagerChain"
        | "RerollStatsChecksumKeys" => return Some("GameManager"),
        // `resultscreen.cpp`
        "FormatTodayDate"
        | "FreeListNodes"
        | "InsertScore"
        | "LoadClears"
        | "LoadHighScores"
        | "LoadLsnmChunk"
        | "LoadPlstChunk"
        | "LoadPracticeScores"
        | "LoadScoreDat"
        | "LoadScreenPlstChunk"
        | "LoadSpellCards"
        | "MoveCursorHorizontal"
        | "MoveCursorVertical"
        | "ReleaseScoreDat"
        | "SaveScoreDat" => return Some("ResultScreen"),
        // `replay.cpp`
        "ResaveReplay" | "SaveReplay" | "ValidateReplay" => return Some("ReplayManager"),
        // `sound.cpp`
        "BgmNotificationProc" | "FindRiffChunk" => return Some("SoundPlayer"),
        // `midi.cpp`
        "ReadVarLen" | "SwapBytes16" => return Some("MidiOutput"),
        // `enemyscript.cpp`
        "EndSpellCard" | "GetFloatOperand" | "GetIntOperand" | "ResolveFloatOperand"
        | "ResolveOperand" | "ScriptMoveAngle" | "ScriptMoveHermite" | "ScriptMoveLinear"
        | "ScriptMovePos" | "StartSpellCard" => return Some("EclManager"),
        // `enemy.cpp`
        "LerpAngle" | "MoveEnemyEffects" | "ReleaseEnemyEffects" => {
            return Some("EnemyManager");
        }
        // `ascii.cpp`
        "IncrementCounterCapped" => return Some("AsciiManager"),
        // `unsorted433e90.cpp` (startup/window/display)
        "AppendCapsFlagText"
        | "CheckSingleInstance"
        | "ChecksumExecutable"
        | "CreateD3d"
        | "CreateGameWindow"
        | "ForceForegroundWindow"
        | "FormatCapsReport"
        | "InitD3dDevice"
        | "PresentFrame"
        | "ResolveShortcut"
        | "SetDefaultRenderStates"
        | "WindowProc"
        | "WinMain" => return Some("Main"),
        // `unsorted431a0f.cpp` (GUI text surfaces)
        "CreateTextSurface" | "ReleaseTextSurface" | "RenderTextToTexture" => {
            return Some("TextHelper");
        }
        // `unsorted437903.cpp` (App chain/timing/config/open)
        "DebugPrint2" | "DrawFps" | "EnumAxesCallback" | "EnumJoysticksCallback"
        | "InitDirectInput" | "MeasureRefreshRate" | "OpenGameArchive" => {
            return Some("Supervisor");
        }
        // `unsorted.cpp` / `debugprint.cpp` / `file.cpp` helpers
        "AddNormalizeAngle" | "DebugPrint" | "FileExists" | "GetPadButtons" | "InitJoystick"
        | "LoadFileData" | "LogError" | "LogPrintf" | "MakeFullPath" | "ReadButtons"
        | "ReadJoystick" | "ResetKeyboard" | "Rotate2D" | "SetButtonFromDirectInput"
        | "SetButtonFromJoystick" | "WriteToFile" => return Some("Global"),
        // Inline D3DX/ZUN math copies emitted into the game code.
        "D3DXMatrixIdentity" | "D3DXVec3Cross" | "D3DXVec3Length" => return Some("D3DXMath"),
        "SinCos" => return Some("ZunMath"),
        _ => {}
    }
    let owner = name.split("::").next().unwrap_or(name);
    let module = match owner {
        "App" => "Supervisor",
        "AsciiText" | "PauseMenu" | "ContinueMenu" => "AsciiManager",
        "Bullet" | "BulletManager" | "BulletShooter" | "BulletTypeSprites" | "Laser" => {
            "BulletManager"
        }
        "Chain" | "ChainElem" | "ControllerMapping" | "File" | "FileBase" | "Log" | "Rng"
        | "Vector2" => {
            if matches!(owner, "File" | "FileBase") {
                "Pbg4File"
            } else {
                "Global"
            }
        }
        "CSound" | "CSoundManager" | "CStreamingSound" | "CWaveFile" => "DSound",
        "DatArchive" | "DatArchiveEntry" => "Pbg4Archive",
        "Effect" | "EffectManager" => "EffectManager",
        "Ending" => "Ending",
        "Enemy" | "EnemyManager" | "EnemyTimeline" => "EnemyManager",
        "EnemyScripts" | "EnemyScriptState" => "EclManager",
        "GameManager" => "GameManager",
        "GameWindow" => "Main",
        "GdiSurface" => "TextHelper",
        "Gui" | "GuiImpl" | "GuiMsg" => "Gui",
        "Item" | "ItemManager" => "ItemManager",
        "MainMenu" => "MainMenu",
        "MidiDevice" | "MidiPlayer" | "MidiTimer" | "MmTimer" => "MidiOutput",
        "MusicScreen" => "MusicRoom",
        "Player" | "PlayerBullet" | "PlayerBomb" | "PlayerBombPart" => "Player",
        "ReplayManager" => "ReplayManager",
        "ResultScreen" => "ResultScreen",
        "ScreenEffect" => "ScreenEffect",
        "SoundPlayer" => "SoundPlayer",
        "Sprite" | "SpriteBase" | "SpriteEngine" => "AnmManager",
        "Stage" => "Stage",
        "Timer" => "Supervisor",
        "TextHelper" => "TextHelper",
        _ => return None,
    };
    Some(module)
}

fn parse_reference_functions(raw: &str) -> Result<Vec<(String, u64)>> {
    let rows = parse_csv(raw)?;
    let Some(header) = rows.first() else {
        return Err("symbols.csv is empty".to_owned());
    };
    let address_col = header
        .iter()
        .position(|h| h == "address")
        .ok_or_else(|| "symbols.csv: missing address column".to_owned())?;
    let size_col = header
        .iter()
        .position(|h| h == "size")
        .ok_or_else(|| "symbols.csv: missing size column".to_owned())?;
    let name_col = header
        .iter()
        .position(|h| h == "name")
        .ok_or_else(|| "symbols.csv: missing name column".to_owned())?;
    let mut functions = Vec::new();
    for (index, row) in rows.iter().enumerate().skip(1) {
        let address_text = row
            .get(address_col)
            .ok_or_else(|| format!("symbols.csv row {} missing address", index + 1))?;
        let size_text = row
            .get(size_col)
            .ok_or_else(|| format!("symbols.csv row {} missing size", index + 1))?;
        if size_text.trim().is_empty() {
            continue;
        }
        let address = parse_address(address_text)?;
        if address >= FIRST_LIBRARY_ADDRESS {
            continue;
        }
        let name = row
            .get(name_col)
            .ok_or_else(|| format!("symbols.csv row {} missing name", index + 1))?
            .trim();
        if name.is_empty() {
            continue;
        }
        let size = parse_u64(size_text)?;
        if size == 0 {
            continue;
        }
        functions.push((name.to_owned(), size));
    }
    if functions.is_empty() {
        return Err("symbols.csv contains no game functions".to_owned());
    }
    Ok(functions)
}

fn aggregate_functions(functions: Vec<(String, u64)>) -> Result<BTreeMap<String, Stat>> {
    let mut out = BTreeMap::<String, Stat>::new();
    for (name, size) in functions {
        let module = classify_module(&name)
            .ok_or_else(|| format!("unclassified C++ function {name}"))?;
        let entry = out.entry(module.to_owned()).or_default();
        entry.functions += 1;
        entry.bytes += size;
    }
    Ok(out)
}

fn load_reference_snapshot(root: &Path) -> Result<BTreeMap<String, Stat>> {
    let path = root.join("config/symbols.csv");
    let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let functions = parse_reference_functions(&raw)?;
    aggregate_functions(functions)
}

fn write_snapshot(path: &Path, snapshot: &BTreeMap<String, Stat>) -> Result<()> {
    let mut rows: Vec<(&String, &Stat)> = snapshot.iter().collect();
    rows.sort_by(|(name_a, stat_a), (name_b, stat_b)| {
        stat_b.bytes.cmp(&stat_a.bytes).then_with(|| name_a.cmp(name_b))
    });
    let mut text = String::from("module,functions,bytes\n");
    for (module, stat) in rows {
        text.push_str(&format!("{module},{},{}\n", stat.functions, stat.bytes));
    }
    fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))
}

fn validate_reference(root: &Path, snapshot: &BTreeMap<String, Stat>) -> Result<()> {
    let computed = load_reference_snapshot(root)?;
    if &computed != snapshot {
        let keys: Vec<&String> = computed
            .keys()
            .chain(snapshot.keys())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .filter(|key| computed.get(*key) != snapshot.get(*key))
            .collect();
        return Err(format!(
            "bundled C++ snapshot differs from reference for modules: {}",
            keys.iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(())
}

fn percent(part: u64, total: u64) -> String {
    if total == 0 {
        return "0.00%".to_owned();
    }
    format!("{:.2}%", part as f64 * 100.0 / total as f64)
}

fn count_cell(stat: Stat, total: Stat) -> String {
    format!(
        "{} / {} ({})",
        stat.functions,
        total.functions,
        percent(stat.functions, total.functions)
    )
}

fn byte_cell(stat: Stat, total: Stat) -> String {
    format!(
        "{} / {} ({})",
        format_u64(stat.bytes),
        format_u64(total.bytes),
        percent(stat.bytes, total.bytes)
    )
}

struct Totals {
    reference: Stat,
    verified: Stat,
    ported: Stat,
    partial: Stat,
    excluded: Stat,
    implemented: Stat,
}

fn compute_totals(snapshot: &BTreeMap<String, Stat>, ledger: &[LedgerRow]) -> Totals {
    let mut totals = Totals {
        reference: Stat::default(),
        verified: Stat::default(),
        ported: Stat::default(),
        partial: Stat::default(),
        excluded: Stat::default(),
        implemented: Stat::default(),
    };
    for row in ledger {
        let stat = snapshot.get(&row.cxx_module).copied().unwrap_or_default();
        totals.reference.add(stat);
        match row.status.as_str() {
            "verified" => {
                totals.verified.add(stat);
                totals.implemented.add(stat);
            }
            "ported" => {
                totals.ported.add(stat);
                totals.implemented.add(stat);
            }
            "partial" => {
                totals.partial.add(stat);
                totals.implemented.add(stat);
            }
            "excluded" => totals.excluded.add(stat),
            _ => {}
        }
    }
    totals
}

fn format_u64(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn summary_table(totals: &Totals) -> String {
    let rows = [
        (
            "C++ reference authored functions exact",
            totals.reference,
        ),
        (
            "Rust implementation present (verified + ported + partial)",
            totals.implemented,
        ),
        ("Rust verified by module tests", totals.verified),
        (
            "Rust ported (not unit-verified per module)",
            totals.ported,
        ),
        ("Rust partial / approximate", totals.partial),
        ("Excluded (debug-only C++ code)", totals.excluded),
    ];
    let mut table = String::from(
        "| Measure | Functions | Authored C++ bytes |\n| :--- | ---: | ---: |\n",
    );
    for (measure, stat) in rows {
        if stat.functions == 0 {
            continue;
        }
        table.push_str(&format!(
            "| {measure} | {} | {} |\n",
            count_cell(stat, totals.reference),
            byte_cell(stat, totals.reference),
        ));
    }
    table
}

fn render_readme(totals: &Totals) -> String {
    summary_table(totals)
}

fn render_docs(
    snapshot: &BTreeMap<String, Stat>,
    ledger: &[LedgerRow],
    totals: &Totals,
) -> String {
    let mut rows: Vec<&LedgerRow> = ledger.iter().collect();
    rows.sort_by(|a, b| {
        let sa = snapshot.get(&a.cxx_module).copied().unwrap_or_default();
        let sb = snapshot.get(&b.cxx_module).copied().unwrap_or_default();
        sb.bytes
            .cmp(&sa.bytes)
            .then_with(|| a.cxx_module.cmp(&b.cxx_module))
    });
    let mut table = String::from(
        "| C++ module | Rust target(s) | Status | Functions | Bytes | Notes |\n| :--- | :--- | :--- | ---: | ---: | :--- |\n",
    );
    for row in rows {
        let stat = snapshot.get(&row.cxx_module).copied().unwrap_or_default();
        let targets = if row.rust_targets.is_empty() {
            "—".to_owned()
        } else {
            row.rust_targets
                .iter()
                .map(|target| format!("`{target}`"))
                .collect::<Vec<_>>()
                .join("<br>")
        };
        table.push_str(&format!(
            "| `{}` | {} | {} | {} | {} | {} |\n",
            row.cxx_module,
            targets,
            row.status,
            stat.functions,
            format_u64(stat.bytes),
            row.notes
        ));
    }
    format!(
        "> Generated by `cargo run --release --bin port-ledger -- --write`. Do not edit the table manually.\n\n### Summary\n\n{}\n### Per-module ledger\n\n{}\n",
        summary_table(totals),
        table
    )
}

fn replace_block(text: &str, start: &str, end: &str, body: &str) -> Result<String> {
    let start_at = text
        .find(start)
        .ok_or_else(|| format!("missing marker {start}"))?;
    let body_start = start_at + start.len();
    let end_rel = text[body_start..]
        .find(end)
        .ok_or_else(|| format!("missing marker {end}"))?;
    let body_end = body_start + end_rel;
    Ok(format!(
        "{}{}\n{}{}",
        &text[..body_start],
        if body.ends_with('\n') { "" } else { "\n" },
        body,
        &text[body_end..]
    ))
}

fn find_root(start: &Path) -> Result<PathBuf> {
    let mut dir = start.to_path_buf();
    loop {
        if dir.join("tools/port-ledger/cxx-authored.csv").is_file() {
            return Ok(dir);
        }
        if !dir.pop() {
            return Err(format!(
                "could not locate repository root from {}",
                start.display()
            ));
        }
    }
}

fn parse_args() -> Result<(Mode, Option<PathBuf>, PathBuf, bool)> {
    let mut mode = Mode::Print;
    let mut reference = None;
    let mut root = None;
    let mut refresh_snapshot = false;
    let mut iter = std::env::args().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--write" => {
                if mode == Mode::Check {
                    return Err("--write and --check are mutually exclusive".to_owned());
                }
                mode = Mode::Write;
            }
            "--check" => {
                if mode == Mode::Write {
                    return Err("--write and --check are mutually exclusive".to_owned());
                }
                mode = Mode::Check;
            }
            "--refresh-snapshot" => refresh_snapshot = true,
            "--reference" => {
                reference = Some(PathBuf::from(
                    iter.next()
                        .ok_or_else(|| "--reference needs a path".to_owned())?,
                ));
            }
            "--root" => {
                root = Some(PathBuf::from(
                    iter.next().ok_or_else(|| "--root needs a path".to_owned())?,
                ));
            }
            "-h" | "--help" => {
                println!(
                    "Usage: port-ledger [--write|--check] [--reference <th07-cxx-dir>] [--refresh-snapshot] [--root <repo-dir>]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let root = match root {
        Some(root) => root,
        None => {
            let cwd = std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?;
            find_root(&cwd)?
        }
    };
    Ok((mode, reference, root, refresh_snapshot))
}

fn main() -> Result<()> {
    let (mode, reference, root, refresh_snapshot) = parse_args()?;
    if refresh_snapshot {
        let reference =
            reference.ok_or_else(|| "--refresh-snapshot requires --reference DIR".to_owned())?;
        let snapshot = load_reference_snapshot(&reference)?;
        let path = root.join("tools/port-ledger/cxx-authored.csv");
        write_snapshot(&path, &snapshot)?;
        println!("refreshed {} from {}", path.display(), reference.display());
        return Ok(());
    }
    let snapshot = parse_snapshot(&root.join("tools/port-ledger/cxx-authored.csv"))?;
    let ledger = parse_ledger(&root.join("tools/port-ledger/ledger.tsv"))?;
    validate_snapshot(&snapshot, &ledger)?;
    validate_targets(&root, &ledger)?;
    if let Some(reference) = reference {
        validate_reference(&reference, &snapshot)?;
        println!("C++ reference snapshot matches {}", reference.display());
    }
    let totals = compute_totals(&snapshot, &ledger);
    let readme_block = render_readme(&totals);
    let docs_block = render_docs(&snapshot, &ledger, &totals);

    let readme_path = root.join("README.md");
    let docs_path = root.join("docs/TRANSLATION_LEDGER.md");
    let readme_raw = fs::read_to_string(&readme_path)
        .map_err(|e| format!("read {}: {e}", readme_path.display()))?;
    let docs_raw = fs::read_to_string(&docs_path)
        .map_err(|e| format!("read {}: {e}", docs_path.display()))?;
    let expected_readme = replace_block(&readme_raw, README_START, README_END, &readme_block)?;
    let expected_docs = replace_block(&docs_raw, DOC_START, DOC_END, &docs_block)?;

    match mode {
        Mode::Print => print!("{readme_block}"),
        Mode::Write => {
            fs::write(&readme_path, expected_readme)
                .map_err(|e| format!("write {}: {e}", readme_path.display()))?;
            fs::write(&docs_path, expected_docs)
                .map_err(|e| format!("write {}: {e}", docs_path.display()))?;
            println!("updated {}", readme_path.display());
            println!("updated {}", docs_path.display());
        }
        Mode::Check => {
            if readme_raw != expected_readme {
                return Err(
                    "README.md ledger is stale; run `cargo run --release --bin port-ledger -- --write`"
                        .to_owned(),
                );
            }
            if docs_raw != expected_docs {
                return Err(
                    "docs/TRANSLATION_LEDGER.md is stale; run `cargo run --release --bin port-ledger -- --write`"
                        .to_owned(),
                );
            }
            println!("translation ledger is up to date");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_parser_handles_quotes() -> Result<()> {
        let rows = parse_csv("a,b\n1,\"x, y\"\n2,\"he said \"\"hi\"\"\"\n")?;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1][1], "x, y");
        assert_eq!(rows[2][1], "he said \"hi\"");
        Ok(())
    }

    #[test]
    fn summary_omits_empty_categories() {
        let empty = Totals {
            reference: Stat {
                functions: 694,
                bytes: 381_170,
            },
            verified: Stat {
                functions: 694,
                bytes: 381_170,
            },
            ported: Stat::default(),
            partial: Stat::default(),
            excluded: Stat::default(),
            implemented: Stat {
                functions: 694,
                bytes: 381_170,
            },
        };
        let snapshot = BTreeMap::new();
        let ledger = [];
        for rendered in [
            render_readme(&empty),
            render_docs(&snapshot, &ledger, &empty),
        ] {
            assert!(rendered.contains("C++ reference authored functions exact"));
            assert!(rendered.contains("Rust implementation present (verified + ported + partial)"));
            assert!(rendered.contains("Rust verified by module tests"));
            assert!(!rendered.contains("Rust ported (not unit-verified per module)"));
            assert!(!rendered.contains("Rust partial / approximate"));
            assert!(!rendered.contains("Excluded (debug-only C++ code)"));
        }

        let populated = Totals {
            ported: Stat {
                functions: 1,
                bytes: 10,
            },
            partial: Stat {
                functions: 2,
                bytes: 20,
            },
            excluded: Stat {
                functions: 3,
                bytes: 30,
            },
            ..empty
        };
        for rendered in [
            render_readme(&populated),
            render_docs(&snapshot, &ledger, &populated),
        ] {
            assert!(rendered.contains("Rust ported (not unit-verified per module)"));
            assert!(rendered.contains("Rust partial / approximate"));
            assert!(rendered.contains("Excluded (debug-only C++ code)"));
        }
    }

    #[test]
    fn percentage_formats_two_decimals() {
        assert_eq!(percent(1, 3), "33.33%");
        assert_eq!(percent(0, 0), "0.00%");
    }

    #[test]
    fn module_classification_follows_th07_sources() {
        assert_eq!(
            classify_module("SpriteEngine::LoadAnm"),
            Some("AnmManager")
        );
        assert_eq!(classify_module("PauseMenu::UpdatePauseMenu"), Some("AsciiManager"));
        assert_eq!(classify_module("Player::CalcDamage"), Some("Player"));
        assert_eq!(
            classify_module("DatArchiveEntry::`vector deleting destructor'"),
            Some("Pbg4Archive")
        );
        assert_eq!(classify_module("D3DXVec3Length"), Some("D3DXMath"));
        assert_eq!(classify_module("SinCos"), Some("ZunMath"));
        assert_eq!(classify_module("WarpToBoss"), Some("EnemyEclInstr"));
        assert_eq!(classify_module("Unknown::Thing"), None);
    }

    #[test]
    fn reference_aggregation_uses_recorded_symbol_sizes() -> Result<()> {
        let csv = "address,size,name,symbol\n\
                   0x00401000,16,SpriteEngine::LoadAnm,?LoadAnm@SpriteEngine@@QAEHHPADH@Z\n\
                   0x00401010,10,D3DXVec3Length,?D3DXVec3Length@@YIMPBUD3DXVECTOR3@@@Z\n\
                   0x0040101a,24,SinCos,?SinCos@@YIXPAM0M@Z\n\
                   0x00401040,,g_App,?g_App@@3VApp@@A\n\
                   0x00461a90,,DirectInput8Create,_DirectInput8Create@20\n";
        let functions = parse_reference_functions(csv)?;
        let computed = aggregate_functions(functions)?;
        assert_eq!(
            computed.get("AnmManager"),
            Some(&Stat {
                functions: 1,
                bytes: 16
            })
        );
        assert_eq!(
            computed.get("D3DXMath"),
            Some(&Stat {
                functions: 1,
                bytes: 10
            })
        );
        assert_eq!(
            computed.get("ZunMath"),
            Some(&Stat {
                functions: 1,
                bytes: 24
            })
        );
        Ok(())
    }
}
