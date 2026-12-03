# JOURNAL

One dated entry per work session, newest first. Written by the `scribe` agent at the end of each session.

## 2026-12-03 — Plain-network probe and true wait times

**Commits:** 41827eb..6df9cde (the journal entry itself is committed after these).

**What changed**
- Two agent files added (reviewer and scribe), and DESIGN.md now says when each runs. Merged into main.
- The game now sends a small separate test signal between computers in a match. It shows whether the network itself went quiet or the game's own connection did. Each progress line shows its result.
- "Waited" is now counted in real milliseconds. The old count was too low on Windows.
- The log now notes when a connection to another computer closes or opens during a match.
- A new tool (`tools/blackout.py`) cuts the link between two copies of the game on this machine for a set time, to reproduce stalls.

**Two-computer test 3** (build 41827eb, desktop hosting, laptop joining, home network): not finished together. Five stalls, each matching a multi-second ping on both machines. Then the connection was lost for over 10 seconds, each machine replaced the other, and the desktop stopped while the laptop finished alone.

**Reproduced here:** a cut of 8.3 seconds ended the match. Shorter cuts recovered, but the wait could be up to about twice the length of the cut. Output is in `captures/2026-12-03-cut-link.txt`.

**Tests**
- On the cloud Linux machine, for 6df9cde: all Rust tests passed, the saved game record check passed, and local four-copy matches passed (normal, one player stopped, host stopped). Game results and the lab output are unchanged.
- Windows and the Windows-versus-Linux comparison for 6df9cde have not run yet. CI runs them after the push.
- CI for b4caf5c (Actions run 47155754625) passed on Linux and Windows and the release job passed. The rolling test build `phase0-test` was rebuilt from b4caf5c.

**Review:** the reviewer made three passes over the probe change (9, 4 and 1 findings). None blocked the change, and all were fixed.

**Still open**
- Whether the stalls come from Ben's home network or from the program. The next two-computer test on the new build should answer this.
- A cut of about 8 seconds or more ends a two-computer match.
- Recovery after a cut can take up to about twice the length of the cut.
- If a cut-off machine comes back, the replacement notices it sends are still obeyed by whoever receives them.
- On Windows the game loop runs every 15 to 16 ms instead of every 10 ms.
- Pings of 15 to 30 ms on Ben's network are not yet explained.
