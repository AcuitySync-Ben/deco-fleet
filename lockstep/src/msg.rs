//! Wire messages. Little-endian binary, same order encoding as records.

use sim::record::{put_order, read_order, Reader};
use sim::{Order, StateHash};

/// State hashes travel as their first 16 bytes: ample for telling two
/// states apart, and half the traffic.
pub type WireHash = [u8; 16];

pub fn wire_hash(h: &StateHash) -> WireHash {
    let mut w = [0u8; 16];
    w.copy_from_slice(&h[..16]);
    w
}

pub const PROTO_VERSION: u16 = 0;
/// Most orders one player may issue in one tick. Extra orders wait.
pub const MAX_ORDERS_PER_TICK: usize = 32;
pub const MAX_PLAYERS: usize = 16;
/// "No sample" marker in a slack report.
pub const NO_SLACK: i8 = i8::MAX;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputEntry {
    pub player: u8,
    pub tick: u32,
    pub orders: Vec<Order>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    /// Link heartbeat. Never forwarded.
    Alive,
    /// One player's orders for one tick. Written by that player, forwarded
    /// unchanged by the hub. Every player sends one per tick, usually empty.
    Input(InputEntry),
    /// A player's state hash at a hash point, plus how early each other
    /// player's inputs have been arriving (in ticks; drives input delay).
    Hash { player: u8, tick: u32, hash: WireHash, slack: Vec<i8> },
    /// Hub decision: an AI admiral takes this seat from this tick on.
    Drop { player: u8, from_tick: u32 },
    /// Sent to a new hub after the old one died: every drop and every
    /// recent input the sender knows, so the new hub can level everyone.
    Resync { drops: Vec<(u8, u32)>, inputs: Vec<InputEntry> },
}

fn put_input(b: &mut Vec<u8>, e: &InputEntry) {
    b.push(e.player);
    b.extend_from_slice(&e.tick.to_le_bytes());
    b.push(e.orders.len() as u8);
    for o in e.orders.iter() {
        put_order(b, o);
    }
}

fn read_input(r: &mut Reader) -> Result<InputEntry, &'static str> {
    let player = r.u8()?;
    let tick = r.u32()?;
    let n = r.u8()? as usize;
    if n > MAX_ORDERS_PER_TICK {
        return Err("too many orders in one input");
    }
    let mut orders = Vec::with_capacity(n);
    for _ in 0..n {
        orders.push(read_order(r)?);
    }
    Ok(InputEntry { player, tick, orders })
}

impl Msg {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(16);
        match self {
            Msg::Alive => b.push(0),
            Msg::Input(e) => {
                b.push(1);
                put_input(&mut b, e);
            }
            Msg::Hash { player, tick, hash, slack } => {
                b.push(2);
                b.push(*player);
                b.extend_from_slice(&tick.to_le_bytes());
                b.extend_from_slice(hash);
                b.push(slack.len() as u8);
                b.extend(slack.iter().map(|s| *s as u8));
            }
            Msg::Drop { player, from_tick } => {
                b.push(3);
                b.push(*player);
                b.extend_from_slice(&from_tick.to_le_bytes());
            }
            Msg::Resync { drops, inputs } => {
                b.push(4);
                b.push(drops.len() as u8);
                for (p, t) in drops.iter() {
                    b.push(*p);
                    b.extend_from_slice(&t.to_le_bytes());
                }
                b.extend_from_slice(&(inputs.len() as u32).to_le_bytes());
                for e in inputs.iter() {
                    put_input(&mut b, e);
                }
            }
        }
        b
    }

    /// Parse one message. Never panics on bad input.
    pub fn decode(bytes: &[u8]) -> Result<Msg, &'static str> {
        let mut r = Reader::new(bytes);
        let msg = match r.u8()? {
            0 => Msg::Alive,
            1 => Msg::Input(read_input(&mut r)?),
            2 => {
                let player = r.u8()?;
                let tick = r.u32()?;
                let hash: WireHash = r.take(16)?.try_into().map_err(|_| "bad hash")?;
                let n = r.u8()? as usize;
                if n > MAX_PLAYERS {
                    return Err("slack report too long");
                }
                let slack = r.take(n)?.iter().map(|b| *b as i8).collect();
                Msg::Hash { player, tick, hash, slack }
            }
            3 => Msg::Drop { player: r.u8()?, from_tick: r.u32()? },
            4 => {
                let n = r.u8()? as usize;
                if n > MAX_PLAYERS {
                    return Err("too many drops");
                }
                let mut drops = Vec::with_capacity(n);
                for _ in 0..n {
                    drops.push((r.u8()?, r.u32()?));
                }
                let n = r.u32()? as usize;
                // Smallest input entry is 6 bytes.
                if n > r.remaining() / 6 {
                    return Err("input count exceeds message size");
                }
                let mut inputs = Vec::with_capacity(n);
                for _ in 0..n {
                    inputs.push(read_input(&mut r)?);
                }
                Msg::Resync { drops, inputs }
            }
            _ => return Err("unknown message kind"),
        };
        if !r.at_end() {
            return Err("trailing bytes after message");
        }
        Ok(msg)
    }
}
