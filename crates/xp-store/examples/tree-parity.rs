//! Offline check that every stored tree row equals what this build would record for the same
//! tree (`TreeRow::derive`). A row is written once, when its tree is first seen, and never
//! revised, so a build that derives template hashes, addresses or kinds differently must not
//! take over a store until this reports which rows it would disagree with.
//!
//! ```sh
//! cargo build -p xp-store --release --example tree-parity
//! ./target/release/examples/tree-parity /explicit/offline/store.redb > tree-parity.jsonl
//! ```
//!
//! Stop the owner first: the store is opened read-only under an exclusive lock. Output is
//! JSONL (a `start` record, one `diff` record per differing row in key order, a `summary`),
//! progress goes to stderr. Exit 0: every row matches. 1: rows differ. 2: could not complete.
use redb::{ReadableTable, ReadableTableMetadata};
use serde_json::json;
use std::{
    io::Write,
    path::Path,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use xp_store::{rows::TreeRow, tables::*};
#[path = "support/read_only.rs"]
mod read_only;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const BATCH: usize = 4096;
/// Tree parsing recurses once per nesting level; see bin/explorer THREAD_STACK.
const WORKER_STACK: usize = 8 * 1024 * 1024;

#[derive(Default)]
struct Tally {
    rows: u64,
    matching: u64,
    unparsed: u64,
    template_hash: u64,
    address: u64,
    kind: u64,
    key: u64,
    diffs: Vec<([u8; 32], serde_json::Value)>,
}

impl Tally {
    fn merge(&mut self, other: Tally) {
        self.rows += other.rows;
        self.matching += other.matching;
        self.unparsed += other.unparsed;
        self.template_hash += other.template_hash;
        self.address += other.address;
        self.kind += other.kind;
        self.key += other.key;
        self.diffs.extend(other.diffs);
    }
}

fn side(row: &TreeRow) -> serde_json::Value {
    json!({
        "template_hash": hex::encode(row.template_hash),
        "kind": row.kind,
        "address_len": row.address.len(),
        "address_prefix": row.address.chars().take(16).collect::<String>(),
    })
}

/// Compares one stored row with the row this build derives from the same tree bytes.
fn check(key: [u8; 32], value: &[u8], tally: &mut Tally) -> std::result::Result<(), String> {
    let stored = TreeRow::decode(value).map_err(|e| format!("{}: {e}", hex::encode(key)))?;
    let (derived, parsed) = TreeRow::derive(&stored.tree_bytes);
    tally.rows += 1;
    if !parsed {
        tally.unparsed += 1;
    }
    let mut fields = Vec::new();
    if xp_wire::tree::blake2b256(&stored.tree_bytes) != key {
        tally.key += 1;
        fields.push("key");
    }
    if stored.template_hash != derived.template_hash {
        tally.template_hash += 1;
        fields.push("template_hash");
    }
    if stored.address != derived.address {
        tally.address += 1;
        fields.push("address");
    }
    if stored.kind != derived.kind {
        tally.kind += 1;
        fields.push("kind");
    }
    if fields.is_empty() {
        tally.matching += 1;
    } else {
        tally.diffs.push((
            key,
            json!({
                "type": "diff",
                "tree": hex::encode(key),
                "fields": fields,
                "parsed": parsed,
                "tree_len": stored.tree_bytes.len(),
                "stored": side(&stored),
                "derived": side(&derived),
            }),
        ));
    }
    Ok(())
}

fn line(out: &mut impl Write, value: serde_json::Value) -> Result<()> {
    serde_json::to_writer(&mut *out, &value)?;
    writeln!(out)?;
    Ok(())
}

fn scan(path: &Path, out: &mut impl Write) -> Result<u8> {
    let started = Instant::now();
    eprintln!("Opening quiesced store read-only");
    let db = read_only::open_source(path)?;
    let snap = db.begin_read()?;
    let meta = snap.open_table(META)?;
    let number = |key: &[u8]| -> Result<Option<u32>> {
        Ok(match meta.get(key)? {
            Some(v) => Some(u32::from_be_bytes(v.value().try_into()?)),
            None => None,
        })
    };
    if number(META_SCHEMA)? != Some(SCHEMA_VERSION) {
        return Err("schema version mismatch".into());
    }
    let trees = snap.open_table(ERGO_TREES)?;
    let total = trees.len()?;
    line(
        out,
        json!({"type": "start", "indexed_height": number(META_INDEXED_HEIGHT)?, "rows": total}),
    )?;

    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    let (send, recv) = mpsc::sync_channel::<Vec<([u8; 32], Vec<u8>)>>(workers * 2);
    let recv = Arc::new(Mutex::new(recv));
    let handles: Vec<_> = (0..workers)
        .map(|_| {
            let recv = Arc::clone(&recv);
            std::thread::Builder::new().stack_size(WORKER_STACK).spawn(
                move || -> std::result::Result<Tally, String> {
                    let mut tally = Tally::default();
                    loop {
                        let batch = match recv.lock().unwrap().recv() {
                            Ok(batch) => batch,
                            Err(_) => return Ok(tally),
                        };
                        for (key, value) in batch {
                            check(key, &value, &mut tally)?;
                        }
                    }
                },
            )
        })
        .collect::<std::io::Result<_>>()?;

    let mut read = 0u64;
    let mut last = Instant::now();
    let mut batch = Vec::with_capacity(BATCH);
    for entry in trees.iter()? {
        let (k, v) = entry?;
        let key: [u8; 32] = k.value().try_into()?;
        batch.push((key, v.value().to_vec()));
        read += 1;
        if batch.len() == BATCH && send.send(std::mem::take(&mut batch)).is_err() {
            break; // a worker failed; its error is reported below
        }
        if last.elapsed() >= Duration::from_secs(5) {
            eprintln!(
                "{read}/{total} rows read, {:.0}s",
                started.elapsed().as_secs_f64()
            );
            last = Instant::now();
        }
    }
    if !batch.is_empty() {
        let _ = send.send(batch);
    }
    drop(send);
    let mut tally = Tally::default();
    for handle in handles {
        tally.merge(handle.join().map_err(|_| "worker panicked")??);
    }
    if tally.rows != total {
        return Err(format!("checked {} of {total} rows", tally.rows).into());
    }
    tally.diffs.sort_by_key(|(key, _)| *key);
    for (_, diff) in std::mem::take(&mut tally.diffs) {
        line(out, diff)?;
    }
    let differing = tally.rows - tally.matching;
    line(
        out,
        json!({
            "type": "summary",
            "scan_complete": true,
            "rows": tally.rows,
            "matching": tally.matching,
            "differing": differing,
            "by_field": {
                "template_hash": tally.template_hash,
                "address": tally.address,
                "kind": tally.kind,
                "key": tally.key,
            },
            "unparsed_rows": tally.unparsed,
            "elapsed_s": started.elapsed().as_secs(),
        }),
    )?;
    out.flush()?;
    Ok(if differing == 0 { 0 } else { 1 })
}

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let mut out = std::io::stdout().lock();
    let result = if args.len() == 1 {
        scan(Path::new(&args[0]), &mut out)
    } else {
        Err("usage: tree-parity <quiesced-store-path>".into())
    };
    match result {
        Ok(code) => code.into(),
        Err(error) => {
            eprintln!("tree parity could not complete: {error}");
            let _ = line(
                &mut out,
                json!({"type": "incomplete", "scan_complete": false, "error": error.to_string()}),
            );
            2.into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use redb::Database;
    use xp_store::Store;

    fn fixture_store(path: &Path) {
        let block = xp_wire::decode_block(
            &std::fs::read_to_string(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/blocks/1702686.json"
            ))
            .unwrap(),
        )
        .unwrap();
        let store = Store::open(path).unwrap();
        store
            .seed_for_tests(1702685, block.header.parent_id.0)
            .unwrap();
        store.apply_batch(&[block], true).unwrap();
    }

    fn output(path: &Path) -> (u8, Vec<serde_json::Value>) {
        let mut out = Vec::new();
        let code = scan(path, &mut out).unwrap();
        let lines = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        (code, lines)
    }

    #[test]
    fn rows_written_by_this_build_all_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.redb");
        fixture_store(&path);
        let (code, lines) = output(&path);
        let summary = lines.last().unwrap();
        assert_eq!(code, 0, "{summary}");
        assert_eq!(summary["scan_complete"], true);
        assert!(summary["rows"].as_u64().unwrap() > 1);
        assert_eq!(summary["rows"], summary["matching"]);
        assert_eq!(lines.len(), 2, "start and summary only");
    }

    #[test]
    fn a_row_written_with_other_values_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.redb");
        fixture_store(&path);
        // Rewrite one row the way an earlier build could have: other template and address.
        let key = {
            let db = Database::open(&path).unwrap();
            let tx = db.begin_write().unwrap();
            let key = {
                let mut table = tx.open_table(ERGO_TREES).unwrap();
                let (key, mut row) = {
                    let (k, v) = table.iter().unwrap().next().unwrap().unwrap();
                    (k.value().to_vec(), TreeRow::decode(v.value()).unwrap())
                };
                row.template_hash = [9; 32];
                row.address = "3Exx4nCcyHmF".into();
                table
                    .insert(key.as_slice(), row.encode().as_slice())
                    .unwrap();
                key
            };
            tx.commit().unwrap();
            key
        };
        let (code, lines) = output(&path);
        assert_eq!(code, 1);
        let diff = &lines[1];
        assert_eq!(diff["type"], "diff");
        assert_eq!(diff["tree"], hex::encode(&key));
        assert_eq!(diff["fields"], json!(["template_hash", "address"]));
        let summary = lines.last().unwrap();
        assert_eq!(summary["differing"], 1);
        assert_eq!(summary["by_field"]["template_hash"], 1);
        assert_eq!(summary["by_field"]["kind"], 0);
    }

    #[test]
    fn a_running_owner_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.redb");
        fixture_store(&path);
        let _owner = Store::open(&path).unwrap();
        assert!(scan(&path, &mut Vec::new()).is_err());
    }
}
