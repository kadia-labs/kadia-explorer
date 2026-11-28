//! A store killed without closing must reopen without a full repair. Every write saves redb's
//! allocator state (quick-repair, `crate::begin_write`); a full repair walks every page, which
//! took hours on the 83 GB production store (2026-11-28).
//!
//! Each test runs its crash in a child process (this test binary again, with `CHILD` set): the
//! child writes and aborts, so redb's destructor never runs, as after an OOM kill or SIGKILL.
use std::path::Path;
use std::process::Command;
use xp_store::Store;

const CHILD: &str = "XP_STORE_CRASH_CHILD";

fn crash_in_child(test: &str, path: &Path) {
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(CHILD, path)
        .status()
        .unwrap();
    assert!(
        !status.success(),
        "the child must abort, not exit: {status}"
    );
}

/// Opens the file with a repair callback that refuses: `false` means a full repair was due.
fn reopens_without_repair(path: &Path) -> bool {
    match redb::Database::builder()
        .set_repair_callback(|session| session.abort())
        .create(path)
    {
        Ok(_) => true,
        Err(redb::DatabaseError::RepairAborted) => false,
        Err(e) => panic!("unexpected open error: {e}"),
    }
}

#[test]
fn a_store_killed_after_a_commit_reopens_without_repair() {
    if let Some(path) = std::env::var_os(CHILD) {
        let block = xp_wire::decode_block(
            &std::fs::read_to_string(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/blocks/453051.json"
            ))
            .unwrap(),
        )
        .unwrap();
        let store = Store::open(Path::new(&path)).unwrap();
        store
            .seed_for_tests(453050, block.header.parent_id.0)
            .unwrap();
        store.apply_batch(&[block], true).unwrap();
        std::process::abort();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.redb");
    crash_in_child(
        "a_store_killed_after_a_commit_reopens_without_repair",
        &path,
    );
    assert!(reopens_without_repair(&path));
    let store = Store::open(&path).unwrap();
    assert_eq!(store.indexed_height().unwrap(), Some(453051));
}

/// The control: the same crash after a commit made without quick-repair needs a full repair,
/// so the check above is able to fail.
#[test]
fn without_quick_repair_the_same_crash_needs_a_full_repair() {
    if let Some(path) = std::env::var_os(CHILD) {
        let db = redb::Database::create(Path::new(&path)).unwrap();
        let txn = db.begin_write().unwrap();
        txn.open_table(xp_store::tables::META).unwrap();
        txn.commit().unwrap();
        std::process::abort();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.redb");
    crash_in_child(
        "without_quick_repair_the_same_crash_needs_a_full_repair",
        &path,
    );
    assert!(!reopens_without_repair(&path));
}
