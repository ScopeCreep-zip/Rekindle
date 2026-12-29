use super::*;

#[test]
fn an_epoch_reads_back_and_a_new_root_has_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("host-epoch");
    assert_eq!(load(&path).unwrap(), None);
    let epoch = Epoch::restored(1_800_000_000_000);
    store(&path, epoch).unwrap();
    assert_eq!(load(&path).unwrap(), Some(epoch));
}

/// Read as "none", a damaged file would let an epoch be given out twice.
#[test]
fn a_damaged_file_is_an_error_and_not_a_new_root() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("host-epoch");
    for damaged in ["", "yesterday", "-1"] {
        std::fs::write(&path, damaged).unwrap();
        let read = load(&path);
        assert!(
            matches!(read, Err(HostEpochError::Malformed(_))),
            "{damaged:?}: {read:?}"
        );
    }
}
