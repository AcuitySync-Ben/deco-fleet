//! relay-node: a volunteer relay. Run it on any machine the internet can
//! reach (a cheap VPS, a Raspberry Pi with a forwarded port). Players who
//! cannot connect directly meet through it. It holds no accounts, keeps no
//! data and the game depends on no particular relay.

#[allow(dead_code)]
mod node;

use node::NetEvent;

fn main() {
    let port: u16 = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(node::DEFAULT_PORT + 1);
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    runtime.block_on(async {
        let mut n = match node::spawn(port, true) {
            Ok(n) => n,
            Err(e) => {
                println!("error: {e}");
                std::process::exit(1);
            }
        };
        println!("relay running on port {port} (UDP and TCP). Addresses to hand out with --relay:");
        while let Some(ev) = n.events.recv().await {
            match ev {
                NetEvent::Listening(a) | NetEvent::External(a) => {
                    println!("RELAY {}/p2p/{}", a, n.peer_id)
                }
                NetEvent::Note(note) => println!("note: {note}"),
                _ => {}
            }
        }
    });
}
