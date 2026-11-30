//! Rotating the door secret: the real "remove a peer".
//!
//! `peer_remove` (membership.rs) turns a device away at every door that has heard of it, but a removed device still holds the network
//! secret, so it can keep knocking. A rotation replaces that secret. One `network_rotate` event lists the members that stay and carries
//! the new door secret sealed once per member to that member's endpoint key (`crypto::seal_to_endpoint`), so nobody outside the list,
//! including the removed device that may well sync the event, can read it. Each member that finds its own box swaps to the new secret.
//!
//! This rotates the *door* only. The journal's `secret` (which fixes the key-derivation salt) and so the database and media keys are
//! unchanged; re-keying those is a separate, heavier job.
//!
//! Transition: members hear of the event at different times. A member listed in the event but not yet seen on the new secret is
//! *pending*: the old secret is still accepted from it, and still used to dial it, so the event can reach it. A pending peer is
//! cleared the first time it authenticates with the new secret. A device that is not listed is never pending, so it is shut out.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::crypto;
use crate::event::Payload;
use crate::journal::{Journal, SECRET_LEN};

pub const NETWORK_ROTATE: &str = "network_rotate";

const DOOR: &str = "door_secret";
const DOOR_PREV: &str = "door_prev";
pub const REBIND: &str = "endpoint_rebind";
const DOOR_EVENT: &str = "door_event";
const PENDING: &str = "door_pending:";

impl Journal {
    /// The secret that gets a peer past the door now: the last rotation's, or the journal secret if the network was never rotated.
    pub fn door(&self) -> [u8; SECRET_LEN] {
        self.store.meta_get(DOOR).ok().flatten().and_then(|b| b.try_into().ok()).unwrap_or_else(|| self.secret())
    }

    /// A short name for the network as it stands now (`XXXX-XXXX`), derived one way from the door secret. It changes with every rotation,
    /// so comparing it across devices shows who has moved and who has not.
    pub fn network_name(&self) -> String {
        let h = blake3::derive_key("memorious network name v1", &self.door());
        let s = data_encoding::BASE32_NOPAD.encode(&h[..5]);
        format!("{}-{}", &s[..4], &s[4..8])
    }

    /// Adopt a door secret handed over out of band (an invite from a rotated network).
    pub fn set_door(&self, door: [u8; SECRET_LEN]) -> Result<()> {
        self.store.meta_set(DOOR, &door)
    }

    /// The door secret before the last rotation, to use only with a pending peer.
    fn door_prev(&self) -> Option<[u8; SECRET_LEN]> {
        self.store.meta_get(DOOR_PREV).ok().flatten().and_then(|b| b.try_into().ok())
    }

    pub fn door_pending(&self, endpoint_id: &str) -> bool {
        self.store.meta_get(&format!("{PENDING}{endpoint_id}")).ok().flatten().is_some()
    }

    pub fn clear_door_pending(&self, endpoint_id: &str) -> Result<()> {
        self.store.meta_delete(&format!("{PENDING}{endpoint_id}"))
    }

    /// This device's own endpoint id, once it has an identity.
    fn my_endpoint(&self) -> Result<Option<([u8; 32], String)>> {
        let Some(bytes) = self.store.meta_get("endpoint_secret")? else { return Ok(None) };
        let seed: [u8; 32] = bytes.as_slice().try_into().map_err(|_| anyhow::anyhow!("malformed endpoint secret"))?;
        let id = iroh::SecretKey::from_bytes(&seed).public().to_string();
        Ok(Some((seed, id)))
    }

    /// The secrets to try, in order, when this device opens a connection to `endpoint_id`: the current door, then (for a pending
    /// peer that may not have heard yet) the one before it.
    pub fn door_attempts(&self, endpoint_id: &str) -> Vec<[u8; SECRET_LEN]> {
        let mut out = vec![self.door()];
        if self.door_pending(endpoint_id) {
            out.extend(self.door_prev());
        }
        out
    }

    /// Does `presented` (what `auth` hashes to for the secret a peer used) get `remote` in? Records that a pending peer is on the new
    /// secret as soon as it shows it. `token` turns a secret into the auth value the wire carries.
    pub fn door_admits(&self, remote: &str, auth: &[u8; 32], token: impl Fn(&[u8; SECRET_LEN]) -> [u8; 32]) -> bool {
        if *auth == token(&self.door()) {
            let _ = self.store.meta_delete(&format!("{PENDING}{remote}"));
            return true;
        }
        self.door_pending(remote) && self.door_prev().is_some_and(|p| *auth == token(&p))
    }

    /// Every endpoint a device has published, oldest first, by device id.
    fn endpoint_history(&self) -> Result<HashMap<String, Vec<String>>> {
        let mut out: HashMap<String, Vec<String>> = HashMap::new();
        for e in self.infra_events(crate::mesh::PEER_ENDPOINT)? {
            if let Payload::Infra { data, .. } = &e.payload {
                if let Some(id) = data.get("endpoint_id").and_then(|v| v.as_str()) {
                    let ids = out.entry(e.device_id.clone()).or_default();
                    if ids.last().map(|s| s.as_str()) != Some(id) {
                        ids.push(id.to_string());
                    }
                }
            }
        }
        Ok(out)
    }

    /// Endpoints some device has since replaced with a newer one.
    fn superseded_endpoints(&self) -> Result<BTreeSet<String>> {
        let mut out = BTreeSet::new();
        for ids in self.endpoint_history()?.values() {
            out.extend(ids.iter().take(ids.len().saturating_sub(1)).cloned());
        }
        Ok(out)
    }

    /// Stop remembering endpoints their devices have moved on from (locally; nothing is published).
    pub fn forget_superseded(&self) -> Result<()> {
        let mine = self.my_endpoint()?.map(|(_, id)| id);
        for old in self.superseded_endpoints()? {
            if Some(&old) == mine.as_ref() {
                continue;
            }
            self.forget_peer_local(&old)?;
        }
        Ok(())
    }

    /// Endpoints that would stay in a rotation now: the current endpoint of every device the network lets in, minus the removed, plus us.
    pub fn rotation_members(&self) -> Result<Vec<String>> {
        let superseded = self.superseded_endpoints()?;
        let mut members: BTreeSet<String> = BTreeSet::new();
        for id in self.network_endpoints()?.into_values() {
            if self.is_peer_allowed(&id)? {
                members.insert(id);
            }
        }
        for (endpoint, d) in self.membership()? {
            if matches!(d, crate::membership::Decision::Accepted { .. }) {
                members.insert(endpoint);
            }
        }
        for (key, _) in self.store.meta_scan("peer_allowed:")? {
            let endpoint = key.trim_start_matches("peer_allowed:").to_string();
            if self.is_peer_allowed(&endpoint)? {
                members.insert(endpoint);
            }
        }
        members.retain(|m| !superseded.contains(m));
        if let Some((_, me)) = self.my_endpoint()? {
            members.insert(me);
        }
        Ok(members.into_iter().collect())
    }

    /// Where the latest rotation stands: the endpoints it listed, and which of their devices have not yet moved to a new one. The
    /// ones not moved are the ones to keep dialling at their old endpoint until they hear; there is no timeout, and a device that
    /// never comes back is for the owner to remove. Also the size of the network as the log knows it.
    pub fn network_info(&self) -> Result<NetworkInfo> {
        let history = self.endpoint_history()?;
        let rotation = self.infra_events(NETWORK_ROTATE)?.pop();
        let listed: Vec<String> = match rotation.as_ref().map(|e| &e.payload) {
            Some(Payload::Infra { data, .. }) => data
                .get("members")
                .and_then(|m| m.as_object())
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let me = self.my_endpoint()?.map(|(_, id)| id);
        let mut waiting = Vec::new();
        for old in &listed {
            if Some(old) == me.as_ref() {
                continue;
            }
            let moved = history.values().any(|ids| ids.iter().position(|i| i == old).is_some_and(|p| p + 1 < ids.len()));
            if !moved {
                waiting.push(old.clone());
            }
        }
        Ok(NetworkInfo { name: self.network_name(), members: self.rotation_members()?.len(), rotated_at_ms: rotation.map(|e| e.recorded_at), listed: listed.len(), waiting })
    }

    /// A signed word from this device's previous endpoint key that `new_endpoint` is the same device, if it has just moved.
    pub fn handover_for(&self, new_endpoint: &[u8; 32]) -> Option<Handover> {
        let seed: [u8; 32] = self.store.meta_get("endpoint_secret_prev").ok()??.try_into().ok()?;
        let key = iroh::SecretKey::from_bytes(&seed);
        let old = *key.public().as_bytes();
        let sig = key.sign(&handover_message(&old, new_endpoint));
        Some(Handover { old, sig: sig.to_bytes().to_vec() })
    }

    /// If `h` proves `new_endpoint` is the new key of an endpoint this device lets in, let the new one in too. Returns whether it did.
    pub fn accept_handover(&self, new_endpoint: &[u8; 32], h: &Handover) -> Result<bool> {
        let old_key = iroh::PublicKey::from_bytes(&h.old).context("bad handover key")?;
        let sig: [u8; 64] = h.sig.as_slice().try_into().map_err(|_| anyhow::anyhow!("bad handover signature"))?;
        if old_key.verify(&handover_message(&h.old, new_endpoint), &iroh::Signature::from_bytes(&sig)).is_err() {
            return Ok(false);
        }
        let new_id = iroh::PublicKey::from_bytes(new_endpoint)?.to_string();
        if self.is_peer_allowed(&new_id)? {
            return Ok(true);
        }
        if !self.is_peer_allowed(&old_key.to_string())? {
            return Ok(false);
        }
        self.allow_peer(&new_id)?;
        Ok(true)
    }

    /// Rotate the door to a fresh secret known only to `members` (endpoint ids; this device is added). Writes the event and applies it
    /// here. Returns the members it was sealed to.
    pub fn publish_rotate(&self, members: &[String]) -> Result<Vec<String>> {
        let (_, me) = self.my_endpoint()?.context("this device has no endpoint identity yet")?;
        let mut members: Vec<String> = members.to_vec();
        if !members.contains(&me) {
            members.push(me);
        }
        members.sort();
        members.dedup();
        let mut new_door = [0u8; SECRET_LEN];
        rand::TryRngCore::try_fill_bytes(&mut rand::rngs::OsRng, &mut new_door)?;
        let mut boxes = BTreeMap::new();
        for m in &members {
            let key: iroh::EndpointId = m.parse().map_err(|_| anyhow::anyhow!("not an endpoint id: {m}"))?;
            let sealed = crypto::seal_to_endpoint(key.as_bytes(), &new_door)?;
            boxes.insert(m.clone(), data_encoding::HEXLOWER.encode(&sealed));
        }
        self.append_infra(NETWORK_ROTATE, None, json!({ "members": boxes }))?;
        if !self.apply_rotation()? {
            bail!("rotation written but not applied");
        }
        Ok(members)
    }

    /// Adopt the newest `network_rotate` event if this device is listed in it and has not applied it yet. Returns whether the door
    /// changed. Safe to call whenever events may have arrived.
    pub fn apply_rotation(&self) -> Result<bool> {
        let Some(ev) = self.infra_events(NETWORK_ROTATE)?.pop() else { return Ok(false) };
        if self.store.meta_get(DOOR_EVENT)?.as_deref() == Some(ev.event_id.as_bytes()) {
            return Ok(false);
        }
        let Some((seed, me)) = self.my_endpoint()? else { return Ok(false) };
        let Payload::Infra { data, .. } = &ev.payload else { return Ok(false) };
        let Some(members) = data.get("members").and_then(|m| m.as_object()) else { return Ok(false) };
        let Some(mine) = members.get(&me).and_then(|v| v.as_str()) else { return Ok(false) }; // not listed: shut out
        let sealed = data_encoding::HEXLOWER.decode(mine.as_bytes()).context("sealed door is not hex")?;
        let new_door: [u8; SECRET_LEN] = crypto::open_sealed(&seed, &sealed)?
            .try_into()
            .map_err(|_| anyhow::anyhow!("sealed door has the wrong length"))?;
        self.store.meta_set(DOOR_PREV, &self.door())?;
        self.set_door(new_door)?;
        for (key, _) in self.store.meta_scan(PENDING)? {
            self.store.meta_delete(&key)?;
        }
        for other in members.keys().filter(|k| **k != me) {
            self.store.meta_set(&format!("{PENDING}{other}"), b"1")?;
        }
        self.store.meta_set(DOOR_EVENT, ev.event_id.as_bytes())?;
        // and it is this device's turn to move to a new endpoint key (Node::finish_rotation)
        self.store.meta_set(REBIND, b"1")?;
        Ok(true)
    }
}

fn handover_message(old: &[u8; 32], new: &[u8; 32]) -> Vec<u8> {
    let mut m = b"memorious endpoint handover v1".to_vec();
    m.extend_from_slice(old);
    m.extend_from_slice(new);
    m
}

/// A device's word, signed with the endpoint key it is leaving, that it is now at another one.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Handover {
    pub old: [u8; 32],
    pub sig: Vec<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NetworkInfo {
    /// This device's network name (changes when the network is rotated).
    pub name: String,
    /// Devices the log currently lets in, this one included.
    pub members: usize,
    /// When the latest rotation was written.
    pub rotated_at_ms: Option<i64>,
    /// How many endpoints that rotation listed.
    pub listed: usize,
    /// Of those, the old endpoints whose devices have not moved yet.
    pub waiting: Vec<String>,
}
