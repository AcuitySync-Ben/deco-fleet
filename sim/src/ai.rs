//! The AI admiral. For Phase 0 it issues random but always legal orders,
//! so matches can be generated without players.
//!
//! It only reads the world and its own seeded generator, so it produces
//! the same orders on every machine. It can sit inside the simulation (an
//! AI seat, `MatchConfig::ai_mask`) or outside it, feeding a recorder.

use crate::fx::{Fx, Vec3};
use crate::order::{Order, OrderKind};
use crate::rng::{stream, Pcg32};
use crate::world::World;

#[derive(Clone, Debug)]
pub struct Admiral {
    player: u8,
    rng: Pcg32,
}

impl Admiral {
    pub fn new(match_seed: u64, player: u8) -> Admiral {
        Admiral {
            player,
            rng: Pcg32::for_stream(match_seed, stream::AI_BASE + player as u64),
        }
    }

    pub fn player(&self) -> u8 {
        self.player
    }

    pub fn rng_words(&self) -> [u64; 2] {
        self.rng.state_words()
    }

    /// Append this tick's orders (usually none) to `out`.
    pub fn issue(&mut self, w: &World, out: &mut Vec<Order>) {
        let period = w.cfg.tuning.ai_period as u32;
        // Offset each admiral so they don't all act on the same tick.
        if (w.tick + self.player as u32 * 3) % period != 0 {
            return;
        }
        let team = self.player % 2;
        let mine = w
            .ships
            .iter()
            .filter(|s| s.alive && s.owner == self.player)
            .count() as u32;
        let foes = w.ships.iter().filter(|s| s.alive && s.team != team).count() as u32;
        if mine == 0 {
            return;
        }
        let half = w.cfg.tuning.map_half;
        let n_orders = 1 + self.rng.below(3);
        for _ in 0..n_orders {
            let pick = self.rng.below(mine) as usize;
            let ship = w
                .ships
                .iter()
                .filter(|s| s.alive && s.owner == self.player)
                .nth(pick)
                .map(|s| s.id)
                .unwrap_or(0);
            let roll = self.rng.below(100);
            let kind = if roll < 45 && foes > 0 {
                let pick = self.rng.below(foes) as usize;
                let target = w
                    .ships
                    .iter()
                    .filter(|s| s.alive && s.team != team)
                    .nth(pick)
                    .map(|s| s.id)
                    .unwrap_or(0);
                OrderKind::Attack(target)
            } else if roll < 90 {
                let span = 2 * half as u32 + 1;
                let x = self.rng.below(span) as i32 - half;
                let y = self.rng.below(span) as i32 - half;
                let half_z = w.cfg.tuning.map_half_z;
                let z = self.rng.below(2 * half_z as u32 + 1) as i32 - half_z;
                OrderKind::Move(Vec3::new(Fx::from_int(x), Fx::from_int(y), Fx::from_int(z)))
            } else {
                OrderKind::Hold
            };
            out.push(Order { player: self.player, ship, kind });
        }
    }
}
