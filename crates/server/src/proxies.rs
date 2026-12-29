//! Which peers may name the client in `X-Forwarded-For` / `X-Real-IP` and
//! the public URL in `X-Forwarded-Host` / `-Proto` (SEC-A, D-125).
//!
//! Loopback is always a proxy. Beyond it, `OPENLENS_TRUSTED_PROXIES`
//! (addresses or CIDR ranges, comma-separated) lists the others; when it
//! is unset or empty, the networks this host is directly attached to stand in: a
//! reverse proxy on the same Docker or Compose network (Coolify's Traefik,
//! a sidecar) is trusted, any other private address is not.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::OnceLock;

/// An address range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Net {
    addr: IpAddr,
    prefix: u8,
}

impl Net {
    /// `a.b.c.d`, `a.b.c.d/n`, `x::y` or `x::y/n`.
    pub(crate) fn parse(s: &str) -> Option<Self> {
        let (a, p) = s
            .trim()
            .split_once('/')
            .map_or((s.trim(), None), |(a, p)| (a, Some(p)));
        let addr: IpAddr = a.parse().ok()?;
        let addr = addr.to_canonical();
        let max = if addr.is_ipv4() { 32 } else { 128 };
        let prefix = match p {
            Some(p) => p.parse::<u8>().ok().filter(|p| *p <= max)?,
            None => max,
        };
        Some(Self { addr, prefix })
    }

    /// Whether `ip` is in this range.
    pub(crate) fn contains(&self, ip: IpAddr) -> bool {
        match (self.addr, ip.to_canonical()) {
            (IpAddr::V4(n), IpAddr::V4(i)) => {
                let mask = u32::MAX
                    .checked_shl(32 - u32::from(self.prefix))
                    .unwrap_or(0);
                u32::from(n) & mask == u32::from(i) & mask
            }
            (IpAddr::V6(n), IpAddr::V6(i)) => {
                let mask = u128::MAX
                    .checked_shl(128 - u32::from(self.prefix))
                    .unwrap_or(0);
                u128::from(n) & mask == u128::from(i) & mask
            }
            _ => false,
        }
    }
}

/// `OPENLENS_TRUSTED_PROXIES`, parsed; entries that do not parse are
/// named in the log and left out.
fn listed(v: &str) -> Vec<Net> {
    v.split(',')
        .filter(|s| !s.trim().is_empty())
        .filter_map(|s| {
            let n = Net::parse(s);
            if n.is_none() {
                tracing::warn!(
                    entry = s.trim(),
                    "OPENLENS_TRUSTED_PROXIES: not an address or CIDR range, ignored"
                );
            }
            n
        })
        .collect()
}

/// The IPv4 networks of `/proc/net/route` this host reaches directly
/// (gateway 0), the default route left out.
fn routes_v4(table: &str) -> Vec<Net> {
    // Each field is a native-endian u32 whose bytes are the address in
    // network order.
    let hex = |s: &str| u32::from_str_radix(s, 16).ok();
    table
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let (dest, gw, mask) = (hex(f.get(1)?)?, hex(f.get(2)?)?, hex(f.get(7)?)?);
            (gw == 0 && mask != 0).then(|| Net {
                addr: IpAddr::V4(Ipv4Addr::from(dest.to_ne_bytes())),
                prefix: u8::try_from(mask.count_ones()).unwrap_or(32),
            })
        })
        .collect()
}

/// The IPv6 networks of `/proc/net/ipv6_route` this host reaches directly
/// (next hop `::`), the default route, loopback, link-local and multicast
/// left out.
fn routes_v6(table: &str) -> Vec<Net> {
    table
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let dest = Ipv6Addr::from(u128::from_str_radix(f.first()?, 16).ok()?);
            let prefix = u8::from_str_radix(f.get(1)?, 16).ok()?;
            let next_hop = u128::from_str_radix(f.get(4)?, 16).ok()?;
            let local = dest.is_loopback() || dest.is_unicast_link_local() || dest.is_multicast();
            (next_hop == 0 && prefix > 0 && prefix < 128 && !local).then_some(Net {
                addr: IpAddr::V6(dest),
                prefix,
            })
        })
        .collect()
}

/// The networks this host is attached to (Linux; none elsewhere).
fn attached() -> Vec<Net> {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let mut nets = routes_v4(&read("/proc/net/route"));
    nets.extend(routes_v6(&read("/proc/net/ipv6_route")));
    nets
}

/// The trusted ranges, decided once at start and logged.
fn trusted_nets() -> &'static [Net] {
    static NETS: OnceLock<Vec<Net>> = OnceLock::new();
    NETS.get_or_init(|| {
        let (nets, from) = match crate::env_var("OPENLENS_TRUSTED_PROXIES") {
            Some(v) => (listed(&v), "OPENLENS_TRUSTED_PROXIES"),
            None => (attached(), "the networks this host is attached to"),
        };
        let shown: Vec<String> = nets
            .iter()
            .map(|n| format!("{}/{}", n.addr, n.prefix))
            .collect();
        tracing::info!(from, nets = %shown.join(", "), "trusted proxies, besides loopback");
        nets
    })
}

/// Whether `ip` is a reverse proxy whose forwarded headers we read.
pub(crate) fn trusted(ip: IpAddr) -> bool {
    trusted_in(ip, trusted_nets())
}

/// [`trusted`] against `nets`.
pub(crate) fn trusted_in(ip: IpAddr, nets: &[Net]) -> bool {
    let ip = ip.to_canonical();
    ip.is_loopback() || nets.iter().any(|n| n.contains(ip))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn ranges_parse_and_match() {
        let n = Net::parse("10.0.1.0/24").unwrap();
        assert!(n.contains(ip("10.0.1.7")) && !n.contains(ip("10.0.2.7")));
        assert!(
            n.contains(ip("::ffff:10.0.1.9")),
            "an IPv4-mapped peer is IPv4"
        );
        assert!(Net::parse("192.0.2.5").unwrap().contains(ip("192.0.2.5")));
        assert!(Net::parse("fd00::/8").unwrap().contains(ip("fd12::1")));
        assert!(Net::parse("0.0.0.0/0").unwrap().contains(ip("203.0.113.1")));
        for bad in ["", "10.0.0.0/33", "nope", "10.0.0/8"] {
            assert_eq!(Net::parse(bad), None, "{bad}");
        }
        assert_eq!(listed(" 10.0.0.0/8 , nope,::1").len(), 2);
    }

    /// SEC-A: loopback and the listed or attached networks only, never
    /// any private address.
    #[test]
    fn only_loopback_and_the_given_networks_are_proxies() {
        let nets = [Net::parse("10.0.1.0/24").unwrap()];
        assert!(trusted_in(ip("127.0.0.1"), &[]));
        assert!(trusted_in(ip("::ffff:127.0.0.1"), &[]));
        assert!(trusted_in(ip("::1"), &[]));
        assert!(trusted_in(ip("10.0.1.5"), &nets));
        for other in [
            "10.0.2.5",
            "192.168.1.20",
            "172.17.0.3",
            "169.254.1.1",
            "fd00::5",
            "203.0.113.9",
        ] {
            assert!(!trusted_in(ip(other), &nets), "{other}");
        }
    }

    #[test]
    fn attached_networks_are_read_from_the_route_tables() {
        // eth0 on 10.0.1.0/24 behind the default route via 10.0.1.1.
        let v4 = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
                  eth0\t00000000\t0101000A\t0003\t0\t0\t0\t00000000\t0\t0\t0\n\
                  eth0\t0001000A\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\n";
        assert_eq!(routes_v4(v4), vec![Net::parse("10.0.1.0/24").unwrap()]);
        let v6 = "fd000000000000000000000000000000 40 00000000000000000000000000000000 00 00000000000000000000000000000000 00000100 00000000 00000000 00000001 eth0\n\
                  00000000000000000000000000000000 00 00000000000000000000000000000000 00 fd000000000000000000000000000001 00000400 00000000 00000000 00000003 eth0\n\
                  fe800000000000000000000000000000 40 00000000000000000000000000000000 00 00000000000000000000000000000000 00000100 00000000 00000000 00000001 eth0\n";
        assert_eq!(routes_v6(v6), vec![Net::parse("fd00::/64").unwrap()]);
    }
}
