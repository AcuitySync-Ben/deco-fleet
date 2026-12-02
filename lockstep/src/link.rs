//! Link layer: packets with redundancy.
//!
//! The transport underneath is reliable, so a lost packet is resent, but
//! on a single ordered stream everything behind it waits (head-of-line
//! blocking), and in lockstep one late input holds up every machine. So
//! each link spreads its packets over several independent streams, and
//! every packet repeats the messages of the previous few packets. A lost
//! packet then costs one packet interval, not a retransmission timeout.
//!
//! Messages carry a per-link sequence number; the receiver delivers each
//! exactly once, in whatever order they arrive. The protocol in `peer`
//! accepts any arrival order.

use crate::msg::{InputEntry, Msg, MAX_ORDERS_PER_TICK};
use sim::record::{put_order, read_order, Reader};
use std::collections::{BTreeSet, VecDeque};

/// Independent streams per link, used in rotation.
pub const STREAMS: usize = 4;
/// How many earlier packets' messages each packet repeats.
pub const REDUNDANCY: usize = 2;
/// The hub batches what it forwards: at most one packet per neighbour per
/// this many ms. Everyone else sends as soon as they have something.
pub const HUB_FLUSH_MS: u64 = 20;
/// Byte budget for repeated non-input messages in one packet.
const REDUNDANCY_BYTES: usize = 1200;
/// Entry budget for repeated inputs in one packet.
const REDUNDANCY_INPUTS: usize = 600;
const MAX_PACKET: usize = 4 * 1024 * 1024;

/// Packet layout:
/// - other messages: u32 count, then (u64 seq, u32 len, bytes) each.
///   Delivered exactly once by sequence number.
/// - inputs: u32 base tick, u16 run count, then runs of one player's
///   consecutive ticks: (u8 player, u16 tick - base, u8 count), then per
///   tick (u8 order count, orders). An empty input costs one byte, so
///   repeating them is nearly free. Inputs are keyed by (player, tick),
///   so the receiver needs no sequence numbers to discard repeats.
#[derive(Default)]
pub struct LinkTx {
    next_seq: u64,
    recent: VecDeque<Vec<(u64, Vec<u8>)>>,
    recent_inputs: VecDeque<Vec<InputEntry>>,
    packets: u64,
}

impl LinkTx {
    /// Build the next packet from new messages. `None` if there are none.
    /// Also returns which stream to send it on.
    pub fn pack(&mut self, msgs: Vec<Msg>) -> Option<(usize, Vec<u8>)> {
        if msgs.is_empty() {
            return None;
        }
        let mut group = Vec::new();
        let mut single = Vec::new();
        let mut new_inputs: Vec<InputEntry> = Vec::new();
        for m in msgs {
            match m {
                Msg::Input(e) => new_inputs.push(e),
                other => {
                    // Hashes are not urgent, so they are sent once.
                    let once = matches!(other, Msg::Hash { .. });
                    let entry = (self.next_seq, other.encode());
                    self.next_seq += 1;
                    if once {
                        single.push(entry);
                    } else {
                        group.push(entry);
                    }
                }
            }
        }
        let mut b = Vec::with_capacity(96);

        // Other messages, new ones first, then repeats within budget.
        let mut out: Vec<&(u64, Vec<u8>)> = group.iter().chain(single.iter()).collect();
        let mut budget = REDUNDANCY_BYTES;
        'older: for old in self.recent.iter().rev() {
            for entry in old.iter() {
                if entry.1.len() + 12 > budget {
                    break 'older;
                }
                budget -= entry.1.len() + 12;
                out.push(entry);
            }
        }
        b.extend_from_slice(&(out.len() as u32).to_le_bytes());
        for (seq, bytes) in out {
            b.extend_from_slice(&seq.to_le_bytes());
            b.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            b.extend_from_slice(bytes);
        }

        // Inputs: new ones, then repeats within budget, as runs.
        let mut entries: Vec<&InputEntry> = new_inputs.iter().collect();
        let mut budget = REDUNDANCY_INPUTS;
        for old in self.recent_inputs.iter().rev() {
            if old.len() > budget {
                break;
            }
            budget -= old.len();
            entries.extend(old.iter());
        }
        entries.sort_by_key(|e| (e.player, e.tick));
        entries.dedup_by_key(|e| (e.player, e.tick));
        let base = entries.iter().map(|e| e.tick).min().unwrap_or(0);
        entries.retain(|e| e.tick - base <= u16::MAX as u32);
        b.extend_from_slice(&base.to_le_bytes());
        let runs_at = b.len();
        b.extend_from_slice(&0u16.to_le_bytes());
        let mut runs = 0u16;
        let mut i = 0;
        while i < entries.len() {
            let mut j = i + 1;
            while j < entries.len()
                && j - i < 255
                && entries[j].player == entries[i].player
                && entries[j].tick == entries[j - 1].tick + 1
            {
                j += 1;
            }
            b.push(entries[i].player);
            b.extend_from_slice(&((entries[i].tick - base) as u16).to_le_bytes());
            b.push((j - i) as u8);
            for e in &entries[i..j] {
                b.push(e.orders.len() as u8);
                for o in e.orders.iter() {
                    put_order(&mut b, o);
                }
            }
            runs += 1;
            i = j;
        }
        b[runs_at..runs_at + 2].copy_from_slice(&runs.to_le_bytes());

        self.recent.push_back(group);
        if self.recent.len() > REDUNDANCY {
            self.recent.pop_front();
        }
        self.recent_inputs.push_back(new_inputs);
        if self.recent_inputs.len() > REDUNDANCY {
            self.recent_inputs.pop_front();
        }
        let stream = (self.packets % STREAMS as u64) as usize;
        self.packets += 1;
        Some((stream, b))
    }
}

#[derive(Default)]
pub struct LinkRx {
    /// Every sequence number below this has been delivered.
    through: u64,
    /// Delivered numbers at or above `through`.
    ahead: BTreeSet<u64>,
}

impl LinkRx {
    /// The packet's messages: non-input messages that have not been
    /// delivered before, then every input in it (repeats included; the
    /// protocol ignores inputs it already holds). Never panics on bad
    /// input.
    pub fn unpack(&mut self, packet: &[u8]) -> Result<Vec<Msg>, &'static str> {
        if packet.len() > MAX_PACKET {
            return Err("packet too large");
        }
        let mut r = Reader::new(packet);
        let n = r.u32()? as usize;
        if n > r.remaining() / 12 + 1 {
            return Err("message count exceeds packet size");
        }
        let mut fresh = Vec::new();
        for _ in 0..n {
            let seq = r.u64()?;
            let len = r.u32()? as usize;
            let bytes = r.take(len)?;
            if seq < self.through || self.ahead.contains(&seq) {
                continue;
            }
            // A sender cannot be this far ahead of what we have seen.
            if seq > self.through + 1_000_000 {
                return Err("sequence number out of range");
            }
            fresh.push((seq, Msg::decode(bytes)?));
        }
        let base = r.u32()?;
        let runs = r.u16()?;
        let mut inputs = Vec::new();
        for _ in 0..runs {
            let player = r.u8()?;
            let first = base.checked_add(r.u16()? as u32).ok_or("tick out of range")?;
            let count = r.u8()? as u32;
            for k in 0..count {
                let n = r.u8()? as usize;
                if n > MAX_ORDERS_PER_TICK {
                    return Err("too many orders in one input");
                }
                let mut orders = Vec::with_capacity(n);
                for _ in 0..n {
                    orders.push(read_order(&mut r)?);
                }
                let tick = first.checked_add(k).ok_or("tick out of range")?;
                inputs.push(Msg::Input(InputEntry { player, tick, orders }));
            }
        }
        if !r.at_end() {
            return Err("trailing bytes in packet");
        }
        // Oldest first, so messages from one packet keep their order.
        fresh.sort_by_key(|(seq, _)| *seq);
        for (seq, _) in fresh.iter() {
            self.ahead.insert(*seq);
        }
        while self.ahead.remove(&self.through) {
            self.through += 1;
        }
        let mut out: Vec<Msg> = fresh.into_iter().map(|(_, m)| m).collect();
        out.extend(inputs);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::{Order, OrderKind};

    fn drop_msg(n: u32) -> Msg {
        Msg::Drop { player: 1, from_tick: n }
    }
    fn input(player: u8, tick: u32, n: usize) -> Msg {
        let orders = vec![Order { player, ship: 3, kind: OrderKind::Hold }; n];
        Msg::Input(InputEntry { player, tick, orders })
    }

    #[test]
    fn redundancy_repairs_a_lost_packet_and_nothing_arrives_twice() {
        let mut tx = LinkTx::default();
        let mut rx = LinkRx::default();
        let p0 = tx.pack(vec![drop_msg(0)]).unwrap().1;
        let p1 = tx.pack(vec![drop_msg(1), drop_msg(2)]).unwrap().1;
        let p2 = tx.pack(vec![drop_msg(3)]).unwrap().1;
        assert!(tx.pack(vec![]).is_none());
        // p1 is delayed; p2 carries its messages.
        assert_eq!(rx.unpack(&p0).unwrap(), vec![drop_msg(0)]);
        assert_eq!(rx.unpack(&p2).unwrap(), vec![drop_msg(1), drop_msg(2), drop_msg(3)]);
        assert_eq!(rx.unpack(&p1).unwrap(), vec![]);
        assert_eq!(rx.unpack(&p0).unwrap(), vec![]);
        for n in 0..p2.len() {
            assert!(LinkRx::default().unpack(&p2[..n]).is_err());
        }
    }

    #[test]
    fn inputs_travel_as_runs_and_are_repeated() {
        let mut tx = LinkTx::default();
        let mut rx = LinkRx::default();
        let p0 = tx.pack(vec![input(2, 10, 0), input(5, 10, 2)]).unwrap().1;
        let p1 = tx.pack(vec![input(2, 11, 0), input(5, 11, 0)]).unwrap().1;
        let p2 = tx.pack(vec![input(2, 12, 1), drop_msg(9)]).unwrap().1;
        assert_eq!(rx.unpack(&p0).unwrap(), vec![input(2, 10, 0), input(5, 10, 2)]);
        // p1 lost: p2 alone carries ticks 10, 11 and 12 for player 2.
        assert_eq!(
            rx.unpack(&p2).unwrap(),
            vec![drop_msg(9), input(2, 10, 0), input(2, 11, 0), input(2, 12, 1), input(5, 10, 2), input(5, 11, 0)]
        );
        // An empty input costs one byte once its run exists.
        let mut tx = LinkTx::default();
        let a = tx.pack((0..10).map(|t| input(1, t, 0)).collect()).unwrap().1;
        let b = LinkTx::default().pack((0..11).map(|t| input(1, t, 0)).collect()).unwrap().1;
        assert_eq!(b.len(), a.len() + 1);
        let _ = p1;
    }

    #[test]
    fn streams_rotate() {
        let mut tx = LinkTx::default();
        let streams: Vec<usize> = (0..6).map(|n| tx.pack(vec![drop_msg(n)]).unwrap().0).collect();
        assert_eq!(streams, vec![0, 1, 2, 3, 0, 1]);
    }
}
