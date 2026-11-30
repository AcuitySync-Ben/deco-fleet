//! Fixed-point numbers: signed 64-bit, 16 fractional bits ("Q47.16").
//!
//! Every operation is integer-only and wraps explicitly, so the result is
//! bit-identical on every CPU, OS, compiler setting and optimisation level.

use core::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Hash)]
pub struct Fx(pub i64);

impl Fx {
    pub const FRAC: u32 = 16;
    pub const ZERO: Fx = Fx(0);
    pub const ONE: Fx = Fx(1 << Self::FRAC);

    #[inline]
    pub const fn from_int(i: i32) -> Fx {
        Fx((i as i64) << Self::FRAC)
    }

    /// `n / d` as a fixed-point constant (truncating integer division).
    #[inline]
    pub const fn from_ratio(n: i64, d: i64) -> Fx {
        Fx((n << Self::FRAC) / d)
    }

    #[inline]
    pub const fn raw(self) -> i64 {
        self.0
    }

    /// Whole part, rounded toward negative infinity.
    #[inline]
    pub const fn floor_int(self) -> i64 {
        self.0 >> Self::FRAC
    }

    #[inline]
    pub fn abs(self) -> Fx {
        Fx(self.0.wrapping_abs())
    }

    #[inline]
    pub fn clamp(self, lo: Fx, hi: Fx) -> Fx {
        if self.0 < lo.0 {
            lo
        } else if self.0 > hi.0 {
            hi
        } else {
            self
        }
    }
}

impl Add for Fx {
    type Output = Fx;
    #[inline]
    fn add(self, o: Fx) -> Fx {
        Fx(self.0.wrapping_add(o.0))
    }
}
impl Sub for Fx {
    type Output = Fx;
    #[inline]
    fn sub(self, o: Fx) -> Fx {
        Fx(self.0.wrapping_sub(o.0))
    }
}
impl Neg for Fx {
    type Output = Fx;
    #[inline]
    fn neg(self) -> Fx {
        Fx(self.0.wrapping_neg())
    }
}
impl Mul for Fx {
    type Output = Fx;
    #[inline]
    fn mul(self, o: Fx) -> Fx {
        Fx(((self.0 as i128 * o.0 as i128) >> Self::FRAC) as i64)
    }
}
impl Div for Fx {
    type Output = Fx;
    /// Division by zero yields zero (defined, never a panic).
    #[inline]
    fn div(self, o: Fx) -> Fx {
        if o.0 == 0 {
            Fx(0)
        } else {
            Fx((((self.0 as i128) << Self::FRAC) / o.0 as i128) as i64)
        }
    }
}
impl AddAssign for Fx {
    #[inline]
    fn add_assign(&mut self, o: Fx) {
        *self = *self + o;
    }
}
impl SubAssign for Fx {
    #[inline]
    fn sub_assign(&mut self, o: Fx) {
        *self = *self - o;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub struct Vec2 {
    pub x: Fx,
    pub y: Fx,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: Fx::ZERO, y: Fx::ZERO };

    #[inline]
    pub const fn new(x: Fx, y: Fx) -> Vec2 {
        Vec2 { x, y }
    }

    #[inline]
    pub fn scale(self, k: Fx) -> Vec2 {
        Vec2::new(self.x * k, self.y * k)
    }

    /// Dot product of the raw values (scale 2^32). Exact, no overflow.
    #[inline]
    pub fn dot_raw(self, o: Vec2) -> i128 {
        self.x.0 as i128 * o.x.0 as i128 + self.y.0 as i128 * o.y.0 as i128
    }

    /// Squared length of the raw values (scale 2^32). Exact, no overflow.
    #[inline]
    pub fn len2_raw(self) -> i128 {
        self.dot_raw(self)
    }

    /// Length, rounded down.
    #[inline]
    pub fn len(self) -> Fx {
        Fx((self.len2_raw() as u128).isqrt() as i64)
    }
}

impl Add for Vec2 {
    type Output = Vec2;
    #[inline]
    fn add(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x + o.x, self.y + o.y)
    }
}
impl Sub for Vec2 {
    type Output = Vec2;
    #[inline]
    fn sub(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x - o.x, self.y - o.y)
    }
}
impl AddAssign for Vec2 {
    #[inline]
    fn add_assign(&mut self, o: Vec2) {
        *self = *self + o;
    }
}
impl SubAssign for Vec2 {
    #[inline]
    fn sub_assign(&mut self, o: Vec2) {
        *self = *self - o;
    }
}

/// Squared radius in the same raw scale as `Vec2::len2_raw`.
#[inline]
pub fn sq_raw(r: Fx) -> i128 {
    r.0 as i128 * r.0 as i128
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        let a = Fx::from_int(3);
        let b = Fx::from_ratio(1, 2);
        assert_eq!((a * b).0, 3 << 15);
        assert_eq!((a / b).0, 6 << 16);
        assert_eq!((a / Fx::ZERO).0, 0);
        assert_eq!(Fx::from_int(-7).floor_int(), -7);
        assert_eq!(Fx(-1).floor_int(), -1);
        let v = Vec2::new(Fx::from_int(3), Fx::from_int(4));
        assert_eq!(v.len(), Fx::from_int(5));
    }

    #[test]
    fn negative_mul_rounds_down() {
        // minus one half times the smallest step floors to raw -1, not 0
        assert_eq!((Fx(-(1 << 15)) * Fx(1)).0, -1);
    }
}
