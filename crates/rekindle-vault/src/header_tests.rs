use super::*;

fn fresh() -> VaultHeader {
    let made = VaultHeader::create(rekindle_test_fixtures::PASSPHRASE).unwrap();
    let mut header = made.header;
    header
        .add_factor(
            FactorId::SshKey([1; 32]),
            &[2; 64],
            &made.master,
            &made.sealing,
        )
        .unwrap();
    header
}

#[test]
fn a_header_round_trips_and_garbage_is_refused() {
    let header = fresh();
    let bytes = header.encode();
    assert_eq!(VaultHeader::decode(&bytes).unwrap(), header);
    assert!(VaultHeader::decode(&[0u8; 300]).is_err());
    for cut in [0, 4, 5, 10, bytes.len() - 1] {
        assert!(VaultHeader::decode(&bytes[..cut]).is_err(), "cut at {cut}");
    }
}

#[test]
fn a_header_is_never_replaced() {
    let dir = tempfile::TempDir::new().unwrap();
    let vault = dir.path().join("a.vault");
    assert!(matches!(read(&vault), Err(VaultError::HeaderMissing)));
    let header = fresh();
    write_new(&vault, &header).unwrap();
    assert!(matches!(
        write_new(&vault, &header),
        Err(VaultError::AlreadyExists)
    ));
}
