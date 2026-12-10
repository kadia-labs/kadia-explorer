//! `Reader`: a consistent point-in-time view over a [`Store`], backed by a single
//! `redb::ReadTransaction` held for the reader's lifetime so every method sees the same
//! snapshot regardless of concurrent writers.

use crate::keys::{k_prefix_gidx, k_rent, k_rich, k_u32, k_u64, prefix_range};
use crate::rows::{BalanceRow, BoxRow, HeaderRow, TreeRow, TxRow};
use crate::tables::*;
use crate::{Store, StoreError};
use redb::{ReadOnlyTable, ReadTransaction, ReadableTable};
use std::ops::Bound;
use xp_types::{Gidx, Hash32, Network};

pub struct Reader {
    #[cfg(feature = "test-lookup-counts")]
    pub(crate) lookups: std::sync::Arc<[std::sync::atomic::AtomicU64; 3]>,
    pub(crate) txn: ReadTransaction,
    network: Network,
}

pub enum ExpansionRow {
    Box,
    Tree,
    Token,
}

#[derive(Clone, Copy)]
pub enum Dir {
    Asc,
    Desc,
}

pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<Gidx>,
}

/// Fixed-size, unhydrated rent-index reference. Its ordering key is exclusive on resume.
pub struct RentCandidate {
    pub maturity_height: u32,
    pub gidx: Gidx,
    pub box_id: Hash32,
}

pub struct RentCandidatePage {
    pub items: Vec<RentCandidate>,
    /// One additional index key exists; its box has not been decoded.
    pub more: bool,
}

/// Decodes a table value expected to be exactly a 32-byte id, failing with
/// [`StoreError::Corrupt`] on any other width.
pub(crate) fn as_hash32(v: &[u8]) -> Result<Hash32, StoreError> {
    v.try_into()
        .map_err(|_| StoreError::Corrupt("bad hash32 value"))
}

impl Reader {
    pub(crate) fn count_lookup(&self, kind: usize, count: u64) {
        #[cfg(feature = "test-lookup-counts")]
        self.lookups[kind].fetch_add(count, std::sync::atomic::Ordering::Relaxed);
        #[cfg(not(feature = "test-lookup-counts"))]
        let _ = (kind, count);
    }

    /// Encoded enrichment-row length, for admission BEFORE decoding owned vectors/strings.
    pub fn expansion_row_len(&self, kind: ExpansionRow, id: &Hash32) -> Result<usize, StoreError> {
        let (table, index) = match kind {
            ExpansionRow::Box => (BOXES, 0),
            ExpansionRow::Tree => (ERGO_TREES, 1),
            ExpansionRow::Token => (TOKENS, 2),
        };
        self.count_lookup(index, 1);
        Ok(self
            .txn
            .open_table(table)?
            .get(id.as_slice())?
            .map_or(0, |v| v.value().len()))
    }

    /// One output id, avoiding allocation of all output rows before API admission.
    pub fn output_id(&self, tx: &TxRow, index: u16) -> Result<Hash32, StoreError> {
        self.count_lookup(0, 1);
        if index >= tx.output_count {
            return Err(StoreError::Corrupt("output index out of range"));
        }
        let gidx = tx
            .first_out_gidx
            .checked_add(u64::from(index))
            .ok_or(StoreError::Corrupt("output range overflow"))?;
        let table = self.txn.open_table(BOX_BY_GIDX)?;
        let value = table
            .get(k_u64(gidx).as_slice())?
            .ok_or(StoreError::Corrupt("dangling box gidx in tx range"))?;
        as_hash32(value.value())
    }

    /// Exclusive gidx cursor within the block's contiguous allocation range.
    pub fn txs_in_block_page(
        &self,
        height: u32,
        cursor: Option<Gidx>,
        limit: usize,
        dir: Dir,
    ) -> Result<Page<(Hash32, TxRow)>, StoreError> {
        self.txs_in_block_page_admitted(height, cursor, limit, dir, |_| Ok(()))
    }

    /// Like the ordinary range read, with admission before each owned row decode.
    pub fn txs_in_block_page_admitted(
        &self,
        height: u32,
        cursor: Option<Gidx>,
        limit: usize,
        dir: Dir,
        mut admit: impl FnMut(usize) -> Result<(), StoreError>,
    ) -> Result<Page<(Hash32, TxRow)>, StoreError> {
        let Some(header) = self.header_at(height)? else {
            return Ok(Page {
                items: vec![],
                next_cursor: None,
            });
        };
        let first = header.first_tx_gidx;
        let end = first
            .checked_add(u64::from(header.tx_count))
            .ok_or(StoreError::Corrupt("block tx range overflow"))?;
        let by_gidx = self.txn.open_table(TX_BY_GIDX)?;
        let txs = self.txn.open_table(TXS)?;
        let mut items = Vec::new();
        let mut last = None;
        let mut resolve = |gidx| -> Result<(), StoreError> {
            let v = by_gidx
                .get(k_u64(gidx).as_slice())?
                .ok_or(StoreError::Corrupt("dangling tx gidx in block range"))?;
            let row = self.resolve_tx_admitted(&txs, as_hash32(v.value())?, &mut admit)?;
            if row.1.gidx != gidx
                || row.1.height != height
                || u64::from(row.1.index) != gidx - first
            {
                return Err(StoreError::Corrupt("block tx range mismatch"));
            }
            items.push(row);
            last = Some(gidx);
            Ok(())
        };
        match dir {
            Dir::Asc => {
                for gidx in
                    (cursor.map_or(first, |c| c.saturating_add(1).max(first))..end).take(limit)
                {
                    resolve(gidx)?;
                }
            }
            Dir::Desc => {
                for gidx in (first..cursor.unwrap_or(end).min(end)).rev().take(limit) {
                    resolve(gidx)?;
                }
            }
        }
        let next_cursor = last.filter(|gidx| match dir {
            Dir::Asc => *gidx + 1 < end,
            Dir::Desc => *gidx > first,
        });
        Ok(Page { items, next_cursor })
    }

    pub fn new(store: &Store) -> Result<Reader, StoreError> {
        Ok(Reader {
            txn: store.begin_read()?,
            #[cfg(feature = "test-lookup-counts")]
            lookups: store.lookups.clone(),
            network: store.network(),
        })
    }

    /// The network this reader's store was opened for: address decoding, genesis
    /// recognition and every mainnet-vs-testnet figure follow from it.
    pub fn network(&self) -> Network {
        self.network
    }

    /// Root metadata only; includes spent boxes and genesis.
    pub fn register_index_entries(&self) -> Result<u64, StoreError> {
        use redb::ReadableTableMetadata;
        Ok(self.txn.open_table(REGISTER_IDX)?.len()?)
    }

    pub fn indexed_height(&self) -> Result<Option<u32>, StoreError> {
        let meta = self.txn.open_table(META)?;
        meta.get(META_INDEXED_HEIGHT)?
            .map(|v| crate::meta_u32(v.value()))
            .transpose()
    }

    /// Ergo tree hash of the chain-spec emission box, or `None` on a store that never
    /// seeded genesis. See [`crate::tables::META_EMISSION_TREE_HASH`].
    pub fn emission_tree_hash(&self) -> Result<Option<Hash32>, StoreError> {
        let meta = self.txn.open_table(META)?;
        meta.get(META_EMISSION_TREE_HASH)?
            .map(|v| as_hash32(v.value()))
            .transpose()
    }

    /// Exact historical ownership is unavailable on partial/uninitialized stores.
    pub fn full_history(&self) -> Result<bool, StoreError> {
        let meta = self.txn.open_table(META)?;
        Ok(meta.get(META_GENESIS_SEEDED)?.is_some() && meta.get(META_PARTIAL_FROM)?.is_none())
    }

    /// Only an explicit partial marker permits unresolved chain references.
    pub fn partial_from(&self) -> Result<Option<u32>, StoreError> {
        self.txn
            .open_table(META)?
            .get(META_PARTIAL_FROM)?
            .map(|v| crate::meta_u32(v.value()))
            .transpose()
    }

    pub fn required_tree(&self, tree: &Hash32) -> Result<TreeRow, StoreError> {
        self.tree_row(tree)?
            .ok_or(StoreError::Corrupt("missing referenced tree"))
    }

    /// Recognize the retained genesis records of the configured network, including on a
    /// spent genesis. The store's own network (fixed at open, recorded in its meta table)
    /// decides which chain-spec boxes count: never apply one network's supply constants
    /// merely because seeding picked a largest box on some other chain.
    pub fn genesis_recognized(&self) -> Result<bool, StoreError> {
        if !self.full_history()? {
            return Ok(false);
        }
        for &(id, value) in genesis_records(self.network) {
            let id = hex::decode(id).expect("static genesis id");
            let id = as_hash32(&id)?;
            let Some(b) = self.box_by_id(&id)? else {
                return Ok(false);
            };
            if b.value != value || b.tx_id != [0; 32] || b.creation_height != 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub fn header_at(&self, height: u32) -> Result<Option<HeaderRow>, StoreError> {
        self.header_at_admitted(height, |_| Ok(()))
    }

    /// Admit the encoded header, including raw JSON, before any owned decode/copy.
    pub fn header_at_admitted(
        &self,
        height: u32,
        mut admit: impl FnMut(usize) -> Result<(), StoreError>,
    ) -> Result<Option<HeaderRow>, StoreError> {
        let table = self.txn.open_table(HEADERS)?;
        match table.get(k_u32(height).as_slice())? {
            Some(v) => {
                admit(v.value().len())?;
                Ok(Some(HeaderRow::decode(v.value())?))
            }
            None => {
                let start = self.partial_from()?.unwrap_or(1);
                if height >= start && self.indexed_height()?.is_some_and(|tip| height <= tip) {
                    return Err(StoreError::Corrupt("missing indexed header"));
                }
                Ok(None)
            }
        }
    }

    pub fn height_of_header(&self, id: &Hash32) -> Result<Option<u32>, StoreError> {
        let table = self.txn.open_table(HEADER_BY_ID)?;
        match table.get(id.as_slice())? {
            Some(v) => {
                let height = crate::meta_u32(v.value())?;
                let header = self
                    .header_at(height)?
                    .ok_or(StoreError::Corrupt("dangling header id"))?;
                if header.id != *id {
                    return Err(StoreError::Corrupt("header id mismatch"));
                }
                Ok(Some(height))
            }
            None => Ok(None),
        }
    }

    /// Canonical identity without copying the header's raw JSON. HeaderRow starts with
    /// the fixed 32-byte id; a short row is corruption, never an absent header.
    pub fn header_id_at(&self, height: u32) -> Result<Option<Hash32>, StoreError> {
        let headers = self.txn.open_table(HEADERS)?;
        headers
            .get(k_u32(height).as_slice())?
            .map(|v| {
                as_hash32(
                    v.value()
                        .get(..32)
                        .ok_or(StoreError::Corrupt("truncated header id"))?,
                )
            })
            .transpose()
    }

    /// Headers strictly below `before_height` (or below the tip when `None`), newest first,
    /// capped at `limit`.
    pub fn headers_desc(
        &self,
        before_height: Option<u32>,
        limit: usize,
    ) -> Result<Vec<(u32, HeaderRow)>, StoreError> {
        let Some(tip) = self.indexed_height()? else {
            return Ok(vec![]);
        };
        let start = self.partial_from()?.unwrap_or(1);
        let hi_exclusive = before_height
            .map(u64::from)
            .unwrap_or(u64::from(tip) + 1)
            .min(u64::from(tip) + 1);
        let mut out = Vec::new();
        for height in (u64::from(start)..hi_exclusive).rev().take(limit) {
            let height = height as u32;
            let row = self
                .header_at(height)?
                .ok_or(StoreError::Corrupt("missing indexed header"))?;
            out.push((height, row));
        }
        Ok(out)
    }

    pub fn tx_by_id(&self, id: &Hash32) -> Result<Option<TxRow>, StoreError> {
        self.tx_by_id_admitted(id, |_| Ok(()))
    }

    pub fn tx_by_id_admitted(
        &self,
        id: &Hash32,
        mut admit: impl FnMut(usize) -> Result<(), StoreError>,
    ) -> Result<Option<TxRow>, StoreError> {
        let table = self.txn.open_table(TXS)?;
        match table.get(id.as_slice())? {
            Some(v) => {
                admit(v.value().len())?;
                Ok(Some(TxRow::decode_checked(v.value(), || admit(0))?))
            }
            None => Ok(None),
        }
    }

    fn resolve_tx(
        &self,
        txs: &impl ReadableTable<&'static [u8], &'static [u8]>,
        tx_id: Hash32,
    ) -> Result<(Hash32, TxRow), StoreError> {
        self.resolve_tx_admitted(txs, tx_id, &mut |_| Ok(()))
    }

    fn resolve_tx_admitted(
        &self,
        txs: &impl ReadableTable<&'static [u8], &'static [u8]>,
        tx_id: Hash32,
        admit: &mut impl FnMut(usize) -> Result<(), StoreError>,
    ) -> Result<(Hash32, TxRow), StoreError> {
        let row = txs
            .get(tx_id.as_slice())?
            .map(|v| {
                admit(v.value().len())?;
                TxRow::decode_checked(v.value(), || admit(0))
            })
            .transpose()?
            .ok_or(StoreError::Corrupt("dangling gidx->tx_id entry"))?;
        Ok((tx_id, row))
    }

    pub fn txs_by_gidx(
        &self,
        cursor: Option<Gidx>,
        limit: usize,
        dir: Dir,
    ) -> Result<Page<(Hash32, TxRow)>, StoreError> {
        self.txs_by_gidx_admitted(cursor, limit, dir, |_| Ok(()))
    }

    /// Like the ordinary range read, with admission before each owned row decode.
    pub fn txs_by_gidx_admitted(
        &self,
        cursor: Option<Gidx>,
        limit: usize,
        dir: Dir,
        admit: impl FnMut(usize) -> Result<(), StoreError>,
    ) -> Result<Page<(Hash32, TxRow)>, StoreError> {
        self.txs_by_gidx_bounded_admitted(cursor, limit, dir, None, admit)
    }

    /// Immutable summary traversal capped at an exclusive canonical allocation bound.
    pub fn txs_by_gidx_bounded(
        &self,
        cursor: Option<Gidx>,
        limit: usize,
        dir: Dir,
        end: Option<Gidx>,
    ) -> Result<Page<(Hash32, TxRow)>, StoreError> {
        self.txs_by_gidx_bounded_admitted(cursor, limit, dir, end, |_| Ok(()))
    }

    fn txs_by_gidx_bounded_admitted(
        &self,
        cursor: Option<Gidx>,
        limit: usize,
        dir: Dir,
        bound: Option<Gidx>,
        mut admit: impl FnMut(usize) -> Result<(), StoreError>,
    ) -> Result<Page<(Hash32, TxRow)>, StoreError> {
        let by_gidx = self.txn.open_table(TX_BY_GIDX)?;
        let txs = self.txn.open_table(TXS)?;
        let end = match self.txn.open_table(META)?.get(META_NEXT_TX_GIDX)? {
            Some(v) => crate::meta_u64(v.value())?,
            None if self.indexed_height()?.is_none() => 0,
            None => return Err(StoreError::Corrupt("missing tx allocation counter")),
        };
        let end = bound.map_or(end, |bound| bound.min(end));
        let mut items = Vec::new();
        let mut last_gidx = None;
        let mut resolve = |gidx| -> Result<(), StoreError> {
            let id = by_gidx
                .get(k_u64(gidx).as_slice())?
                .ok_or(StoreError::Corrupt("missing allocated tx gidx"))?;
            let row = self.resolve_tx_admitted(&txs, as_hash32(id.value())?, &mut admit)?;
            if row.1.gidx != gidx {
                return Err(StoreError::Corrupt("tx gidx mismatch"));
            }
            items.push(row);
            last_gidx = Some(gidx);
            Ok(())
        };
        match dir {
            Dir::Asc => {
                let start = cursor.map(|c| c.saturating_add(1)).unwrap_or(0);
                for gidx in (start..end).take(limit) {
                    resolve(gidx)?;
                }
            }
            Dir::Desc => {
                let end = cursor.unwrap_or(end).min(end);
                for gidx in (0..end).rev().take(limit) {
                    resolve(gidx)?;
                }
            }
        }
        let next_cursor = if items.len() == limit {
            last_gidx
        } else {
            None
        };
        Ok(Page { items, next_cursor })
    }

    /// Every tx of the block at `height`, in in-block order, via the block's `first_tx_gidx`
    /// and `tx_count` (see `HeaderRow` amendment in Task 6).
    pub fn txs_in_block(&self, height: u32) -> Result<Vec<(Hash32, TxRow)>, StoreError> {
        let Some(header) = self.header_at(height)? else {
            return Ok(vec![]);
        };
        let by_gidx = self.txn.open_table(TX_BY_GIDX)?;
        let txs = self.txn.open_table(TXS)?;
        let mut out = Vec::with_capacity(header.tx_count as usize);
        for i in 0..header.tx_count as u64 {
            let gidx = header.first_tx_gidx + i;
            let v = by_gidx
                .get(k_u64(gidx).as_slice())?
                .ok_or(StoreError::Corrupt("dangling tx gidx in block range"))?;
            let tx_id = as_hash32(v.value())?;
            out.push(self.resolve_tx(&txs, tx_id)?);
        }
        Ok(out)
    }

    pub fn box_by_id(&self, id: &Hash32) -> Result<Option<BoxRow>, StoreError> {
        self.box_by_id_checked(id, || Ok(()))
    }

    pub fn box_by_id_checked(
        &self,
        id: &Hash32,
        mut check: impl FnMut() -> Result<(), StoreError>,
    ) -> Result<Option<BoxRow>, StoreError> {
        self.count_lookup(0, 1);
        let table = self.txn.open_table(BOXES)?;
        match table.get(id.as_slice())? {
            Some(v) => Ok(Some(BoxRow::decode_checked(v.value(), &mut check)?)),
            None => Ok(None),
        }
    }

    /// Outputs of `tx` (whose id is `tx_id`), in index order, via `BOX_BY_GIDX`'s contiguous
    /// `[first_out_gidx, first_out_gidx + output_count)` range.
    pub fn boxes_of_tx(
        &self,
        tx: &TxRow,
        tx_id: &Hash32,
    ) -> Result<Vec<(Hash32, BoxRow)>, StoreError> {
        self.count_lookup(0, tx.output_count as u64);
        let box_by_gidx = self.txn.open_table(BOX_BY_GIDX)?;
        let boxes = self.txn.open_table(BOXES)?;
        let mut out = Vec::with_capacity(tx.output_count as usize);
        for i in 0..tx.output_count as u64 {
            let gidx = tx.first_out_gidx + i;
            let v = box_by_gidx
                .get(k_u64(gidx).as_slice())?
                .ok_or(StoreError::Corrupt("dangling box gidx in tx range"))?;
            let box_id = as_hash32(v.value())?;
            let row = boxes
                .get(box_id.as_slice())?
                .map(|v| BoxRow::decode(v.value()))
                .transpose()?
                .ok_or(StoreError::Corrupt("dangling box_by_gidx entry"))?;
            if row.tx_id != *tx_id {
                return Err(StoreError::Corrupt(
                    "box_by_gidx entry belongs to a different tx",
                ));
            }
            out.push((box_id, row));
        }
        Ok(out)
    }

    pub fn tree_row(&self, tree: &Hash32) -> Result<Option<TreeRow>, StoreError> {
        self.tree_row_checked(tree, || Ok(()))
    }

    pub fn tree_row_checked(
        &self,
        tree: &Hash32,
        mut check: impl FnMut() -> Result<(), StoreError>,
    ) -> Result<Option<TreeRow>, StoreError> {
        self.count_lookup(1, 1);
        let table = self.txn.open_table(ERGO_TREES)?;
        match table.get(tree.as_slice())? {
            Some(v) => Ok(Some(TreeRow::decode_checked(v.value(), &mut check)?)),
            None => Ok(None),
        }
    }

    /// Derives the tree hash for `address` under this store's network and looks it up in
    /// `ERGO_TREES`. An unparseable address — including one of the other network, whose
    /// prefix byte fails the decode — and one whose tree was never indexed both return
    /// `Ok(None)`: the two cases are not distinguishable through this API.
    pub fn tree_by_address(&self, address: &str) -> Result<Option<Hash32>, StoreError> {
        let Ok(xp_types::TreeHash(hash)) = xp_wire::tree::address_tree_hash(self.network, address)
        else {
            return Ok(None);
        };
        self.count_lookup(1, 1);
        let table = self.txn.open_table(ERGO_TREES)?;
        Ok(table.get(hash.as_slice())?.map(|_| hash))
    }

    pub fn balance(&self, tree: &Hash32) -> Result<Option<BalanceRow>, StoreError> {
        self.balance_admitted(tree, |_, _| Ok(()))
    }

    /// Admit encoded bytes and the declared token count before allocating balance tokens.
    /// This uses the same read transaction for admission and decoding.
    pub fn balance_admitted(
        &self,
        tree: &Hash32,
        mut admit: impl FnMut(usize, usize) -> Result<(), StoreError>,
    ) -> Result<Option<BalanceRow>, StoreError> {
        let table = self.txn.open_table(TREE_BALANCE)?;
        match table.get(tree.as_slice())? {
            Some(v) => {
                let bytes = v.value();
                // BalanceRow begins with nano:u64 and token_count:u32, both big-endian.
                let count = bytes
                    .get(8..12)
                    .ok_or(StoreError::Corrupt("truncated balance row"))?;
                let count = u32::from_be_bytes(count.try_into().unwrap()) as usize;
                admit(bytes.len(), count)?;
                Ok(Some(BalanceRow::decode(bytes)?))
            }
            None => Ok(None),
        }
    }

    /// Generic pager over a composite `(prefix, gidx)`-keyed index table (`TREE_BOXES`,
    /// `TREE_UNSPENT`, `TREE_TXS`, `TOKEN_BOXES`, `REGISTER_IDX`, ...): computes `(lo, hi)`
    /// from `prefix_range(prefix)`, tightens it by `cursor` (`Asc`: lower bound `cursor+1` inclusive; `Desc`: upper bound
    /// `cursor` exclusive), walks the range (`.rev()` for `Desc`), and resolves each entry's
    /// trailing gidx via `resolve` (a closure built once per query, so the tables it needs
    /// are opened once rather than once per row). `next_cursor` is set only when the page came back full
    /// (`items.len() == limit`), and `limit == 0` short-circuits to an empty page.
    ///
    /// `prefix` is a byte slice rather than a hash so the same pager serves `REGISTER_IDX`,
    /// whose prefix is the 33-byte `(reg, value_hash)` head.
    pub(crate) fn page_composite<T>(
        &self,
        table: Tbl,
        prefix: &[u8],
        cursor: Option<Gidx>,
        limit: usize,
        dir: Dir,
        resolve: impl FnMut(Gidx) -> Result<T, StoreError>,
    ) -> Result<Page<T>, StoreError> {
        self.page_composite_bounded(table, prefix, (cursor, None), limit, dir, resolve)
    }

    fn page_composite_bounded<T>(
        &self,
        table: Tbl,
        prefix: &[u8],
        bounds: (Option<Gidx>, Option<Gidx>),
        limit: usize,
        dir: Dir,
        mut resolve: impl FnMut(Gidx) -> Result<T, StoreError>,
    ) -> Result<Page<T>, StoreError> {
        let (cursor, end) = bounds;
        if limit == 0 {
            return Ok(Page {
                items: vec![],
                next_cursor: None,
            });
        }
        let index = self.txn.open_table(table)?;
        let (lo, hi) = prefix_range(prefix);
        let hi = end.map_or(hi, |end| k_prefix_gidx(prefix, end));
        if end.is_some_and(|end| {
            end == 0 || matches!(dir, Dir::Asc) && cursor.is_some_and(|c| c >= end - 1)
        }) {
            return Ok(Page {
                items: vec![],
                next_cursor: None,
            });
        }
        let mut items = Vec::new();
        let mut last_gidx = None;
        match dir {
            Dir::Asc => {
                let lo_key = match cursor {
                    Some(c) => k_prefix_gidx(prefix, c.saturating_add(1)),
                    None => lo,
                };
                for item in index.range::<&[u8]>((
                    Bound::Included(lo_key.as_slice()),
                    Bound::Excluded(hi.as_slice()),
                ))? {
                    if items.len() >= limit {
                        break;
                    }
                    let (k, _) = item?;
                    let gidx = crate::keys::gidx_of_composite(k.value())?;
                    items.push(resolve(gidx)?);
                    last_gidx = Some(gidx);
                }
            }
            Dir::Desc => {
                let hi_key = match cursor {
                    Some(c) => k_prefix_gidx(prefix, end.map_or(c, |end| c.min(end))),
                    None => hi,
                };
                for item in index
                    .range::<&[u8]>((
                        Bound::Included(lo.as_slice()),
                        Bound::Excluded(hi_key.as_slice()),
                    ))?
                    .rev()
                {
                    if items.len() >= limit {
                        break;
                    }
                    let (k, _) = item?;
                    let gidx = crate::keys::gidx_of_composite(k.value())?;
                    items.push(resolve(gidx)?);
                    last_gidx = Some(gidx);
                }
            }
        }
        let next_cursor = if items.len() == limit {
            last_gidx
        } else {
            None
        };
        Ok(Page { items, next_cursor })
    }

    pub fn tree_boxes(
        &self,
        tree: &Hash32,
        unspent_only: bool,
        cursor: Option<Gidx>,
        limit: usize,
        dir: Dir,
    ) -> Result<Page<(Hash32, BoxRow)>, StoreError> {
        let table = if unspent_only {
            TREE_UNSPENT
        } else {
            TREE_BOXES
        };
        let boxes = BoxResolver::open(&self.txn)?;
        self.page_composite(table, tree.as_slice(), cursor, limit, dir, |gidx| {
            boxes.get(gidx)
        })
    }

    /// Stream historical candidates without buffering an address's whole history.
    /// Returning false stops before the next indexed row is decoded.
    pub fn visit_history_candidates<E: From<StoreError>>(
        &self,
        tree: &Hash32,
        after: Option<Gidx>,
        unspent_only: bool,
        visit: impl FnMut(Hash32, BoxRow) -> Result<bool, E>,
    ) -> Result<(), E> {
        self.visit_history_candidates_admitted(tree, after, unspent_only, |_| Ok(()), visit)
    }

    /// Admit encoded box bytes before allocation and check cooperatively during decode.
    /// The callback receives zero bytes for deadline checks within each admitted row.
    pub fn visit_history_candidates_admitted<E: From<StoreError>>(
        &self,
        tree: &Hash32,
        after: Option<Gidx>,
        unspent_only: bool,
        mut admit: impl FnMut(usize) -> Result<(), StoreError>,
        mut visit: impl FnMut(Hash32, BoxRow) -> Result<bool, E>,
    ) -> Result<(), E> {
        let index = self
            .txn
            .open_table(if unspent_only {
                TREE_UNSPENT
            } else {
                TREE_BOXES
            })
            .map_err(StoreError::from)?;
        let boxes = BoxResolver::open(&self.txn)?;
        let (lo, hi) = prefix_range(tree);
        let lo = after.map(|g| k_prefix_gidx(tree, g)).unwrap_or(lo);
        let bound = if after.is_some() {
            Bound::Excluded(lo.as_slice())
        } else {
            Bound::Included(lo.as_slice())
        };
        for entry in index
            .range::<&[u8]>((bound, Bound::Excluded(hi.as_slice())))
            .map_err(StoreError::from)?
        {
            let (k, _) = entry.map_err(StoreError::from)?;
            let gidx = crate::keys::gidx_of_composite(k.value())?;
            let (id, row) = boxes.get_admitted(gidx, &mut admit)?;
            if row.gidx != gidx || row.tree_hash != *tree {
                return Err(StoreError::Corrupt("historical box index mismatch").into());
            }
            if !visit(id, row)? {
                break;
            }
        }
        Ok(())
    }

    pub fn tree_txs(
        &self,
        tree: &Hash32,
        cursor: Option<Gidx>,
        limit: usize,
        dir: Dir,
    ) -> Result<Page<(Hash32, TxRow)>, StoreError> {
        self.tree_txs_bounded(tree, cursor, limit, dir, None)
    }

    /// Historical address membership capped before resolving rows above the anchor.
    pub fn tree_txs_bounded(
        &self,
        tree: &Hash32,
        cursor: Option<Gidx>,
        limit: usize,
        dir: Dir,
        end: Option<Gidx>,
    ) -> Result<Page<(Hash32, TxRow)>, StoreError> {
        self.tree_txs_bounded_admitted(tree, cursor, limit, dir, end, |_| Ok(()))
    }

    /// Admit each encoded row before decoding; zero-byte callbacks during decoding
    /// allow the caller to enforce a deadline without copying an unbounded row.
    pub fn tree_txs_bounded_admitted(
        &self,
        tree: &Hash32,
        cursor: Option<Gidx>,
        limit: usize,
        dir: Dir,
        end: Option<Gidx>,
        mut admit: impl FnMut(usize) -> Result<(), StoreError>,
    ) -> Result<Page<(Hash32, TxRow)>, StoreError> {
        let by_gidx = self.txn.open_table(TX_BY_GIDX)?;
        let txs = self.txn.open_table(TXS)?;
        self.page_composite_bounded(
            TREE_TXS,
            tree.as_slice(),
            (cursor, end),
            limit,
            dir,
            |gidx| {
                let tx_id = as_hash32(tx_by_gidx_lookup(&by_gidx, gidx)?.as_slice())?;
                let result = self.resolve_tx_admitted(&txs, tx_id, &mut admit)?;
                if result.1.gidx != gidx {
                    return Err(StoreError::Corrupt("address transaction gidx mismatch"));
                }
                Ok(result)
            },
        )
    }

    /// Token history is served only from a fully anchored auxiliary index, never boxes.
    pub fn token_txs_bounded_admitted(
        &self,
        token: &Hash32,
        cursor: Option<Gidx>,
        limit: usize,
        dir: Dir,
        end: Option<Gidx>,
        mut admit: impl FnMut(usize) -> Result<(), StoreError>,
    ) -> Result<Page<(Hash32, TxRow)>, StoreError> {
        if !self.token_history_status()?.ready {
            return Err(StoreError::TokenHistoryNotReady);
        }
        let by_gidx = self.txn.open_table(TX_BY_GIDX)?;
        let txs = self.txn.open_table(TXS)?;
        self.page_composite_bounded(
            crate::token_history::TOKEN_TXS,
            token.as_slice(),
            (cursor, end),
            limit,
            dir,
            |gidx| {
                let id = as_hash32(tx_by_gidx_lookup(&by_gidx, gidx)?.as_slice())?;
                let result = self.resolve_tx_admitted(&txs, id, &mut admit)?;
                if result.1.gidx != gidx {
                    return Err(StoreError::Corrupt(
                        "token-history transaction gidx mismatch",
                    ));
                }
                Ok(result)
            },
        )
    }

    /// Richest trees by nano-erg balance, descending, capped at `limit`. With a cursor,
    /// resumes strictly below the `(nano, tree)` pair of the last item previously returned.
    #[allow(clippy::type_complexity)]
    pub fn richlist(
        &self,
        cursor: Option<(u64, Hash32)>,
        limit: usize,
    ) -> Result<(Vec<(Hash32, u64)>, Option<(u64, Hash32)>), StoreError> {
        let table = self.txn.open_table(RICH)?;
        let hi = cursor.map(|(nano, tree)| k_rich(nano, &tree));
        let hi_bound = match &hi {
            Some(h) => Bound::Excluded(h.as_slice()),
            None => Bound::Unbounded,
        };
        let mut items = Vec::new();
        let mut last = None;
        for item in table.range::<&[u8]>((Bound::Unbounded, hi_bound))?.rev() {
            if items.len() >= limit {
                break;
            }
            let (k, _) = item?;
            let key = k.value();
            if key.len() != 40 {
                return Err(StoreError::Corrupt("bad rich key width"));
            }
            let nano = u64::from_be_bytes(
                key[..8]
                    .try_into()
                    .map_err(|_| StoreError::Corrupt("bad rich key width"))?,
            );
            let tree = as_hash32(&key[8..])?;
            let balance = self
                .balance(&tree)?
                .ok_or(StoreError::Corrupt("rich entry missing balance"))?;
            self.required_tree(&tree)?;
            if balance.nano != nano {
                return Err(StoreError::Corrupt("rich balance mismatch"));
            }
            items.push((tree, nano));
            last = Some((nano, tree));
        }
        let next_cursor = if items.len() == limit { last } else { None };
        Ok((items, next_cursor))
    }

    /// Bounded, unhydrated rent references within the inclusive height interval. A single
    /// extra index key proves continuation without decoding another box. This intentionally
    /// does not apply token/value filters: callers admit each row before decoding and apply
    /// filters before their result cap, resuming after the last examined key.
    pub fn rent_candidates(
        &self,
        from_height: u32,
        to_height: u32,
        after: Option<(u32, Gidx)>,
        limit: usize,
    ) -> Result<RentCandidatePage, StoreError> {
        if limit == 0 || limit > 2_000 {
            return Err(StoreError::ReadLimit("rent_candidate_limit"));
        }
        if from_height > to_height || after.is_some_and(|(h, _)| h > to_height) {
            return Ok(RentCandidatePage {
                items: vec![],
                more: false,
            });
        }
        let table = self.txn.open_table(RENT_MATURES)?;
        let lo = k_rent(from_height, 0);
        let hi = k_rent(to_height, u64::MAX);
        let resume = after.map(|(height, gidx)| k_rent(height, gidx));
        let lower = match resume
            .as_ref()
            .filter(|key| key.as_slice() >= lo.as_slice())
        {
            Some(key) => Bound::Excluded(key.as_slice()),
            None => Bound::Included(lo.as_slice()),
        };
        let mut items = Vec::with_capacity(limit);
        for entry in table.range::<&[u8]>((lower, Bound::Included(hi.as_slice())))? {
            let (key, value) = entry?;
            let key = key.value();
            if key.len() != 12 {
                return Err(StoreError::Corrupt("invalid rent index key width"));
            }
            let box_id = as_hash32(value.value())?;
            if items.len() == limit {
                return Ok(RentCandidatePage { items, more: true });
            }
            items.push(RentCandidate {
                maturity_height: rent_key_height(key)?,
                gidx: crate::keys::gidx_of_composite(key)?,
                box_id,
            });
        }
        Ok(RentCandidatePage { items, more: false })
    }

    /// Box ids maturing for rent at heights `[from_height, from_height + span)`, oldest first,
    /// capped at `limit` results.
    pub fn rent_matures_range(
        &self,
        from_height: u32,
        span: u32,
        limit: usize,
    ) -> Result<Vec<(u32, Hash32)>, StoreError> {
        let table = self.txn.open_table(RENT_MATURES)?;
        let lo = k_rent(from_height, 0);
        let hi = k_rent(from_height.saturating_add(span), 0);
        let mut out = Vec::new();
        for item in table.range(lo.as_slice()..hi.as_slice())? {
            if out.len() >= limit {
                break;
            }
            let (k, v) = item?;
            let key = k.value();
            let height = rent_key_height(key)?;
            let id = as_hash32(v.value())?;
            self.box_by_id(&id)?
                .ok_or(StoreError::Corrupt("rent entry missing box"))?;
            out.push((height, id));
        }
        Ok(out)
    }

    /// Every `RENT_MATURES` entry with `mature_height <= at_height`, ascending by
    /// `(mature_height, gidx)`; `cursor` (when given) is exclusive.
    #[allow(clippy::type_complexity)]
    pub fn rent_eligible(
        &self,
        at_height: u32,
        cursor: Option<(u32, Gidx)>,
        limit: usize,
    ) -> Result<(Vec<(u32, Hash32)>, Option<(u32, Gidx)>), StoreError> {
        let table = self.txn.open_table(RENT_MATURES)?;
        let lo = match cursor {
            Some((mature, gidx)) => k_rent(mature, gidx.saturating_add(1)),
            None => k_rent(0, 0),
        };
        // Upper bound: everything up to and including `at_height` — use `at_height + 1` as
        // the exclusive bound, saturating so `at_height == u32::MAX` still covers it.
        let hi = k_rent(at_height.saturating_add(1), 0);
        let mut items = Vec::new();
        let mut last = None;
        for item in table.range(lo.as_slice()..hi.as_slice())? {
            if items.len() >= limit {
                break;
            }
            let (k, v) = item?;
            let key = k.value();
            let mature = rent_key_height(key)?;
            let gidx = crate::keys::gidx_of_composite(key)?;
            let id = as_hash32(v.value())?;
            self.box_by_id(&id)?
                .ok_or(StoreError::Corrupt("rent entry missing box"))?;
            items.push((mature, id));
            last = Some((mature, gidx));
        }
        let next_cursor = if items.len() == limit { last } else { None };
        Ok((items, next_cursor))
    }
}

/// The `BOX_BY_GIDX` and `BOXES` handles a box-valued [`Reader::page_composite`] pager needs,
/// opened once per query rather than once per row: a full 500-row page would otherwise cost a
/// thousand table opens. Used by every box-valued pager — `tree_boxes`, `token_boxes`,
/// `template_boxes` and `boxes_by_register`.
pub(crate) struct BoxResolver {
    by_gidx: ReadOnlyTable<&'static [u8], &'static [u8]>,
    boxes: ReadOnlyTable<&'static [u8], &'static [u8]>,
}

impl BoxResolver {
    pub(crate) fn open(txn: &ReadTransaction) -> Result<BoxResolver, StoreError> {
        Ok(BoxResolver {
            by_gidx: txn.open_table(BOX_BY_GIDX)?,
            boxes: txn.open_table(BOXES)?,
        })
    }

    /// The `(box_id, BoxRow)` a composite index entry's trailing gidx names. A gidx with no
    /// `BOX_BY_GIDX` entry, or one naming a box with no `BOXES` row, is [`StoreError::Corrupt`].
    pub(crate) fn get(&self, gidx: Gidx) -> Result<(Hash32, BoxRow), StoreError> {
        self.get_admitted(gidx, &mut |_| Ok(()))
    }

    fn get_admitted(
        &self,
        gidx: Gidx,
        admit: &mut impl FnMut(usize) -> Result<(), StoreError>,
    ) -> Result<(Hash32, BoxRow), StoreError> {
        let box_id = as_hash32(box_by_gidx_lookup(&self.by_gidx, gidx)?.as_slice())?;
        let row = self
            .boxes
            .get(box_id.as_slice())?
            .map(|v| {
                admit(v.value().len())?;
                BoxRow::decode_checked(v.value(), || admit(0))
            })
            .transpose()?
            .ok_or(StoreError::Corrupt("dangling gidx->box_id entry"))?;
        Ok((box_id, row))
    }
}

/// Leading big-endian maturity height of a `RENT_MATURES` key (see `keys::k_rent`), failing
/// with [`StoreError::Corrupt`] rather than panicking on a short key.
fn rent_key_height(key: &[u8]) -> Result<u32, StoreError> {
    let head = key
        .get(..4)
        .ok_or(StoreError::Corrupt("rent key shorter than 4 bytes"))?;
    crate::meta_u32(head)
}

fn box_by_gidx_lookup(
    table: &impl ReadableTable<&'static [u8], &'static [u8]>,
    gidx: Gidx,
) -> Result<Vec<u8>, StoreError> {
    table
        .get(k_u64(gidx).as_slice())?
        .map(|v| v.value().to_vec())
        .ok_or(StoreError::Corrupt(
            "dangling tree index -> box_by_gidx entry",
        ))
}

fn tx_by_gidx_lookup(
    table: &impl ReadableTable<&'static [u8], &'static [u8]>,
    gidx: Gidx,
) -> Result<Vec<u8>, StoreError> {
    table
        .get(k_u64(gidx).as_slice())?
        .map(|v| v.value().to_vec())
        .ok_or(StoreError::Corrupt(
            "dangling tree index -> tx_by_gidx entry",
        ))
}

/// The chain-spec genesis records recognized for `network`, in box-id/value order.
/// Mainnet's are [`MAINNET_GENESIS`]; testnet's are [`TESTNET_GENESIS`]. Supply and exact
/// history apply only when the store's own network's records are present and unaltered.
pub fn genesis_records(network: Network) -> &'static [(&'static str, u64)] {
    match network {
        Network::Mainnet => &MAINNET_GENESIS,
        Network::Testnet => &TESTNET_GENESIS,
    }
}

/// Ergo testnet's chain-spec genesis boxes, read from the testnet node's own
/// `GET /utxo/genesis` (2026-12-10). The emission and foundation boxes are byte-identical
/// to mainnet's — same trees, same values, same ids — so the genesis total is the same
/// 97,739,925 ERG; the third 1 ERG box differs (testnet's is the "chaos reigns" tribute
/// box `3bfaf76c…`, not mainnet's no-premine proof `b8ce8cfe…`). Recognition verifies
/// id, value, zero creator and height 0 against the live store, so wrong constants fail
/// closed (no supply figure, no exact history) rather than misreporting.
pub const TESTNET_GENESIS: [(&str, u64); 3] = [
    (
        "b69575e11c5c43400bfead5976ee0d6245a1168396b2e2a4f384691f275d501c",
        xp_types::GENESIS_EMISSION_NANO,
    ),
    // Testnet's 1 ERG genesis box: a tribute box with register text, not mainnet's
    // no-premine proof. The value is what supply accounting needs: 1 ERG.
    (
        "3bfaf76c824df668822dfce71abaf688d0281f91c3ac2a271f92fa28c3efaac7",
        xp_types::GENESIS_NO_PREMINE_NANO,
    ),
    (
        "5527430474b673e4aafb08e0079c639de23e6a17e87edd00f78662b43c88aeda",
        xp_types::GENESIS_FOUNDATION_NANO,
    ),
];

/// Identities are retained in BOXES even after spending; not inferred from tx id zero.
pub const MAINNET_GENESIS: [(&str, u64); 3] = [
    (
        "b69575e11c5c43400bfead5976ee0d6245a1168396b2e2a4f384691f275d501c",
        xp_types::GENESIS_EMISSION_NANO,
    ),
    (
        "b8ce8cfe331e5eadfb0783bdc375c94413433f65e1e45857d71550d42e4d83bd",
        xp_types::GENESIS_NO_PREMINE_NANO,
    ),
    (
        "5527430474b673e4aafb08e0079c639de23e6a17e87edd00f78662b43c88aeda",
        xp_types::GENESIS_FOUNDATION_NANO,
    ),
];
