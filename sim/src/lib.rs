//! Deterministic simulation core. Phase 0 test bed: minimal rules, maximal
//! strictness about determinism.
//!
//! Hard rules for this crate (checked by `tests/no_floats.rs` and CI):
//! - no floating point, anywhere;
//! - no clocks, no environment, no I/O, no threads;
//! - no hash-map iteration; everything iterates in index order;
//! - no `unsafe`.
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic, clippy::float_cmp)]

pub mod ai;
pub mod config;
pub mod fx;
pub mod order;
pub mod record;
pub mod rng;
pub mod trig;
pub mod world;

pub use ai::Admiral;
pub use config::{ClassStats, MatchConfig, Tuning, HASH_INTERVAL, SIM_VERSION, TICKS_PER_SECOND};
pub use fx::{Fx, Vec3};
pub use order::{Order, OrderKind, TimedOrder};
pub use record::{hex, Record, Runner, Summary};
pub use world::{Outcome, StateHash, World};
