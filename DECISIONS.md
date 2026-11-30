# DECISIONS

Dated log of engineering decisions and placeholder numbers. Newest first.
Fable decides these alone (see DESIGN.md, "Working rules for Fable").
Anything a player would notice goes to BEN-QUEUE.md instead.

## 2026-11-30 — Phase 0, part one: simulation core

**Where this ran.** Built and tested in a Claude cloud workspace (Linux,
2-core Xeon 2.1 GHz), not in Claude Code on Ben's PC, and with no GitHub
repo attached. DESIGN.md was exported from the design-guide doc
(rev 22). Consequences are in BEN-QUEUE.md.

**Layout.** Cargo workspace. `sim/` is the simulation crate. `headless/`
builds `deco-headless` (replay, gen, hashes, check, fuzz, bench).
`records/` holds committed match records and golden hashes.

**Numbers: fixed point, Q47.16.** `Fx` is an `i64` with 16 fractional
bits. Multiply and divide go through `i128`. All `Fx` arithmetic wraps
explicitly, and `overflow-checks = true` is set in every Cargo profile, so
debug and release builds cannot disagree. Smallest step is 1/65,536 of a
world unit; range is far beyond any map.

**Angles.** `u16` binary angles, 65,536 per turn, so wrapping is exact and
free. Sine comes from a 1,025-entry quarter-wave table (4,096 directions
per turn), built at compile time by an integer Taylor series. No math
library is called, at build time or run time. The table equals correctly
rounded sine at every entry (checked once against a reference; its BLAKE3
is pinned in a test). `atan2` is an integer binary search over the same
table.

**No floats, enforced three ways.** A test reads every source file in the
sim crate and fails on a float type or float literal (comments included);
clippy denies float arithmetic in CI; `unsafe` is forbidden in the crate.
The headless tool uses integer math for its timing output too.

**Random numbers.** PCG32, own implementation (about 30 lines, no
dependency). One stream per subsystem, derived from the match seed with
SplitMix64: spawn (1), weapons (2), AI admiral for player p (0x100 + p).
Stream ids are part of the ruleset and must never be renumbered.

**Tick.** 20 per second. Order inside a tick: player orders, AI seats,
ship movement, hull collisions, weapons fire, projectiles, win check.
Everything iterates in index order. No hash maps, clocks or threads in the
crate.

**State hash.** BLAKE3 over a canonical little-endian encoding of the whole
state (tick, outcome, counters, generator states, ships, projectiles),
every 20 ticks and at the end. Dependency: `blake3` with the `pure` feature
(no C compiler needed, no I/O, no network). BLAKE3 is the hash DESIGN.md
names.

**Collision.** Hulls are spheres. Hull against hull: push apart along the
line of centres, cancel closing speed. Projectiles are swept (a capsule
from old to new position against hull spheres), so fast shots cannot
tunnel through a hull. Broad phase is a uniform grid of 128-unit cells
rebuilt by counting sort each tick; config validation guarantees that
anything that can touch lies within one cell.

**AI admiral.** Lives in the sim crate and reads only the world and its own
seeded generator, as DESIGN.md requires of drop-in AI. It can run inside
the simulation (an AI seat, `ai_mask`) or outside it feeding a recorder.
For Phase 0 it issues random legal orders only: move, attack, hold.

**Illegal orders** are counted and ignored, never a crash. A record full of
garbage still replays identically everywhere. Record decoding returns an
error on any malformed input and never panics (tested with 5,000 random
corruptions and every truncation).

**Record format: `DFR` version 0, temporary.** Little-endian binary:
header, full config and tuning, then orders sorted by tick. Unsigned. The
design calls for deterministic CBOR with signatures; that arrives in
Phase 2 with identities, before formats freeze. Phase 0 records are test
fixtures, not history.

**Fuzzer.** 10,000 matches from a fixed seed base, four variants in
rotation: external admirals; external admirals plus junk orders; all seats
as in-simulation AI; a random mix of both plus junk. Each match is played
live, written to the record format, read back and replayed; live and replay
must agree on every periodic hash. All results fold into one digest, pinned
in `records/GOLDEN-FUZZ.txt`. Thread count cannot change the output.

**Cross-platform check.** `.github/workflows/determinism.yml` runs the
whole suite on `ubuntu-latest` and `windows-latest`, checks both against
the golden files, then compares the two outputs byte for byte. Toolchain
pinned to Rust 1.97.0 in `rust-toolchain.toml`. Third-party actions:
GitHub's own checkout and artifact actions only.

**Benchmark method.** Stress tuning: no ship can die and every ship fires
every 8 ticks at any range, so hull and projectile counts hold at the
target for the whole run. One thread, 200 warm-up ticks, 2,000 measured,
state hash every 20 ticks included in the timing.

**Left out on purpose** (this is a determinism test bed, not the game):
altitude bands, formations, withdraw, stations, objectives, capsule hulls,
friendly fire, mass in collisions.

**Placeholder tuning numbers** (`sim/src/config.rs`, all provisional):

| | Flagship | Escort |
| --- | --- | --- |
| Radius (units) | 50 | 20 |
| Hit points | 2000 | 400 |
| Thrust (units/tick²) | 0.008 | 0.02 |
| Drag (fraction of speed lost per tick) | 0.01 | 0.01 |
| Top speed (units/tick) | 0.8 | 2 |
| Turn rate (per tick, of 65,536) | 60, about 6.6°/s | 180, about 20°/s |
| Weapon range (units) | 1500 | 1200 |
| Cooldown (ticks) | 20 | 40 |
| Damage per hit | 40 | 25 |
| Projectile speed (units/tick) | 30 | 30 |
| Projectile life (ticks) | 60 | 50 |
| Aim spread (± of 65,536) | 200 | 300 |

Map: square, half-width 4,000 units. AI admiral acts every 40 ticks.
Teams: even player ids against odd. First ship of each player is its
flagship. Limits: 16 players, 4,096 ships.
