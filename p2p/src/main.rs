//! deco-net: play a lockstep match between real machines, with an AI
//! admiral in every seat. This is the Phase 0 network test program: it
//! proves machines on different networks stay in sync. No graphics.

mod node;
mod probe;

use futures::StreamExt;
use libp2p::core::multiaddr::Protocol;
use libp2p::{Multiaddr, PeerId};
use lockstep::link::{LinkRx, LinkTx, HUB_FLUSH_MS, STREAMS};
use lockstep::{Msg, Peer, Status};
use node::{Cmd, NetEvent, Node, GAME_PROTOCOL, LOBBY_PROTOCOL};
use sim::record::{put_config, read_config, Reader};
use sim::{hex, Admiral, MatchConfig, Tuning};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

type AnyError = Box<dyn std::error::Error + Send + Sync>;

const USAGE: &str = "\
deco-net <command>

  host [--players N] [--seats S] [--minutes M] [--port P] [--seed X] [--relay ADDR]
      Host a match for N machines (default 2). Prints invite addresses and
      waits for N-1 others to join. S seats in total (default N, rounded up
      to even); seats without a machine are AI seats. M minutes long
      (default 5).
  join <address> [--port P] [--relay ADDR]
      Join a hosted match with an invite address.
  local [--players N] [--minutes M] [--kill-hub-at SEC] [--kill-one-at SEC]
      Run a whole match on this computer: N copies of this program talking
      to each other over real network sockets. Checks that all agree.
      The kill options stop a copy dead mid-match to test recovery.

Every seat is played by an AI admiral; this program tests the network,
not the game. Each machine prints its result and saves the match record.
";

/// Ask the operating system not to put the computer to sleep, or turn the
/// screen off, from idleness while a match runs. A sleeping machine drops
/// out of the match. The request ends when the program exits. It cannot
/// stop a sleep the person asks for (closing the lid, the power button).
#[cfg(windows)]
fn keep_awake() {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }
    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
    // SAFETY: a plain Win32 call that takes a flags word and returns the
    // previous flags. No pointers, no memory shared with the system.
    unsafe {
        SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
    }
}

/// Not implemented off Windows yet; the match still handles a sleeping
/// machine correctly, it just cannot prevent the sleep.
#[cfg(not(windows))]
fn keep_awake() {}

fn main() {
    // Called on the main thread, which lives for the whole match: the
    // request lasts as long as the thread that made it.
    keep_awake();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Which build this is, so two people can check they run the same one.
    // The automated build stamps in its commit; a local build says "local".
    let build = option_env!("GITHUB_SHA").map(|s| &s[..s.len().min(7)]).unwrap_or("local");
    if matches!(args.first().map(String::as_str), Some("host" | "join" | "local")) {
        println!("deco-fleet network test, build {build}");
    }
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let result: Result<(), AnyError> = runtime.block_on(async {
        match args.first().map(String::as_str) {
            Some("host") => host(&args[1..]).await,
            Some("join") => join(&args[1..]).await,
            Some("local") => local(&args[1..]).await,
            _ => {
                print!("{USAGE}");
                Err("".into())
            }
        }
    });
    if let Err(e) = result {
        let e = e.to_string();
        if !e.is_empty() {
            println!("error: {e}");
        }
        std::process::exit(1);
    }
}

fn opt<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn num<T: std::str::FromStr>(args: &[String], name: &str, default: T) -> Result<T, AnyError> {
    match opt(args, name) {
        None => Ok(default),
        Some(s) => s.parse().map_err(|_| format!("bad value for {name}: {s}").into()),
    }
}

// ---------- lobby wire format ----------

struct RosterEntry {
    player: u8,
    peer: PeerId,
    addrs: Vec<Multiaddr>,
}

struct Start {
    you: u8,
    config: MatchConfig,
    roster: Vec<RosterEntry>,
}

fn encode_hello() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&lockstep::msg::PROTO_VERSION.to_le_bytes());
    b.extend_from_slice(&sim::SIM_VERSION.to_le_bytes());
    b
}

fn check_hello(bytes: &[u8]) -> Result<(), &'static str> {
    let mut r = Reader::new(bytes);
    if r.u16()? != lockstep::msg::PROTO_VERSION || r.u16()? != sim::SIM_VERSION {
        return Err("the other machine runs a different version of the game");
    }
    Ok(())
}

fn encode_start(you: u8, config: &MatchConfig, roster: &[RosterEntry]) -> Vec<u8> {
    let mut b = vec![you];
    put_config(&mut b, config);
    b.push(roster.len() as u8);
    for e in roster {
        b.push(e.player);
        let id = e.peer.to_bytes();
        b.extend_from_slice(&(id.len() as u16).to_le_bytes());
        b.extend_from_slice(&id);
        b.extend_from_slice(&(e.addrs.len() as u16).to_le_bytes());
        for a in e.addrs.iter() {
            let a = a.to_vec();
            b.extend_from_slice(&(a.len() as u16).to_le_bytes());
            b.extend_from_slice(&a);
        }
    }
    b
}

fn decode_start(bytes: &[u8]) -> Result<Start, AnyError> {
    let mut r = Reader::new(bytes);
    let you = r.u8()?;
    let config = read_config(&mut r)?;
    let n = r.u8()?;
    let mut roster = Vec::new();
    for _ in 0..n {
        let player = r.u8()?;
        let len = r.u16()? as usize;
        let peer = PeerId::from_bytes(r.take(len)?)?;
        let n_addrs = r.u16()?;
        let mut addrs = Vec::new();
        for _ in 0..n_addrs {
            let len = r.u16()? as usize;
            addrs.push(Multiaddr::try_from(r.take(len)?.to_vec())?);
        }
        roster.push(RosterEntry { player, peer, addrs });
    }
    Ok(Start { you, config, roster })
}

// ---------- what a node learns about the network ----------

#[derive(Default)]
struct Known {
    listening: Vec<Multiaddr>,
    external: Vec<Multiaddr>,
    peer_addrs: HashMap<PeerId, HashSet<Multiaddr>>,
    connected: HashMap<PeerId, bool>, // value: relayed
    /// The address each directly connected machine is at.
    remote_ip: HashMap<PeerId, std::net::IpAddr>,
    /// Worst round trip to any peer since the last progress line,
    /// microseconds (as are the three below).
    ping_recent: u64,
    /// Worst and sum/count over the whole match.
    ping_worst: u64,
    ping_sum: u64,
    ping_count: u64,
}

impl Known {
    fn absorb(&mut self, ev: NetEvent, verbose: bool) {
        match ev {
            NetEvent::Listening(a) => self.listening.push(a),
            NetEvent::External(a) => {
                if !self.external.contains(&a) {
                    self.external.push(a);
                }
            }
            NetEvent::Connected { peer, addr, relayed, inbound } => {
                // A direct connection replaces a relayed one.
                let entry = self.connected.entry(peer).or_insert(relayed);
                *entry = *entry && relayed;
                if let Some(a) = direct_ip_port(&addr) {
                    self.remote_ip.insert(peer, a.ip());
                }
                if !relayed && !inbound {
                    self.peer_addrs.entry(peer).or_default().insert(addr);
                }
            }
            NetEvent::Disconnected(peer) => {
                self.connected.remove(&peer);
            }
            NetEvent::PeerAddrs(peer, addrs) => {
                self.peer_addrs.entry(peer).or_default().extend(addrs.into_iter().filter(usable));
            }
            NetEvent::DialFailed(e) => {
                if verbose {
                    println!("note: connection attempt failed: {e}");
                }
            }
            NetEvent::Ping(us) => {
                self.ping_recent = self.ping_recent.max(us);
                self.ping_worst = self.ping_worst.max(us);
                self.ping_sum += us;
                self.ping_count += 1;
            }
            NetEvent::Note(n) => println!("note: {n}"),
        }
    }
}

/// Addresses worth handing to someone else.
fn usable(a: &Multiaddr) -> bool {
    !a.iter().any(|p| matches!(p, Protocol::Ip4(ip) if ip.is_unspecified()))
}

fn is_loopback(a: &Multiaddr) -> bool {
    a.iter().any(|p| matches!(p, Protocol::Ip4(ip) if ip.is_loopback()))
}

fn with_peer(a: &Multiaddr, peer: PeerId) -> Multiaddr {
    if node::peer_of(a).is_some() {
        a.clone()
    } else {
        a.clone().with(Protocol::P2p(peer))
    }
}

/// The IPv4 address and port of a direct (not relayed) address.
fn direct_ip_port(a: &Multiaddr) -> Option<std::net::SocketAddr> {
    let mut ip = None;
    let mut port = None;
    for p in a.iter() {
        match p {
            Protocol::Ip4(i) => ip = Some(i),
            Protocol::Udp(n) | Protocol::Tcp(n) => port = Some(n),
            Protocol::P2pCircuit => return None,
            _ => {}
        }
    }
    Some(std::net::SocketAddr::from((ip?, port?)))
}

// ---------- host ----------

async fn host(args: &[String]) -> Result<(), AnyError> {
    let players: u8 = num(args, "--players", 2)?;
    let seats: u8 = num(args, "--seats", players)?;
    let seats = (seats.max(players).max(2) + 1) / 2 * 2;
    let minutes: u32 = num(args, "--minutes", 5)?;
    let port: u16 = num(args, "--port", node::DEFAULT_PORT)?;
    let seed: u64 = num(args, "--seed", std::process::id() as u64 ^ 0xDEC0)?;
    if players < 1 || seats > 16 {
        return Err("players must be 1 to 16".into());
    }

    let mut node = node::spawn(port, false)?;
    let mut lobby = node.control.accept(LOBBY_PROTOCOL).map_err(|_| "lobby already open")?;
    let (packets_tx, packets_rx) = mpsc::unbounded_channel();
    accept_game_streams(&mut node, packets_tx)?;
    let mut known = Known::default();

    if let Some(relay) = opt(args, "--relay") {
        let relay: Multiaddr = relay.parse()?;
        node.cmd.send(Cmd::Listen(relay.with(Protocol::P2pCircuit)))?;
    }
    // Give the listeners and the router (UPnP) a moment to report.
    let settle = tokio::time::sleep(Duration::from_millis(2500));
    tokio::pin!(settle);
    loop {
        tokio::select! {
            _ = &mut settle => break,
            Some(ev) = node.events.recv() => known.absorb(ev, false),
        }
    }
    println!("hosting a match: {players} machine(s), {seats} seats, {minutes} min");
    println!("give ONE of these invite addresses to each person joining:");
    let mut invites: Vec<Multiaddr> = known.external.clone();
    invites.extend(known.listening.iter().filter(|a| usable(a)).cloned());
    invites.sort_by_key(|a| (is_loopback(a), !a.to_string().contains("quic")));
    invites.dedup();
    for a in invites.iter() {
        let reach = if known.external.contains(a) {
            "from the internet"
        } else if is_loopback(a) {
            "from this same computer only"
        } else if node::is_relayed(a) {
            "through the relay"
        } else {
            "from the same home network (or the internet, if this port is forwarded)"
        };
        println!("INVITE {}   <- works {reach}", with_peer(a, node.peer_id));
    }
    if known.external.is_empty() {
        println!("note: the router did not open a port (UPnP). People on other networks can only");
        println!("      join if you forward UDP port {port} to this computer, or use --relay.");
    }

    // Lobby: collect joiners until every machine is here. Each incoming
    // stream gets its own task, so several people joining at the same
    // instant never crowd each other out.
    let (joined_tx, mut joined_rx) = mpsc::unbounded_channel::<(PeerId, libp2p::Stream)>();
    tokio::spawn(async move {
        while let Some((peer, mut stream)) = lobby.next().await {
            let joined_tx = joined_tx.clone();
            tokio::spawn(async move {
                let hello = tokio::time::timeout(Duration::from_secs(10), node::read_frame(&mut stream)).await;
                match hello {
                    Ok(Ok(bytes)) if check_hello(&bytes).is_ok() => {
                        let _ = joined_tx.send((peer, stream));
                    }
                    _ => println!("note: refused a joiner (different version, or it hung up)"),
                }
            });
        }
    });
    let mut joiners: Vec<(PeerId, libp2p::Stream)> = Vec::new();
    while joiners.len() + 1 < players as usize {
        tokio::select! {
            Some(ev) = node.events.recv() => known.absorb(ev, false),
            Some((peer, stream)) = joined_rx.recv() => {
                // A retry from the same machine replaces its earlier try.
                joiners.retain(|(p, _)| *p != peer);
                joiners.push((peer, stream));
                println!("machine {} of {players} joined", joiners.len() + 1);
            }
        }
    }
    // Let identify finish so the roster carries everyone's addresses.
    let settle = tokio::time::sleep(Duration::from_millis(800));
    tokio::pin!(settle);
    loop {
        tokio::select! {
            _ = &mut settle => break,
            Some(ev) = node.events.recv() => known.absorb(ev, false),
        }
    }

    let mut tuning = Tuning::standard();
    // Nothing dies, so the test always runs its full length at full load.
    for c in tuning.classes.iter_mut() {
        c.damage = 0;
    }
    let ai_mask = ((1u32 << seats) - 1) & !((1u32 << players) - 1);
    let config = MatchConfig {
        seed,
        players: seats,
        ships_per_player: 9,
        max_ticks: minutes * 60 * sim::TICKS_PER_SECOND,
        ai_mask,
        tuning,
    };
    let mut my_addrs: Vec<Multiaddr> = invites.clone();
    my_addrs.truncate(12);
    let mut roster = vec![RosterEntry { player: 0, peer: node.peer_id, addrs: my_addrs }];
    for (i, (peer, _)) in joiners.iter().enumerate() {
        let mut addrs: Vec<Multiaddr> =
            known.peer_addrs.get(peer).map(|s| s.iter().cloned().collect()).unwrap_or_default();
        addrs.sort_by_key(|a| a.to_string());
        addrs.truncate(12);
        roster.push(RosterEntry { player: i as u8 + 1, peer: *peer, addrs });
    }
    for (i, (_, stream)) in joiners.iter_mut().enumerate() {
        node::write_frame(stream, &encode_start(i as u8 + 1, &config, &roster)).await?;
    }
    println!("everyone is here: starting");
    // The plain-link probe listens two ports above the game's own port.
    let game_port = known
        .listening
        .iter()
        .filter(|a| a.to_string().contains("quic"))
        .find_map(direct_ip_port)
        .map(|a| a.port())
        .unwrap_or(port);
    let probe = match game_port.checked_add(probe::PORT_OFFSET) {
        Some(p) if game_port != 0 => ProbePlan::Host { bind_port: p },
        _ => ProbePlan::Off,
    };
    let outcome = play(node, known, packets_rx, config, 0, roster, probe).await?;
    drop(joiners);
    finish(outcome)
}

// ---------- join ----------

async fn join(args: &[String]) -> Result<(), AnyError> {
    let addr: Multiaddr = args
        .first()
        .filter(|a| !a.starts_with("--"))
        .ok_or("join needs an invite address")?
        .trim()
        .parse()
        .map_err(|_| "that does not look like an invite address")?;
    let host_peer = node::peer_of(&addr).ok_or("the invite address is missing its /p2p/... ending")?;
    let port: u16 = num(args, "--port", 0)?;

    let mut node = node::spawn(port, false)?;
    let (packets_tx, packets_rx) = mpsc::unbounded_channel();
    accept_game_streams(&mut node, packets_tx)?;
    let mut known = Known::default();
    if let Some(relay) = opt(args, "--relay") {
        let relay: Multiaddr = relay.parse()?;
        node.cmd.send(Cmd::Listen(relay.with(Protocol::P2pCircuit)))?;
    }

    println!("connecting to the host...");
    node.cmd.send(Cmd::Dial(addr.clone()))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !known.connected.contains_key(&host_peer) {
        let ev = tokio::time::timeout_at(deadline.into(), node.events.recv())
            .await
            .map_err(|_| "could not reach the host within 30 seconds")?
            .ok_or("network stopped")?;
        known.absorb(ev, true);
    }
    println!(
        "connected to the host{}",
        if known.connected[&host_peer] { " (through a relay)" } else { " (directly)" }
    );
    let mut control = node.control.clone();
    let mut tries = 0;
    let (mut stream, start) = 'lobby: loop {
        tries += 1;
        let opened = control.open_stream(host_peer, LOBBY_PROTOCOL).await;
        let mut stream = match opened {
            Ok(s) => s,
            Err(e) if tries >= 8 => return Err(format!("could not enter the lobby: {e}").into()),
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(400)).await;
                continue;
            }
        };
        if node::write_frame(&mut stream, &encode_hello()).await.is_err() && tries < 8 {
            tokio::time::sleep(Duration::from_millis(400)).await;
            continue;
        }
        if tries == 1 {
            println!("in the lobby, waiting for the others...");
        }
        loop {
            tokio::select! {
                Some(ev) = node.events.recv() => known.absorb(ev, false),
                frame = node::read_frame(&mut stream) => match frame {
                    Ok(bytes) => break 'lobby (stream, decode_start(&bytes)?),
                    Err(_) if tries < 8 => {
                        tokio::time::sleep(Duration::from_millis(400)).await;
                        continue 'lobby;
                    }
                    Err(_) => return Err("the host closed the lobby".into()),
                },
            }
        }
    };
    let _ = &mut stream;
    println!("starting as player {} of {}", start.you, start.config.players);
    // So others can reach this machine if the hub ever has to change:
    // take a relay slot on the host, and it will also be used to punch
    // direct connections.
    if !is_loopback(&addr) {
        node.cmd.send(Cmd::Listen(addr.clone().with(Protocol::P2pCircuit)))?;
    }
    // Probe the host on a plain socket next to the game's port, if the
    // invite address reaches the host directly.
    let probe = match direct_ip_port(&addr) {
        Some(a) => ProbePlan::Joiner { host_ip: a.ip(), invite_port: a.port() },
        None => ProbePlan::Off,
    };
    let outcome = play(node, known, packets_rx, start.config, start.you, start.roster, probe).await?;
    drop(stream);
    finish(outcome)
}

// ---------- the match ----------

fn accept_game_streams(
    node: &mut Node,
    packets: mpsc::UnboundedSender<(PeerId, Vec<u8>)>,
) -> Result<(), AnyError> {
    let mut incoming = node.control.accept(GAME_PROTOCOL).map_err(|_| "game protocol already open")?;
    tokio::spawn(async move {
        while let Some((peer, mut stream)) = incoming.next().await {
            let packets = packets.clone();
            tokio::spawn(async move {
                while let Ok(frame) = node::read_frame(&mut stream).await {
                    if packets.send((peer, frame)).is_err() {
                        break;
                    }
                }
            });
        }
    });
    Ok(())
}

/// How this machine takes part in the plain-link probe (see `probe`).
enum ProbePlan {
    Off,
    /// The host listens two ports above the game's own.
    Host { bind_port: u16 },
    /// A joiner probes the host at the address the invite reached it on.
    Joiner { host_ip: std::net::IpAddr, invite_port: u16 },
}

/// One outgoing link: `STREAMS` independent streams to one peer, each fed
/// by its own task so a stream stuck on a lost packet never blocks the
/// others or the game loop.
struct OutLink {
    tx: LinkTx,
    streams: Vec<mpsc::UnboundedSender<Vec<u8>>>,
    pending: Vec<Msg>,
    last_flush: u64,
}

fn open_link(control: &libp2p_stream::Control, peer: PeerId) -> OutLink {
    let mut streams = Vec::new();
    for _ in 0..STREAMS {
        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let mut control = control.clone();
        tokio::spawn(async move {
            let mut stream: Option<libp2p::Stream> = None;
            while let Some(packet) = rx.recv().await {
                // Keep trying until this packet is written: a packet
                // dropped here would never be resent by anyone.
                loop {
                    if stream.is_none() {
                        match control.open_stream(peer, GAME_PROTOCOL).await {
                            Ok(s) => stream = Some(s),
                            Err(_) => {
                                tokio::time::sleep(Duration::from_millis(250)).await;
                                // If the peer is gone for good the match
                                // will drop it; stop piling up packets.
                                if rx.len() > 4000 {
                                    return;
                                }
                                continue;
                            }
                        }
                    }
                    match node::write_frame(stream.as_mut().unwrap(), &packet).await {
                        Ok(()) => break,
                        Err(_) => stream = None,
                    }
                }
            }
        });
        streams.push(tx);
    }
    OutLink { tx: LinkTx::default(), streams, pending: Vec::new(), last_flush: 0 }
}

struct Outcome {
    me: u8,
    status: Status,
    summary: sim::Summary,
    mean_delay_ms: u64,
    peak_delay_ms: u64,
    waited_ms: u64,
    hub: u8,
    hub_changes: u32,
    drops: u32,
    relayed_peers: usize,
    record_file: String,
    /// Other machines whose final state matched this one's.
    confirmed_by: u32,
    ping_mean_ms: String,
    ping_worst_ms: String,
    /// Other machines in the match at the start.
    others: usize,
    woke_up: u32,
    /// Times the connection to another machine in the match closed.
    conn_lost: u32,
    plain: probe::Totals,
}

async fn play(
    mut node: Node,
    mut known: Known,
    mut packets: mpsc::UnboundedReceiver<(PeerId, Vec<u8>)>,
    config: MatchConfig,
    me: u8,
    roster: Vec<RosterEntry>,
    probe_plan: ProbePlan,
) -> Result<Outcome, AnyError> {
    let humans: Vec<u8> = roster.iter().map(|e| e.player).collect();
    let player_of: HashMap<PeerId, u8> = roster.iter().map(|e| (e.peer, e.player)).collect();
    let peer_of: HashMap<u8, PeerId> = roster.iter().map(|e| (e.player, e.peer)).collect();
    let host_entry = roster.iter().find(|e| e.player == 0);

    // Connect to everyone, not only the hub, so that a hub change finds
    // the connections already there: directly where possible, otherwise
    // through the host's relay, which also starts a hole punch.
    for e in roster.iter().filter(|e| e.player != me && e.player != 0) {
        let mut addrs: Vec<Multiaddr> = e.addrs.iter().map(|a| with_peer(a, e.peer)).collect();
        if let Some(h) = host_entry.filter(|_| me != 0) {
            for a in h.addrs.iter().filter(|a| !node::is_relayed(a)) {
                addrs.push(with_peer(a, h.peer).with(Protocol::P2pCircuit).with(Protocol::P2p(e.peer)));
            }
        }
        if !addrs.is_empty() {
            node.cmd.send(Cmd::DialPeer(e.peer, addrs))?;
        }
    }

    let clock = Instant::now();
    let now_ms = |c: &Instant| c.elapsed().as_millis() as u64;
    let mut peer = Peer::new(config.clone(), me, &humans, 0, 0)?;
    let mut admiral = Admiral::new(config.seed ^ 0x5EA7, me);
    let mut links: HashMap<u8, OutLink> = HashMap::new();
    let mut rx: HashMap<u8, LinkRx> = HashMap::new();
    let mut orders = Vec::new();
    let mut last_ai_tick = u32::MAX;
    let mut last_report = 0u64;
    let mut last_waited = 0u64;
    let mut done_at: Option<u64> = None;
    let mut interval = tokio::time::interval(Duration::from_millis(10));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let total_s = config.max_ticks / sim::TICKS_PER_SECOND;
    let probe_setup = match probe_plan {
        ProbePlan::Off => probe::Setup::none(),
        // Each joiner is heard only from the address it connected from.
        ProbePlan::Host { bind_port } => probe::Setup {
            bind_port,
            target: None,
            allowed: roster
                .iter()
                .filter(|e| e.player != me)
                .filter_map(|e| Some((e.player, *known.remote_ip.get(&e.peer)?)))
                .collect(),
        },
        // The host's probe port sits above its QUIC port. The roster says
        // which that is; an invite may have been the TCP address.
        ProbePlan::Joiner { host_ip, invite_port } => {
            let game_port = host_entry
                .and_then(|h| h.addrs.iter().filter(|a| a.to_string().contains("quic")).find_map(direct_ip_port))
                .map(|a| a.port())
                .unwrap_or(invite_port);
            // The host answers from whichever of its addresses its own
            // routing picks, which need not be the one on the invite (a
            // desktop on both cable and Wi-Fi), so any address the host
            // listed for itself will do.
            let mut allowed = vec![(0, host_ip)];
            for a in host_entry.iter().flat_map(|h| h.addrs.iter()).filter_map(direct_ip_port) {
                if a.ip().is_loopback() == host_ip.is_loopback() && !allowed.contains(&(0, a.ip())) {
                    allowed.push((0, a.ip()));
                }
            }
            probe::Setup {
                bind_port: 0,
                target: game_port
                    .checked_add(probe::PORT_OFFSET)
                    .map(|p| std::net::SocketAddr::from((host_ip, p))),
                allowed,
            }
        }
    };
    let probe = probe::Probe::start(probe_setup, config.seed, me);
    let mut plain = probe::Totals::default();
    let mut conn_lost = 0u32;
    let mut live = u32::MAX;

    loop {
        interval.tick().await;
        let now = now_ms(&clock);
        while let Ok(ev) = node.events.try_recv() {
            // Connections to the other machines opening and closing
            // mid-match are worth a line each: they are rare and they
            // explain stalls. Once the match is over here, machines
            // leaving is not news. The match's own seconds stand still
            // during a stall, so the real time is given as well.
            let at = peer.world().tick / sim::TICKS_PER_SECOND;
            let real = now / 1000;
            match &ev {
                NetEvent::Disconnected(p) if done_at.is_none() => {
                    if let Some(n) = player_of.get(p) {
                        conn_lost += 1;
                        println!("note: at {at} s ({real} s on the clock) the connection to player {n} closed");
                    }
                }
                NetEvent::Connected { peer: p, addr, relayed, .. } if done_at.is_none() => {
                    if let Some(n) = player_of.get(p) {
                        println!(
                            "note: at {at} s ({real} s on the clock) connected to player {n} ({}, {})",
                            if addr.to_string().contains("quic") { "QUIC" } else { "TCP" },
                            if *relayed { "through a relay" } else { "directly" }
                        );
                    }
                }
                _ => {}
            }
            known.absorb(ev, false);
        }
        while let Ok((from_peer, packet)) = packets.try_recv() {
            let Some(&from) = player_of.get(&from_peer) else { continue };
            // A malformed packet is dropped; the sender's redundancy or
            // the silence rule deals with the consequences.
            if let Ok(msgs) = rx.entry(from).or_default().unpack(&packet) {
                for m in msgs {
                    peer.handle(from, m, now);
                }
            }
        }
        if *peer.status() == Status::Running {
            let tick = peer.world().tick;
            if tick != last_ai_tick {
                last_ai_tick = tick;
                orders.clear();
                admiral.issue(peer.world(), &mut orders);
                for o in orders.drain(..) {
                    peer.submit(o);
                }
            }
        }
        peer.frame(now);
        // A player the match has replaced is no longer counted by the
        // probe. If the plain link hears it again, that is worth a line:
        // it says how long the network was really down.
        if peer.live_humans() != live {
            live = peer.live_humans();
            probe.set_live(live);
        }
        for (n, silent_us) in probe.take_returns() {
            println!(
                "note: at {} s ({} s on the clock) the plain link heard player {n} again, after {} ms of silence",
                peer.world().tick / sim::TICKS_PER_SECOND,
                now / 1000,
                silent_us / 1000
            );
        }
        for (to, msg) in peer.drain_out() {
            let Some(&to_peer) = peer_of.get(&to) else { continue };
            links.entry(to).or_insert_with(|| open_link(&node.control, to_peer)).pending.push(msg);
        }
        let batching = peer.hub() == me;
        for link in links.values_mut() {
            if batching && now < link.last_flush + HUB_FLUSH_MS {
                continue;
            }
            if let Some((stream, packet)) = link.tx.pack(std::mem::take(&mut link.pending)) {
                link.last_flush = now;
                let _ = link.streams[stream].send(packet);
            }
        }
        if now >= last_report + 5000 && *peer.status() == Status::Running {
            last_report = now;
            let tick = peer.world().tick;
            let waited = peer.stats.stalled_ms;
            let reading = probe.take();
            let plain_text = if reading.heard {
                format!(
                    "ping {}, silence {} ms, lost {}",
                    ms_text(reading.ping_us),
                    reading.silence_us / 1000,
                    reading.lost
                )
            } else if reading.replaced {
                "n/a (the others were replaced)".to_string()
            } else {
                "n/a".to_string()
            };
            println!(
                "  {:>4} s of {total_s} s | order delay {} ms | ping (worst in last 5 s) {} | plain link: {plain_text} | waited {} ms | hub: player {} | AI seats: {}",
                tick / sim::TICKS_PER_SECOND,
                peer.delay_ticks() * 50,
                ms_text(std::mem::take(&mut known.ping_recent)),
                waited - std::mem::replace(&mut last_waited, waited),
                peer.hub(),
                peer.stats.drops,
            );
        }
        match (peer.status() != &Status::Running, done_at) {
            (true, None) => {
                done_at = Some(now);
                // Close the probe's books here: the other machines exit
                // in the next few seconds and that silence is not news.
                let _ = probe.take();
                plain = probe.totals();
            }
            // Stay up a few seconds: the hub must pass on the last inputs
            // and everyone's final hash must cross.
            (true, Some(t)) if now > t + 4000 => break,
            _ => {}
        }
    }

    let summary = peer.summary();
    let record = peer.record();
    let record_file = format!("match-{}-player{}.dfr", &hex(&summary.final_hash)[..8], me);
    if let Err(e) = std::fs::write(&record_file, record.encode()) {
        println!("note: could not save the match record: {e}");
    }
    Ok(Outcome {
        me,
        status: peer.status().clone(),
        mean_delay_ms: peer.stats.mean_delay_ms(summary.ticks),
        peak_delay_ms: peer.stats.delay_max as u64 * 50,
        waited_ms: peer.stats.stalled_ms,
        hub: peer.hub(),
        hub_changes: peer.stats.hub_changes,
        drops: peer.stats.drops,
        relayed_peers: known.connected.values().filter(|r| **r).count(),
        confirmed_by: peer.stats.confirmed_by,
        ping_mean_ms: ms_number(known.ping_sum / known.ping_count.max(1)),
        ping_worst_ms: ms_number(known.ping_worst),
        others: humans.len() - 1,
        woke_up: peer.stats.wakeups,
        conn_lost,
        plain,
        summary,
        record_file,
    })
}

/// Microseconds as milliseconds with one decimal, e.g. "12.3".
fn ms_number(us: u64) -> String {
    format!("{}.{}", us / 1000, us % 1000 / 100)
}

fn ms_text(us: u64) -> String {
    if us == 0 {
        "n/a".to_string()
    } else {
        format!("{} ms", ms_number(us))
    }
}

fn finish(o: Outcome) -> Result<(), AnyError> {
    let status = match &o.status {
        Status::Finished => "finished".to_string(),
        Status::Dropped => "dropped".to_string(),
        Status::Running => "running".to_string(),
        Status::Desync { tick, with, .. } => format!("DESYNC-at-tick-{tick}-with-player-{with}"),
    };
    // One machine-readable line; `local` and CI parse it.
    println!(
        "RESULT player={} status={status} ticks={} final={} chain={} mean_delay_ms={} peak_delay_ms={} waited_ms={} hub={} hub_changes={} ai_takeovers={} relayed_peers={} confirmed_by={} ping_mean_ms={} ping_worst_ms={} froze={} conn_lost={} plain_link={}",
        o.me,
        o.summary.ticks,
        hex(&o.summary.final_hash),
        hex(&o.summary.chain_digest),
        o.mean_delay_ms,
        o.peak_delay_ms,
        o.waited_ms,
        o.hub,
        o.hub_changes,
        o.drops,
        o.relayed_peers,
        o.confirmed_by,
        o.ping_mean_ms,
        o.ping_worst_ms,
        o.woke_up,
        o.conn_lost,
        if o.plain.heard {
            format!(
                "yes plain_ping_mean_ms={} plain_ping_worst_ms={} plain_silence_worst_ms={} plain_lost={} plain_received={}",
                ms_number(o.plain.ping_mean_us),
                ms_number(o.plain.ping_worst_us),
                o.plain.silence_worst_us / 1000,
                o.plain.lost,
                o.plain.received
            )
        } else {
            "no".to_string()
        },
    );
    println!("match record saved as {}", o.record_file);
    match o.status {
        Status::Finished if o.others > 0 && o.confirmed_by == 0 => {
            println!("FINISHED ALONE: no other machine confirmed this result.");
            println!("Every other machine lost contact (asleep, closed, or cut off) and this one played on by itself.");
            Err("the match was not completed together".into())
        }
        Status::Finished => {
            println!(
                "OK: this machine finished the match in sync with {} other machine(s).",
                o.confirmed_by
            );
            Ok(())
        }
        Status::Dropped => {
            if o.woke_up > 0 {
                println!("This computer went to sleep (or froze) during the match.");
            }
            Err("this machine lost contact and was replaced by an AI admiral; the match went on without it".into())
        }
        Status::Desync { .. } => {
            Err("DESYNC: this machine and another disagree. Send the saved record to Fable.".into())
        }
        Status::Running => Err("the match did not finish".into()),
    }
}

// ---------- local: a whole match on one computer ----------

async fn local(args: &[String]) -> Result<(), AnyError> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::process::Command;
    let players: u8 = num(args, "--players", 4)?;
    let minutes: u32 = num(args, "--minutes", 1)?;
    let kill_hub_at: u64 = num(args, "--kill-hub-at", 0)?;
    let kill_one_at: u64 = num(args, "--kill-one-at", 0)?;
    if players < 2 {
        return Err("local needs at least 2 players".into());
    }
    let exe = std::env::current_exe()?;
    let dir = std::env::temp_dir().join(format!("deco-net-local-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    println!("local match: {players} copies of the program on this computer, {minutes} min, real sockets");

    let (lines_tx, mut lines_rx) = mpsc::unbounded_channel::<(usize, String)>();
    let mut children = Vec::new();
    let spawn = |index: usize, cmd_args: Vec<String>| -> Result<tokio::process::Child, AnyError> {
        let mut child = Command::new(&exe)
            .args(cmd_args)
            .current_dir(&dir)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let out = child.stdout.take().ok_or("no stdout")?;
        let tx = lines_tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if tx.send((index, line)).is_err() {
                    break;
                }
            }
        });
        Ok(child)
    };
    children.push(Some(spawn(
        0,
        vec![
            "host".into(),
            "--players".into(),
            players.to_string(),
            "--minutes".into(),
            minutes.to_string(),
            "--port".into(),
            "0".into(),
            "--seed".into(),
            "1929".into(),
        ],
    )?));

    let mut invite: Option<String> = None;
    let mut results: HashMap<usize, String> = HashMap::new();
    let started = Instant::now();
    let limit = Duration::from_secs(minutes as u64 * 60 * 2 + 120);
    let mut match_started: Option<Instant> = None;
    let mut killed: HashSet<usize> = HashSet::new();
    let mut tick = tokio::time::interval(Duration::from_millis(200));
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            Some((index, line)) = lines_rx.recv() => {
                if index == 0 && invite.is_none() && line.starts_with("INVITE ") && line.contains("/127.0.0.1/") && line.contains("quic") {
                    let addr = line["INVITE ".len()..].split_whitespace().next().unwrap_or("").to_string();
                    for i in 1..players as usize {
                        children.push(Some(spawn(i, vec!["join".into(), addr.clone()])?));
                    }
                    invite = Some(addr);
                }
                if line.starts_with("everyone is here") {
                    match_started = Some(Instant::now());
                }
                if line.starts_with("RESULT ") {
                    results.insert(index, line.clone());
                }
                if line.starts_with("RESULT ") || line.starts_with("error") || line.contains("DESYNC") {
                    println!("  [copy {index}] {line}");
                }
            }
        }
        if let Some(t) = match_started {
            let s = t.elapsed().as_secs();
            let mut kill = |i: usize, why: &str| {
                if !killed.contains(&i) {
                    if let Some(Some(c)) = children.get_mut(i) {
                        let _ = c.start_kill();
                        println!("  killed copy {i} at {s} s ({why})");
                    }
                    killed.insert(i);
                }
            };
            if kill_hub_at > 0 && s >= kill_hub_at {
                kill(0, "the hub");
            }
            if kill_one_at > 0 && s >= kill_one_at {
                kill(players as usize - 1, "an ordinary player");
            }
        }
        let expected = players as usize - killed.len();
        if results.keys().filter(|k| !killed.contains(k)).count() >= expected {
            break;
        }
        if started.elapsed() > limit {
            return Err("timed out waiting for the copies to finish".into());
        }
    }
    let _ = std::fs::remove_dir_all(&dir);

    let field = |line: &str, key: &str| -> String {
        line.split_whitespace()
            .find_map(|w| w.strip_prefix(&format!("{key}=")).map(str::to_string))
            .unwrap_or_default()
    };
    let survivors: Vec<&String> =
        results.iter().filter(|(k, _)| !killed.contains(k)).map(|(_, v)| v).collect();
    let first = survivors.first().ok_or("no copy reported a result")?;
    let all_finished = survivors.iter().all(|l| field(l, "status") == "finished");
    let all_agree = survivors
        .iter()
        .all(|l| field(l, "final") == field(first, "final") && field(l, "chain") == field(first, "chain"));
    let worst_delay = survivors.iter().filter_map(|l| field(l, "mean_delay_ms").parse::<u64>().ok()).max();
    let takeovers = field(first, "ai_takeovers");
    println!(
        "{} copies finished | all in sync: {} | worst mean order delay {} ms | AI takeovers {} | final {}",
        survivors.len(),
        if all_agree { "YES" } else { "NO" },
        worst_delay.unwrap_or(0),
        takeovers,
        &field(first, "final")[..16.min(field(first, "final").len())]
    );
    if !all_finished || !all_agree {
        return Err("LOCAL MATCH FAILED: copies disagree or did not finish".into());
    }
    if takeovers.parse::<usize>().unwrap_or(0) != killed.len() {
        return Err("LOCAL MATCH FAILED: wrong number of AI takeovers".into());
    }
    println!("LOCAL MATCH PASSED");
    Ok(())
}
