//! `Store::reparse_fallback_trees` must leave the store as if this build had indexed the
//! trees from the start. Store A holds fallback rows for some trees, as ergo-lib builds wrote
//! them for every ErgoTree v3 tree. Store B holds the parsed rows. Both apply the same
//! blocks, A is reparsed, and from then on the two must be identical in every table and in
//! every undo row, through rollbacks and re-application.
//!
//! Both stores hold the chain-spec genesis boxes, which belong to no transaction. Store A
//! indexed the genesis emission box under the zero template, and one fixture output shares
//! its template with the genesis no-premine box, so the reparse meets genesis boxes both
//! among the boxes it moves and among the boxes already under a target template.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use redb::ReadableTable;
use xp_store::rows::{TreeRow, UndoRow};
use xp_store::tables::*;
use xp_store::{Store, StoreError, FEE_TREE_HASH};
use xp_types::{Hash32, TreeHash};
use xp_wire::tree::blake2b256;
use xp_wire::{decode_block, decode_genesis_boxes, DecodedBlock, DecodedBox};

const HEIGHTS: [u32; 3] = [1866000, 1866001, 1866002];
/// A tree no build parses: the zero template keeps the box that carries it.
const UNPARSEABLE: [u8; 1] = [0x00];
/// `sigmaProp(true)` with its constant segregated: the template of the genesis no-premine
/// box's `sigmaProp(false)`.
const SHARES_NO_PREMINE: [u8; 7] = [0x10, 0x01, 0x01, 0x01, 0xd1, 0x73, 0x00];

fn fixture(h: u32) -> DecodedBlock {
    decode_block(
        &std::fs::read_to_string(format!(
            "{}/../../tests/fixtures/blocks/{h}.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap(),
    )
    .unwrap()
}

fn genesis_boxes() -> Vec<DecodedBox> {
    decode_genesis_boxes(
        &std::fs::read_to_string(format!(
            "{}/../../tests/fixtures/genesis.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap(),
    )
    .unwrap()
}

/// The fixture blocks, with two outputs of the middle block given other trees: the last one
/// a tree that does not parse, the first one [`SHARES_NO_PREMINE`]. Both are outputs no
/// later fixture block spends.
fn blocks() -> Vec<DecodedBlock> {
    let mut blocks: Vec<_> = HEIGHTS.iter().map(|h| fixture(*h)).collect();
    let spent_later: BTreeSet<Hash32> = blocks[2]
        .txs
        .iter()
        .flat_map(|t| t.inputs.iter().map(|i| i.0))
        .collect();
    let mut outs = blocks[1]
        .txs
        .iter_mut()
        .flat_map(|t| t.outputs.iter_mut())
        .filter(|o| !spent_later.contains(&o.id.0) && o.tree_hash.0 != FEE_TREE_HASH);
    let first = outs.next().unwrap();
    let last = outs.last().expect("two outputs no later block spends");
    for (out, tree) in [(last, &UNPARSEABLE[..]), (first, &SHARES_NO_PREMINE[..])] {
        out.tree_bytes = tree.to_vec();
        out.tree_hash = TreeHash(blake2b256(tree));
    }
    blocks
}

/// The trees store A holds as fallbacks: the emission tree (its box from the first block is
/// spent in the second, and its genesis box never is), the fee tree (created and spent
/// within each block), [`SHARES_NO_PREMINE`], and every P2S tree that shares its template
/// with another fixture tree.
fn chosen(blocks: &[DecodedBlock]) -> Vec<Hash32> {
    let emission = blocks[0].txs[0].outputs[0].tree_hash.0;
    let emission_box = blocks[0].txs[0].outputs[0].id.0;
    assert!(
        blocks[1].txs[0].inputs.iter().any(|i| i.0 == emission_box),
        "the second block spends the first block's emission box"
    );
    let mut by_template: BTreeMap<Hash32, BTreeSet<Hash32>> = BTreeMap::new();
    for o in blocks
        .iter()
        .flat_map(|b| b.txs.iter().flat_map(|t| &t.outputs))
    {
        if let Ok(info) = xp_wire::tree_info(xp_types::Network::Mainnet, &o.tree_bytes) {
            if info.kind == xp_wire::TreeKind::P2s {
                by_template
                    .entry(info.template_hash)
                    .or_default()
                    .insert(o.tree_hash.0);
            }
        }
    }
    let genesis = genesis_boxes();
    assert!(
        genesis.iter().any(|b| b.tree_hash.0 == emission),
        "a genesis box has the emission tree"
    );
    let template = |tree: &[u8]| {
        xp_wire::tree_info(xp_types::Network::Mainnet, tree)
            .unwrap()
            .template_hash
    };
    assert!(
        genesis
            .iter()
            .any(|b| template(&b.tree_bytes) == template(&SHARES_NO_PREMINE)),
        "a genesis box shares the template of SHARES_NO_PREMINE"
    );
    let mut trees: BTreeSet<Hash32> =
        [emission, FEE_TREE_HASH, blake2b256(&SHARES_NO_PREMINE)].into();
    let shared: Vec<_> = by_template.values().filter(|t| t.len() > 1).collect();
    assert!(
        !shared.is_empty(),
        "the fixtures hold a template shared by two trees"
    );
    trees.extend(shared.into_iter().flatten());
    trees.into_iter().collect()
}

fn tree_bytes(blocks: &[DecodedBlock], tree: &Hash32) -> Vec<u8> {
    blocks
        .iter()
        .flat_map(|b| b.txs.iter().flat_map(|t| &t.outputs))
        .find(|o| o.tree_hash.0 == *tree)
        .unwrap()
        .tree_bytes
        .clone()
}

fn fallback(bytes: &[u8]) -> TreeRow {
    TreeRow {
        tree_bytes: bytes.to_vec(),
        template_hash: [0; 32],
        address: hex::encode(bytes),
        kind: xp_wire::TreeKind::Other as u8,
    }
}

/// A store holding `rows` from the start, then seeded with the genesis boxes and as if at
/// the height before the first block, so genesis and the blocks index those trees by them.
fn store_with(path: &Path, rows: &[(Hash32, TreeRow)]) -> Store {
    drop(Store::open(path).unwrap());
    let write = |f: &dyn Fn(&redb::WriteTransaction)| {
        let db = redb::Database::open(path).unwrap();
        let tx = db.begin_write().unwrap();
        f(&tx);
        tx.commit().unwrap();
    };
    write(&|tx| {
        let mut table = tx.open_table(ERGO_TREES).unwrap();
        for (key, row) in rows {
            table
                .insert(key.as_slice(), row.encode().as_slice())
                .unwrap();
        }
    });
    let genesis = genesis_boxes();
    {
        let store = Store::open(path).unwrap();
        store.seed_genesis(&genesis).unwrap();
        store
            .seed_for_tests(HEIGHTS[0] - 1, fixture(HEIGHTS[0]).header.parent_id.0)
            .unwrap();
    }
    // `seed_for_tests` starts the box numbering at 0; the genesis boxes hold the first gidxs.
    write(&|tx| {
        tx.open_table(META)
            .unwrap()
            .insert(
                META_NEXT_BOX_GIDX,
                xp_store::keys::k_u64(genesis.len() as u64).as_slice(),
            )
            .unwrap();
    });
    Store::open(path).unwrap()
}

struct Pair {
    _dir: tempfile::TempDir,
    a: Store,
    b: Store,
    a_path: PathBuf,
    trees: Vec<Hash32>,
    blocks: Vec<DecodedBlock>,
}

fn pair() -> Pair {
    let blocks = blocks();
    let trees = chosen(&blocks);
    let dir = tempfile::tempdir().unwrap();
    let a_path = dir.path().join("a.redb");
    let fallbacks: Vec<_> = trees
        .iter()
        .map(|t| (*t, fallback(&tree_bytes(&blocks, t))))
        .collect();
    let parsed: Vec<_> = trees
        .iter()
        .map(|t| {
            let (row, ok) = TreeRow::derive(xp_types::Network::Mainnet, &tree_bytes(&blocks, t));
            assert!(ok);
            (*t, row)
        })
        .collect();
    let a = store_with(&a_path, &fallbacks);
    let b = store_with(&dir.path().join("b.redb"), &parsed);
    Pair {
        _dir: dir,
        a,
        b,
        a_path,
        trees,
        blocks,
    }
}

/// Every undo row, decoded. `prev_balances` is sorted: `apply` fills it from a `HashMap`,
/// so its order differs between two stores applying the same block, and rollback restores
/// each tree by key whatever the order.
fn undo_rows(s: &Store) -> BTreeMap<u32, UndoRow> {
    let txn = s.begin_read().unwrap();
    let table = txn.open_table(UNDO).unwrap();
    table
        .iter()
        .unwrap()
        .map(|e| {
            let (k, v) = e.unwrap();
            let mut row = UndoRow::decode(v.value()).unwrap();
            row.prev_balances.sort_by_key(|(tree, _)| *tree);
            (u32::from_be_bytes(k.value().try_into().unwrap()), row)
        })
        .collect()
}

fn assert_same(p: &Pair, when: &str) {
    assert_eq!(
        p.a.fingerprint().unwrap(),
        p.b.fingerprint().unwrap(),
        "tables differ {when}"
    );
    let (a, b) = (undo_rows(&p.a), undo_rows(&p.b));
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (height, row) in &a {
        assert_eq!(row, &b[height], "undo row {height} differs {when}");
    }
}

fn apply(p: &Pair, range: std::ops::Range<usize>) {
    for s in [&p.a, &p.b] {
        s.apply_batch(&p.blocks[range.clone()], true).unwrap();
    }
}

fn rollback(p: &Pair, height: u32) {
    for s in [&p.a, &p.b] {
        s.rollback_to(height).unwrap();
    }
}

#[test]
fn reparsing_after_the_blocks_matches_a_store_that_parsed_them() {
    let p = pair();
    apply(&p, 0..3);
    assert_ne!(p.a.fingerprint().unwrap(), p.b.fingerprint().unwrap());

    let before = p.a.fingerprint().unwrap();
    let dry = p.a.reparse_fallback_trees(&p.trees, false).unwrap();
    assert!(!dry.committed);
    assert_eq!(
        p.a.fingerprint().unwrap(),
        before,
        "a dry run changes nothing"
    );

    let report = p.a.reparse_fallback_trees(&p.trees, true).unwrap();
    assert_eq!(
        report,
        xp_store::ReparseReport {
            committed: true,
            ..dry
        }
    );
    assert_eq!(report.trees, p.trees.len() as u64);
    assert!(
        report.boxes > report.unspent && report.unspent > 0,
        "{report:?}"
    );
    assert!(
        report.templates < report.trees,
        "two trees share a template"
    );
    assert!(report.undo_rows > 0);
    let zero = report.zero_template.expect("the unparseable box stays");
    assert_eq!((zero.box_count, zero.unspent_count), (1, 1));
    assert_same(&p, "after reparsing");

    rollback(&p, HEIGHTS[0]);
    assert_same(&p, "after rolling back two blocks");
    apply(&p, 1..3);
    assert_same(&p, "after re-applying them");
    rollback(&p, HEIGHTS[0] - 1);
    assert_same(&p, "after rolling back every block");
}

/// Reparsing between blocks: the next block finds parsed rows and indexes its boxes under
/// their templates directly, so the undo rows on either side of the reparse must agree too.
#[test]
fn reparsing_between_blocks_matches_through_a_rollback_across_it() {
    let p = pair();
    apply(&p, 0..2);
    let report = p.a.reparse_fallback_trees(&p.trees, true).unwrap();
    assert!(report.boxes > 0);
    assert_same(&p, "after reparsing");
    apply(&p, 2..3);
    assert_same(&p, "after the next block");
    rollback(&p, HEIGHTS[0]);
    assert_same(&p, "after a rollback across the reparse");
    apply(&p, 1..3);
    assert_same(&p, "after re-applying");
}

#[test]
fn a_second_run_finds_nothing_to_move() {
    let p = pair();
    apply(&p, 0..3);
    p.a.reparse_fallback_trees(&p.trees, true).unwrap();
    let err = p.a.reparse_fallback_trees(&p.trees, true).unwrap_err();
    assert!(
        matches!(err, StoreError::ReparseRefused(ref m) if m.contains("not a fallback row")),
        "{err}"
    );
    assert_same(&p, "after the refused second run");
}

#[test]
fn requests_that_do_not_fit_the_store_change_nothing() {
    let p = pair();
    apply(&p, 0..3);
    let before = p.a.fingerprint().unwrap();
    let undo_before = undo_rows(&p.a);
    let unparseable = blake2b256(&UNPARSEABLE);
    for (trees, expect) in [
        (vec![[7u8; 32]], "has no row"),
        (vec![p.trees[0], unparseable], "does not parse"),
    ] {
        let err = p.a.reparse_fallback_trees(&trees, true).unwrap_err();
        assert!(
            matches!(err, StoreError::ReparseRefused(ref m) if m.contains(expect)),
            "{err}"
        );
        assert_eq!(p.a.fingerprint().unwrap(), before);
        assert_eq!(undo_rows(&p.a), undo_before);
    }
}

/// A zero template row whose counts disagree with its index refuses the move, rather than
/// carrying the disagreement into the templates the trees move to.
#[test]
fn a_zero_template_that_disagrees_with_its_index_is_refused() {
    let p = pair();
    apply(&p, 0..3);
    let Pair {
        a, a_path, trees, ..
    } = p;
    drop(a);
    {
        let db = redb::Database::open(&a_path).unwrap();
        let tx = db.begin_write().unwrap();
        {
            let mut table = tx.open_table(TEMPLATES).unwrap();
            let mut row = xp_store::rows::TemplateRow::decode(
                table.get([0u8; 32].as_slice()).unwrap().unwrap().value(),
            )
            .unwrap();
            row.box_count += 1;
            table
                .insert([0u8; 32].as_slice(), row.encode().as_slice())
                .unwrap();
        }
        tx.commit().unwrap();
    }
    let a = Store::open(&a_path).unwrap();
    let before = a.fingerprint().unwrap();
    let err = a.reparse_fallback_trees(&trees, true).unwrap_err();
    assert!(
        matches!(err, StoreError::ReparseRefused(ref m) if m.contains("zero template row")),
        "{err}"
    );
    assert_eq!(a.fingerprint().unwrap(), before);
}
