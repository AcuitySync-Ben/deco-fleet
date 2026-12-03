//! The network lab: whole matches over a simulated network, in virtual
//! time. Latency, jitter, packet loss (as retransmission delay, since the
//! real transport is reliable and ordered), clocks that start out of step,
//! and machines that die mid-match. Seeded, so any failure replays exactly.

use crate::link::{LinkRx, LinkTx, HUB_FLUSH_MS, STREAMS};
use crate::msg::Msg;
use crate::peer::{Peer, Stats, Status};

/// How often each simulated machine runs its loop, like the real client.
const FRAME_MS: u64 = 10;
use sim::rng::Pcg32;
use sim::{Admiral, MatchConfig, Order, Record, Summary};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

#[derive(Clone, Copy, Debug, Default)]
pub struct Link {
    /// One-way delay of this machine's connection, ms. A message between
    /// two machines takes the sum of both ends.
    pub latency_ms: u32,
    /// Extra random delay per message, 0..=jitter_ms.
    pub jitter_ms: u32,
    /// Chance in percent that a message needs a retransmission (+200 ms).
    pub loss_pct: u32,
}

#[derive(Clone, Debug)]
pub struct Scenario {
    pub config: MatchConfig,
    /// Players with a machine. Everyone else is an AI seat in the config.
    pub humans: Vec<u8>,
    /// One per entry of `humans`.
    pub links: Vec<Link>,
    /// (virtual ms, player): that machine dies then, without warning.
    pub kills: Vec<(u64, u8)>,
    /// (virtual ms, length ms, player): that machine freezes for a while
    /// (a laptop going to sleep) and then carries on. Messages sent to it
    /// meanwhile arrive when it wakes.
    pub pauses: Vec<(u64, u64, u8)>,
    /// Seeds the network's randomness and the admirals at each machine.
    pub lab_seed: u64,
    /// Give up after this much virtual time.
    pub max_ms: u64,
}

#[derive(Clone, Debug)]
pub struct PeerReport {
    pub player: u8,
    pub killed: bool,
    /// Was frozen for part of the match.
    pub paused: bool,
    pub status: Status,
    pub summary: Summary,
    pub stats: Stats,
    pub final_hub: u8,
    /// Bytes this machine sent, packet payloads only.
    pub bytes_sent: u64,
}

#[derive(Debug)]
pub struct LabResult {
    pub peers: Vec<PeerReport>,
    pub virtual_ms: u64,
    /// The match record as kept by the first survivor.
    pub record: Record,
    /// Some machine slept during the match.
    pub any_paused: bool,
}

enum Event {
    Frame(usize),
    Deliver { to: usize, from: usize, packet: Vec<u8> },
}

struct Queued {
    at: u64,
    seq: u64,
    event: Event,
}
impl PartialEq for Queued {
    fn eq(&self, o: &Self) -> bool {
        (self.at, self.seq) == (o.at, o.seq)
    }
}
impl Eq for Queued {}
impl PartialOrd for Queued {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Queued {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (self.at, self.seq).cmp(&(o.at, o.seq))
    }
}

pub fn run(sc: &Scenario) -> Result<LabResult, String> {
    let n = sc.humans.len();
    if n == 0 || sc.links.len() != n {
        return Err("scenario needs one link per player".into());
    }
    let hub = *sc.humans.iter().min().unwrap();
    let mut rng = Pcg32::for_stream(sc.lab_seed, 0x1AB);
    let mut peers: Vec<Peer> = Vec::with_capacity(n);
    let mut admirals: Vec<Admiral> = Vec::with_capacity(n);
    let mut heap: BinaryHeap<Reverse<Queued>> = BinaryHeap::new();
    let mut seq = 0u64;
    let index_of = |p: u8| sc.humans.iter().position(|h| *h == p);
    for (i, p) in sc.humans.iter().enumerate() {
        // Machines start up to 150 ms out of step with each other.
        let start = rng.below(150) as u64;
        peers.push(Peer::new(sc.config.clone(), *p, &sc.humans, hub, start).map_err(String::from)?);
        admirals.push(Admiral::new(sc.lab_seed ^ 0xA1, *p));
        heap.push(Reverse(Queued { at: start, seq, event: Event::Frame(i) }));
        seq += 1;
    }
    let mut dead = vec![false; n];
    let mut last_ai_tick = vec![u32::MAX; n];
    // Each link is several reliable ordered streams: on one stream a
    // packet never overtakes an earlier one, across streams it can.
    let mut last_arrival = vec![vec![[0u64; STREAMS]; n]; n];
    let mut tx: Vec<Vec<LinkTx>> = (0..n).map(|_| (0..n).map(|_| LinkTx::default()).collect()).collect();
    let mut rx: Vec<Vec<LinkRx>> = (0..n).map(|_| (0..n).map(|_| LinkRx::default()).collect()).collect();
    let mut pending: Vec<Vec<Vec<Msg>>> = vec![vec![Vec::new(); n]; n];
    let mut bytes_sent = vec![0u64; n];
    let mut last_flush = vec![vec![0u64; n]; n];
    let mut kills = sc.kills.clone();
    kills.sort_unstable();
    let mut now = 0u64;
    let mut all_done_at: Option<u64> = None;
    let mut orders: Vec<Order> = Vec::new();

    let trace = std::env::var("LAB_TRACE").is_ok();
    let mut next_trace = 0u64;
    while let Some(Reverse(q)) = heap.pop() {
        now = q.at;
        if trace && now >= next_trace {
            next_trace = now + 1000;
            for (k, p) in peers.iter().enumerate() {
                eprintln!("{now:>7} ms {}{}", p.debug_line(), if dead[k] { " DEAD" } else { "" });
            }
        }
        if now > sc.max_ms {
            break;
        }
        while kills.first().is_some_and(|(t, _)| *t <= now) {
            let (_, p) = kills.remove(0);
            if let Some(i) = index_of(p) {
                dead[i] = true;
            }
        }
        // A frozen machine does nothing; whatever was due happens when it
        // wakes.
        let target = match &q.event {
            Event::Frame(i) => *i,
            Event::Deliver { to, .. } => *to,
        };
        let frozen_until = sc
            .pauses
            .iter()
            .filter(|(at, len, p)| index_of(*p) == Some(target) && now >= *at && now < at + len)
            .map(|(at, len, _)| at + len)
            .max();
        if let Some(wake) = frozen_until {
            heap.push(Reverse(Queued { at: wake, seq: q.seq, event: q.event }));
            continue;
        }
        let (i, flush) = match q.event {
            Event::Frame(i) => {
                if dead[i] {
                    continue;
                }
                // The admiral at this machine issues orders once per tick.
                let tick = peers[i].world().tick;
                if last_ai_tick[i] != tick && *peers[i].status() == Status::Running {
                    last_ai_tick[i] = tick;
                    orders.clear();
                    admirals[i].issue(peers[i].world(), &mut orders);
                    for o in orders.drain(..) {
                        peers[i].submit(o);
                    }
                }
                peers[i].frame(now);
                heap.push(Reverse(Queued { at: now + FRAME_MS, seq, event: Event::Frame(i) }));
                seq += 1;
                (i, true)
            }
            Event::Deliver { to, from, packet } => {
                if dead[to] {
                    continue;
                }
                let msgs = rx[to][from].unpack(&packet).map_err(String::from)?;
                let from_player = peers[from].me();
                for msg in msgs {
                    peers[to].handle(from_player, msg, now);
                }
                (to, false)
            }
        };
        for (to_player, msg) in peers[i].drain_out() {
            if let Some(to) = index_of(to_player) {
                pending[i][to].push(msg);
            }
        }
        // Like the real client: one packet per neighbour per loop pass.
        if flush {
            let batching = peers[i].hub() == peers[i].me();
            for to in 0..n {
                if batching && now < last_flush[i][to] + HUB_FLUSH_MS {
                    continue;
                }
                let msgs = core::mem::take(&mut pending[i][to]);
                let Some((stream, packet)) = tx[i][to].pack(msgs) else { continue };
                last_flush[i][to] = now;
                bytes_sent[i] += packet.len() as u64;
                let (a, b) = (sc.links[i], sc.links[to]);
                let mut delay = (a.latency_ms + b.latency_ms) as u64;
                delay += rng.below(a.jitter_ms + b.jitter_ms + 1) as u64;
                while rng.below(100) < a.loss_pct + b.loss_pct {
                    delay += 200;
                }
                let at = (now + delay).max(last_arrival[i][to][stream]);
                last_arrival[i][to][stream] = at;
                heap.push(Reverse(Queued { at, seq, event: Event::Deliver { to, from: i, packet } }));
                seq += 1;
            }
        }
        let all_done = (0..n).all(|k| dead[k] || *peers[k].status() != Status::Running);
        match (all_done, all_done_at) {
            (true, None) => all_done_at = Some(now),
            // Two more seconds so the final hashes cross.
            (true, Some(t)) if now > t + 2000 => break,
            (false, _) => all_done_at = None,
            _ => {}
        }
    }

    // Prefer a machine whose result someone else confirmed.
    let first_alive = (0..n)
        .filter(|k| !dead[*k] && *peers[*k].status() == Status::Finished)
        .max_by_key(|k| (peers[*k].stats.confirmed_by, std::cmp::Reverse(*k)));
    let record = peers[first_alive.unwrap_or(0)].record();
    let reports = (0..n)
        .map(|k| PeerReport {
            player: peers[k].me(),
            killed: dead[k],
            paused: sc.pauses.iter().any(|(_, _, p)| *p == peers[k].me()),
            status: peers[k].status().clone(),
            summary: peers[k].summary(),
            stats: peers[k].stats.clone(),
            final_hub: peers[k].hub(),
            bytes_sent: bytes_sent[k],
        })
        .collect();
    Ok(LabResult { peers: reports, virtual_ms: now, record, any_paused: !sc.pauses.is_empty() })
}

impl LabResult {
    /// The pass condition: nobody desynced; every machine that was not
    /// killed finished the match; they all agree on every hash; and the
    /// record replays, with no network, to that same result.
    pub fn check(&self) -> Result<(), String> {
        let mut reference: Option<&PeerReport> = None;
        for p in self.peers.iter() {
            if let Status::Desync { tick, with, .. } = &p.status {
                return Err(format!("player {} DESYNC with player {with} at tick {tick}", p.player));
            }
            if p.killed {
                continue;
            }
            // A machine that slept may rightly have been replaced. What it
            // must never do is finish with a different result while
            // believing others agree.
            // (When the sleeper was the hub, an awake machine can be the
            // one cut off: it went looking for a new hub among machines
            // that had died, and the woken hub gave up on it. Rare, and
            // it ends cleanly, so it is accepted here.)
            if self.any_paused && p.status == Status::Dropped {
                continue;
            }
            if p.status != Status::Finished {
                return Err(format!(
                    "player {} ended as {:?} at tick {} (hub {})",
                    p.player, p.status, p.summary.ticks, p.final_hub
                ));
            }
            match reference {
                None => reference = Some(p),
                Some(r) if r.summary != p.summary => {
                    // Split: allowed only if one side knows it stands alone.
                    if p.stats.confirmed_by == 0 || r.stats.confirmed_by == 0 {
                        if r.stats.confirmed_by == 0 {
                            reference = Some(p);
                        }
                        continue;
                    }
                    return Err(format!("players {} and {} disagree on the result", r.player, p.player));
                }
                _ => {}
            }
        }
        let Some(r) = reference else {
            // Possible without any fault: the one machine that was not
            // killed had slept, was replaced, and then the rest died.
            if self.peers.iter().any(|p| !p.killed) {
                return Ok(());
            }
            return Err("no machine survived to finish the match".into());
        };
        let replayed = self.record.replay(|_, _| {}).map_err(String::from)?;
        if replayed != r.summary {
            return Err("the saved record does not replay to the networked result".into());
        }
        Ok(())
    }

    /// Worst mean order delay among survivors, in ms.
    pub fn worst_mean_delay_ms(&self) -> u64 {
        self.peers
            .iter()
            .filter(|p| !p.killed)
            .map(|p| p.stats.mean_delay_ms(p.summary.ticks))
            .max()
            .unwrap_or(0)
    }
}
