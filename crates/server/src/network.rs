//! Has this server lost its own network? (#1162, D-190) An uptime probe
//! that gets no answer says nothing about the app when the server cannot
//! reach anything: that check is then not recorded, so the time is
//! unmeasured (D-078) instead of down.
//!
//! The answer is trusted only once one of the [`ANCHORS`] was reached since
//! the start: behind a firewall that blocks them, every failure counts, as
//! if this check did not exist.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Public DNS resolvers, asked for a TCP connection that is closed at once:
/// nothing is sent. Several operators, and one IPv6 address for hosts
/// without IPv4.
const ANCHORS: [IpAddr; 4] = [
    IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
    IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
    IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)),
    IpAddr::V6(Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111)),
];

/// Longest wait for one anchor: 3 seconds for all of them.
const WAIT: Duration = Duration::from_millis(750);

/// How long one answer serves the probes that fail together.
const FRESH: Duration = Duration::from_secs(10);

/// Whether any anchor accepts a connection.
fn reach_any() -> bool {
    ANCHORS
        .iter()
        .any(|ip| TcpStream::connect_timeout(&SocketAddr::new(*ip, 443), WAIT).is_ok())
}

#[derive(Default)]
struct Seen {
    /// An anchor was reached since the start.
    once: bool,
    /// The last answer, and when.
    last: Option<(Instant, bool)>,
    /// When the server was last found offline (Unix seconds).
    lost: Option<i64>,
    /// The anchors were tried while the network was known to work.
    tried: bool,
}

/// The server's own network, as last seen.
pub(crate) struct Network {
    reach: fn() -> bool,
    fresh: Duration,
    seen: Mutex<Seen>,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            reach: reach_any,
            fresh: FRESH,
            seen: Mutex::default(),
        }
    }
}

impl Network {
    /// A network whose state is `reach`'s answer, asked every time (tests).
    pub(crate) fn asking(reach: fn() -> bool) -> Self {
        Self {
            reach,
            fresh: Duration::ZERO,
            seen: Mutex::default(),
        }
    }

    /// Whether the server is known to have lost its network. Blocking, for
    /// 3 seconds at most; callers that arrive meanwhile share the answer.
    pub(crate) fn offline(&self) -> bool {
        let Ok(mut seen) = self.seen.lock() else {
            return false;
        };
        let before = seen.last.map(|(_, online)| online);
        let online = match seen.last {
            Some((at, online)) if at.elapsed() < self.fresh => online,
            _ => {
                let online = (self.reach)();
                seen.last = Some((Instant::now(), online));
                online
            }
        };
        if online && before == Some(false) && seen.once {
            tracing::info!("the server's network is back: uptime checks count again");
        } else if !online && before != Some(false) && seen.once {
            tracing::warn!("the server has no network: failed uptime checks are not recorded");
        }
        seen.once |= online;
        let offline = seen.once && !online;
        if offline {
            seen.lost = Some(chrono::Utc::now().timestamp());
        }
        offline
    }

    /// An app just answered, so the network works: try the anchors, once.
    /// If none answers now, a firewall blocks them.
    pub(crate) fn works(&self) {
        let first = self
            .seen
            .lock()
            .is_ok_and(|mut s| !std::mem::replace(&mut s.tried, true));
        if first {
            self.offline();
        }
    }

    /// When the server was last found offline (Unix seconds): no event
    /// could arrive until then.
    pub(crate) fn last_offline(&self) -> Option<i64> {
        self.seen.lock().ok().and_then(|s| s.lost)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::Network;

    /// Offline is claimed only by a server that was online before: one
    /// whose firewall blocks the anchors must still report outages.
    #[test]
    fn offline_needs_a_network_seen_before() {
        static ONLINE: AtomicBool = AtomicBool::new(false);
        let network = Network::asking(|| ONLINE.load(Ordering::SeqCst));
        assert!(!network.offline(), "never online: the failure counts");
        assert!(network.last_offline().is_none());
        ONLINE.store(true, Ordering::SeqCst);
        assert!(!network.offline());
        ONLINE.store(false, Ordering::SeqCst);
        assert!(network.offline());
        ONLINE.store(true, Ordering::SeqCst);
        assert!(!network.offline(), "back");
        assert!(network.last_offline().is_some());
    }
}
