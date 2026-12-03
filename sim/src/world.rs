//! The simulation state and the tick function.
//!
//! Space is three-dimensional: positions, velocities, facing, gunnery and
//! collision all use x, y and z (z is up). Hulls keep their keels level
//! (no roll) for now. The broad-phase grid sorts ships into vertical
//! columns by x and y only, because fleets spread far wider than tall;
//! the exact tests that follow are fully 3D.
//!
//! Rules for everything in this file: integers and `Fx` only; iterate in
//! index order only; never read a clock, the environment or a hash map.

use crate::ai::Admiral;
use crate::config::*;
use crate::fx::{sq_raw, Fx, Vec3};
use crate::order::{Order, OrderKind};
use crate::rng::{stream, Pcg32};
use crate::trig::{self, Angle, PITCH_LIMIT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShipOrder {
    Hold,
    Move(Vec3),
    Attack(u16),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ship {
    pub id: u16,
    pub owner: u8,
    pub team: u8,
    pub class: u8,
    pub alive: bool,
    pub pos: Vec3,
    pub vel: Vec3,
    /// Facing about the vertical axis.
    pub yaw: Angle,
    /// Bow up (positive) or down, within `PITCH_LIMIT`.
    pub pitch: i16,
    pub hp: i32,
    pub cooldown: u16,
    pub order: ShipOrder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Projectile {
    pub pos: Vec3,
    pub vel: Vec3,
    pub team: u8,
    pub damage: i32,
    pub ttl: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Running,
    /// Team 0 or team 1 destroyed the other side.
    Won(u8),
    /// Both sides wiped out on the same tick.
    Draw,
    /// The clock ran out.
    TimeUp,
}

/// Running totals. Part of the hashed state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub orders_applied: u64,
    pub orders_rejected: u64,
    pub shots: u64,
    pub hits: u64,
    pub kills: u32,
    pub ship_contacts: u64,
}

pub type StateHash = [u8; 32];

pub struct World {
    pub cfg: MatchConfig,
    pub tick: u32,
    pub outcome: Outcome,
    pub ships: Vec<Ship>,
    pub projectiles: Vec<Projectile>,
    pub counters: Counters,
    weapons_rng: Pcg32,
    admirals: Vec<Admiral>,
    // Scratch space below: rebuilt from the state above every tick and
    // never hashed.
    grid_dim: i32,
    cell_start: Vec<u32>,
    cell_items: Vec<u16>,
    scratch_orders: Vec<Order>,
    hash_buf: Vec<u8>,
}

impl World {
    pub fn new(cfg: MatchConfig) -> Result<World, &'static str> {
        cfg.validate()?;
        let half = cfg.tuning.map_half;
        let grid_dim = (2 * half) / CELL_SIZE + 1;
        let mut w = World {
            tick: 0,
            outcome: Outcome::Running,
            ships: Vec::with_capacity(cfg.total_ships() as usize),
            projectiles: Vec::new(),
            counters: Counters::default(),
            weapons_rng: Pcg32::for_stream(cfg.seed, stream::WEAPONS),
            admirals: (0..cfg.players)
                .filter(|p| cfg.ai_mask >> p & 1 == 1)
                .map(|p| Admiral::new(cfg.seed, p))
                .collect(),
            grid_dim,
            cell_start: vec![0; (grid_dim * grid_dim) as usize + 1],
            cell_items: Vec::new(),
            scratch_orders: Vec::new(),
            hash_buf: Vec::new(),
            cfg,
        };
        w.spawn_fleets();
        Ok(w)
    }

    fn spawn_fleets(&mut self) {
        let cfg = &self.cfg;
        let mut rng = Pcg32::for_stream(cfg.seed, stream::SPAWN);
        let half = cfg.tuning.map_half;
        let per_team = cfg.total_ships() / 2;
        // Each team forms a block of ranks facing the enemy.
        let spacing: i32 = 120;
        let usable = (2 * half * 3 / 4) / spacing;
        let rows = (per_team as i32).min(usable.max(1));
        let mut placed = [0i32; 2];
        for p in 0..cfg.players {
            let team = p % 2;
            for s in 0..cfg.ships_per_player {
                let class = if s == 0 { CLASS_FLAGSHIP } else { CLASS_ESCORT };
                let st = &cfg.tuning.classes[class as usize];
                let k = placed[team as usize];
                placed[team as usize] += 1;
                let (col, row) = (k / rows, k % rows);
                let jx = rng.below(21) as i32 - 10;
                let jy = rng.below(21) as i32 - 10;
                // Fleets start spread through the middle half of the
                // battle space's height.
                let hz = cfg.tuning.map_half_z;
                let z = rng.below(hz as u32 + 1) as i32 - hz / 2;
                let depth = half * 5 / 8 + col * spacing + jx;
                let x = if team == 0 { -depth } else { depth };
                let y = (2 * row - (rows - 1)) * spacing / 2 + jy;
                let lim = Fx::from_int(half);
                let pos = Vec3::new(
                    Fx::from_int(x).clamp(-lim, lim),
                    Fx::from_int(y).clamp(-lim, lim),
                    Fx::from_int(z),
                );
                let id = self.ships.len() as u16;
                self.ships.push(Ship {
                    id,
                    owner: p,
                    team,
                    class,
                    alive: true,
                    pos,
                    vel: Vec3::ZERO,
                    yaw: if team == 0 { 0 } else { trig::HALF_TURN },
                    pitch: 0,
                    hp: st.hp,
                    // Stagger first shots so fleets don't fire as one.
                    cooldown: rng.below(st.cooldown as u32) as u16,
                    order: ShipOrder::Hold,
                });
            }
        }
    }

    #[inline]
    pub fn is_finished(&self) -> bool {
        self.outcome != Outcome::Running
    }

    #[inline]
    fn stats(&self, class: u8) -> &ClassStats {
        &self.cfg.tuning.classes[class as usize]
    }

    /// Whether an AI admiral currently runs this player's seat.
    pub fn seat_is_ai(&self, player: u8) -> bool {
        self.admirals.iter().any(|a| a.player() == player)
    }

    /// Whether the rules allow this order right now.
    pub fn order_is_legal(&self, o: &Order) -> bool {
        if o.player >= self.cfg.players {
            return false;
        }
        if o.kind == OrderKind::Takeover {
            return !self.seat_is_ai(o.player);
        }
        let Some(ship) = self.ships.get(o.ship as usize) else {
            return false;
        };
        if ship.owner != o.player || !ship.alive {
            return false;
        }
        match o.kind {
            OrderKind::Hold => true,
            OrderKind::Takeover => false,
            OrderKind::Move(p) => {
                let lim = Fx::from_int(self.cfg.tuning.map_half);
                let lim_z = Fx::from_int(self.cfg.tuning.map_half_z);
                p.x.abs() <= lim && p.y.abs() <= lim && p.z.abs() <= lim_z
            }
            OrderKind::Attack(t) => match self.ships.get(t as usize) {
                Some(target) => target.alive && target.team != ship.team,
                None => false,
            },
        }
    }

    fn apply_order(&mut self, o: &Order) {
        if !self.order_is_legal(o) {
            self.counters.orders_rejected += 1;
            return;
        }
        self.counters.orders_applied += 1;
        if o.kind == OrderKind::Takeover {
            // Keep AI seats in player order so every peer runs them alike.
            let at = self.admirals.partition_point(|a| a.player() < o.player);
            self.admirals.insert(at, Admiral::new(self.cfg.seed, o.player));
            return;
        }
        self.ships[o.ship as usize].order = match o.kind {
            OrderKind::Takeover => return,
            OrderKind::Hold => ShipOrder::Hold,
            OrderKind::Move(p) => ShipOrder::Move(p),
            OrderKind::Attack(t) => ShipOrder::Attack(t),
        };
    }

    /// Advance one tick. `orders` are this tick's player orders, applied in
    /// the order given; illegal ones are counted and ignored. Does nothing
    /// once the match is over.
    pub fn step(&mut self, orders: &[Order]) {
        if self.is_finished() {
            return;
        }
        for o in orders {
            self.apply_order(o);
        }
        self.run_ai_seats();
        self.move_ships();
        self.build_grid();
        self.collide_ships();
        self.build_grid();
        self.fire_weapons();
        self.move_projectiles();
        self.tick += 1;
        self.judge();
    }

    fn run_ai_seats(&mut self) {
        if self.admirals.is_empty() {
            return;
        }
        let mut admirals = core::mem::take(&mut self.admirals);
        let mut buf = core::mem::take(&mut self.scratch_orders);
        for a in admirals.iter_mut() {
            buf.clear();
            a.issue(self, &mut buf);
            for o in buf.iter() {
                self.apply_order(o);
            }
        }
        self.admirals = admirals;
        self.scratch_orders = buf;
    }

    fn move_ships(&mut self) {
        let lim = Fx::from_int(self.cfg.tuning.map_half);
        let lim_z = Fx::from_int(self.cfg.tuning.map_half_z);
        for i in 0..self.ships.len() {
            if !self.ships[i].alive {
                continue;
            }
            let st = *self.stats(self.ships[i].class);
            // Where does the current order want this ship to go?
            let (dest, stop_within) = match self.ships[i].order {
                ShipOrder::Hold => (None, Fx::ZERO),
                ShipOrder::Move(p) => (Some(p), st.radius + st.radius),
                ShipOrder::Attack(t) => {
                    let target = &self.ships[t as usize];
                    if target.alive {
                        (Some(target.pos), Fx(st.weapon_range.0 / 2))
                    } else {
                        self.ships[i].order = ShipOrder::Hold;
                        (None, Fx::ZERO)
                    }
                }
            };
            let ship = &mut self.ships[i];
            if let Some(dest) = dest {
                let to = dest - ship.pos;
                let arrived = to.len2_raw() <= sq_raw(stop_within);
                if arrived && matches!(ship.order, ShipOrder::Move(_)) {
                    ship.order = ShipOrder::Hold;
                } else {
                    // Swing the bow toward the destination, in bearing and
                    // in elevation, each at most the turn rate per tick.
                    let rate = st.turn_rate as i16;
                    let yaw_off = trig::atan2(to.y, to.x).wrapping_sub(ship.yaw) as i16;
                    ship.yaw = ship.yaw.wrapping_add(yaw_off.clamp(-rate, rate) as u16);
                    let want_pitch = trig::pitch_of(to).clamp(-PITCH_LIMIT, PITCH_LIMIT);
                    ship.pitch += (want_pitch - ship.pitch).clamp(-rate, rate);
                    // Thrust only when the bow is within a quarter turn of
                    // the destination. Thrust is always along the bow.
                    let bow = trig::forward(ship.yaw, ship.pitch);
                    if !arrived && bow.dot_raw(to) > 0 {
                        ship.vel += bow.scale(st.thrust);
                    }
                }
            }
            ship.vel -= ship.vel.scale(st.drag);
            ship.pos += ship.vel;
            // Map edge: stop dead against it.
            if ship.pos.x < -lim || ship.pos.x > lim {
                ship.pos.x = ship.pos.x.clamp(-lim, lim);
                ship.vel.x = Fx::ZERO;
            }
            if ship.pos.y < -lim || ship.pos.y > lim {
                ship.pos.y = ship.pos.y.clamp(-lim, lim);
                ship.vel.y = Fx::ZERO;
            }
            if ship.pos.z < -lim_z || ship.pos.z > lim_z {
                ship.pos.z = ship.pos.z.clamp(-lim_z, lim_z);
                ship.vel.z = Fx::ZERO;
            }
        }
    }

    #[inline]
    fn cell_coord(&self, v: Fx) -> i32 {
        let c = (v.0 + ((self.cfg.tuning.map_half as i64) << Fx::FRAC))
            >> (Fx::FRAC + CELL_SHIFT);
        (c as i32).clamp(0, self.grid_dim - 1)
    }

    #[inline]
    fn cell_of(&self, p: Vec3) -> (i32, i32) {
        (self.cell_coord(p.x), self.cell_coord(p.y))
    }

    /// Counting sort of living ships into grid cells. Within a cell, ships
    /// are in ascending id order.
    fn build_grid(&mut self) {
        let dim = self.grid_dim;
        let mut start = core::mem::take(&mut self.cell_start);
        let mut items = core::mem::take(&mut self.cell_items);
        start.iter_mut().for_each(|c| *c = 0);
        let mut alive = 0usize;
        for s in self.ships.iter().filter(|s| s.alive) {
            let (cx, cy) = self.cell_of(s.pos);
            start[(cy * dim + cx) as usize + 1] += 1;
            alive += 1;
        }
        for c in 1..start.len() {
            start[c] += start[c - 1];
        }
        items.clear();
        items.resize(alive, 0);
        // Fill back to front so each cell ends up in ascending id order
        // and `start` is left pointing at each cell's first item.
        for s in self.ships.iter().rev().filter(|s| s.alive) {
            let (cx, cy) = self.cell_of(s.pos);
            let c = (cy * dim + cx) as usize + 1;
            start[c] -= 1;
            items[start[c] as usize] = s.id;
        }
        // After the fill, start[c + 1] holds the first index of cell c.
        self.cell_start = start;
        self.cell_items = items;
    }

    /// Items of cell (cx, cy); empty if the cell is off the grid.
    #[inline]
    fn cell_range(&self, cx: i32, cy: i32) -> core::ops::Range<usize> {
        if cx < 0 || cy < 0 || cx >= self.grid_dim || cy >= self.grid_dim {
            return 0..0;
        }
        let c = (cy * self.grid_dim + cx) as usize;
        let lo = self.cell_start[c + 1] as usize;
        let hi = if c + 2 < self.cell_start.len() {
            self.cell_start[c + 2] as usize
        } else {
            self.cell_items.len()
        };
        lo..hi
    }

    /// Sphere against sphere: push overlapping hulls apart and cancel the
    /// speed at which they were closing.
    fn collide_ships(&mut self) {
        for i in 0..self.ships.len() {
            if !self.ships[i].alive {
                continue;
            }
            let (cx, cy) = self.cell_of(self.ships[i].pos);
            for ny in cy - 1..=cy + 1 {
                for nx in cx - 1..=cx + 1 {
                    for k in self.cell_range(nx, ny) {
                        let j = self.cell_items[k] as usize;
                        if j > i {
                            self.collide_pair(i, j);
                        }
                    }
                }
            }
        }
    }

    fn collide_pair(&mut self, i: usize, j: usize) {
        let (a, b) = (&self.ships[i], &self.ships[j]);
        let rsum = self.stats(a.class).radius + self.stats(b.class).radius;
        let delta = b.pos - a.pos;
        let d2 = delta.len2_raw();
        if d2 >= sq_raw(rsum) {
            return;
        }
        let dist = delta.len();
        // Exactly coincident hulls separate along +x.
        let n = if dist.0 == 0 {
            Vec3::new(Fx::ONE, Fx::ZERO, Fx::ZERO)
        } else {
            Vec3::new(delta.x / dist, delta.y / dist, delta.z / dist)
        };
        let push = n.scale(Fx((rsum - dist).0 / 2));
        let rel = b.vel - a.vel;
        let closing = Fx((rel.dot_raw(n) >> Fx::FRAC) as i64);
        let (a, b) = {
            let (lo, hi) = self.ships.split_at_mut(j);
            (&mut lo[i], &mut hi[0])
        };
        a.pos -= push;
        b.pos += push;
        if closing.0 < 0 {
            let half = n.scale(Fx(closing.0 / 2));
            a.vel += half;
            b.vel -= half;
        }
        self.counters.ship_contacts += 1;
    }

    fn fire_weapons(&mut self) {
        for i in 0..self.ships.len() {
            if !self.ships[i].alive {
                continue;
            }
            if self.ships[i].cooldown > 0 {
                self.ships[i].cooldown -= 1;
                continue;
            }
            let st = *self.stats(self.ships[i].class);
            let Some(t) = self.pick_target(i, &st) else {
                continue;
            };
            let me = &self.ships[i];
            let to = self.ships[t].pos - me.pos;
            // Aim straight at the target, off by a random error in bearing
            // and in elevation.
            let span = 2 * st.spread as u32 + 1;
            let off_bearing = self.weapons_rng.below(span) as i32 - st.spread as i32;
            let off_elevation = self.weapons_rng.below(span) as i32 - st.spread as i32;
            let bearing = trig::atan2(to.y, to.x).wrapping_add(off_bearing as u16);
            let elevation = trig::pitch_of(to).wrapping_add(off_elevation as i16);
            self.projectiles.push(Projectile {
                pos: me.pos,
                vel: trig::forward(bearing, elevation).scale(st.proj_speed),
                team: me.team,
                damage: st.damage,
                ttl: st.proj_ttl,
            });
            self.ships[i].cooldown = st.cooldown;
            self.counters.shots += 1;
        }
    }

    /// The ordered target if this ship's guns bear on it, otherwise the
    /// nearest living enemy they bear on (lowest id wins ties). Guns bear
    /// on a target that is in range and inside the firing arc.
    fn pick_target(&self, i: usize, st: &ClassStats) -> Option<usize> {
        let me = &self.ships[i];
        let r2 = sq_raw(st.weapon_range);
        let bow = trig::forward(me.yaw, me.pitch);
        let bears = |other: &Ship| -> Option<i128> {
            let to = other.pos - me.pos;
            let d2 = to.len2_raw();
            if d2 > r2 {
                return None;
            }
            // cos(angle off the bow) >= arc_cos, without dividing.
            let in_arc = bow.dot_raw(to) >= st.arc_cos.0 as i128 * to.len().0 as i128;
            in_arc.then_some(d2)
        };
        if let ShipOrder::Attack(t) = me.order {
            let target = &self.ships[t as usize];
            if target.alive && bears(target).is_some() {
                return Some(t as usize);
            }
        }
        let mut best: Option<(i128, usize)> = None;
        for (j, other) in self.ships.iter().enumerate() {
            if !other.alive || other.team == me.team {
                continue;
            }
            if let Some(d2) = bears(other) {
                if best.is_none_or(|(b, _)| d2 < b) {
                    best = Some((d2, j));
                }
            }
        }
        best.map(|(_, j)| j)
    }

    /// Swept test: each projectile is a capsule from where it was to where
    /// it is now, tested against enemy hull spheres.
    fn move_projectiles(&mut self) {
        let lim = Fx::from_int(self.cfg.tuning.map_half);
        let lim_z = Fx::from_int(self.cfg.tuning.map_half_z);
        let mut shots = core::mem::take(&mut self.projectiles);
        shots.retain_mut(|p| {
            if let Some(victim) = self.first_hit(p) {
                self.counters.hits += 1;
                let s = &mut self.ships[victim];
                s.hp -= p.damage;
                if s.hp <= 0 {
                    s.alive = false;
                    self.counters.kills += 1;
                }
                return false;
            }
            p.pos += p.vel;
            p.ttl -= 1;
            p.ttl > 0 && p.pos.x.abs() <= lim && p.pos.y.abs() <= lim && p.pos.z.abs() <= lim_z
        });
        self.projectiles = shots;
    }

    fn first_hit(&self, p: &Projectile) -> Option<usize> {
        let (cx, cy) = self.cell_of(p.pos);
        let den = p.vel.len2_raw();
        let mut best: Option<(i128, usize)> = None;
        for ny in cy - 1..=cy + 1 {
            for nx in cx - 1..=cx + 1 {
                for k in self.cell_range(nx, ny) {
                    let j = self.cell_items[k] as usize;
                    let s = &self.ships[j];
                    // A ship killed earlier this tick is still in the grid.
                    if !s.alive || s.team == p.team {
                        continue;
                    }
                    let m = s.pos - p.pos;
                    let m2 = m.len2_raw();
                    let t = m.dot_raw(p.vel);
                    let d2 = if t <= 0 || den == 0 {
                        m2
                    } else if t >= den {
                        (m - p.vel).len2_raw()
                    } else {
                        m2 - t * t / den
                    };
                    if d2 > sq_raw(self.stats(s.class).radius) {
                        continue;
                    }
                    let better = match best {
                        None => true,
                        Some((b, bj)) => m2 < b || (m2 == b && j < bj),
                    };
                    if better {
                        best = Some((m2, j));
                    }
                }
            }
        }
        best.map(|(_, j)| j)
    }

    fn judge(&mut self) {
        let mut alive = [false; 2];
        for s in self.ships.iter().filter(|s| s.alive) {
            alive[s.team as usize] = true;
        }
        self.outcome = match alive {
            [true, true] if self.tick >= self.cfg.max_ticks => Outcome::TimeUp,
            [true, true] => Outcome::Running,
            [true, false] => Outcome::Won(0),
            [false, true] => Outcome::Won(1),
            [false, false] => Outcome::Draw,
        };
    }

    /// BLAKE3 over a canonical little-endian encoding of the whole state.
    pub fn state_hash(&mut self) -> StateHash {
        let mut b = core::mem::take(&mut self.hash_buf);
        b.clear();
        b.extend_from_slice(b"deco-fleet/state/");
        put(&mut b, &SIM_VERSION.to_le_bytes());
        put(&mut b, &self.tick.to_le_bytes());
        let outcome: [u8; 2] = match self.outcome {
            Outcome::Running => [0, 0],
            Outcome::Won(t) => [1, t],
            Outcome::Draw => [2, 0],
            Outcome::TimeUp => [3, 0],
        };
        put(&mut b, &outcome);
        let c = &self.counters;
        for v in [c.orders_applied, c.orders_rejected, c.shots, c.hits, c.ship_contacts] {
            put(&mut b, &v.to_le_bytes());
        }
        put(&mut b, &c.kills.to_le_bytes());
        for w in self.weapons_rng.state_words() {
            put(&mut b, &w.to_le_bytes());
        }
        put(&mut b, &(self.admirals.len() as u32).to_le_bytes());
        for a in self.admirals.iter() {
            b.push(a.player());
            for w in a.rng_words() {
                put(&mut b, &w.to_le_bytes());
            }
        }
        put(&mut b, &(self.ships.len() as u32).to_le_bytes());
        for s in self.ships.iter() {
            put(&mut b, &s.id.to_le_bytes());
            b.extend_from_slice(&[s.owner, s.team, s.class, s.alive as u8]);
            put_vec(&mut b, s.pos);
            put_vec(&mut b, s.vel);
            put(&mut b, &s.yaw.to_le_bytes());
            put(&mut b, &s.pitch.to_le_bytes());
            put(&mut b, &s.hp.to_le_bytes());
            put(&mut b, &s.cooldown.to_le_bytes());
            match s.order {
                ShipOrder::Hold => b.push(0),
                ShipOrder::Move(p) => {
                    b.push(1);
                    put_vec(&mut b, p);
                }
                ShipOrder::Attack(t) => {
                    b.push(2);
                    put(&mut b, &t.to_le_bytes());
                }
            }
        }
        put(&mut b, &(self.projectiles.len() as u32).to_le_bytes());
        for p in self.projectiles.iter() {
            put_vec(&mut b, p.pos);
            put_vec(&mut b, p.vel);
            b.push(p.team);
            put(&mut b, &p.damage.to_le_bytes());
            put(&mut b, &p.ttl.to_le_bytes());
        }
        let h = *blake3::hash(&b).as_bytes();
        self.hash_buf = b;
        h
    }
}

#[inline]
fn put(b: &mut Vec<u8>, bytes: &[u8]) {
    b.extend_from_slice(bytes);
}

#[inline]
fn put_vec(b: &mut Vec<u8>, v: Vec3) {
    b.extend_from_slice(&v.x.0.to_le_bytes());
    b.extend_from_slice(&v.y.0.to_le_bytes());
    b.extend_from_slice(&v.z.0.to_le_bytes());
}
