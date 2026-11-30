//! Finding peers on the local network with plain DNS-SD (mDNS, what Apple calls Bonjour), in a format every platform can speak.
//!
//! Each device advertises one service, `_memorious._udp`, named after its endpoint id, with the port its iroh endpoint is bound to and a
//! TXT record `id=<endpoint id>` (`v=1`). A device that sees such a service learns where its peer can be reached directly on this network
//! and keeps it as a *hint*; the `bonjour` channel of the connection ladder (`connect.rs`) dials the hints.
//!
//! Who speaks DNS-SD:
//! - **iOS** does it in Swift with the system Bonjour API (no multicast entitlement needed) and hands what it finds to [`Node::lan_found`];
//!   it asks [`Node::lan_advertisement`] what to advertise.
//! - **macOS, Linux, Windows and the headless server** run the same thing here, in Rust (`mdns-sd`), so they find the phone and each
//!   other with the same service and records.
//!
//! A hint is only a place to try, never a reason to trust: whoever answers still has to pass the door.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};

use super::*;

/// The service type on the wire.
pub const SERVICE_TYPE: &str = "_memorious._udp.local.";
/// The same, as the Bonjour APIs and `NSBonjourServices` spell it.
pub const SERVICE_BONJOUR: &str = "_memorious._udp";
/// How long a hint is used after it was last seen.
const HINT_TTL: Duration = Duration::from_secs(15 * 60);

/// What a device advertises on the local network.
#[derive(Debug, Clone, Serialize)]
pub struct LanAdvertisement {
    /// Whether this device should advertise and browse at all (the journal's `local_discovery` setting).
    pub enabled: bool,
    /// The service type to register and browse, as Bonjour spells it (`_memorious._udp`).
    pub service: &'static str,
    /// The instance name: unique per endpoint, short.
    pub instance: String,
    /// The UDP port the iroh endpoint is bound to.
    pub port: u16,
    /// TXT record: `id` is the full endpoint id.
    pub txt: HashMap<String, String>,
}

struct Hint {
    addrs: Vec<SocketAddr>,
    seen: Instant,
    via: &'static str,
}

#[derive(Default)]
pub(super) struct LanState {
    hints: Mutex<HashMap<String, Hint>>,
    /// What the platform's own Bonjour layer last said about itself (iOS: advertising, browsing, or why not).
    status: Mutex<Option<String>>,
    #[cfg(not(target_os = "ios"))]
    dns_sd: Mutex<Option<DnsSd>>,
}

/// Direct addresses worth remembering: not loopback, not unspecified, not multicast, not link-local IPv6 (needs a zone we do not have).
fn usable(a: &SocketAddr) -> bool {
    let ip = a.ip();
    if a.port() == 0 || ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    match ip {
        IpAddr::V6(v6) => !v6.is_unicast_link_local(),
        IpAddr::V4(_) => true,
    }
}

pub(super) fn instance_name(endpoint_id: &str) -> String {
    format!("m-{}", &endpoint_id[..endpoint_id.len().min(16)])
}

impl LanState {
    pub(super) fn found(&self, me: &str, id: &str, addrs: Vec<SocketAddr>, via: &'static str) {
        if id == me || id.parse::<iroh::EndpointId>().is_err() {
            return;
        }
        let addrs: Vec<SocketAddr> = addrs.into_iter().filter(usable).collect();
        if addrs.is_empty() {
            return;
        }
        self.hints.lock().unwrap().insert(id.to_string(), Hint { addrs, seen: Instant::now(), via });
    }

    pub(super) fn lost(&self, id: &str) {
        self.hints.lock().unwrap().remove(id);
    }

    /// Where the peer was last announced on this network, if recently.
    pub(super) fn addrs_for(&self, id: &str) -> Option<(Vec<SocketAddr>, &'static str)> {
        let map = self.hints.lock().unwrap();
        map.get(id).filter(|h| h.seen.elapsed() < HINT_TTL).map(|h| (h.addrs.clone(), h.via))
    }

    pub(super) fn set_status(&self, text: &str) {
        *self.status.lock().unwrap() = Some(text.to_string());
    }

    pub(super) fn status(&self) -> Option<String> {
        self.status.lock().unwrap().clone()
    }

    /// Everything announced on this network recently: id, how we heard, addresses, seconds ago.
    pub(super) fn snapshot(&self) -> Vec<(String, &'static str, Vec<SocketAddr>, u64)> {
        let map = self.hints.lock().unwrap();
        let mut v: Vec<_> = map
            .iter()
            .filter(|(_, h)| h.seen.elapsed() < HINT_TTL)
            .map(|(id, h)| (id.clone(), h.via, h.addrs.clone(), h.seen.elapsed().as_secs()))
            .collect();
        v.sort();
        v
    }

    pub(super) fn count(&self) -> usize {
        self.hints.lock().unwrap().values().filter(|h| h.seen.elapsed() < HINT_TTL).count()
    }
}

#[cfg(not(target_os = "ios"))]
struct DnsSd {
    daemon: mdns_sd::ServiceDaemon,
    fullname: Option<String>,
}

#[cfg(not(target_os = "ios"))]
impl Drop for DnsSd {
    /// Say goodbye on the network, so peers stop offering this device straight away instead of when the record expires.
    fn drop(&mut self) {
        if let Some(name) = &self.fullname {
            if let Ok(done) = self.daemon.unregister(name) {
                let _ = done.recv_timeout(Duration::from_millis(500));
            }
        }
        let _ = self.daemon.shutdown();
    }
}

#[cfg(not(target_os = "ios"))]
impl LanState {
    /// (Re)start advertising and browsing for this endpoint. Best effort: a host with no multicast simply finds nothing.
    pub(super) fn start_dns_sd(self: &Arc<Self>, endpoint_id: &str, port: Option<u16>) {
        self.stop_dns_sd();
        let Some(port) = port else { return };
        let daemon = match mdns_sd::ServiceDaemon::new() {
            Ok(d) => d,
            Err(e) => {
                tracing::debug!("DNS-SD unavailable: {e}");
                return;
            }
        };
        let instance = instance_name(endpoint_id);
        let host = format!("{instance}.local.");
        let props = [("id", endpoint_id), ("v", "1")];
        let mut fullname = None;
        match mdns_sd::ServiceInfo::new(SERVICE_TYPE, &instance, &host, "", port, &props[..]) {
            Ok(info) => {
                let info = info.enable_addr_auto();
                let name = info.get_fullname().to_string();
                match daemon.register(info) {
                    Ok(()) => fullname = Some(name),
                    Err(e) => tracing::debug!("DNS-SD register failed: {e}"),
                }
            }
            Err(e) => tracing::debug!("DNS-SD service info: {e}"),
        }
        if let Ok(rx) = daemon.browse(SERVICE_TYPE) {
            let me = endpoint_id.to_string();
            let state = Arc::downgrade(self);
            std::thread::spawn(move || {
                let mut names: HashMap<String, String> = HashMap::new();
                while let Ok(event) = rx.recv() {
                    let Some(state) = state.upgrade() else { break };
                    match event {
                        mdns_sd::ServiceEvent::ServiceResolved(info) => {
                            let Some(id) = info.get_property_val_str("id") else { continue };
                            let port = info.get_port();
                            let addrs: Vec<SocketAddr> =
                                info.get_addresses().iter().map(|a| SocketAddr::new(a.to_ip_addr(), port)).collect();
                            names.insert(info.get_fullname().to_string(), id.to_string());
                            state.found(&me, id, addrs, "dns-sd");
                        }
                        mdns_sd::ServiceEvent::ServiceRemoved(_, fullname) => {
                            if let Some(id) = names.remove(&fullname) {
                                state.lost(&id);
                            }
                        }
                        _ => {}
                    }
                }
            });
        }
        *self.dns_sd.lock().unwrap() = Some(DnsSd { daemon, fullname });
    }

    pub(super) fn stop_dns_sd(&self) {
        // dropping it says goodbye and shuts the daemon down
        drop(self.dns_sd.lock().unwrap().take());
    }

    pub(super) fn dns_sd_running(&self) -> bool {
        self.dns_sd.lock().unwrap().is_some()
    }
}

#[cfg(target_os = "ios")]
impl LanState {
    pub(super) fn start_dns_sd(self: &Arc<Self>, _endpoint_id: &str, _port: Option<u16>) {}
    pub(super) fn stop_dns_sd(&self) {}
    pub(super) fn dns_sd_running(&self) -> bool {
        false
    }
}

/// The UDP port the endpoint is bound to (IPv4 first).
pub(super) fn own_port(endpoint: &Endpoint) -> Option<u16> {
    let socks = endpoint.bound_sockets();
    socks.iter().find(|s| s.is_ipv4()).or_else(|| socks.first()).map(|s| s.port())
}

impl Node {
    /// What this device should advertise on the local network. The iOS app registers this with Bonjour; other platforms already do it
    /// themselves in Rust.
    pub fn lan_advertisement(&self) -> Option<LanAdvertisement> {
        let id = self.ep().id().to_string();
        let port = own_port(&self.ep())?;
        let mut txt = HashMap::new();
        txt.insert("id".to_string(), id.clone());
        txt.insert("v".to_string(), "1".to_string());
        Some(LanAdvertisement {
            enabled: self.journal.net_config().local_discovery,
            service: SERVICE_BONJOUR,
            instance: instance_name(&id),
            port,
            txt,
        })
    }

    /// A peer was announced on this network (by the system Bonjour browser on iOS): remember where, for the `bonjour` channel.
    /// `addrs` are `ip:port` strings; anything that is not a usable direct address is dropped.
    pub fn lan_found(&self, endpoint_id: &str, addrs: &[String]) {
        let addrs: Vec<SocketAddr> = addrs.iter().filter_map(|a| a.parse().ok()).collect();
        self.lan.found(&self.ep().id().to_string(), endpoint_id, addrs, "bonjour");
    }

    /// Endpoint ids announced on this network recently, with how we heard ("bonjour" from the system browser, "dns-sd" from Rust).
    pub fn lan_peers(&self) -> Vec<(String, &'static str)> {
        let map = self.lan.hints.lock().unwrap();
        map.iter().filter(|(_, h)| h.seen.elapsed() < HINT_TTL).map(|(id, h)| (id.clone(), h.via)).collect()
    }

    /// The platform's Bonjour layer reports how it is doing (iOS: "advertising", "browsing", or the error, e.g. Local Network denied).
    /// Shown in the debug report; has no other effect.
    pub fn lan_status(&self, text: &str) {
        self.lan.set_status(text);
    }

    /// The peer is no longer announced.
    pub fn lan_lost(&self, endpoint_id: &str) {
        self.lan.lost(endpoint_id);
    }

    /// Start (or restart, after the endpoint changed) the Rust DNS-SD advertiser and browser. A no-op on iOS and when local discovery is off.
    pub(super) fn lan_refresh(&self) {
        if self.journal.net_config().local_discovery {
            self.lan.start_dns_sd(&self.ep().id().to_string(), own_port(&self.ep()));
        } else {
            self.lan.stop_dns_sd();
        }
    }
}
