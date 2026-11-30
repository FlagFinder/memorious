//! In-process peer-ping scheduler: converges with every known peer on a
//! timer, once immediately at startup and again on every interval, plus once
//! more on graceful shutdown. Replaces relying on an external cron (the Mac's
//! `com.ponelat.memorious-peer-ping` LaunchAgent) to be the only thing that
//! ever dials out — every server now does it for itself while it's running.

use std::time::Duration;

use crate::AppState;

const PING_TIMEOUT: Duration = memorious_core::node::REACH_BUDGET;

/// A peer that answered within this long ago is expected to be around: when it does not answer, try again soon rather than in 15 minutes.
const RECENT_MS: i64 = 24 * 60 * 60 * 1000;
/// Waits before each quick retry of a recently-alive peer that failed.
const RETRY_AFTER: [Duration; 3] = [Duration::from_secs(20), Duration::from_secs(60), Duration::from_secs(180)];

/// One round: ping every known peer, log the reachable count, then retry the recently-alive ones that did not answer.
pub async fn ping_once(state: &AppState) {
    let pings = match state.node.ping_peers(PING_TIMEOUT).await {
        Ok(pings) => pings,
        Err(err) => {
            tracing::warn!("peer ping failed: {err:#}");
            return;
        }
    };
    let ok = pings.iter().filter(|p| p.ok).count();
    tracing::info!("peer ping: {ok}/{} reachable", pings.len());

    let last_ok: std::collections::HashMap<String, i64> = state
        .node
        .peers()
        .await
        .map(|v| v.into_iter().map(|p| (p.endpoint_id, p.last_ok_ms)).collect())
        .unwrap_or_default();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    let mut waiting: Vec<(String, Option<String>)> = pings
        .iter()
        .filter(|p| !p.ok && last_ok.get(&p.endpoint_id).is_some_and(|ms| now - ms < RECENT_MS))
        .map(|p| (p.endpoint_id.clone(), p.device_id.clone()))
        .collect();
    for delay in RETRY_AFTER {
        if waiting.is_empty() {
            break;
        }
        tokio::time::sleep(delay).await;
        let mut still = Vec::new();
        for (id, dev) in waiting {
            if state.node.ping_peer(&id, dev.clone(), PING_TIMEOUT).await.ok {
                tracing::info!("peer {} answered on retry", &id[..id.len().min(10)]);
            } else {
                still.push((id, dev));
            }
        }
        waiting = still;
    }
}

/// Run forever: ping now, sleep `PEER_PING_INTERVAL_MS` (default 15 min —
/// matches the old LaunchAgent cadence), repeat. Caller keeps the returned
/// handle only if it wants to abort the loop explicitly; otherwise it runs
/// for the life of the process.
pub fn spawn(state: crate::RouterState) -> tokio::task::JoinHandle<()> {
    let interval_ms = std::env::var("PEER_PING_INTERVAL_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(900_000u64);
    tokio::spawn(async move {
        loop {
            // Re-resolved every tick — see the matching note in sweeper.rs.
            let snapshot = state.0.read().unwrap().clone();
            ping_once(&snapshot).await;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            snapshot.node.set_sync_schedule(now + interval_ms as i64, interval_ms);
            tokio::time::sleep(Duration::from_millis(interval_ms)).await;
        }
    })
}
