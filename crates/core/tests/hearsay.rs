//! Network awareness: a device learns what it can of peers it has never dialled from the peers it has. With A–B and B–C paired, when
//! B syncs with C and then A syncs with B, A knows how far C has got (at least this far: logs only grow), when it was last heard from,
//! and when it was running — without A and C ever talking.

use memorious_core::store::Heads;
use memorious_core::Journal;
use tempfile::tempdir;

const NOW: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;

fn journal() -> (tempfile::TempDir, Journal) {
    let dir = tempdir().unwrap();
    let j = Journal::init(&dir.path().join("j"), "pw").unwrap();
    (dir, j)
}

/// B has synced with `c` (holding `heads`) at `at`.
fn b_synced_with_c(b: &Journal, heads: &Heads, at: i64) {
    b.record_sync_contact("c", at, None, "ticket").unwrap();
    b.record_peer_holdings("c", heads, None).unwrap();
}

#[test]
fn a_peer_i_never_met_is_known_through_the_one_that_has() {
    let (_da, a) = journal();
    let (_db, b) = journal();
    b.capture_text("one").unwrap();
    let c_heads = b.store.heads().unwrap();
    b_synced_with_c(&b, &c_heads, NOW - 5 * MIN);

    // What B says on its next handshake with A: about C, never about A itself.
    let said = b.hearsay_for("a", "b-self").unwrap();
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].endpoint_id, "c");
    assert!(b.hearsay_for("c", "b-self").unwrap().is_empty(), "nothing to tell C about C");

    a.hear("b", "a-self", &said, NOW).unwrap();
    let h = a.heard("c").unwrap().expect("A has heard of C");
    assert_eq!((h.observed_ms, h.via.as_str()), (NOW - 5 * MIN, "b"));
    assert_eq!(a.peer_holdings("c").unwrap().heads, Some(c_heads), "C's holdings show up for A without contact");
}

#[test]
fn hearsay_passes_along_and_never_comes_back_about_the_listener_or_myself() {
    let (_da, a) = journal();
    let (_db, b) = journal();
    let (_dc, c) = journal();
    // D ← C ← B: C heard of D from nobody directly; B hears it from C and tells A.
    c.record_sync_contact("d", NOW - 10 * MIN, None, "ticket").unwrap();
    c.record_peer_holdings("d", &Heads::new(), None).unwrap();
    let from_c = c.hearsay_for("b", "c-self").unwrap();
    b.hear("c", "b-self", &from_c, NOW).unwrap();
    let from_b = b.hearsay_for("a", "b-self").unwrap();
    assert!(from_b.iter().any(|r| r.endpoint_id == "d"), "second-hand news travels a second hop");
    a.hear("b", "a-self", &from_b, NOW).unwrap();
    assert_eq!(a.heard("d").unwrap().unwrap().observed_ms, NOW - 10 * MIN, "the time D was last seen is kept, not the time it was passed on");

    // A rumour about the listener itself, or an echo of it, is ignored.
    a.hear("b", "a-self", &[memorious_core::hearsay::Rumor::new("a-self", NOW, Heads::new())], NOW).unwrap();
    assert!(a.heard("a-self").unwrap().is_none());
}

#[test]
fn newer_news_wins_but_what_a_peer_held_is_never_forgotten() {
    let (_da, a) = journal();
    let (_db, b) = journal();
    b.capture_text("one").unwrap();
    let early = b.store.heads().unwrap();
    b_synced_with_c(&b, &early, NOW - 30 * MIN);
    a.hear("b", "a-self", &b.hearsay_for("a", "b-self").unwrap(), NOW).unwrap();

    b.capture_text("two").unwrap();
    let later = b.store.heads().unwrap();
    b_synced_with_c(&b, &later, NOW - 2 * MIN);
    a.hear("b", "a-self", &b.hearsay_for("a", "b-self").unwrap(), NOW).unwrap();
    assert_eq!(a.peer_holdings("c").unwrap().heads, Some(later.clone()));
    assert_eq!(a.heard("c").unwrap().unwrap().observed_ms, NOW - 2 * MIN);

    // A stale retelling (older observation, fewer events) changes nothing.
    let stale = memorious_core::hearsay::Rumor::new("c", NOW - 60 * MIN, early);
    a.hear("x", "a-self", &[stale], NOW).unwrap();
    assert_eq!(a.peer_holdings("c").unwrap().heads, Some(later));
    assert_eq!(a.heard("c").unwrap().unwrap().observed_ms, NOW - 2 * MIN);
}

#[test]
fn my_own_contact_is_not_displaced_by_older_hearsay() {
    let (_da, a) = journal();
    a.capture_text("one").unwrap();
    let mine = a.store.heads().unwrap();
    a.record_sync_contact("c", NOW - MIN, None, "ticket").unwrap();
    a.record_peer_holdings("c", &mine, None).unwrap();
    let old = memorious_core::hearsay::Rumor::new("c", NOW - 90 * MIN, Heads::new());
    a.hear("b", "a-self", &[old], NOW).unwrap();
    assert!(a.hearsay_for("zzz", "a-self").unwrap().iter().any(|r| r.endpoint_id == "c" && r.observed_ms == NOW - MIN), "I pass on my fresher first-hand view");
    assert_eq!(a.peer_holdings("c").unwrap().heads, Some(mine));
}

#[test]
fn removing_a_peer_forgets_what_was_heard_of_it() {
    let (_da, a) = journal();
    a.hear("b", "a-self", &[memorious_core::hearsay::Rumor::new("c", NOW, Heads::new())], NOW).unwrap();
    assert!(a.heard("c").unwrap().is_some());
    a.remove_peer("c").unwrap();
    assert!(a.heard("c").unwrap().is_none());
}

use memorious_core::node::Node;

/// The whole path over real connections: A and C never talk, yet A sees C's progress after B has been synced with both.
#[tokio::test]
async fn a_learns_c_through_b_over_real_syncs() {
    let dir = tempdir().unwrap();
    let ja = Journal::init(&dir.path().join("a"), "pw").unwrap();
    let secret = ja.secret();
    let a = Node::spawn(ja).await.unwrap();
    let b = Node::spawn(Journal::init_with_secret(&dir.path().join("b"), secret, "pw").unwrap()).await.unwrap();
    let c = Node::spawn(Journal::init_with_secret(&dir.path().join("c"), secret, "pw").unwrap()).await.unwrap();
    let c_id = c.endpoint().id().to_string();

    // C writes, then B–C sync, then A–B sync. A never dials C.
    c.journal().capture_text("from c").unwrap();
    c.journal().capture_text("from c, two").unwrap();
    b.sync_events_with(&c.addr()).await.unwrap();
    let c_total = c.journal().events_total().unwrap();
    a.sync_events_with(&b.addr()).await.unwrap();

    let seen = a.peers().await.unwrap().into_iter().find(|p| p.endpoint_id == c_id).expect("A lists C");
    assert!(seen.heard_ms.is_some(), "A heard of C");
    assert_eq!(seen.heard_via.as_deref(), Some(b.endpoint().id().to_string().as_str()));
    assert!(seen.events_held.unwrap() >= 2, "A knows C holds its two captures: {seen:?}");
    assert!(seen.last_ok_ms == 0, "yet A has never synced with C");
    assert_eq!(seen.events_missing.map(|m| m < c_total), Some(true));

    // and the news moves on when C does: C writes more, B syncs with C again, A with B again
    c.journal().capture_text("from c, three").unwrap();
    b.sync_events_with(&c.addr()).await.unwrap();
    a.sync_events_with(&b.addr()).await.unwrap();
    let again = a.peers().await.unwrap().into_iter().find(|p| p.endpoint_id == c_id).unwrap();
    assert!(again.events_held > seen.events_held, "newer news replaced older");

    a.shutdown().await;
    b.shutdown().await;
    c.shutdown().await;
}
