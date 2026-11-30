//! Admiral orders: the only input the simulation ever takes.

use crate::fx::Vec2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderKind {
    /// Sail to a point and stop there.
    Move(Vec2),
    /// Close with an enemy ship and concentrate fire on it.
    Attack(u16),
    /// Cut thrust and hold position (still fires at enemies in range).
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    pub player: u8,
    /// Ship id (index into the world's ship list).
    pub ship: u16,
    pub kind: OrderKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimedOrder {
    /// The order is applied at the start of this tick.
    pub tick: u32,
    pub order: Order,
}
