//! Match generation outside the simulation: admirals (and optional junk
//! orders) feed a live run, and everything they issued is captured as a
//! record.

use sim::rng::{stream, Pcg32};
use sim::{Admiral, Fx, MatchConfig, Order, OrderKind, Record, Runner, Summary, TimedOrder, Vec3};

/// Play a match live. Players not covered by `config.ai_mask` get an
/// external AI admiral whose orders are recorded. With `chaos`, random
/// and frequently illegal orders are injected too, to exercise rejection.
pub fn generate(config: MatchConfig, chaos: bool) -> Result<(Record, Summary), &'static str> {
    let mut run = Runner::new(config.clone())?;
    let mut admirals: Vec<Admiral> = (0..config.players)
        .filter(|p| config.ai_mask >> p & 1 == 0)
        .map(|p| Admiral::new(config.seed, p))
        .collect();
    let mut chaos_rng = Pcg32::for_stream(config.seed, stream::CHAOS);
    let mut orders: Vec<TimedOrder> = Vec::new();
    let mut batch: Vec<Order> = Vec::new();
    while !run.world.is_finished() {
        let tick = run.world.tick;
        batch.clear();
        for a in admirals.iter_mut() {
            a.issue(&run.world, &mut batch);
        }
        if chaos && chaos_rng.below(8) == 0 {
            for _ in 0..1 + chaos_rng.below(3) {
                batch.push(junk_order(&mut chaos_rng, &config));
            }
        }
        orders.extend(batch.iter().map(|&order| TimedOrder { tick, order }));
        run.step(&batch);
    }
    Ok((Record { config, orders }, run.finish()))
}

/// An order with every field drawn at random, slightly out of range on
/// purpose. Most are illegal; some happen to be legal.
fn junk_order(rng: &mut Pcg32, c: &MatchConfig) -> Order {
    let ships = c.total_ships();
    let half = c.tuning.map_half as u32;
    let kind = match rng.below(3) {
        0 => {
            let span = 3 * half;
            let x = rng.below(span) as i32 - (span / 2) as i32;
            let y = rng.below(span) as i32 - (span / 2) as i32;
            let span_z = 3 * c.tuning.map_half_z as u32;
            let z = rng.below(span_z) as i32 - (span_z / 2) as i32;
            OrderKind::Move(Vec3::new(Fx::from_int(x), Fx::from_int(y), Fx::from_int(z)))
        }
        1 => OrderKind::Attack(rng.below(ships + 4) as u16),
        _ => OrderKind::Hold,
    };
    Order {
        player: rng.below(c.players as u32 + 2) as u8,
        ship: rng.below(ships + 4) as u16,
        kind,
    }
}
