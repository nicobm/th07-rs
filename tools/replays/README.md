# TH07 v1.00b World-Record Replay Corpus

These 36 player recordings (`.rpy`) come from the
[Perfect Cherry Blossom world record table](https://maribelhearn.com/wr)
via the `Cirno-Labs/th07` replay corpus (commit
`a67fa3569ed179490c3385fe02b05deedaf83d7a`). They cover all six shot types
(`ReimuA`, `ReimuB`, `MarisaA`, `MarisaB`, `SakuyaA`, `SakuyaB`) across
Easy, Normal, Hard, Lunatic, Extra, and Phantasm (156 stages total).

`manifest.json` retains each recording's source URL, credited player, date,
shot type, difficulty, expected final score, and hash. The recordings belong
to their respective players and contain only player input streams and
metadata—no copyrighted game assets.

Run the headless 1:1 replay parity oracle against your local TH07 assets:

```bash
cargo run --release --bin replay-parity -- --assets /path/to/touhou7_assets
```

Use `TH07_TRACE_EVENTS=1` to report per-frame `T7RP` `frameEvents` divergences
against the original `Th07.exe` recordings, or `TH07_TRACE_FRAMES=A..B` to
inspect player, bullet, enemy, and RNG state on a frame window.
