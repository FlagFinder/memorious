//! Who is let in, as a decision the whole network shares.
//!
//! A knock is ephemeral: it lands at the door that was knocked on and nowhere else (`trust.rs`, local meta, expires). What the owner
//! decides is not: tapping accept writes a `peer_accept` event, removing a peer writes `peer_remove`. Both sync, so every member
//! knows the decision whichever door it was made at — a device accepted through one peer can connect to all the others without
//! knocking again, and a removed one is turned away by all of them.
//!
//! Per endpoint the latest decision wins (`recorded_at`, event id as the tie-break), so accepting again brings a removed peer back.
//! An endpoint with no decision in the log falls back to this device's own allow list. Nothing here is authenticated beyond what the
//! log already is: any member can decide, which is the trust model of a network whose members all hold the same secret.

use std::collections::HashMap;

use anyhow::Result;
use serde_json::json;

use crate::event::Payload;
use crate::journal::Journal;

pub const PEER_ACCEPT: &str = "peer_accept";
pub const PEER_REMOVE: &str = "peer_remove";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Accepted by `by` (a device id), with the code both screens showed when there was one.
    Accepted { by: String, code: Option<String> },
    Removed { by: String },
}

impl Journal {
    /// The latest decision per endpoint.
    pub fn membership(&self) -> Result<HashMap<String, Decision>> {
        let mut events = self.infra_events(PEER_ACCEPT)?;
        events.extend(self.infra_events(PEER_REMOVE)?);
        events.sort_by(|a, b| (a.recorded_at, &a.event_id).cmp(&(b.recorded_at, &b.event_id)));
        let mut out = HashMap::new();
        for e in events {
            let Payload::Infra { infra_kind, target: Some(endpoint), data } = &e.payload else { continue };
            let decision = if infra_kind == PEER_ACCEPT {
                Decision::Accepted { by: e.device_id.clone(), code: data.get("code").and_then(|c| c.as_str()).map(String::from) }
            } else {
                Decision::Removed { by: e.device_id.clone() }
            };
            out.insert(endpoint.clone(), decision);
        }
        Ok(out)
    }

    /// The network's latest decision about one endpoint, if it has made one.
    pub fn log_decision(&self, endpoint_id: &str) -> Result<Option<Decision>> {
        Ok(self.membership()?.remove(endpoint_id))
    }

    /// Record that `endpoint_id` was accepted (unless the log already says so as the latest word). Returns whether an event was written.
    pub fn publish_accept(&self, endpoint_id: &str) -> Result<bool> {
        if matches!(self.log_decision(endpoint_id)?, Some(Decision::Accepted { .. })) {
            return Ok(false);
        }
        let code = crate::trust::knock_code(endpoint_id);
        self.append_infra(PEER_ACCEPT, Some(endpoint_id), json!({ "code": code }))?;
        Ok(true)
    }

    /// Record that `endpoint_id` was removed (unless the log already says so as the latest word).
    pub fn publish_remove(&self, endpoint_id: &str) -> Result<bool> {
        if matches!(self.log_decision(endpoint_id)?, Some(Decision::Removed { .. })) {
            return Ok(false);
        }
        self.append_infra(PEER_REMOVE, Some(endpoint_id), json!({}))?;
        Ok(true)
    }

    /// Peers this device allows by its own list that the log does not yet record as accepted: the networks that predate this event, and
    /// peers this device let in by dialling them. Publishing them is how every other member comes to know them. Returns how many.
    pub fn publish_missing_accepts(&self) -> Result<usize> {
        let decided = self.membership()?;
        let mut n = 0;
        for (key, _) in self.store.meta_scan("peer_allowed:")? {
            let endpoint = key.trim_start_matches("peer_allowed:");
            if !decided.contains_key(endpoint) {
                self.publish_accept(endpoint)?;
                n += 1;
            }
        }
        Ok(n)
    }
}
