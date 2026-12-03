//! The libp2p node: QUIC (and TCP as a fallback), relay client and relay
//! server, hole punching (DCUtR), UPnP port mapping, and raw streams for
//! the game and lobby protocols. No server is involved anywhere: nodes
//! only ever talk to other players' nodes (and the home router, for UPnP).

use futures::StreamExt;
use libp2p::core::multiaddr::Protocol;
use libp2p::swarm::dial_opts::{DialOpts, PeerCondition};
use libp2p::swarm::{NetworkBehaviour, SwarmEvent};
use libp2p::{dcutr, identify, noise, ping, relay, tcp, upnp, yamux, Multiaddr, PeerId, StreamProtocol};
use libp2p_stream as stream;
use std::error::Error;
use std::time::Duration;
use tokio::sync::mpsc;

pub const GAME_PROTOCOL: StreamProtocol = StreamProtocol::new("/deco-fleet/game/0");
pub const LOBBY_PROTOCOL: StreamProtocol = StreamProtocol::new("/deco-fleet/lobby/0");
pub const DEFAULT_PORT: u16 = 47800;

#[derive(NetworkBehaviour)]
struct Behaviour {
    relay_client: relay::client::Behaviour,
    /// Every node offers to relay for others in its match. It only gets
    /// used if this node turns out to be reachable.
    relay: relay::Behaviour,
    identify: identify::Behaviour,
    ping: ping::Behaviour,
    dcutr: dcutr::Behaviour,
    upnp: upnp::tokio::Behaviour,
    stream: stream::Behaviour,
}

pub enum Cmd {
    Listen(Multiaddr),
    Dial(Multiaddr),
    DialPeer(PeerId, Vec<Multiaddr>),
}

#[derive(Debug)]
pub enum NetEvent {
    Listening(Multiaddr),
    /// An address the outside world can reach us on (UPnP or confirmed).
    External(Multiaddr),
    Connected { peer: PeerId, addr: Multiaddr, relayed: bool, inbound: bool },
    Disconnected(PeerId),
    /// Addresses a peer says it listens on.
    PeerAddrs(PeerId, Vec<Multiaddr>),
    DialFailed(String),
    /// Round-trip time to a peer in microseconds, measured once a second.
    Ping(u64),
    Note(String),
}

pub struct Node {
    pub peer_id: PeerId,
    pub control: stream::Control,
    pub cmd: mpsc::UnboundedSender<Cmd>,
    pub events: mpsc::UnboundedReceiver<NetEvent>,
}

pub fn is_relayed(addr: &Multiaddr) -> bool {
    addr.iter().any(|p| matches!(p, Protocol::P2pCircuit))
}

/// The peer id at the end of an address, if it has one.
pub fn peer_of(addr: &Multiaddr) -> Option<PeerId> {
    addr.iter().filter_map(|p| if let Protocol::P2p(id) = p { Some(id) } else { None }).last()
}

/// Start a node listening on `port` (0 picks any free port).
pub fn spawn(port: u16, relay_server: bool) -> Result<Node, Box<dyn Error + Send + Sync>> {
    let mut swarm = libp2p::SwarmBuilder::with_new_identity()
        .with_tokio()
        .with_tcp(tcp::Config::default().nodelay(true), noise::Config::new, yamux::Config::default)?
        .with_quic()
        .with_relay_client(noise::Config::new, yamux::Config::default)?
        .with_behaviour(|key, relay_client| {
            let id = key.public().to_peer_id();
            let mut relay_cfg = relay::Config::default();
            // Game traffic may flow through a player's relay for a whole
            // match, so the stock per-circuit limits are lifted.
            relay_cfg.max_circuit_duration = Duration::from_secs(6 * 60 * 60);
            relay_cfg.max_circuit_bytes = 1 << 40;
            relay_cfg.max_circuits = if relay_server { 1024 } else { 64 };
            relay_cfg.max_circuits_per_peer = 32;
            relay_cfg.max_reservations_per_peer = 8;
            Behaviour {
                relay_client,
                relay: relay::Behaviour::new(id, relay_cfg),
                identify: identify::Behaviour::new(identify::Config::new(
                    "/deco-fleet/0".to_string(),
                    key.public(),
                )),
                ping: ping::Behaviour::new(ping::Config::new().with_interval(Duration::from_secs(1))),
                dcutr: dcutr::Behaviour::new(id),
                upnp: upnp::tokio::Behaviour::default(),
                stream: stream::Behaviour::new(),
            }
        })?
        .with_swarm_config(|c| c.with_idle_connection_timeout(Duration::from_secs(120)))
        .build();

    swarm.listen_on(format!("/ip4/0.0.0.0/udp/{port}/quic-v1").parse()?)?;
    swarm.listen_on(format!("/ip4/0.0.0.0/tcp/{port}").parse()?)?;

    let peer_id = *swarm.local_peer_id();
    let control = swarm.behaviour().stream.new_control();
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<Cmd>();
    let (ev_tx, ev_rx) = mpsc::unbounded_channel::<NetEvent>();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                cmd = cmd_rx.recv() => {
                    let Some(cmd) = cmd else { break };
                    let result = match cmd {
                        Cmd::Listen(addr) => swarm.listen_on(addr).map(|_| ()).map_err(|e| e.to_string()),
                        Cmd::Dial(addr) => swarm.dial(addr).map_err(|e| e.to_string()),
                        Cmd::DialPeer(peer, addrs) => swarm
                            .dial(
                                DialOpts::peer_id(peer)
                                    .addresses(addrs)
                                    .condition(PeerCondition::DisconnectedAndNotDialing)
                                    .build(),
                            )
                            .map_err(|e| e.to_string()),
                    };
                    if let Err(e) = result {
                        let _ = ev_tx.send(NetEvent::DialFailed(e));
                    }
                }
                event = swarm.select_next_some() => {
                    let out = match event {
                        SwarmEvent::NewListenAddr { address, .. } => {
                            // A relay only hands out slots once it knows an
                            // address of its own. A dedicated relay is run
                            // where it is reachable, so its listen addresses
                            // are that.
                            if relay_server {
                                swarm.add_external_address(address.clone());
                            }
                            Some(NetEvent::Listening(address))
                        }
                        SwarmEvent::ListenerClosed { reason: Err(e), .. } => {
                            Some(NetEvent::Note(format!("a listener closed: {e}")))
                        }
                        SwarmEvent::ListenerError { error, .. } => {
                            Some(NetEvent::Note(format!("listener problem: {error}")))
                        }
                        SwarmEvent::ExternalAddrConfirmed { address } => Some(NetEvent::External(address)),
                        SwarmEvent::ConnectionEstablished { peer_id, endpoint, .. } => {
                            let addr = endpoint.get_remote_address().clone();
                            Some(NetEvent::Connected {
                                peer: peer_id,
                                // Asks the endpoint, not the remote address:
                                // an incoming relayed connection's remote
                                // address is only the peer's id.
                                relayed: endpoint.is_relayed(),
                                inbound: endpoint.is_listener(),
                                addr,
                            })
                        }
                        SwarmEvent::ConnectionClosed { peer_id, num_established: 0, .. } => {
                            Some(NetEvent::Disconnected(peer_id))
                        }
                        SwarmEvent::OutgoingConnectionError { error, .. } => {
                            Some(NetEvent::DialFailed(error.to_string()))
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Identify(identify::Event::Received {
                            peer_id,
                            info,
                            ..
                        })) => {
                            // What the other side sees as our address is a
                            // candidate for hole punching.
                            swarm.add_external_address(info.observed_addr.clone());
                            Some(NetEvent::PeerAddrs(peer_id, info.listen_addrs))
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Ping(ping::Event { result: Ok(rtt), .. })) => {
                            Some(NetEvent::Ping(rtt.as_micros() as u64))
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Upnp(upnp::Event::NewExternalAddr {
                            external_addr,
                            ..
                        })) => Some(NetEvent::External(external_addr)),
                        SwarmEvent::Behaviour(BehaviourEvent::Upnp(upnp::Event::GatewayNotFound)) => {
                            Some(NetEvent::Note("router: no UPnP gateway found".into()))
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Upnp(upnp::Event::NonRoutableGateway)) => {
                            Some(NetEvent::Note("router: UPnP gateway is not on the public internet".into()))
                        }
                        SwarmEvent::Behaviour(BehaviourEvent::Dcutr(e)) => Some(NetEvent::Note(match e.result {
                            Ok(_) => format!("hole punch to {} succeeded: direct connection", e.remote_peer_id),
                            Err(err) => format!("hole punch to {} failed ({err}): staying on relay", e.remote_peer_id),
                        })),
                        SwarmEvent::Behaviour(BehaviourEvent::RelayClient(
                            relay::client::Event::ReservationReqAccepted { relay_peer_id, .. },
                        )) => Some(NetEvent::Note(format!("reachable through relay {relay_peer_id}"))),
                        _ => None,
                    };
                    if let Some(out) = out {
                        if ev_tx.send(out).is_err() {
                            break;
                        }
                    }
                }
            }
        }
    });

    Ok(Node { peer_id, control, cmd: cmd_tx, events: ev_rx })
}

/// Length-prefixed frames on a stream.
pub async fn write_frame<S: futures::AsyncWrite + Unpin>(s: &mut S, bytes: &[u8]) -> std::io::Result<()> {
    use futures::AsyncWriteExt;
    s.write_all(&(bytes.len() as u32).to_le_bytes()).await?;
    s.write_all(bytes).await?;
    s.flush().await
}

pub async fn read_frame<S: futures::AsyncRead + Unpin>(s: &mut S) -> std::io::Result<Vec<u8>> {
    use futures::AsyncReadExt;
    let mut len = [0u8; 4];
    s.read_exact(&mut len).await?;
    let len = u32::from_le_bytes(len) as usize;
    if len > 4 * 1024 * 1024 {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut buf = vec![0u8; len];
    s.read_exact(&mut buf).await?;
    Ok(buf)
}
