# Deco Fleet Game — Design Guide for Fable

Nov 29, 2026 · @Ben

## Timeline at a glance

About two years to 1.0 at 8 hours a week of Ben's time. The first real battle between PCs comes around month 5, and the closed alpha with clans and juggernauts around month 11. At 4 hours a week, every date roughly doubles.

&#91;embedded content: build timeline · 7 phases, 3 milestones\]

Local mode runs alongside the alpha because it waits on Ben's writing, not on code.

Fable compresses the code, not the parts only people can do: Ben's art direction and sound, his campaign writing, tests on real machines across real networks, and recruiting players. Those set the pace.

For scale: before coding agents, ambitious solo games took years. Fez took almost 6 and Cave Story more than 5 ([Tim Soret](https://medium.com/@timsoret/why-do-independent-game-developers-take-so-long-to-make-games-661f98433411)). With agents, Simon Willison's browser RTS took about three months and 321 agent commits ([Willison](https://simonwillison.net/2026/Oct/20/battledrones/)). A 104,000-line AI-coded game took 178 coding days, with every piece of art and audio made by people ([project page](https://web3dev1337.github.io/epic-survivors-architecture)). This plan is bigger than either.

Phase 0 is the gate. Lockstep over home internet is proven at far larger scale than this game needs; what's new is running it with no server, on freshly written code, so that gets tested first.

## Vision and pillars

A free fleet-combat game that nobody can turn off. Clans spend months building art deco juggernauts, any battle can destroy one for good, and the game keeps the record. The combat feel comes from Fractured Space, the stakes from EVE Online, the look from monumental art deco.

Working title: none yet. Ben names the game; until he does, the repo is `deco-fleet`.

1. **Nothing can turn it off.** No game server, account server or backend. Any two people with a copy can find each other and play. Test: the game works with every machine the project owns unplugged.
2. **Loss is permanent.** A destroyed juggernaut never comes back, and anyone can verify that it died. Test: no code path restores a dead hull.
3. **Weight over speed.** Players are admirals commanding a flagship and its escorts, not pilots. Ships are slow, heavy and hard to turn, as reviewers described Fractured Space's capital ships ([Sound & Vision](https://www.soundandvision.com/content/fractured-space-preview)). Test: a battle reads as a naval engagement, not a dogfight.
4. **The game writes its own history.** Every battle is a signed record that can be replayed, and the chronicle turns those records into history people read. Test: any battle can be replayed years later from its record.
5. **Monumental art deco.** Ships, interface and chronicle pages share one deco language: severe, symmetrical, vertical, made of fine materials. Test: a screenshot with the HUD hidden is recognizably this game.

Out of scope for good: monetization, crypto or tradable tokens with cash value, cash prizes, accounts, telemetry.

## Working rules for Fable

Fable writes the code, tools and tests. Ben owns everything a player sees, hears or reads.

**Fable decides on its own**

- Code structure, libraries within the stack below, tests, file layout, performance work.
- Placeholder tuning numbers while prototyping, each one logged in `DECISIONS.md`.

**Fable asks Ben first** (in one batched list, with a proposed default for each question)

- Any change a player would notice: look, sound, pacing, controls, rules.
- Any new dependency that opens a network connection.
- Any change to the match-record or hull-recipe formats after Phase 2. From then on those formats are permanent history.

**Fable never**

- Writes player-facing prose: story, lore, ship and clan names, chronicle templates, flavor text. It leaves marked placeholders such as `[[BEN: name for the central sector]]`.
- Adds a server, account, login, telemetry, analytics, crash uploader or update check.
- Adds anything priced or monetized.
- Uses floating point inside the simulation core.
- Copies art, audio, names, text or recognizable designs from Fractured Space, EVE Online, Homeworld or any other game. Mechanics may be borrowed; expression may not.
- Ships AI-generated images, models or audio as final assets without Ben's approval.

**How the work runs**

- Repo files: `DESIGN.md` (this guide, exported as Markdown), `DECISIONS.md` (dated log), `BEN-QUEUE.md` (open questions for Ben, newest first).
- Every change to the simulation runs the determinism suite before it merges (see Technical architecture).
- After each change to `sim`, `lockstep` or `p2p`, call the `reviewer` agent; end each session by calling the `scribe` agent.
- Each work session ends with a capture (screenshot or short clip) and a five-line note: what changed, what Ben should look at, what is blocked.
- Each phase ends with a tagged build. Ben plays it on his own PC before the next phase starts.

## Game structure

Players fight fleet battles of 2 to 8 players over P2P. Between battles they build their clan's juggernaut, and offline they play a local campaign that unlocks ship designs. Every number below is a placeholder until Phase 1 playtests set it.

**Battles**

- Standard battles are 8v8, with larger event battles (see Scale). Each player commands a flagship and up to 8 escorts.
- Map structure is borrowed from Fractured Space's Conquest mode, which split space into two flank sectors, a central sector and a home sector per team, with mining stations that unlocked team power boosts ([PC Gamer](https://www.pcgamer.com/fractured-space-review/)). Ours: flank sectors hold stations that pay out in-match upgrades; the central sector holds a periodic high-value objective; each home sector holds an anchor station.
- Win: destroy the enemy anchor, or hold more stations when time runs out. Target match length 25 to 40 minutes.
- Movement is fully three-dimensional (Ben, Dec 3 2026): ships manoeuvre, face and fire in x, y and z, so position and facing are live skill, not only fleet build. Flight is weighted, not Newtonian: heavy hulls with inertia and a top speed, so a battle reads as a naval engagement. [[BEN: in-world reason ships have a top speed]]
- Control is by admiral orders: move, formation, focus fire, hold, withdraw. Open question for Ben: whether the flagship can also be steered directly, for Fractured Space's third-person feel.
- No fog of war; every ship is visible to both sides. In a lockstep game every client holds the full state, so hidden information can't be protected anyway (see Failure modes). Tactics come from position, timing and commitment, as in a line-of-battle naval fight.
- A player who drops is replaced by an AI admiral, and the match still counts.

**Clans and juggernauts**

- A clan is a charter signed by its founders, with officers who sign clan actions.
- A clan builds one juggernaut at a time, tier by tier. Each tier costs materials earned in verified battles against players outside the clan.
- A juggernaut fights only in Siege battles: attackers must destroy it, defenders must break the attack or outlast the clock.
- Growth requires risk. From tier 4 up, the next tier can be added only after the juggernaut survives a Siege at its current tier. A clan cannot shelter a juggernaut and still grow it.
- Destruction is permanent. The wreck becomes a monument in the chronicle, and every hull that fought on the winning side carries a permanent mark of the kill.
- After a loss, the clan can start a new juggernaut at tier 1.

**Local mode (single player, offline)**

- Campaign: a story Ben writes, which also teaches the game.
- Trading: a local economy with NPC markets.
- Home port: a port the player builds and decorates.
- Rule: knowledge is local, matter is earned in battle. Local play unlocks blueprints (designs and doctrines) and cosmetics, never materials. Cheating offline then gains nothing that counts online.

**Customization**

- Blueprints are sidegrades: hull variants, weapon fits and doctrines that trade one strength for another. A veteran fleet has more options, not more power, so farming can buy flexibility but never wins.

## Progression and permanence with no server

Every player and clan carries its own signed history, and any peer can check it before a match starts. Nobody holds a master copy.

**Identity**

- A player is an Ed25519 key pair made on first launch; the public key is the player ID.
- Making an identity costs a one-time, memory-hard proof of work of about 10 minutes on the minimum-spec PC. Mass-producing fake identities is then slow.
- The key is backed up as a printable recovery phrase. There is no recovery service: lose the phrase, lose the history.

**Match records**

- Before a match, every participant signs a header: ruleset version, random seed, participants, fleets (hull recipes) and, in a Siege, the juggernaut at stake.
- During the match, each player signs a checkpoint of their own orders every 10 seconds, as a hash chain.
- After the match, everyone signs the result: final state hash and outcome.
- A player who quits can't erase the result. Their signed checkpoints and everyone else's orders replay to the same outcome.
- A record holds orders only, never state, so it stays small enough to keep forever. Anyone can verify one by replaying it on its ruleset version.

**Player chains**

- A player's history is an append-only chain. Each entry (match reference, material grant, blueprint unlock, trade) is signed and points to the hash of the entry before it.
- Two entries that claim the same predecessor are a fork, which proves tampering. Peers that see a fork refuse that identity.

**Materials**

- Materials, which hulls and juggernauts are built from, come only from verified match records. The grant is a fixed function of the record, so anyone can recompute what each participant earned.
- Anti-farming rules:
  - Only matches against players outside your clan earn juggernaut materials.
  - An opponent counts in full only if its identity is at least 14 days old and has played at least 10 distinct opponents.
  - Repeat matches against the same opponents in a short window pay less each time.
- The limit: these rules make farming slow and costly, not impossible. No serverless design can prove an opponent is a separate, real person. Sidegrade-only progression keeps farming's payoff small.

**Clan chains**

- A clan has its own key, a charter signed by its founders, and its own chain: members, contributions, juggernaut tiers, Sieges.
- Clan actions such as adding a tier or accepting a Siege need a majority of officers' signatures (start at 2 of 3).

**Hull recipes**

- A hull's shape is a fixed function of its chain: class, blueprint, tiers, marks. The same history always yields the same ship. See Art direction.

**Death certificates**

- The match record of a juggernaut's destruction is its death certificate. The winners publish it to the DHT under the juggernaut's ID.
- Before any Siege, peers look up that ID. A valid certificate means the hull is dead, and the match is refused.
- The losing clan can't hide the death by refusing to sign: its own signed orders replay to the destruction.
- A clan can abandon its key and start over, but it throws away its history, marks and standing. That is the price.

**Ruleset versions**

- The simulation version is part of every record. Lockstep replays usually stop working once a game is patched ([Game Developer](https://www.gamedeveloper.com/design/opinion-synchronous-rts-engines-and-a-tale-of-desyncs)), so each release ships every earlier simulation core. Old records keep verifying, and old battles keep replaying.
- Ben signs official rulesets with his own key, and peers play together only on the same ruleset. If Ben ever stops, the community can fork under a new key and nothing breaks.

**Later, after 1.0**

- Trades between players: two-party signed transfers on both chains, where a double spend shows up as a fork. Deferred until there are enough players for fork gossip to reach most peers.
- Community leagues: anyone may run a ranked league that vouches for its members. Never required to play.

## Technical architecture

Three layers: a deterministic simulation core in Rust decides everything, Godot only draws it, and a P2P layer only moves orders and records.

&#91;embedded content: architecture · 4 parts per copy, 3 outside\]

Every copy of the game runs the whole stack. The only things outside it are other players and interchangeable volunteers.

**Simulation core** (Rust crate `sim`)

- Fixed-point math only: no floats anywhere in the simulation, and trig from lookup tables. Frontier's team, shipping a lockstep RTS on four platforms, concluded: take the performance hit and use fixed point ([GDC 2024](https://media.gdcvault.com/gdc2024/Slides/GDC+slide+presentations/Pollard_Bradley_CrossPlatformDeterminism+2024-03-26+09.34.19.pdf)). Simon Willison's agent-built RTS desynced because browsers returned slightly different sin and cos results ([Willison](https://simonwillison.net/2026/Oct/20/battledrones/)).
- 20 ticks per second. The renderer interpolates between ticks at the display rate.
- One seeded random generator per subsystem, all derived from the match seed. No clock reads, no hash-map iteration order, no uninitialized memory, no unordered threading.
- Collision uses spheres and capsules derived from the hull recipe, never render meshes.
- Budget: 300 hulls and 3,000 projectiles in under 5 ms per tick on the minimum-spec CPU. Measure it in Phase 0.
- A headless binary replays any record and prints its state hashes. CI, verification and replays all use it.

**Lockstep protocol**

- Each peer sends its orders for tick N + d to every other peer, and tick N runs only once all orders for N have arrived. The input delay d adapts between 2 and 6 ticks (100 to 300 ms). Slow, heavy ships hide that delay: weight and netcode want the same thing.
- Peers exchange a state hash every 20 ticks. A mismatch is a bug: stop, save both states and the record, report.
- Star through a player hub: every peer connects to one hub peer, the best-connected machine in the match, which forwards orders. If the hub drops, the next-best peer takes over. Established lockstep engines relay orders through a server; here a player plays that role, so no server is needed.
- A peer silent for 10 seconds is replaced by an AI admiral. The AI is part of the simulation and runs identically on every peer.

**Networking** (rust-libp2p)

- QUIC transport, AutoNAT to detect reachability, circuit relay v2 for peers that can't connect directly, DCUtR to upgrade relayed connections to direct ones.
- Expect relays to carry part of every season. In the largest measurement so far, 4.4 million attempts across 85,000+ networks, hole punching succeeded about 70% of the time (±7.1%) once a relay was in place ([Trautwein et al.](https://arxiv.org/abs/2604.12484)). By NAT type, ProbeLab measured 82.9% for port-restricted cone NATs and 39.7% for symmetric NATs, a figure the author doubts ([ProbeLab](https://probelab.io/blog/can-libp2p-punch-through-nats/)).
- Relays: any publicly reachable player relays automatically, within a bandwidth cap. A small `relay-node` binary lets any volunteer run one on a Raspberry Pi or a cheap VPS. The game depends on no particular relay.
- Discovery: libp2p Kademlia among game peers, bootstrapped in this order: (1) peers cached from earlier sessions; (2) volunteer bootstrap nodes compiled into the build; (3) BitTorrent's Mainline DHT, around 10 million nodes, through BEP 44 signed records, the method Pkarr uses ([Pubky](https://pubky.org/explore/technologies/mainline-dht/)). Path 3 needs nobody in the project to run anything.
- Lobbies are signed DHT records that expire quickly. Private matches use invite codes.
- Death certificates and fork proofs spread by gossip and are stored in the DHT under the subject's ID.

**Records and storage**

- Ed25519 signatures, BLAKE3 hashes, deterministic CBOR encoding with versioned schemas.
- Record formats freeze at the end of Phase 2. After that, only new versions are added.
- Each player keeps a local SQLite file: chains, records, cached peers.

**Client** (Godot 4.6 or later, with godot-rust)

- Godot draws; the simulation decides. Godot never changes simulation state.
- godot-rust bridges the Rust core into Godot; v0.4 shipped in September 2025 ([godot-rust](https://godot-rust.github.io/dev/september-2025-update)).
- Why Godot over Unreal: Godot saves scenes as text files that are human-readable and easy to version-control ([Godot docs](https://docs.godotengine.org/en/4.5/engine_details/file_formats/tscn.html)), so Fable can read and edit them directly. Unreal keeps assets in binary files. Godot's MIT license also suits a game meant to outlive its makers.
- Hull meshes are generated from recipes at load and cached (see Art direction).
- Performance target: 1080p at 60 fps on a Ryzen 5 2600 with an RTX 2060 Super. Ben's desktop is the minimum-spec machine.

**Testing**

- Determinism suite: the same record replayed 100 times gives identical hashes; the same record gives identical hashes on Windows and Linux CI runners; a fuzzer plays 10,000 random-order matches and compares hashes across runs.
- Network lab: simulated latency, loss and jitter between local processes, then real tests across Ben's desktop, his laptop and a third machine on another network.
- Balance: thousands of AI-vs-AI matches per tuning pass. Willison's agents ran more than 1,200 simulated matches to rebalance units ([Willison](https://simonwillison.net/2026/Oct/20/battledrones/)).

**Distribution and license**

- Free builds on itch.io and GitHub Releases; Steam optional. No launcher and no updater.
- Default license, Ben's call: code under GPL-3.0, art and audio under CC BY-NC-SA 4.0. Open code is what makes pillar 1 true: anyone can rebuild the game from source.

## Scale: how big a battle can get

The design has no hard limit. Three things cap a battle, and the network is the least of them.

| Limit | What sets it | Where it lands |
| --- | --- | --- |
| Network | Lockstep sends orders, not state, so bandwidth tracks the size of the orders, not the number of ships ([Gaffer on Games](https://gafferongames.com/post/deterministic_lockstep/)) | Not the bottleneck |
| CPU | Every machine simulates every ship, so the slowest PC in the match sets the ceiling | Measured in Phase 0 on Ben's Ryzen 5 2600 |
| Latency | Order delay follows the worst connection in the match. One engine's design notes say the slowest player dominates beyond about 8 players ([Iron Curtain](https://iron-curtain-engine.github.io/iron-curtain-design-docs/netcode/multiplayer-scaling.html)) | Grows with player count; slow, heavy ships hide more of it |

What's been done: Beyond All Reason ran an event with a theoretical limit of 160 players and 15,000 units, and fought battles with more than 110 players and 10,000 units ([PC Gamer](https://pcgamer.com/games/strategy/over-110-players-and-10-000-units-clash-as-this-free-rts-celebrates-its-growing-multiplayer-scene-with-some-of-the-biggest-multiplayer-battles-ever-fought)). Its normal cap is lower so players with older hardware aren't shut out ([Mein-MMO](https://mein-mmo.de/beyond-all-reason-schlacht-mit-110-spieler-und-10-000-einheiten/)).

Targets for this game, estimates until Phase 0 measures them:

- Standard: 8v8, 16 players, up to about 300 hulls.
- Event battles for clan wars: 32 or more players and about 1,000 hulls, with a higher minimum spec for that mode only.
- Gravitas needs hundreds of big ships, not tens of thousands of small units, so this game sits well inside what lockstep has already shown.

## Art direction: the parametric deco kit

Every ship is built in code from a small kit of art deco forms. Fable generates the fleet; Ben directs it by tuning, not by modeling.

Why code instead of AI-generated models: 2026 generators still tend to produce meshes of 500,000+ triangles with no usable edge flow ([Level Up Coding](https://levelup.gitconnected.com/building-game-ready-3d-assets-fast-the-best-ai-generators-for-production-workflows-in-2026-f1f725ff5df0)) and struggle with game-ready topology without cleanup ([Tripo](https://www.tripo3d.ai/blog/why-ai-3d-models-look-bad)). Deco is geometric (setbacks, fluting, chevrons, sunbursts), which is exactly what code builds cleanly. A coded hull can also be a function of its history.

**Silhouette by rank**

- Escorts: streamline moderne. Long, low and horizontal, with rounded noses and triple speed lines.
- Flagships: ocean-liner massing. A long hull under stepped decks with a tower bridge.
- Juggernauts: setback towers standing upright on the battle plane, a ziggurat skyscraper crowned at full tier. The massing comes from Hugh Ferriss's studies of the 1916 zoning envelope, collected in his 1929 book *The Metropolis of Tomorrow* ([Wikipedia](https://en.wikipedia.org/wiki/The_Metropolis_of_Tomorrow)).

**The kit:** each part is a generator with parameters

- Mass: a block with chamfered or rounded edges.
- Setback: a mass stacked on a mass, inset on every side.
- Fluting: parallel vertical grooves across a face.
- Chevron band: a horizontal band of repeated chevrons.
- Sunburst crown: fins radiating around a spire.
- Speed lines: three parallel horizontal grooves.
- Fins: thin vertical blades in steps.
- Window rows: emissive slots in rows, the ship's floors.
- Engine bank: stepped nozzles behind grilles.

**Grammar**

- Always bilaterally symmetrical.
- Proportions drawn from a short list of ratios Ben sets in the workshop.
- Ornament covers at most a third of any hull's surface. That one rule keeps deco from tipping into kitsch.
- Each juggernaut tier adds exactly one setback and one ornament band, and the top tier completes the crown. A juggernaut's age is readable from its silhouette.
- Each juggernaut kill adds one chevron, in a fixed place, to every hull on the winning side.

**Materials as rank:** blackened steel, brushed steel, brass trim, lacquer panels, figured-wood inlay, gold leaf.

- The wood textures come from scans of real veneers in Ben's shop, so the fleet wears materials no other game has.
- Each clan picks two colors from a fixed lacquer palette that Ben sets.

**Light and space**

- Ferriss's mood: charcoal dark, one strong key light, deep shadow, ships lit from below and from within, volumetric haze in each sector. Mostly monochrome, with gold accents.
- Backgrounds: no busy nebulae. Dark gradients and a few huge shapes, such as a planet's edge or a ring.
- HUD: stepped corners and thin double rules. Typefaces only under the SIL Open Font License.

**Damage and death**

- Damage scorches the gilding off to raw steel, cracks the fluting and darkens window rows.
- A juggernaut dies slowly, over about 45 seconds. Its lights fail floor by floor from the crown down and its setbacks shear away while the battle goes on around it.

**Ben's tool: the Hull Workshop.** Fable builds it in Phase 1: a Godot scene with a slider for every kit parameter, a live preview under game lighting, and saved style presets. This is where Ben art-directs.

**References**

- Direct reference allowed: *The Metropolis of Tomorrow* (1929), public domain in the US since 2025; scan on the [Internet Archive](https://ia601506.us.archive.org/33/items/mettomo00ferr/mettomo00ferr.pdf).
- Style only, never copied: the Chanin Building's setbacks ([Cooper Hewitt](https://www-5.collection.cooperhewitt.org/objects/68766113)), 1930s ocean liners, and Prey's "neo deco" station ([Game Informer](https://gameinformer.com/b/features/archive/2016/12/21/a-deeper-look-at-preys-striking-neo-deco-design.aspx)). A style can't be copyrighted; specific works published after 1930 may still be protected.

## Sound direction

Ben designs and records the sound; Fable builds the system that plays it from the simulation. Until Ben's recordings arrive, Fable uses clearly labeled placeholders.

- **Weight first.** Low engine drones, hull groans when a heavy ship turns, distant fire arriving as a muffled thud, close hits loud. The quiet between engagements is part of the score.
- **Score** (Ben's call). Proposed default: brass choir, low strings and male voices, with Jazz Age harmony slowed to a monumental tempo. Music layers rise and fall with battle intensity, driven by simulation state.
- **Each juggernaut has its own motif**, derived from its hull recipe, so a famous juggernaut is recognizable by ear. Ben writes the source material; Fable builds the derivation.
- **A juggernaut's death:** the score drops out and one sustained voice holds through the collapse. Ben's own tenor is a candidate.
- **Implementation:** Godot audio buses, positional audio with distance low-pass, adaptive music layers. Source files as 48 kHz WAV.
- **Ben delivers:** a sound palette (engines, weapons, hull stress, interface), the motif set and the death lament.

## Build phases, start to finish

Seven phases, each ending in a test that must pass before the next begins. Months count from the day Ben starts, at 8 hours a week of his time.

1. **Phase 0: prove the lockstep** (months 0 to 2)
   - Fable: the fixed-point simulation core, headless replayer, determinism suite in CI, libp2p connections with relay fallback, and a gray-box view with ships as boxes.
   - Ben: lines up three friends on other networks and plays the tests.
   - Exit test: 16 peers on at least 4 home networks play a 30-minute gray-box match with zero desyncs and an order delay of 150 ms or less within the US. The same record verifies on Windows and Linux.
2. **Phase 1: first real battle** (months 2 to 5)
   - Fable: Godot client, admiral controls, AI admiral, the Hull Workshop, deco kit v1 (three escorts, two flagships), first materials and lighting, the Conquest map, and the sound system with placeholders.
   - Ben: art direction in the Workshop, the first sound palette, pacing calls.
   - Exit test: a 2v2 over the internet that Ben judges heavy enough, and that at least three of five outside players want to play again right away.
3. **Phase 2: permanent records** (months 5 to 8)
   - Fable: identities and recovery phrases, signed match records, player chains, materials and blueprints, hull recipes, DHT discovery and lobbies. Record formats freeze at the end.
   - Ben: approves the frozen formats, which Fable explains in plain language.
   - Exit test: an outside machine verifies any match record; every peer refuses a deliberately tampered chain; a fresh install finds a match through the Mainline DHT path alone.
4. **Phase 3: clans and juggernauts** (months 8 to 11)
   - Fable: clan charters and officers, juggernaut tiers, Siege, death certificates and gossip, kill marks, the death sequence.
   - Ben: the juggernaut look, the death sequence and the lament recording.
   - Exit test: two test clans raise juggernauts to tier 3, one dies in a Siege, and no peer anywhere will field it again.
5. **Phase 4: closed alpha** (months 11 to 15)
   - Fable: tuning passes from AI-vs-AI runs and player reports, desync triage, relay measurements.
   - Ben: recruits 20 to 30 players and runs clan nights.
   - Exit test: four straight weeks of clan play with no unexplained desync, and no known exploit that buys a juggernaut tier faster than intended.
6. **Phase 5: local mode** (months 11 to 18, alongside the alpha)
   - Fable: campaign framework, trading economy, home port.
   - Ben: writes the campaign. This phase moves at the speed of his writing.
   - Exit test: a new player finishes the campaign and can then beat the AI admiral 1v1.
7. **Phase 6: chronicle and 1.0** (months 18 to 24)
   - Fable: the chronicle generator built on Ben's templates, deco chronicle pages, a replay browser, guides for volunteer relay and bootstrap operators, release builds.
   - Ben: chronicle templates, the final art and sound pass, the title.
   - Exit test: 1.0 is on itch.io and GitHub, and the game keeps working after every project-run node has been off for a week.

## What's needed

Beyond Fable, the project needs Ben's hours, three PCs on three different networks, about 25 outside players by month 11, and a short list of decisions only Ben can make. Every tool on the list is free.

**People**

- Ben: art director, sound designer, writer, playtest lead. The schedule assumes 8 hours a week.
- Three friends on other home networks for the Phase 0 and Phase 1 tests.
- 20 to 30 alpha players by month 11. Fractured Space's Steam forum still has threads asking for a game like it ([Steam](https://steamcommunity.com/app/310380/discussions/0)), which makes it the first place to recruit.
- Optional: one experienced lockstep-netcode developer to review the Phase 0 design before Phase 1 builds on it.

**Hardware**

- Ben's desktop (Ryzen 5 2600, RTX 2060 Super), which is also the minimum spec. His laptop as the second test machine.
- A third machine on another network, and at least one Intel CPU among the test machines. Fixed point should make CPU vendor irrelevant; the test proves it.
- Optional: a Raspberry Pi or old PC at home as the first volunteer relay and bootstrap node.

**Software and accounts**

- Fable through Claude Code; a GitHub repo with Actions CI on Windows and Linux; Godot 4.6 or later; the Rust toolchain; Blender for inspecting generated meshes; an itch.io account.
- Plan for usage limits on long agent runs. They were a real factor in Willison's build ([Willison](https://simonwillison.net/2026/Oct/20/battledrones/)).

**Decisions only Ben makes**

- [ ] Title.
- [ ] License (default: GPL-3.0 for code, CC BY-NC-SA 4.0 for art and audio).
- [ ] Whether the flagship can be steered directly.
- [ ] Lacquer palette and proportion ratios, set in the Hull Workshop.
- [ ] Score direction.
- [ ] Campaign story and scope.
- [ ] Anti-farming thresholds, once alpha data exists.
- [ ] Public or private repo before 1.0.

## Using the Max plan

Max gives two separate pools, and they don't mix.

- **Plan usage** runs Fable in Claude Code: the building itself. Max includes Fable up to half the weekly limit ([pricing](https://claude.com/pricing)). This pool sets the build speed.
- **Monthly API credits:** $100 a month on Max, for building apps and agents on the Claude Platform. They don't cover interactive Claude Code sessions or extra usage after the plan's limits ([support](https://support.claude.com/en/articles/17154008-monthly-api-credits-for-max-ultra-and-team-plans)). Unused credits expire each billing cycle ([support](https://support.claude.com/en/articles/8977456-how-do-i-pay-for-my-claude-api-usage)).

Spend the $100 on automated agents that run through the API while nobody is watching:

1. **Desync triage, nightly.** When the determinism suite fails, an agent compares the two saved states and the record, finds the first tick where they diverge, and files a report in `BEN-QUEUE.md`.
2. **Balance analyst.** Reads each night's AI-vs-AI results and proposes tuning changes for Fable to review.
3. **Rules reviewer.** Checks every change against this guide: no floats in the simulation, no network services, no player-facing prose.

Never in the shipped game. A runtime API call would make the game depend on a server and break pillar 1.

Open question: whether Claude Code run headless with an API key counts as an interactive session. Confirm with Anthropic support before wiring it up.

## Failure modes and open risks

The biggest risks aren't in the code. They are whether the game is fun, and whether enough people show up for a P2P game to always have someone to play.

| Risk | What the evidence says | Mitigation |
| --- | --- | --- |
| Not fun | Willison's early agent-built versions weren't fun, even when they looked like games ([Willison](https://simonwillison.net/2026/Oct/20/battledrones/)) | Phase 1 ends on a feel test with outside players, not a feature list |
| Empty galaxy | With no server, there is nothing to fake activity; no players means no matches | AI admirals fill empty seats; recruit Fractured Space players; scheduled clan nights. Under about 20 regulars, the clan layer doesn't work |
| Desyncs | The Recoil engine's maintainers say keeping lockstep in sync takes a huge effort ([Recoil](https://beyond-all-reason.github.io/spring/articles/netcode-overview)) | Fixed point, the determinism suite from day one, and the Phase 0 gate |
| 8 players in lockstep | Glenn Fiedler recommends lockstep for 2 to 4 players at most ([Gaffer on Games](https://gafferongames.com/post/snapshot_interpolation)); Age of Empires shipped 8-player lockstep ([Game Developer](https://www.gamedeveloper.com/programming/1500-archers-on-a-28-8-network-programming-in-age-of-empires-and-beyond)) | Proven far beyond our needs: Beyond All Reason's lockstep engine has run 110 players and 10,000+ units, though through a server. Our new part is the serverless hub, which Phase 0 tests |
| Connections fail | About 30% of hole punches fail ([Trautwein et al.](https://arxiv.org/abs/2604.12484)). In Willison's build, WebRTC failed even on one Wi-Fi network, and he ended up with a relay server | Player relays and volunteer relays; measure the share of relayed matches in the alpha |
| Map reading by modified clients | RTS games keep the entire game state on every player's computer ([Kartograph, IEEE S&P 2011](https://www.ieee-security.org/TC/SP2011/PAPERS/2011/paper032.pdf)) | No fog of war, by design. There is nothing hidden to steal |
| No late joining | Lockstep makes joining a match in progress practically impossible ([GameDev.net](https://gamedev.net/forums/topic/419969-wargamerts-network-architecture-a-danger-of-lock-step-commands-synchronization/3797511/)) | Matches start full; AI admirals take empty seats |
| Patches break old replays | Covered under Ruleset versions | Every release ships every earlier simulation core |
| Farming | No serverless design can prove an opponent is a real, separate person | The anti-farming rules plus sidegrade-only progression |
| Scope creep | Campaign, trading, home ports, clans and a chronicle add up to several games | Local mode only after the alpha starts; player-to-player trading after 1.0 |
| Ben's hours | The schedule assumes 8 hours a week | At 4 hours a week, the calendar roughly doubles |
| Agent usage limits | Heavy runs burned through usage limits in Willison's build | Keep long agent runs for overnight; one phase at a time |
| Kitsch | Deco tips into hotel-lobby gilt easily | The one-third ornament cap and Ben's review gate on every new hull |

## References for Fable

Fable reads the lockstep and networking sources before Phase 0 starts.

**Lockstep and determinism**

- [1500 Archers on a 28.8](https://www.gamedeveloper.com/programming/1500-archers-on-a-28-8-network-programming-in-age-of-empires-and-beyond): Terrano and Bettner on Age of Empires' 8-player lockstep. The founding paper.
- [Deterministic Lockstep](https://gafferongames.com/post/deterministic_lockstep/): Glenn Fiedler. Read the rest of his networking series on [Gaffer on Games](https://gafferongames.com/post/), including Floating Point Determinism.
- [Cross-Platform Determinism in Warhammer Age of Sigmar: Realms of Ruin](https://media.gdcvault.com/gdc2024/Slides/GDC+slide+presentations/Pollard_Bradley_CrossPlatformDeterminism+2024-03-26+09.34.19.pdf): Frontier, GDC 2024. Fixed point and keeping game state separate from visuals.
- [Synchronous RTS engines and a tale of desyncs](https://www.gamedeveloper.com/design/opinion-synchronous-rts-engines-and-a-tale-of-desyncs): Supreme Commander's architecture and its costs.
- [Recoil netcode overview](https://beyond-all-reason.github.io/spring/articles/netcode-overview): a working open-source lockstep RTS engine.

**P2P networking**

- [Large-Scale Measurement of NAT Traversal](https://arxiv.org/abs/2604.12484): Trautwein et al., IMC '26. Hole-punching success in the real world.
- [Can libp2p punch through NATs?](https://probelab.io/blog/can-libp2p-punch-through-nats/): ProbeLab, August 2026. Results by NAT type.
- [Mainline DHT](https://pubky.org/explore/technologies/mainline-dht/): Pubky. Pkarr's use of BEP 44 for discovery with no server.

**Engine**

- [TSCN file format](https://docs.godotengine.org/en/4.5/engine_details/file_formats/tscn.html): Godot's text scene files.
- [godot-rust](https://godot-rust.github.io/dev/september-2025-update): Rust bindings for Godot 4.

**Building with agents**

- [Battle Drones](https://simonwillison.net/2026/Oct/20/battledrones/): Simon Willison's agent-built RTS. Timeline, what failed, what the human did.

**Art**

- [The Metropolis of Tomorrow](https://ia601506.us.archive.org/33/items/mettomo00ferr/mettomo00ferr.pdf): Hugh Ferriss, 1929. Public domain in the US.

**Game references (mechanics only)**

- [Fractured Space review](https://www.pcgamer.com/fractured-space-review/): PC Gamer, on the Conquest structure.
