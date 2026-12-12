use memorious_core::journal::Journal;

/// The trial limit counts captures that are not in the trash (trashing an entry hands its slot back), and nothing else: redactions, annotations and canvas ink are not entries.
#[test]
fn capture_count_counts_captures_only_and_frees_trashed_ones() {
    let dir = tempfile::tempdir().unwrap();
    let j = Journal::init(&dir.path().join("j"), "pw").unwrap();
    assert_eq!(j.capture_count().unwrap(), 0);

    let a = j.capture_text("one").unwrap();
    j.capture_text("two").unwrap();
    j.capture_text("three").unwrap();
    assert_eq!(j.capture_count().unwrap(), 3);

    j.redact(&a.event_id).unwrap();
    assert_eq!(j.capture_count().unwrap(), 2, "a trashed capture frees its slot");

    j.annotate(&a.event_id, "a note on it").unwrap();
    j.ink_append_json("2026-W50", vec![serde_json::json!({"op":"stroke","tool":"pen","size":3,"points":[[0,0],[1,1]]})]).unwrap();
    assert_eq!(j.capture_count().unwrap(), 2, "annotations and ink are not entries");
}
