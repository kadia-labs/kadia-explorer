//! Network binding: the network a store was created for is recorded in its meta table and
//! compared against the configured network at every open, so a database of one chain can
//! never be opened by a process configured for the other. Stores written before network
//! metadata existed are mainnet stores: they open as mainnet (writing nothing) and are
//! refused as testnet.

use redb::{Database, ReadableTable};
use xp_store::{tables::*, Store, StoreError};
use xp_types::Network;

fn open(path: &std::path::Path, network: Network) -> Result<Store, StoreError> {
    Store::open_with_network(path, None, network)
}

/// `unwrap_err` needs `Store: Debug`; this refuses a successful open instead.
fn refusal(result: Result<Store, StoreError>) -> StoreError {
    match result {
        Ok(_) => panic!("expected the open to be refused"),
        Err(e) => e,
    }
}

#[test]
fn fresh_store_records_its_network_and_refuses_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("testnet.redb");
    {
        let s = open(&path, Network::Testnet).unwrap();
        assert_eq!(s.network(), Network::Testnet);
    }
    // The tag is on disk: reopening as testnet works, as mainnet is refused.
    let s = open(&path, Network::Testnet).unwrap();
    assert_eq!(s.network(), Network::Testnet);
    drop(s);
    let err = refusal(open(&path, Network::Mainnet));
    assert!(
        matches!(
            &err,
            StoreError::NetworkMismatch {
                stored: "testnet",
                configured: "mainnet"
            }
        ),
        "unexpected error: {err}"
    );

    // The mirror image: a mainnet store refuses testnet.
    let path = dir.path().join("mainnet.redb");
    {
        let s = open(&path, Network::Mainnet).unwrap();
        assert_eq!(s.network(), Network::Mainnet);
    }
    let err = refusal(open(&path, Network::Testnet));
    assert!(
        matches!(
            &err,
            StoreError::NetworkMismatch {
                stored: "mainnet",
                configured: "testnet"
            }
        ),
        "unexpected error: {err}"
    );
}

#[test]
fn legacy_open_writes_nothing_and_stays_mainnet_only() {
    // A store written before network metadata existed: the table layout and the schema
    // version key, nothing else — exactly the old `Store::open` footprint minus the
    // network key. Build it with redb directly.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.redb");
    {
        let db = Database::create(&path).unwrap();
        let txn = db.begin_write().unwrap();
        for t in ALL {
            txn.open_table(t).unwrap();
        }
        {
            let mut meta = txn.open_table(META).unwrap();
            meta.insert(
                META_SCHEMA,
                xp_store::keys::k_u32(SCHEMA_VERSION).as_slice(),
            )
            .unwrap();
            assert!(meta.get(META_NETWORK).unwrap().is_none());
        }
        txn.commit().unwrap();
    }
    // It opens as mainnet, and the open writes nothing: the network key stays absent.
    let s = open(&path, Network::Mainnet).unwrap();
    assert_eq!(s.network(), Network::Mainnet);
    let txn = s.begin_read().unwrap();
    let meta = txn.open_table(META).unwrap();
    assert!(
        meta.get(META_NETWORK).unwrap().is_none(),
        "a legacy mainnet open must not write the network key"
    );
    // redb table handles are owned: `meta` must go before `txn`, or the database
    // lock outlives the drop and the next open sees "Database already open".
    drop(meta);
    drop(txn);
    drop(s);
    // …and it refuses testnet, naming the configured network.
    let err = refusal(open(&path, Network::Testnet));
    assert!(
        matches!(
            &err,
            StoreError::LegacyStoreNeedsMainnet {
                configured: "testnet"
            }
        ),
        "unexpected error: {err}"
    );
    // The refused open also wrote nothing.
    let s = open(&path, Network::Mainnet).unwrap();
    let txn = s.begin_read().unwrap();
    let meta = txn.open_table(META).unwrap();
    assert!(meta.get(META_NETWORK).unwrap().is_none());
    drop(meta);
    drop(txn);
    drop(s);
}

#[test]
fn a_corrupt_network_tag_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("corrupt.redb");
    {
        let s = open(&path, Network::Testnet).unwrap();
        drop(s);
    }
    // Overwrite the tag with a byte no network names.
    {
        let db = Database::create(&path).unwrap();
        let txn = db.begin_write().unwrap();
        {
            let mut meta = txn.open_table(META).unwrap();
            meta.insert(META_NETWORK, &[7u8][..]).unwrap();
        }
        txn.commit().unwrap();
    }
    let err = refusal(open(&path, Network::Testnet));
    assert!(
        matches!(&err, StoreError::Corrupt("bad network tag")),
        "unexpected error: {err}"
    );
}

#[test]
fn the_legacy_open_signature_stays_mainnet() {
    // `Store::open` and `Store::open_with_register_index_ceiling` keep their signatures and
    // mean mainnet, so existing call sites and configs are untouched by this change.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy-api.redb");
    let s = Store::open(&path).unwrap();
    assert_eq!(s.network(), Network::Mainnet);
    drop(s);
    let s = Store::open_with_register_index_ceiling(&path, None).unwrap();
    assert_eq!(s.network(), Network::Mainnet);
    drop(s);
    assert!(matches!(
        open(&path, Network::Testnet),
        Err(StoreError::NetworkMismatch { .. })
    ));
}
