# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Kadia house style

- `feat(frontend)`: the explorer takes the look of the other Kadia apps (kadia-web
  `packages/ui/css/app.css`) and drops its four earlier styles: Original, Aurora, Atelier and
  Prism.
  - Kadia's product bar (Kadia, DEX, Governance, Lending, Portfolio, Oracle, Faucet, Docs,
    Explorer) sits above a sticky cream app bar with the serif k, KADIA. and centred pill tabs.
    Seven sections are tabs, and the other seven are under a More tab, by keyboard too.
  - Cream paper and white cards, forest ink, a lime signal. Manrope headings over DM Sans
    (self-hosted, SIL OFL 1.1). Tables have small mono column heads, and buttons and controls
    are pills. The receipt's net-change card is one of Kadia's always-dark forest panels.
  - Kadia's dark palette in dark mode. On phones the bottom tab bar stays the navigation, and
    the product bar shows from 600px up.
  - The Style button becomes Density (standard or compact). A saved earlier style is ignored.
    The earlier styles' stylesheets (4,367 lines) and fonts (Space Grotesk, Instrument Serif,
    Cormorant Garamond) are removed, as are Prism's spatial box-flow beams and its habit of
    opening receipts on the box flow.
  - Components still carry inert rules for the old styles' attribute values; they match
    nothing now and can go in a later cleanup.
- `fix(frontend)`: a hash-selected tab (`/address/…#rent`) stays fully revealed when the
  web fonts arrive after the tab strip was scrolled to it. The strip now also watches the
  selected tab's size, since a font swap widens the tabs without resizing the strip. An e2e
  test delays the fonts by 1.5 s; before the fix the Rent tab ended 73% visible.

### Real addresses and templates for ErgoTree v3 contracts

- `fix(store)`: `Store::reparse_fallback_trees` rewrites tree rows an ergo-lib build stored as
  the fallback for trees this build parses (every ErgoTree v3 tree in the production store),
  in one quick-repair transaction. Their boxes' `TEMPLATE_BOXES`/`TEMPLATE_UNSPENT` keys move
  off the zero template. Each affected `TEMPLATES` row (count, unspent, first seen, example
  tree) is recomputed from its index keys. Each retained undo row gets the template entries
  `apply` would have recorded, so a rollback inside the window restores the right counts.
  The row counts are checked against the index first, and a store that disagrees is refused
  unchanged. `tests/reparse.rs` applies the same mainnet blocks to a store holding fallback
  rows and to one holding parsed rows, reparses the first, and requires both to be identical
  in every table and undo row, including after rollbacks across the reparse and
  re-application. Three mutations (no undo rewrite, an off-by-one spend height, the zero
  template left alone) each fail it.
- `feat(tools)`: `tree-reparse <stopped-store> <tree-parity.jsonl> [--apply]` reparses
  exactly the trees a complete `tree-parity` run of the same store state classed
  `fallback_now_parses`. It is a dry run without `--apply`.
- `fix(store)`: the reparse handles the chain-spec genesis boxes. They belong to no
  transaction (all-zero tx id, no `TXS` row) and were indexed at height 0, so the reparse now
  counts them at height 0 in a genesis-seeded store instead of refusing with "box without
  its transaction". On production it refused this way, changing nothing: six fallback trees
  (`sigmaProp` of a segregated constant) move to the template of the genesis no-premine box.
  The reparse tests now seed genesis in both stores. Store A's genesis emission box is
  indexed under the zero template, and one fixture output shares the no-premine box's
  template, so the reparse meets genesis boxes in both its moved boxes and a target
  template's existing boxes. Without the fix, four of the five tests fail with the
  production error.

### ErgoTree v3 rows in the tree-parity check

- `fix(tools)`: `tree-parity` names a class for each differing row. `fallback_now_parses` is
  a row an ergo-lib build stored as the fallback (zero template hash, hex address, kind Other)
  for a tree the node's crates now parse; ergo-lib 0.x stops at ErgoTree v2, so every v3 tree
  in the production store has one (at least 1,200 since 2026-11-01). `noncanonical` is the
  re-serialised tree class from the node-crates move, and `unexplained` is everything else.
  The summary counts each class and the fallback rows by tree header byte. The rows keep their
  stored values; rewriting them is a separate migration.
- `perf(tools)`: the read-only store tools read with `pread` instead of one locked descriptor,
  and `tree-parity` scans the tree table in 256 key ranges with 16 readers. The production
  volume serves about 1,000 random page reads/s to one reader and about 8,000/s with eight in
  flight, and the check runs while the API is drained.
- `test(wire)`: a v3 output from height 1926708 (`tests/fixtures/boxes/a0be8c3f….json`)
  parses with the node's crates, not with ergo-lib, and gets the node's address.

### What happened, in one sentence

- `feat(frontend)`: the transaction receipt opens with a plain sentence built only from what
  the receipt already establishes (net change per address, the transaction kind, the Spectrum
  and Rosen decoders): "3 ERG moved from 9fAlic…aaaa to 9hBobb…bbbb (fee 0.0011 ERG).",
  "9fAlic…aaaa gave 10 ERG and received 300 SigUSD from PoolSc…pppp", "Minted 1,000 …",
  "Storage rent was collected from 1 box …", "Places a Spectrum order to swap 10 ERG.". It
  states amounts and addresses, never intent or ownership; the fee is stated once and never
  attributed; with an unindexed input it says the movement is not established.

### Fast recovery after a crash

- `fix(store)`: every write saves redb's allocator state (quick-repair, with two-phase commit)
  through one `begin_write` helper, so a store killed without closing (OOM kill, SIGKILL,
  power loss) reopens by loading that state instead of a full repair, which walks every page.
  A durable commit made without it deletes the saved state, so no write bypasses the helper.
  Cost measured on a 4.3 GB store: a durable commit takes about 7 ms instead of 2 ms; at tip
  that is one commit per block. `tests/quick_repair.rs` aborts a child process after a commit
  and requires the reopen to need no repair, with a control that does need one.

### Clean store close on exit

- `fix(explorer)`: exit waits up to 60 s for blocking work still holding the store, then
  closes it. An API read runs on the blocking pool and outlives a request that timed out;
  `main` called `process::exit` while such a read held the store, so redb's destructor never
  ran and the file stayed flagged for repair. Repair is a full scan of every page: on the
  83 GB production store, at about 1,000 random 4 KiB reads per second, hours of downtime
  (2026-11-28). Exit now logs `store closed`, or the number of handles still open.

### Tree identity from the Rust node's crates

- `refactor(wire,store)`: ErgoTrees and addresses are read with the Rust Ergo node's own
  `ergo-ser` (arkadianet/ergo v0.13.0) instead of ergo-lib (sigma-rust), the stack kadia-ergo
  and ergo-forge already use. ergo-lib is now a test-only reference for the values the store
  was built with; the explorer binary no longer links it. Toolchain 1.96.0 → 1.99.0 (the
  node's minimum).
- `fix(wire)`: a non-canonically encoded tree gets the template hash and P2S address the node
  gives it. ergo-lib re-serialised the tree first, so both values described a different tree:
  box `e75700ef…` (block 1702686) showed the 12-character address `3Exx4nCcyHmF` and a
  template under which the node lists no box. Rows already stored keep the values they were
  written with; `examples/tree-parity` lists every stored row this build would derive
  differently, and must be run against the quiesced store before this build takes it over.
- `fix(explorer)`: runtime threads get 8 MiB stacks. Tree parsing recurses once per nesting
  level up to the consensus cap of 110; a release build needs about 1 MiB for that, against
  tokio's 2 MiB default. Debug test threads get the same via `.cargo/config.toml`.
- P2SH addresses are refused by address lookups (`decode_address_to_tree_hash`): they name a
  script hash, not a tree that can be indexed. ergo-lib re-derives a P2SH-shaped tree as P2S
  (tested), so stored rows should carry no P2SH address; `tree-parity` would report one.

### Correctness fixes from the 2026-09-12 gap audit

- `fix(ingest)`: an unresolvable fork now exits `3`, not `1`. `ForkCheck::TooDeep` raised an
  untyped error, so `needs_reindex` never matched and the documented
  `RestartPreventExitStatus=3` never fired for the one condition it exists for — a store that
  only a reindex can fix would restart-loop forever. The variant now carries the observed fork
  depth and raises `StoreError::ReindexRequired`, and that error names the depth and the window
  separately so its number means the same thing whichever path raised it.
- `fix(api,frontend)`: truncated address rent no longer claims to be the earliest-maturing.
  `/v1/addresses/{addr}/rent` scans up to `RENT_SCAN_CAP` boxes **in insertion order** and only
  then sorts by maturity, so an unscanned box can mature sooner; the UI said the opposite.

- `fix(ingest)`: `/v1/status` no longer reports a healthy source while the source is failing.
  `source_error` was set and cleared only by `best_height()`, so a node whose `/info` kept
  answering while block bodies failed showed a fresh, error-free source indefinitely. Every
  source operation now feeds one failure streak, reported after three consecutive failures, and
  only an attempt that the source actually answered clears it — an answering `/info` cannot.
  The fork check distinguishes "the source said no block here" from "the source was never
  consulted", so the short-chain path cannot clear a live error.
- `fix(explorer)`: a server that fails at runtime no longer exits `0`. The error was logged and
  discarded, and the exit code came from the ingest outcome alone, so a supervisor read a dead
  server as an intentional clean exit. Ingest failures keep precedence, so `3` still survives a
  simultaneous server failure.

### Plan 3a — ops hardening

- `feat(api)`: address transaction list returns lightweight summaries (`TxSummaryDto`), no
  box resolution — `GET /v1/addresses/{addr}/txs` no longer times out on high-activity
  addresses. `GET /v1/txs/{id}` and the block/global transaction lists are unchanged.
- `feat(api)`: token bucket, CIDR allowlist and proxy-aware client key; per-IP rate limiting
  with trusted proxies and an allowlist (`crates/xp-api/src/limit.rs`) — `429 Too Many
  Requests` with `Retry-After` once a key's bucket is empty, allowlisted keys never limited.
- `fix(api)`: guard the token bucket against non-positive/NaN rates; normalise the
  `client_key` peer address; connect-info wiring, all `X-Forwarded-For` lines, a capped
  bucket map.
- `feat(api)`: bound concurrent blocking store reads via a semaphore
  (`api.max_inflight_reads`) — `503 Service Unavailable` with `Retry-After: 1` when the pool
  is saturated, instead of queuing behind the existing 5 s timeout.
- `fix(api)`: release the `inflight_reads` permit via `Drop`, not a sequential decrement.
- `feat(explorer)`: optional `[api]` config section (`max_inflight_reads`,
  `trusted_proxies`, `[api.rate_limit]` with `per_second`/`burst`/`allowlist`) parsed into
  `xp_api::ApiConfig`; invalid CIDR/IP strings fail at startup like other config errors.
- `feat(frontend)`: address page consumes the summary DTO; status page shows
  `inflight_reads` and `rate_limited_total`.
- Commits: `49c7609`, `5582535`, `dd6c38d`, `cf413fc`, `a9c3400`, `fa969b9`, `b45e192`,
  `29f4122`, `4be4731`.

### Plan 1 — explorer core

- Indexed an Ergo node's blocks (via the Rust/Scala node's JSON REST API) into a standalone,
  local `redb`-backed store (`xp-store`), with its own box/header serialiser (`xp-wire`) so
  the explorer has no dependency on `sigma-rust`'s node types.
- Rollback on reorg: the store keeps enough history to undo and re-apply blocks across a
  fork, bounded by a configurable window; a fork deeper than that halts ingest with a
  distinct exit code (`3`) rather than silently reindexing wrong data.
- Fee accounting (`fees` per block, `fee` per tx) and a box `kind` label (`fee`, `emission`,
  `box`).
- Stall detection and a fallback body source: a node can announce a header and 404 its body,
  so ingest can optionally fetch just that block's body from a second node while everything
  else — headers, `/info`, genesis boxes — comes from the primary alone. Stalls are surfaced
  on `/v1/status` rather than hidden.
- A read-only REST API (`xp-api`, `/v1/...`) over the store: status, blocks, txs, boxes,
  addresses (balance/boxes/txs/rent), richlist, rent (upcoming/eligible), and search.
- A SvelteKit static frontend (`frontend/`) covering every API route, with unit tests over
  its pure modules and a Playwright end-to-end suite against a fixture-backed mock API.
- A parity gate (`scripts/parity.sh`) comparing the explorer's answers against a live node.
- Deploy scripts and a systemd unit for the Nuremberg host, plus a Caddy site config for the
  frontend with immutable-asset caching and an SPA `try_files` fallback.

### Plan 2 — tokens, templates, holders, register search

- `feat(wire)`: register `Coll[Byte]` decoding and EIP-4 token metadata parsing.
- `feat(store)`: schema v2 tables, keys and row codecs for tokens/templates/registers.
- `feat(store)`: index script templates, register values and per-address tx counts.
- `fix(store)`: discriminating `tx_count` test, deterministic undo order, const register
  patterns.
- `feat(store)`: token mint/transfer/burn/holder indexing and full v2 rollback.
- `fix(store)`: cover the token rollback re-key branch; token review follow-ups.
- `feat(store)`: `Reader` queries for tokens, templates and register search.
- `fix(store)`: open pager tables once per query, not once per row.
- `feat(api)`: token, template and register-search endpoints; search kinds; `tx_count`;
  token names on boxes.
- `test(api)`: discriminate supply from emission, cover `token_kind`, drop the unused
  holders `dir`.
- `test(parity)`: `tx_count` from the API and token emission/holders checks.
- `feat(frontend)`: token/template API types, endpoints, amount formatting, search kinds.
- `fix(frontend)`: widen e2e mock fixtures for `TokenDto`/`AddressDto` fields.
- `fix(frontend)`: extract `formatFixedPoint` helper, clarify decimals-0 handling.
- `feat(frontend)`: tokens list and token detail pages.
- `feat(frontend)`: template page, register search, token enrichment, top-tokens card.
- `fix(frontend)`: rent-row identity, shared form control, token id fallback.
- `test(frontend)`: mock tokens/templates/registers and e2e specs.
- `test(frontend)`: bound the scroll helper by wall clock, fix review notes.
- Schema bump to `SCHEMA_VERSION = 2`; no in-place migration — a v1 store must be deleted
  and resynced (see `bin/explorer/README.md`).
