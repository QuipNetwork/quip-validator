//! Hacken WP2 F-2026-20585: the node does not serve the BABE RPC (`babe_epochAuthorship`), and
//! still authors blocks without it (the BABE worker handle is kept alive).

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Node(Child);

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// One JSON-RPC call over HTTP/1.1; `None` while the server is not up.
fn rpc(port: u16, method: &str) -> Option<serde_json::Value> {
    let body = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":[]}}"#);
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .ok()?;
    write!(
        stream,
        "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).ok()?;
    let (_, json) = response.split_once("\r\n\r\n")?;
    serde_json::from_str::<serde_json::Value>(json)
        .ok()?
        .get("result")
        .cloned()
}

#[test]
fn node_does_not_serve_babe_epoch_authorship_and_keeps_authoring() {
    let rpc_port = free_port();
    let mut node = Node(
        Command::new(env!("CARGO_BIN_EXE_quip-network-node"))
            .args([
                "--dev",
                "--tmp",
                "--no-telemetry",
                "--no-prometheus",
                "--no-mdns",
            ])
            .args(["--port", &free_port().to_string()])
            .args(["--rpc-port", &rpc_port.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("node starts"),
    );

    let deadline = Instant::now() + Duration::from_secs(180);
    let methods = loop {
        if let Some(methods) = rpc(rpc_port, "rpc_methods") {
            break methods;
        }
        assert!(
            node.0.try_wait().unwrap().is_none(),
            "node exited during startup"
        );
        assert!(Instant::now() < deadline, "RPC server did not come up");
        std::thread::sleep(Duration::from_millis(500));
    };
    let methods: Vec<&str> = methods["methods"]
        .as_array()
        .expect("rpc_methods lists methods")
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();

    // The node's own RPC extensions are still served.
    assert!(methods.contains(&"system_accountNextIndex"));
    assert!(methods.contains(&"payment_queryInfo"));
    assert!(
        !methods.iter().any(|m| m.starts_with("babe_")),
        "the BABE RPC is served: {methods:?}"
    );

    // Without the BABE RPC holding the worker handle, the node must keep running and authoring.
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let number = rpc(rpc_port, "chain_getHeader")
            .and_then(|h| h["number"].as_str().map(str::to_owned))
            .map(|n| u64::from_str_radix(n.trim_start_matches("0x"), 16).unwrap())
            .unwrap_or(0);
        if number >= 2 {
            break;
        }
        assert!(
            node.0.try_wait().unwrap().is_none(),
            "node exited while authoring"
        );
        assert!(Instant::now() < deadline, "node did not author two blocks");
        std::thread::sleep(Duration::from_secs(1));
    }
}
