//! Behaviour checks for the test-bed rules and the record format.

use sim::rng::{stream, Pcg32};
use sim::{Admiral, Fx, MatchConfig, Order, OrderKind, Outcome, Record, Runner, TimedOrder, Tuning, Vec3, World};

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
        Order { player: 0, ship: 0, kind: OrderKind::Move(Vec3::new(far, far, Fx::ZERO)) }, // off the map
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
    let dest = Vec3::new(start.x - Fx::from_int(600), start.y + Fx::from_int(600), start.z);
    w.step(&[Order { player: 0, ship: 0, kind: OrderKind::Move(dest) }]);
    let turn_rate = w.cfg.tuning.classes[0].turn_rate;
    assert_eq!(w.ships[0].yaw, turn_rate, "turns by at most its turn rate per tick");
    assert_eq!(w.ships[0].pitch, 0, "a level course needs no pitch");
    assert_eq!(w.ships[0].vel, Vec3::ZERO, "no thrust while pointing away");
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
    cfg.tuning.map_half_z = 300;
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
                kind: OrderKind::Move(Vec3::new(Fx::from_int(-40), Fx::from_int(77), Fx::from_int(-300))),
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

#[test]
fn ships_climb_and_dive() {
    let mut cfg = config(21);
    cfg.players = 2;
    cfg.ships_per_player = 1;
    cfg.tuning.map_half = 4000;
    cfg.tuning.classes[0].weapon_range = Fx::ZERO; // movement only
    let mut w = World::new(cfg).unwrap();
    let start = w.ships[0].pos;
    // A point ahead and well above.
    let dest = Vec3::new(start.x + Fx::from_int(800), start.y, Fx::from_int(700));
    w.step(&[Order { player: 0, ship: 0, kind: OrderKind::Move(dest) }]);
    let rate = w.cfg.tuning.classes[0].turn_rate as i16;
    assert_eq!(w.ships[0].pitch, rate, "the bow rises by at most the turn rate per tick");
    let mut steepest = 0i16;
    for _ in 0..6000 {
        w.step(&[]);
        steepest = steepest.max(w.ships[0].pitch);
    }
    assert!(steepest > 2000, "it pitched up to climb");
    let s = &w.ships[0];
    let miss = (s.pos - dest).len();
    assert!(miss <= Fx::from_int(150), "arrived near the point in 3D, off by {miss:?}");
    assert!(s.pos.z > start.z + Fx::from_int(200), "it gained height");
    // The ceiling is hard: nothing leaves the battle space.
    let lim_z = Fx::from_int(w.cfg.tuning.map_half_z);
    assert!(w.ships.iter().all(|s| s.pos.z.abs() <= lim_z));
}

#[test]
fn guns_reach_across_height_but_only_inside_their_arc() {
    let mut cfg = config(22);
    cfg.players = 2;
    cfg.ships_per_player = 1;
    cfg.tuning.map_half = 2000;
    cfg.tuning.classes[0].spread = 0;
    let base = World::new(cfg).unwrap();

    // Target 400 above and 300 ahead of the bow: inside range and arc.
    let mut w = World::new(base.cfg.clone()).unwrap();
    w.ships[0].pos = Vec3::ZERO;
    w.ships[0].cooldown = 0;
    w.ships[1].pos = Vec3::new(Fx::from_int(300), Fx::ZERO, Fx::from_int(400));
    w.ships[1].cooldown = 1000;
    for _ in 0..40 {
        w.step(&[]);
    }
    assert!(w.counters.shots > 0 && w.counters.hits > 0, "a shot climbed to its target: {:?}", w.counters);

    // Same target dead astern: the guns do not bear. (The target's own
    // guns are kept quiet by its long cooldown.)
    let mut w = World::new(base.cfg.clone()).unwrap();
    w.ships[0].pos = Vec3::ZERO;
    w.ships[0].cooldown = 0;
    w.ships[1].pos = Vec3::new(Fx::from_int(-500), Fx::ZERO, Fx::ZERO);
    w.ships[1].cooldown = 1000;
    for _ in 0..30 {
        w.step(&[]);
    }
    assert_eq!(w.counters.shots, 0, "no shot into the blind arc astern");
}
