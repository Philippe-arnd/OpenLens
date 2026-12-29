//! The window of recent event uuids the writer drops resent events by.

use std::collections::{HashSet, VecDeque};

use openlens_event::Event;

/// Event uuids remembered to drop resent events (the SDK retries a failed
/// send with the same uuids). Retries come within minutes; compaction
/// removes any duplicate that gets past this window (a restart, say).
pub(crate) const RECENT_UUIDS: usize = 100_000;

/// The last [`RECENT_UUIDS`] event uuids, oldest first, as 128-bit keys
/// (#677): 16 bytes a copy instead of a heap string, about 4 MB when full
/// instead of about 15.
#[derive(Default)]
pub(crate) struct Recent {
    set: HashSet<u128>,
    order: VecDeque<u128>,
}

/// The key of an event uuid. A uuid is its 128 bits, so its spellings
/// (upper case, no hyphens, braces) are one event. Normalisation replaces
/// a uuid that does not parse, but the writer does not rely on it (events
/// also come back from the WAL): any other text is keyed by the first 128
/// bits of its SHA-256, which no client can aim at another event's uuid.
pub(crate) fn uuid_key(uuid: &str) -> u128 {
    match uuid::Uuid::try_parse(uuid) {
        Ok(u) => u.as_u128(),
        Err(_) => text_key(uuid),
    }
}

/// What the writer knows an event by: its [`uuid_key`] mixed with its
/// project, so that an event of one project never passes for a resent event
/// of another. A day exported from a project and imported into a second one
/// keeps its uuids.
pub(crate) fn event_key(ev: &Event) -> u128 {
    uuid_key(&ev.uuid) ^ text_key(&ev.project)
}

/// The first 128 bits of the text's SHA-256.
fn text_key(text: &str) -> u128 {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())
        .first_chunk::<16>()
        .map_or(0, |b| u128::from_be_bytes(*b))
}

impl Recent {
    /// Whether `key` was seen.
    pub(crate) fn contains(&self, key: u128) -> bool {
        self.set.contains(&key)
    }

    /// Remember `key`, forgetting the oldest one beyond [`RECENT_UUIDS`];
    /// false if it was already seen.
    pub(crate) fn insert(&mut self, key: u128) -> bool {
        if self.set.contains(&key) {
            return false;
        }
        if self.order.len() >= RECENT_UUIDS
            && let Some(old) = self.order.pop_front()
        {
            self.set.remove(&old);
        }
        self.set.insert(key);
        self.order.push_back(key);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{RECENT_UUIDS, Recent, uuid_key};

    #[test]
    fn a_repeated_uuid_is_dropped_until_it_is_the_oldest_forgotten() {
        let mut r = Recent::default();
        let first = uuid_key("0192d6a4-8f3e-7c2a-9b1d-3e5f7a9c1b2d");
        let second = uuid_key("0192d6a4-8f3e-7c2a-9b1d-3e5f7a9c1b2e");
        assert!(r.insert(first));
        assert!(!r.insert(first), "a repeated uuid is dropped");
        assert!(r.insert(second));
        // Fill the window: the next new key pushes `first` out, not `second`.
        for n in 0..RECENT_UUIDS - 1 {
            assert!(r.insert(u128::MAX - n as u128));
        }
        assert!(!r.contains(first), "the oldest is forgotten");
        assert!(r.contains(second), "the others are kept");
        assert!(r.insert(first), "a forgotten uuid is stored again");
        assert!(r.set.len() <= RECENT_UUIDS && r.order.len() <= RECENT_UUIDS);
    }

    #[test]
    fn spellings_of_one_uuid_are_one_event() {
        let a = uuid_key("0192d6a4-8f3e-7c2a-9b1d-3e5f7a9c1b2d");
        assert_eq!(a, uuid_key("0192D6A4-8F3E-7C2A-9B1D-3E5F7A9C1B2D"));
        assert_eq!(a, uuid_key("0192d6a48f3e7c2a9b1d3e5f7a9c1b2d"));
        assert_ne!(a, uuid_key("0192d6a4-8f3e-7c2a-9b1d-3e5f7a9c1b2e"));
    }

    /// Hostile input (rule 8): an id that is not a uuid is still dropped
    /// when repeated, and never taken for another id.
    #[test]
    fn an_id_that_is_not_a_uuid_is_keyed_by_its_text() {
        let mut r = Recent::default();
        let long = "x".repeat(1 << 16);
        for id in ["not-a-uuid", "not-a-uuid ", "", long.as_str()] {
            assert!(r.insert(uuid_key(id)), "{id:.12} is new");
            assert!(!r.insert(uuid_key(id)), "{id:.12} repeated is dropped");
        }
    }
}
