//! Network awareness: what a device knows of peers it has not dialled itself.
//!
//! With A–B and B–C paired, A used to know C only if A and C synced directly. Now every handshake also carries *hearsay*: for each
//! peer the sender knows about (first-hand or itself heard), when it was last observed, what it held then, what media it held and
//! when it was running. The listener keeps the best of it per endpoint (`peer_heard:`), so A learns about C through B, and about D
//! through B's news of C's news of D — the observed time travels with the news, so a retelling never looks fresher than it is.
//!
//! Merging is safe without clocks agreeing or any trust beyond the journal secret, because logs only grow: a peer that held a set of
//! heads once holds at least that now, so heads merge by per-device maximum whatever the order news arrives in. Media can shrink
//! (eviction), so the newest observation's tally wins. This is local, derived bookkeeping in `meta` — none of it is an event, and
//! it never changes what is synced.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::alive::Slots;
use crate::journal::{Journal, MediaHeld};
use crate::store::Heads;

/// One peer, as the sender last saw it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rumor {
    pub endpoint_id: String,
    /// When the *sender* (or whoever it heard from) last observed the peer, unix ms. Kept as it travels.
    pub observed_ms: i64,
    /// What the peer held then (per-device heads). Empty when only its presence was observed.
    #[serde(default)]
    pub heads: Heads,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<MediaHeld>,
    /// Slots the peer was seen running in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alive: Option<Slots>,
}

impl Rumor {
    pub fn new(endpoint_id: &str, observed_ms: i64, heads: Heads) -> Self {
        Rumor { endpoint_id: endpoint_id.into(), observed_ms, heads, media: None, alive: None }
    }
}

/// The best second-hand view this device holds of a peer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Heard {
    /// When the peer was last observed by anyone we heard from, unix ms.
    pub observed_ms: i64,
    /// Who told us that (an endpoint id) — the peer we heard the freshest news from.
    pub via: String,
    #[serde(default)]
    pub heads: Heads,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<MediaHeld>,
}

/// Per-device maximum: the union of what either view says was held.
pub fn merge_heads(a: &Heads, b: &Heads) -> Heads {
    let mut out = a.clone();
    for (device, n) in b {
        let slot = out.entry(device.clone()).or_insert(0);
        *slot = (*slot).max(*n);
    }
    out
}

/// Most rumours taken from one handshake.
const MAX_RUMORS: usize = 256;
const PREFIX: &str = "peer_heard:";

impl Journal {
    /// What this device knows of `endpoint` only by hearsay, if anything.
    pub fn heard(&self, endpoint: &str) -> Result<Option<Heard>> {
        Ok(self.store.meta_get(&format!("{PREFIX}{endpoint}"))?.and_then(|b| serde_json::from_slice(&b).ok()))
    }

    fn save_heard(&self, endpoint: &str, h: &Heard) -> Result<()> {
        self.store.meta_set(&format!("{PREFIX}{endpoint}"), &serde_json::to_vec(h)?)
    }

    /// Take in what `from` told us at a handshake. `me` is this device's own endpoint id. News about ourselves or about the teller is
    /// skipped (the handshake itself is first-hand for the teller).
    pub fn hear(&self, from: &str, me: &str, rumors: &[Rumor], now_ms: i64) -> Result<()> {
        // a bound, so a misbehaving peer cannot grow the table without limit
        for r in rumors.iter().take(MAX_RUMORS) {
            if r.endpoint_id == me || r.endpoint_id == from || r.endpoint_id.is_empty() {
                continue;
            }
            // a peer cannot have been seen in the future; a wrong clock must not pin the "last seen" forever
            let observed = r.observed_ms.min(now_ms);
            let merged = match self.heard(&r.endpoint_id)? {
                None => Heard { observed_ms: observed, via: from.into(), heads: r.heads.clone(), media: r.media.clone() },
                Some(old) if observed > old.observed_ms => Heard {
                    observed_ms: observed,
                    via: from.into(),
                    heads: merge_heads(&old.heads, &r.heads),
                    media: r.media.clone().or(old.media),
                },
                Some(old) => Heard { heads: merge_heads(&old.heads, &r.heads), ..old },
            };
            self.save_heard(&r.endpoint_id, &merged)?;
            if let Some(alive) = &r.alive {
                self.record_peer_alive(&r.endpoint_id, alive, now_ms)?;
            }
        }
        Ok(())
    }

    /// What to tell `recipient`: every other peer we know of, with our freshest view (first-hand contact or hearsay, whichever is newer).
    pub fn hearsay_for(&self, recipient: &str, me: &str) -> Result<Vec<Rumor>> {
        let mut endpoints = std::collections::BTreeSet::new();
        for (key, _) in self.store.meta_scan("peer_last_ok:")? {
            endpoints.insert(key.trim_start_matches("peer_last_ok:").to_string());
        }
        for (key, _) in self.store.meta_scan(PREFIX)? {
            endpoints.insert(key.trim_start_matches(PREFIX).to_string());
        }
        let mut out = Vec::new();
        for endpoint in endpoints {
            if endpoint == recipient || endpoint == me {
                continue;
            }
            let direct_ms = self
                .store
                .meta_get(&format!("peer_last_ok:{endpoint}"))?
                .and_then(|b| b.as_slice().try_into().ok().map(i64::from_le_bytes))
                .unwrap_or(0);
            let direct = self.direct_holdings(&endpoint)?;
            let heard = self.heard(&endpoint)?;
            let observed_ms = direct_ms.max(heard.as_ref().map_or(0, |h| h.observed_ms));
            if observed_ms == 0 {
                continue;
            }
            let heads = match (&direct.heads, &heard) {
                (Some(d), Some(h)) => merge_heads(d, &h.heads),
                (Some(d), None) => d.clone(),
                (None, Some(h)) => h.heads.clone(),
                (None, None) => Heads::new(),
            };
            let media = if direct_ms >= heard.as_ref().map_or(0, |h| h.observed_ms) { direct.media.clone().or(heard.and_then(|h| h.media)) } else { heard.and_then(|h| h.media).or(direct.media.clone()) };
            let alive = Some(self.peer_alive(&endpoint)?).filter(|s| !s.runs.is_empty());
            out.push(Rumor { endpoint_id: endpoint, observed_ms, heads, media, alive });
        }
        Ok(out)
    }
}
