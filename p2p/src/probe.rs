//! Plain-link probe: a second, independent path between the machines in a
//! match, used only to measure. It answers one question the match itself
//! cannot: when the game stalls, was the network between the two machines
//! dead, or was it alive while our own transport (libp2p and QUIC) sat on
//! the packets?
//!
//! Each machine opens one ordinary UDP socket on its own thread (no libp2p,
//! no QUIC, no async runtime) and sends the other side a tiny numbered
//! packet ten times a second. Every packet is answered at once. From that:
//! - silence: the longest stretch in which this machine read nothing at
//!   all from the other one. That is the incoming direction only, so the
//!   two machines' numbers together show which direction went quiet.
//! - lost: numbered packets from the other machine that never arrived.
//!   Silence with packets lost means they vanished on the way. Silence
//!   with none lost means they arrived late in a bunch: held up somewhere
//!   on the way, or this machine itself stalled and read them late.
//! - ping: round trip of a packet and its answer.
//!
//! Joiners probe the host; the host probes each joiner back once it has
//! heard from it. Packets are taken only from the machines in the match:
//! the right player number from that player's known address. It only works
//! where the joiner can reach the host's address directly (same network,
//! or a forwarded port). Anywhere else it reports nothing, and the match is
//! unaffected: nothing in the game depends on this. A player the match has
//! replaced is no longer counted, but the probe keeps asking it for a
//! minute and reports if it is heard again: how long the plain link was
//! really down is the thing worth knowing about a lost player.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The probe port is the game port plus this.
pub const PORT_OFFSET: u16 = 2;
const MAGIC: [u8; 4] = *b"DFP1";
const KIND_ASK: u8 = 0;
const KIND_ANSWER: u8 = 1;
const PACKET_LEN: usize = 26;
const SEND_EVERY: Duration = Duration::from_millis(100);
/// How long a replaced player is still asked, in case it comes back.
const RETURN_WATCH_US: u64 = 60_000_000;
const READ_TIMEOUT: Duration = Duration::from_millis(20);

/// What to open. `bind_port` 0 lets the system pick (joiners).
pub struct Setup {
    pub bind_port: u16,
    /// The host's probe address, for a joiner that can reach it directly.
    pub target: Option<SocketAddr>,
    /// Who may be heard: a player number and the address its machine is
    /// known to be at. Anything else is ignored.
    pub allowed: Vec<(u8, IpAddr)>,
}

impl Setup {
    pub fn none() -> Setup {
        Setup { bind_port: 0, target: None, allowed: Vec::new() }
    }
}

#[derive(Default)]
struct PeerState {
    addr: Option<SocketAddr>,
    last_heard_us: u64,
    last_seq: u32,
    /// Longest silence since the last reading (finished gaps only).
    gap_recent_us: u64,
    /// Numbered packets missed since the last reading.
    lost_recent: u64,
    /// When the match replaced this player, if it has.
    retired_at_us: Option<u64>,
    /// Heard again after being replaced (reported once).
    returned: bool,
}

impl PeerState {
    /// Still worth sending to: in the match, or replaced only lately.
    fn asked(&self, now: u64) -> bool {
        self.retired_at_us.is_none_or(|t| now < t + RETURN_WATCH_US)
    }
}

/// The part of a silence that began at `since` and falls after the last
/// reading at `read_at`: a silence that spans two readings is split between
/// them, not reported twice.
fn since_reading(now: u64, since: u64, read_at: u64) -> u64 {
    now.saturating_sub(since.max(read_at))
}

#[derive(Default)]
struct Shared {
    peers: HashMap<u8, PeerState>,
    ping_recent_us: u64,
    ping_worst_us: u64,
    ping_sum_us: u64,
    ping_count: u64,
    silence_worst_us: u64,
    lost: u64,
    received: u64,
    /// When the last reading was taken.
    read_at_us: u64,
    /// Bit per player still in the match; the rest are not counted.
    live: u32,
    /// What a player just replaced had run up since the last reading, so
    /// that the reading covering its replacement still shows it.
    carry: bool,
    carry_silence_us: u64,
    carry_lost: u64,
    /// Replaced players heard again: (player, how long they were silent).
    returns: Vec<(u8, u64)>,
}

/// One interval's numbers, in microseconds. `heard` is false until the
/// other side has been heard at least once (probe blocked, or not set up).
#[derive(Clone, Copy, Default)]
pub struct Reading {
    pub heard: bool,
    /// Nobody to measure, because everyone heard so far has been replaced.
    pub replaced: bool,
    pub ping_us: u64,
    pub silence_us: u64,
    pub lost: u64,
}

/// Whole-match numbers, in microseconds.
#[derive(Clone, Copy, Default)]
pub struct Totals {
    pub heard: bool,
    pub ping_mean_us: u64,
    pub ping_worst_us: u64,
    pub silence_worst_us: u64,
    pub lost: u64,
    pub received: u64,
}

pub struct Probe {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    clock: Instant,
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn encode(kind: u8, me: u8, tag: u64, seq: u32, time_us: u64) -> [u8; PACKET_LEN] {
    let mut b = [0u8; PACKET_LEN];
    b[0..4].copy_from_slice(&MAGIC);
    b[4] = kind;
    b[5] = me;
    b[6..14].copy_from_slice(&tag.to_le_bytes());
    b[14..18].copy_from_slice(&seq.to_le_bytes());
    b[18..26].copy_from_slice(&time_us.to_le_bytes());
    b
}

/// (kind, player, seq, time) if the packet belongs to this match.
fn decode(b: &[u8], tag: u64) -> Option<(u8, u8, u32, u64)> {
    if b.len() != PACKET_LEN || b[0..4] != MAGIC {
        return None;
    }
    if u64::from_le_bytes(b[6..14].try_into().ok()?) != tag {
        return None;
    }
    let seq = u32::from_le_bytes(b[14..18].try_into().ok()?);
    let time = u64::from_le_bytes(b[18..26].try_into().ok()?);
    Some((b[4], b[5], seq, time))
}

impl Probe {
    /// Start probing. `tag` must be the same on every machine in the match
    /// and `me` is this machine's player number. Never fails: if the socket
    /// cannot be opened the probe simply reports nothing.
    pub fn start(setup: Setup, tag: u64, me: u8) -> Probe {
        let shared = Arc::new(Mutex::new(Shared { live: u32::MAX, ..Shared::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        let clock = Instant::now();
        let probe = Probe { shared: shared.clone(), stop: stop.clone(), clock };
        let Ok(socket) = UdpSocket::bind(("0.0.0.0", setup.bind_port)) else {
            return probe;
        };
        if socket.set_read_timeout(Some(READ_TIMEOUT)).is_err() {
            return probe;
        }
        let spawned = std::thread::Builder::new().name("plain-link-probe".into()).spawn(move || {
            let now_us = || clock.elapsed().as_micros() as u64;
            let mut seq: u32 = 0;
            let mut next_send = Instant::now();
            let mut buf = [0u8; 64];
            while !stop.load(Ordering::Relaxed) {
                if Instant::now() >= next_send {
                    next_send += SEND_EVERY;
                    // After a freeze, do not fire a burst to catch up.
                    if next_send < Instant::now() {
                        next_send = Instant::now() + SEND_EVERY;
                    }
                    seq = seq.wrapping_add(1);
                    let mut to: Vec<SocketAddr> = Vec::new();
                    let now = now_us();
                    if let Ok(s) = shared.lock() {
                        // The target is the host, player 0.
                        if s.peers.get(&0).map_or(s.live & 1 != 0, |p| p.asked(now)) {
                            to.extend(setup.target);
                        }
                        for p in s.peers.values() {
                            if let Some(a) = p.addr {
                                if p.asked(now) && !to.contains(&a) {
                                    to.push(a);
                                }
                            }
                        }
                    }
                    let packet = encode(KIND_ASK, me, tag, seq, now_us());
                    for a in to {
                        let _ = socket.send_to(&packet, a);
                    }
                }
                match socket.recv_from(&mut buf) {
                    Ok((n, from)) => {
                        let Some((kind, player, their_seq, time)) = decode(&buf[..n], tag) else {
                            continue;
                        };
                        if player == me || !setup.allowed.contains(&(player, from.ip())) {
                            continue;
                        }
                        let now = now_us();
                        if kind == KIND_ASK {
                            let _ = socket.send_to(&encode(KIND_ANSWER, me, tag, their_seq, time), from);
                        }
                        let Ok(mut s) = shared.lock() else { continue };
                        let s = &mut *s;
                        if player >= 32 {
                            continue;
                        }
                        if s.live >> player & 1 == 0 {
                            // Replaced, and heard again: say so, once.
                            if let Some(p) = s.peers.get_mut(&player) {
                                if p.addr.is_some() && !p.returned {
                                    p.returned = true;
                                    s.returns.push((player, now.saturating_sub(p.last_heard_us)));
                                }
                            }
                            continue;
                        }
                        let p = s.peers.entry(player).or_default();
                        if p.addr.is_some() {
                            let gap = now.saturating_sub(p.last_heard_us);
                            s.silence_worst_us = s.silence_worst_us.max(gap);
                            let recent = since_reading(now, p.last_heard_us, s.read_at_us);
                            p.gap_recent_us = p.gap_recent_us.max(recent);
                        }
                        p.addr = Some(from);
                        p.last_heard_us = now;
                        if kind == KIND_ASK {
                            s.received += 1;
                            if p.last_seq != 0 && their_seq > p.last_seq {
                                let missed = (their_seq - p.last_seq - 1) as u64;
                                s.lost += missed;
                                p.lost_recent += missed;
                            }
                            p.last_seq = p.last_seq.max(their_seq);
                        } else if kind == KIND_ANSWER {
                            // `time` is our own clock, echoed back.
                            let rtt = now.saturating_sub(time).max(1);
                            if rtt < 120_000_000 {
                                s.ping_recent_us = s.ping_recent_us.max(rtt);
                                s.ping_worst_us = s.ping_worst_us.max(rtt);
                                s.ping_sum_us += rtt;
                                s.ping_count += 1;
                            }
                        }
                    }
                    // Nothing waiting: the read timed out (the error kind
                    // differs between Windows and the rest).
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                    // Windows reports "connection reset" on a UDP socket
                    // when a packet we sent found the other side's port
                    // closed. That is news about them, not about this
                    // socket: read on at once.
                    Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
                    // Anything else is not a reason to stop measuring
                    // either, but do not spin on it.
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        let _ = spawned;
        probe
    }

    /// The numbers since the last call. A silence still running counts up
    /// to now.
    pub fn take(&self) -> Reading {
        let now = self.clock.elapsed().as_micros() as u64;
        let Ok(mut s) = self.shared.lock() else {
            return Reading::default();
        };
        let s = &mut *s;
        let mut silence = std::mem::take(&mut s.carry_silence_us);
        let mut heard = std::mem::take(&mut s.carry);
        let mut lost = std::mem::take(&mut s.carry_lost);
        let mut replaced = false;
        for (player, p) in s.peers.iter_mut() {
            if p.addr.is_some() && s.live >> player & 1 == 0 {
                replaced = true;
            }
            if p.addr.is_some() && s.live >> player & 1 != 0 {
                heard = true;
                lost += std::mem::take(&mut p.lost_recent);
                // A silence still running: all of it counts toward the
                // match's worst, the part since the last reading toward
                // this one.
                s.silence_worst_us = s.silence_worst_us.max(now.saturating_sub(p.last_heard_us));
                let running = since_reading(now, p.last_heard_us, s.read_at_us);
                silence = silence.max(std::mem::take(&mut p.gap_recent_us)).max(running);
            }
        }
        s.read_at_us = now;
        Reading {
            heard,
            replaced: replaced && !heard,
            ping_us: std::mem::take(&mut s.ping_recent_us),
            silence_us: silence,
            lost,
        }
    }

    /// Tell the probe who is still in the match (bit per player). A player
    /// the match has replaced is gone on purpose: from here on its silence
    /// is not news. What it ran up before this moment still is: it counts
    /// toward the match's worst and shows in the next reading.
    pub fn set_live(&self, live: u32) {
        let now = self.clock.elapsed().as_micros() as u64;
        if let Ok(mut s) = self.shared.lock() {
            let s = &mut *s;
            for (player, p) in s.peers.iter_mut() {
                let leaving = s.live >> player & 1 != 0 && live >> player & 1 == 0;
                if leaving && p.addr.is_some() {
                    s.silence_worst_us = s.silence_worst_us.max(now.saturating_sub(p.last_heard_us));
                    let running = since_reading(now, p.last_heard_us, s.read_at_us);
                    s.carry = true;
                    s.carry_silence_us =
                        s.carry_silence_us.max(std::mem::take(&mut p.gap_recent_us)).max(running);
                    s.carry_lost += std::mem::take(&mut p.lost_recent);
                    p.retired_at_us = Some(now);
                }
            }
            s.live = live;
        }
    }

    /// Replaced players the plain link has heard from again since the last
    /// call: (player, microseconds they had been silent).
    pub fn take_returns(&self) -> Vec<(u8, u64)> {
        match self.shared.lock() {
            Ok(mut s) => std::mem::take(&mut s.returns),
            Err(_) => Vec::new(),
        }
    }

    /// Whole-match numbers so far.
    pub fn totals(&self) -> Totals {
        let Ok(s) = self.shared.lock() else {
            return Totals::default();
        };
        Totals {
            // Anyone ever heard counts here, replaced since or not.
            heard: s.peers.values().any(|p| p.addr.is_some()),
            ping_mean_us: s.ping_sum_us / s.ping_count.max(1),
            ping_worst_us: s.ping_worst_us,
            silence_worst_us: s.silence_worst_us,
            lost: s.lost,
            received: s.received,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_round_trip_and_strangers_are_ignored() {
        let b = encode(KIND_ASK, 3, 0xDEC0, 77, 123_456);
        assert_eq!(decode(&b, 0xDEC0), Some((KIND_ASK, 3, 77, 123_456)));
        assert_eq!(decode(&b, 0xDEC1), None);
        assert_eq!(decode(&b[..25], 0xDEC0), None);
        let mut other = b;
        other[0] = b'X';
        assert_eq!(decode(&other, 0xDEC0), None);
    }

    #[test]
    fn a_silence_across_two_readings_is_split_not_doubled() {
        // Heard at 1.0 s, read at 3.0 s, heard again at 4.5 s: the first
        // reading sees 2.0 s of silence, the next one the other 1.5 s.
        assert_eq!(since_reading(3_000_000, 1_000_000, 0), 2_000_000);
        assert_eq!(since_reading(4_500_000, 1_000_000, 3_000_000), 1_500_000);
        // A silence wholly inside one interval is reported whole.
        assert_eq!(since_reading(4_500_000, 3_200_000, 3_000_000), 1_300_000);
    }

    #[test]
    fn two_probes_on_this_machine_hear_each_other() {
        // The "host" takes any free port; the "joiner" is told where it is.
        let host_socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        let port = host_socket.local_addr().unwrap().port();
        drop(host_socket);
        let here = IpAddr::from([127, 0, 0, 1]);
        let host = Probe::start(Setup { bind_port: port, target: None, allowed: vec![(1, here)] }, 42, 0);
        let target = Some(SocketAddr::from(([127, 0, 0, 1], port)));
        let joiner = Probe::start(Setup { bind_port: 0, target, allowed: vec![(0, here)] }, 42, 1);
        // A third machine that is not in the match: right tag, but a player
        // number nobody was told to expect. It must be ignored.
        let stranger = Probe::start(Setup { bind_port: 0, target, allowed: vec![(0, here)] }, 42, 7);
        // Wait for a few packets each way, however busy this machine is.
        let deadline = Instant::now() + Duration::from_secs(20);
        while (host.totals().received < 3 || joiner.totals().received < 3) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        for p in [&host, &joiner] {
            let r = p.take();
            assert!(r.heard);
            assert!(r.ping_us > 0);
            assert_eq!(r.lost, 0);
            let t = p.totals();
            assert!(t.received >= 3);
            assert_eq!(t.lost, 0);
        }
        assert!(!stranger.take().heard);
        assert!(host.shared.lock().unwrap().peers.keys().eq([1u8].iter()));

        // The match replaces the joiner. The reading that covers that
        // moment still reports it; after that there is nobody to measure,
        // and the reading says why.
        host.set_live(0b01);
        assert!(host.take().heard);
        let r = host.take();
        assert!(!r.heard && r.replaced);
        assert_eq!((r.silence_us, r.lost), (0, 0));
        // The joiner is still there, so the host hears it again, and says
        // so exactly once.
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut returns = Vec::new();
        while returns.is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
            returns = host.take_returns();
        }
        assert_eq!(returns.len(), 1);
        assert_eq!(returns[0].0, 1);
        std::thread::sleep(Duration::from_millis(300));
        assert!(host.take_returns().is_empty());
    }

    #[test]
    fn a_replaced_player_is_asked_for_a_minute_and_no_longer() {
        let mut p = PeerState::default();
        assert!(p.asked(5));
        p.retired_at_us = Some(1_000_000);
        assert!(p.asked(1_000_000 + RETURN_WATCH_US - 1));
        assert!(!p.asked(1_000_000 + RETURN_WATCH_US));
    }
}
