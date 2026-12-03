//! One player's end of a lockstep match.
//!
//! The rules, from DESIGN.md:
//! - Every player writes one input (a list of orders, usually empty) for
//!   every tick, `delay` ticks ahead of the tick it is simulating. Tick N
//!   runs only once every live player's input for N has arrived.
//! - `delay` adapts between 2 and 6 ticks (100 to 300 ms).
//! - Everyone exchanges a state hash every 20 ticks. A mismatch is a bug:
//!   stop and report.
//! - Star through a player hub: everyone sends to one hub peer, which
//!   forwards. If the hub dies, the next player takes over.
//! - A player silent for 10 seconds is replaced by an AI admiral.
//!
//! Nothing here reads a clock or a socket. The caller passes in the time
//! and incoming messages, and collects outgoing ones.

use crate::msg::{wire_hash, InputEntry, Msg, WireHash, MAX_ORDERS_PER_TICK, NO_SLACK};
use sim::{MatchConfig, Order, OrderKind, Record, Runner, StateHash, Summary, TimedOrder, World};
use std::collections::{BTreeMap, VecDeque};

pub const TICK_MS: u64 = 50;
pub const MIN_DELAY: u32 = 2;
pub const MAX_DELAY: u32 = 6;
/// A silent player is replaced by an AI admiral after this long.
pub const SILENCE_MS: u64 = 10_000;
/// A new hub waits this long for everyone's resync before moving on.
pub const RESYNC_WAIT_MS: u64 = 5_000;
pub const ALIVE_MS: u64 = 250;
/// A gap this long between loop passes means this program was frozen.
pub const FROZEN_MS: u64 = 2_000;
/// Most ticks simulated per frame when catching up.
const MAX_CATCHUP: u32 = 4;
/// Inputs are written at most this many ticks ahead of the simulation,
/// on top of the delay, when the clock is ahead of it.
const AUTHOR_AHEAD: u32 = 10;
/// Inputs further ahead than this are nonsense and ignored.
const MAX_AHEAD: u32 = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Running,
    /// The match ended normally on this peer.
    Finished,
    /// Another peer's state hash differs from ours. Always a bug.
    Desync { tick: u32, with: u8, mine: WireHash, theirs: WireHash },
    /// This peer was replaced by an AI admiral (it went silent, or it was
    /// cut off during a hub change). The match went on without it.
    Dropped,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Sum over simulated ticks of the input delay in force, in ticks.
    pub delay_ticks_sum: u64,
    pub delay_max: u32,
    /// Frames (about 10 ms each) spent waiting for someone's input.
    pub stalled_frames: u64,
    /// The same wait in milliseconds of real time. A frame is not always
    /// 10 ms (Windows timers tick about every 15.6 ms), so this is the
    /// number to show a person. Each waiting frame counts for the time
    /// since the previous frame, at most one tick (50 ms): a frame that
    /// arrives later than that was this program being slow, not a wait.
    pub stalled_ms: u64,
    /// Times this peer moved to a new hub.
    pub hub_changes: u32,
    /// Seats handed to an AI admiral.
    pub drops: u32,
    /// Times this program found it had been frozen (computer asleep).
    pub wakeups: u32,
    /// Other players whose final state hash matched ours.
    pub confirmed_by: u32,
    pub messages_in: u64,
    pub messages_out: u64,
}

impl Stats {
    /// Mean order delay in milliseconds over the match so far.
    pub fn mean_delay_ms(&self, ticks: u32) -> u64 {
        if ticks == 0 {
            0
        } else {
            self.delay_ticks_sum * TICK_MS / ticks as u64
        }
    }
}

struct Seat {
    /// A person's machine was in this seat when the match started.
    human: bool,
    /// An AI admiral runs the seat from this tick on.
    dropped_from: Option<u32>,
    /// Inputs held, by tick. Ticks everyone has simulated are pruned.
    inputs: BTreeMap<u32, Vec<Order>>,
    /// Highest tick T such that every input up to T has been received.
    have_through: i64,
    /// When a message last arrived directly from this player.
    last_heard: u64,
    /// Latest hash point this player has reported reaching.
    last_hash_tick: u32,
    /// Tried as hub and found silent.
    suspect: bool,
    /// Has sent its resync to us as the new hub.
    resynced: bool,
    /// Their hashes for points we have not reached yet.
    hashes: BTreeMap<u32, WireHash>,
    /// Least slack seen on their inputs since our last hash message.
    slack_min: i8,
    /// Time we spent waiting on their input since our last hash message.
    stall_ms: u32,
}

pub struct Peer {
    me: u8,
    hub: u8,
    run: Runner,
    status: Status,
    delay: u32,
    /// Next tick this peer must write an input for.
    next_author: u32,
    local_queue: VecDeque<Order>,
    seats: Vec<Seat>,
    drops: Vec<(u8, u32)>,
    out: Vec<(u8, Msg)>,
    start_ms: u64,
    last_alive_sent: u64,
    last_frame_ms: u64,
    my_hashes: BTreeMap<u32, WireHash>,
    /// Everything fed to the simulation, in order: the match record.
    played: Vec<TimedOrder>,
    /// Set while this peer, as a new hub, is collecting resyncs.
    takeover_deadline: Option<u64>,
    /// Resyncs that arrived before this peer knew it was the hub.
    pending_resyncs: Vec<(u8, Vec<(u8, u32)>, Vec<InputEntry>)>,
    /// Worst slack others reported about our inputs this window.
    reported_slack: i8,
    good_windows: u32,
    /// Bit n set: our inputs ran late n+1 hash windows ago.
    late_history: u8,
    /// Bit per player whose final hash matched ours.
    confirmed: u32,
    pub stats: Stats,
}

impl Peer {
    /// `humans` lists the players that have a machine in the match; every
    /// other seat must already be an AI seat in `config.ai_mask`. All peers
    /// must be built with the same `config`, `humans` and `hub`.
    pub fn new(
        config: MatchConfig,
        me: u8,
        humans: &[u8],
        hub: u8,
        now_ms: u64,
    ) -> Result<Peer, &'static str> {
        if !humans.contains(&me) || !humans.contains(&hub) {
            return Err("this peer and the hub must both be in the player list");
        }
        for p in 0..config.players {
            let ai = config.ai_mask >> p & 1 == 1;
            if ai == humans.contains(&p) {
                return Err("every seat must be exactly one of: a player's, or an AI seat");
            }
        }
        if humans.iter().any(|p| *p >= config.players) {
            return Err("player list names a seat that does not exist");
        }
        let seats = (0..config.players)
            .map(|p| Seat {
                human: humans.contains(&p),
                dropped_from: None,
                inputs: BTreeMap::new(),
                have_through: -1,
                last_heard: now_ms,
                last_hash_tick: 0,
                suspect: false,
                resynced: false,
                hashes: BTreeMap::new(),
                slack_min: NO_SLACK,
                stall_ms: 0,
            })
            .collect();
        Ok(Peer {
            me,
            hub,
            run: Runner::new(config)?,
            status: Status::Running,
            delay: MIN_DELAY,
            next_author: 0,
            local_queue: VecDeque::new(),
            seats,
            drops: Vec::new(),
            out: Vec::new(),
            start_ms: now_ms,
            last_alive_sent: now_ms,
            last_frame_ms: now_ms,
            my_hashes: BTreeMap::new(),
            played: Vec::new(),
            takeover_deadline: None,
            pending_resyncs: Vec::new(),
            reported_slack: NO_SLACK,
            good_windows: 0,
            late_history: 0,
            confirmed: 0,
            stats: Stats::default(),
        })
    }

    /// One line of internal state, for debugging a stuck match.
    pub fn debug_line(&self) -> String {
        let seats: Vec<String> = self
            .seats
            .iter()
            .map(|s| match (s.human, s.dropped_from) {
                (false, _) => "ai".to_string(),
                (true, Some(f)) => format!("x{f}"),
                (true, None) => format!("{}", s.have_through),
            })
            .collect();
        format!(
            "p{} hub={} {:?} tick={} author={} delay={} have=[{}]",
            self.me,
            self.hub,
            self.status,
            self.run.world.tick,
            self.next_author,
            self.delay,
            seats.join(" ")
        )
    }

    pub fn me(&self) -> u8 {
        self.me
    }
    pub fn hub(&self) -> u8 {
        self.hub
    }
    pub fn status(&self) -> &Status {
        &self.status
    }
    pub fn world(&self) -> &World {
        &self.run.world
    }
    pub fn delay_ticks(&self) -> u32 {
        self.delay
    }
    /// One bit per seat: set while a person's machine still plays it.
    pub fn live_humans(&self) -> u32 {
        (0..self.seats.len() as u8).filter(|p| self.is_live_human(*p)).fold(0, |m, p| m | 1 << p)
    }
    pub fn summary(&mut self) -> Summary {
        self.run.summary()
    }

    /// The match so far as a record: replaying it reproduces this peer's
    /// state exactly, with no network.
    pub fn record(&self) -> Record {
        Record { config: self.run.world.cfg.clone(), orders: self.played.clone() }
    }

    /// Queue an order from the local player. It is sent with the next
    /// input and takes effect `delay` ticks later, on every machine.
    pub fn submit(&mut self, mut order: Order) {
        order.player = self.me;
        if order.kind != OrderKind::Takeover && self.local_queue.len() < 1024 {
            self.local_queue.push_back(order);
        }
    }

    /// Messages to send, as (destination player, message).
    pub fn drain_out(&mut self) -> Vec<(u8, Msg)> {
        self.stats.messages_out += self.out.len() as u64;
        core::mem::take(&mut self.out)
    }

    fn is_live_human(&self, p: u8) -> bool {
        let s = &self.seats[p as usize];
        s.human && s.dropped_from.is_none()
    }

    /// Who this peer sends to: the hub sends to every live player, everyone
    /// else sends to the hub only.
    fn neighbours(&self) -> Vec<u8> {
        if self.hub == self.me {
            (0..self.seats.len() as u8)
                .filter(|p| *p != self.me && self.is_live_human(*p))
                .collect()
        } else {
            vec![self.hub]
        }
    }

    fn send_all(&mut self, msg: Msg, except: u8) {
        for p in self.neighbours() {
            if p != except {
                self.out.push((p, msg.clone()));
            }
        }
    }

    /// Every hash point below this has been reached by every live player,
    /// so every input before it is held by everyone.
    fn all_confirmed(&self) -> u32 {
        (0..self.seats.len() as u8)
            .filter(|p| self.is_live_human(*p))
            .map(|p| self.seats[p as usize].last_hash_tick)
            .min()
            .unwrap_or(0)
    }

    /// A message arrived from `from` (the machine it came from directly).
    pub fn handle(&mut self, from: u8, msg: Msg, now_ms: u64) {
        self.stats.messages_in += 1;
        let Some(seat) = self.seats.get_mut(from as usize) else {
            return;
        };
        if !seat.human || from == self.me {
            return;
        }
        seat.last_heard = now_ms;
        let hub = self.hub;
        let i_am_hub = hub == self.me;
        // A player's messages are taken from the player directly or from
        // the hub. (Directly also covers the moment after a hub death when
        // others already treat this peer as the new hub and it has not
        // noticed yet.) Anything else is ignored.
        let origin_ok = move |player: u8| player == from || (!i_am_hub && from == hub);
        match msg {
            Msg::Alive => {}
            Msg::Input(e) => {
                // No check that the player is still live: a forwarded input
                // from before a drop may arrive after the drop notice.
                if !origin_ok(e.player) || e.player == self.me {
                    return;
                }
                let tick = e.tick;
                let player = e.player;
                let forward = i_am_hub.then(|| e.clone());
                if self.store_input(e) {
                    // Links repeat inputs, so the hub forwards only news.
                    if let Some(e) = forward {
                        self.send_all(Msg::Input(e), player);
                    }
                    let slack = (tick as i64 - self.run.world.tick as i64).clamp(-100, 100) as i8;
                    let s = &mut self.seats[player as usize];
                    s.slack_min = s.slack_min.min(slack);
                }
            }
            Msg::Hash { player, tick, hash, slack } => {
                if !origin_ok(player)
                    || player == self.me
                    || player as usize >= self.seats.len()
                    || !self.is_live_human(player)
                {
                    return;
                }
                if i_am_hub && tick > self.seats[player as usize].last_hash_tick {
                    self.send_all(Msg::Hash { player, tick, hash, slack: slack.clone() }, player);
                }
                if let Some(about_me) = slack.get(self.me as usize) {
                    self.reported_slack = self.reported_slack.min(*about_me);
                }
                let world_tick = self.run.world.tick;
                let s = &mut self.seats[player as usize];
                s.last_hash_tick = s.last_hash_tick.max(tick);
                match self.my_hashes.get(&tick).copied() {
                    Some(mine) => self.compare(player, tick, mine, hash),
                    None if tick > world_tick => {
                        s.hashes.insert(tick, hash);
                    }
                    None => {}
                }
            }
            Msg::Drop { player, from_tick } => {
                // Normally only the hub's word counts. But news that this
                // very peer was replaced is taken from anyone: it means the
                // others moved on without us (we slept, or were cut off),
                // even if we still believe we are the hub.
                if player == self.me || (!i_am_hub && from == hub) {
                    self.apply_drop(player, from_tick);
                }
            }
            Msg::Resync { drops, inputs } => {
                if i_am_hub {
                    self.process_resync(from, drops, inputs);
                } else {
                    self.pending_resyncs.push((from, drops, inputs));
                }
            }
        }
    }

    fn compare(&mut self, with: u8, tick: u32, mine: WireHash, theirs: WireHash) {
        if mine != theirs {
            if !matches!(self.status, Status::Desync { .. } | Status::Dropped) {
                self.status = Status::Desync { tick, with, mine, theirs };
            }
        } else if self.run.world.is_finished() && tick == self.run.world.tick {
            // Someone else reached the same end state.
            if self.confirmed & (1 << with) == 0 {
                self.confirmed |= 1 << with;
                self.stats.confirmed_by += 1;
            }
        }
    }

    /// Keep an input if it is new. Returns whether it was.
    fn store_input(&mut self, e: InputEntry) -> bool {
        let world_tick = self.run.world.tick;
        let Some(seat) = self.seats.get_mut(e.player as usize) else {
            return false;
        };
        if !seat.human
            || seat.dropped_from.is_some_and(|f| e.tick >= f)
            || (e.tick as i64) <= seat.have_through
            || e.tick > world_tick.saturating_add(MAX_AHEAD)
            || e.orders.len() > MAX_ORDERS_PER_TICK
            || seat.inputs.contains_key(&e.tick)
        {
            return false;
        }
        seat.inputs.insert(e.tick, e.orders);
        while seat.inputs.contains_key(&((seat.have_through + 1) as u32)) {
            seat.have_through += 1;
        }
        true
    }

    fn apply_drop(&mut self, player: u8, from_tick: u32) {
        let world_tick = self.run.world.tick;
        let Some(seat) = self.seats.get_mut(player as usize) else {
            return;
        };
        if !seat.human || seat.dropped_from.is_some() {
            return;
        }
        seat.dropped_from = Some(from_tick);
        seat.inputs.retain(|t, _| *t < from_tick);
        seat.have_through = seat.have_through.min(from_tick as i64 - 1);
        seat.hashes.clear();
        self.drops.push((player, from_tick));
        self.drops.sort_unstable();
        self.stats.drops += 1;
        if player == self.me || from_tick < world_tick {
            // Either we are the one replaced, or the others agreed on a
            // history we have already left. Stop; the match goes on.
            self.status = Status::Dropped;
        }
    }

    /// Hub only: decide a drop and tell everyone, the dropped player too.
    fn issue_drop(&mut self, player: u8) {
        let from_tick = (self.seats[player as usize].have_through + 1) as u32;
        let targets = self.neighbours();
        self.apply_drop(player, from_tick);
        for p in targets {
            self.out.push((p, Msg::Drop { player, from_tick }));
        }
    }

    /// Hub only. A peer has moved over to us after the old hub died. Merge
    /// what it knows, pass it on, and send back everything we know, so the
    /// two of us (and, through us, everyone) hold the same inputs.
    fn process_resync(&mut self, from: u8, drops: Vec<(u8, u32)>, inputs: Vec<InputEntry>) {
        if !self.is_live_human(from) {
            // Already replaced. Tell it so, and nothing else.
            for (player, from_tick) in self.drops.clone() {
                self.out.push((from, Msg::Drop { player, from_tick }));
            }
            return;
        }
        self.seats[from as usize].resynced = true;
        for (player, from_tick) in drops {
            let unknown = self.seats.get(player as usize).is_some_and(|s| s.dropped_from.is_none());
            if unknown {
                let targets = self.neighbours();
                self.apply_drop(player, from_tick);
                for p in targets {
                    self.out.push((p, Msg::Drop { player, from_tick }));
                }
            }
        }
        for e in inputs {
            if e.player == self.me || e.player as usize >= self.seats.len() {
                continue;
            }
            // Forward even what we already hold: someone else may lack it.
            self.send_all(Msg::Input(e.clone()), from);
            self.store_input(e);
        }
        // Anything we sent this peer before it switched to us was ignored,
        // so repeat all of it. Duplicates are harmless.
        for (player, from_tick) in self.drops.clone() {
            self.out.push((from, Msg::Drop { player, from_tick }));
        }
        for e in self.recent_inputs() {
            self.out.push((from, Msg::Input(e)));
        }
    }

    /// Every recent input this peer holds, oldest first.
    fn recent_inputs(&self) -> Vec<InputEntry> {
        let from = self.all_confirmed();
        let mut v = Vec::new();
        for (p, seat) in self.seats.iter().enumerate() {
            for (tick, orders) in seat.inputs.range(from..) {
                v.push(InputEntry { player: p as u8, tick: *tick, orders: orders.clone() });
            }
        }
        v
    }

    /// The hub went silent: move to the next player in line.
    fn fail_over(&mut self, now_ms: u64) {
        let old = self.hub;
        self.seats[old as usize].suspect = true;
        self.stats.hub_changes += 1;
        let next = (0..self.seats.len() as u8)
            .find(|p| self.is_live_human(*p) && !self.seats[*p as usize].suspect)
            .unwrap_or(self.me);
        self.hub = next;
        if next == self.me {
            self.become_hub(now_ms);
        } else {
            self.seats[next as usize].last_heard = now_ms;
            let msg = Msg::Resync { drops: self.drops.clone(), inputs: self.recent_inputs() };
            self.out.push((next, msg));
        }
    }

    fn become_hub(&mut self, now_ms: u64) {
        for s in self.seats.iter_mut() {
            s.last_heard = now_ms;
            s.resynced = false;
        }
        self.takeover_deadline = Some(now_ms + RESYNC_WAIT_MS);
        for (from, drops, inputs) in core::mem::take(&mut self.pending_resyncs) {
            self.process_resync(from, drops, inputs);
        }
    }

    fn hub_duties(&mut self, now_ms: u64) {
        if let Some(deadline) = self.takeover_deadline {
            let waiting = (0..self.seats.len() as u8).any(|p| {
                let s = &self.seats[p as usize];
                p != self.me && self.is_live_human(p) && !s.suspect && !s.resynced
            });
            if waiting && now_ms < deadline {
                return;
            }
            self.takeover_deadline = None;
            // The dead hubs, and anyone who never resynced, hand their
            // seats to AI admirals from the first tick nobody holds.
            for p in 0..self.seats.len() as u8 {
                let s = &self.seats[p as usize];
                if p != self.me && self.is_live_human(p) && (s.suspect || !s.resynced) {
                    self.issue_drop(p);
                }
            }
        }
        for p in 0..self.seats.len() as u8 {
            let silent = now_ms.saturating_sub(self.seats[p as usize].last_heard) > SILENCE_MS;
            if p != self.me && self.is_live_human(p) && silent {
                self.issue_drop(p);
            }
        }
    }

    fn inputs_ready(&self, tick: u32) -> bool {
        self.seats.iter().all(|s| {
            !s.human || s.dropped_from.is_some_and(|f| tick >= f) || s.have_through >= tick as i64
        })
    }

    /// Write this peer's inputs `delay` ticks ahead. Inputs follow the
    /// clock, not the simulation, so a machine that is briefly behind
    /// (catching up after a slow packet) still sends its inputs on time
    /// and does not hold everyone else up.
    fn author(&mut self, target: u32) {
        if self.status != Status::Running || !self.is_live_human(self.me) {
            return;
        }
        let tick = self.run.world.tick;
        let horizon = target.clamp(tick, tick + AUTHOR_AHEAD) + self.delay;
        while self.next_author <= horizon {
            let take = self.local_queue.len().min(MAX_ORDERS_PER_TICK);
            let orders: Vec<Order> = self.local_queue.drain(..take).collect();
            let e = InputEntry { player: self.me, tick: self.next_author, orders };
            self.send_all(Msg::Input(e.clone()), self.me);
            self.store_input(e);
            self.next_author += 1;
        }
    }

    fn step_once(&mut self) {
        let tick = self.run.world.tick;
        let mut orders: Vec<Order> = Vec::new();
        for (player, from_tick) in self.drops.iter() {
            if *from_tick == tick {
                orders.push(Order { player: *player, ship: 0, kind: OrderKind::Takeover });
            }
        }
        for (p, seat) in self.seats.iter().enumerate() {
            if !seat.human || seat.dropped_from.is_some_and(|f| tick >= f) {
                continue;
            }
            if let Some(input) = seat.inputs.get(&tick) {
                // A player may only order as themselves, and may never
                // write a takeover.
                orders.extend(
                    input.iter().filter(|o| o.player == p as u8 && o.kind != OrderKind::Takeover),
                );
            }
        }
        self.played.extend(orders.iter().map(|&order| TimedOrder { tick, order }));
        self.stats.delay_ticks_sum += self.delay as u64;
        self.stats.delay_max = self.stats.delay_max.max(self.delay);
        let hash = self.run.step(&orders);
        if let Some(hash) = hash {
            self.at_hash_point(hash);
        }
        if self.run.world.is_finished() && self.status == Status::Running {
            self.status = Status::Finished;
        }
    }

    fn at_hash_point(&mut self, hash: StateHash) {
        let hash = wire_hash(&hash);
        let tick = self.run.world.tick;
        self.my_hashes.insert(tick, hash);
        self.seats[self.me as usize].last_hash_tick = tick;
        // Compare with hashes that arrived before we got here.
        for p in 0..self.seats.len() {
            let seat = &mut self.seats[p];
            let theirs = seat.hashes.remove(&tick);
            seat.hashes.retain(|t, _| *t > tick);
            if let Some(theirs) = theirs {
                self.compare(p as u8, tick, hash, theirs);
            }
        }
        // Per player: how many ticks early their inputs arrived at worst,
        // or, if we had to wait on them, minus the wait in units of 10 ms.
        let slack: Vec<i8> = self
            .seats
            .iter_mut()
            .map(|s| {
                let early = core::mem::replace(&mut s.slack_min, NO_SLACK);
                let waited = core::mem::take(&mut s.stall_ms);
                if waited >= 10 {
                    -((waited / 10).min(100) as i8)
                } else {
                    early.max(0)
                }
            })
            .collect();
        self.send_all(Msg::Hash { player: self.me, tick, hash, slack }, self.me);
        // Input delay. Raise it when someone had to wait 20 ms or more on
        // our inputs in two of the last three seconds; a single late
        // second is a passing hitch and not worth slowing every order for.
        // Lower it after eight seconds in a row in which our inputs
        // reached everyone at least two ticks early.
        let worst = core::mem::replace(&mut self.reported_slack, NO_SLACK);
        let late = worst <= -2;
        if late && (self.late_history & 0b11) != 0 {
            self.delay = (self.delay + 1).min(MAX_DELAY);
            self.late_history = 0;
            self.good_windows = 0;
        } else {
            self.late_history = (self.late_history << 1) | late as u8;
            if worst >= 2 && worst != NO_SLACK {
                self.good_windows += 1;
                if self.good_windows >= 8 {
                    self.delay = (self.delay - 1).max(MIN_DELAY);
                    self.good_windows = 0;
                }
            } else {
                self.good_windows = 0;
            }
        }
        // Inputs everyone has simulated are no longer needed.
        let keep_from = self.all_confirmed();
        for s in self.seats.iter_mut() {
            s.inputs.retain(|t, _| *t >= keep_from);
        }
        let oldest = tick.saturating_sub(20 * 60);
        self.my_hashes.retain(|t, _| *t >= oldest);
    }

    /// Call every 10 ms or so. Does the timed work:
    /// heartbeats, silence checks, writing inputs, simulating ticks.
    pub fn frame(&mut self, now_ms: u64) {
        if self.status != Status::Running {
            return;
        }
        // If this program itself was frozen (the computer slept, or was
        // badly stalled), everyone looks silent when it wakes. That is our
        // gap, not theirs: listen for a full silence period before judging
        // anyone, so that word of what happened meanwhile can arrive.
        if now_ms.saturating_sub(self.last_frame_ms) > FROZEN_MS {
            for s in self.seats.iter_mut() {
                s.last_heard = now_ms;
            }
            if let Some(deadline) = self.takeover_deadline.as_mut() {
                *deadline = now_ms + RESYNC_WAIT_MS;
            }
            self.stats.wakeups += 1;
        }
        if now_ms.saturating_sub(self.last_alive_sent) >= ALIVE_MS {
            self.last_alive_sent = now_ms;
            self.send_all(Msg::Alive, self.me);
        }
        if self.hub == self.me {
            self.hub_duties(now_ms);
        } else if now_ms.saturating_sub(self.seats[self.hub as usize].last_heard) > SILENCE_MS {
            self.fail_over(now_ms);
        }
        let target = (now_ms.saturating_sub(self.start_ms) / TICK_MS) as u32;
        self.author(target);
        let mut steps = 0;
        while self.status == Status::Running && self.run.world.tick < target && steps < MAX_CATCHUP {
            if !self.inputs_ready(self.run.world.tick) {
                // Waiting on someone means our clock runs ahead of theirs.
                // Slow ours by the time just waited, so that all machines
                // settle on the pace of the latest one and inputs arrive
                // with time to spare.
                if steps == 0 {
                    let waited = now_ms.saturating_sub(self.last_frame_ms).min(TICK_MS);
                    self.stats.stalled_frames += 1;
                    self.stats.stalled_ms += waited;
                    self.start_ms += waited;
                    let tick = self.run.world.tick;
                    for s in self.seats.iter_mut() {
                        if s.human && s.dropped_from.is_none() && s.have_through < tick as i64 {
                            s.stall_ms += waited as u32;
                        }
                    }
                }
                break;
            }
            self.step_once();
            self.author(target);
            steps += 1;
        }
        // After a long wait, carry on at normal speed instead of sprinting
        // to make up the lost time.
        let tick = self.run.world.tick;
        if tick + 10 < target {
            self.start_ms = now_ms.saturating_sub((tick as u64 + 2) * TICK_MS);
        }
        self.last_frame_ms = now_ms;
    }
}
