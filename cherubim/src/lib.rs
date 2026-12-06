//! Cherubim: the ANGEL login / bootstrap server.
//!
//! A cabinet sends command `0x2c` (plain UDP) to port 30010. Cherubim answers with command `0x2d`:
//! a 0x144-byte struct, Blowfish-encrypted with the user's password, telling the cabinet where
//! KICS (Virtues) and Dominions are and handing it a KICS token encrypted with the token name.
//! The reply is flagged reliable, but Cherubim never reads a cabinet's ACKs: it simply sends the
//! reply 5 times on a backing-off timer and then forgets the client.

pub mod dns;
pub mod http;
pub mod logging;
pub mod netdata;
pub mod vacant;

use angel_proto::config::Config;
use angel_proto::cript;
use angel_proto::message::{FLAG_RUDP, FLAGS_SERVER, HEADER_LEN, Header, seal, unseal};
use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const PORT: u16 = 30010;
/// First per-client "bootstrap" port; the original binds upward from here.
pub const FIRST_CLIENT_PORT: u16 = 30051;
pub const KICS_PORT: u32 = 30050;
pub const DOMINIONS_PORT: u32 = 30030;

pub const CMD_LOGIN: u8 = 0x2c;
pub const CMD_LOGIN_OK: u8 = 0x2d;
pub const CMD_LOGIN_NG: u8 = 0x2e;
pub const CMD_ECHO: u8 = 0x40;
/// Error code in a `CMD_LOGIN_NG` reply for a refused name.
pub const NG_BAD_NAME: u32 = 0x16;
/// `AgeFlg` for registered users younger than 14.
pub const AGE_FLAG_MINOR: u32 = 0x17;

const LOGIN_REQ_LEN: usize = 0x78;
const LOGIN_REPLY_LEN: usize = 0x144;
const TOKEN_LEN: usize = 0x6c;
const TOKEN_INT1: u32 = 0x009a_2112;
const TOKEN_INT2: u32 = 0x0134_4224;
const TRANSMISSIONS: u8 = 5;
const CLIENT_TIMEOUT: Duration = Duration::from_millis(10_000);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kics {
    pub class: u32,
    pub ip: String,
    pub token: String,
    /// `ON` in the config; selects the `JoinGUMS` reply path (every shipped config uses ON).
    pub need_gums: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub name: Vec<u8>,
    /// Empty means "use the global password" (`*` in the config).
    pub pass: Vec<u8>,
    pub age: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub global_pass: Vec<u8>,
    pub dominions_ip: String,
    pub kics: Vec<Kics>,
    pub users: Vec<User>,
    /// Names with this many digit characters or more are refused (`BNUM`).
    pub accept_number: i32,
}

/// C `atoi`: optional sign and leading digits, 0 if none.
fn atoi(s: &str) -> i32 {
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let n = rest
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0i32, |n, d| {
            n.wrapping_mul(10).wrapping_add((d - b'0') as i32)
        });
    if neg { -n } else { n }
}

/// C string semantics over a fixed buffer: bytes up to the first NUL.
fn cstr(b: &[u8]) -> &[u8] {
    &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]
}

/// `strncpy(dst, src, n)` into a zeroed buffer.
fn strncpy(dst: &mut [u8], src: &[u8]) {
    let src = cstr(src);
    let n = src.len().min(dst.len());
    dst[..n].copy_from_slice(&src[..n]);
}

/// `inet_addr`: dotted quad to wire bytes, `255.255.255.255` (INADDR_NONE) if unparsable.
/// shortcut: plain dotted decimal only; glibc also takes hex/octal/short forms. Upgrade if a config needs them.
fn inet_addr(s: &str) -> [u8; 4] {
    s.parse::<Ipv4Addr>().map_or([0xff; 4], |a| a.octets())
}

impl Settings {
    /// Build from a parsed `.angel_cherubim`. Keys dispatch on their first 4 bytes, as in `DispatchSet`.
    pub fn from_config(cfg: &Config) -> Self {
        let mut s = Settings {
            global_pass: vec![],
            dominions_ip: String::new(),
            kics: vec![],
            users: vec![],
            accept_number: 3,
        };
        for (key, value) in &cfg.entries {
            let field = |i: usize| value.split(':').nth(i).unwrap_or("");
            match key.as_bytes().get(..4) {
                Some(b"PASS") => s.global_pass = value.as_bytes().to_vec(),
                Some(b"DOMS") => s.dominions_ip = value.clone(),
                Some(b"BNUM") => s.accept_number = atoi(value),
                Some(b"KICS") => {
                    // class:ip:token:ON|OFF; only the last field may contain ':'.
                    let mut it = value.splitn(4, ':');
                    let (class, ip, token, on) = (
                        it.next().unwrap_or(""),
                        it.next().unwrap_or(""),
                        it.next().unwrap_or(""),
                        it.next().unwrap_or(""),
                    );
                    let class = atoi(class);
                    if class <= 0 {
                        crate::log!(
                            "cherubim: ignoring KICS entry with class {class} (original asserts)"
                        );
                        continue;
                    }
                    s.kics.push(Kics {
                        class: class as u32,
                        ip: ip.into(),
                        token: token.into(),
                        need_gums: on.starts_with("ON"),
                    });
                }
                Some(b"USER") => {
                    let (name, pass, age) = (field(0), field(1), value.splitn(3, ':').nth(2));
                    s.users.push(User {
                        name: name.as_bytes().to_vec(),
                        pass: if pass == "*" {
                            vec![]
                        } else {
                            pass.as_bytes().to_vec()
                        },
                        age: age.filter(|a| !a.is_empty()).map_or(1000, atoi),
                    });
                }
                // GSMA (Seraphim link), MEMS, BADN, DLAY, PORT: not needed for cabinet logins yet.
                _ => {}
            }
        }
        s
    }

    /// `RandomPickUp`: the list is built by prepending, so the *last* entry for a class wins.
    fn kics_for(&self, class: u32) -> Option<&Kics> {
        self.kics.iter().rev().find(|k| k.class == class)
    }

    fn user(&self, name: &[u8]) -> Option<&User> {
        self.users.iter().find(|u| cstr(&u.name) == name)
    }
}

/// Body of `CMD_LOGIN` (`_FromClientToBootStrap`, 0x78 bytes, big-endian integers).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginRequest {
    pub login_name: [u8; 40],
    pub uniq_name: [u8; 60],
    pub game_class: i32,
    pub speed: u32,
}

impl LoginRequest {
    pub fn parse(body: &[u8]) -> Option<Self> {
        let b = body.get(..LOGIN_REQ_LEN)?;
        let be = |i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
        Some(Self {
            login_name: b[..0x28].try_into().unwrap(),
            uniq_name: b[0x28..0x64].try_into().unwrap(),
            game_class: be(0x64) as i32,
            speed: be(0x74),
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![0; LOGIN_REQ_LEN];
        b[..0x28].copy_from_slice(&self.login_name);
        b[0x28..0x64].copy_from_slice(&self.uniq_name);
        b[0x64..0x68].copy_from_slice(&self.game_class.to_be_bytes());
        b[0x74..0x78].copy_from_slice(&self.speed.to_be_bytes());
        b
    }

    /// The original stores the low 16 bits of `Speed` as the client's `Performance`.
    pub fn performance(&self) -> u16 {
        self.speed as u16
    }
}

/// `CountNumericInName`: ASCII digits plus EUC-JP fullwidth digits and kanji numerals.
/// Any byte with the high bit set consumes two bytes.
pub fn count_numerals(name: &[u8]) -> i32 {
    #[rustfmt::skip]
    const NUMERALS: [[u8; 2]; 24] = [
        [0xa3, 0xb0], [0xa3, 0xb1], [0xa3, 0xb2], [0xa3, 0xb3], [0xa3, 0xb4], // ０-４
        [0xa3, 0xb5], [0xa3, 0xb6], [0xa3, 0xb7], [0xa3, 0xb8], [0xa3, 0xb9], // ５-９
        [0xb0, 0xec], [0xc6, 0xf3], [0xbb, 0xb0], [0xbb, 0xcd], [0xb8, 0xde], // 一二三四五
        [0xcf, 0xbb], [0xbc, 0xb7], [0xc8, 0xac], [0xb6, 0xe5], [0xce, 0xed], // 六七八九零
        [0xbd, 0xbd], [0xc9, 0xb4], [0xc0, 0xe9], [0xcb, 0xfc],               // 十百千万
    ];
    let (mut i, mut count) = (0, 0);
    while i < name.len() {
        let c = name[i];
        if c.is_ascii_digit() {
            count += 1;
        } else if c & 0x80 != 0 {
            let pair = [c, name.get(i + 1).copied().unwrap_or(0)];
            count += NUMERALS.contains(&pair) as i32;
            i += 1;
        }
        i += 1;
    }
    count
}

/// What Cherubim sends back for one login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub command: u8,
    pub body: Vec<u8>,
    /// Value for the header's `FromIPAddr`, as wire bytes.
    pub from_ip: [u8; 4],
}

/// The reply to a `CMD_LOGIN`, following `CheckUserName` / `JoinGUMS`.
/// `None` means the original sends nothing (unknown game class).
pub fn login_reply(
    s: &Settings,
    req: &LoginRequest,
    server_ip: Ipv4Addr,
    bootstrap_port: u16,
) -> Option<Reply> {
    if req.game_class <= 0 {
        return None; // the original asserts and the daemon restarts
    }
    let kics = s.kics_for(req.game_class as u32)?;
    let name = cstr(&req.login_name);
    let user = s.user(name);
    let ip = server_ip.octets();

    if user.is_none() && count_numerals(name) >= s.accept_number {
        // shortcut: the bad-word list (BADN) isn't implemented; only the numeral rule refuses names.
        let mut body = (bootstrap_port as u32).to_be_bytes().to_vec();
        body.extend_from_slice(&NG_BAD_NAME.to_be_bytes());
        return Some(Reply {
            command: CMD_LOGIN_NG,
            body,
            from_ip: ip,
        });
    }

    let age_flag = match user {
        Some(u) if u.age < 14 => AGE_FLAG_MINOR,
        _ => 0,
    };
    let pass = user
        .map(|u| cstr(&u.pass))
        .filter(|p| !p.is_empty())
        .unwrap_or(cstr(&s.global_pass));
    let key = if kics.need_gums {
        // JoinGUMS copies the password into a char[16] followed by AgeFlg: a 16+ byte password
        // loses its NUL and strlen runs on into AgeFlg's little-endian bytes.
        let mut buf = [0u8; 20];
        strncpy(&mut buf[..16], pass);
        buf[16..].copy_from_slice(&age_flag.to_le_bytes());
        cstr(&buf).to_vec()
    } else {
        pass.to_vec()
    };

    // KICS token: integers stay in x86 (little-endian) order; the client gets them back as-is.
    let mut token = [0u8; TOKEN_LEN];
    strncpy(&mut token[..0x28], kics.token.as_bytes());
    strncpy(&mut token[0x28..0x64], &req.uniq_name);
    token[0x64..0x68].copy_from_slice(&TOKEN_INT1.to_le_bytes());
    token[0x68..0x6c].copy_from_slice(&TOKEN_INT2.to_le_bytes());
    let token_key = cstr(&token).to_vec(); // strlen(KICSTokenName), overrunning into UniqName if 40 long
    let token = cript::encode(&token, &token_key).ok()?;

    let mut go = [0u8; LOGIN_REPLY_LEN];
    strncpy(&mut go[..0x28], name);
    go[0x28..0x2c].copy_from_slice(&inet_addr(&kics.ip));
    go[0x2c..0x30].copy_from_slice(&KICS_PORT.to_be_bytes());
    go[0x30..0x34].copy_from_slice(&(bootstrap_port as u32).to_be_bytes());
    go[0x34..0x38].copy_from_slice(&(token.len() as u32).to_be_bytes());
    go[0x38..0x3c].copy_from_slice(&age_flag.to_be_bytes());
    go[0x3c..0x3c + token.len()].copy_from_slice(&token);
    go[0x13c..0x140].copy_from_slice(&inet_addr(&s.dominions_ip));
    go[0x140..0x144].copy_from_slice(&DOMINIONS_PORT.to_be_bytes());

    // Quirk: the non-GUMS path for unregistered names writes the IP through htonl a second time.
    let from_ip = if !kics.need_gums && user.is_none() {
        [ip[3], ip[2], ip[1], ip[0]]
    } else {
        ip
    };
    Some(Reply {
        command: CMD_LOGIN_OK,
        body: cript::encode(&go, &key).ok()?,
        from_ip,
    })
}

/// Header + body + token for a reliable server packet (`SetMessage` with flags 0xb000).
pub fn reliable_packet(r: &Reply, send_seq: u32) -> Vec<u8> {
    let h = Header {
        flg_and_len: FLAG_RUDP | FLAGS_SERVER | (HEADER_LEN + r.body.len()) as u16,
        seq_and_command: r.command as u16,
        from_ip: u32::from_be_bytes(r.from_ip),
        send_seq,
        ack_seq: 0,
    };
    let mut p = h.to_bytes().to_vec();
    p.extend_from_slice(&r.body);
    seal(p)
}

/// `EchoTime`: echo the first 8 body bytes and append the server's time (seconds, microseconds).
pub fn echo_packet(req_body: &[u8], server_ip: Ipv4Addr, now: SystemTime) -> Vec<u8> {
    let t = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let mut body = [0u8; 16];
    let n = req_body.len().min(8);
    body[..n].copy_from_slice(&req_body[..n]);
    body[8..12].copy_from_slice(&(t.as_secs() as u32).to_be_bytes());
    body[12..16].copy_from_slice(&t.subsec_micros().to_be_bytes());
    let h = Header {
        flg_and_len: FLAGS_SERVER | (HEADER_LEN + body.len()) as u16,
        seq_and_command: CMD_ECHO as u16,
        from_ip: u32::from_be_bytes(server_ip.octets()),
        ..Header::default()
    };
    let mut p = h.to_bytes().to_vec();
    p.extend_from_slice(&body);
    seal(p)
}

/// Wait after the `sent`-th transmission (1-based) before the next one, from `RawSendToClient`:
/// `max(150, Delay + (len + perf + 0x397) / len + 0x37c)`, where `Delay` starts at
/// `RealSpeed * 3` (0 for a fresh client) and grows by 200 ms per retry.
pub fn resend_wait(sent: u8, total_len: u32, performance: u16) -> Duration {
    let delay = 200 * (sent as u32 - 1);
    let wait = delay + (total_len + performance as u32 + 0x397) / total_len + 0x37c;
    Duration::from_millis(wait.max(150) as u64)
}

struct Session {
    peer: SocketAddr,
    /// Holds the bootstrap port for the session's lifetime, as the original does.
    _port: UdpSocket,
    logged_in: bool,
    packet: Vec<u8>,
    performance: u16,
    sent: u8,
    next_at: Instant,
    born: Instant,
}

fn bind_client_port(first: u16) -> io::Result<UdpSocket> {
    if first == 0 {
        return UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0));
    }
    (first..=u16::MAX)
        .take(10_000)
        .find_map(|p| UdpSocket::bind((Ipv4Addr::UNSPECIFIED, p)).ok())
        .ok_or_else(|| io::Error::new(ErrorKind::AddrInUse, "no free client port"))
}

/// Run Cherubim on `sock` forever. `first_client_port` 0 lets the OS pick bootstrap ports.
pub fn serve(
    sock: UdpSocket,
    s: &Settings,
    server_ip: Ipv4Addr,
    first_client_port: u16,
) -> io::Result<()> {
    sock.set_read_timeout(Some(Duration::from_millis(10)))?;
    let mut sessions: Vec<Session> = vec![];
    let mut buf = [0u8; 0x380]; // the original's recvfrom limit
    loop {
        match sock.recv_from(&mut buf) {
            Ok((n, from)) => {
                if let Some(sess) = on_datagram(
                    &sock,
                    s,
                    server_ip,
                    first_client_port,
                    &buf[..n],
                    from,
                    &sessions,
                ) {
                    sessions.push(sess);
                }
            }
            // Windows reports an earlier ICMP "port unreachable" as ConnectionReset on UDP.
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                ) => {}
            Err(e) => return Err(e),
        }
        let now = Instant::now();
        for sess in sessions
            .iter_mut()
            .filter(|x| x.sent < TRANSMISSIONS && now >= x.next_at)
        {
            sock.send_to(&sess.packet, sess.peer)?;
            sess.sent += 1;
            let total_len = (sess.packet.len() - 4) as u32;
            sess.next_at = now + resend_wait(sess.sent, total_len, sess.performance);
        }
        // Gone after the 5th send's timer runs out (SendOperation gives up) or 10 s, whichever first.
        sessions.retain(|x| {
            !(x.sent >= TRANSMISSIONS && now >= x.next_at) && now - x.born < CLIENT_TIMEOUT
        });
    }
}

fn on_datagram(
    sock: &UdpSocket,
    s: &Settings,
    server_ip: Ipv4Addr,
    first_client_port: u16,
    datagram: &[u8],
    from: SocketAddr,
    sessions: &[Session],
) -> Option<Session> {
    let Some(h) = unseal(datagram).and_then(|(p, _)| Header::parse(p).map(|h| (p, h))) else {
        crate::log!(
            "cherubim: not an ANGEL packet from {from}, {} bytes: {}",
            datagram.len(),
            datagram.iter().map(|b| format!("{b:02x}")).collect::<String>()
        );
        return None;
    };
    let (packet, h) = h;
    if h.flags() & FLAG_RUDP != 0 {
        crate::log!(
            "cherubim: wrong reliable packet from {from}, cmd={:#x}",
            h.command()
        );
        return None;
    }
    let body = &packet[HEADER_LEN..];
    match h.command() {
        CMD_ECHO => {
            // The original only answers after SIGUSR1 (sent by its start script 10 s after launch).
            let _ = sock.send_to(&echo_packet(body, server_ip, SystemTime::now()), from);
            None
        }
        CMD_LOGIN => {
            if sessions.iter().any(|x| x.logged_in && x.peer == from) {
                return None; // cherubimCheckUsersPeer: already logged in from this address
            }
            let req = LoginRequest::parse(body)?;
            let port_sock = bind_client_port(first_client_port)
                .inspect_err(|e| crate::log!("cherubim: {e}"))
                .ok()?;
            let port = port_sock.local_addr().ok()?.port();
            let reply = login_reply(s, &req, server_ip, port)?;
            crate::log!(
                "cherubim: {} from {from} as {:?} class {} -> port {port}",
                if reply.command == CMD_LOGIN_OK {
                    "login"
                } else {
                    "refused"
                },
                String::from_utf8_lossy(cstr(&req.login_name)),
                req.game_class,
            );
            let now = Instant::now();
            Some(Session {
                peer: from,
                _port: port_sock,
                logged_in: reply.command == CMD_LOGIN_OK,
                packet: reliable_packet(&reply, 0), // CurrentSendNo is reset per session
                performance: req.performance(),
                sent: 0,
                next_at: now,
                born: now,
            })
        }
        cmd => {
            crate::log!("cherubim: illegal command {cmd:#x} from {from}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings::from_config(&Config::parse(
            b"PASS = global-key\n\
              DOMS = 10.0.0.9\n\
              KICS = 7:10.0.0.1:OLD_TOKEN:ON\n\
              KICS = 7:10.0.0.2:TOKEN_TEST:ON\n\
              KICS = 8:10.0.0.3:TOKEN_OFF:OFF\n\
              USER = cabinet:cab-pass:\n\
              USER = kid:a-very-long-password!:9\n\
              USER = nopass:*:\n\
              BNUM = 3\n",
        ))
    }

    fn req(name: &[u8], uniq: &[u8], class: i32) -> LoginRequest {
        let mut r = LoginRequest {
            login_name: [0; 40],
            uniq_name: [0; 60],
            game_class: class,
            speed: 10_000,
        };
        strncpy(&mut r.login_name, name);
        strncpy(&mut r.uniq_name, uniq);
        r
    }

    const IP: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 5);

    #[test]
    fn parses_config() {
        let s = settings();
        assert_eq!(s.global_pass, b"global-key");
        assert_eq!(s.kics.len(), 3);
        assert_eq!(s.kics_for(7).unwrap().token, "TOKEN_TEST"); // last one wins
        assert!(!s.kics_for(8).unwrap().need_gums);
        assert_eq!(s.user(b"kid").unwrap().age, 9);
        assert_eq!(s.user(b"cabinet").unwrap().age, 1000);
        assert!(s.user(b"nopass").unwrap().pass.is_empty());
        assert_eq!(atoi("42abc"), 42);
        assert_eq!(atoi("-7"), -7);
        assert_eq!(atoi("x"), 0);
    }

    #[test]
    fn request_round_trip() {
        let r = req(b"cabinet", b"uniq-1", 7);
        assert_eq!(LoginRequest::parse(&r.to_bytes()), Some(r.clone()));
        assert_eq!(r.performance(), 10_000);
        assert_eq!(LoginRequest::parse(&[0; 0x77]), None);
    }

    #[test]
    fn registered_login_reply() {
        let s = settings();
        let reply = login_reply(&s, &req(b"cabinet", b"uniq-1", 7), IP, 30051).unwrap();
        assert_eq!(reply.command, CMD_LOGIN_OK);
        assert_eq!(reply.from_ip, IP.octets());
        assert_eq!(reply.body.len(), 0x148);
        let go = cript::decode(&reply.body, b"cab-pass", LOGIN_REPLY_LEN).unwrap();
        assert_eq!(cstr(&go[..40]), b"cabinet");
        assert_eq!(&go[0x28..0x2c], &[10, 0, 0, 2]);
        assert_eq!(&go[0x2c..0x30], &30050u32.to_be_bytes());
        assert_eq!(&go[0x30..0x34], &30051u32.to_be_bytes());
        assert_eq!(&go[0x34..0x38], &0x70u32.to_be_bytes());
        assert_eq!(&go[0x38..0x3c], &[0; 4]);
        assert_eq!(&go[0x13c..0x140], &[10, 0, 0, 9]);
        assert_eq!(&go[0x140..0x144], &30030u32.to_be_bytes());
        let token = cript::decode(&go[0x3c..0x3c + 0x70], b"TOKEN_TEST", TOKEN_LEN).unwrap();
        assert_eq!(cstr(&token[..40]), b"TOKEN_TEST");
        assert_eq!(cstr(&token[40..100]), b"uniq-1");
        assert_eq!(
            &token[100..],
            &[0x12, 0x21, 0x9a, 0, 0x24, 0x42, 0x34, 0x01]
        );
    }

    #[test]
    fn global_password_and_minor_quirk() {
        let s = settings();
        // Unregistered and '*' users decrypt with the global password.
        for name in [&b"stranger"[..], b"nopass"] {
            let r = login_reply(&s, &req(name, b"", 7), IP, 1).unwrap();
            assert!(
                cript::decode(&r.body, b"global-key", LOGIN_REPLY_LEN)
                    .unwrap()
                    .starts_with(name)
            );
        }
        // Under 14 with a 16+ byte password: key is the first 16 bytes plus AgeFlg's 0x17.
        let r = login_reply(&s, &req(b"kid", b"", 7), IP, 1).unwrap();
        let go = cript::decode(&r.body, b"a-very-long-pass\x17", LOGIN_REPLY_LEN).unwrap();
        assert!(go.starts_with(b"kid\0"));
        assert_eq!(&go[0x38..0x3c], &0x17u32.to_be_bytes());
    }

    #[test]
    fn non_gums_unregistered_reverses_ip() {
        let r = login_reply(&settings(), &req(b"stranger", b"", 8), IP, 1).unwrap();
        assert_eq!(r.from_ip, [5, 1, 168, 192]);
    }

    #[test]
    fn refuses_numeric_names_and_unknown_classes() {
        let s = settings();
        let r = login_reply(&s, &req(b"abc123", b"", 7), IP, 30052).unwrap();
        assert_eq!(r.command, CMD_LOGIN_NG);
        assert_eq!(r.body, [0, 0, 0x75, 0x64, 0, 0, 0, 0x16]);
        assert_eq!(
            login_reply(&s, &req(b"abc12", b"", 7), IP, 1)
                .unwrap()
                .command,
            CMD_LOGIN_OK
        );
        assert_eq!(login_reply(&s, &req(b"cabinet", b"", 99), IP, 1), None);
        assert_eq!(login_reply(&s, &req(b"cabinet", b"", 0), IP, 1), None);
    }

    #[test]
    fn counts_euc_numerals() {
        assert_eq!(count_numerals(b"a1b2"), 2);
        assert_eq!(count_numerals(&[0xa3, 0xb1, 0xb0, 0xec, b'9']), 3); // １ 一 9
        assert_eq!(count_numerals(&[0xa4, 0xa2, b'1']), 1); // あ is skipped as a pair
        assert_eq!(count_numerals(&[0xa3]), 0); // truncated pair
    }

    #[test]
    fn packet_shapes() {
        let r = Reply {
            command: CMD_LOGIN_OK,
            body: vec![0; 0x148],
            from_ip: IP.octets(),
        };
        let p = reliable_packet(&r, 0);
        assert_eq!(p.len(), 0x158 + 4);
        let h = Header::parse(&p).unwrap();
        assert_eq!(h.flg_and_len, 0xb158);
        assert_eq!(h.command(), CMD_LOGIN_OK);
        assert_eq!(unseal(&p).unwrap().1, 0x10);

        let t = UNIX_EPOCH + Duration::new(0x1122_3344, 5_000_000); // 5000 µs = 0x1388
        let e = echo_packet(&[1, 2, 3, 4, 5, 6, 7, 8, 9], IP, t);
        let h = Header::parse(&e).unwrap();
        assert_eq!((h.flg_and_len, h.command()), (0x3020, CMD_ECHO));
        assert_eq!(
            &e[16..32],
            &[
                1, 2, 3, 4, 5, 6, 7, 8, 0x11, 0x22, 0x33, 0x44, 0, 0, 0x13, 0x88
            ]
        );
    }

    #[test]
    fn resend_schedule() {
        // 0x158-byte login reply, Performance 10000: (344+10000+919)/344 + 892 = 924 ms, +200 per retry.
        let waits: Vec<_> = (1..=5)
            .map(|n| resend_wait(n, 0x158, 10_000).as_millis())
            .collect();
        assert_eq!(waits, [924, 1124, 1324, 1524, 1724]);
        assert_eq!(resend_wait(1, 0x3ff, 0).as_millis(), 893);
    }
}
