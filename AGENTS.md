# Agent instructions

## Language policy: 100% Rust always

- Every programming artifact in this repository must be written in Rust: application
  code, tests, tools, generators, validators and automation.
- Do not add or create Python, shell scripts, JavaScript/TypeScript, C/C++, Ruby, Perl
  or any other programming language in the repository, including temporary helper files.
- Do not use Python for code generation, file editing or one-off tasks. Temporary
  one-off helpers must also be Rust (for example a temporary Cargo example) and must
  be removed before committing.
- If a non-Rust programming file is found, remove it and replace its functionality in Rust.

## Source of truth

- Primary C++ reference (layout, names and ordering): `Cirno-Labs/th07`
  (`https://github.com/Cirno-Labs/th07`), the matching C++ decompilation of
  Touhou 07 v1.00b (GPL-3.0-only, pinned commit
  `a67fa3569ed179490c3385fe02b05deedaf83d7a`).
- Secondary references allowed for behavior/parity cross-checking:
  - `some100/th07` (`https://github.com/some100/th07`, CC0-1.0)
  - `N0zoM1z0/th07` (`https://github.com/N0zoM1z0/th07`, MIT, © 2026 N0zoM1z0)
- The repository remains GPL-3.0-only: it is compatible with both CC0-1.0 and
  MIT, and Cirno-Labs-derived code requires GPL-3.0-only. Keep the notices in
  `THIRD_PARTY_NOTICES.md` when incorporating work from any reference.
- This repository is a pure-Rust port of Touhou 07 (`東方妖々夢　～ Perfect Cherry Blossom.`).
  Preserve `#![forbid(unsafe_code)]`, `#![deny(clippy::unwrap_used, clippy::panic)]`,
  and the existing Wayland/Vulkan/GL + pure-Rust audio architecture.
- Compare behavior directly against the references; prefer Cirno-Labs for
  module/function names and use the secondary references to resolve behavior
  differences. Do not invent or “improve” game behavior. Match existing
  architecture, naming and local style.
- Add or update tests for pure logic, formats, replay, ECL, RNG, collisions and edge cases.
- Avoid long visual-debug loops: locate concrete differences with the C++ source, logs
  and unit tests first. Use screenshots only to verify rendering/UI when necessary.

## Workflow

- Read this file and inspect neighboring code before editing.
- Make focused changes consistent with the local style and naming.
- Work directly on `main`; do not create or maintain additional branches.
- Run before committing:

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
cargo run --release --bin port-ledger -- --check
cargo run --release --bin verify-ledger -- --check
```

- If the C++ checkout is available, also validate the aggregated snapshot:

```bash
cargo run --release --bin port-ledger -- --reference /path/to/Cirno-Labs/th07 --check
```

- Commit in English with a summary and technical description. Do not push.

## Translation ledger

Ledger files:

- `tools/port-ledger/ledger.tsv`: C++ module -> Rust target(s), status, notes.
- `tools/port-ledger/cxx-authored.csv`: aggregated C++ game-function/byte-span snapshot.
- `tools/bin/port-ledger.rs`: Rust generator and validator.
- `docs/TRANSLATION_LEDGER.md`: methodology, TH07 reference-data limitations, generated table.
- `README.md`: generated Translation Ledger summary section.

Status values:

- `verified`: implementation exists and at least one mapped Rust target contains tests
  (`#[test]` or `#[cfg(test)]`).
- `ported`: implementation exists and is wired, without meeting the `verified` rule.
- `partial`: implementation exists with a known approximation or gap; explain it in notes.
- `excluded`: debug/non-runtime C++ code intentionally omitted; target is `-`.

Whenever a translation, refactor, test or parity change happens:

1. Update the matching row(s) in `tools/port-ledger/ledger.tsv`.
2. If C++ coverage changed, refresh `tools/port-ledger/cxx-authored.csv` from the
   pinned Cirno-Labs checkout (`config/symbols.csv`, game functions with non-empty
   size below `0x00461a90`) using `cargo run --release --bin port-ledger --
   --reference /path/to/Cirno-Labs/th07 --refresh-snapshot` and the module mapping
   rules in `tools/bin/port-ledger.rs`.
3. Regenerate docs with `cargo run --release --bin port-ledger -- --write`.
4. Verify with `cargo run --release --bin port-ledger -- --check` (and
   `--reference /path/to/Cirno-Labs/th07` when available).
5. Never hand-edit generated marker blocks:
   `<!-- PORT-LEDGER:START -->` / `<!-- PORT-LEDGER:END -->` and
   `<!-- TRANSLATION-LEDGER:START -->` / `<!-- TRANSLATION-LEDGER:END -->`.
6. Do not inflate statuses. Coverage percentages measure translated C++ code, not proof
   of full behavioral correctness.

Note: `Cirno-Labs/th07` publishes `config/symbols.csv` (`address,size,name,symbol`)
rather than the older `resources/csv/funcs.csv` address-span list. The snapshot rows
use recorded function sizes with owner/source-unit-based modules; see
`docs/TRANSLATION_LEDGER.md` for the exact methodology and limitations.

## Verification ledger

The complementary verification ledger tracks golden format/pipeline coverage, required
headless/live-asset scenarios and engineering guardrails:

- `tools/verify-ledger/formats.tsv`: required format/pipeline checks mapped to real Rust
  test functions.
- `tools/verify-ledger/scenarios.tsv`: required headless and live-asset scenarios mapped
  to Rust tests or `verify_gameplay` cases (`-` marks uncovered gaps).
- `tools/verify-ledger/replays.tsv`: 36 bundled TH07 v1.00b WR `.rpy` recordings (156
  stages) tracked by `replay-parity` for 1:1 behavioral parity.
- `tools/bin/verify-ledger.rs`: Rust generator and validator; all tooling must stay Rust
  with no Python, shell scripts or other programming languages.
- `docs/VERIFICATION_LEDGER.md`: methodology, limitations and generated verification tables.
- `README.md`: generated **Verification Ledger** summary section.

When tests, gameplay cases, formats or scenarios are added, renamed or removed, update the
matching TSV row with the real evidence. Do not mark a row covered without an existing
Rust test/case or inflate statuses; use `-` for honest gaps, then run:

```bash
cargo run --release --bin verify-ledger -- --write
cargo run --release --bin verify-ledger -- --check
```

Also run `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo build --release`
and, when local TH07 assets are available, `cargo run --example verify_gameplay -- /path/to/assets`.

Automated gameplay verification uses `TH07_HEADLESS=1`, `TH07_FAST_FRAMES=1` and
`TH07_FAST_BOOT=1` (set by `tools/verify_gameplay.rs`) so the Wayland toplevel stays hidden
and 60 Hz logic fast-forwards without swapchain presentation except at capture frames.
These hooks are only for the automated harness: never set them for human play, manual
debugging or interactive playtests. Normal runs without these variables keep the visible
fullscreen Wayland window. Cases that write `Th07.cfg`, `score.dat` or `replay/` must use
a temporary sandbox with links to the real assets instead of modifying the user's asset
directory. `TH07_VERIFY_START=ending|staff_roll` is likewise harness-only and used solely
to render the ending/staff-roll screens for automated verification; normal runs leave it
unset.
