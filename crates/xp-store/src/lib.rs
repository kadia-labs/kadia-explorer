pub mod apply;
mod capacity;
pub use capacity::DEFAULT_REGISTER_INDEX_CEILING;
pub(crate) mod extras;
pub mod genesis;
pub mod keys;
pub mod read;
mod read_tokens;
mod reparse;
pub mod rollback;
pub mod rows;
pub mod tables;
pub mod token_history;
pub mod token_search;
pub(crate) mod tokens;

pub use apply::{is_fee_tree, FEE_TREE_HASH, FEE_TREE_HEX};
pub use read::Reader;
pub use reparse::ReparseReport;

use blake2::digest::{consts::U32, Digest};
use blake2::Blake2b;
use redb::{Database, ReadableTable, TableHandle};
use std::path::Path;
use tables::*;
use xp_types::{Hash32, Network};

/// Begins every write the store makes. Each commit made this way saves redb's allocator state
/// (quick-repair, which implies two-phase commit), so reopening after a crash, an OOM kill or a
/// SIGKILL loads that state instead of walking every page to rebuild it: a full repair of the
/// 83 GB production store took hours (2026-11-28). A durable commit made without it deletes the
/// saved state, so no write may bypass this.
pub(crate) fn begin_write(db: &Database) -> Result<redb::WriteTransaction, StoreError> {
    let mut txn = db.begin_write()?;
    txn.set_quick_repair(true);
    Ok(txn)
}

type Blake2b256 = Blake2b<U32>;

/// Number of trailing block heights for which an [`rows::UndoRow`] is retained, bounding how
/// deep a chain fork can be rolled back before a full reindex is required.
pub const ROLLBACK_WINDOW: u32 = 1_000;

/// Decodes a big-endian `u32` from an exactly-4-byte slice (a stored meta counter or a key's
/// height component), failing with [`StoreError::Corrupt`] instead of panicking on a
/// wrong-width value.
pub(crate) fn meta_u32(b: &[u8]) -> Result<u32, StoreError> {
    Ok(u32::from_be_bytes(
        b.try_into()
            .map_err(|_| StoreError::Corrupt("bad meta width"))?,
    ))
}

/// Decodes a big-endian `u64` from an exactly-8-byte slice (a stored meta counter), failing
/// with [`StoreError::Corrupt`] instead of panicking on a wrong-width value.
pub(crate) fn meta_u64(b: &[u8]) -> Result<u64, StoreError> {
    Ok(u64::from_be_bytes(
        b.try_into()
            .map_err(|_| StoreError::Corrupt("bad meta width"))?,
    ))
}

/// Decodes an exactly-1-byte meta value (the stored network tag), failing with
/// [`StoreError::Corrupt`] on any other width.
pub(crate) fn meta_u8(b: &[u8]) -> Result<u8, StoreError> {
    match b {
        [v] => Ok(*v),
        _ => Err(StoreError::Corrupt("bad meta width")),
    }
}

pub struct Store {
    #[cfg(feature = "test-lookup-counts")]
    pub(crate) lookups: std::sync::Arc<[std::sync::atomic::AtomicU64; 3]>,
    db: Database,
    // Serialize commit and cache publication; scrapes never take this writer lock.
    register_cache_writer: std::sync::Mutex<()>,
    register_entries_cache: std::sync::atomic::AtomicU64,
    #[cfg(feature = "test-lookup-counts")]
    read_transactions: std::sync::atomic::AtomicU64,
    register_index_ceiling: Option<u64>,
    network: Network,
}

impl Store {
    /// Last published committed occupancy; atomic-only, never opens a read transaction.
    pub fn cached_register_index_entries(&self) -> u64 {
        self.register_entries_cache
            .load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(feature = "test-lookup-counts")]
    pub fn read_transaction_count(&self) -> u64 {
        self.read_transactions
            .load(std::sync::atomic::Ordering::Relaxed)
    }
    /// Test-only box/tree/token enrichment reads, scoped to this store.
    #[cfg(feature = "test-lookup-counts")]
    pub fn lookup_counts(&self) -> [u64; 3] {
        std::array::from_fn(|i| self.lookups[i].load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Opens (creating if absent) the redb database at `path`, ensuring every table in
    /// [`tables::ALL`] exists. On a fresh database the current [`tables::SCHEMA_VERSION`] is
    /// recorded; on an existing one a mismatched version is refused.
    ///
    /// Also refuses a store written before chain-spec genesis seeding existed. Such a store
    /// has the same schema version (nothing about the table layout changed) but was built on
    /// the old tolerance for a missing input at height 1, so its genesis-tree balances are
    /// wrong and no amount of further indexing repairs them. It is identified by having
    /// indexed at least one block while being neither genesis-seeded nor explicitly partial —
    /// a combination the current code cannot produce.
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        Self::open_with_register_index_ceiling(path, DEFAULT_REGISTER_INDEX_CEILING)
    }

    /// Opens with an optional exclusive register-entry ceiling. None is unbounded.
    /// Refuses an explicitly configured ceiling below
    /// committed occupancy; equality blocks subsequent apply until raised.
    pub fn open_with_register_index_ceiling(
        path: &Path,
        ceiling: Option<u64>,
    ) -> Result<Store, StoreError> {
        Self::open_with_network(path, ceiling, Network::Mainnet)
    }

    /// Opens (creating if absent) the redb database at `path` for one [`Network`]: a fresh
    /// database records the network in its meta table ([`tables::META_NETWORK`]); an
    /// existing one must hold the same network tag or the open is refused, so a database
    /// built for one chain can never be opened by a process configured for the other.
    /// Stores written before network metadata existed are mainnet stores (their tree rows
    /// hold mainnet addresses): they open as mainnet without being written to, and are
    /// refused as testnet.
    pub fn open_with_network(
        path: &Path,
        ceiling: Option<u64>,
        network: Network,
    ) -> Result<Store, StoreError> {
        use redb::ReadableTableMetadata;
        let db = Database::create(path)?;
        let txn = begin_write(&db)?;
        for t in ALL {
            txn.open_table(t)?;
        }
        {
            let mut meta = txn.open_table(META)?;
            let existing = meta
                .get(META_SCHEMA)?
                .map(|v| meta_u32(v.value()))
                .transpose()?;
            let stored_network = meta
                .get(META_NETWORK)?
                .map(|v| meta_u8(v.value()))
                .transpose()?;
            match existing {
                None => {
                    meta.insert(META_SCHEMA, keys::k_u32(SCHEMA_VERSION).as_slice())?;
                    // Only a freshly created database records its network; existing
                    // stores are never written to here (see the legacy arm below).
                    meta.insert(META_NETWORK, &[network.tag()][..])?;
                }
                Some(v) if v == SCHEMA_VERSION => match stored_network {
                    // Nothing is written to a pre-metadata store: it stays byte-identical.
                    None if network == Network::Mainnet => {}
                    None => {
                        return Err(StoreError::LegacyStoreNeedsMainnet {
                            configured: network.name(),
                        });
                    }
                    Some(tag) => {
                        let stored =
                            Network::from_tag(tag).ok_or(StoreError::Corrupt("bad network tag"))?;
                        if stored != network {
                            return Err(StoreError::NetworkMismatch {
                                stored: stored.name(),
                                configured: network.name(),
                            });
                        }
                    }
                },
                Some(_) => return Err(StoreError::Corrupt("schema version mismatch")),
            }
            if meta.get(META_INDEXED_HEIGHT)?.is_some()
                && meta.get(META_GENESIS_SEEDED)?.is_none()
                && meta.get(META_PARTIAL_FROM)?.is_none()
            {
                return Err(StoreError::Corrupt(
                    "store predates genesis seeding; delete explorer.redb and resync",
                ));
            }
        }
        let entries = txn.open_table(REGISTER_IDX)?.len()?;
        if let Some(ceiling) = ceiling {
            if ceiling < entries {
                return Err(StoreError::RegisterCapacityConfig { entries, ceiling });
            }
        }
        token_search::prepare_write(&txn)?;
        token_history::prepare_write(&txn)?;
        txn.commit()?;
        Ok(Store {
            register_cache_writer: std::sync::Mutex::new(()),
            register_entries_cache: std::sync::atomic::AtomicU64::new(entries),
            #[cfg(feature = "test-lookup-counts")]
            read_transactions: Default::default(),
            register_index_ceiling: ceiling,
            db,
            network,
            #[cfg(feature = "test-lookup-counts")]
            lookups: Default::default(),
        })
    }

    /// The network this store was opened for: the chain its tree rows, genesis records
    /// and supply figures describe.
    pub fn network(&self) -> Network {
        self.network
    }

    /// Height of the last block applied, or `None` for an empty store.
    pub fn indexed_height(&self) -> Result<Option<u32>, StoreError> {
        let txn = self.begin_read()?;
        let meta = txn.open_table(META)?;
        meta.get(META_INDEXED_HEIGHT)?
            .map(|v| meta_u32(v.value()))
            .transpose()
    }

    /// Ergo tree hash of the chain-spec emission box (see
    /// [`tables::META_EMISSION_TREE_HASH`]), read once at startup by the API.
    pub fn emission_tree_hash(&self) -> Result<Option<Hash32>, StoreError> {
        read::Reader::new(self)?.emission_tree_hash()
    }

    pub fn header_id_at(&self, height: u32) -> Result<Option<Hash32>, StoreError> {
        let txn = self.begin_read()?;
        let headers = txn.open_table(HEADERS)?;
        match headers.get(keys::k_u32(height).as_slice())? {
            Some(v) => Ok(Some(rows::HeaderRow::decode(v.value())?.id)),
            None => Ok(None),
        }
    }

    pub fn begin_read(&self) -> Result<redb::ReadTransaction, StoreError> {
        #[cfg(feature = "test-lookup-counts")]
        self.read_transactions
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(self.db.begin_read()?)
    }

    /// Hashes every `(table name, key, value)` triple across every table in [`tables::ALL`]
    /// except [`tables::UNDO`] (whose contents are rollback bookkeeping, not indexed state),
    /// in table order and key order within each table, using blake2b256. Two stores with an
    /// identical fingerprint hold identical indexed state; used by tests to verify that
    /// applying and then rolling back a block is a true identity on the store's content.
    pub fn fingerprint(&self) -> Result<Hash32, StoreError> {
        let txn = self.begin_read()?;
        let mut hasher = Blake2b256::new();
        for t in ALL {
            if t.name() == UNDO.name() {
                continue;
            }
            let table = txn.open_table(t)?;
            hasher.update(t.name().as_bytes());
            for entry in table.range::<&[u8]>(..)? {
                let (k, v) = entry?;
                let (kb, vb) = (k.value(), v.value());
                // Length-prefix each key/value so a byte moved across a key/value boundary
                // (e.g. a shorter key immediately followed by bytes matching what the old
                // value's prefix looked like) can't produce the same hash input.
                hasher.update((kb.len() as u32).to_be_bytes());
                hasher.update(kb);
                hasher.update((vb.len() as u32).to_be_bytes());
                hasher.update(vb);
            }
        }
        Ok(hasher.finalize().into())
    }

    /// Seeds an empty store with a synthetic tip header at `height` whose id is `id`, so tests
    /// can exercise `apply_batch`'s contiguous-height / parent-id checks against a chosen
    /// starting point without replaying real history. Also marks the store as partial (see
    /// [`tables::META_PARTIAL_FROM`]), so `apply_batch` tolerates the first applied block's
    /// inputs being boxes older than the seed point — exactly the tests' situation, since no
    /// box data is seeded. Use [`Store::seed_header_only_for_tests`] to seed without that
    /// tolerance.
    #[doc(hidden)]
    pub fn seed_for_tests(&self, height: u32, id: Hash32) -> Result<(), StoreError> {
        self.seed_impl(height, id, true)
    }

    /// Like [`Store::seed_for_tests`] but does NOT mark the store partial, so a missing input
    /// at the next applied height is treated as real corruption. For tests that need to
    /// exercise that corruption check without replaying from genesis.
    #[doc(hidden)]
    pub fn seed_header_only_for_tests(&self, height: u32, id: Hash32) -> Result<(), StoreError> {
        self.seed_impl(height, id, false)
    }

    fn seed_impl(&self, height: u32, id: Hash32, partial: bool) -> Result<(), StoreError> {
        let txn = begin_write(&self.db)?;
        token_search::prepare_write(&txn)?;
        token_history::prepare_write(&txn)?;
        {
            let hrow = rows::HeaderRow {
                id,
                parent_id: [0; 32],
                timestamp: 0,
                difficulty: 0,
                miner_pk: [0; 33],
                tx_count: 0,
                first_tx_gidx: 0,
                size: 0,
                fees: 0,
                reward: 0,
                version: 0,
                raw_json: String::new(),
            };
            txn.open_table(HEADERS)?
                .insert(keys::k_u32(height).as_slice(), hrow.encode().as_slice())?;
            txn.open_table(HEADER_BY_ID)?
                .insert(id.as_slice(), keys::k_u32(height).as_slice())?;
            let mut meta = txn.open_table(META)?;
            meta.insert(META_INDEXED_HEIGHT, keys::k_u32(height).as_slice())?;
            // The gidx counters are written explicitly, even though `apply_batch` reads an
            // absent key as 0: `rollback_to` always writes them back, so a seeded store that
            // left them absent would not be byte-identical to itself after an apply and a
            // rollback — which is exactly what the identity tests compare.
            meta.insert(META_NEXT_BOX_GIDX, keys::k_u64(0).as_slice())?;
            meta.insert(META_NEXT_TX_GIDX, keys::k_u64(0).as_slice())?;
            if partial {
                meta.insert(META_PARTIAL_FROM, keys::k_u32(height).as_slice())?;
            }
        }
        token_search::finish_write(&txn)?;
        token_history::finish_write(&txn)?;
        txn.commit()?;
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("token-name index is not ready")]
    TokenSearchNotReady,
    #[error("token history index is not ready")]
    TokenHistoryNotReady,
    #[error("invalid token-name search: {0}")]
    InvalidTokenSearch(&'static str),
    #[error("local register index capacity: {existing} existing + {additional} prospective entries reaches ceiling {ceiling}; raise register_index_ceiling above this total and restart ingest")]
    RegisterCapacity {
        existing: u64,
        additional: u64,
        ceiling: u64,
    },
    #[error("local register index capacity: entry count overflow")]
    RegisterCountOverflow,
    #[error("register_index_ceiling {ceiling} is below current occupancy {entries}; set it to at least {entries} (above occupancy plus the next batch to resume)")]
    RegisterCapacityConfig { entries: u64, ceiling: u64 },
    #[error("read admission: {0}")]
    ReadLimit(&'static str),
    #[error("redb: {0}")]
    Redb(String),
    #[error("corrupt row: {0}")]
    Corrupt(&'static str),
    /// The database records a different network than the one configured for this process.
    #[error(
        "store was created for the {stored} network; refusing to open it as {configured} (point the config at the network the store was built for, or start a fresh store for {configured})"
    )]
    NetworkMismatch {
        stored: &'static str,
        configured: &'static str,
    },
    /// A store written before network metadata existed holds mainnet addresses in its tree
    /// rows, so it can only ever be opened as mainnet.
    #[error(
        "store predates network metadata and holds mainnet addresses; it can only be opened as mainnet, not as {configured}"
    )]
    LegacyStoreNeedsMainnet { configured: &'static str },
    /// A maintenance request that does not fit this store (see [`Store::reparse_fallback_trees`]).
    #[error("reparse refused: {0}")]
    ReparseRefused(String),
    /// Fork depth in blocks: the requested rollback distance, or the observed distance
    /// searched without finding a common ancestor (a lower bound on the fork depth).
    #[error("fork depth {0} blocks: rollback unavailable (rollback window: {ROLLBACK_WINDOW} blocks); reindex required")]
    ReindexRequired(u32),
    #[error("parent mismatch at height {height}: have {have}, block says {want}")]
    ParentMismatch {
        height: u32,
        have: String,
        want: String,
    },
    #[error("wire: {0}")]
    Wire(#[from] xp_wire::WireError),
}

macro_rules! from_redb_error {
    ($($ty:ty),* $(,)?) => {
        $(
            impl From<$ty> for StoreError {
                fn from(e: $ty) -> Self {
                    StoreError::Redb(e.to_string())
                }
            }
        )*
    };
}

from_redb_error!(
    redb::Error,
    redb::TableError,
    redb::StorageError,
    redb::TransactionError,
    redb::CommitError,
    redb::DatabaseError,
);
