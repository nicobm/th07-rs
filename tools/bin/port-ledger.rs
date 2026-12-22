//! Translation ledger: computes C++ -> Rust coverage and verification metrics
//! from the bundled C++ function snapshot and the Rust module ledger.
//!
//! The TH07 reference repository (`some100/th07`) does not publish
//! `config/functions.csv` or `config/function-origins.csv`. Its authoritative
//! inventory is `resources/csv/funcs.csv` (`address|name|type`). Functions with
//! `type == function` are grouped into modules by owner class/source unit and
//! measured as address spans between consecutive function entry points; the
//! final game function ends at the inferred `.text` boundary `0x460000`.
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

/// End of the game-code span used for the last function in `funcs.csv`.
/// The first library entry starts at `0x461a90`; `0x460000` is the inferred
/// page-aligned end of the game `.text` section.
const LAST_FUNCTION_END: u64 = 0x0046_0000;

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

/// Maps a TH07 C++ function name from `resources/csv/funcs.csv` to its module.
///
/// The reference repository has no `module` column, so modules follow the
/// owning class/source unit (`AnmManager.cpp`, `Player.cpp`, ...). Inline
/// helpers emitted into the game binary get their own small modules.
fn classify_module(name: &str) -> Option<&'static str> {
    if name.starts_with("D3DX") {
        return Some("D3DXMath");
    }
    match name {
        "sincosf" => return Some("ZunMath"),
        "WinMain" => return Some("Main"),
        "AddNormalizeAngle" | "Rotate" => return Some("Global"),
        _ => {}
    }
    let owner = name.split("::").next().unwrap_or(name);
    let module = match owner {
        "AnmManager" | "AnmVm" | "AnmVmBase" => "AnmManager",
        "AsciiManager" | "PauseMenu" | "RetryMenu" => "AsciiManager",
        "BombData" => "BombData",
        "BulletManager" | "Bullet" | "BulletTypeSprites" | "EnemyBulletShooter" | "Laser" => {
            "BulletManager"
        }
        "EclManager" => "EclManager",
        "EffectManager" | "Effect" => "EffectManager",
        "Ending" => "Ending",
        "EnemyEclInstr" => "EnemyEclInstr",
        "EnemyManager" | "Enemy" | "EnemyEclContext" => "EnemyManager",
        "GameManager" => "GameManager",
        "Chain" | "ChainElem" | "Controller" | "FileSystem" | "GameErrorContext" | "Rng"
        | "Float2" | "utils" => "Global",
        "Gui" | "GuiImpl" | "GuiMsgVm" => "Gui",
        "ItemManager" | "Item" => "ItemManager",
        "GameWindow" => "Main",
        "MainMenu" => "MainMenu",
        "MidiDevice" | "MidiTimer" | "DummyMidiTimer" | "MidiOutput" => "MidiOutput",
        "MusicRoom" => "MusicRoom",
        "Player" | "PlayerBullet" | "PlayerBombInfo" | "PlayerBombProjectile" | "ShtData" => {
            "Player"
        }
        "ReplayManager" => "ReplayManager",
        "ResultScreen" => "ResultScreen",
        "ScreenEffect" => "ScreenEffect",
        "SoundPlayer" => "SoundPlayer",
        "Stage" => "Stage",
        "Supervisor" | "ZunTimer" => "Supervisor",
        "TextHelper" => "TextHelper",
        "CSoundManager" | "CSound" | "CStreamingSound" | "CWaveFile" => "DSound",
        "Pbg4File" | "IPbg4File" => "Pbg4File",
        "Pbg4Archive" | "Pbg4Entry" => "Pbg4Archive",
        "Lzss" => "Lzss",
        _ => return None,
    };
    Some(module)
}

fn parse_reference_functions(raw: &str) -> Result<Vec<(u64, String)>> {
    let mut functions = Vec::new();
    for (index, line) in raw.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('|').map(str::trim).collect();
        if index == 0 && fields == ["address", "name", "type"] {
            continue;
        }
        if fields.len() != 3 {
            return Err(format!(
                "funcs.csv line {}: expected address|name|type",
                index + 1
            ));
        }
        if fields[2] == "function" {
            functions.push((parse_address(fields[0])?, fields[1].to_owned()));
        }
    }
    if functions.is_empty() {
        return Err("funcs.csv contains no function entries".to_owned());
    }
    Ok(functions)
}

fn aggregate_functions(
    mut functions: Vec<(u64, String)>,
    last_end: u64,
) -> Result<BTreeMap<String, Stat>> {
    functions.sort_by_key(|(address, _)| *address);
    let mut out = BTreeMap::<String, Stat>::new();
    for (index, (address, name)) in functions.iter().enumerate() {
        if *address >= LAST_FUNCTION_END {
            return Err(format!(
                "function {name} at {address:#x} is outside the game-code span"
            ));
        }
        let end = functions
            .get(index + 1)
            .map_or(last_end, |(next, _)| *next);
        if end <= *address {
            return Err(format!("non-increasing function address at {name}"));
        }
        let module = classify_module(name)
            .ok_or_else(|| format!("unclassified C++ function {name}"))?;
        let entry = out.entry(module.to_owned()).or_default();
        entry.functions += 1;
        entry.bytes += end - address;
    }
    Ok(out)
}

fn validate_reference(root: &Path, snapshot: &BTreeMap<String, Stat>) -> Result<()> {
    let path = root.join("resources/csv/funcs.csv");
    let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let functions = parse_reference_functions(&raw)?;
    let computed = aggregate_functions(functions, LAST_FUNCTION_END)?;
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

fn render_readme(totals: &Totals) -> String {
    format!(
        "| Measure | Functions | Authored C++ bytes |\n| :--- | ---: | ---: |\n| C++ reference authored functions exact | {} | {} |\n| Rust implementation present (verified + ported + partial) | {} | {} |\n| Rust verified by module tests | {} | {} |\n| Rust ported (not unit-verified per module) | {} | {} |\n| Rust partial / approximate | {} | {} |\n| Excluded (debug-only C++ code) | {} | {} |\n",
        count_cell(totals.reference, totals.reference),
        byte_cell(totals.reference, totals.reference),
        count_cell(totals.implemented, totals.reference),
        byte_cell(totals.implemented, totals.reference),
        count_cell(totals.verified, totals.reference),
        byte_cell(totals.verified, totals.reference),
        count_cell(totals.ported, totals.reference),
        byte_cell(totals.ported, totals.reference),
        count_cell(totals.partial, totals.reference),
        byte_cell(totals.partial, totals.reference),
        count_cell(totals.excluded, totals.reference),
        byte_cell(totals.excluded, totals.reference),
    )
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
        "> Generated by `cargo run --release --bin port-ledger -- --write`. Do not edit the table manually.\n\n### Summary\n\n| Measure | Functions | Authored C++ bytes |\n| :--- | ---: | ---: |\n| C++ reference authored functions exact | {} | {} |\n| Rust implementation present (verified + ported + partial) | {} | {} |\n| Rust verified by module tests | {} | {} |\n| Rust ported (not unit-verified per module) | {} | {} |\n| Rust partial / approximate | {} | {} |\n| Excluded (debug-only C++ code) | {} | {} |\n\n### Per-module ledger\n\n{}\n",
        count_cell(totals.reference, totals.reference),
        byte_cell(totals.reference, totals.reference),
        count_cell(totals.implemented, totals.reference),
        byte_cell(totals.implemented, totals.reference),
        count_cell(totals.verified, totals.reference),
        byte_cell(totals.verified, totals.reference),
        count_cell(totals.ported, totals.reference),
        byte_cell(totals.ported, totals.reference),
        count_cell(totals.partial, totals.reference),
        byte_cell(totals.partial, totals.reference),
        count_cell(totals.excluded, totals.reference),
        byte_cell(totals.excluded, totals.reference),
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

fn parse_args() -> Result<(Mode, Option<PathBuf>, PathBuf)> {
    let mut mode = Mode::Print;
    let mut reference = None;
    let mut root = None;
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
                    "Usage: port-ledger [--write|--check] [--reference <th07-cxx-dir>] [--root <repo-dir>]"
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
    Ok((mode, reference, root))
}

fn main() -> Result<()> {
    let (mode, reference, root) = parse_args()?;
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
    fn percentage_formats_two_decimals() {
        assert_eq!(percent(1, 3), "33.33%");
        assert_eq!(percent(0, 0), "0.00%");
    }

    #[test]
    fn module_classification_follows_th07_sources() {
        assert_eq!(
            classify_module("AnmManager::ExecuteScript"),
            Some("AnmManager")
        );
        assert_eq!(classify_module("PauseMenu::OnUpdate"), Some("AsciiManager"));
        assert_eq!(classify_module("ShtData::LoadShtData"), Some("Player"));
        assert_eq!(
            classify_module("Pbg4Entry::`vector deleting destructor'"),
            Some("Pbg4Archive")
        );
        assert_eq!(classify_module("D3DXVec3Length"), Some("D3DXMath"));
        assert_eq!(classify_module("sincosf"), Some("ZunMath"));
        assert_eq!(classify_module("Unknown::Thing"), None);
    }

    #[test]
    fn reference_aggregation_uses_entry_spans() -> Result<()> {
        let csv = "address|name|type\n\
                   00401000|AnmManager::ExecuteScript|function\n\
                   00401010|D3DXVec3Length|function\n\
                   00401020|sincosf|function\n\
                   00401030|_External@4|library\n";
        let functions = parse_reference_functions(csv)?;
        let computed = aggregate_functions(functions, 0x0040_1030)?;
        assert_eq!(
            computed.get("AnmManager"),
            Some(&Stat {
                functions: 1,
                bytes: 0x10
            })
        );
        assert_eq!(
            computed.get("D3DXMath"),
            Some(&Stat {
                functions: 1,
                bytes: 0x10
            })
        );
        assert_eq!(
            computed.get("ZunMath"),
            Some(&Stat {
                functions: 1,
                bytes: 0x10
            })
        );
        Ok(())
    }
}
