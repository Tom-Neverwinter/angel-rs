//! End to end over real UDP sockets on localhost.

use angel_proto::config::Config;
use angel_proto::cript;
use angel_proto::message::{FLAG_RUDP, HEADER_LEN, Header, seal, unseal};
use cherubim::{CMD_ECHO, CMD_LOGIN, CMD_LOGIN_OK, LoginRequest, Settings, serve};
use std::net::{Ipv4Addr, UdpSocket};
use std::time::{Duration, Instant};

const SERVER_IP: Ipv4Addr = Ipv4Addr::new(10, 1, 2, 3);

fn start() -> std::net::SocketAddr {
    let cfg = Config::parse(
        b"PASS=global\nDOMS=10.0.0.9\nKICS=5:10.0.0.1:TOKEN_T:ON\nUSER=cab:secret:\n",
    );
    let settings = Settings::from_config(&cfg);
    let sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = sock.local_addr().unwrap();
    std::thread::spawn(move || serve(sock, &settings, SERVER_IP, 0));
    addr
}

fn packet(command: u8, body: &[u8]) -> Vec<u8> {
    let h = Header {
        flg_and_len: (HEADER_LEN + body.len()) as u16,
        seq_and_command: command as u16,
        ..Header::default()
    };
    let mut p = h.to_bytes().to_vec();
    p.extend_from_slice(body);
    seal(p)
}

#[test]
fn login_reply_is_sent_and_retransmitted() {
    let server = start();
    let client = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();

    let mut req = LoginRequest {
        login_name: [0; 40],
        uniq_name: [0; 60],
        game_class: 5,
        speed: 10_000,
    };
    req.login_name[..3].copy_from_slice(b"cab");
    client
        .send_to(&packet(CMD_LOGIN, &req.to_bytes()), server)
        .unwrap();

    let mut buf = [0u8; 1024];
    let (n, from) = client.recv_from(&mut buf).unwrap();
    let first = buf[..n].to_vec();
    assert_eq!(from, server, "replies come from the main port");
    let (p, version) = unseal(&first).unwrap();
    assert_eq!(version, 0x10);
    let h = Header::parse(p).unwrap();
    assert_eq!(h.command(), CMD_LOGIN_OK);
    assert_eq!(h.flags() & FLAG_RUDP, FLAG_RUDP);
    assert_eq!((h.from_ip, h.send_seq), (u32::from(SERVER_IP), 0));
    let go = cript::decode(&p[HEADER_LEN..], b"secret", 0x144).unwrap();
    assert!(go.starts_with(b"cab\0"));
    let bootstrap = u32::from_be_bytes(go[0x30..0x34].try_into().unwrap());
    assert_ne!(bootstrap, 0);

    // A second login from the same address while the session lives is ignored...
    client
        .send_to(&packet(CMD_LOGIN, &req.to_bytes()), server)
        .unwrap();
    // ...so the next datagram is the ~0.92 s retransmission, byte-identical.
    let t = Instant::now();
    let (n, _) = client.recv_from(&mut buf).unwrap();
    assert_eq!(&buf[..n], &first[..]);
    let waited = t.elapsed();
    assert!(
        waited > Duration::from_millis(600) && waited < Duration::from_millis(1500),
        "{waited:?}"
    );
}

#[test]
fn echo_returns_server_time() {
    let server = start();
    let client = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    client
        .send_to(
            &packet(CMD_ECHO, &[9, 8, 7, 6, 5, 4, 3, 2, 0, 0, 0, 0, 0, 0, 0, 0]),
            server,
        )
        .unwrap();
    let mut buf = [0u8; 256];
    let (n, _) = client.recv_from(&mut buf).unwrap();
    let (p, _) = unseal(&buf[..n]).unwrap();
    assert_eq!(Header::parse(p).unwrap().command(), CMD_ECHO);
    assert_eq!(&p[16..24], &[9, 8, 7, 6, 5, 4, 3, 2]);
    assert!(u32::from_be_bytes(p[24..28].try_into().unwrap()) > 1_700_000_000);
}
