# deco-fleet

Working repo name. See `DESIGN.md` for the design guide, `DECISIONS.md` for
the engineering log, `BEN-QUEUE.md` for open questions.

Phase 0, part one: the deterministic simulation core. No graphics, no
networking.

```
cargo test --release                                   # unit tests + 100x replay of every record
cargo run --release -p headless -- replay records/01-duel.dfr
cargo run --release -p headless -- check records records/GOLDEN.txt --repeat 100
cargo run --release -p headless -- fuzz --golden records/GOLDEN-FUZZ.txt
cargo run --release -p headless -- bench
cargo run --release -p headless -- gen --seed 7 --players 4 --ships 9 --ticks 3000 -o my.dfr
```

Needs Rust (rustup installs the pinned version from `rust-toolchain.toml`
on first build).
