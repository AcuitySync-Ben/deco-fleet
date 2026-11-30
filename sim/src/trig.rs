//! Lookup-table trigonometry. Angles are `u16` "binary angles": 65,536
//! units per full turn, so wrap-around is free and exact.
//!
//! The table is built at compile time with integer arithmetic only (a
//! Taylor series in Q48), so no platform's math library is ever consulted.

use crate::fx::{Fx, Vec2};

pub type Angle = u16;

pub const QUARTER_TURN: Angle = 16384;
pub const HALF_TURN: Angle = 32768;

/// Table steps per quarter turn (4,096 distinct directions per turn).
const Q: usize = 1024;
/// pi/2 in Q48.
const PI_HALF_Q48: i128 = 442_139_859_501_777;

const fn sin_q16(i: usize) -> i32 {
    let x: i128 = PI_HALF_Q48 * i as i128 / Q as i128;
    let x2: i128 = (x * x) >> 48;
    let mut term = x;
    let mut sum = x;
    let mut n: i128 = 1;
    while n <= 12 {
        term = -(((term * x2) >> 48) / ((2 * n) * (2 * n + 1)));
        sum += term;
        n += 1;
    }
    ((sum + (1 << 31)) >> 32) as i32
}

const fn build() -> [i32; Q + 1] {
    let mut t = [0i32; Q + 1];
    let mut i = 0;
    while i <= Q {
        t[i] = sin_q16(i);
        i += 1;
    }
    t
}

/// sin for the first quarter turn, Q16 (so 65,536 is one).
pub static SIN_TABLE: [i32; Q + 1] = build();

#[inline]
pub fn sin(a: Angle) -> Fx {
    let idx = (a >> 4) as usize; // 0..4096
    let r = idx & (Q - 1);
    let v = match idx >> 10 {
        0 => SIN_TABLE[r],
        1 => SIN_TABLE[Q - r],
        2 => -SIN_TABLE[r],
        _ => -SIN_TABLE[Q - r],
    };
    Fx(v as i64)
}

#[inline]
pub fn cos(a: Angle) -> Fx {
    sin(a.wrapping_add(QUARTER_TURN))
}

/// Unit vector for a heading.
#[inline]
pub fn dir(a: Angle) -> Vec2 {
    Vec2::new(cos(a), sin(a))
}

/// Angle of the vector (x, y). Integer binary search over the sine table;
/// result is exact to one table step. `atan2(0, 0)` is 0.
pub fn atan2(y: Fx, x: Fx) -> Angle {
    if x.0 == 0 && y.0 == 0 {
        return 0;
    }
    let ax = x.0.unsigned_abs() as u128;
    let ay = y.0.unsigned_abs() as u128;
    // Largest r in 0..=Q with tan(r) <= ay/ax, i.e. sin(r)*ax <= cos(r)*ay.
    let (mut lo, mut hi) = (0usize, Q);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if SIN_TABLE[mid] as u128 * ax <= SIN_TABLE[Q - mid] as u128 * ay {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let r = lo as u32;
    let idx = match (x.0 >= 0, y.0 >= 0) {
        (true, true) => r,
        (false, true) => 2048 - r,
        (false, false) => 2048 + r,
        (true, false) => 4096 - r,
    };
    ((idx & 4095) << 4) as Angle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_endpoints_and_monotone() {
        assert_eq!(SIN_TABLE[0], 0);
        assert_eq!(SIN_TABLE[Q], 65536);
        assert_eq!(SIN_TABLE[Q / 2], 46341); // sin(45 deg) * 65536, rounded
        for i in 1..=Q {
            assert!(SIN_TABLE[i] >= SIN_TABLE[i - 1]);
        }
    }

    #[test]
    fn table_fingerprint() {
        // Pins the exact table contents on every platform.
        let mut h = blake3::Hasher::new();
        for v in SIN_TABLE.iter() {
            h.update(&v.to_le_bytes());
        }
        assert_eq!(
            h.finalize().to_hex().as_str(),
            include_str!("trig_table.blake3").trim()
        );
    }

    #[test]
    fn axes() {
        assert_eq!(sin(0).0, 0);
        assert_eq!(cos(0).0, 65536);
        assert_eq!(sin(QUARTER_TURN).0, 65536);
        assert_eq!(cos(HALF_TURN).0, -65536);
        assert_eq!(sin(HALF_TURN.wrapping_add(QUARTER_TURN)).0, -65536);
    }

    #[test]
    fn atan2_round_trip() {
        for step in 0..4096u32 {
            let a = (step << 4) as Angle;
            let d = dir(a);
            let back = atan2(d.y, d.x);
            let err = (back.wrapping_sub(a) as i16).unsigned_abs();
            assert!(err <= 32, "angle {a} came back as {back}");
        }
        assert_eq!(atan2(Fx::ZERO, Fx::ZERO), 0);
        assert_eq!(atan2(Fx::ONE, Fx::ZERO), QUARTER_TURN);
        assert_eq!(atan2(Fx::ZERO, -Fx::ONE), HALF_TURN);
        assert_eq!(atan2(-Fx::ONE, Fx::ZERO), 49152);
    }
}
