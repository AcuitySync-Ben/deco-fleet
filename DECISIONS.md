# DECISIONS

Dated log of engineering decisions and placeholder numbers. Newest first.
Fable decides these alone (see DESIGN.md, "Working rules for Fable").
Anything a player would notice goes to BEN-QUEUE.md instead.

## 2026-12-03 — Third two-computer test: every stall is a dead link

**Result** (build 41827eb on both, desktop host, laptop joiner, home
network): not completed together. In sync for 271 s with five stalls,
then contact was lost for more than 10 s. Each machine replaced the other
with an AI admiral. The desktop then received the laptop's notice and
stopped (dropped at tick 5446); the laptop finished alone. Neither
printed "in sync".

**The waits line up with ping, every time.** Four stalls, near 56, 83,
175 and 194 s of match time: in each, both machines report a ping of 2.8
to 5.8 s in the same 5 s window (4.2/3.2, 2.8/2.8, 3.8/3.7, 5.8/5.8 s,
host/laptop). A fifth at 226 s is small (0.2 and 0.5 s). Outside the
stalls the worst ping in a window is 4 to 77 ms. So during a stall
nothing crossed on the game's connection; the lockstep logic was not
idling on a healthy link.

**What this does not settle.** The ping rides the same QUIC connection as
the game. A dead network and a transport stuck inside our own program
look the same in these logs. Cause still not established.

**Reproduced on purpose.** Two copies on one Linux machine, with a
packet-drop rule between them for a set time (`tools/blackout.py`; needs
root and iptables). Cut in both directions, one run each:

| Link cut for | Match waited |
| --- | --- |
| 0.5 s | 0.4 s |
| 1 s | 0.9 s |
| 2 s | 2.0 s |
| 3 s | 3.5 s |
| 4.2 s | 4.1 s |
| 5 s | 9.4 s |
| 8.3 s | never recovered: match broken |

The wait after a cut varies from run to run: three runs with a 5 s cut
waited 5.2, 7.9 and 9.4 s. Output is in
`captures/2026-12-03-cut-link.txt`.

What the runs show:

1. The log pattern is the one in Ben's logs: a line with a wait and a
   quiet ping, then a line with a ping of several seconds, the same value
   on both machines. A cut in one direction only gives the same numbers
   on both machines as a cut in both, so ping cannot show direction.
2. Recovery can be late. The transport resends on a timer that doubles
   each time nothing gets through, so when the link returns the match
   sits until the next retry. A 5 s cut cost up to 9.4 s.
3. A cut of 8.3 s, shorter than the 10 s silence rule, ended the match:
   no retry landed before the rule fired. The QUIC connection's idle
   limit is also 10 s (libp2p-quic default), so the connection closes at
   the moment players are replaced and whatever was in flight on it is
   lost, including the notice telling a player it was replaced.
4. After a long cut the outcome is a race. Seen three ways: host yields
   (Ben's run and one run here), joiner yields (two runs here), both
   finish alone with different results (two runs here). Every machine reported it honestly
   ("dropped" or "FINISHED ALONE"); none claimed to be in sync.

**A risk found by reading the code, not yet shown in the lab.** Since the
sleep fix, news of your own replacement is taken from anyone. A machine
that was cut off, made itself hub and replaced everybody can, once its
link returns, deliver those notices, and each machine that receives one
obeys. In a 16-machine match one bad link could knock out the healthy
majority. This belongs with the partition rule (known limit): the side
that kept most of the machines must win, and a cut-off machine must
yield. Not changed in this round. An engineering call, so there is no
question for Ben in it.

**"Waited" under-read on Windows.** It counted loop passes at 10 ms each.
On Windows the passes come about every 15 to 16 ms (the default Windows
timer tick): in a 5 s window with no progress the old build printed
3,140 to 3,300 ms. Ben's 18.3 s of waiting was about 28 s. It is now
counted in real milliseconds (`Stats::stalled_ms`): each waiting pass
counts for the time since the pass before it, at most one tick (50 ms).
The lab still counts frames, which are exactly 10 ms there, so lab output
is unchanged. Side effect
not yet addressed: the 10 ms game loop and the hub's 20 ms batch both run
about half again slower on Windows than intended.

**Seen and not explained:** on Ben's network the worst ping per window
clusters near 15, 24 and 30 ms, where a home network should give a few
ms. The plain ping below will show whether the extra is in the network
or in our transport.

**Change: plain-link probe** (`p2p/src/probe.rs`). Each machine opens one
ordinary UDP socket on its own thread: no libp2p, no QUIC, no async
runtime. The host's is on the game port plus 2 (47802 by default);
joiners send to it from any port. Ten numbered packets a second each
way, each answered at once (so about twenty small packets a second each
way between the host and each joiner). Every progress line now shows,
for that socket, the plain ping, the longest silence and the packets
lost; RESULT carries the totals. How to read the next log:

- silence on both machines during a stall, with packets lost: the
  network between them (or one machine's network stack) was dead;
- silence on one machine only, with packets lost there: dead in one
  direction, toward that machine;
- silence with nothing lost: the packets came late in a bunch. Either
  something on the way held them (a Wi-Fi access point does this for a
  sleeping radio), or that machine itself stalled; `froze` only catches
  stalls over 2 s, so compare with the other machine;
- no silence while the game's ping spikes: the network was fine and the
  fault is in our transport.

The first, second and fourth were produced here with cuts of each kind
and read correctly; the third has not been produced. Packets are taken
only from machines in the match: the right player number, from the
address that player's game connection came from (for the host, from any
address it listed for itself). A player the match has replaced is no
longer counted, so a machine left playing alone prints "n/a (the others
were replaced)". The probe keeps asking a replaced player for a minute,
and prints a note if it hears it again with how long it had been silent:
that is the true length of the outage on the plain link. No note does
not mean the link stayed down: it means nothing was heard within the
minute, or the other program had already stopped. Limits: it
works only where a joiner reaches the host directly at the address on
its invite (same network using the home address, or port 47802 forwarded
as well); otherwise it prints "n/a". IPv4 only, like the rest of the
transport so far. Joiner-to-joiner paths are not measured. Nothing in
the match depends on it. No new dependency; it is a
new connection, so it is listed in BEN-QUEUE.md.

**Also new in the output.** A note when a connection to another machine
closes or opens mid-match (QUIC or TCP, direct or relayed), stamped with
both the match's seconds and real seconds, since the match's own clock
stands still during a stall. An incoming relayed connection was being
counted as direct (`relayed_peers` and the "through a relay" wording);
the node now asks the connection itself. RESULT gains
`froze` (times this program found it had been frozen), `conn_lost` and
the plain-link totals.

**Left alone on purpose** while the cause is open: retry timing, the two
10 s limits, the partition rule. If the probe says "network": inputs as
datagrams with our own redundancy (recovery the instant the link
returns), a connection idle limit longer than the silence rule, and the
partition rule. If it says "transport": hunt it there first.

## 2026-12-03 — Second two-computer test: in sync, with stalls

**Result** (build 36c08bc, desktop host, laptop joiner, home network):
both machines finished with the same final hash and confirmed each other.
No drop, no desync. First full pass between two real computers.

**But** both waited about 19.5 s in total, in bursts near 63 s, 124 to
131 s and 234 to 255 s. The host's order delay climbed to 250 to 300 ms
and stayed there for about two minutes; the laptop's stayed near 100 ms.
So the laptop was waiting on the host's inputs: the slow direction was
toward the laptop. Cause not established. Best guess: the laptop's Wi-Fi
(power saving holds incoming packets at the access point; background
scans stall the radio). The protocol did what it should, trading delay
for staying in sync.

**Change:** `deco-net` now measures round-trip time to each peer once a
second (libp2p ping) and prints the worst of the last 5 s and the time
spent waiting in that interval on every progress line, plus mean and
worst ping in the RESULT line. The next log will show whether stalls line
up with ping spikes.

## 2026-12-03 — First two-computer test, and the sleep fix

**Ben's test** (desktop host, laptop joiner, home network, part-two
build): 185 seconds in sync at 100 ms delay, direct connection, no
desync. Then the laptop went to sleep. The host replaced it with an AI
admiral after 10 s, correctly. The laptop woke, saw 10 s of silence that
was really its own, declared itself hub, replaced the host, and played on
alone. Both printed "finished in sync" with different final hashes: a
split. This is the partition case listed as a known limit; a sleeping
laptop makes it common, so it is fixed now.

**Fix 1: a frozen machine listens before judging.** If more than 2 s
pass between loop passes, the program was frozen. It resets its silence
timers and waits a full silence period for news before dropping anyone.

**Fix 2: news of your own replacement is taken from anyone,** even if you
believe you are the hub.

**Fix 3: results say who agreed.** Each machine counts the others whose
final hash matched its own (`confirmed_by` in the RESULT line). A machine
that finishes with nobody confirming says "FINISHED ALONE" and exits with
an error instead of "OK".

**Lab.** Scenarios can now freeze a machine for a while. Three new tests
(joiner sleeps, hub sleeps, short sleep survived) and the fuzzer freezes
a machine in a third of its cases; 4,000 cases pass. One accepted
outcome: if the hub sleeps while other machines die, an awake machine can
be cut off and dropped. It ends cleanly (no false "in sync").

**Keep awake** (Ben's request). On Windows `deco-net` asks the system not
to idle-sleep or blank the screen while it runs (`SetThreadExecutionState`,
one small `unsafe` call in the `p2p` crate; the simulation crate still
forbids `unsafe`). It cannot stop a lid close or the power button. Mac
and Linux: not yet. The game client will need the same.

**Also learned:** Ben's router reported no UPnP gateway. Hosting from his
house for someone on another network will need UPnP turned on in the
router, a forwarded port, or the other person hosting. See BEN-QUEUE.md.

## 2026-12-03 — The battle space is three-dimensional

**Ben's decision** (a rule a player would notice, so his to make): full 3D
battles, weighted flight (inertia and a top speed, not Newtonian). The
aim is live skill in position and facing, not only who built the bigger
fleet. This replaces the design guide's "battle plane with three altitude
bands"; DESIGN.md and the source doc are updated. The in-world reason for
a top speed is Ben's to write (placeholder left in DESIGN.md).

**Part two result.** Pushed by Ben on 2026-12-03. Actions run 47127235982:
both suites, "Windows == Linux" and the release job green. On Ben's
Ryzen 5 2600 (2D core): 300 ships with 3,106 projectiles, mean 0.29 ms
per tick, worst 0.74 ms, against the 5 ms budget; local 4-copy match in
sync with the same final hash as the Linux run.

**What changed in the core.** `Vec2` is gone; everything is `Vec3` (z is
up). Facing is yaw (free) plus pitch (limited to about 80 degrees so yaw
stays defined). Ships steer the bow toward a destination in bearing and
elevation, each at most the turn rate per tick, and thrust along the bow.
Hull collision and the swept projectile test are the same maths with a
third coordinate. Gunnery aims in bearing and elevation with independent
random error in each.

**Firing arcs** (new, minimal): a class fires only at targets within an
angle of its bow (`arc_cos`). Flagships cannot fire into the 60 degrees
dead astern; escorts fire into the forward half only. Placeholder
numbers. This is what makes facing matter.

**No roll yet.** Hulls keep their keels level. Roll, and with it distinct
upper and lower arcs, belongs with the real ship rules in Phase 1.

**Battle space.** A box: the standard map is 8,000 by 8,000 wide and
2,000 tall (`map_half_z` 1000, placeholder). Fleets start spread through
the middle half of the height.

**Broad phase stays 2D on purpose.** The grid sorts ships into vertical
columns by x and y; exact tests are 3D. Fleets spread far wider than
tall, so columns stay sparse, and a true 3D grid for the largest map
would be millions of cells rebuilt twice a tick. Revisit if battle
spaces get tall.

**Versions.** Ruleset 1, record format 1, network protocol 1. Old records
and old builds are refused, not misread. All four records and both golden
files regenerated; the unoptimised build and two fuzz runs agree with
them. Cross-platform proof for the 3D core comes from the next CI run.

**Cost** (cloud VM, same machine as before): 300 ships with 3,100
projectiles went from 0.22 to 0.28 ms per tick; 1,000 ships with 3,400
projectiles from 0.69 to 1.6 ms (the arc test takes a square root per
candidate target; not optimised).

**Not affected:** the lockstep protocol, link layer and transport. They
carry orders and never look inside them.

## 2026-12-02 — Phase 0, part two: lockstep networking

**Part one result.** Pushed by Ben on 2026-12-02. GitHub Actions run
46924305149: Linux suite, Windows suite and "Windows == Linux" all green.
Every record hash and all 10,000 fuzz matches are identical on both
operating systems.

**Where this ran.** Same cloud Linux workspace. Real-socket tests ran
between processes on one machine (loopback). Nothing here has crossed a
real home router yet; that is the test Ben and his friends run.

**New crates.** `lockstep/`: the protocol as a pure state machine, the
link layer, and the simulated network lab; depends only on `sim`. `p2p/`:
the libp2p transport, `deco-net` (host, join, local) and `relay-node`.

**The protocol is sans-IO.** `Peer` is handed messages and the time and
hands back messages. It never touches a socket or a clock. The same code
runs over libp2p and inside the lab, so everything the lab proves holds
for the real client except the transport itself.

**Inputs.** Every player writes one input per tick, `delay` ticks ahead of
the clock (2 to 6 ticks, 100 to 300 ms). A tick runs when every live
player's input for it has arrived. Inputs follow the clock, not the
simulation, so a machine catching up after a slow packet still sends on
time.

**Common pace.** A machine that has to wait for an input slows its own
clock by the time waited. All machines settle on the pace of the latest
one, and nobody sprints to catch up after a long wait.

**Delay adaptation.** Each second every machine reports, per player, how
early that player's inputs arrived, or how long it had to wait for them.
A player raises its delay when someone waited 20 ms or more on it in two
of the last three seconds, and lowers it after eight seconds in which its
inputs reached everyone at least two ticks early. One late second is
treated as a hitch, not a reason to slow every order.

**Hub.** Star topology: everyone sends to the hub, the hub forwards. The
host is the first hub (DESIGN.md says the best-connected machine; choosing
by measurement comes with the lobby in Phase 2). The hub batches forwards
into one packet per neighbour per 20 ms.

**AI takeover.** The hub replaces a player silent for 10 seconds, from the
first tick for which nobody holds that player's input. The takeover is a
new order kind in the simulation (`Takeover`), so it is in the match
record and a record alone replays a match with dropouts. The network
layer accepts takeovers from the hub only, never from a player's input.

**Hub failure.** After 10 s of hub silence everyone moves to the lowest
numbered live player and sends it everything recent they hold. The new
hub merges that, levels everyone, waits up to 5 s for stragglers, then
hands the dead hub's seat to an AI admiral. If the successor is dead too,
the next one is tried.

**Link layer.** The transport is reliable, but on one ordered stream a
lost packet stalls everything behind it, and in lockstep one late input
stalls every machine. So each link uses 4 independent streams in rotation
and every packet repeats the previous two packets' messages. A lost
packet costs one packet interval instead of a retransmission timeout.
The protocol accepts messages in any order. This change took the
simulated 16-machine match from 24% slow with delay pinned at 300 ms to
full speed with about 2.7 s of waiting in 30 minutes.

**Wire format.** Own binary encoding, `PROTO_VERSION` 0, not frozen.
Inputs travel as runs of consecutive ticks per player; an empty input is
one byte. State hashes travel as their first 16 bytes. Unsigned: any peer
could forge another's input in a resync. Signatures arrive in Phase 2.

**Transport.** rust-libp2p 0.57: QUIC first, TCP with Noise and Yamux as
fallback, relay client, relay server on every node (DESIGN.md: any
reachable player relays), DCUtR hole punching, identify, ping, and
`libp2p-stream` for raw streams. At match start every machine connects to
every other, directly or through the host's relay, so a hub change finds
connections already open. Player relays have the stock per-circuit limits
(2 minutes, 128 KiB) lifted.

**UPnP is on** (`libp2p` feature `upnp`). It asks the home router to open
the host's port, which is what lets a friend on another network join
with no relay and no router setup. It talks to the local router only. It
is a dependency that opens a network connection, so it is also listed in
BEN-QUEUE.md; default is to keep it.

**AutoNAT, Kademlia, Mainline DHT: not yet.** No discovery in Phase 0;
people join by invite address. These arrive with lobbies in Phase 2.

**Sim version stays 0.** `Takeover` changes the ruleset, but nothing is
released and the number starts counting at the first tagged build. The
part-one golden hashes are unchanged, which shows existing behaviour was
not disturbed.

**Tests added.** 10 lab tests including a fuzzer (300 random networks with
random machine deaths per run; 3,000 run locally) and hostile-input
checks; link-layer tests; CI now also runs the lab and two real-socket
matches (one killing the hub) on Windows and Linux, and compares the lab
output across the two.

**Windows build.** On every push to main that passes, CI publishes a
rolling pre-release `phase0-test` with a zip of the three programs and
double-click launchers. Nobody needs Rust or a terminal to run the tests.

**Known limits, accepted for Phase 0.**
- Network partitions (two groups that can each still talk internally) are
  not handled; one side will be dropped or stall.
- A machine that reaches the new hub more than 5 s late after a hub death
  is dropped rather than merged.
- Hub upload with 16 machines is about 0.7 Mbit/s in the lab. Fine for
  cable and fibre, too much for a slow DSL uplink. Not yet optimised.
- If path latency through the hub exceeds 300 ms the match runs slower
  than real time instead of failing.
- Hole punching failed between two processes on one machine (stayed on
  the relay, match completed). Whether it works across real routers is
  unknown until tested.

**Placeholder numbers** (`lockstep/src/peer.rs`, `link.rs`): silence
before takeover 10 s (from DESIGN.md); resync wait 5 s; heartbeat 250 ms;
catch-up at most 4 ticks per loop pass; 4 streams per link; redundancy 2
packets; hub batch 20 ms; default port 47800 (relay 47801).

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
