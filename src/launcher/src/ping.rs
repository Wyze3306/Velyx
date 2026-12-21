//! Public status of a Bedrock server, read without joining it.
//!
//! Two questions exist and neither needs an account. Servers on the original
//! transport answer a RakNet "unconnected ping" over UDP. Since 1.26.50 servers
//! also describe themselves at `GET /v1/join` on the same TCP port, and from
//! 1.26.60 this can be the only answer. Everything received is untrusted.
use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_millis(2500);
/// Sent and received around RakNet's offline messages.
const MAGIC: [u8; 16] = [
    0x00, 0xff, 0xff, 0x00, 0xfe, 0xfe, 0xfe, 0xfe, 0xfd, 0xfd, 0xfd, 0xfd, 0x12, 0x34, 0x56, 0x78,
];
const BODY_LIMIT: usize = 64 * 1024;
/// Larger counts are decoration, not players.
const PLAYER_LIMIT: u64 = 9_999_999;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Span {
    pub text: String,
    pub color: Option<[u8; 3]>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Info {
    pub motd: Vec<Span>,
    pub version: String,
    /// Connected players and capacity.
    pub players: Option<(u32, u32)>,
    pub latency: Duration,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Online(Info),
    /// Nothing came back. The server can still exist and hide its status.
    Silent,
    /// The name does not lead anywhere, or this computer is offline.
    NotFound,
}

pub fn query(host: &str, port: u16) -> Outcome {
    query_for(host, port, TIMEOUT)
}

fn query_for(host: &str, port: u16, timeout: Duration) -> Outcome {
    let Ok(found) = (host, port).to_socket_addrs() else {
        return Outcome::NotFound;
    };
    // One address per family is enough, IPv4 first like most hosts.
    let found: Vec<_> = found.collect();
    let targets: Vec<SocketAddr> = [IpAddr::is_ipv4 as fn(&IpAddr) -> bool, IpAddr::is_ipv6]
        .iter()
        .filter_map(|family| found.iter().find(|a| family(&a.ip())).copied())
        .collect();
    if targets.is_empty() {
        return Outcome::NotFound;
    }
    let (tx, rx) = mpsc::channel();
    let web = (tx.clone(), targets.clone(), host.to_owned());
    // Both workers end by themselves within their timeouts.
    std::thread::spawn(move || {
        let _ = web.0.send((false, describe(&web.1, &web.2, port, timeout)));
    });
    std::thread::spawn(move || {
        let _ = tx.send((true, raknet(&targets, timeout)));
    });
    let mut fallback = None;
    while let Ok((udp, info)) = match fallback {
        // Prefer the first kind of answer, so a refresh does not alternate.
        Some(_) => rx
            .recv_timeout(Duration::from_millis(300))
            .map_err(|_| mpsc::RecvError),
        None => rx.recv(),
    } {
        match info {
            Some(info) if udp => return Outcome::Online(info),
            Some(info) => fallback = Some(info),
            None => {}
        }
    }
    fallback.map_or(Outcome::Silent, Outcome::Online)
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    // Without entropy the echo still has to match this attempt's clock.
    if getrandom::fill(&mut bytes).is_err() {
        let time = crate::model::now().to_be_bytes();
        for (b, t) in bytes.iter_mut().zip(time.iter().rev()) {
            *b = *t;
        }
    }
    bytes
}

fn raknet(targets: &[SocketAddr], timeout: Duration) -> Option<Info> {
    let mut sent = Vec::new();
    // One retry. A host with both families tries the other one the second time.
    for attempt in 0..2 {
        let target = targets[attempt % targets.len()];
        if let Some(info) = raknet_once(target, timeout, &mut sent) {
            return Some(info);
        }
    }
    None
}

fn raknet_once(
    target: SocketAddr,
    timeout: Duration,
    sent: &mut Vec<(u64, Instant)>,
) -> Option<Info> {
    let any: SocketAddr = if target.is_ipv4() {
        ([0; 4], 0).into()
    } else {
        ([0u16; 8], 0).into()
    };
    let socket = UdpSocket::bind(any).ok()?;
    // Only packets from this exact address and port reach a connected socket.
    socket.connect(target).ok()?;
    // The server repeats this value. An unpredictable one proves that the
    // answer belongs to this question.
    let nonce = u64::from_be_bytes(random()) >> 1;
    let mut packet = vec![0x01];
    packet.extend(nonce.to_be_bytes());
    packet.extend(MAGIC);
    packet.extend(random::<8>());
    let started = Instant::now();
    socket.send(&packet).ok()?;
    sent.push((nonce, started));
    let mut data = [0; 2048];
    loop {
        let left = timeout.checked_sub(started.elapsed())?;
        if left.is_zero() {
            return None;
        }
        socket.set_read_timeout(Some(left)).ok()?;
        match socket.recv(&mut data) {
            Ok(len) => {
                if let Some((echo, text)) = pong(&data[..len])
                    && let Some((_, at)) = sent.iter().find(|(n, _)| *n == echo)
                {
                    return Some(Info {
                        latency: at.elapsed(),
                        ..advertisement(text)
                    });
                }
            }
            // The port is closed. Leave a short pause before the retry.
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset
                ) =>
            {
                std::thread::sleep(Duration::from_millis(150));
                return None;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// The echoed time and the advertisement of an "unconnected pong".
fn pong(data: &[u8]) -> Option<(u64, &[u8])> {
    let (head, rest) = data.split_at_checked(33)?;
    if head[0] != 0x1c || head[17..33] != MAGIC {
        return None;
    }
    let echo = u64::from_be_bytes(head[1..9].try_into().ok()?);
    // The length is only a claim. Never read past what actually arrived.
    let text = match rest.split_at_checked(2) {
        Some((len, text)) => {
            let len = usize::from(u16::from_be_bytes([len[0], len[1]]));
            &text[..len.min(text.len())]
        }
        None => &[],
    };
    Some((echo, text))
}

/// `MCPE;name;protocol;version;players;max;id;world;mode;…`
fn advertisement(bytes: &[u8]) -> Info {
    let text = String::from_utf8_lossy(bytes);
    let mut fields = vec![String::new()];
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => fields.last_mut().unwrap().extend(chars.next()),
            ';' if fields.len() == 9 => break,
            ';' => fields.push(String::new()),
            c => fields.last_mut().unwrap().push(c),
        }
    }
    if !matches!(fields[0].as_str(), "MCPE" | "MCEE") {
        return Info::default();
    }
    let field = |n: usize| fields.get(n).map_or("", |s| s.as_str());
    let count = |n: usize| field(n).trim().parse::<u64>().ok();
    let mut motd = spans(field(1));
    if motd.is_empty() {
        motd = spans(field(7));
    }
    Info {
        motd,
        version: version(field(3)),
        players: players(count(4), count(5)),
        ..Default::default()
    }
}

fn players(now: Option<u64>, max: Option<u64>) -> Option<(u32, u32)> {
    let (now, max) = (now?, max?);
    (now <= PLAYER_LIMIT && max <= PLAYER_LIMIT).then_some((now as u32, max as u32))
}

fn version(raw: &str) -> String {
    let text: String = spans(raw).into_iter().map(|s| s.text).collect();
    text.chars().take(24).collect()
}

/// Characters that would break the line, reverse it or show as empty boxes.
fn visible(c: char) -> bool {
    !(c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{e000}'..='\u{f8ff}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}' | '\u{fff0}'..='\u{ffff}' | '\u{e0000}'..='\u{10ffff}'))
}

/// Text with Minecraft's `§` colours, without its other formatting.
pub fn spans(raw: &str) -> Vec<Span> {
    let mut list: Vec<Span> = Vec::new();
    let mut color = None;
    let mut chars = raw.chars();
    let mut left = 96;
    let mut space = true;
    while let Some(c) = chars.next() {
        if c == '§' {
            let Some(code) = chars.next() else { break };
            match code.to_ascii_lowercase() {
                'r' => color = None,
                code => color = shade(code).or(color),
            }
            continue;
        }
        let c = if c.is_whitespace() { ' ' } else { c };
        // Servers centre their names with spaces. One is enough here.
        if !visible(c) || (c == ' ' && space) {
            continue;
        }
        if left == 0 {
            break;
        }
        left -= 1;
        space = c == ' ';
        match list.last_mut() {
            Some(last) if last.color == color => last.text.push(c),
            _ => list.push(Span {
                text: c.into(),
                color,
            }),
        }
    }
    while let Some(last) = list.last_mut() {
        last.text.truncate(last.text.trim_end().len());
        if !last.text.is_empty() {
            break;
        }
        list.pop();
    }
    list
}

fn shade(code: char) -> Option<[u8; 3]> {
    let hex: u32 = match code {
        '0' => 0x000000,
        '1' => 0x0000aa,
        '2' => 0x00aa00,
        '3' => 0x00aaaa,
        '4' => 0xaa0000,
        '5' => 0xaa00aa,
        '6' => 0xffaa00,
        '7' => 0xc6c6c6,
        '8' => 0x555555,
        '9' => 0x5555ff,
        'a' => 0x55ff55,
        'b' => 0x55ffff,
        'c' => 0xff5555,
        'd' => 0xff55ff,
        'e' => 0xffff55,
        'f' => 0xffffff,
        'g' => 0xddd605,
        'h' => 0xe3d4d1,
        'i' => 0xcecaca,
        'j' => 0x443a3b,
        'm' => 0x971607,
        'n' => 0xb4684d,
        'p' => 0xdeb12d,
        'q' => 0x47a036,
        's' => 0x2cbaa8,
        't' => 0x21497b,
        'u' => 0x9a5cc6,
        'v' => 0xeb7114,
        _ => return None,
    };
    let [_, r, g, b] = hex.to_be_bytes();
    Some([r, g, b])
}

fn describe(targets: &[SocketAddr], host: &str, port: u16, timeout: Duration) -> Option<Info> {
    for target in targets {
        let started = Instant::now();
        let Ok(stream) = TcpStream::connect_timeout(target, timeout) else {
            continue;
        };
        // Opening a connection takes one round trip.
        let latency = started.elapsed();
        if let Some(info) = plain(stream, host, port, timeout) {
            return Some(Info { latency, ..info });
        }
        #[cfg(windows)]
        if let Some(info) = tls::get(host, port, timeout).and_then(|b| description(&b)) {
            return Some(Info { latency, ..info });
        }
        return None;
    }
    None
}

fn authority(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

fn plain(mut stream: TcpStream, host: &str, port: u16, timeout: Duration) -> Option<Info> {
    stream.set_write_timeout(Some(timeout)).ok()?;
    // HTTP/1.0 keeps the answer in one piece and closes the connection.
    let request = format!(
        "GET /v1/join HTTP/1.0\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
        authority(host, port)
    );
    stream.write_all(request.as_bytes()).ok()?;
    let until = Instant::now() + timeout;
    let mut answer = Vec::new();
    let mut block = [0; 4096];
    loop {
        // One deadline for the whole answer, whatever the pace of its bytes.
        let left = until.checked_duration_since(Instant::now())?;
        if left.is_zero() || answer.len() > BODY_LIMIT {
            return None;
        }
        stream.set_read_timeout(Some(left)).ok()?;
        match stream.read(&mut block) {
            Ok(0) => break,
            Ok(n) => answer.extend_from_slice(&block[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
        if complete(&answer) {
            break;
        }
    }
    let (head, body) = split(&answer)?;
    let head = head.to_ascii_lowercase();
    let status = head.split_ascii_whitespace().nth(1)?;
    if !head.starts_with("http/1.") || status.len() != 3 || !status.starts_with('2') {
        return None;
    }
    // A server that hides its details still answers, with an empty document.
    if body.is_empty() {
        return header(&head, "content-type")?
            .contains("json")
            .then(Info::default);
    }
    description(body)
}

fn split(answer: &[u8]) -> Option<(&str, &[u8])> {
    let at = answer.windows(4).position(|w| w == b"\r\n\r\n")?;
    Some((std::str::from_utf8(&answer[..at]).ok()?, &answer[at + 4..]))
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
}

fn complete(answer: &[u8]) -> bool {
    split(answer).is_some_and(|(head, body)| {
        header(head, "content-length")
            .and_then(|n| n.parse::<usize>().ok())
            .is_some_and(|n| body.len() >= n)
    })
}

/// `{"name":…,"version":…,"players":…,"maxPlayers":…}`
fn description(body: &[u8]) -> Option<Info> {
    let doc: Value = serde_json::from_slice(body.get(..BODY_LIMIT).unwrap_or(body)).ok()?;
    // Any website can return JSON. Only these documents describe a game.
    if !doc["protocol"].is_number() && !doc["maxPlayers"].is_number() {
        return None;
    }
    let text = |key: &str| doc[key].as_str().unwrap_or_default();
    let mut motd = spans(text("name"));
    if motd.is_empty() {
        motd = spans(text("level"));
    }
    Some(Info {
        motd,
        version: version(text("version")),
        players: players(doc["players"].as_u64(), doc["maxPlayers"].as_u64()),
        ..Default::default()
    })
}

/// Servers behind a certificate. Windows checks it, nothing is bypassed.
#[cfg(windows)]
mod tls {
    use super::BODY_LIMIT;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::time::{Duration, Instant};
    use windows_sys::{Win32::Networking::WinHttp::*, w};

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
    impl Handle {
        fn new(raw: *mut c_void) -> Option<Self> {
            (!raw.is_null()).then_some(Self(raw))
        }
    }

    pub fn get(host: &str, port: u16, timeout: Duration) -> Option<Vec<u8>> {
        fetch(host, port, timeout, WINHTTP_FLAG_SECURE)
    }

    // Every string outlives the calls that borrow it, and each handle is
    // closed after the handles opened from it.
    pub fn fetch(host: &str, port: u16, timeout: Duration, flags: u32) -> Option<Vec<u8>> {
        let until = Instant::now() + timeout;
        let ms = timeout.as_millis() as i32;
        let name: Vec<u16> = host.encode_utf16().chain([0]).collect();
        unsafe {
            let session = Handle::new(WinHttpOpen(
                w!("Velyx"),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                null(),
                null(),
                0,
            ))?;
            WinHttpSetTimeouts(session.0, ms, ms, ms, ms);
            let server = Handle::new(WinHttpConnect(session.0, name.as_ptr(), port, 0))?;
            let request = Handle::new(WinHttpOpenRequest(
                server.0,
                w!("GET"),
                w!("/v1/join"),
                null(),
                null(),
                null(),
                flags,
            ))?;
            // The address the player typed is the only one contacted.
            let disabled = WINHTTP_DISABLE_REDIRECTS
                | WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_AUTHENTICATION;
            if WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&raw const disabled).cast(),
                4,
            ) == 0
                || WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
                || WinHttpReceiveResponse(request.0, null_mut()) == 0
            {
                return None;
            }
            let (mut status, mut size) = (0u32, 4u32);
            if WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &mut size,
                null_mut(),
            ) == 0
                || !(200..300).contains(&status)
            {
                return None;
            }
            let mut body = Vec::new();
            let mut block = [0u8; 4096];
            loop {
                let mut read = 0;
                if Instant::now() >= until
                    || body.len() > BODY_LIMIT
                    || WinHttpReadData(
                        request.0,
                        block.as_mut_ptr().cast(),
                        block.len() as u32,
                        &mut read,
                    ) == 0
                {
                    return None;
                }
                if read == 0 {
                    return Some(body);
                }
                body.extend_from_slice(&block[..read as usize]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
    use std::thread::JoinHandle;

    const FAST: Duration = Duration::from_millis(400);
    const NOTICE: &str =
        "MCPE;§l§aNova§r §ePvP;800;1.26.51;4213;10000;1234;§7Lobby 1;Survival;1;19132;19133;";

    fn answer(ping: &[u8], text: &[u8]) -> Vec<u8> {
        let mut out = vec![0x1c];
        out.extend(&ping[1..9]);
        out.extend(7u64.to_be_bytes());
        out.extend(MAGIC);
        out.extend((text.len() as u16).to_be_bytes());
        out.extend(text);
        out
    }

    /// Answer each ping with the packets built from it.
    fn server(
        ip: IpAddr,
        pings: usize,
        reply: impl Fn(usize, &[u8]) -> Vec<Vec<u8>> + Send + 'static,
    ) -> (u16, JoinHandle<usize>) {
        let socket = UdpSocket::bind((ip, 0)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let port = socket.local_addr().unwrap().port();
        let worker = std::thread::spawn(move || {
            let mut data = [0; 64];
            for n in 0..pings {
                let Ok((len, from)) = socket.recv_from(&mut data) else {
                    return n;
                };
                assert_eq!(len, 33);
                assert_eq!(data[0], 1);
                assert_eq!(data[9..25], MAGIC);
                for packet in reply(n, &data[..len]) {
                    socket.send_to(&packet, from).unwrap();
                }
            }
            pings
        });
        (port, worker)
    }

    fn online(outcome: Outcome) -> Info {
        match outcome {
            Outcome::Online(info) => info,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_local_server_reports_its_name_players_version_and_latency() {
        let (port, worker) = server(Ipv4Addr::LOCALHOST.into(), 1, |_, ping| {
            std::thread::sleep(Duration::from_millis(30));
            vec![answer(ping, NOTICE.as_bytes())]
        });
        let info = online(query_for("127.0.0.1", port, FAST));
        assert_eq!(worker.join().unwrap(), 1);
        assert_eq!(info.players, Some((4213, 10000)));
        assert_eq!(info.version, "1.26.51");
        assert!(info.latency >= Duration::from_millis(30) && info.latency < FAST);
        assert_eq!(
            info.motd,
            [
                Span {
                    text: "Nova".into(),
                    color: Some([0x55, 0xff, 0x55])
                },
                Span {
                    text: " ".into(),
                    color: None
                },
                Span {
                    text: "PvP".into(),
                    color: Some([0xff, 0xff, 0x55])
                },
            ]
        );
    }

    #[test]
    fn a_lost_packet_is_asked_again_and_ipv6_works() {
        let reply = |n: usize, ping: &[u8]| {
            if n == 0 {
                vec![]
            } else {
                vec![answer(ping, NOTICE.as_bytes())]
            }
        };
        let (port, worker) = server(Ipv4Addr::LOCALHOST.into(), 2, reply);
        assert!(online(query_for("127.0.0.1", port, FAST)).players.is_some());
        assert_eq!(worker.join().unwrap(), 2);
        // Containers can lack an IPv6 loopback.
        if UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).is_ok() {
            let (port, worker) = server(Ipv6Addr::LOCALHOST.into(), 1, |_, ping| {
                vec![answer(ping, NOTICE.as_bytes())]
            });
            assert!(online(query_for("::1", port, FAST)).players.is_some());
            worker.join().unwrap();
        }
    }

    #[test]
    fn forged_and_malformed_answers_are_ignored() {
        let (port, worker) = server(Ipv4Addr::LOCALHOST.into(), 2, |_, ping| {
            let good = answer(ping, NOTICE.as_bytes());
            let mut late = good.clone();
            late[8] ^= 1;
            let mut magic = good.clone();
            magic[20] = 1;
            let mut kind = good.clone();
            kind[0] = 0x1d;
            vec![vec![], vec![0x1c], good[..32].to_vec(), late, magic, kind]
        });
        assert_eq!(query_for("127.0.0.1", port, FAST), Outcome::Silent);
        worker.join().unwrap();
    }

    #[test]
    fn unknown_names_and_closed_ports_are_told_apart() {
        assert_eq!(
            query_for("does-not-exist.invalid", 19132, FAST),
            Outcome::NotFound
        );
        let port = UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        assert_eq!(query_for("127.0.0.1", port, FAST), Outcome::Silent);
    }

    #[test]
    fn hostile_advertisements_never_reach_the_page() {
        let ping = [0u8; 33];
        // A length that claims more bytes than the packet holds.
        let mut packet = answer(&ping, NOTICE.as_bytes());
        packet[33..35].copy_from_slice(&u16::MAX.to_be_bytes());
        let (_, text) = pong(&packet).unwrap();
        assert_eq!(advertisement(text).players, Some((4213, 10000)));
        // Without any text the server is still there.
        assert_eq!(pong(&packet[..33]).unwrap().1, b"");
        assert_eq!(pong(&packet[..34]).unwrap().1, b"");
        assert!(pong(&packet[..32]).is_none() && pong(&[]).is_none());
        assert_eq!(advertisement(b""), Info::default());

        for (raw, players) in [
            ("MCPE;a;1;1;-3;10", None),
            ("MCPE;a;1;1;99999999999999999999;10", None),
            ("MCPE;a;1;1;12000000;12000000", None),
            ("MCPE;a;1;1;3", None),
            ("MCPE;a;1;1;30;20;", Some((30, 20))),
            ("MCEE;a;1;1; 3 ;20;", Some((3, 20))),
        ] {
            assert_eq!(advertisement(raw.as_bytes()).players, players, "{raw}");
        }
        assert_eq!(advertisement(b"HTTP;a;1;1;3;4"), Info::default());

        let bad = b"MCPE;\xff\xfeA\0B\x1b[31m\nC\xe2\x80\xaeD\\;E\xee\x80\x80;1;1.26\r;1;2;3;";
        let info = advertisement(bad);
        let name: String = info.motd.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(name, "AB[31m CD;E");
        assert_eq!(info.version, "1.26");
        let long = format!("MCPE;{};1;{};1;2;", "é".repeat(4000), "9".repeat(4000));
        let info = advertisement(long.as_bytes());
        assert_eq!(info.motd[0].text.chars().count(), 96);
        assert_eq!(info.version.len(), 24);
    }

    #[test]
    fn format_codes_colour_the_text_or_disappear() {
        let text = |raw: &str| {
            spans(raw)
                .iter()
                .map(|s| s.text.as_str())
                .collect::<String>()
        };
        assert_eq!(text("§k§lA§o §zB§"), "A B");
        assert_eq!(text("   §b  Hello \t  world §r  "), "Hello world");
        assert_eq!(text("§a§b§r   "), "");
        assert_eq!(spans("§Cred")[0].color, Some([0xff, 0x55, 0x55]));
        assert_eq!(spans("§cred§r plain")[1].color, None);
    }

    fn web(answers: Vec<Vec<u8>>) -> (u16, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let worker = std::thread::spawn(move || {
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut head = Vec::new();
                let mut byte = [0];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8(head).unwrap();
                assert!(head.starts_with("GET /v1/join HTTP/1."), "{head}");
                assert!(
                    head.to_lowercase()
                        .contains(&format!("host: 127.0.0.1:{port}"))
                );
                let _ = stream.write_all(&answer);
            }
        });
        (port, worker)
    }

    fn document(status: &str, kind: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    #[test]
    fn servers_without_the_udp_answer_describe_themselves_over_http() {
        let body = r#"{"name":"Dedicated Server","protocol":2225,"version":"1.26.60","level":"Bedrock level","players":2,"maxPlayers":10,"gameType":0}"#;
        let json = "application/json";
        let (port, worker) = web(vec![document("200 OK", json, body)]);
        let info = online(query_for("127.0.0.1", port, FAST));
        worker.join().unwrap();
        assert_eq!(info.players, Some((2, 10)));
        assert_eq!(info.version, "1.26.60");
        assert_eq!(info.motd[0].text, "Dedicated Server");

        // Details can be hidden, but only by a server that speaks this protocol.
        let (port, worker) = web(vec![document("200 OK", json, "")]);
        assert_eq!(
            online(query_for("127.0.0.1", port, FAST)).motd,
            Vec::<Span>::new()
        );
        worker.join().unwrap();
        #[cfg(not(windows))]
        for answer in [
            document("200 OK", "text/html", "<h1>A website</h1>"),
            document("200 OK", "text/html", ""),
            document("200 OK", json, r#"{"name":"Other API"}"#),
            document("404 Not Found", json, body),
            document("301 Moved", json, body),
            b"SSH-2.0-OpenSSH\r\n\r\n".to_vec(),
            vec![b'a'; 2 * BODY_LIMIT],
            b"\x15\x03\x01\x00\x02\x02\x28".to_vec(),
        ] {
            let (port, worker) = web(vec![answer]);
            assert_eq!(query_for("127.0.0.1", port, FAST), Outcome::Silent);
            worker.join().unwrap();
        }
    }

    #[test]
    fn absurd_descriptions_are_reduced_to_what_can_be_shown() {
        assert!(description(b"[]").is_none() && description(b"\xff").is_none());
        let doc = br#"{"name":7,"level":"\u00a7bWorld\u0000","protocol":1,"players":-1,"maxPlayers":1e30,"version":[]}"#;
        let info = description(doc).unwrap();
        assert_eq!(info.motd[0].text, "World");
        assert_eq!((info.players, info.version.as_str()), (None, ""));
    }

    /// The same request path as HTTPS, without needing a certificate.
    #[cfg(windows)]
    #[test]
    fn windows_http_reads_a_local_description() {
        let body = r#"{"name":"A","protocol":1,"version":"1.26.60","players":2,"maxPlayers":10}"#;
        let (port, worker) = web(vec![document("200 OK", "application/json", body)]);
        let answer = tls::fetch("127.0.0.1", port, Duration::from_secs(5), 0).unwrap();
        worker.join().unwrap();
        assert_eq!(answer, body.as_bytes());
        let (port, worker) = web(vec![document("404 Not Found", "text/plain", "")]);
        assert!(tls::fetch("127.0.0.1", port, Duration::from_secs(5), 0).is_none());
        worker.join().unwrap();
    }
}
