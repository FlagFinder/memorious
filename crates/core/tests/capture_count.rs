use memorious_core::journal::Journal;

/// The trial limit counts every capture ever written, including ones later redacted (trashing an entry does not hand the
/// slot back), and nothing else: redactions, annotations and canvas ink are not entries.
#[test]
fn capture_count_counts_captures_only_and_keeps_redacted_ones() {
    let dir = tempfile::tempdir().unwrap();
    let j = Journal::init(&dir.path().join("j"), "pw").unwrap();
    assert_eq!(j.capture_count().unwrap(), 0);

    let a = j.capture_text("one").unwrap();
    j.capture_text("two").unwrap();
    j.capture_text("three").unwrap();
    assert_eq!(j.capture_count().unwrap(), 3);

    j.redact(&a.event_id).unwrap();
    assert_eq!(j.capture_count().unwrap(), 3, "a redacted capture still counts");

    j.annotate(&a.event_id, "a note on it").unwrap();
    j.ink_append_json("2026-W50", vec![serde_json::json!({"op":"stroke","tool":"pen","size":3,"points":[[0,0],[1,1]]})]).unwrap();
    assert_eq!(j.capture_count().unwrap(), 3, "annotations and ink are not entries");
}
