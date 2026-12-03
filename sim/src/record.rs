//! Match records: a config plus the list of orders, nothing else. Replaying
//! a record reproduces the whole match.
//!
//! Phase 0 container format `DFR` version 1 (version 0 was the flat,
//! two-dimensional test bed): little-endian binary, not yet
//! signed and not frozen (formats freeze at the end of Phase 2).

use crate::config::*;
use crate::fx::{Fx, Vec3};
use crate::order::{Order, OrderKind, TimedOrder};
use crate::world::{Outcome, StateHash, World};

pub const MAGIC: [u8; 4] = *b"DFR\0";
pub const FORMAT_VERSION: u16 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub config: MatchConfig,
    /// Sorted by tick; ties keep their order.
    pub orders: Vec<TimedOrder>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub ticks: u32,
    pub outcome: Outcome,
    pub final_hash: StateHash,
    /// BLAKE3 over every periodic hash plus the final one, in order.
    pub chain_digest: StateHash,
    pub ships_alive: u32,
    pub shots: u64,
    pub hits: u64,
    pub kills: u32,
    pub ship_contacts: u64,
    pub orders_applied: u64,
    pub orders_rejected: u64,
}

/// Drives a world tick by tick, producing a hash every `HASH_INTERVAL`
/// ticks and one for the final state. Used by replay and by live runs so
/// both hash at exactly the same moments.
pub struct Runner {
    pub world: World,
    chain: blake3::Hasher,
}

impl Runner {
    pub fn new(config: MatchConfig) -> Result<Runner, &'static str> {
        Ok(Runner { world: World::new(config)?, chain: blake3::Hasher::new() })
    }

    /// Step once. Returns a hash if this tick is a hash point.
    pub fn step(&mut self, orders: &[Order]) -> Option<StateHash> {
        self.world.step(orders);
        if self.world.tick % HASH_INTERVAL == 0 || self.world.is_finished() {
            let h = self.world.state_hash();
            self.chain.update(&h);
            Some(h)
        } else {
            None
        }
    }

    /// Totals and hashes so far (the final ones, once the match is over).
    pub fn summary(&mut self) -> Summary {
        let chain_digest = *self.chain.clone().finalize().as_bytes();
        let w = &mut self.world;
        Summary {
            ticks: w.tick,
            outcome: w.outcome,
            final_hash: w.state_hash(),
            chain_digest,
            ships_alive: w.ships.iter().filter(|s| s.alive).count() as u32,
            shots: w.counters.shots,
            hits: w.counters.hits,
            kills: w.counters.kills,
            ship_contacts: w.counters.ship_contacts,
            orders_applied: w.counters.orders_applied,
            orders_rejected: w.counters.orders_rejected,
        }
    }

    pub fn finish(mut self) -> Summary {
        self.summary()
    }
}

impl Record {
    /// Play the record to the end. `on_hash(tick, hash)` is called at every
    /// hash point.
    pub fn replay(
        &self,
        mut on_hash: impl FnMut(u32, &StateHash),
    ) -> Result<Summary, &'static str> {
        let mut run = Runner::new(self.config.clone())?;
        let mut next = 0usize;
        let mut batch: Vec<Order> = Vec::new();
        while !run.world.is_finished() {
            let tick = run.world.tick;
            batch.clear();
            while next < self.orders.len() && self.orders[next].tick <= tick {
                if self.orders[next].tick == tick {
                    batch.push(self.orders[next].order);
                }
                next += 1;
            }
            if let Some(h) = run.step(&batch) {
                on_hash(run.world.tick, &h);
            }
        }
        Ok(run.finish())
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(256 + self.orders.len() * 24);
        b.extend_from_slice(&MAGIC);
        b.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        b.extend_from_slice(&SIM_VERSION.to_le_bytes());
        put_config(&mut b, &self.config);
        b.extend_from_slice(&(self.orders.len() as u32).to_le_bytes());
        for t in self.orders.iter() {
            b.extend_from_slice(&t.tick.to_le_bytes());
            put_order(&mut b, &t.order);
        }
        b
    }

    /// Parse and validate. Never panics on bad input.
    pub fn decode(bytes: &[u8]) -> Result<Record, &'static str> {
        let mut r = Reader::new(bytes);
        if r.take(4)? != MAGIC {
            return Err("not a match record (bad magic)");
        }
        if r.u16()? != FORMAT_VERSION {
            return Err("unknown record format version");
        }
        if r.u16()? != SIM_VERSION {
            return Err("record was made by a different ruleset version");
        }
        let config = read_config(&mut r)?;
        let n = r.u32()? as usize;
        // Smallest order is 8 bytes; refuse counts the file can't hold.
        if n > bytes.len() / 8 {
            return Err("order count exceeds file size");
        }
        let mut orders = Vec::with_capacity(n);
        let mut last_tick = 0u32;
        for _ in 0..n {
            let tick = r.u32()?;
            if tick < last_tick {
                return Err("orders are not sorted by tick");
            }
            last_tick = tick;
            let order = read_order(&mut r)?;
            orders.push(TimedOrder { tick, order });
        }
        if !r.at_end() {
            return Err("trailing bytes after the last order");
        }
        Ok(Record { config, orders })
    }
}

/// Append the config in its record encoding.
pub fn put_config(b: &mut Vec<u8>, c: &MatchConfig) {
    b.extend_from_slice(&c.seed.to_le_bytes());
    b.push(c.players);
    b.extend_from_slice(&c.ships_per_player.to_le_bytes());
    b.extend_from_slice(&c.max_ticks.to_le_bytes());
    b.extend_from_slice(&c.ai_mask.to_le_bytes());
    b.extend_from_slice(&c.tuning.map_half.to_le_bytes());
    b.extend_from_slice(&c.tuning.map_half_z.to_le_bytes());
    b.extend_from_slice(&c.tuning.ai_period.to_le_bytes());
    for s in c.tuning.classes.iter() {
        b.extend_from_slice(&s.radius.0.to_le_bytes());
        b.extend_from_slice(&s.hp.to_le_bytes());
        b.extend_from_slice(&s.thrust.0.to_le_bytes());
        b.extend_from_slice(&s.drag.0.to_le_bytes());
        b.extend_from_slice(&s.turn_rate.to_le_bytes());
        b.extend_from_slice(&s.weapon_range.0.to_le_bytes());
        b.extend_from_slice(&s.cooldown.to_le_bytes());
        b.extend_from_slice(&s.damage.to_le_bytes());
        b.extend_from_slice(&s.proj_speed.0.to_le_bytes());
        b.extend_from_slice(&s.proj_ttl.to_le_bytes());
        b.extend_from_slice(&s.spread.to_le_bytes());
        b.extend_from_slice(&s.arc_cos.0.to_le_bytes());
    }
}

/// Append one order in its record encoding.
pub fn put_order(b: &mut Vec<u8>, o: &Order) {
    b.push(o.player);
    b.extend_from_slice(&o.ship.to_le_bytes());
    match o.kind {
        OrderKind::Move(p) => {
            b.push(0);
            b.extend_from_slice(&p.x.0.to_le_bytes());
            b.extend_from_slice(&p.y.0.to_le_bytes());
            b.extend_from_slice(&p.z.0.to_le_bytes());
        }
        OrderKind::Attack(target) => {
            b.push(1);
            b.extend_from_slice(&target.to_le_bytes());
        }
        OrderKind::Hold => b.push(2),
        OrderKind::Takeover => b.push(3),
    }
}

/// Read and validate a config.
pub fn read_config(r: &mut Reader) -> Result<MatchConfig, &'static str> {
    let seed = r.u64()?;
    let players = r.u8()?;
    let ships_per_player = r.u16()?;
    let max_ticks = r.u32()?;
    let ai_mask = r.u32()?;
    let map_half = r.i32()?;
    let map_half_z = r.i32()?;
    let ai_period = r.u16()?;
    let mut class = || -> Result<ClassStats, &'static str> {
        Ok(ClassStats {
            radius: Fx(r.i64()?),
            hp: r.i32()?,
            thrust: Fx(r.i64()?),
            drag: Fx(r.i64()?),
            turn_rate: r.u16()?,
            weapon_range: Fx(r.i64()?),
            cooldown: r.u16()?,
            damage: r.i32()?,
            proj_speed: Fx(r.i64()?),
            proj_ttl: r.u16()?,
            spread: r.u16()?,
            arc_cos: Fx(r.i64()?),
        })
    };
    let classes = [class()?, class()?];
    let config = MatchConfig {
        seed,
        players,
        ships_per_player,
        max_ticks,
        ai_mask,
        tuning: Tuning { map_half, map_half_z, ai_period, classes },
    };
    config.validate()?;
    Ok(config)
}

/// Read one order.
pub fn read_order(r: &mut Reader) -> Result<Order, &'static str> {
    let player = r.u8()?;
    let ship = r.u16()?;
    let kind = match r.u8()? {
        0 => OrderKind::Move(Vec3::new(Fx(r.i64()?), Fx(r.i64()?), Fx(r.i64()?))),
        1 => OrderKind::Attack(r.u16()?),
        2 => OrderKind::Hold,
        3 => OrderKind::Takeover,
        _ => return Err("unknown order kind"),
    };
    Ok(Order { player, ship, kind })
}

/// Bounds-checked little-endian reader. Every method returns an error at
/// end of input; none panics.
pub struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8]) -> Reader<'a> {
        Reader { b, at: 0 }
    }
    pub fn at_end(&self) -> bool {
        self.at == self.b.len()
    }
    pub fn remaining(&self) -> usize {
        self.b.len() - self.at
    }
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], &'static str> {
        let end = self.at.checked_add(n).ok_or("record truncated")?;
        let s = self.b.get(self.at..end).ok_or("record truncated")?;
        self.at = end;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8, &'static str> {
        Ok(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> Result<u16, &'static str> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    pub fn u32(&mut self) -> Result<u32, &'static str> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn i32(&mut self) -> Result<i32, &'static str> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn u64(&mut self) -> Result<u64, &'static str> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    pub fn i64(&mut self) -> Result<i64, &'static str> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}

/// Lower-case hex of a hash.
pub fn hex(h: &StateHash) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(64);
    for byte in h {
        s.push(DIGITS[(byte >> 4) as usize] as char);
        s.push(DIGITS[(byte & 15) as usize] as char);
    }
    s
}
