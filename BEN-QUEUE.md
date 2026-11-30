# BEN-QUEUE

Open items for Ben, newest first. Each has a proposed default.

## 2026-11-30 — after Phase 0, part one

1. **Push this to GitHub so the Windows + Linux check can run.** (Blocked
   on you.) This session had no GitHub repo attached, so the workflow in
   `.github/workflows/determinism.yml` has never run. Everything passes on
   Linux; Windows is untested. Default: create the private `deco-fleet`
   repo, unzip this into it, `git push`. The Actions tab then shows three
   jobs; the last one, "Windows == Linux", is the answer.

2. **Run the benchmark on your Ryzen 5 2600.** (Blocked on you.) The
   numbers in the session note came from a 2-core cloud Xeon, not your
   desktop, which is the minimum-spec machine the design budgets against.
   Default: in the repo folder run
   `cargo run --release -p headless -- bench` and paste the three lines
   back. It takes under a minute once built.

3. **License file.** No LICENSE was added; it is on your decisions list.
   Default if you say nothing: GPL-3.0 for code, added when you confirm.

4. **Optional outside review.** DESIGN.md suggests a lockstep-netcode
   developer review the Phase 0 design before Phase 1 builds on it. Part
   one is now small enough to read in an hour (about 1,700 lines in
   `sim/`). Default: wait until part two (networking) exists, review both.
