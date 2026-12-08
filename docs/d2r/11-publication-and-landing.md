# D2-R11: Publication, the authoritative chain, and relational landing

Tracking: EXO-552. Related: EXO-555 (one-owner ruling, lance-graph #2333), EXO-553 (Microsoft K3).

This document holds witnesses and an audit. **D3 is not approved.** Nothing changed in production code, in coordination infrastructure or in any reference fork. Every new test is probe code in `probes/d2r-restart/tests/`.

**Topology this document assumes.** The EXO-555 handoff records the one-owner ruling: `MapLog` is one writer by construction (`dt64-lance/src/lib.rs:23-27`), and `WriterClaim` refuses a second writer within a process. The two-writer schedules below (P1–P4) are therefore reachable only if an old and a new process overlap on one store during a restart. Whether a deployment allows that is **OPEN**: it is a topology fact, not something the code states. The single-owner schedules (P5–P7b, H1–H2, Q4, C0–C2, R1–R4) hold either way.

## 0. Pins and receipts

| tree | revision |
|---|---|
| durable-rs | branch rebased onto `d864223` (main, #14 merged); receipts were produced on `f2b13e1` and are unchanged by the rebase |
| lance-graph | `075602c` |
| OGAR | `e1e3734` |
| Lance | `lance`, `lance-table`, `lance-table-runtime`, `lance-io` 15.0.0; `object_store` 0.14.2; `arrow` 59.3.3 |
| toolchain | rustc 1.97.0 |

Every run used `cargo test --locked`. The exact resolution is in `receipts/d2r11/Cargo.lock.resolved`; to reproduce, copy it to `probes/d2r-restart/Cargo.lock`. All witnesses ran on the local filesystem object store (§7).

| receipt | content |
|---|---|
| `run-publish_modes.log` | P1–P7, P7b, H1, H2: 9 passed |
| `run-commit_point.log` | C0–C2: 3 passed |
| `run-route_claims.log` | Q4: 1 passed |
| `run-relational_landing.log` | R1–R4: 4 passed |
| `run-transport_ledger-release.log` | §10.1 byte ledger, stages A–F at 64, 1,024 and 4,096 tiles, release profile |
| `disable-expected-version.log` | `strict`/`cas` without the expected version: all 6 P tests red |
| `disable-cas-prereconcile.log` | `cas` without its first reconciliation: P5 red |
| `disable-key-assertion.log` | `assert` without `AssertUniqueKeys`: P1–P5 red |
| `disable-primary-key.log` | `merge` without the declared key: P1–P5 and P7 red |
| `disable-cas-checkout-first.log` | `cas` checking out its base before reconciling: P7b red (c2 reads `BaseGone`, not `Reconciled`) |
| `disable-q4-hold-after-seal.log` | Q4 with the abandoned claim sealed before the kill: red |
| `publish-modes-undeclared-key.log` | the first P run, before the key was declared: `merge` inserts duplicates under a race |
| `run-capture_retention.log` | §10.5 G0, G1 (`probes/d2r-capture`, arrow 59 only, no Lance, rustc 1.100.1 from that probe's toolchain file): 2 passed |
| `disable-capture-retention-deep-copy.log` | G1 with retention by deep copy (R1's shape): red, 524,488 bytes allocated |
| `capture.Cargo.lock.resolved` | the resolution behind the two `capture` receipts |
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
| P7b clean v1 and v2 (the redelivered frame's **own** base removed), redeliver c2 and offer a new c4 on read 1 | `BaseGone` ×2 | c2 `Reconciled`, c4 `BaseGone` | `BaseGone` ×2 | `BaseGone` ×2 |

What each mode gives:

- **Expected version** fences the commit point: concurrent writers, stale writers (same or fresh id) and duplicates. It carries no identity of its own: a redelivery re-staged on the head lands again (P5). Any intervening version refuses it, including a maintenance version (P6). That costs liveness, never safety.
- **`cas`** is the only mode that lands no non-authoritative frame under any schedule above. It needs no transaction history and no base manifest for a cycle already at the head (P7, P7b), and no new state. That holds only because it reconciles **before** it checks out the frame's base: the first version of this probe checked out first, so retiring the base made it panic before it could reconcile (Codex review on #13; fixed, and P7b pins it).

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

**Three states that must not be conflated.**

| state | where it lives | authority | survives a kill? |
|---|---|---|---|
| **claimed route** | the clock tick inside `MapTable::claim`, in process memory | none: a claim is a reservation, never a fact | no. Q4 step 2: the claim leaves nothing |
| **landed mutation** | the `MapTable`, applied on settle by `resolve` (`:580-613`) | the owner's resident state | no, unless published |
| **published durable cycle** | the manifest the conditional create committed (§6) | the store: the one authoritative publication | yes. Q4 step 3 and C2 |

Only the third state is durable, and restore rebuilds the second from it. A claimed route never needs reconciling with the store, because the store never saw it.

**Redelivery (PARTIAL).** A redelivery is an input the owner has already published once. Reconciliation must consult the existing authority (the published cycles, through restore) before a new route version is allocated for it. Otherwise the same input lands twice under two cycle ids, and nothing at the commit point can see it, because the two frames differ.

- **Already enough:** restore is that reconciliation for the clock. After restore, the owner's `MapTable` equals the published state, which is the existing authority. No second ledger is needed.
- **Missing:** a way to ask, before `advance_lanes`, whether a pending input is already contained in the restored state. `MapLog` has no such comparison. A content-addressed check against the restored state is the shape it would take: the cycle's `batch_hash`, which the commit point already compares (P2–P4), offers one. Its necessity is shown by P3. Building the check is a production change.
- **Not established:** what makes an input "the same input" (the domain key of a redelivery). That belongs to the producer, and it is open.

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

**The four kinds of write in one append (OBSERVED, C0; IN SOURCE, `lance-table-15.0.0/src/io/commit.rs`).**

| write | mode | role | death right after it |
|---|---|---|---|
| `data/*.lance` | Overwrite, new path | payload bytes, unreferenced until published | garbage (C1) |
| `_transactions/*.txn` | Overwrite, new path | the transaction record a conflict resolver reads | garbage (C1) |
| `_versions/<u64::MAX - v>.manifest` | **Create** (conditional) | **the authoritative publication** | the version is committed (C2) |
| `_versions/latest_version_hint.json` | Overwrite | **discovery metadata**: lets a reader skip listing `_versions/` | the version stays committed with a stale hint (C2) |

- **Purpose of the overwrite after the create.** The hint is advisory. A reader that trusts a stale hint lists `_versions/` and finds the newer manifest. C2 is that case: the hint still names v1, and a fresh process reads `head=v2`.
- **Maintenance is not publication.** Compaction, cleanup and index builds publish through the same conditional create, as new versions (§3). They are versions of the same chain, not a second authority.

So a process that dies between the create and the hint overwrite has published, and every reader sees it. There is no window in which a committed version is invisible to a reader that lists.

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

**The guarantees a production store must supply** (each derived from one witness, none tested off the local filesystem):

1. **Atomic conditional create:** of two concurrent creates of one manifest path, exactly one succeeds and the other sees `AlreadyExists`. P1–P3 and C0 depend on it.
2. **A create that returned is visible to every later list and get** (read-after-write on new objects). C2 and restore depend on it.
3. **A list of `_versions/` that returns every committed manifest**, so a stale hint is never authoritative. C2 depends on it.
4. **Durability of an acknowledged put** across a machine failure. No witness here.

The local result does not generalize. On a Windows filesystem the handler is rename-based, and on an S3-compatible store without conditional put, guarantee 1 is absent and every fence is silently last-writer-wins.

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

## 10. Native transport: owner lanes to Lance

**Scope.** This section covers where payload bytes go from the owner's lanes to the manifest create (§6). It covers who owns them at each step, and which copies a constraint actually requires. Resident execution (§8) and physical encoding and I/O are measured separately. No snapshot isolation is assumed: there is no MVCC, copy-on-write or frozen image. The one owner mutates in place and never waits for a write.

### 10.1 The byte ledger (OBSERVED, `transport_ledger.rs`)

The probe uses a counting global allocator, switched on per stage on the measuring thread. The cycle is N tiles of W256 `u32` (1 KiB of lane values each) plus their presence parts, and it is measured at 64, 1,024 and 4,096 tiles. **The ledger measures allocation, not bytes copied, storage size or throughput** (regraded in §10.5; this sentence first read "bytes allocated bound the bytes copied"). Every payload-sized buffer below is in fact filled by a copy, but a copy into an existing buffer is not counted, and a moving `realloc` copies more than its counted growth.

| id | stage | code | bytes allocated ÷ lane bytes | allocations |
|---|---|---|---|---|
| A | `MapLog::advance_lanes` to submit: `LaneValues::payloads`, casts, marker (R0) | production | **2.85×** | per tile |
| B | `Vec<SweepSlot>::clone`, `seal_cycle`'s retry cache (R1, `cycle_driver.rs:459`) | the same operation | **1.70×** | per slot |
| C | `DetachedCycleBatch::freeze`: image clone into a `BTreeMap`, plus the hash (R2) | production | **1.88×** | per slot |
| D | payload column through `FixedSizeBinaryBuilder::append_value`, as `build_batch` does (R3) | reproduced: `build_batch` is private | **3.03×** | builder growth |
| D'1 | the same rows into one contiguous `Vec<u8>` | the alternative | **1.51×** | **1** |
| D'2 | `FixedSizeBinaryArray::new(512, Buffer::from_vec(contig))` | the alternative | **56 B**, for any N | 1 |

The ratios hold to two digits at all three sizes (1,024 tiles: A 2.84, B 1.69, C 1.87, D 3.00, D'1 1.50; 4,096 tiles: the same). The receipt lists them per size, together with timings.

**Before Lance, today's path allocates about 9.4× the lane bytes per cycle (A+B+C+D). Built from one contiguous owned buffer, it would allocate 1.5×.**

Two findings go beyond #2333's representation table:

- **Presence is padded to a cast.** A tile's presence part is 32 bytes (256 bits), and it travels as a full 512-byte cast. Hence D'1 is 1.5× and not 1.0×. This is a physical-encoding choice (a `FixedSizeBinary(512)` column), not a transport requirement.
- **A NULL landing row still occupies its slot.** The landing payload is held but written NULL (R2b), and in a `FixedSizeBinary(512)` column a NULL row still reserves 512 bytes. This doubles D against D'1.

**Physical encoding and I/O, apart (OBSERVED; timings in the receipt).**

- E: the whole seal through `LanceCycleWriter`.
- F: a Lance append of the prebuilt batch alone (encode, write, manifest).

E − F is the resident cost of B, C and D inside the writer; F is the floor no transport change moves. The timings are not cited here: they are single local runs and not comparative claims. The release-profile receipt records them.

### 10.2 The descriptor-to-publication authority map

Each row is one boundary on today's path.

| # | boundary | who owns the bytes | borrowed | addressed by | transferred | newly allocated / copied | the constraint that requires it |
|---|---|---|---|---|---|---|---|
| 1 | owner lanes | the owner. intake `Owner`: `OwnedLane::{U32,I32}(Vec<_>)`, mutated in place through `&mut self` (`intake/src/lib.rs:338-420`). `MailboxSoA`: inline arrays, every mutation `&mut` (`mailbox_soa.rs:235-247`) | — | — | — | — | — |
| 2 | glove (`borrow_all`, #2160; `MailboxLanes`; `CubeLanes`) | the owner, unchanged | yes, under the shared borrow: `Published<'a>` for a mailbox (`mailbox_soa.rs:247`), `&self` for intake | `LaneAddr` in the socket's `CoordSpace`, **valid for one publication only** (`mailbox-lanes/src/lib.rs:6-15`) | no | nothing | none. Witnessed zero-copy in R1 (§8) |
| 3 | `advance_lanes` → `LaneValues::payloads()` (R0) | → the frame | — | lane, tile, part (the row key, `dt64-lance/src/lib.rs:99-101`) | the cast payloads into the `CycleFrame` | **full-lane `Vec<u8>`, then 512-byte chunks: two copies** (A) | **one** copy is required under the current wiring: the frame owns `Vec<u8>` payloads because the writer job is moved through a channel into a task that has no owner context. The **second** (full-lane intermediate) copy has no constraint |
| 4 | `seal_cycle` retry cache (R1) | the driver | — | — | — | a clone of every slot (B) | a retry after a failed seal. On the `MapLog` path the log already holds the pending cycle (`resolve`), so the clone has no constraint there (#2333 step 3) |
| 5 | `DetachedCycleBatch::freeze` (R2, R2b) | the batch | — | slot order, `BTreeMap` | — | an image of every payload, and a landing payload kept but written NULL (C) | the hash (H) needs the bytes, not an owned image of them: it can hash in place. P3 shows the hash itself is necessary. No constraint is shown for the image |
| 6 | `build_batch` (R3) | Arrow | — | row order | — | builder copy plus growth (D) | Arrow needs a buffer it owns. `Buffer::from_vec` takes one without copying (D'2), **given** an owned contiguous `Vec`. That shows the builder copy is avoidable. It does not show that the `Vec` itself was necessary: that is row 3's question |
| 7 | Lance encode, data and transaction writes | Lance | — | — | the buffers, into the writer | encoding buffers (F) | the physical format. Not a transport question |
| 8 | the conditional manifest create | the store | — | the version | — | — | **the authoritative publication** (§6) |

### 10.3 What actually requires a copy, and what does not

**Cross-session finding (Durable Kimi, verified in source).** The native descriptor transport was designed and remains unwired. `batch_writer.rs:30-39` (Addendum-6) specifies the payload as a descriptor: (mailbox, dirty row range, cycle), "never owned delta bytes". The sink reads the bytes through `NodeRowPacket::as_le_bytes` **at flush time**, from the live store, so that one flush coalesces all earlier intents for a row ("last-state-wins"). `SweepSlot::payload` says the same: "a descriptor (a NodeRowPacket slice in production; bytes here)" (`persist_sink.rs:193`). Today's eager `Vec<u8>` (row 3) exists because the background writer was never given the owner and source context that flush-time resolution needs. **That is unfinished composition, not evidence that zero-copy needs a different architecture.**

This corrects an earlier inference of this round: "one transfer copy at submit is required". It holds only **under the current wiring**, not as a property of the architecture.

What the types do establish (IN SOURCE):

- `Published<'a>` is a scoped shared borrow. While it lives, no column changes, because every mutation needs `&mut`; it cannot outlive the scope (`mailbox_soa.rs:235-247`). A lane address is valid for one publication only. **Scoped `borrow_all` access is therefore not itself asynchronous transport.** A spawned writer task cannot hold a borrow of lanes that the owner keeps mutating.
- `NodeRowPacket`'s contiguous row geometry is not `MailboxSoA`'s physical layout, which is SoA columns. Reading a packet from a mailbox is itself a gather.

From those two facts, under one owner that mutates in place and never waits:

- **One copy per published byte, at the point where the bytes leave the owner's `&mut` regime** (first stated as a "lower bound"; regraded in §10.5 to an inference under stated premises, not a universal bound). The cause is the borrow rule's exclusion of `&mut` and `&`, together with fire-and-forget. Isolation plays no part. The copy can go away only if the owner pauses until the write has the bytes (which is not fire-and-forget) or the lanes are shared immutably (copy-on-write, which is excluded).
- **What a descriptor changes is when and which bytes, not whether.**
  - Eager, today: the copy is taken at submit, and the cycle carries exactly cycle *v*'s bytes.
  - Deferred, as designed: the copy is taken at flush, from the live store, and only the dirty ranges are read. Hot rows coalesce, so fewer bytes are copied in total.
  - Either way, the one copy can be the Arrow buffer itself (`Buffer::from_vec`, D'2). That makes one copy a candidate under the measured representation (§10.5, G1), against 9.4× allocated today. It measures 1.5× of lane bytes with today's presence padding (D'1), and 1.0× without it.
- **Deferred validity is its own contract, and it is OPEN.** Under flush-time resolution, the bytes published as cycle *v* may include writes from after *v*. Three things then need deciding:
  - what `batch_hash` attests (P3 reconciles a redelivered cycle by data);
  - what replay restores;
  - who may read the live store at flush time, and when. The owner itself between cycles has no async boundary for the bytes; a background task needs a resolution point the owner yields.

  None of this is snapshot isolation. It is the publication semantics of a coalesced cycle, and it is not decided.

**Native addressing, deferred descriptor validity and physical encoding are three separate contracts.** §8 witnessed the first. The second is open, as above. The third holds the presence padding, the NULL slots and `FixedSizeBinary(512)`, and it is separate from both.

### 10.4 The historical design and where today's path left it

**Sources read in full** (lance-graph at the pin `075602c`): `docs/ALIGNMENT_PRIMER.md`, `docs/SOA_BAKE_DEPLOYMENT.md`, `.claude/knowledge/zero-copy-lens-law.md`, `.claude/knowledge/s3-hydration-lifecycle.md`, `.claude/plans/persistence-cycle-wal-bootstrap-v1.md`, `examples/soa_to_lance.rs`, `tests/soa_verbatim.rs` and `examples/hydration_probe.rs`. Also read: `persistence-artifact-backed-commit-v1.md`, `split-tunnel-sparse-append-resident-fold.md`, `d-dr64-focus-lease-foreign-cache-v1.md`, `.claude/v3/INTEGRATION-PLAN.md` Addenda 6–8, and the module docs of `batch_writer.rs`, `persist_sink.rs` and `cycle_sink.rs`. Dates are commit dates from the GitHub API.

What is already settled and is not re-proposed here:

- the 512-byte row's natural alignment;
- verbatim full-zip storage of `FixedSizeBinary(512)`;
- adoption through `Buffer::from_vec`, with a pointer-equality witness;
- the mmap-backed working view of a hydrated file.

**No source names a "two-buffer" persistence design in those words.** A search for two-buffer, double-buffer, two-copy and write-buffer across the plans and knowledge docs finds only the renderer's double buffer, which is not persistence, and D-CE64-NEXTSTATE-0's "the mailbox does not double-buffer". The design the owner remembers is nonetheless stated piecewise, in three documents that agree with each other:

- **#878, `persistence-cycle-wal-bootstrap-v1.md`, "Payload-duplication warning" (2026-08-02).** It names the in-memory duplication that the contract probe carries: `SweepSlot` owns the payload, the batch keeps the landings, and `freeze` clones an image. It accepts that duplication for the fake sink only. The concrete sink "must NOT persist duplicate copies"; its shape is "landing metadata + **one detached coalesced dirty-row image** + a small cycle footer".
- **`d-dr64-focus-lease-foreign-cache-v1.md` §6 (2026-10-24).** It marks dirty positions in a 512-byte plane and coalesces them by canonical destination. It builds "**one complete 512-byte final row image per changed destination**" and moves those detached owned payloads into the existing writer path. "The writer never needs a mutable SoA-owner borrow across I/O" (§2). §6.5 then records that the current `LanceCycleWriter` "still copies frozen payloads into Arrow builders. Do not call that physical seam end-to-end zero-copy."
- **`split-tunnel-sparse-append-resident-fold.md` (2026-10-10, measured in a consumer).** The write is a sparse append, one Lance version per batch. The read is a fold over resident records. Lance is read once, at replay.

Taken together, they describe **two representations of a published row and no more**:

- the owner's live backing, mutated in place and borrowed for work;
- one detached image of the cycle's dirty rows, built once.

Arrow adopts the image's allocation, and those bytes become the durable rows. Reading back is the mmap of the verbatim file (bake §4b) or the resident records (split tunnel), never a third copy kept beside the second.

#### The five things, kept apart

| | what it is | designed | today, at the pin |
|---|---|---|---|
| **physical backing allocation** | the bytes the owner mutates | `MailboxSoA` inline arrays and the intake `OwnedLane` `Vec`s. One owner, `&mut` only | as designed (§10.2 row 1) |
| **borrowed working view** | reading without owning | in memory: `borrow_all` / `Published<'a>` (#2160), scoped to one publication. After hydration: `mmap(file)[off..off+rows*512]` as `&[NodeRow]`, sound because the slab is verbatim and 64-byte aligned (`soa_verbatim.rs:205`, `:375`). Split tunnel: resident records | the in-memory glove is witnessed (§8). The mmap view is a documented deployment pattern: a search of `crates/**/*.rs` finds no crate mapping the slab, a navigation result and not proof of absence. Lance itself does not mmap (`lance-cache-surface.md`) |
| **sparse write buffer** | the one owned copy of a cycle's dirty rows | **one** detached coalesced image of the dirty rows (#878; DRF §6.3). Addendum-6/7 (2026-07-02) instead read the live store at flush, with no detached buffer at all | **three** owned copies, none of them coalesced into a single image: `SweepSlot` payloads (A, with a full-lane intermediate), the R1 retry clone (B) and the R2 freeze image (C) |
| **allocation ownership transfer** | handing the buffer to Arrow without a copy | `Buffer::from_vec`, adopting the allocation. Witnessed by the pointer check in `soa_to_lance.rs:147-188` (`df1d0832`, 2026-08-07) | **not applied to the cycle writer.** `build_batch` appends through `FixedSizeBinaryBuilder` (D), and Phase A (`7d8d2248`, 2026-08-09) recorded this as "the honest copy boundary" |
| **durable representation** | the bytes after the manifest create | a verbatim `FixedSizeBinary(512)` full-zip slab. The cycle sink writes frame, landing and image row kinds, with the landing payload NULL | as designed, plus the two encoding costs of §10.1: presence padded to a 512-byte cast, and NULL landing slots that still reserve 512 bytes each |

#### Supersession history

| date | commit | what it established | status now |
|---|---|---|---|
| 2026-06-06 | — | `cycle-coherent-soa-snapshot-v1`: copy-on-write column snapshots, swapped with an `Arc` | excluded by the one-owner ruling (no snapshot isolation) |
| 2026-07-02 | `9dfaf407` | Addendum-6: the cast carries a descriptor, read at flush through `NodeRowPacket::as_le_bytes`. "No double-buffering, no copies". A mutation freeze on rows while they sink | the freeze is withdrawn by Addendum-7. The descriptor stands in `batch_writer.rs:30-39` and `persist_sink.rs:193`, unwired |
| 2026-07-02 | `e0027b02` | Addendum-7: no refusal. Coalescing comes from reading the live store at flush (last-state-wins) | stands in the docs. Once there is no freeze, the flush-time read races the owner's mutation: this is §10.3's one-copy inference (an inference under premises, §10.5; not a lower bound) and OPEN deferred validity |
| 2026-07-02 | `a9ed99cb` | W1b implemented: `SweepSlot.payload` holds owned bytes ("bytes here") | **the first divergence**, the starting point of A |
| 2026-08-02 | `c82a3367` | `cycle_driver` instantiates `BatchWriter<Vec<u8>>`. #878 accepts the duplication as probe-only and requires a single image in the concrete sink | B and C enter here. The concrete-sink requirement was met for **persisted** bytes (landings written NULL), not for in-memory ones |
| 2026-08-07 | `df1d0832` | bake: verbatim slab, `Buffer::from_vec` adoption with a pointer witness, the mmap deployment pattern | stands, on the bake path only |
| 2026-08-09 | `7d8d2248` | Phase A: the concrete `LanceCycleWriter`. Builder copy and `to_vec` on read, named as the copy boundary. It records the `BatchWriter<Vec<u8>>` contradiction "not silently corrected" | stands. D enters here, two days after the bake had shown adoption |
| 2026-10-10 | — | split tunnel: sparse append plus resident fold | stands, as a pattern measured in a consumer |
| 2026-10-24 | — | DRF §6: one complete row image per changed destination, without a second writer. The zero-copy law's DR64³ cache exception (scoped, a HYPOTHESIS until DRF-P2) | stands as reference design. §6.5 repeats Phase A's copy boundary |

#### Verdict: does today's overhead come from the divergence?

**For about 8.4 of the 9.4×, yes. The remaining ≈1.0× is the designed write buffer itself.**

| stage | ratio | against the design | kind |
|---|---|---|---|
| A | 2.85× | ≈1.0× is the designed write buffer: one copy per dirty byte, which #878 and DRF describe and §10.3's one-copy inference expects (§10.5: an inference, not a lower bound). The full-lane intermediate and the per-cast padding go beyond it | about 1.0× designed, the rest divergence |
| B | 1.70× | in no design. #878 already lists "`SweepSlot` owns payload bytes" as a probe-only duplication | divergence |
| C | 1.88× | the exact in-memory duplication #878 names (owned payload plus freeze image), never closed after the probe | divergence |
| D | 3.03× | Phase A's builder instead of the bake's adoption. Doubled by NULL landing slots | divergence (the transfer), plus encoding (the NULL slots) |

This changes the framing of §10.3, not its result. §10.3 tells the history as "the descriptor was designed and is unwired". The full record holds **two** designs that have never been reconciled in writing:

- **Addendum-6/7, deferred.** A descriptor read from the live store at flush. There is no detached buffer, and the validity contract is OPEN.
- **#878 and DRF §6, eager-detached.** One coalesced image of the dirty rows, built once and then independent of the source. This is the two-representation shape: one working representation, one write buffer.

The later documents describe the second. DRF §6.5 releases a focus lease only when "writer inputs are genuinely independent of that source, not merely when a descriptor names a future live SoA read". Neither document retires the other. §12 step 1 is that choice, and it is not made here.

Under either design, today's path goes beyond the record in the same three places:

- more than one owned copy before Arrow (A's intermediate, B, C);
- a builder copy where adoption was available (D);
- an encoding that pays for NULL and padding bytes.

None of these needs a new buffer, a new writer or a new owner to remove; §12 step 2 removes them inside the existing path. No production code is changed by this section, and D3 is not approved.

### 10.5 Capture time and publication horizon: one chain, two capture points

**Assignment.** EXO-552 coordination `3bafad59`. Read DRF §6 together with Addenda 6 and 7, and decide whether five things are successive stages that can coexist: the descriptor cast, an owner-local capture, the detached write buffer, the allocation transfer and the durable publication.

**Grades.** Everything below is a **reconciliation hypothesis** (H) unless it is marked IN SOURCE or OBSERVED. It is not a new design and not a choice made by Jan. MailboxFleet is quarantined, and nothing here proposes it, or any other resolver, writer, snapshot mechanism or registry.

#### The chain

| # | stage | where the record puts it | what holds the bytes |
|---|---|---|---|
| S1 | **descriptor cast**: names (mailbox, dirty range, cycle), carries no bytes | Addendum-6 point 1; `batch_writer.rs:30-39` and `persist_sink.rs:193` (IN SOURCE) | the owner, unchanged |
| S2 | **owner-local capture**: dirty positions → canonical rows, coalesced by destination, one complete row image each | DRF §6.1–6.3 (IN SOURCE). Addendum-7's "the sink reads the LIVE backing store at flush" names the same read | **the one copy** out of the owner's `&mut` regime |
| S3 | **detached write buffer**: the capture, kept until the outcome is known | #878 "one detached coalesced dirty-row image"; DRF §6.4: "an ambiguous commit reconciles using the **same frozen batch**, never newly sampled mutable SoA bytes" (IN SOURCE) | the capture's allocation |
| S4 | **allocation transfer**: Arrow adopts the capture | bake `soa_to_lance.rs:147-188` (OBSERVED). **G1** below | the same allocation |
| S5 | **durable publication**: the conditional manifest create | §6, C0–C2 (OBSERVED locally) | the store |

**H1. These stages are successive and can coexist.** Eager and deferred are not two architectures. They are the same chain with S2 at a different point:

- **Eager** puts S2 at S1. That is what today's `MapLog::advance_lanes` does: `LaneValues::payloads` captures at the cast (#14 C1/C2), and the descriptor never exists.
- **Deferred** puts S2 later, at a flush point.

In both, S3 to S5 are identical. What Addendum-7 calls coalescing is S2's coalescing. A capture taken later sees more writes per row, so fewer bytes are captured in total.

**What the record already rules out, under H1 (IN SOURCE):**

1. **The live read happens once, at S2, and never again for the same cycle.** DRF §6.4 forbids re-sampling live bytes on an ambiguous outcome. Addendum-7's flush-time read is therefore lawful only as S2. A retry that re-reads the live store would publish bytes other than the ones the first attempt may already have committed. That is the case P3 tells apart only by `batch_hash`.
2. **S2 runs where the owner's bytes are lawfully readable.** That is either the owner itself, through `&mut self`, or a scope it lends, `Published<'a>` (`mailbox_soa.rs:235-247`). It is not a background task holding a borrow: `Published` cannot outlive its scope, and the owner never waits (§10.3). #14 §4–5 reaches the same conclusion and names the missing invocation: the writer has no owner or source context at flush.
3. **Partial-facet coalescing is not last-state-wins.** DRF §6.2 says an unqualified "last payload wins" is wrong when several sources update different facets of one 512-byte row. Addendum-7's last-state-wins is sound for an owner capturing **its own** full rows, because the live row already contains every facet's latest write. It is not sound for a write-back into a row the writer does not own. These are two cases, and they must not be merged.

**G1 / G0, OBSERVED** (`probes/d2r-capture`, arrow only; `receipts/d2r11/run-capture_retention.log`).

The setup: 1,024 dirty rows of 512 bytes, captured once, adopted by `Buffer::from_vec`, then held for a retry by `RecordBatch::clone`. The owner then mutates every lane byte.

| step | bytes allocated | address |
|---|---|---|
| capture | 524,288 = the payload | — |
| adoption | 200 (column and batch metadata) | the capture's own allocation |
| retention | **16** | the same buffer |

The retained bytes are the captured bytes, not the owner's later state.

G0 is the can-it-fire case: a deep copy of the column is counted, at or above the payload size, and lands at another address. The disable retains by deep copy, which is what R1's `Vec<SweepSlot>::clone` does. It allocates 524,488 bytes and turns G1 red (`disable-capture-retention-deep-copy.log`).

**What G1 shows.** Under the measured representation, S3 and S4 together cost no payload bytes beyond the one capture. So the retry cache can be the adopted buffer itself, and R1 (stage B, 1.70×) is not needed to hold "the same captured bytes".

**What G1 does not show:**

- that Lance's write path leaves the batch's buffers intact for a second attempt (no Lance write is run here);
- that an ambiguous outcome can be detected;
- anything about when S2 may happen.

#### Generation attribution: what a capture can lawfully be labelled with

IN SOURCE, `mailbox_soa.rs:241-242`: "`current_cycle` and `last_write_cycle` are NOT revisions of the bytes: the field setters and the public columns move neither." `write_row` stamps `last_write_cycle` (`:463-509`), but the setters and the public columns do not.

Consequences:

- **No per-row generation stamp in the owner is a lawful attribution for captured bytes today.** A capture labelled "cycle *v*" asserts something the owner does not record.
- **The attribution source in source is the publication scope plus content:** the bytes read under one `Published`, identified by their own hash.
  - That is enough for retry and reconciliation: P3 reconciles by data, and G1 retains the identical bytes.
  - It is not enough to say which of the owner's logical cycles produced a deferred capture.

#### Unresolved timing and authority (OPEN; owner decisions, not research results)

| # | question | why it is open |
|---|---|---|
| T1 | **The capture point.** Eager (at the cast) or deferred (at a flush point). If deferred, who invokes S2, and where does the owner yield? | the record holds both (§10.4). #14 §5 shows the invocation is missing. This is §12 step 1 |
| T2 | **The publication horizon of a deferred capture.** Cycle *v*'s frame may carry writes from after *v*. Is the published horizon "at least *v*" (Addendum-7: the replay target is the row's latest state), or exactly *v*? | Addendum-7 implies "at least *v*". No frame field states it, and §3's chain identity is per logical cycle |
| T3 | **The generation label.** What a frame's cycle id asserts about its bytes, given that the owner's cycle stamps are not byte revisions | IN SOURCE above. No owner-side revision exists |
| T4 | **What `batch_hash` attests.** It attests the content and identity inputs it hashes (the canonical landings), by construction. It does not attest semantic generation truth: a correct hash over mislabelled bytes is still a correct hash (D2-R12 H2-1) | regraded (review `e8f8f430`): not an open owner choice; what remains open is T3 |
| T5 | **Ambiguity detection.** An outcome is classed ambiguous, failed or succeeded at the existing cycle-store boundary (`SealFailure`, poison, `Settled::OutcomeUnknown`) | regraded (review `e8f8f430`): an **existing boundary**, not an owner choice. G1 only shows retention is free; D2-R12 H2-2 shows a retained capture reconciles |
| T6 | **Partial-facet updates across owners** (DRF §6.2) | regraded (review `e8f8f430`): belongs to the registered mutation authority investigation (EXO-555), not transport. It is not modelled here as a writer mutating another owner's row |

**H2, the next research question.** If S2 is deferred, is "at least *v*" a lawful horizon for a frame under §3's chain and the D2-R10 restore? Concretely: can a restore of cycle *v* return bytes written in cycle *v*+1 without breaking any existing invariant (route claims §4; `scan_image` coalescing)? This needs a witness, not a reading. It belongs to whoever takes T1–T2. **Answered in `12-deferred-capture.md` (D2-R12):** no. A frame labelled *v* that carries *v*+1 bytes restores without error but mislabels exact *v* (H2-1). The lawful deferred form publishes at the cycle the bytes reflect.

#### Correction to this document's own wording (regraded, not deleted)

- §10.1 said that bytes allocated bound the bytes copied. **Regraded:** the ledger measures **allocation**. It is not bytes copied, storage size or throughput.
  - Copies into an existing buffer are not counted.
  - A moving `realloc` copies more than it counts.
  - Hashing traverses bytes without allocating.
  - Zero-filled allocations (`vec![0; 512]`) allocate without copying until filled.
- §10.3 called one copy per published byte a "lower bound". **Regraded:** it is an **inference under stated premises**, not a universal bound. The premises:
  - the owner mutates in place;
  - it never waits for the write;
  - there is no copy-on-write;
  - the durable bytes must be the bytes of one capture;
  - Arrow needs an owned buffer.

  1.0× is a **candidate under the measured representation** (G1 plus D'2), not a floor. A different representation, for example per-row allocations that the owner hands over and replaces, moves the cost rather than removing it. That was not measured here.

### 10.6 Cross-reference: durable-rs #14 (independent source audit)

#14 (merged to main in `d864223`; [`11-transport-publication-convergence.md`](11-transport-publication-convergence.md)) audits the same path from source at lance-graph `719c575`. Its maintainer owns that document. This section links the two documents and does not merge them.

| #14 | this document | relation |
|---|---|---|
| C1, C2 (full-lane LE temporary; per-cast zeroed allocation plus copy) | A | the same operations. #14 places them before `try_submit` in source; A measures their allocation |
| M0 (`try_submit` moves, no clone) | row 3, "transferred" | agree |
| C3 (`casts.clone()` retry cache) | B | agree that it is not required by fire-and-forget or Arrow. §10.5 G1 adds that the retry can hold the adopted buffer at 16 bytes |
| C4 (`freeze` image clone) | C | agree: it is a cost of the dual-owned representation, not of coalescing |
| H1 (hash traversal) | inside C | agree: a traversal, not an allocation |
| C5 (`FixedSizeBinaryBuilder`) | D | #14 calls it the justified **encoding boundary**, and it is where the physical format is fixed. That does not make the builder copy necessary: after a capture, copying through the builder is additional payload movement, while adopting the capture (D'2, G1) is not. G1 is an isolated representation witness, not a Lance path (corrected per review `e8f8f430`; this row first read "either way, one copy") |
| R1 (`scan_image` `to_vec`) | §4, restore | agree: outside the forward path |
| §4–5: the missing owner or source resolver at flush | §10.5 point 2 and T1 | the same gap. §10.5 adds the generation-label fact (T3) |

**Contradictions resolved.**

- This document's "bytes allocated bound bytes copied" and "lower bound" are regraded in §10.5. #14 makes no runtime claim, so there is nothing to reconcile there.
- The pins differ: `075602c` here, `719c575` in #14. Main moved only xlog `cube/prepared.rs` and touched no write path (§13 baseline). The line numbers cited here are at `075602c`.

**Still to adopt or challenge.** #14's PROPOSED gates 1–6 (§7 there) fit S1–S5 above. Gate 3 ("freeze selects descriptors without C4 payload cloning") is consistent with G1. Gate 2 (fail closed on stale or foreign resolution) is T1's open half.

## 11. The durability obligation matrix under one owner

The one-owner ruling (EXO-555, lance-graph #2333) changes which obligations are contract and which are topology. A background persistence worker is not an additional owner.

| obligation | under one owner | evidence | status |
|---|---|---|---|
| commit point = one conditional manifest create | contract | C0–C2 (local filesystem) | **WITNESSED** locally; production store **OPEN** (§7) |
| a hint overwrite after the create is discovery only | contract | C0, C2 | **WITNESSED** |
| B3, concurrent publication by two processes | **reclassified: a topology obligation, not a coordination requirement.** No lease, lock or registry | in code there is no cross-process exclusion. `WriterClaim` is an in-process `OPEN_WRITERS` set only (`cycle_sink.rs:268-298`), and no production binary constructs a cycle writer | **OPEN**: whether deployment and restart can overlap an old and a new process is a deployment fact, not shown in code |
| if overlap is possible, fence the zombie at the existing authority | the conditional create plus an expected version (`cas`), with no new writer | P1–P4, the `disable-expected-version` and `disable-cas-prereconcile` receipts | **CANDIDATE**: not in `LanceCycleWriter`; it is a production change (D3, unapproved) |
| reconciliation hash | contract, where shown necessary | P3: the same id with a different batch is told apart only by the hash | **KEEP** |
| route claims across a restart | contract | Q4 | **WITNESSED** |
| redelivery reconciled before a new claim | contract | §4 | **PARTIAL**: restore is the authority; there is no pre-claim containment check |
| completeness after retention | contract | §3 | **OPEN** (design only) |
| machine crash / fsync | store | — | **UNVERIFIED** |
| owner-to-publication transport | contract | §10 | **PARTIAL**: 9.4× allocated today, 1.0× a candidate under the measured representation (§10.5); capture point and publication horizon open (T1–T4) |
| external effects | **separate** from cycle durability | Microsoft K3 is an external-effect witness only | out of scope here |

## 12. A minimal convergence sequence

Nothing here adds an owner, a tuple carrier, a writer, a snapshot mechanism, a WAL, a registry or a lease. Per the cross-session instruction, the shared transport interfaces are not changed before the durable convergence ledger is reviewed: this document is this session's contribution to that ledger, and no production code is touched.

1. **Decide the publication semantics of a cycle's bytes:** as of seal (eager: one detached coalesced dirty-row image, the #878 and DRF §6 design) or as of flush (deferred: a descriptor read from the live store, the Addendum-6/7 design). §10.4 records both and their history. Every transport step below that touches `SweepSlot` or the writer job is gated on this. *Owner: architecture review, not this session.*
2. **Steps that hold under either answer:**
   1. Remove `payloads()`'s full-lane intermediate copy (row 3, the second copy).
   2. Build the payload column with `Buffer::from_vec` from one contiguous owned buffer (row 6; D → D'2).
   3. Drop the R1 retry clone on the `MapLog` path (row 4).
   4. Drop the R2 image and R2b, hashing in place. The falsifier is a `batch_hash` byte-identical to today's.
3. **Under the answer from step 1:**
   - **Eager:** keep one transfer at submit. The floor is 1.0× plus encoding.
   - **Deferred:** give the writer the owner and source context at flush (the descriptor `(mailbox, dirty range, cycle)`, already specified). Define the resolution point at which the owner yields. Define what `batch_hash` attests for a coalesced cycle.
4. **Physical encoding**, separately: presence padding and NULL slots in `FixedSizeBinary(512)`.
5. **Topology:** establish whether processes overlap. Only if they can does `cas` enter `LanceCycleWriter` (D3, unapproved).

For other sessions' refactors, which keep the existing descriptor contracts and their historical witnesses:

- `SweepSlot::payload`'s descriptor contract (`persist_sink.rs:193`);
- `batch_writer.rs`'s Addendum-6 zero-copy sink;
- `MailboxLanes`'s per-publication address scope.

These are the design this ledger converges on. Lance-graph #2332 should be checked against §10.3 before any of these implementations is retired.

## 13. OPEN, PARTIAL, BLOCKED

**OPEN**

1. **Topology:** can an old and a new process overlap on one store during a restart? If not, P1–P4 fall outside the contract and `cas` reduces to P5–P7 protection (§11).
2. **Production object store:** which store it is, and C0–C2 and P1–P3 run against it. The guarantees needed are listed in §7.
3. **Whole-cycle completeness without history:** a predecessor reference in the frame (design only, §3).
4. **Deferred descriptor validity:** the publication semantics of a coalesced cycle (§10.3). Split in §10.5 into T1 capture point, T2 publication horizon, T3 generation label, T4 hash attestation; next research question H2.
5. **Funnel, multiplicity:** where a registered method declares aggregate, repeat-mutate or deduplicate for a joined contribution (§8).
6. **Owner of cube relations:** `Cube::new` copies tuples into its own lanes. `CubeLanes` is an in-place read socket over that copy; it does not show that the Cube is owner-backed.
7. **Redelivery identity:** what the domain key of "the same input" is (§4).

**PARTIAL**

1. **Redelivery:** restore is the authority, but there is no pre-claim containment check (§4).
2. **Transport:** the ledger and the authority map are measured (§10.1–10.2), and the divergence from the historical design is traced per stage (§10.4). 1.0× is shown as a candidate for the Arrow stage and for retry retention only (D'2, G1); no Lance write was run with it.
3. **Relational landing:** R1 witnesses **zero associative lookups**, a **correct correspondence** (bag and order against the oracle), and **correct durable recovery** (a fresh-process restore). It does **not** witness zero payload copies or zero allocations: its landing goes through row 3 and then rows 4–6.
4. **Interner ids vs placed coordinates:** codegraph interner ids are not placed coordinates. The `pos.at` mapping (`Positions::of_id`) is the existing position table and stays the only mapping authority. R1 lands coordinates and decodes only at the edge, through the landed map.

**BLOCKED**

1. **`cas` in `LanceCycleWriter`:** a production change. D3 is not approved.
2. **Admission:** an `ExecPermit` issuer (Jan's decision); versioned role→class grants; bindings for principal, guard source and OGAR `now_millis` (§5).
3. **Shared transport interfaces:** these wait on the durable convergence ledger review (§12).

**Handed off**

- **Flow Kimi** owns the general relational composition, MethodBinding contributions, address-native landing and tuple-oracle equivalence. This round's 410-row witness (R1–R4, 0 against 1,230 lookups) and its disables are handed to Flow Kimi as evidence, not as a competing Cube executor.
- **Not read this round:** OGAR `ActionDef` apply and `cube/body.rs`.

**Baseline.** lance-graph is pinned at `075602c`. Main has since moved to `719c575`, which adds xlog `cube/prepared.rs` and touches no write path. The receipts are from the pin.

## Reproduce

```bash
cp receipts/d2r11/Cargo.lock.resolved probes/d2r-restart/Cargo.lock
```

```bash
cd probes/d2r-restart && CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked --test publish_modes --test commit_point --test route_claims --test relational_landing -- --nocapture --test-threads=1
```

The §10.5 witness needs no sibling checkout:

```bash
cp receipts/d2r11/capture.Cargo.lock.resolved probes/d2r-capture/Cargo.lock
```

```bash
cd probes/d2r-capture && cargo test --locked -- --nocapture --test-threads=1
```

The sibling checkouts must sit at the pinned revisions beside this repository, as for D2-R8 through D2-R10.
