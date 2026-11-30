//! Relay ephemeral shared state (`ephemeral.rs`) to the other peers soon after it arrives, instead of at the next scheduled sync.
//!
//! An always-on peer is where a phone's canvas view waits for the iPad to come online. When something newer than anything seen before shows
//! up in its store (written here, or taken in from a peer), it nudges a sync so the peers that are reachable now hear of it within seconds;
//! the ones that are not will have it at their next contact. Only a newer value triggers a nudge, so peers passing the same one back and
//! forth settle at once.

use std::time::Duration;

use crate::RouterState;

const EVERY: Duration = Duration::from_secs(5);
const NUDGE: Duration = Duration::from_secs(2);

pub fn spawn(state: RouterState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut seen: Option<i64> = None;
        loop {
            tokio::time::sleep(EVERY).await;
            let snapshot = state.0.read().unwrap().clone();
            let newest = snapshot.node.journal().eph_all().ok().and_then(|v| v.iter().map(|i| i.at_ms).max()).unwrap_or(0);
            match seen {
                // the first look is only a baseline: startup already syncs with everyone
                None => seen = Some(newest),
                Some(s) if newest > s => {
                    seen = Some(newest);
                    crate::nudge_sync_after(&snapshot, NUDGE);
                }
                _ => {}
            }
        }
    })
}
