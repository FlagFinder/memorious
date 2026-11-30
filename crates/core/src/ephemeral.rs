//! Ephemeral shared state: small values that peers keep in step, and that are **not** part of the event log.
//!
//! The log is append-only history. Some things are not history, only "how I have it set up right now": which layers of the canvas are
//! showing, where the window sits, how far it is zoomed. If those were events they would pile up forever and could never be undone; kept
//! per device they cannot follow you from the iPad to the phone. This is the middle: a handful of named keys, each holding one JSON value,
//! the newest write winning, carried between peers on the same connection as an ordinary sync but never stored as events.
//!
//! - A write replaces the key's value everywhere, eventually: last writer wins by time (`at_ms`, device id as the tie-break).
//! - Nothing here is history: no past values are kept, nothing is exported or archived, and a value that nobody has touched for
//!   [`TTL_MS`] is forgotten.
//! - It only travels to peers that are let in, after the event sync, on a second stream of the connection (so an older build, which
//!   never opens one, is unaffected).
//! - Values are small ([`MAX_VALUE`]) and keys few ([`MAX_KEYS`]); anything bigger belongs in the log.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::journal::Journal;

/// A value nobody has written to for this long is dropped.
pub const TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;
pub const MAX_VALUE: usize = 8 * 1024;
pub const MAX_KEYS: usize = 64;
const META: &str = "eph:";
/// A write stamped further than this into the future is a wrong clock, not news.
const SKEW_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EphItem {
    pub key: String,
    /// The device that wrote it.
    pub device: String,
    /// When it was written, ms since the epoch; later wins.
    pub at_ms: i64,
    pub value: Value,
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 64 && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-' || b == b'_')
}

fn newer(a: &EphItem, than: &EphItem) -> bool {
    (a.at_ms, &a.device) > (than.at_ms, &than.device)
}

impl Journal {
    fn eph_read(&self, key: &str) -> Option<EphItem> {
        let bytes = self.store.meta_get(&format!("{META}{key}")).ok().flatten()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// The current value of a key, if there is one that has not expired.
    pub fn eph_get(&self, key: &str) -> Result<Option<EphItem>> {
        Ok(self.eph_read(key).filter(|i| crate::store::now_ms() - i.at_ms < TTL_MS))
    }

    /// Every live key, newest first.
    pub fn eph_all(&self) -> Result<Vec<EphItem>> {
        let now = crate::store::now_ms();
        let mut out: Vec<EphItem> = self
            .store
            .meta_scan(META)?
            .into_iter()
            .filter_map(|(_, v)| serde_json::from_slice::<EphItem>(&v).ok())
            .filter(|i| now - i.at_ms < TTL_MS)
            .collect();
        out.sort_by_key(|i| std::cmp::Reverse(i.at_ms));
        Ok(out)
    }

    /// Write a key from this device. Replaces whatever was there, here and (once synced) everywhere.
    pub fn eph_set(&self, key: &str, value: Value) -> Result<EphItem> {
        if !valid_key(key) {
            bail!("a key is 1-64 characters of a-z 0-9 . - _");
        }
        if serde_json::to_vec(&value)?.len() > MAX_VALUE {
            bail!("value too large ({} bytes at most)", MAX_VALUE);
        }
        let prev = self.eph_read(key);
        if prev.is_none() && self.store.meta_scan(META)?.len() >= MAX_KEYS {
            bail!("too many keys ({MAX_KEYS} at most)");
        }
        // strictly after whatever is here, even if this device's clock is behind another's
        let at_ms = crate::store::now_ms().max(prev.as_ref().map(|p| p.at_ms + 1).unwrap_or(0));
        let item = EphItem { key: key.into(), device: self.device_id().to_string(), at_ms, value };
        self.store.meta_set(&format!("{META}{key}"), &serde_json::to_vec(&item)?)?;
        Ok(item)
    }

    /// Take in what a peer sent: each item is kept if it is newer than ours. Returns the items that were adopted.
    pub fn eph_merge(&self, items: Vec<EphItem>) -> Result<Vec<EphItem>> {
        let now = crate::store::now_ms();
        let mut adopted = Vec::new();
        for item in items {
            if !valid_key(&item.key) || item.at_ms > now + SKEW_MS || now - item.at_ms >= TTL_MS {
                continue;
            }
            if serde_json::to_vec(&item.value).map(|v| v.len() > MAX_VALUE).unwrap_or(true) {
                continue;
            }
            let ours = self.eph_read(&item.key);
            if ours.as_ref().is_some_and(|o| !newer(&item, o)) {
                continue;
            }
            if ours.is_none() && self.store.meta_scan(META)?.len() >= MAX_KEYS {
                continue;
            }
            self.store.meta_set(&format!("{META}{}", item.key), &serde_json::to_vec(&item)?)?;
            adopted.push(item);
        }
        Ok(adopted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn the_newest_write_wins_and_old_or_bad_items_are_refused() {
        let d = tempdir().unwrap();
        let a = Journal::init(&d.path().join("a"), "pw").unwrap();
        let mine = a.eph_set("canvas.view", json!({"z": 1.0})).unwrap();
        assert_eq!(a.eph_get("canvas.view").unwrap().unwrap().value, json!({"z": 1.0}));

        let other = |at: i64, z: f64| EphItem { key: "canvas.view".into(), device: "dev-other".into(), at_ms: at, value: json!({ "z": z }) };
        // older than ours: refused. newer: adopted.
        assert!(a.eph_merge(vec![other(mine.at_ms - 1, 5.0)]).unwrap().is_empty());
        assert_eq!(a.eph_merge(vec![other(mine.at_ms + 1, 2.0)]).unwrap().len(), 1);
        assert_eq!(a.eph_get("canvas.view").unwrap().unwrap().value, json!({"z": 2.0}));
        // the same instant: the greater device id wins, the same on every peer
        let tie = EphItem { device: "dev-zzz".into(), ..other(mine.at_ms + 1, 3.0) };
        assert_eq!(a.eph_merge(vec![tie]).unwrap().len(), 1);
        // our own next write is strictly after what is there, whatever the clock says
        let next = a.eph_set("canvas.view", json!({"z": 4.0})).unwrap();
        assert!(next.at_ms > mine.at_ms + 1);

        // refused outright: a bad key, a wrong clock, an expired item, an oversized value
        assert!(a.eph_set("Bad Key", json!(1)).is_err());
        let now = crate::store::now_ms();
        let junk = |key: &str, at: i64, v: Value| EphItem { key: key.into(), device: "dev-o".into(), at_ms: at, value: v };
        assert!(a.eph_merge(vec![junk("x.future", now + 2 * SKEW_MS, json!(1)), junk("x.old", now - TTL_MS - 1, json!(1)), junk("BAD", now, json!(1)), junk("x.big", now, json!("y".repeat(MAX_VALUE)))]).unwrap().is_empty());
        assert!(a.eph_set("x.big", json!("y".repeat(MAX_VALUE))).is_err());
    }

    #[test]
    fn it_is_not_in_the_event_log() {
        let d = tempdir().unwrap();
        let a = Journal::init(&d.path().join("a"), "pw").unwrap();
        let before = a.store.heads().unwrap();
        a.eph_set("canvas.view", json!({"cx": 1, "cy": 2})).unwrap();
        assert_eq!(a.store.heads().unwrap(), before, "no event was appended");
        assert_eq!(a.eph_all().unwrap().len(), 1);
    }
}
