//! Every device knows every other device's address, so the network can form a mesh on its own.
//!
//! A device publishes its iroh endpoint id as a `peer_endpoint` infra event (once, and again if it ever changes). Because the log
//! syncs to everyone, every peer ends up with the whole network's list of endpoints, and — after it syncs with any one peer — dials
//! the rest (`Node::peers` lists them, so the ping and sync loops pick them up).
//!
//! The door (`trust.rs`) stays shut to strangers. A device whose `peer_endpoint` is in the log got there because some member accepted
//! it, so a member lets it in without a second approval ("introduced"). Two things override that: the owner removed the peer here
//! (`peer_removed:`, until they accept it again by hand), and a device the network has retired.

use std::collections::HashMap;

use anyhow::Result;
use serde_json::json;

use crate::event::Payload;
use crate::journal::Journal;

pub const PEER_ENDPOINT: &str = "peer_endpoint";

impl Journal {
    /// Publish this device's endpoint id if the log does not already carry it as the latest.
    pub fn publish_own_endpoint(&self, endpoint_id: &str) -> Result<bool> {
        let me = self.device_id().to_string();
        let latest = self.infra_events(PEER_ENDPOINT)?.into_iter().filter(|e| e.device_id == me).last();
        if let Some(Payload::Infra { data, .. }) = latest.as_ref().map(|e| &e.payload) {
            if data.get("endpoint_id").and_then(|v| v.as_str()) == Some(endpoint_id) {
                return Ok(false);
            }
        }
        self.append_infra(PEER_ENDPOINT, Some(&me), json!({ "endpoint_id": endpoint_id }))?;
        Ok(true)
    }

    /// The latest endpoint each device published, by device id; retired devices left out. Includes this device's own.
    pub fn network_endpoints(&self) -> Result<HashMap<String, String>> {
        let retired = self.retired_devices()?;
        let mut out = HashMap::new();
        for e in self.infra_events(PEER_ENDPOINT)? {
            // oldest first: the last one a device published wins
            if let Payload::Infra { data, .. } = &e.payload {
                if let Some(id) = data.get("endpoint_id").and_then(|v| v.as_str()) {
                    if !retired.contains(&e.device_id) {
                        out.insert(e.device_id.clone(), id.to_string());
                    }
                }
            }
        }
        Ok(out)
    }

    /// Was this endpoint published by a device of the network (and not removed here)? Then it may come in without a new approval.
    pub fn is_introduced(&self, endpoint_id: &str) -> Result<bool> {
        if self.store.meta_get(&format!("peer_removed:{endpoint_id}"))?.is_some() {
            return Ok(false);
        }
        Ok(self.network_endpoints()?.values().any(|id| id == endpoint_id))
    }
}
