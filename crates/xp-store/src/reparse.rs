//! Rewrites tree rows that an ergo-lib build stored as the fallback (see
//! [`TreeRow::is_fallback`]) for trees this build parses, chiefly ErgoTree v3, which ergo-lib
//! 0.x cannot read.
//!
//! A tree row is written once and never revised, and three indexes depend on its template
//! hash. Every box of a fallback tree was indexed under the zero template in
//! `TEMPLATE_BOXES`/`TEMPLATE_UNSPENT`, and the zero template's `TEMPLATES` row counts them.
//! Spends and rollbacks look the template up again from the tree row. The tree row and its
//! boxes' template keys must therefore move together, in one transaction.
//!
//! The result is the store as if this build had indexed those trees from the start:
//! - Each affected template's `TEMPLATES` row is recomputed from its index keys. That covers
//!   the zero template and every template the trees move to, including one that already has
//!   boxes from trees this build parsed itself. The counts, `first_seen` (inclusion height of
//!   its first box) and `example_tree` (that box's tree) come out as `apply` would have left
//!   them.
//! - Each retained `UndoRow` gets the entry `apply` would have recorded for those templates:
//!   the row as it stood before the block (from the boxes below the block's first gidx and
//!   their spend heights), or "created by this block", or nothing if the block touched none
//!   of the template's boxes. Without this, a rollback inside the window would write back
//!   pre-move counts.
//!
//! Offline only: the caller must hold the store exclusively, with the explorer stopped.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use redb::{ReadableTable, Table, WriteTransaction};
use xp_types::{Gidx, Hash32, Network};

use crate::keys::{gidx_of_composite, k_hash_gidx, k_u64};
use crate::rows::{BoxRow, TemplateRow, TreeRow, TxRow, UndoRow};
use crate::tables::*;
use crate::{Store, StoreError};

type Tb<'txn> = Table<'txn, &'static [u8], &'static [u8]>;

const ZERO: Hash32 = [0; 32];
/// The transaction id a chain-spec genesis box carries (genesis.rs): it belongs to no
/// transaction, so no `TXS` row exists for it, and it was indexed at height 0.
const GENESIS_TX_ID: Hash32 = [0; 32];

/// What [`Store::reparse_fallback_trees`] did, or would do when not committed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReparseReport {
    /// Tree rows rewritten.
    pub trees: u64,
    /// Boxes whose template keys moved off the zero template.
    pub boxes: u64,
    /// Of those, boxes still unspent.
    pub unspent: u64,
    /// Distinct templates the trees moved to.
    pub templates: u64,
    /// Of those, templates that had no `TEMPLATES` row before.
    pub new_templates: u64,
    /// `UndoRow`s rewritten.
    pub undo_rows: u64,
    /// The zero template's row afterwards: boxes of trees that still do not parse.
    pub zero_template: Option<TemplateRow>,
    pub committed: bool,
}

/// One indexed box, as the template bookkeeping sees it.
#[derive(Debug, Clone, Copy)]
struct BoxAt {
    gidx: Gidx,
    tree: Hash32,
    /// Inclusion height (its transaction's block; 0 for a genesis box).
    height: u32,
    /// Height of the block that spent it.
    spent: Option<u32>,
}

impl Store {
    /// Rewrites the listed tree rows, which must each be a stored fallback row that this
    /// build parses, and moves their boxes' template keys and counts with them (module docs).
    /// With `commit` false the transaction is aborted and the report says what would change.
    /// Any inconsistency found on the way refuses the whole request and changes nothing.
    pub fn reparse_fallback_trees(
        &self,
        trees: &[Hash32],
        commit: bool,
    ) -> Result<ReparseReport, StoreError> {
        let _cache_writer = self
            .register_cache_writer
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let txn = crate::begin_write(&self.db)?;
        let mut report = reparse(&txn, trees, self.network)?;
        if commit {
            txn.commit()?;
        } else {
            txn.abort()?;
        }
        report.committed = commit;
        Ok(report)
    }
}

fn refused(detail: String) -> StoreError {
    StoreError::ReparseRefused(detail)
}

/// `genesis_seeded`: the store holds the chain-spec genesis boxes, so a box with the genesis
/// transaction id is one of them rather than a box whose transaction is missing.
fn box_at(
    box_by_gidx: &Tb<'_>,
    boxes: &Tb<'_>,
    txs: &Tb<'_>,
    genesis_seeded: bool,
    gidx: Gidx,
) -> Result<BoxAt, StoreError> {
    let id = box_by_gidx
        .get(k_u64(gidx).as_slice())?
        .ok_or(StoreError::Corrupt("reparse: gidx without a box"))?;
    let row = BoxRow::decode(
        boxes
            .get(id.value())?
            .ok_or(StoreError::Corrupt("reparse: box id without a box row"))?
            .value(),
    )?;
    let height = if genesis_seeded && row.tx_id == GENESIS_TX_ID {
        0
    } else {
        TxRow::decode(
            txs.get(row.tx_id.as_slice())?
                .ok_or(StoreError::Corrupt("reparse: box without its transaction"))?
                .value(),
        )?
        .height
    };
    Ok(BoxAt {
        gidx,
        tree: row.tree_hash,
        height,
        spent: row.spent.map(|(_, h)| h),
    })
}

/// The gidx of every key under `prefix` in a `(hash, gidx)` table, in order.
fn gidxs_under(table: &Tb<'_>, prefix: &Hash32) -> Result<Vec<Gidx>, StoreError> {
    let lo = k_hash_gidx(prefix, 0);
    let hi = k_hash_gidx(prefix, Gidx::MAX);
    table
        .range::<&[u8]>(lo.as_slice()..=hi.as_slice())?
        .map(|entry| gidx_of_composite(entry?.0.value()))
        .collect()
}

/// The template's row as it stood before the block whose first box is `first_gidx` at
/// `height`: `None` if the template had no box yet. `boxes` is sorted by gidx.
fn row_before(boxes: &[BoxAt], first_gidx: Gidx, height: u32) -> Option<TemplateRow> {
    let n = boxes.partition_point(|b| b.gidx < first_gidx);
    let first = boxes.first().filter(|_| n > 0)?;
    Some(TemplateRow {
        box_count: n as u64,
        unspent_count: boxes[..n]
            .iter()
            .filter(|b| b.spent.is_none_or(|s| s >= height))
            .count() as u64,
        first_seen: first.height,
        example_tree: first.tree,
    })
}

fn row_now(boxes: &[BoxAt]) -> Option<TemplateRow> {
    let first = boxes.first()?;
    Some(TemplateRow {
        box_count: boxes.len() as u64,
        unspent_count: boxes.iter().filter(|b| b.spent.is_none()).count() as u64,
        first_seen: first.height,
        example_tree: first.tree,
    })
}

fn reparse(
    txn: &WriteTransaction,
    trees: &[Hash32],
    network: Network,
) -> Result<ReparseReport, StoreError> {
    let mut ergo_trees = txn.open_table(ERGO_TREES)?;
    let tree_boxes = txn.open_table(TREE_BOXES)?;
    let tree_unspent = txn.open_table(TREE_UNSPENT)?;
    let box_by_gidx = txn.open_table(BOX_BY_GIDX)?;
    let boxes = txn.open_table(BOXES)?;
    let txs = txn.open_table(TXS)?;
    let genesis_seeded = txn.open_table(META)?.get(META_GENESIS_SEEDED)?.is_some();
    let mut templates = txn.open_table(TEMPLATES)?;
    let mut template_boxes = txn.open_table(TEMPLATE_BOXES)?;
    let mut template_unspent = txn.open_table(TEMPLATE_UNSPENT)?;
    let mut undo = txn.open_table(UNDO)?;

    // 1. Each listed tree must be a stored fallback row that this build parses.
    let mut targets: BTreeMap<Hash32, TreeRow> = BTreeMap::new();
    for tree in trees {
        let stored = TreeRow::decode(
            ergo_trees
                .get(tree.as_slice())?
                .ok_or_else(|| refused(format!("tree {} has no row", hex::encode(tree))))?
                .value(),
        )?;
        if !stored.is_fallback() {
            return Err(refused(format!(
                "tree {} is not a fallback row",
                hex::encode(tree)
            )));
        }
        let (derived, parsed) = TreeRow::derive(network, &stored.tree_bytes);
        if !parsed || derived.template_hash == ZERO {
            return Err(refused(format!(
                "tree {} does not parse with this build",
                hex::encode(tree)
            )));
        }
        targets.insert(*tree, derived);
    }
    let mut report = ReparseReport {
        trees: targets.len() as u64,
        ..Default::default()
    };
    if targets.is_empty() {
        return Ok(report);
    }

    // 2. Their boxes, from the tree index; the unspent indexes must agree with the box rows.
    let mut known: HashMap<Gidx, BoxAt> = HashMap::new();
    let mut moved: BTreeMap<Hash32, Vec<Gidx>> = BTreeMap::new();
    for (tree, row) in &targets {
        for gidx in gidxs_under(&tree_boxes, tree)? {
            let b = box_at(&box_by_gidx, &boxes, &txs, genesis_seeded, gidx)?;
            if b.tree != *tree {
                return Err(StoreError::Corrupt(
                    "reparse: tree index names another tree",
                ));
            }
            let unspent = tree_unspent
                .get(k_hash_gidx(tree, gidx).as_slice())?
                .is_some();
            if unspent != b.spent.is_none() {
                return Err(StoreError::Corrupt(
                    "reparse: unspent index disagrees with the box row",
                ));
            }
            report.boxes += 1;
            report.unspent += u64::from(unspent);
            known.insert(gidx, b);
            moved.entry(row.template_hash).or_default().push(gidx);
        }
    }

    // The template rows before the move, to check the index agreed with them.
    let decode_row = |v: Option<redb::AccessGuard<'_, &'static [u8]>>| {
        v.map(|v| TemplateRow::decode(v.value())).transpose()
    };
    let zero_before = decode_row(templates.get(ZERO.as_slice())?)?.ok_or(StoreError::Corrupt(
        "reparse: fallback boxes without a zero template row",
    ))?;
    let mut before: BTreeMap<Hash32, Option<TemplateRow>> = BTreeMap::new();
    for tmpl in moved.keys() {
        before.insert(*tmpl, decode_row(templates.get(tmpl.as_slice())?)?);
    }

    // 3. Move each box's template keys off the zero template.
    for (tmpl, gidxs) in &moved {
        for gidx in gidxs {
            let from = k_hash_gidx(&ZERO, *gidx);
            let to = k_hash_gidx(tmpl, *gidx);
            if template_boxes.remove(from.as_slice())?.is_none() {
                return Err(StoreError::Corrupt(
                    "reparse: fallback box missing from the zero template",
                ));
            }
            template_boxes.insert(to.as_slice(), &[][..])?;
            let was_unspent = template_unspent.remove(from.as_slice())?.is_some();
            if was_unspent != known[gidx].spent.is_none() {
                return Err(StoreError::Corrupt(
                    "reparse: zero template unspent index disagrees with the box row",
                ));
            }
            if was_unspent {
                template_unspent.insert(to.as_slice(), &[][..])?;
            }
        }
    }

    // 4. Every box now under each affected template, in gidx order.
    let mut affected: BTreeMap<Hash32, Vec<BoxAt>> = BTreeMap::new();
    for tmpl in std::iter::once(ZERO).chain(moved.keys().copied()) {
        let mut list = Vec::new();
        for gidx in gidxs_under(&template_boxes, &tmpl)? {
            let b = match known.get(&gidx) {
                Some(b) => *b,
                None => box_at(&box_by_gidx, &boxes, &txs, genesis_seeded, gidx)?,
            };
            list.push(b);
        }
        let unspent_keys = gidxs_under(&template_unspent, &tmpl)?.len();
        if unspent_keys != list.iter().filter(|b| b.spent.is_none()).count() {
            return Err(StoreError::Corrupt(
                "reparse: template unspent keys disagree with the box rows",
            ));
        }
        affected.insert(tmpl, list);
    }

    // The counts before the move must equal what the index held: the zero template had the
    // remaining boxes plus the moved ones, and each target template its own boxes.
    let zero_now = row_now(&affected[&ZERO]);
    let (zero_boxes, zero_unspent) = zero_now
        .as_ref()
        .map_or((0, 0), |r| (r.box_count, r.unspent_count));
    if zero_before.box_count != zero_boxes + report.boxes
        || zero_before.unspent_count != zero_unspent + report.unspent
    {
        return Err(refused(format!(
            "the zero template row ({} boxes, {} unspent) disagrees with its index ({} boxes, {} unspent)",
            zero_before.box_count,
            zero_before.unspent_count,
            zero_boxes + report.boxes,
            zero_unspent + report.unspent
        )));
    }
    for tmpl in moved.keys() {
        let list = &affected[tmpl];
        let own: Vec<&BoxAt> = list
            .iter()
            .filter(|b| !known.contains_key(&b.gidx))
            .collect();
        let (boxes_before, unspent_before) = before[tmpl]
            .as_ref()
            .map_or((0, 0), |r| (r.box_count, r.unspent_count));
        if boxes_before != own.len() as u64
            || unspent_before != own.iter().filter(|b| b.spent.is_none()).count() as u64
        {
            return Err(refused(format!(
                "template {} row disagrees with its index before the move",
                hex::encode(tmpl)
            )));
        }
    }

    // 5. Template rows from the index.
    for (tmpl, list) in &affected {
        match row_now(list) {
            Some(row) => {
                templates.insert(tmpl.as_slice(), row.encode().as_slice())?;
            }
            None => {
                templates.remove(tmpl.as_slice())?;
            }
        }
    }
    report.templates = moved.len() as u64;
    report.new_templates = before.values().filter(|r| r.is_none()).count() as u64;
    report.zero_template = zero_now;

    // 6. Undo rows: each affected template's entry as `apply` would have recorded it.
    let mut touched: BTreeMap<Hash32, BTreeSet<u32>> = BTreeMap::new();
    for (tmpl, list) in &affected {
        let heights = touched.entry(*tmpl).or_default();
        for b in list {
            heights.insert(b.height);
            if let Some(s) = b.spent {
                heights.insert(s);
            }
        }
    }
    let mut rewritten: Vec<([u8; 4], UndoRow)> = Vec::new();
    for entry in undo.range::<&[u8]>(..)? {
        let (k, v) = entry?;
        let key: [u8; 4] = k
            .value()
            .try_into()
            .map_err(|_| StoreError::Corrupt("reparse: undo key is not a height"))?;
        let height = u32::from_be_bytes(key);
        let original = UndoRow::decode(v.value())?;
        let mut row = original.clone();
        for (tmpl, list) in &affected {
            row.prev_templates.retain(|(t, _)| t != tmpl);
            row.new_templates.retain(|t| t != tmpl);
            if touched[tmpl].contains(&height) {
                match row_before(list, row.prev_next_box_gidx, height) {
                    Some(prev) => row.prev_templates.push((*tmpl, prev)),
                    None => row.new_templates.push(*tmpl),
                }
            }
        }
        row.new_templates.sort_unstable();
        row.prev_templates.sort_unstable_by_key(|(t, _)| *t);
        if row != original {
            rewritten.push((key, row));
        }
    }
    report.undo_rows = rewritten.len() as u64;
    for (key, row) in rewritten {
        undo.insert(key.as_slice(), row.encode().as_slice())?;
    }

    // 7. The tree rows themselves.
    for (tree, row) in &targets {
        ergo_trees.insert(tree.as_slice(), row.encode().as_slice())?;
    }
    Ok(report)
}
