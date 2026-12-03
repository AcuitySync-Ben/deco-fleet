//! Whole matches over the simulated network.

use lockstep::lab::{run, Link, Scenario};
use lockstep::msg::{InputEntry, Msg};
use lockstep::Status;
use sim::rng::Pcg32;
use sim::{MatchConfig, Order, OrderKind, Tuning};

fn config(seed: u64, players: u8, humans: &[u8], ticks: u32) -> MatchConfig {
    let mut tuning = Tuning::standard();
    tuning.map_half = 1200;
    let mut ai_mask = 0u32;
    for p in 0..players {
        if !humans.contains(&p) {
            ai_mask |= 1 << p;
        }
    }
    MatchConfig { seed, players, ships_per_player: 4, max_ticks: ticks, ai_mask, tuning }
}

fn scenario(seed: u64, players: u8, humans: Vec<u8>, link: Link, ticks: u32) -> Scenario {
    Scenario {
        config: config(seed, players, &humans, ticks),
        links: vec![link; humans.len()],
        humans,
        kills: vec![],
        pauses: vec![],
        lab_seed: seed,
        max_ms: ticks as u64 * 50 * 4 + 120_000,
    }
}

fn takeovers(r: &lockstep::lab::LabResult) -> Vec<u8> {
    r.record
        .orders
        .iter()
        .filter(|t| t.order.kind == OrderKind::Takeover)
        .map(|t| t.order.player)
        .collect()
}

#[test]
fn clean_lan_match_stays_at_minimum_delay() {
    let sc = scenario(1, 4, vec![0, 1, 2, 3], Link { latency_ms: 2, jitter_ms: 1, loss_pct: 0 }, 1200);
    let r = run(&sc).unwrap();
    r.check().unwrap();
    let d = r.worst_mean_delay_ms();
    assert!((100..=110).contains(&d), "LAN play should sit at 2 ticks of delay, got {d} ms");
    assert!(takeovers(&r).is_empty());
}

#[test]
fn sixteen_players_over_home_internet() {
    // 8v8, every seat a machine, uneven links, some loss.
    let humans: Vec<u8> = (0..16).collect();
    let mut sc = scenario(2, 16, humans, Link::default(), 2400);
    for (i, l) in sc.links.iter_mut().enumerate() {
        *l = Link { latency_ms: 8 + (i as u32 * 7) % 30, jitter_ms: 6, loss_pct: 1 };
    }
    let r = run(&sc).unwrap();
    r.check().unwrap();
    assert!(takeovers(&r).is_empty(), "nobody should be dropped on a merely slow network");
    let d = r.worst_mean_delay_ms();
    assert!((100..=300).contains(&d), "mean order delay {d} ms out of the 100-300 ms band");
}

#[test]
fn bad_links_raise_the_delay_instead_of_breaking() {
    let sc = scenario(3, 4, vec![0, 1, 2, 3], Link { latency_ms: 45, jitter_ms: 20, loss_pct: 3 }, 1200);
    let r = run(&sc).unwrap();
    r.check().unwrap();
    assert!(r.worst_mean_delay_ms() > 100);
    assert!(r.peers.iter().all(|p| p.stats.delay_max <= 6));
}

#[test]
fn silent_player_is_replaced_by_an_ai_admiral() {
    let mut sc = scenario(4, 4, vec![0, 1, 2, 3], Link { latency_ms: 15, jitter_ms: 5, loss_pct: 0 }, 1600);
    sc.kills = vec![(20_000, 2)];
    let r = run(&sc).unwrap();
    r.check().unwrap();
    assert_eq!(takeovers(&r), vec![2]);
    // The takeover is in the record, so the record alone replays the match.
    assert!(r.peers.iter().filter(|p| !p.killed).all(|p| p.stats.drops == 1));
}

#[test]
fn hub_dies_and_the_next_player_takes_over() {
    let mut sc = scenario(5, 6, vec![0, 1, 2, 3, 4, 5], Link { latency_ms: 20, jitter_ms: 8, loss_pct: 1 }, 1600);
    sc.kills = vec![(15_000, 0)];
    let r = run(&sc).unwrap();
    r.check().unwrap();
    assert_eq!(takeovers(&r), vec![0]);
    assert!(r.peers.iter().filter(|p| !p.killed).all(|p| p.final_hub == 1));
}

#[test]
fn hub_and_its_successor_die_together() {
    let mut sc = scenario(6, 6, vec![0, 1, 2, 3, 4, 5], Link { latency_ms: 20, jitter_ms: 8, loss_pct: 1 }, 2000);
    sc.kills = vec![(15_000, 0), (15_000, 1)];
    let r = run(&sc).unwrap();
    r.check().unwrap();
    let mut t = takeovers(&r);
    t.sort_unstable();
    assert_eq!(t, vec![0, 1]);
    assert!(r.peers.iter().filter(|p| !p.killed).all(|p| p.final_hub == 2));
}

#[test]
fn mixed_human_and_ai_seats() {
    let sc = scenario(7, 8, vec![1, 4, 6], Link { latency_ms: 25, jitter_ms: 10, loss_pct: 2 }, 1200);
    let r = run(&sc).unwrap();
    r.check().unwrap();
}

#[test]
fn everyone_but_one_dies() {
    let mut sc = scenario(8, 4, vec![0, 1, 2, 3], Link { latency_ms: 10, jitter_ms: 3, loss_pct: 0 }, 1600);
    sc.kills = vec![(5_000, 0), (9_000, 3), (30_000, 1)];
    let r = run(&sc).unwrap();
    r.check().unwrap();
    assert_eq!(takeovers(&r).len(), 3);
}

#[test]
fn laptop_sleeps_and_is_replaced_not_split() {
    // The real case from the first two-computer test: two machines, the
    // joiner sleeps past the silence limit, then wakes.
    let mut sc = scenario(31, 2, vec![0, 1], Link { latency_ms: 3, jitter_ms: 2, loss_pct: 0 }, 2400);
    sc.pauses = vec![(40_000, 25_000, 1)];
    let r = run(&sc).unwrap();
    r.check().unwrap();
    let host = &r.peers[0];
    let sleeper = &r.peers[1];
    assert_eq!(host.status, Status::Finished);
    assert_eq!(takeovers(&r), vec![1]);
    assert_eq!(sleeper.status, Status::Dropped, "on waking it learns it was replaced and stops");
    assert_eq!(sleeper.stats.wakeups, 1);
}

#[test]
fn hub_sleeps_and_is_replaced_not_split() {
    let mut sc = scenario(32, 4, vec![0, 1, 2, 3], Link { latency_ms: 10, jitter_ms: 4, loss_pct: 0 }, 2400);
    sc.pauses = vec![(30_000, 30_000, 0)];
    let r = run(&sc).unwrap();
    r.check().unwrap();
    assert_eq!(r.peers[0].status, Status::Dropped);
    assert!(r.peers[1..].iter().all(|p| p.status == Status::Finished && p.stats.confirmed_by == 2));
    assert_eq!(takeovers(&r), vec![0]);
}

#[test]
fn short_sleep_is_survived() {
    let mut sc = scenario(33, 4, vec![0, 1, 2, 3], Link { latency_ms: 10, jitter_ms: 4, loss_pct: 0 }, 2400);
    sc.pauses = vec![(30_000, 4_000, 2), (60_000, 5_000, 0)];
    let r = run(&sc).unwrap();
    r.check().unwrap();
    assert!(takeovers(&r).is_empty(), "a few seconds frozen is a stall, not a drop");
    assert!(r.peers.iter().all(|p| p.status == Status::Finished && p.stats.confirmed_by == 3));
}

/// The lab fuzzer: hundreds of random networks with random deaths. Every
/// survivor must finish with identical hashes and a record that replays.
#[test]
fn fuzz_random_networks_and_deaths() {
    let cases: u64 = std::env::var("LAB_FUZZ_CASES").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
    let mut total_drops = 0u32;
    let mut total_hub_changes = 0u32;
    let only: Option<u64> = std::env::var("LAB_FUZZ_ONLY").ok().and_then(|s| s.parse().ok());
    for case in 0..cases {
        if only.is_some_and(|o| o != case) {
            continue;
        }
        let mut rng = Pcg32::for_stream(case, 0xF022);
        let players = 2 * (1 + rng.below(4)) as u8;
        let mut humans: Vec<u8> = (0..players).filter(|_| rng.below(4) != 0).collect();
        if humans.is_empty() {
            humans.push(rng.below(players as u32) as u8);
        }
        let ticks = 400 + rng.below(1000);
        let mut sc = scenario(1000 + case, players, humans.clone(), Link::default(), ticks);
        let rough = rng.below(3); // 0 LAN, 1 home internet, 2 awful
        for l in sc.links.iter_mut() {
            *l = match rough {
                0 => Link { latency_ms: rng.below(4), jitter_ms: rng.below(3), loss_pct: 0 },
                1 => Link { latency_ms: 5 + rng.below(40), jitter_ms: rng.below(15), loss_pct: rng.below(3) },
                _ => Link { latency_ms: 20 + rng.below(100), jitter_ms: rng.below(60), loss_pct: rng.below(8) },
            };
        }
        // Kill up to all but one machine, at random moments.
        let n_kills = rng.below(humans.len() as u32);
        let mut victims = humans.clone();
        for _ in 0..n_kills {
            let v = victims.remove(rng.below(victims.len() as u32) as usize);
            sc.kills.push((rng.below(ticks * 50) as u64, v));
        }
        // Sometimes a machine that is not killed sleeps for a while.
        if !victims.is_empty() && rng.below(3) == 0 {
            let p = victims[rng.below(victims.len() as u32) as usize];
            sc.pauses.push((rng.below(ticks * 50) as u64, 1000 + rng.below(30_000) as u64, p));
        }
        let r = run(&sc).unwrap();
        if let Err(e) = r.check() {
            panic!("lab fuzz case {case} failed: {e}\nscenario: {sc:?}\nreports: {:#?}", r.peers);
        }
        if let Some(survivor) = r.peers.iter().find(|p| !p.killed && p.status == Status::Finished) {
            total_drops += survivor.stats.drops;
            total_hub_changes += survivor.stats.hub_changes;
        }
    }
    println!("lab fuzz: {cases} cases, {total_drops} AI takeovers, {total_hub_changes} hub changes");
    assert!(cases < 50 || (total_drops > 0 && total_hub_changes > 0), "fuzz never exercised failover");
}

#[test]
fn hostile_messages_never_panic() {
    let m = Msg::Resync {
        drops: vec![(1, 40)],
        inputs: vec![InputEntry {
            player: 2,
            tick: 9,
            orders: vec![Order { player: 2, ship: 3, kind: OrderKind::Hold }],
        }],
    };
    let bytes = m.encode();
    assert_eq!(Msg::decode(&bytes).unwrap(), m);
    for n in 0..bytes.len() {
        assert!(Msg::decode(&bytes[..n]).is_err());
    }
    let mut rng = Pcg32::for_stream(9, 9);
    let humans = [0u8, 1, 2, 3];
    let mut peer = lockstep::Peer::new(config(9, 4, &humans, 400), 0, &humans, 0, 0).unwrap();
    for i in 0..20_000u64 {
        let len = rng.below(60) as usize;
        let junk: Vec<u8> = (0..len).map(|_| rng.next_u32() as u8).collect();
        if let Ok(msg) = Msg::decode(&junk) {
            peer.handle(rng.below(6) as u8, msg, i);
        }
        if i % 7 == 0 {
            peer.frame(i * 10);
            peer.drain_out();
        }
    }
    assert!(!matches!(peer.status(), Status::Desync { .. }));
}
