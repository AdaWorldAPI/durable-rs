# D2-R11: Publication, the authoritative chain, and relational landing

Tracking: EXO-552. Related: EXO-555 (one-owner ruling, lance-graph #2333), EXO-553 (Microsoft K3).

This document holds witnesses and an audit. **D3 is not approved.** Nothing changed in production code, in coordination infrastructure or in any reference fork. Every new test is probe code in `probes/d2r-restart/tests/`.

**Topology this document assumes.** The EXO-555 handoff records the one-owner ruling: `MapLog` is one writer by construction (`dt64-lance/src/lib.rs:23-27`), and `WriterClaim` refuses a second writer within a process. The two-writer schedules below (P1–P4) are therefore reachable only if an old and a new process overlap on one store during a restart. Whether a deployment allows that is **OPEN**: it is a topology fact, not something the code states. The single-owner schedules (P5–P7, H1–H2, Q4, C0–C2, R1–R4) hold either way.

## 0. Pins and receipts

| tree | revision |
|---|---|
| durable-rs | branch based on `26d541b` (main, #10 and #11 merged) |
| lance-graph | `075602c` |
| OGAR | `e1e3734` |
| Lance | `lance`, `lance-table`, `lance-table-runtime`, `lance-io` 15.0.0; `object_store` 0.14.2; `arrow` 59.3.3 |
| toolchain | rustc 1.97.0 |

Every run used `cargo test --locked`. The exact resolution is in `receipts/d2r11/Cargo.lock.resolved`; to reproduce, copy it to `probes/d2r-restart/Cargo.lock`. All witnesses ran on the local filesystem object store (§7).

| receipt | content |
|---|---|
| `run-publish_modes.log` | P1–P7, H1, H2: 8 passed |
| `run-commit_point.log` | C0–C2: 3 passed |
| `run-route_claims.log` | Q4: 1 passed |
| `run-relational_landing.log` | R1–R4: 4 passed |
| `disable-expected-version.log` | `strict`/`cas` without the expected version: all 6 P tests red |
| `disable-cas-prereconcile.log` | `cas` without its first reconciliation: P5 red |
| `disable-key-assertion.log` | `assert` without `AssertUniqueKeys`: P1–P5 red |
| `disable-primary-key.log` | `merge` without the declared key: P1–P5 and P7 red |
| `disable-q4-hold-after-seal.log` | Q4 with the abandoned claim sealed before the kill: red |
| `publish-modes-undeclared-key.log` | the first P run, before the key was declared: `merge` inserts duplicates under a race |
| `Cargo.lock.resolved` | the resolution behind every run above |

Each process-level fault is placed with a printed hold line and a held-open stdin. No sleep places a fault. R2, R3 and R4 are the disables for R1, built into the suite.

Grades: **OBSERVED** (run, with a receipt), **IN SOURCE** (read at the cited line), **INFERRED**, **OPEN**.

## 1. Strict publication: `with_expected_latest_version`

**Reachability (IN SOURCE).** In `lance`, the expected-version path is private (`apply_commit_with_expected_latest_version`, `dataset.rs:1484`). It is used only by `restore_from` and by `UpdateFieldMetadataBuilder`. `CommitBuilder` does not offer it.

It is publicly reachable through the runtime:

1. `lance_table_runtime::Table::open(uri)`, then `into_parts()`, gives `(TableState { object_store, commit_handler, manifest_location, .. }, manifest, refs)`.
2. `Table::from_parts` rebuilds the table.
3. `commit_transaction(&table, store, handler, &txn, CommitTransactionOptions::new(..).with_expected_latest_version(base), hooks)` commits.

The transaction type is the same in both crates (`lance::dataset::transaction::Transaction` is `lance_table::transaction::Transaction`).

**Semantics (IN SOURCE, `commit/transaction.rs:230-411`).** It makes one attempt. It requires `latest == expected` and `expected == txn.read_version`. It writes manifest `expected + 1` by conditional create. It cannot be combined with append idempotency (`:309-315`).

**Behaviour (OBSERVED, `publish_modes.rs`).** Four modes publish the same frame-like batch `(cycle, base, fill)` from separate processes:

- `strict`: the runtime commit above.
- `cas`: `strict`, wrapped in a data reconciliation of the cycle at the head, before and (on conflict) after the commit.
- `assert`: §2.
- `merge`: §2.

| schedule | strict | cas | assert | merge |
|---|---|---|---|---|
| P1 two writers, different c2, 8 rounds | one Ok, one Conflict | one Ok, one `HashConflict` | one Ok, one Conflict | one Ok, one Conflict |
| P2 stale writer, same id (c2 already held) | Conflict | `HashConflict` | Conflict | Conflict |
| P3 stale writer, fresh id (c4 on base 1, head 3) | Conflict | `Fenced(base1)` | **Ok(v4): lands** | **Ok(v4): lands** |
| P4 identical race | one Ok, one Conflict | one Ok, one `Reconciled` | one Ok, one Conflict | one Ok, one Conflict |
| P5 crash after publish, redelivery on read 1 / on head / changed on head | Conflict / **Ok, duplicate** / **Ok, duplicate** | `Reconciled` / `HashConflict` / `HashConflict` | Conflict / **duplicate** / **duplicate** | Conflict / Ok, +0 rows / Ok, +0 rows |
| P6 compaction between read and commit | Conflict | `Fenced(base2)` | Conflict | Ok, lands |
| P7 clean v2 (history removed), redeliver c2 on read 1 | Conflict | `Reconciled` | Conflict (fails closed) | Conflict (fails closed) |

What each mode gives:

- **Expected version** fences the commit point: concurrent writers, stale writers (same or fresh id) and duplicates. It carries no identity of its own: a redelivery re-staged on the head lands again (P5). Any intervening version refuses it, including a maintenance version (P6). That costs liveness, never safety.
- **`cas`** is the only mode that lands no non-authoritative frame under any schedule above. It needs no transaction history (P7) and no new state.

Against D2-R10's candidates:

- Candidate 1 (rebasing append plus authority by publication position) needed a version-history filter at read time (C6, C9, C10).
- Candidate 2 (append idempotency keyed by the cycle) depended on retention of its idempotency window (I6, I7).

`cas` removes both dependencies. Authority is decided at the commit point and is visible in the data at the head.

## 2. Action-based transactions: an identity assertion composed with an append

**Implemented, not only in protobuf (IN SOURCE, `lance-table-15.0.0/src/transaction/action.rs`).** `AssertUniqueKeys { key_fields, filter: KeyExistenceFilter }` is a precondition action. It is composed with `AddFragment` and `AddDataFile` in one `CompositeOperation` step and committed with `CommitBuilder::with_experimental_composite_operations(true)`. Without that opt-in it is `NotSupported`. The Rust API is marked experimental; the wire format is stable. Upstream tests exist (`dataset/tests/dataset_transactions.rs:5455-5530`).

A second implemented assertion is on the stable API. Merge-insert on a declared unenforced primary key (field metadata `lance-schema:unenforced-primary-key:position`) builds `Operation::Update { inserted_rows_filter }` (`merge_insert.rs:495-507`). Without the declaration it inserts duplicates under a race (`publish-modes-undeclared-key.log`).

**Behaviour (OBSERVED).** Both are checked only against commits **concurrent** with their read:

- They fence P1, P2 and P4.
- They do not fence a stale writer with a fresh id (P3).
- They fail closed when the transaction history they check against has been removed (P7).

The composite assertion was also refused after a compaction (P6). The upstream unit test `test_a_compaction_is_not_an_insert` asserts no conflict at the footprint level; the composed commit still conflicted here. Recorded as observed, not explained.

`merge` additionally deduplicates by data on a current read (P5, +0 rows).

**Verdict.** Lance 15 offers an existing atomic identity assertion composed with an append. It is an identity check within the concurrency window, not an authority fence. Expected-version strictness is needed for P3, and data reconciliation is needed for P5. Neither assertion is needed by `cas`.

## 3. The authoritative chain across maintenance, retention and missing cycles

**Logical identity vs physical version (OBSERVED, H1).** Under `cas`:

- c2 lands at v2 and c3 at v3.
- Compaction commits **two** maintenance versions, so the head is v5.
- c4, read at the head, lands at v6 with base 5.

Cycle ids are logical; manifest versions are physical. The two diverge at every maintenance commit, and nothing breaks.

**Which checks survive retention.**

- Data reconciliation at the head (`cas`) needs no history (P7).
- Checking that every cycle visible at `checkout(base)` is still present at the head (`phase_chain`) needs the base manifests.

After cleanup of v1–v4, H1 reads:

- before: `c1@b0:ok,c2@b1:ok,c3@b2:ok,c4@b5:ok`;
- after: `c2@b1:unresolvable,c3@b2:unresolvable,c4@b5:ok`.

The data is intact: `c1..c4` are all at the head.

**A missing whole cycle (OBSERVED, H2).** c3 is deleted after c4 landed on base 3.

- With history, the chain check finds it: `c4@b3:missing["c3"]`.
- After cleanup, it reads `unresolvable`. The head alone cannot tell a lost cycle from a gap.

And the writer treats an absent cycle id at or below its watermark as a legitimate gap (`cycle_sink.rs:895-896`, IN SOURCE). Q4 shows why gaps are normal (§4).

**Verdict.**

- **Survives:** logical cycle identity, through maintenance, compaction and retention, under strict publication.
- **Requires history:** whole-cycle completeness. The chain check depends on the base manifests being retained.
- **Without history:** completeness needs a logical predecessor reference in the frame, for example the predecessor's batch hash. That is a schema change and is not done here. Without one, completeness after retention is **not** established.

Who compacts: under the one-owner ruling the owner itself maintains between cycles (lance-graph EXO-511, `WalMaintain`, not built). Its next frame is read after its own maintenance, so P6's interleaving is a two-process schedule.

## 4. Route-version claims: reconciliation before the claim, abandoned and skipped versions

**Mechanism (IN SOURCE, `dt64-lance/src/lib.rs`).**

- `advance_inner` claims the version (`MapTable::claim`, a clock tick) before it submits (`:503-541`).
- The cycle id **is** that version (`submit`, `:615-631`).
- The table applies only after the seal settles (`resolve`, `:580-613`).
- `restore` → `replay` requires cycle id == marker version (`:844`, `:874`). It fast-forwards the supplied clock to each stored version before applying it (`:849-851`, `:880-882`). It applies through `advance_at`, which permits gaps and refuses only `version <= last` or a version not yet issued (`dr.rs:1053-1077`).
- `MapTable::claim` documents a claimed, never-applied version as a gap (`dr.rs:1037-1040`).

**Witness (OBSERVED, `route_claims.rs` Q4, three processes).**

1. Genesis takes v0. Another holder of the shared clock takes v1 and never lands it. The first advance lands at v2. Restore gives `last=2;clock=2`.
2. A second process restores, claims v3, submits it and is killed before it seals. Restore still gives `last=2;clock=2`.
3. A third process restores; the clock is at 2 before its first claim. It claims and lands v3. Restore gives `last=3;clock=3`.

With the abandoned claim sealed before the kill, step 2 reads `last=3` and the test goes red (`disable-q4-hold-after-seal.log`).

**Verdict.**

- **Skipped versions** are admissible through replay and restore.
- **Abandoned claims** leave nothing, and their version is issued again after restore.
- **Reconciliation precedes the claim** at the process level: restore is that reconciliation. It fast-forwards the clock to the store before any new claim. Within one owner's lifetime, no further reconciliation is needed before a claim, because the owner holds the clock.

The only way a reissued version can meet another frame with the same id is a zombie of the previous process committing late. That is the open overlap question above. If overlap is possible, `cas` resolves it at the commit point: same batch gives `Reconciled`, a different batch gives `HashConflict`, and a stale base gives `Fenced` (P2–P4).

## 5. Historical admission: which inputs are derivable, which need a binding

This extends D2-R10 §1.2 with the three inputs it left open.

| input | path | derivable? | basis |
|---|---|---|---|
| permit authority | DT64/R2IL `run_checked` | **neither**, today | `ExecPermit { methods }` has no issuer, version or revocation; "who issues it is not decided" (`r2il/src/binding.rs:140-146`, `:659-661`). A binding (permit version) becomes possible only once an issuer exists. That decision is Jan's, not a probe's |
| MUL | planner | **derivable from bound inputs** | `mul::assess(&SituationInput)` is a pure function of 13 scalars (`planner/src/mul/mod.rs:92-123`). Needed: the inputs (caller-supplied at call time, `planner/src/lib.rs:443`), plus the function's code identity and any ontology threshold revision. `MulProvider::gate_check` is deprecated: "MUL calibrates, it does not adjudicate" (`contract/src/mul.rs:460-470`, D-MCAL-2). So the tuple element is the **domain gate's** decision function plus its evidence, not a MUL verdict |
| decision time | DT64/R2IL | **derivable** | `run_checked`'s "now" is `(Focus, Scope)` checked against the frame (`binding.rs:641-657`; `Guards`, `dr.rs:531-535`). It is logical time, and `Receipt` already carries `FrameRevisions` (`binding.rs:246-255`) |
| decision time | OGAR `commit_via` | **needs a binding** | `now_millis` is a caller wall-clock value, stamped only on Flow (`action.rs:302-305`, `:374-377`). Bind the value, or replace it with the route version |

Unchanged from D2-R10: principal, grant revision (role→class unversioned) and guard source revision each need a binding.

## 6. K1 and the commit point, placed deterministically

**K1 was never timing-based (IN SOURCE, `restart.rs:780-825`).** It holds after submit while the writer shares the worker's task and is never polled again. What K1 could not place was a kill **inside** the commit, between the data writes and the manifest. Doc 08 marked that point UNVERIFIED (`08-composed-function-restart.md:75`).

**C0–C2 place it (OBSERVED, `commit_point.rs`).** A pass-through store wrapper records every store operation of one append. It is Lance's own hook, `ObjectStoreParams::object_store_wrapper` (`lance-io-15.0.0/src/object_store.rs:338-469`). It blocks the worker inside the manifest store call.

- **C0, the operation order:** `put:Overwrite:data`, `put:Overwrite:_transactions`, `put:Create:_versions`, then `put:Overwrite:hint`. The manifest is published by exactly one conditional create. The only write after it is the advisory `latest_version_hint.json`.
- **C1, killed before the conditional create:** a fresh process reads `head=v1;cycles=[1]`. The data file and the transaction file stay behind, unreferenced (`data=2,_transactions=2` against one referenced each). This is the S-5 order (bytes before address): garbage, never a dangling reference.
- **C2, killed after the create returned, before the worker saw the result or wrote the hint:** a fresh process reads `head=v2;cycles=[1, 2]`.

C1 and C2 are each other's disable: moving the hold across the one call flips the outcome. **The commit point is the conditional manifest create, and nothing else.**

What C0–C2 do not cover: `LanceCycleWriter` itself. It commits through the same Lance path, but no hook was added to it, per the no-production-change rule. The machine-crash/fsync domain is also not covered (§7).

## 7. Local filesystem vs the production object store

**What the witnesses depend on (OBSERVED, C0).** One store primitive: an atomic conditional create (`PutMode::Create`) of the manifest object. Everything else is ordinary overwrites of unreferenced or advisory objects.

**Which Lance handler supplies it (IN SOURCE, `lance-table-15.0.0/src/io/commit.rs:1247-1300`).**

- `file` (non-Windows), `s3`, `gs`, `az`, `abfss`, `memory`, `oss`, `tos`: `ConditionalPutCommitHandler`. The store must honour `PutMode::Create` atomically.
- `file` on Windows: `RenameCommitHandler`.
- `cos`: a Tencent-specific handler.
- `s3+ddb`: an external DynamoDB manifest store, behind the `dynamodb` feature.

**What the local witness does not establish.**

- **Atomic create on the production store.** The witness proves the guarantee against `object_store`'s local filesystem. On a production store, the guarantee holds iff that store implements conditional create atomically. AWS S3 (If-None-Match), GCS and Azure (preconditions) provide it. S3-compatible stores vary, and one without conditional put would silently weaken every fence in §1 to last-writer-wins. **Not tested here** (INFERRED from the handler map; no remote store was available). Before D3: name the production store and run C0–C2 and P1–P3 against it, or against an emulator that implements its conditional put.
- **Durability of a returned put.** The local store's fsync behaviour, and a production store's read-after-write consistency, are outside the process-kill domain. That domain stays UNVERIFIED, as in D2-R8.

## 8. XLOG: the glove and the funnel as one address correspondence

**The question (operator, mid-task).** XLOG has two directions:

- **Glove:** presents DR64/DR256/dynamic lanes inside-out as virtual tuples, through `borrow_all` (#2160).
- **Funnel:** lands relational results outside-in, back into ordered native lanes.

Where does the funnel lose native addressing, and is the loss necessary? The proof obligation is:

```text
G(L_R(S)) ≡_bag R(G(S))
```

The witness may materialize tuples; the executor must stay address-native.

**Glove: complete (IN SOURCE).**

- `CubeLanes` lends a relation's two coordinate lanes and its live plane through the DT64 lane socket, owning nothing (`xlog/src/cube/lend.rs:1-120`). `borrow_all_present` therefore reaches it like any class field.
- `materialize_rows` already computes the join as an address correspondence: right positions bucketed by join coordinate in one counting pass, as a `start`/`at` pointer table (`cube.rs:2061-2077`).

**Funnel: where native addressing is lost (IN SOURCE; delegated map re-read at the lines below).**

| site | falls back to | necessary? |
|---|---|---|
| `materialize_rows` key decode (`cube.rs:2078-2097`) | `Vec<(u64,u64,u64)>` global ids, one decode per cell | Necessary for a caller that downloads ids. **Incomplete** as a landing input: the correspondence `(index_l, index_r)` was in hand and is discarded |
| re-entry via `add_edge`/`stage` (`cube.rs:1603-1612`, `1807-1808`) | id → coordinate lookup again | Incomplete: the caller had the coordinate |
| `LaneValues::payloads` (`dt64-lance/src/lib.rs:137-152`) | full-lane `Vec<u8>`, then 512-byte chunks | The cast payload is the durable boundary (necessary). The intermediate full-lane copy is not |
| restore `scan_image` / `lanes_of` (`cycle_sink.rs:1220-1234`; `dt64-lance/src/lib.rs:948-1010`) | `BTreeMap<u64, Vec<u8>>`, regroup and sort | Crossing the store is necessary. The map-and-sort is not: the row key already encodes lane, tile and part (`lib.rs:99-101`) |
| `Cube::new` (`cube.rs:515-595`) | the cube copies caller tuples into its own lanes | A second owner when the source is already an SoA owner's lanes (OPEN: who owns cube relations) |

**The witness: R1–R4 (OBSERVED, `relational_landing.rs`).** The fixture is lance-graph-xlog's `cube_pg_bijection` fixture: `roles_users ⋈_role permissions_roles`, with duplicate rows in both relations.

- `G(S)`: both relations borrowed through `CubeLanes` and `borrow_all_present`.
- `R` as a correspondence: one counting pass over the borrowed right role lane gives `(index_l[k], index_r[k])`. These are positions only.
- `L_R`: destination lanes filled by address, `user[k] = user_l[index_l[k]]`, `role[k] = role_l[index_l[k]]`, `perm[k] = perm_r[index_r[k]]`. They hold coordinates; nothing is decoded. They land through `MapLog::advance_lanes` and the cycle writer, together with the tile map, as one cycle. This is the existing publication boundary: the durability results of §1–§7 are consumed there, and nothing about transactions flows back into the relational step.
- `G` after landing: a fresh process restores and reads the landed lanes, decoding through the **landed** map, at the edge.

Results:

- **R1:** 410 rows (384 distinct), 2 lane tiles, **0 map lookups** across computing and filling the landing. The result equals the nested-loop tuple oracle over the raw keys as a bag **and** in order (left row order, then right row order). The oracle agrees with `materialize_rows`.
- **R2:** dropping repeated correspondences lands 384 rows, and the bag check sees it.
- **R3:** landing in right-major order keeps the bag, and the ordered check sees it.
- **R4:** routing each value through its id and back costs 1,230 lookups (3 × 410), and the lookup guard sees it.

**Verdict.**

- **Already expressed:** `CubeLanes` + `LaneBinding::borrow_all_present` + `LaneBinding::addr` + `LaneTile` express the correspondence in both directions, including one-to-many joins (repeated `index_l`) and ordered landing (the order of `k`). No new carrier, index authority, writer or owner was needed. The bridge is about twenty lines of probe code.
- **Missing in production:** that bridge, as a code path. Today the only way out of the cube is `materialize_rows`' id decode. The loss is incomplete implementation, not semantics.
- **Not established:**
  - *Multiplicity for a registered mutation.* R1 lands a bag as rows, which is append semantics. Where a registered method must aggregate, repeat-mutate or deduplicate a joined contribution into an existing cell, there is no declaration site. `act` writes one scalar per fired row (set semantics), and bag-population methods are read-only (`act.rs:74-87`, `139-142`; delegated map, not re-read).
  - *Row-position stability.* `refold` re-sorts a cube relation's base (`wide.rs:478-517`). A correspondence keyed on row positions is valid only within one relation state, which is the `CubeLanes::space` check.
  - *The SoA owner of cube relations.*

## 9. The smallest sufficient native composition

Each part uses only existing primitives, and each is independently falsified.

1. **Publication: `cas` at the existing boundary.** Reconcile the cycle at the head by data, then publish through the runtime with `expected = frame base`, then reconcile again on conflict.
   - Falsified by `disable-expected-version.log` and `disable-cas-prereconcile.log`.
   - It removes D2-R10's history dependence (C6, C8, C9, C10, I6, I7).
   - Under one owner it costs one head read per cycle and refuses only on a foreign version. That foreign version is either a zombie (the open topology case) or the owner's own maintenance, if the owner does not re-read after maintaining.
2. **Commit point: the conditional manifest create** (C0–C2). Production requires a store with atomic conditional put (§7).
3. **Route versions: restore before the first claim.** Gaps and abandoned claims are admissible (Q4).
4. **Relational landing: the address correspondence** (R1–R4), landed as lanes plus map in one cycle through the existing boundary.

Not part of it: append idempotency, the experimental composite assertions, merge-insert, transaction-history retention, or any filter at restore.

## 10. Open obligations

1. **Topology:** can an old and a new process overlap on one store during a restart (EXO-555)? If not, P1–P4 are outside the contract and `cas` reduces to P5–P7 protection.
2. **Production object store:** which store it is, and C0–C2 and P1–P3 run against it (§7).
3. **Whole-cycle completeness without history:** a predecessor reference in the frame (design only, §3).
4. **`cas` in `LanceCycleWriter`:** today the writer fences on its cached head and commits a rebasing append (`cycle_sink.rs:855-1014`). Using `cas` there is a production change. D3 is not approved.
5. **Admission:** an `ExecPermit` issuer (Jan's decision), versioned role→class grants, and bindings for principal, guard source and OGAR `now_millis` (§5).
6. **Funnel:**
   - a production path from a cube correspondence to `LaneTile`s;
   - a declaration site for joined-write multiplicity under registered methods;
   - the owner of cube relations;
   - restore without map-and-sort;
   - `payloads()` without the full-lane copy.
7. **Unread:** OGAR `ActionDef` apply and `cube/body.rs`.

## Reproduce

```bash
cp receipts/d2r11/Cargo.lock.resolved probes/d2r-restart/Cargo.lock
```

```bash
cd probes/d2r-restart && CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked --test publish_modes --test commit_point --test route_claims --test relational_landing -- --nocapture --test-threads=1
```

The sibling checkouts must sit at the pinned revisions beside this repository, as for D2-R8 through D2-R10.
