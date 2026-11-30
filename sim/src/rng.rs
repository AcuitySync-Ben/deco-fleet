//! Seeded random generators. One independent stream per subsystem, all
//! derived from the match seed. PCG32 (integer-only, tiny state).

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pcg32 {
    state: u64,
    inc: u64,
}

/// Subsystem stream ids. Never renumber: the id is part of the ruleset.
pub mod stream {
    pub const SPAWN: u64 = 1;
    pub const WEAPONS: u64 = 2;
    /// AI admiral for player `p` uses `AI_BASE + p`.
    pub const AI_BASE: u64 = 0x100;
    /// Harness-side order fuzzing (never used inside the simulation).
    pub const CHAOS: u64 = 0x1000;
}

#[inline]
fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Pcg32 {
    /// The generator for one subsystem of one match.
    pub fn for_stream(match_seed: u64, stream_id: u64) -> Pcg32 {
        let a = splitmix64(match_seed ^ splitmix64(stream_id));
        let b = splitmix64(a ^ stream_id);
        let mut r = Pcg32 { state: 0, inc: (b << 1) | 1 };
        r.next_u32();
        r.state = r.state.wrapping_add(a);
        r.next_u32();
        r
    }

    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(self.inc);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        let rot = (old >> 59) as u32;
        xorshifted.rotate_right(rot)
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        ((self.next_u32() as u64) << 32) | self.next_u32() as u64
    }

    /// Uniform-ish value in `0..n` (multiply-shift; `n == 0` gives 0).
    #[inline]
    pub fn below(&mut self, n: u32) -> u32 {
        ((self.next_u32() as u64 * n as u64) >> 32) as u32
    }

    /// Internal state, for the state hash.
    pub fn state_words(&self) -> [u64; 2] {
        [self.state, self.inc]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_differ_and_repeat() {
        let mut a = Pcg32::for_stream(7, stream::SPAWN);
        let mut b = Pcg32::for_stream(7, stream::WEAPONS);
        let mut a2 = Pcg32::for_stream(7, stream::SPAWN);
        let xs: Vec<u32> = (0..8).map(|_| a.next_u32()).collect();
        let ys: Vec<u32> = (0..8).map(|_| b.next_u32()).collect();
        let xs2: Vec<u32> = (0..8).map(|_| a2.next_u32()).collect();
        assert_eq!(xs, xs2);
        assert_ne!(xs, ys);
    }

    #[test]
    fn pinned_output() {
        // Pins the generator on every platform and toolchain.
        let mut r = Pcg32::for_stream(0xDEC0_F1EE7, stream::WEAPONS);
        let got: Vec<u32> = (0..4).map(|_| r.next_u32()).collect();
        let want: Vec<u32> = include_str!("rng_pinned.txt")
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        assert_eq!(got, want);
        assert!(r.below(10) < 10);
        assert_eq!(r.below(0), 0);
    }
}
