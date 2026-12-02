# deco-fleet

Working repo name. See `DESIGN.md` for the design guide, `DECISIONS.md` for
the engineering log, `BEN-QUEUE.md` for open questions.

Phase 0 so far: the deterministic simulation core (`sim`), the lockstep
protocol and simulated network lab (`lockstep`), and the real transport
with the host/join test program (`p2p`). No graphics yet.

To run the network tests without building anything, download the Windows
test build from the Releases page (`phase0-test`).

```
cargo test --release                                   # unit tests + 100x replay of every record
cargo run --release -p headless -- replay records/01-duel.dfr
cargo run --release -p headless -- check records records/GOLDEN.txt --repeat 100
cargo run --release -p headless -- fuzz --golden records/GOLDEN-FUZZ.txt
cargo run --release -p headless -- bench
cargo run --release -p headless -- gen --seed 7 --players 4 --ships 9 --ticks 3000 -o my.dfr
cargo run --release -p headless -- lab                 # 16 machines, 30 min, simulated internet
cargo run --release -p p2p --bin deco-net -- local --players 4 --minutes 2
cargo run --release -p p2p --bin deco-net -- host --players 2
cargo run --release -p p2p --bin deco-net -- join <invite address>
```

Needs Rust (rustup installs the pinned version from `rust-toolchain.toml`
on first build).
