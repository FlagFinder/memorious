//! `blobs_released`: manual voice GC, the automatic announcement of retention evictions, and peers not asking a device that
//! released a blob.

use std::time::Duration;

use memorious_core::event::{AudioKind, MediaKind};
use memorious_core::node::Node;
use memorious_core::release::GcBound;
use memorious_core::retention::{Retain, RetentionPolicy};
use memorious_core::Journal;
use tempfile::tempdir;

#[tokio::test]
async fn manual_gc_releases_voice_notes_only_and_the_network_learns_it() {
    let dir = tempdir().unwrap();
    let ja = Journal::init(&dir.path().join("a"), "pw").unwrap();
    let secret = *ja.secret();
    let a = Node::spawn_with_gc_interval(ja, Duration::from_millis(150)).await.unwrap();
    let voice = a.capture_audio(b"voice".to_vec(), AudioKind::Voice).await.unwrap();
    let music = a.capture_audio(b"song".to_vec(), AudioKind::Music).await.unwrap();
    let photo = a.capture_blob(MediaKind::Photo, b"jpeg".to_vec()).await.unwrap();
    let (vh, mh, ph) = (
        voice.blob_hash().unwrap().to_string(),
        music.blob_hash().unwrap().to_string(),
        photo.blob_hash().unwrap().to_string(),
    );

    let report = a.gc_voice(GcBound::Oldest, GcBound::Now).unwrap();
    assert_eq!((report.released, report.already), (1, 0), "only the voice note");
    // Doing it again changes nothing.
    let again = a.gc_voice(GcBound::Oldest, GcBound::Now).unwrap();
    assert_eq!((again.released, again.already), (0, 1));
    assert_eq!(a.journal().released_by_self().unwrap().into_iter().collect::<Vec<_>>(), vec![vh.clone()]);

    // The bytes go at the next GC pass; music and photos stay.
    for _ in 0..60 {
        if !a.has_blob(&vh).await.unwrap() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!a.has_blob(&vh).await.unwrap(), "released voice bytes are dropped");
    assert!(a.has_blob(&mh).await.unwrap());
    assert!(a.has_blob(&ph).await.unwrap());
    // The entry stays.
    assert!(a.journal().list().unwrap().iter().any(|e| e.event_id == voice.event_id));

    // Another peer learns who released it.
    let jb = Journal::init_with_secret(&dir.path().join("b"), secret, "pw").unwrap();
    let b = Node::spawn(jb).await.unwrap();
    b.sync_with(&a.addr()).await.unwrap();
    let map = b.journal().released_map().unwrap();
    assert!(map.get(&vh).unwrap().contains(a.journal().device_id()));
    // ...and does not ask a for what it released: the blob stays missing here rather than being requested.
    assert!(!b.has_blob(&vh).await.unwrap());
    assert!(b.has_blob(&mh).await.unwrap(), "what a still holds is fetched as usual");

    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test]
async fn retention_eviction_is_announced_once() {
    let dir = tempdir().unwrap();
    let ja = Journal::init(&dir.path().join("a"), "pw").unwrap();
    let eager = RetentionPolicy { voice_audio: Retain::AfterDays(0), redacted: Retain::AfterDays(0), ..RetentionPolicy::KEEP_EVERYTHING };
    ja.set_retention_policy(&eager).unwrap();
    let a = Node::spawn(ja).await.unwrap();
    let voice = a.capture_audio(b"voice".to_vec(), AudioKind::Voice).await.unwrap();
    let vh = voice.blob_hash().unwrap().to_string();

    // not transcribed yet: kept, nothing to announce
    assert_eq!(a.journal().announce_retention_releases(memorious_core::store::now_ms() + 1_000).unwrap(), 0);
    a.journal().annotate(&voice.event_id, "words").unwrap();
    let later = memorious_core::store::now_ms() + 60_000;
    assert_eq!(a.journal().announce_retention_releases(later).unwrap(), 1);
    assert!(a.journal().released_by_self().unwrap().contains(&vh));
    // announced once, not on every look
    assert_eq!(a.journal().announce_retention_releases(later).unwrap(), 0);
    let events = a.journal().infra_events("blobs_released").unwrap();
    assert_eq!(events.len(), 1);
    a.shutdown().await;
}

#[tokio::test]
async fn accounting_says_who_has_a_file_and_when_nobody_does() {
    use memorious_core::accounting::{HolderState, Verdict};
    let dir = tempdir().unwrap();
    let jp = Journal::init(&dir.path().join("phone"), "pw").unwrap();
    let secret = *jp.secret();
    let phone = Node::spawn_with_gc_interval(jp, Duration::from_millis(150)).await.unwrap();
    let voice = phone.capture_audio(b"voice".to_vec(), AudioKind::Voice).await.unwrap();
    let vh = voice.blob_hash().unwrap().to_string();

    // a server pulls the file; the phone then clears its voice notes
    let server = Node::spawn(Journal::init_with_secret(&dir.path().join("server"), secret, "pw").unwrap()).await.unwrap();
    server.sync_with(&phone.addr()).await.unwrap();
    assert!(server.has_blob(&vh).await.unwrap());
    phone.gc_voice(GcBound::Oldest, GcBound::Now).unwrap();
    phone.sync_with(&server.addr()).await.unwrap();

    let acct = server.media_accounting().await.unwrap().into_iter().find(|a| a.hash == vh).unwrap();
    assert_eq!(acct.verdict, Verdict::Held, "the server holds it");
    let state = |a: &memorious_core::accounting::BlobAccount, d: &str| a.devices.iter().find(|s| s.device_id == d).unwrap().state;
    assert_eq!(state(&acct, phone.journal().device_id()), HolderState::Released);
    assert_eq!(state(&acct, server.journal().device_id()), HolderState::Has);

    // the server is retired (gone for good): now nobody has the file, on every device that learns of it
    server.journal().retire_device(server.journal().device_id()).unwrap();
    phone.sync_with(&server.addr()).await.unwrap();
    let late = Node::spawn(Journal::init_with_secret(&dir.path().join("late"), secret, "pw").unwrap()).await.unwrap();
    late.sync_with(&phone.addr()).await.unwrap();
    let acct = late.media_accounting().await.unwrap().into_iter().find(|a| a.hash == vh).unwrap();
    assert_eq!(acct.verdict, Verdict::Nowhere, "phone released it, the late device lacks it, the server is retired");
    assert_eq!(state(&acct, late.journal().device_id()), HolderState::Lacks);
    assert_eq!(acct.origin, phone.journal().device_id());

    phone.shutdown().await;
    server.shutdown().await;
    late.shutdown().await;
}
