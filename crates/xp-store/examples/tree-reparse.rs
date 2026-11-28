//! Rewrites the tree rows `tree-parity` reported as `fallback_now_parses`, with their boxes'
//! template keys, counts and undo entries (`Store::reparse_fallback_trees`).
//!
//! ```sh
//! ./tree-parity /explicit/offline/store.redb > tree-parity.jsonl
//! ./tree-reparse /explicit/offline/store.redb tree-parity.jsonl           # dry run
//! ./tree-reparse /explicit/offline/store.redb tree-parity.jsonl --apply
//! ```
//!
//! Stop the owner first: the store is opened for writing, which fails while it runs. The
//! parity output must describe the store as it stands, so its indexed height must match.
//! Without `--apply` the work is done in a transaction that is then aborted. Output: one
//! JSON line. Exit 0: done (or nothing to do). 2: refused or failed, and nothing changed.
use serde_json::json;
use std::path::Path;
use xp_store::Store;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Tree parsing recurses once per nesting level; see bin/explorer THREAD_STACK.
const STACK: usize = 8 * 1024 * 1024;

/// The trees a complete `tree-parity` run classed `fallback_now_parses`, and the indexed
/// height it saw.
fn listed_trees(parity: &str) -> Result<(u64, Vec<[u8; 32]>)> {
    let lines: Vec<serde_json::Value> = parity
        .lines()
        .map(serde_json::from_str)
        .collect::<std::result::Result<_, _>>()?;
    let start = lines.first().filter(|l| l["type"] == "start");
    let height = start
        .and_then(|l| l["indexed_height"].as_u64())
        .ok_or("tree-parity output has no start record with an indexed height")?;
    let summary = lines.last().filter(|l| l["type"] == "summary");
    if summary.is_none_or(|s| s["scan_complete"] != true) {
        return Err("tree-parity output is not a complete scan".into());
    }
    let mut trees = Vec::new();
    for l in &lines {
        if l["type"] == "diff" && l["class"] == "fallback_now_parses" {
            let hex = l["tree"].as_str().ok_or("diff without a tree")?;
            trees
                .push(<[u8; 32]>::try_from(hex::decode(hex)?).map_err(|_| "tree is not 32 bytes")?);
        }
    }
    Ok((height, trees))
}

fn run(store: &Path, parity: &Path, apply: bool) -> Result<serde_json::Value> {
    let (height, trees) = listed_trees(&std::fs::read_to_string(parity)?)?;
    let store = Store::open(store)?;
    let indexed = store.indexed_height()?.map(u64::from);
    if indexed != Some(height) {
        return Err(format!(
            "the store is at height {indexed:?} but tree-parity saw {height}; run tree-parity again"
        )
        .into());
    }
    let report = store.reparse_fallback_trees(&trees, apply)?;
    Ok(json!({
        "type": "reparse",
        "committed": report.committed,
        "indexed_height": height,
        "trees": report.trees,
        "boxes": report.boxes,
        "unspent": report.unspent,
        "templates": report.templates,
        "new_templates": report.new_templates,
        "undo_rows": report.undo_rows,
        "zero_template": report.zero_template.map(|r| json!({
            "box_count": r.box_count,
            "unspent_count": r.unspent_count,
        })),
    }))
}

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let result = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || -> std::result::Result<serde_json::Value, String> {
            let apply = args.get(2).is_some_and(|a| a == "--apply");
            match (args.len(), apply) {
                (2, _) | (3, true) => {
                    run(Path::new(&args[0]), Path::new(&args[1]), apply).map_err(|e| e.to_string())
                }
                _ => {
                    Err("usage: tree-reparse <stopped-store> <tree-parity.jsonl> [--apply]".into())
                }
            }
        })
        .expect("spawn")
        .join()
        .unwrap_or_else(|_| Err("reparse panicked".into()));
    match result {
        Ok(report) => {
            println!("{report}");
            0.into()
        }
        Err(error) => {
            eprintln!("tree-reparse: {error}");
            println!("{}", json!({"type": "refused", "error": error}));
            2.into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xp_store::rows::TreeRow;
    use xp_store::tables::ERGO_TREES;

    /// A store at 1866000 whose fee tree row is the fallback, as an ergo-lib build would
    /// have left a tree it could not parse.
    fn store(dir: &Path) -> std::path::PathBuf {
        let block = xp_wire::decode_block(
            &std::fs::read_to_string(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/blocks/1866000.json"
            ))
            .unwrap(),
        )
        .unwrap();
        let path = dir.join("store.redb");
        Store::open(&path)
            .unwrap()
            .seed_for_tests(1865999, block.header.parent_id.0)
            .unwrap();
        {
            let tree = hex::decode(xp_store::FEE_TREE_HEX).unwrap();
            let db = redb::Database::open(&path).unwrap();
            let tx = db.begin_write().unwrap();
            tx.open_table(ERGO_TREES)
                .unwrap()
                .insert(
                    xp_store::FEE_TREE_HASH.as_slice(),
                    TreeRow {
                        address: hex::encode(&tree),
                        tree_bytes: tree,
                        template_hash: [0; 32],
                        kind: xp_wire::TreeKind::Other as u8,
                    }
                    .encode()
                    .as_slice(),
                )
                .unwrap();
            tx.commit().unwrap();
        }
        Store::open(&path)
            .unwrap()
            .apply_batch(&[block], true)
            .unwrap();
        path
    }

    fn parity(dir: &Path, height: u32) -> std::path::PathBuf {
        let path = dir.join("tree-parity.jsonl");
        let lines = [
            json!({"type": "start", "indexed_height": height, "rows": 2}),
            json!({"type": "diff", "class": "fallback_now_parses",
                   "tree": hex::encode(xp_store::FEE_TREE_HASH)}),
            json!({"type": "summary", "scan_complete": true}),
        ];
        std::fs::write(&path, lines.map(|l| l.to_string() + "\n").concat()).unwrap();
        path
    }

    #[test]
    fn a_dry_run_reports_and_apply_rewrites() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let parity = parity(dir.path(), 1866000);
        let dry = run(&store, &parity, false).unwrap();
        assert_eq!(dry["committed"], false);
        assert_eq!(dry["trees"], 1);
        assert!(dry["boxes"].as_u64().unwrap() > 0);
        let applied = run(&store, &parity, true).unwrap();
        assert_eq!(applied["committed"], true);
        assert_eq!(applied["boxes"], dry["boxes"]);
        assert_eq!(applied["zero_template"], serde_json::Value::Null);
        let again = run(&store, &parity, false).unwrap_err().to_string();
        assert!(again.contains("not a fallback row"), "{again}");
    }

    #[test]
    fn parity_output_from_another_height_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let parity = parity(dir.path(), 1865999);
        let err = run(&store, &parity, true).unwrap_err().to_string();
        assert!(err.contains("run tree-parity again"), "{err}");
    }

    #[test]
    fn a_running_owner_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let parity = parity(dir.path(), 1866000);
        let _owner = Store::open(&store).unwrap();
        assert!(run(&store, &parity, false).is_err());
    }
}
