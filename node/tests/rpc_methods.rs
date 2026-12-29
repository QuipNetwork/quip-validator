//! Hacken WP2 F-2026-20585: the node does not serve the BABE RPC (`babe_epochAuthorship`), and
//! still authors blocks without it (the BABE worker handle is kept alive).

mod common;

use std::{
    io::{ErrorKind, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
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

/// One JSON-RPC call over HTTP/1.1, within 10 s; `None` while the server is not up.
fn rpc(port: u16, method: &str) -> Option<serde_json::Value> {
    rpc_within(port, method, Duration::from_secs(10))
}

/// [`rpc`] within `limit` of wall-clock time, end to end. Connecting, writing and every read are
/// bounded by the time left, so a server that sends its reply in slow pieces can't hold the call
/// past `limit`. `None` if the call isn't complete by then.
fn rpc_within(port: u16, method: &str, limit: Duration) -> Option<serde_json::Value> {
    let deadline = Instant::now().checked_add(limit)?;
    let left = || Some(deadline.saturating_duration_since(Instant::now())).filter(|d| !d.is_zero());
    let body = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":[]}}"#);
    let mut stream =
        TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), left()?).ok()?;
    let request = format!(
        "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.set_write_timeout(Some(left()?)).ok()?;
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        stream.set_read_timeout(Some(left()?)).ok()?;
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => response.extend_from_slice(&chunk[..n]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    left()?;
    let response = String::from_utf8(response).ok()?;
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

    // Startup, under QUIP_NODE_READY_TIMEOUT (see `common`). Each request, end to end, takes at
    // most the time left, and a reply that arrives after the deadline doesn't count.
    let (deadline, timeout) = common::node_ready_deadline();
    let not_up = || {
        format!(
            "RPC server did not come up within {}s (QUIP_NODE_READY_TIMEOUT)",
            timeout.as_secs()
        )
    };
    let methods = loop {
        assert!(
            node.0.try_wait().unwrap().is_none(),
            "node exited during startup"
        );
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "{}", not_up());
        if let Some(methods) =
            rpc_within(rpc_port, "rpc_methods", left.min(Duration::from_secs(10)))
        {
            assert!(Instant::now() < deadline, "{}", not_up());
            break methods;
        }
        std::thread::sleep(
            deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(500)),
        );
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

/// A local stand-in for the node's RPC server: it reads one whole request, then sends a valid
/// `rpc_methods` reply in `pieces` parts, `gap` apart, and closes.
fn fake_rpc_server(pieces: usize, gap: Duration) -> (u16, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        // The whole request, up to its JSON body's last brace, so closing never resets the
        // connection on unread request bytes.
        let mut request = Vec::new();
        let mut byte = [0u8; 1];
        while !request.ends_with(b"]}") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
            request.push(byte[0]);
        }
        let body = r#"{"jsonrpc":"2.0","id":1,"result":{"methods":["rpc_methods"]}}"#;
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n{body}",
            body.len()
        );
        for piece in reply.as_bytes().chunks(reply.len().div_ceil(pieces)) {
            if stream
                .write_all(piece)
                .and_then(|()| stream.flush())
                .is_err()
            {
                return;
            }
            std::thread::sleep(gap);
        }
    });
    (port, server)
}

/// A server that sends a complete, valid reply in small pieces, slowly enough that the whole
/// reply takes longer than the call's limit (15 pieces 200 ms apart: the last at 2.8 s, against
/// 1 s). The call gives up at the limit, before the reply ends. The 2.5 s bound leaves a loaded
/// runner 1.5 s of slack and still falls before the last piece.
#[test]
fn a_reply_trickled_past_the_limit_is_cut_off_at_the_limit() {
    let (port, server) = fake_rpc_server(15, Duration::from_millis(200));
    let start = Instant::now();
    let reply = rpc_within(port, "rpc_methods", Duration::from_secs(1));
    let took = start.elapsed();
    assert_eq!(
        reply, None,
        "a reply finishing after the limit doesn't count"
    );
    assert!(
        took < Duration::from_millis(2_500),
        "the call took {took:?}, over a 1 s limit"
    );
    server.join().unwrap();
}

/// The control: the same server, sending its reply at once, is read in full. The 10 s limit costs
/// nothing when the reply is prompt, and leaves a loaded runner room.
#[test]
fn a_prompt_reply_within_the_limit_is_read() {
    let (port, server) = fake_rpc_server(1, Duration::ZERO);
    let reply = rpc_within(port, "rpc_methods", Duration::from_secs(10));
    assert_eq!(
        reply,
        Some(serde_json::json!({ "methods": ["rpc_methods"] }))
    );
    server.join().unwrap();
}

/// `common`'s parser reads `QUIP_NODE_READY_TIMEOUT` as `scripts/wait-for-dev-node.sh` does.
#[test]
fn ready_timeout_parses_as_the_shell_wait_does() {
    assert_eq!(
        common::parse_ready_timeout(None),
        Ok(Duration::from_secs(900))
    );
    for (value, secs) in [("1", 1), ("42", 42), ("900", 900), ("3600", 3600)] {
        assert_eq!(
            common::parse_ready_timeout(Some(value)),
            Ok(Duration::from_secs(secs)),
            "{value:?}"
        );
    }
    for bad in [
        "",
        "0",
        "00",
        "012",
        "-5",
        "+5",
        "abc",
        "1.5",
        "1e3",
        "inf",
        " 5",
        "5 ",
        "5s",
        "99999999999999999999999",
    ] {
        let error = common::parse_ready_timeout(Some(bad)).expect_err(bad);
        assert!(
            error.contains("must be a positive whole number"),
            "{bad:?}: {error}"
        );
        assert!(error.contains(&format!("'{bad}'")), "{bad:?}: {error}");
    }
}
