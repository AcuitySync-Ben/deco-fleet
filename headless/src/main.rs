//! deco-headless: replay records, generate matches, fuzz and benchmark the
//! simulation core. No graphics, no network.

mod harness;

use sim::rng::{stream, Pcg32};
use sim::{hex, MatchConfig, Record, Summary, Tuning};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

const USAGE: &str = "\
deco-headless <command>

  replay <record> [--repeat N] [--quiet]
      Play a record and print the state hash every 20 ticks. With
      --repeat, play it N times and fail if any run differs.
  gen --seed S --players P --ships N --ticks T [--map M] [--chaos] -o FILE
      Play an AI-vs-AI match and save its orders as a record.
  hashes <dir>
      Print one line per record in <dir>: name, ticks, final hash, digest
      of all periodic hashes.
  check <dir> <golden-file> [--repeat N]
      Replay every record N times (default 1) and compare with the
      golden file. Exit 1 on any difference.
  fuzz [--matches N] [--seed-base B] [--threads T] [--out FILE] [--golden FILE]
      Play N random AI-vs-AI matches (default 10000). Each is played live,
      then replayed from its record; any hash difference is a failure.
      Prints a digest of all results, which must match across runs,
      machines and operating systems.
  bench [--ticks N]
      Ticks per second at the design budget sizes.
  lab [--minutes M] [--players P] [--seed S]
      A full match over a simulated home-internet network (no real
      network): P machines (default 16), M minutes (default 30), uneven
      latency, jitter, loss. Then the same again with the hub machine and
      one other dying mid-match. Reports desyncs and order delay.
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("replay") => cmd_replay(&args[1..]),
        Some("gen") => cmd_gen(&args[1..]),
        Some("hashes") => cmd_hashes(&args[1..]),
        Some("check") => cmd_check(&args[1..]),
        Some("fuzz") => cmd_fuzz(&args[1..]),
        Some("bench") => cmd_bench(&args[1..]),
        Some("lab") => cmd_lab(&args[1..]),
        _ => {
            print!("{USAGE}");
            Err(String::new())
        }
    };
    if let Err(e) = result {
        if !e.is_empty() {
            eprintln!("error: {e}");
        }
        std::process::exit(1);
    }
}

// ---------- argument helpers ----------

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn opt<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn num<T: std::str::FromStr>(args: &[String], name: &str, default: T) -> Result<T, String> {
    match opt(args, name) {
        None => Ok(default),
        Some(s) => s.parse().map_err(|_| format!("bad value for {name}: {s}")),
    }
}

fn load(path: &Path) -> Result<Record, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Record::decode(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn records_in(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("dfr"))
        .collect();
    v.sort();
    if v.is_empty() {
        return Err(format!("no .dfr records in {}", dir.display()));
    }
    Ok(v)
}

fn summary_line(name: &str, s: &Summary) -> String {
    format!("{name} ticks={} final={} chain={}", s.ticks, hex(&s.final_hash), hex(&s.chain_digest))
}

// ---------- replay ----------

fn cmd_replay(args: &[String]) -> Result<(), String> {
    let path = args.first().filter(|a| !a.starts_with("--")).ok_or("replay needs a record file")?;
    let repeat: u32 = num(args, "--repeat", 1)?;
    let quiet = flag(args, "--quiet");
    let record = load(Path::new(path))?;
    let mut out = String::new();
    let first = record
        .replay(|tick, h| {
            if !quiet {
                let _ = writeln!(out, "tick {tick} {}", hex(h));
            }
        })
        .map_err(String::from)?;
    print!("{out}");
    println!(
        "end ticks={} outcome={:?} alive={} shots={} hits={} kills={} contacts={} orders={} rejected={}",
        first.ticks,
        first.outcome,
        first.ships_alive,
        first.shots,
        first.hits,
        first.kills,
        first.ship_contacts,
        first.orders_applied,
        first.orders_rejected
    );
    println!("final {}", hex(&first.final_hash));
    println!("chain {}", hex(&first.chain_digest));
    for n in 1..repeat {
        let again = record.replay(|_, _| {}).map_err(String::from)?;
        if again != first {
            return Err(format!("DESYNC: replay {} of {repeat} differs from replay 1", n + 1));
        }
    }
    if repeat > 1 {
        println!("{repeat} replays identical");
    }
    Ok(())
}

// ---------- gen ----------

fn cmd_gen(args: &[String]) -> Result<(), String> {
    let mut tuning = Tuning::standard();
    tuning.map_half = num(args, "--map", tuning.map_half)?;
    tuning.map_half_z = tuning.map_half_z.min(tuning.map_half / 2);
    let config = MatchConfig {
        seed: num(args, "--seed", 1u64)?,
        players: num(args, "--players", 2u8)?,
        ships_per_player: num(args, "--ships", 9u16)?,
        max_ticks: num(args, "--ticks", 6000u32)?,
        ai_mask: 0,
        tuning,
    };
    let out = opt(args, "-o").ok_or("gen needs -o FILE")?;
    let (record, summary) = harness::generate(config, flag(args, "--chaos")).map_err(String::from)?;
    std::fs::write(out, record.encode()).map_err(|e| format!("{out}: {e}"))?;
    println!("{}", summary_line(out, &summary));
    println!(
        "orders={} rejected={} shots={} hits={} kills={} contacts={} outcome={:?}",
        record.orders.len(),
        summary.orders_rejected,
        summary.shots,
        summary.hits,
        summary.kills,
        summary.ship_contacts,
        summary.outcome
    );
    Ok(())
}

// ---------- hashes / check ----------

fn hashes_text(dir: &Path, repeat: u32) -> Result<String, String> {
    let mut text = String::new();
    for path in records_in(dir)? {
        let record = load(&path)?;
        let first = record.replay(|_, _| {}).map_err(String::from)?;
        for n in 1..repeat {
            if record.replay(|_, _| {}).map_err(String::from)? != first {
                return Err(format!(
                    "DESYNC: {} replay {} differs from replay 1",
                    path.display(),
                    n + 1
                ));
            }
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        let _ = writeln!(text, "{}", summary_line(name, &first));
    }
    Ok(text)
}

fn cmd_hashes(args: &[String]) -> Result<(), String> {
    let dir = args.first().ok_or("hashes needs a directory")?;
    print!("{}", hashes_text(Path::new(dir), 1)?);
    Ok(())
}

fn same_lines(a: &str, b: &str) -> bool {
    a.lines().map(str::trim_end).eq(b.lines().map(str::trim_end))
}

fn cmd_check(args: &[String]) -> Result<(), String> {
    let dir = args.first().ok_or("check needs a directory")?;
    let golden_path = args.get(1).ok_or("check needs a golden file")?;
    let repeat: u32 = num(args, "--repeat", 1)?;
    let golden = std::fs::read_to_string(golden_path).map_err(|e| format!("{golden_path}: {e}"))?;
    let got = hashes_text(Path::new(dir), repeat)?;
    print!("{got}");
    if !same_lines(&got, &golden) {
        return Err(format!("DESYNC: hashes differ from {golden_path}:\n{golden}"));
    }
    println!("all records match {golden_path} ({repeat} replay(s) each)");
    Ok(())
}

// ---------- fuzz ----------

/// The random match for fuzz case `index`. Purely a function of its inputs.
fn fuzz_config(seed_base: u64, index: u32) -> (MatchConfig, bool) {
    let seed = seed_base.wrapping_add(index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut rng = Pcg32::for_stream(seed, stream::CHAOS + 1);
    let players = 2 * (1 + rng.below(4)) as u8;
    let mut tuning = Tuning::standard();
    // Small maps so fleets meet, shoot and collide within a short match.
    tuning.map_half = 600 + rng.below(1900) as i32;
    tuning.map_half_z = 150 + rng.below(450) as i32;
    tuning.ai_period = 10 + rng.below(40) as u16;
    let all = (1u32 << players) - 1;
    // Four variants: who runs the seats, and whether junk orders fly.
    let (ai_mask, chaos) = match index % 4 {
        0 => (0, false),
        1 => (0, true),
        2 => (all, false),
        _ => (rng.next_u32() & all, true),
    };
    let config = MatchConfig {
        seed,
        players,
        ships_per_player: 1 + rng.below(9) as u16,
        max_ticks: 300 + rng.below(1200),
        ai_mask,
        tuning,
    };
    (config, chaos)
}

struct FuzzResult {
    line: String,
    summary: Summary,
}

fn fuzz_one(seed_base: u64, index: u32) -> Result<FuzzResult, String> {
    let (config, chaos) = fuzz_config(seed_base, index);
    let (record, live) = harness::generate(config, chaos).map_err(String::from)?;
    // Through the file format and back, then a fresh replay.
    let decoded = Record::decode(&record.encode()).map_err(String::from)?;
    if decoded != record {
        return Err(format!("case {index}: record changed in encode/decode"));
    }
    let replayed = decoded.replay(|_, _| {}).map_err(String::from)?;
    if replayed != live {
        return Err(format!(
            "DESYNC case {index} (seed {:#x}): live {} vs replay {}",
            record.config.seed,
            hex(&live.chain_digest),
            hex(&replayed.chain_digest)
        ));
    }
    Ok(FuzzResult { line: summary_line(&format!("case {index}"), &live), summary: live })
}

fn cmd_fuzz(args: &[String]) -> Result<(), String> {
    let matches: u32 = num(args, "--matches", 10_000)?;
    let seed_base: u64 = num(args, "--seed-base", 0)?;
    let default_threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads: usize = num(args, "--threads", default_threads)?.max(1);
    let started = Instant::now();

    // Workers take interleaved cases; results are reassembled in case
    // order, so thread count and scheduling cannot affect the output.
    let per_thread: Vec<Result<Vec<(u32, FuzzResult)>, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                scope.spawn(move || {
                    let mut v = Vec::new();
                    let mut i = t as u32;
                    while i < matches {
                        v.push((i, fuzz_one(seed_base, i)?));
                        i += threads as u32;
                    }
                    Ok(v)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("fuzz worker panicked")).collect()
    });
    let mut all: Vec<(u32, FuzzResult)> = Vec::with_capacity(matches as usize);
    for r in per_thread {
        all.extend(r?);
    }
    all.sort_by_key(|(i, _)| *i);

    let mut text = String::new();
    let mut digest = blake3::Hasher::new();
    let (mut ticks, mut shots, mut hits, mut kills, mut contacts, mut applied, mut rejected, mut decided) =
        (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u32);
    for (_, r) in all.iter() {
        let _ = writeln!(text, "{}", r.line);
        digest.update(&r.summary.final_hash);
        digest.update(&r.summary.chain_digest);
        ticks += r.summary.ticks as u64;
        shots += r.summary.shots;
        hits += r.summary.hits;
        kills += r.summary.kills as u64;
        contacts += r.summary.ship_contacts;
        applied += r.summary.orders_applied;
        rejected += r.summary.orders_rejected;
        decided += matches!(r.summary.outcome, sim::Outcome::Won(_) | sim::Outcome::Draw) as u32;
    }
    let digest_line = format!(
        "fuzz matches={matches} seed-base={seed_base} digest={}",
        digest.finalize().to_hex()
    );
    let _ = writeln!(text, "{digest_line}");
    if let Some(out) = opt(args, "--out") {
        std::fs::write(out, &text).map_err(|e| format!("{out}: {e}"))?;
    }
    println!("{digest_line}");
    println!(
        "coverage: ticks={ticks} shots={shots} hits={hits} kills={kills} hull-contacts={contacts} \
         orders-applied={applied} orders-rejected={rejected} fought-to-a-finish={decided}"
    );
    println!(
        "every match: live run == replay from its record. {} threads, {} s",
        threads,
        started.elapsed().as_secs()
    );
    if let Some(golden_path) = opt(args, "--golden") {
        let golden = std::fs::read_to_string(golden_path).map_err(|e| format!("{golden_path}: {e}"))?;
        if !golden.lines().any(|l| l.trim_end() == digest_line) {
            return Err(format!("DESYNC: fuzz digest is not the one in {golden_path}:\n{golden}"));
        }
        println!("digest matches {golden_path}");
    }
    Ok(())
}

// ---------- bench ----------

fn cmd_bench(args: &[String]) -> Result<(), String> {
    let ticks: u32 = num(args, "--ticks", 2000)?;
    println!("benchmark: {ticks} measured ticks per scenario after 200 warm-up ticks, one thread");
    println!("(nobody dies and every ship fires constantly, so counts stay at worst case)");
    // (label, players, ships per player, projectiles kept in flight per ship)
    let scenarios = [
        ("300 ships, ~3,000 projectiles", 10u8, 30u16, 12u16),
        ("1,000 ships, ~3,000 projectiles", 10, 100, 4),
        ("1,000 ships, ~10,000 projectiles", 10, 100, 12),
    ];
    for (label, players, ships, shots_per_ship) in scenarios {
        let config = MatchConfig {
            seed: 2026,
            players,
            ships_per_player: ships,
            max_ticks: 200 + ticks,
            ai_mask: (1u32 << players) - 1,
            tuning: Tuning::stress(shots_per_ship),
        };
        let mut run = sim::Runner::new(config).map_err(String::from)?;
        for _ in 0..200 {
            run.step(&[]);
        }
        let mut samples: Vec<u64> = Vec::with_capacity(ticks as usize);
        let mut projectiles = 0u64;
        let mut ships_alive = 0u64;
        for _ in 0..ticks {
            let t = Instant::now();
            run.step(&[]);
            samples.push(t.elapsed().as_nanos() as u64);
            projectiles += run.world.projectiles.len() as u64;
            ships_alive += run.world.ships.iter().filter(|s| s.alive).count() as u64;
        }
        let n = samples.len() as u64;
        let total: u64 = samples.iter().sum();
        samples.sort_unstable();
        let mean_us = total / n / 1000;
        let p99_us = samples[(samples.len() * 99 / 100).min(samples.len() - 1)] / 1000;
        let max_us = samples[samples.len() - 1] / 1000;
        let tps = n * 1_000_000_000 / total.max(1);
        println!(
            "{label}: {tps} ticks/s | per tick: mean {}.{:03} ms, p99 {}.{:03} ms, worst {}.{:03} ms | \
             measured avg {} ships, {} projectiles | {}x real time",
            mean_us / 1000, mean_us % 1000,
            p99_us / 1000, p99_us % 1000,
            max_us / 1000, max_us % 1000,
            ships_alive / n,
            projectiles / n,
            tps / sim::TICKS_PER_SECOND as u64
        );
        let s = run.finish();
        println!("    state check: {}", hex(&s.chain_digest));
    }
    Ok(())
}

// ---------- lab ----------

fn cmd_lab(args: &[String]) -> Result<(), String> {
    use lockstep::lab::{run, Link, Scenario};
    let minutes: u32 = num(args, "--minutes", 30)?;
    let players: u8 = num(args, "--players", 16)?;
    let seed: u64 = num(args, "--seed", 1929)?;
    let ticks = minutes * 60 * sim::TICKS_PER_SECOND;
    let mut tuning = Tuning::standard();
    // No ship can die, so the match runs the full time with every hull.
    for c in tuning.classes.iter_mut() {
        c.damage = 0;
    }
    let humans: Vec<u8> = (0..players).collect();
    let config = MatchConfig { seed, players, ships_per_player: 9, max_ticks: ticks, ai_mask: 0, tuning };
    // Uneven home links: 8 to 37 ms each way per machine, jitter, 1% loss.
    let links: Vec<Link> = (0..players as u32)
        .map(|i| Link { latency_ms: 8 + (i * 7) % 30, jitter_ms: 6, loss_pct: 1 })
        .collect();
    let base = Scenario {
        config,
        humans,
        links,
        kills: vec![],
        pauses: vec![],
        lab_seed: seed,
        max_ms: ticks as u64 * 50 * 2 + 120_000,
    };
    let mut with_deaths = base.clone();
    with_deaths.kills = vec![(ticks as u64 * 50 / 3, 0), (ticks as u64 * 50 / 2, players - 1)];
    println!(
        "network lab: {players} machines, {} hulls, {minutes} min match, simulated home internet",
        players as u32 * 9
    );
    for (label, sc) in [("all machines stay up", base), ("hub dies at 1/3, another machine at 1/2", with_deaths)] {
        let started = Instant::now();
        let r = run(&sc)?;
        let verdict = match r.check() {
            Ok(()) => "PASS: zero desyncs, all survivors agree, record replays".to_string(),
            Err(e) => format!("FAIL: {e}"),
        };
        let s = r.peers.iter().find(|p| !p.killed).ok_or("nobody survived")?;
        let stalled: u64 = r.peers.iter().filter(|p| !p.killed).map(|p| p.stats.stalled_frames).max().unwrap_or(0);
        println!("{label}:");
        println!("    {verdict}");
        println!(
            "    ticks={} order delay: worst machine mean {} ms, peak {} ms | AI takeovers {} | hub changes {} | \
             match took {} s of simulated time | worst machine waited {} ms in total",
            s.summary.ticks,
            r.worst_mean_delay_ms(),
            r.peers.iter().filter(|p| !p.killed).map(|p| p.stats.delay_max).max().unwrap_or(0) * 50,
            s.stats.drops,
            s.stats.hub_changes,
            r.virtual_ms / 1000,
            stalled * 10,
        );
        let busiest = r.peers.iter().map(|p| p.bytes_sent).max().unwrap_or(0);
        println!(
            "    busiest machine (the hub) uploaded {} kbit/s on average",
            busiest * 8 / r.virtual_ms.max(1)
        );
        println!("    final {}", hex(&s.summary.final_hash));
        eprintln!("    ({} s to simulate)", started.elapsed().as_secs());
        if verdict.starts_with("FAIL") {
            return Err("network lab failed".into());
        }
    }
    Ok(())
}
