//! Limits how often something can be done from one network address. Addresses are only
//! kept in memory.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr, SocketAddr},
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::http::HeaderMap;

pub struct RateLimit {
    max: u32,
    window: Duration,
    /// When an address was first seen in its current window, and how often since
    seen: Mutex<HashMap<IpAddr, (Instant, u32)>>,
}

impl RateLimit {
    pub fn new(max: u32, window: Duration) -> Self {
        Self {
            max,
            window,
            seen: Mutex::default(),
        }
    }

    /// Count one more, and return whether that is still allowed.
    pub fn allow(&self, address: IpAddr) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.retain(|_, (start, _)| start.elapsed() < self.window);
        let (_, count) = seen.entry(network(address)).or_insert((Instant::now(), 0));
        *count = count.saturating_add(1);
        *count <= self.max
    }
}

/// A single IPv6 customer usually has a whole /64 network.
fn network(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(v6) => {
            let [a, b, c, d, ..] = v6.segments();
            Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0).into()
        }
        v4 => v4,
    }
}

/// Where a request came from. Nginx passes the address on, but the header is only
/// believed if the request came through this machine or its containers.
pub fn client_address(peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
    let peer = peer.ip().to_canonical();
    let is_proxy = match peer {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local(),
    };
    let header = headers.get("x-real-ip").filter(|_| is_proxy);
    header
        .and_then(|value| value.to_str().ok()?.parse().ok())
        .unwrap_or(peer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(address: &str) -> IpAddr {
        address.parse().unwrap()
    }

    #[test]
    fn limits_each_network() {
        let limit = RateLimit::new(2, Duration::from_secs(3600));
        for address in ["203.0.113.1", "2001:db8::1"] {
            assert!(limit.allow(ip(address)));
            assert!(limit.allow(ip(address)));
            assert!(!limit.allow(ip(address)));
        }
        assert!(limit.allow(ip("203.0.113.2")));
        assert!(!limit.allow(ip("2001:db8::2")), "same network");
        assert!(limit.allow(ip("2001:db8:0:1::1")));
    }

    #[test]
    fn forgets_after_a_while() {
        let limit = RateLimit::new(1, Duration::from_millis(20));
        assert!(limit.allow(ip("203.0.113.1")));
        std::thread::sleep(Duration::from_millis(40));
        assert!(limit.allow(ip("203.0.113.1")));
    }

    #[test]
    fn only_believes_the_proxy() {
        let headers =
            HeaderMap::from_iter([("x-real-ip".parse().unwrap(), "203.0.113.1".parse().unwrap())]);
        let from = |peer: &str| client_address(peer.parse().unwrap(), &headers);
        assert_eq!(from("127.0.0.1:1"), ip("203.0.113.1"));
        assert_eq!(from("172.18.0.1:1"), ip("203.0.113.1"));
        assert_eq!(from("198.51.100.7:1"), ip("198.51.100.7"));
        let nothing = client_address("127.0.0.1:1".parse().unwrap(), &HeaderMap::new());
        assert_eq!(nothing, ip("127.0.0.1"));
    }
}
