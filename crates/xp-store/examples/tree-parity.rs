//! Offline check that every stored tree row equals what this build would record for the same
//! tree (`TreeRow::derive`). A row is written once, when its tree is first seen, and never
//! revised, so a build that derives template hashes, addresses or kinds differently must not
//! take over a store until this reports which rows it would disagree with.
//!
//! Each differing row carries a `class`:
//! - `fallback_now_parses`: the stored row is the fallback an earlier build wrote for a tree it
//!   could not parse (zero template hash, the tree's hex as address, kind Other), and this
//!   build parses the tree. ergo-lib 0.x stops at ErgoTree v2; the node's crates read v3.
//! - `noncanonical`: the tree parses, the kind agrees, and only the template hash and/or the
//!   address differ: a tree encoded non-canonically, which ergo-lib re-serialised first.
//! - `unexplained`: anything else, including a stored parse this build cannot repeat.
//!
//! ```sh
//! cargo build -p xp-store --release --example tree-parity
//! ./target/release/examples/tree-parity /explicit/offline/store.redb > tree-parity.jsonl
//! ```
//!
//! Stop the owner first: the store is opened read-only under an exclusive lock. Output is
//! JSONL (a `start` record, one `diff` record per differing row in key order, a `summary`),
//! progress goes to stderr. Exit 0: every row matches. 1: rows differ. 2: could not complete.
//!
//! The table is read by parallel readers, one key range (first key byte) at a time: a single
//! reader waits for each random page read in turn, about 1,000 reads/s on the production
//! volume, against about 8,000/s with eight in flight (2026-11-28).
use redb::ReadableTableMetadata;
use serde_json::json;
use std::{
    collections::BTreeMap,
    io::Write,
    ops::Bound,
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use xp_store::{rows::TreeRow, tables::*};
#[path = "support/read_only.rs"]
mod read_only;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Tree parsing recurses once per nesting level; see bin/explorer THREAD_STACK.
const WORKER_STACK: usize = 8 * 1024 * 1024;
/// Readers in flight; the production volume stops scaling at about eight.
const READERS: usize = 16;
/// Key ranges, by first key byte; tree hashes spread evenly over them.
const RANGES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    FallbackNowParses,
    Noncanonical,
    Unexplained,
}

impl Class {
    fn name(self) -> &'static str {
        match self {
            Class::FallbackNowParses => "fallback_now_parses",
            Class::Noncanonical => "noncanonical",
            Class::Unexplained => "unexplained",
        }
    }
}

/// The row an earlier build stored for a tree it could not parse.
fn is_fallback(row: &TreeRow) -> bool {
    row.template_hash == [0; 32]
        && row.kind == xp_wire::TreeKind::Other as u8
        && row.address == hex::encode(&row.tree_bytes)
}

fn classify(stored: &TreeRow, parsed: bool, fields: &[&str]) -> Class {
    if !parsed || fields.contains(&"key") {
        Class::Unexplained
    } else if is_fallback(stored) {
        Class::FallbackNowParses
    } else if fields
        .iter()
        .all(|f| matches!(*f, "template_hash" | "address"))
    {
        Class::Noncanonical
    } else {
        Class::Unexplained
    }
}

#[derive(Default)]
struct Tally {
    rows: u64,
    matching: u64,
    unparsed: u64,
    template_hash: u64,
    address: u64,
    kind: u64,
    key: u64,
    fallback_now_parses: u64,
    noncanonical: u64,
    unexplained: u64,
    /// `fallback_now_parses` rows by tree header byte (0x1b is ErgoTree v3 with size).
    fallback_headers: BTreeMap<String, u64>,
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
        self.fallback_now_parses += other.fallback_now_parses;
        self.noncanonical += other.noncanonical;
        self.unexplained += other.unexplained;
        for (header, n) in other.fallback_headers {
            *self.fallback_headers.entry(header).or_default() += n;
        }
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
        return Ok(());
    }
    let class = classify(&stored, parsed, &fields);
    let header = stored
        .tree_bytes
        .first()
        .map_or_else(String::new, |b| format!("{b:02x}"));
    match class {
        Class::FallbackNowParses => {
            tally.fallback_now_parses += 1;
            *tally.fallback_headers.entry(header.clone()).or_default() += 1;
        }
        Class::Noncanonical => tally.noncanonical += 1,
        Class::Unexplained => tally.unexplained += 1,
    }
    tally.diffs.push((
        key,
        json!({
            "type": "diff",
            "tree": hex::encode(key),
            "class": class.name(),
            "fields": fields,
            "parsed": parsed,
            "header": header,
            "tree_len": stored.tree_bytes.len(),
            "stored": side(&stored),
            "derived": side(&derived),
        }),
    ));
    Ok(())
}

fn line(out: &mut impl Write, value: serde_json::Value) -> Result<()> {
    serde_json::to_writer(&mut *out, &value)?;
    writeln!(out)?;
    Ok(())
}

/// Checks every row whose key starts with one byte.
fn check_range(
    db: &redb::Database,
    range: usize,
    read: &AtomicU64,
    failed: &AtomicBool,
    tally: &mut Tally,
) -> std::result::Result<(), String> {
    let e = |e: &dyn std::fmt::Display| format!("range {range:02x}: {e}");
    let snap = db.begin_read().map_err(|x| e(&x))?;
    let trees = snap.open_table(ERGO_TREES).map_err(|x| e(&x))?;
    let low = [range as u8];
    let high;
    let upper = if range + 1 == RANGES {
        Bound::Unbounded
    } else {
        high = [range as u8 + 1];
        Bound::Excluded(&high[..])
    };
    for entry in trees
        .range::<&[u8]>((Bound::Included(&low[..]), upper))
        .map_err(|x| e(&x))?
    {
        if failed.load(Ordering::Relaxed) {
            return Ok(());
        }
        let (k, v) = entry.map_err(|x| e(&x))?;
        let key: [u8; 32] = k
            .value()
            .try_into()
            .map_err(|_| e(&format!("key of {} bytes", k.value().len())))?;
        check(key, v.value(), tally)?;
        read.fetch_add(1, Ordering::Relaxed);
    }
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
    let total = snap.open_table(ERGO_TREES)?.len()?;
    line(
        out,
        json!({"type": "start", "indexed_height": number(META_INDEXED_HEIGHT)?, "rows": total}),
    )?;

    // Nothing writes a quiesced store, so every reader's snapshot is this one.
    let next = AtomicUsize::new(0);
    let read = AtomicU64::new(0);
    let failed = AtomicBool::new(false);
    let mut tally = std::thread::scope(|scope| -> Result<Tally> {
        let handles = (0..READERS)
            .map(|_| {
                std::thread::Builder::new()
                    .stack_size(WORKER_STACK)
                    .spawn_scoped(scope, || -> std::result::Result<Tally, String> {
                        let mut tally = Tally::default();
                        loop {
                            let range = next.fetch_add(1, Ordering::Relaxed);
                            if range >= RANGES || failed.load(Ordering::Relaxed) {
                                return Ok(tally);
                            }
                            if let Err(error) = check_range(&db, range, &read, &failed, &mut tally)
                            {
                                failed.store(true, Ordering::Relaxed);
                                return Err(error);
                            }
                        }
                    })
            })
            .collect::<std::io::Result<Vec<_>>>()?;
        let mut last = Instant::now();
        while !handles.iter().all(|h| h.is_finished()) {
            std::thread::sleep(Duration::from_millis(200));
            if last.elapsed() >= Duration::from_secs(5) {
                eprintln!(
                    "{}/{total} rows read, {:.0}s",
                    read.load(Ordering::Relaxed),
                    started.elapsed().as_secs_f64()
                );
                last = Instant::now();
            }
        }
        let mut tally = Tally::default();
        let mut first_error = None;
        for handle in handles {
            match handle.join().map_err(|_| "reader panicked")? {
                Ok(part) => tally.merge(part),
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error.into()),
            None => Ok(tally),
        }
    })?;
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
            "by_class": {
                "fallback_now_parses": tally.fallback_now_parses,
                "noncanonical": tally.noncanonical,
                "unexplained": tally.unexplained,
            },
            "fallback_now_parses_by_header": tally.fallback_headers,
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
    use redb::{Database, ReadableTable};
    use xp_store::Store;

    const P2PK: &str = "0008cd03a5b9ae24950ee854694a9832914324a6b69121fcd468bcc7c4023b5874f353cf";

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
        assert_eq!(diff["class"], "noncanonical");
        let summary = lines.last().unwrap();
        assert_eq!(summary["differing"], 1);
        assert_eq!(summary["by_field"]["template_hash"], 1);
        assert_eq!(summary["by_field"]["kind"], 0);
        assert_eq!(summary["by_class"]["noncanonical"], 1);
        assert_eq!(summary["by_class"]["unexplained"], 0);
    }

    fn put_rows(path: &Path, rows: &[([u8; 32], TreeRow)]) {
        let db = Database::open(path).unwrap();
        let tx = db.begin_write().unwrap();
        {
            let mut table = tx.open_table(ERGO_TREES).unwrap();
            for (key, row) in rows {
                table
                    .insert(key.as_slice(), row.encode().as_slice())
                    .unwrap();
            }
        }
        tx.commit().unwrap();
    }

    /// The row the production store holds for an ErgoTree v3 output (height 1926708): the
    /// fallback ergo-lib builds wrote, which the node's crates now parse.
    #[test]
    fn a_stored_fallback_the_node_now_parses_is_its_own_class() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.redb");
        fixture_store(&path);
        let fixture: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/boxes/a0be8c3f284aa97eeadeabb4673c7155a447f465c2504e2a2e031fa2c547fcad.json"
            ))
            .unwrap(),
        )
        .unwrap();
        let tree = hex::decode(fixture["ergoTree"].as_str().unwrap()).unwrap();
        let key = xp_wire::tree::blake2b256(&tree);
        let fallback = TreeRow {
            address: hex::encode(&tree),
            tree_bytes: tree,
            template_hash: [0; 32],
            kind: xp_wire::TreeKind::Other as u8,
        };
        assert!(is_fallback(&fallback));
        put_rows(&path, &[(key, fallback)]);
        let (code, lines) = output(&path);
        assert_eq!(code, 1);
        let diff = &lines[1];
        assert_eq!(diff["tree"], hex::encode(key));
        assert_eq!(diff["class"], "fallback_now_parses");
        assert_eq!(diff["header"], "1b");
        assert_eq!(diff["fields"], json!(["template_hash", "address", "kind"]));
        assert_eq!(diff["derived"]["kind"], xp_wire::TreeKind::P2s as u8);
        let summary = lines.last().unwrap();
        assert_eq!(summary["by_class"]["fallback_now_parses"], 1);
        assert_eq!(summary["by_class"]["unexplained"], 0);
        assert_eq!(summary["fallback_now_parses_by_header"], json!({"1b": 1}));
    }

    /// A stored parse this build cannot repeat, and rows filed under a key that is not their
    /// tree's hash (at both ends of the key space, so the first and last ranges are read).
    #[test]
    fn differences_outside_the_known_classes_are_unexplained() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.redb");
        fixture_store(&path);
        let unparseable = vec![0x00];
        assert!(!TreeRow::derive(&unparseable).1);
        let stored_parse = TreeRow {
            address: "9fAlice".into(),
            tree_bytes: unparseable.clone(),
            template_hash: [5; 32],
            kind: xp_wire::TreeKind::P2s as u8,
        };
        let (any_tree, _) = TreeRow::derive(&hex::decode(P2PK).unwrap());
        put_rows(
            &path,
            &[
                (xp_wire::tree::blake2b256(&unparseable), stored_parse),
                ([0x00; 32], any_tree.clone()),
                ([0xff; 32], any_tree),
            ],
        );
        let (code, lines) = output(&path);
        assert_eq!(code, 1);
        let diffs: Vec<_> = lines.iter().filter(|l| l["type"] == "diff").collect();
        assert_eq!(diffs.len(), 3);
        assert!(
            diffs.iter().all(|d| d["class"] == "unexplained"),
            "{diffs:?}"
        );
        assert_eq!(diffs[0]["tree"], hex::encode([0x00; 32]), "key order");
        assert_eq!(diffs[2]["tree"], hex::encode([0xff; 32]), "key order");
        let summary = lines.last().unwrap();
        assert_eq!(summary["by_class"]["unexplained"], 3);
        assert_eq!(summary["by_field"]["key"], 2);
        assert_eq!(summary["unparsed_rows"], 1);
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
