//! Match configuration and tuning numbers.
//!
//! Every number here is a prototype placeholder (see DECISIONS.md). The
//! whole config travels inside the match record, so a record is
//! self-contained.

use crate::fx::Fx;

/// Ruleset version of this simulation core. Bump on any behaviour change.
pub const SIM_VERSION: u16 = 1;

pub const TICKS_PER_SECOND: u32 = 20;
/// A state hash is produced every this many ticks.
pub const HASH_INTERVAL: u32 = 20;

pub const MAX_PLAYERS: u8 = 16;
pub const MAX_SHIPS: u32 = 4096;
/// Broad-phase grid cell edge, in world units (a power of two).
pub const CELL_SHIFT: u32 = 7;
pub const CELL_SIZE: i32 = 1 << CELL_SHIFT;

pub const CLASS_FLAGSHIP: u8 = 0;
pub const CLASS_ESCORT: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassStats {
    /// Collision sphere radius.
    pub radius: Fx,
    pub hp: i32,
    /// Acceleration per tick while thrusting.
    pub thrust: Fx,
    /// Fraction of velocity lost per tick (gives inertia and a top speed
    /// of thrust / drag).
    pub drag: Fx,
    /// Max heading change per tick, in binary-angle units (65,536 = turn).
    pub turn_rate: u16,
    pub weapon_range: Fx,
    /// Ticks between shots.
    pub cooldown: u16,
    pub damage: i32,
    /// Projectile speed, units per tick.
    pub proj_speed: Fx,
    /// Projectile lifetime in ticks.
    pub proj_ttl: u16,
    /// Max aim error either side, in binary-angle units, applied
    /// separately to bearing and elevation.
    pub spread: u16,
    /// Firing arc, as the least cosine of the angle between the bow and
    /// the target: 1 is dead ahead only, 0 the forward half, -1 all round.
    pub arc_cos: Fx,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tuning {
    /// The battle space is a box: -map_half to +map_half on the two
    /// horizontal axes,
    pub map_half: i32,
    /// and -map_half_z to +map_half_z vertically.
    pub map_half_z: i32,
    /// An AI admiral issues orders once per this many ticks.
    pub ai_period: u16,
    /// Indexed by ship class: [flagship, escort].
    pub classes: [ClassStats; 2],
}

impl Tuning {
    pub const fn standard() -> Tuning {
        Tuning {
            map_half: 4000,
            map_half_z: 1000,
            ai_period: 40,
            classes: [
                // Flagship: big, tough, slow to turn. Top speed 4/5 unit per tick.
                ClassStats {
                    radius: Fx::from_int(50),
                    hp: 2000,
                    thrust: Fx::from_ratio(8, 1000),
                    drag: Fx::from_ratio(1, 100),
                    turn_rate: 60,
                    weapon_range: Fx::from_int(1500),
                    cooldown: 20,
                    damage: 40,
                    proj_speed: Fx::from_int(30),
                    proj_ttl: 60,
                    spread: 200,
                    // Cannot fire into the 60 degrees dead astern.
                    arc_cos: Fx::from_ratio(-1, 2),
                },
                // Escort: lighter and handier. Top speed 2 units per tick.
                ClassStats {
                    radius: Fx::from_int(20),
                    hp: 400,
                    thrust: Fx::from_ratio(2, 100),
                    drag: Fx::from_ratio(1, 100),
                    turn_rate: 180,
                    weapon_range: Fx::from_int(1200),
                    cooldown: 40,
                    damage: 25,
                    proj_speed: Fx::from_int(30),
                    proj_ttl: 50,
                    spread: 300,
                    // Forward half only.
                    arc_cos: Fx::ZERO,
                },
            ],
        }
    }

    /// Benchmark tuning: nobody dies and everyone fires constantly, so the
    /// ship and projectile counts stay at their worst case for the whole
    /// run. `shots_per_ship` projectiles stay in flight per ship.
    pub fn stress(shots_per_ship: u16) -> Tuning {
        let mut t = Tuning::standard();
        let cooldown = 8;
        for c in t.classes.iter_mut() {
            c.hp = i32::MAX / 2;
            c.damage = 0;
            c.weapon_range = Fx::from_int(32000);
            c.arc_cos = Fx::from_int(-1);
            c.cooldown = cooldown;
            c.proj_ttl = cooldown * shots_per_ship;
        }
        t
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchConfig {
    pub seed: u64,
    /// Even, 2..=16. Players alternate teams: even ids team 0, odd team 1.
    pub players: u8,
    /// First ship of each player is a flagship, the rest are escorts.
    pub ships_per_player: u16,
    pub max_ticks: u32,
    /// Bit p set: player p is run by an in-simulation AI admiral.
    pub ai_mask: u32,
    pub tuning: Tuning,
}

impl MatchConfig {
    pub fn total_ships(&self) -> u32 {
        self.players as u32 * self.ships_per_player as u32
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.players < 2 || self.players > MAX_PLAYERS || self.players % 2 != 0 {
            return Err("players must be even and between 2 and 16");
        }
        if self.ships_per_player == 0 || self.total_ships() > MAX_SHIPS {
            return Err("ship count out of range");
        }
        if self.max_ticks == 0 || self.max_ticks > 20 * 60 * 60 * 4 {
            return Err("max_ticks out of range");
        }
        if self.ai_mask >> self.players != 0 {
            return Err("ai_mask names a player that does not exist");
        }
        let t = &self.tuning;
        if t.map_half < 256 || t.map_half > 16384 {
            return Err("map_half out of range");
        }
        if t.map_half_z < 64 || t.map_half_z > 4096 || t.map_half_z > t.map_half {
            return Err("map_half_z out of range");
        }
        if t.ai_period == 0 {
            return Err("ai_period must be at least 1");
        }
        let cell = Fx::from_int(CELL_SIZE);
        let zero = Fx::ZERO;
        for c in t.classes.iter() {
            if c.radius <= zero || c.radius + c.radius > cell {
                return Err("radius must be positive and at most half a grid cell");
            }
            if c.proj_speed <= zero || c.proj_speed > Fx::from_int(64) {
                return Err("projectile speed out of range");
            }
            if c.hp <= 0 || c.damage < 0 {
                return Err("hp must be positive and damage non-negative");
            }
            if c.thrust < zero || c.thrust > Fx::from_int(4) {
                return Err("thrust out of range");
            }
            if c.drag < zero || c.drag > Fx::ONE {
                return Err("drag must be between 0 and 1");
            }
            if c.cooldown == 0 || c.proj_ttl == 0 {
                return Err("cooldown and projectile lifetime must be at least 1");
            }
            if c.weapon_range < zero || c.weapon_range > Fx::from_int(65536) {
                return Err("weapon range out of range");
            }
            if c.arc_cos < Fx::from_int(-1) || c.arc_cos > Fx::ONE {
                return Err("firing arc must be between -1 and 1");
            }
            if c.turn_rate > 16384 || c.spread > 16384 {
                return Err("turn rate and spread must be at most a quarter turn");
            }
        }
        // Broad-phase guarantee: anything a projectile can hit in one tick
        // lies within one cell of its starting cell.
        let max_r = t.classes[0].radius.max(t.classes[1].radius);
        let max_v = t.classes[0].proj_speed.max(t.classes[1].proj_speed);
        if max_r + max_v > cell {
            return Err("projectile speed plus ship radius must fit in one grid cell");
        }
        Ok(())
    }
}
