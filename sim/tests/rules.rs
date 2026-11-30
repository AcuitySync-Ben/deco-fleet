//! Behaviour checks for the test-bed rules and the record format.

use sim::rng::{stream, Pcg32};
use sim::{Admiral, Fx, MatchConfig, Order, OrderKind, Outcome, Record, Runner, TimedOrder, Tuning, Vec2, World};

fn config(seed: u64) -> MatchConfig {
    let mut tuning = Tuning::standard();
    tuning.map_half = 1200;
    MatchConfig { seed, players: 4, ships_per_player: 5, max_ticks: 1500, ai_mask: 0, tuning }
}

#[test]
fn ai_admiral_orders_are_always_legal() {
    for seed in 0..20 {
        let cfg = config(seed);
        let mut world = World::new(cfg.clone()).unwrap();
        let mut admirals: Vec<Admiral> = (0..cfg.players).map(|p| Admiral::new(seed, p)).collect();
        let mut batch = Vec::new();
        let mut issued = 0;
        while !world.is_finished() {
            batch.clear();
            for a in admirals.iter_mut() {
                let from = batch.len();
                a.issue(&world, &mut batch);
                for o in &batch[from..] {
                    assert!(world.order_is_legal(o), "seed {seed} tick {}: {o:?}", world.tick);
                }
            }
            issued += batch.len();
            world.step(&batch);
        }
        assert!(issued > 0);
        assert_eq!(world.counters.orders_rejected, 0);
    }
}

#[test]
fn illegal_orders_are_rejected_not_applied() {
    let mut w = World::new(config(3)).unwrap();
    let before = w.state_hash();
    let far = Fx::from_int(999_999);
    let bad = [
        Order { player: 9, ship: 0, kind: OrderKind::Hold },                    // no such player
        Order { player: 0, ship: 9999, kind: OrderKind::Hold },                 // no such ship
        Order { player: 0, ship: 5, kind: OrderKind::Hold },                    // someone else's ship
        Order { player: 0, ship: 0, kind: OrderKind::Move(Vec2::new(far, far)) }, // off the map
        Order { player: 0, ship: 0, kind: OrderKind::Attack(0) },               // own ship
        Order { player: 0, ship: 0, kind: OrderKind::Attack(10) },              // same team (player 2)
        Order { player: 0, ship: 0, kind: OrderKind::Attack(60000) },           // no such target
    ];
    for o in bad.iter() {
        assert!(!w.order_is_legal(o), "{o:?}");
    }
    let mut clean = World::new(config(3)).unwrap();
    assert_eq!(before, clean.state_hash());
    w.step(&bad);
    clean.step(&[]);
    assert_eq!(w.counters.orders_rejected, bad.len() as u64);
    assert_eq!(w.ships, clean.ships);
}

#[test]
fn heavy_ships_have_inertia_and_a_turn_rate() {
    let mut cfg = config(5);
    cfg.players = 2;
    cfg.ships_per_player = 1;
    cfg.tuning.map_half = 4000;
    cfg.tuning.classes[0].weapon_range = Fx::ZERO; // movement only
    let mut w = World::new(cfg).unwrap();
    let start = w.ships[0].pos;
    // Ship 0 faces +x; order it to a point behind and to the side.
    let dest = Vec2::new(start.x - Fx::from_int(600), start.y + Fx::from_int(600));
    w.step(&[Order { player: 0, ship: 0, kind: OrderKind::Move(dest) }]);
    let turn_rate = w.cfg.tuning.classes[0].turn_rate;
    assert_eq!(w.ships[0].heading, turn_rate, "turns by at most its turn rate per tick");
    assert_eq!(w.ships[0].vel, Vec2::ZERO, "no thrust while pointing away");
    let mut top = Fx::ZERO;
    for _ in 0..3000 {
        w.step(&[]);
        top = top.max(w.ships[0].vel.len());
    }
    let st = w.cfg.tuning.classes[0];
    assert!(top > Fx::ZERO && top <= st.thrust / st.drag, "top speed is thrust / drag");
    // Cut thrust: it coasts, slowing, rather than stopping dead.
    w.step(&[Order { player: 0, ship: 0, kind: OrderKind::Move(start) }]);
    let moving = w.ships[0].vel.len();
    w.step(&[Order { player: 0, ship: 0, kind: OrderKind::Hold }]);
    let coasting = w.ships[0].vel.len();
    assert!(coasting > Fx::ZERO || moving == Fx::ZERO);
    assert!(coasting <= moving);
}

#[test]
fn weapons_hit_and_ships_die() {
    let mut cfg = config(8);
    cfg.tuning.map_half = 600;
    cfg.max_ticks = 6000;
    let mut run = Runner::new(cfg).unwrap();
    while !run.world.is_finished() {
        run.step(&[]);
    }
    let s = run.finish();
    assert!(s.shots > 0 && s.hits > 0 && s.kills > 0, "{s:?}");
    assert!(matches!(s.outcome, Outcome::Won(_) | Outcome::Draw | Outcome::TimeUp));
}

#[test]
fn overlapping_hulls_are_pushed_apart() {
    let mut cfg = config(1);
    cfg.players = 2;
    cfg.ships_per_player = 1;
    cfg.tuning.classes[0].weapon_range = Fx::ZERO;
    let mut w = World::new(cfg).unwrap();
    w.ships[1].pos = w.ships[0].pos; // exactly coincident
    w.step(&[]);
    assert_eq!(w.counters.ship_contacts, 1);
    let gap = (w.ships[1].pos - w.ships[0].pos).len();
    let r = w.cfg.tuning.classes[0].radius;
    assert!(gap >= r + r - Fx(4), "gap {gap:?}");
}

#[test]
fn record_round_trip_and_hostile_input() {
    let cfg = config(77);
    let orders = vec![
        TimedOrder { tick: 0, order: Order { player: 0, ship: 0, kind: OrderKind::Hold } },
        TimedOrder { tick: 3, order: Order { player: 1, ship: 5, kind: OrderKind::Attack(0) } },
        TimedOrder {
            tick: 3,
            order: Order {
                player: 2,
                ship: 10,
                kind: OrderKind::Move(Vec2::new(Fx::from_int(-40), Fx::from_int(77))),
            },
        },
    ];
    let record = Record { config: cfg, orders };
    let bytes = record.encode();
    assert_eq!(Record::decode(&bytes).unwrap(), record);
    // Every truncation is an error, never a panic.
    for n in 0..bytes.len() {
        assert!(Record::decode(&bytes[..n]).is_err(), "prefix of {n} bytes accepted");
    }
    // Random corruption never panics, in decode or in replay.
    let mut rng = Pcg32::for_stream(1, stream::CHAOS);
    for _ in 0..5000 {
        let mut b = bytes.clone();
        for _ in 0..1 + rng.below(4) {
            let i = rng.below(b.len() as u32) as usize;
            b[i] = rng.next_u32() as u8;
        }
        if let Ok(mut r) = Record::decode(&b) {
            r.config.max_ticks = r.config.max_ticks.min(50);
            let _ = r.replay(|_, _| {});
        }
    }
}
