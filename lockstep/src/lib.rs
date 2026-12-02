//! Lockstep networking for the deterministic simulation.
//!
//! `Peer` is the whole protocol as a pure state machine: it is handed
//! messages and the time, and hands back messages to send. It never touches
//! a socket or a clock, so the same code runs over the real transport and
//! inside `lab`, a simulated network with latency, jitter, loss and
//! machines that die mid-match.
#![forbid(unsafe_code)]

pub mod lab;
pub mod link;
pub mod msg;
pub mod peer;

pub use msg::Msg;
pub use peer::{Peer, Stats, Status};
