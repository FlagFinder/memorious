//! Rotating the network: every device that stays moves to a new door secret and a new endpoint key, so a removed device that still
//! holds the old secret and old addresses finds nobody. A device that is offline keeps its old endpoint, is dialled there, and moves
//! when it hears.

use memorious_core::node::Node;
use memorious_core::Journal;
use tempfile::tempdir;

#[tokio::test]
async fn rotation_moves_the_listed_devices_to_new_endpoints_and_shuts_out_the_rest() {
    let dir = tempdir().unwrap();
    let ja = Journal::init(&dir.path().join("a"), "pw").unwrap();
    let jb = Journal::init_with_secret(&dir.path().join("b"), ja.secret(), "pw").unwrap();
    let jc = Journal::init_with_secret(&dir.path().join("c"), ja.secret(), "pw").unwrap();
    let jd = Journal::init_with_secret(&dir.path().join("d"), ja.secret(), "pw").unwrap();
    let (a, b, c, d) = (Node::spawn(ja).await.unwrap(), Node::spawn(jb).await.unwrap(), Node::spawn(jc).await.unwrap(), Node::spawn(jd).await.unwrap());
    let (a_old, b_old, c_old) = (a.endpoint_id(), b.endpoint_id(), c.endpoint_id());
    let (b_addr, c_addr) = (b.addr(), c.addr());
    let old_door = a.journal().door();
    let old_name = a.journal().network_name();
    assert_eq!(old_name, b.journal().network_name(), "one network, one name");

    // A, B, C are the network; D is the one being shut out. Everyone has synced with A.
    for n in [&b, &c, &d] {
        n.sync_events_with(&a.addr()).await.unwrap();
    }

    let stay = vec![b_old.to_string(), c_old.to_string()];
    assert_eq!(a.rotate_network_with(&stay).await.unwrap(), 3);
    assert_ne!(a.endpoint_id(), a_old, "A moved to a new endpoint key");
    assert_ne!(a.journal().door(), old_door, "and a new door secret");
    assert_ne!(a.journal().network_name(), old_name, "the network's name changes with it");
    assert_eq!(a.journal().secret(), b.journal().secret(), "the journal secret (key salt) is untouched");
    assert_eq!(a.journal().network_info().unwrap().waiting.len(), 2, "B and C have not heard yet");

    // A dials B at its old endpoint (B is offline-ish: it has not moved), delivering the rotation. B moves.
    a.sync_events_with(&b_addr).await.unwrap();
    let seen_b = a.peers().await.unwrap().into_iter().find(|p| p.endpoint_id == b_old.to_string()).unwrap();
    assert_eq!(seen_b.network.as_deref(), Some(old_name.as_str()), "A sees B still on the old network until it moves");
    assert!(b.finish_rotation().await.unwrap());
    assert_eq!(b.journal().network_name(), a.journal().network_name());
    assert_ne!(b.endpoint_id(), b_old);
    assert_eq!(b.journal().door(), a.journal().door());

    // B reaches A at its new endpoint and says where it is now.
    b.sync_events_with(&a.addr()).await.unwrap();
    let seen_a = b.peers().await.unwrap().into_iter().find(|p| p.endpoint_id == a.endpoint_id().to_string()).unwrap();
    assert_eq!(seen_a.network, Some(a.journal().network_name()), "B sees A on the same new network");
    assert_eq!(a.journal().network_info().unwrap().waiting, vec![c_old.to_string()], "only C is still to move");

    // D holds only the old secret and old addresses: A and B turn it away, and the rotation event is sealed against it.
    assert!(d.sync_events_with(&a.addr()).await.is_err());
    assert!(d.sync_events_with(&b.addr()).await.is_err());
    assert!(d.sync_events_with(&b_addr).await.is_err(), "B's old endpoint no longer exists");
    assert_eq!(d.journal().door(), old_door);

    // C comes online later and is still dialled at its old endpoint; it moves too.
    a.sync_events_with(&c_addr).await.unwrap();
    assert!(c.finish_rotation().await.unwrap());
    c.sync_events_with(&b.addr()).await.unwrap();
    c.sync_events_with(&a.addr()).await.unwrap();
    assert!(a.journal().network_info().unwrap().waiting.is_empty(), "everyone listed has moved");
    for n in [a, b, c, d] {
        n.shutdown().await;
    }
}

#[test]
fn a_handover_from_an_allowed_endpoint_lets_its_new_key_in_and_nobody_elses_does() {
    let dir = tempdir().unwrap();
    let j = Journal::init(&dir.path().join("j"), "pw").unwrap();
    j.set_require_approval(true).unwrap();
    let old = iroh::SecretKey::generate();
    let new = iroh::SecretKey::generate();
    let stranger = iroh::SecretKey::generate();
    j.allow_peer(&old.public().to_string()).unwrap();

    // the moving device signs with the key it is leaving
    let mover = Journal::init(&dir.path().join("m"), "pw").unwrap();
    mover.store.meta_set("endpoint_secret_prev", &old.to_bytes()).unwrap();
    let h = mover.handover_for(new.public().as_bytes()).unwrap();

    assert!(!j.is_peer_allowed(&new.public().to_string()).unwrap());
    assert!(!j.accept_handover(stranger.public().as_bytes(), &h).unwrap(), "the signature names the new key it was made for");
    assert!(!j.is_peer_allowed(&stranger.public().to_string()).unwrap());
    assert!(j.accept_handover(new.public().as_bytes(), &h).unwrap());
    assert!(j.is_peer_allowed(&new.public().to_string()).unwrap());

    // a handover from a key this device does not allow does nothing
    let outsider = iroh::SecretKey::generate();
    mover.store.meta_set("endpoint_secret_prev", &outsider.to_bytes()).unwrap();
    let h2 = mover.handover_for(stranger.public().as_bytes()).unwrap();
    assert!(!j.accept_handover(stranger.public().as_bytes(), &h2).unwrap());
    assert!(!j.is_peer_allowed(&stranger.public().to_string()).unwrap());
}
