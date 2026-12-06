use angel_proto::config::Config;
use cherubim::{FIRST_CLIENT_PORT, PORT, Settings, serve};
use std::net::{Ipv4Addr, UdpSocket};
use std::process::ExitCode;

const USAGE: &str = "usage: cherubim --ip <server IPv4> [--config .angel_cherubim] [--port 30010] [--client-port 30051]";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (mut ip, mut config, mut port, mut client_port) =
        (None, ".angel_cherubim".to_string(), PORT, FIRST_CLIENT_PORT);
    while let Some(a) = args.next() {
        let mut val = || args.next().ok_or_else(|| format!("{a} needs a value"));
        let r: Result<(), String> = match a.as_str() {
            "--ip" => val().and_then(|v| {
                v.parse::<Ipv4Addr>()
                    .map(|v| ip = Some(v))
                    .map_err(|e| e.to_string())
            }),
            "--config" => val().map(|v| config = v),
            "--port" => val().and_then(|v| v.parse().map(|v| port = v).map_err(|e| e.to_string())),
            "--client-port" => val().and_then(|v| {
                v.parse()
                    .map(|v| client_port = v)
                    .map_err(|e| e.to_string())
            }),
            _ => Err(format!("unknown argument {a}")),
        };
        if let Err(e) = r {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    let Some(ip) = ip else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let text = match std::fs::read(&config) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("cherubim: cannot read {config}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let settings = Settings::from_config(&Config::parse(&text));
    eprintln!(
        "cherubim: {} KICS, {} users, listening on UDP {port}, server IP {ip}",
        settings.kics.len(),
        settings.users.len()
    );
    // The cabinet looks Cherubim up by name; answer it on the DNS port.
    match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 53)) {
        Ok(s) => {
            eprintln!("cherubim: answering DNS on UDP 53 with {ip}");
            std::thread::spawn(move || cherubim::dns::serve(s, ip));
        }
        Err(e) => eprintln!(
            "cherubim: no DNS on UDP 53 ({e}); the cabinet cannot find this server by name"
        ),
    }
    match std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, 80)) {
        Ok(l) => {
            eprintln!("cherubim: answering ALL.Net PowerOn on TCP 80");
            std::thread::spawn(move || cherubim::http::serve(l, ip));
        }
        Err(e) => eprintln!("cherubim: no PowerOn answer on TCP 80 ({e})"),
    }
    let result = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))
        .and_then(|s| serve(s, &settings, ip, client_port));
    if let Err(e) = result {
        eprintln!("cherubim: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
