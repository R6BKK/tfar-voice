//! Where players reach this computer, when nobody typed it in: our own network card may know, or
//! else a public server that tells everyone the address they came from (STUN, which other voice
//! and video programs use too).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::time::timeout;

/// Who to ask, one after the other.
pub const ASK: [&str; 2] = ["stun.cloudflare.com:3478", "stun.l.google.com:19302"];
const COOKIE: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Found {
    pub public: Option<Ipv4Addr>,
    /// Behind a router: our address in the house.
    pub local: Option<Ipv4Addr>,
}

/// Whether the whole internet can use it.
fn is_public(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    let shared = a == 100 && (64..128).contains(&b);
    !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_documentation() || shared || a == 0 || a >= 224)
}

/// The address of the network card that leads outside. This sends nothing.
async fn own(bind: Ipv4Addr) -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((bind, 0)).await.ok()?;
    socket.connect((Ipv4Addr::new(1, 1, 1, 1), 53)).await.ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

/// The address in an answer to our question.
fn read(answer: &[u8], question: &[u8; 20]) -> Option<Ipv4Addr> {
    let (head, body) = answer.split_at_checked(20)?;
    if head[..2] != [1, 1] || head[4..] != question[4..] {
        return None;
    }
    let mut rest = body.get(..usize::from(u16::from_be_bytes([head[2], head[3]])))?;
    let mut plain = None;
    while let [t0, t1, l0, l1, more @ ..] = rest {
        let length = usize::from(u16::from_be_bytes([*l0, *l1]));
        if let [_, 1, _, _, a, b, c, d] = *more.get(..length)? {
            match (t0, t1) {
                (0, 0x20) => return Some(Ipv4Addr::from_bits(u32::from_be_bytes([a, b, c, d]) ^ u32::from_be_bytes(COOKIE))),
                (0, 1) => plain = Some(Ipv4Addr::new(a, b, c, d)),
                _ => {}
            }
        }
        rest = more.get(length.next_multiple_of(4)..).unwrap_or_default();
    }
    plain
}

async fn ask(bind: Ipv4Addr, server: &str) -> Option<Ipv4Addr> {
    let to = tokio::net::lookup_host(server).await.ok()?.find(SocketAddr::is_ipv4)?;
    let socket = UdpSocket::bind((bind, 0)).await.ok()?;
    socket.connect(to).await.ok()?;
    let mut question = [0; 20];
    question[1] = 1;
    question[4..8].copy_from_slice(&COOKIE);
    question[8..].copy_from_slice(&tfar_voice_link::login::secret().as_bytes()[..12]);
    for _ in 0..3 {
        socket.send(&question).await.ok()?;
        let answer = timeout(Duration::from_secs(1), async {
            let mut buffer = [0; 1024];
            loop {
                let length = socket.recv(&mut buffer).await.ok()?;
                if let Some(ip) = read(&buffer[..length], &question) {
                    return Some(ip);
                }
            }
        });
        if let Ok(Some(ip)) = answer.await {
            return Some(ip);
        }
    }
    None
}

/// Asks `servers` only if our own network card doesn't know.
pub async fn find(bind: Ipv4Addr, servers: &[&str]) -> Found {
    let own = own(bind).await;
    if own.is_some_and(is_public) {
        return Found { public: own, local: None };
    }
    for server in servers {
        if let Ok(Some(ip)) = timeout(Duration::from_secs(8), ask(bind, server)).await
            && is_public(ip)
        {
            return Found { public: Some(ip), local: own };
        }
        tracing::warn!(server, "got no answer about the public address");
    }
    Found { public: None, local: own }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Ipv4Addr = Ipv4Addr::LOCALHOST;

    #[test]
    fn what_is_public() {
        for ip in ["8.8.8.8", "100.63.0.1", "100.128.0.1", "172.32.0.1", "193.0.0.1", "223.255.255.1"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["10.0.0.1", "192.168.1.20", "172.16.0.1", "169.254.1.1", "127.0.0.1", "0.0.0.0", "100.64.0.1", "224.0.0.1", "255.255.255.255"] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    /// An answer with these attributes: type, value.
    fn answer(question: &[u8; 20], attributes: &[(u8, &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        for (kind, value) in attributes {
            body.extend([0, *kind, 0, value.len() as u8]);
            body.extend_from_slice(value);
            body.resize(body.len().next_multiple_of(4), 0);
        }
        let mut a = vec![1, 1, 0, body.len() as u8];
        a.extend_from_slice(&question[4..]);
        a.extend(body);
        a
    }

    #[test]
    fn answers() {
        let mut q = [7; 20];
        q[4..8].copy_from_slice(&COOKIE);
        let hidden = [0, 1, 0, 0, 5 ^ 0x21, 6 ^ 0x12, 7 ^ 0xA4, 8 ^ 0x42];
        let ip = Some(Ipv4Addr::new(5, 6, 7, 8));
        assert_eq!(read(&answer(&q, &[(0x22, b"a name"), (0x20, &hidden)]), &q), ip);
        assert_eq!(read(&answer(&q, &[(1, &[0, 1, 0, 0, 5, 6, 7, 8])]), &q), ip, "old servers");
        assert_eq!(read(&answer(&q, &[(0x20, &[0, 2, 0, 0, 1, 1, 1, 1])]), &q), None, "not IPv4");
        let good = answer(&q, &[(0x20, &hidden)]);
        let mut other = q;
        other[19] = 8;
        assert_eq!(read(&good, &other), None, "to somebody else's question");
        for n in 0..good.len() {
            assert_eq!(read(&good[..n], &q), None, "cut off after {n}");
        }
        let mut lies = good.clone();
        lies[23] = 200;
        assert_eq!(read(&lies, &q), None);
    }

    #[tokio::test]
    async fn asking() {
        let server = UdpSocket::bind((HOME, 0)).await.unwrap();
        let at = server.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let mut q = [0; 20];
            // The first question gets lost, and before the answer comes something else.
            server.recv_from(&mut q).await.unwrap();
            let (_, from) = server.recv_from(&mut q).await.unwrap();
            assert_eq!(q[..4], [0, 1, 0, 0]);
            server.send_to(b"nonsense", from).await.unwrap();
            let hidden = [0, 1, 0, 0, 5 ^ 0x21, 6 ^ 0x12, 7 ^ 0xA4, 8 ^ 0x42];
            server.send_to(&answer(&q, &[(0x20, &hidden)]), from).await.unwrap();
        });
        assert_eq!(ask(HOME, &at).await, Some(Ipv4Addr::new(5, 6, 7, 8)));
        assert_eq!(ask(HOME, "127.0.0.1:not a port").await, None);
    }
}
