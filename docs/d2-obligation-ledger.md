# D2 obligation ledger — EXO-551

Status legend: OBSERVED / INFERRED / PROPOSED / UNVERIFIED.
Upstream pins: PR #2 / upstream.lock. Native substrate: AdaWorldAPI/lance-graph@cf1f1a6a23af4005ad9bc21122034a47af9244d9 (HEAD 2026-12-08, PR #2326).

## 0. Two contracts, not one (requirement 1)

- **R0 (integrated set):** pg_durable 0.2.10 pins `duroxide 0.1.30` and
  `duroxide-pg 0.1.34` from crates.io (Cargo.lock checksums in upstream.lock).
  This is the contract the SQL surface (`df.*`) actually runs against.
- **R1 (standalone set):** duroxide 0.2.1 + duroxide-pg 0.2.0 (fork SHAs),
  semver-incompatible with R0 (`0.1.x` vs `0.2.x` major lines).
- OBSERVED: the D0/D1 receipts execute R1 only. The R0 trait surface was NOT
  audited line-by-line in D2 (0.1.30 source not fetched) — the obligation
  ledger below is R1-first; every entry carries an R0 column whose cell is
  UNVERIFIED where the 0.1.30 source was not read. Requirement 2 honored: no
  upstream version was normalized or modified.

## 1. Obligations (R1 contract; source duroxide@93f5223, duroxide-pg@e54e7cd)

| # | Obligation | Upstream anchor | Executed evidence (PR #2) | R0 status |
|---|---|---|---|---|
| O1 | Work-item fetch returns exclusive lease (lock token) | providers/mod.rs trait docs | lock_expiration PG 15/15; instance_locking 11/11 (dxpg-m2/m3) | UNVERIFIED |
| O2 | Atomic fenced ack: ack conditioned on lock token + execution metadata; duplicate/concurrent ack rejected; zero-row ack raises | validation/atomicity.rs; TLA FIXED `ReleaseInstance` raise | atomicity 5/5, error_handling 7/7 (dxpg-m1) | UNVERIFIED |
| O3 | Lease renewal never shortens deadline; renewal fenced against expiry | TLA `NeverShorten`, `NoStaleRenewal` | TLA: holds for FIXED-safety config (expected.tsv) | UNVERIFIED |
| O4 | Abandon releases claim immediately or with redelivery delay | validation/queue_semantics.rs | queue_semantics + PG suite pass (dxpg-m4/m7) | UNVERIFIED |
| O5 | History append conditioned on (instance, execution_id, event_id) uniqueness | TLA `AckHistory` CanLock("H") + base==Len(history) | race_replay PG 20/20 (dxpg-m4); replay engine 201/201 | UNVERIFIED |
| O6 | Duplicate delivery tolerated: at-least-once + idempotent disposition, no exactly-once claim | dx README; validation/poison_message.rs | poison suites pass; TLA MAIN violates ExactlyOnceConsumption by design | UNVERIFIED |
| O7 | Wall-clock skew tolerance bounded ([-MaxSkew, MaxSkew]); DB time monotonic | TLA header assumptions | TLA: even FIXED violates NoExpiredRenewalAt{Check,Write} under strict-clock configs | UNVERIFIED |
| O8 | Timer/schedule delivery (cron, waits) | dx timer suites; pg 24_wait_for_schedule | timer_tests 9/9; schedule_with_retry 44/44 | UNVERIFIED |
| O9 | Cancellation propagation & corner cases | validation/cancellation.rs | dx cancellation suites (48/48 + 27/27) | UNVERIFIED |
| O10 | Session locks: renewal, takeover after expiry, both-locks-expire | validation/sessions.rs | PG sessions 41/41 incl. takeover/expiry (dxpg-m6) | UNVERIFIED |

## 2. TLA+ lease model audit vs native fencing (requirement 5)

Model: duroxide-pg docs/tla/orchestration-leases (LeaseProtocol/LeaseRedelivery/
LeaseReleaseRace; configs MAIN/PR43/FIXED; expected.tsv).

Native counterparts in lance-graph@cf1f1a6:

| TLA mechanism | Native analog | Verdict |
|---|---|---|
| Lease token + deadline, recheck under advisory lock (FIXED `a.advisory`, `AckRecheck`) | Generation-qualified claims: thought-git slots are "generation-qualified so a reused slot is never read as the thought that lived in it before" (thought-git/src/lib.rs header); graph-flow plan: handles carry "source generation", "fail closed on generation or codebook change" | OBSERVED analog exists for token/fencing; deadline half is INFERRED-missing (no wall-clock expiry on generation claims) |
| History unique position append (`base == Len(history)`) | DT64 append-only route log + RouteVersion (`routed_at` answers "which classid at which RouteVersion"); BindStore idempotent register / BehaviourImmutable refusal | OBSERVED structural analog (version-conditioned write); single-writer enforced by "one canonical writer (LanceCycleWriter), never a second one" |
| Worker clock skew, monotonic DB time | r0 temporal tick probes: witnessed u64 tick lanes (lane, version, rows, digest); stale witness refused before seek | PARTIAL: witnesses attest data state, not lease expiry; upstream probe notes event time arrives unsorted and intake has no u64 lane — no monotonic lease clock native yet |
| NoDeadlock under abandoned-then-refetch | supervisor ractor one-for-one supervision, bounded mailboxes (1024), exponential backoff | INFERRED: liveness machinery exists but no lease-deadlock model checked against TLA schedules |
| TLA result that matters most: MAIN violates ExactlyOnceConsumption, NoDeadlock (multiple configs), NoDuplicateConsumption; FIXED holds safety/redelivery/release-race but still violates NoExpiredRenewalAt{Check,Write} | — | OBSERVED: the upstream contract itself only guarantees fenced at-least-once consumption; any native binding must not claim exactly-once processing |

## 3. XLOG atomic-ack feasibility (requirement 6)

- OBSERVED: lance-graph-xlog is an admitted chain-query layer ("XLOG's
  admitted chain query over the lance-graph substrate"); it evaluates `q(Y) :- r(X,Y), s(Y,Z)`
  and explicitly "XLOG itself is not a dependency … admission of an XLOG plan
  stays with the caller". It has no write path, no queue, no history append.
- OBSERVED: the atomic-commit terminal native is the supervisor cycle
  driver: plan D-LFA records "lance-graph-supervisor sealed cycle_driver owns
  state progression, WAL and versioned sparse apply … no graph-flow task may
  autonomously move a mailbox state or commit a Lance version", writes land
  "through the one canonical writer (LanceCycleWriter), never a second one".
- VERDICT: **XLOG alone cannot satisfy O2** (it has no mutation path at all).
  The candidate seam is supervisor WAL + canonical cycle writer + DT64
  version-conditioned route log: history append (H), queue delete (Q) and
  instance metadata (I) would need to land in one sealed cycle, mirroring the
  TLA ack's H→outputs→Q→I statement order inside one transaction. INFERRED:
  feasible in shape; UNVERIFIED: supervisor WAL's transaction boundaries vs
  the TLA ack interleaving (needs D4 crash witness).
- Name-collision warning (OBSERVED): "XLOG" in lance-graph ≠ a write-ahead
  durable-execution log. D2 uses "XLOG" only in the lance-graph sense.

## 4. Resident projections vs replay (requirement 8)

- OBSERVED (thought-git/src/lib.rs): replay is class-governed — "running the
  same admitted method against the same sealed version is the replay"; nothing
  beyond the landed sparse cycle is stored; `ThoughtTables::rebase` replays
  surviving thoughts against a new W0 and recomputes sparse XOR deltas
  (kept/redundant/discarded/refused).
- OBSERVED: spaces are "sparse per-slot XOR deltas over one borrowed base,
  merged on read" — a resident projection, not a history walk.
- INFERRED: this satisfies the duroxide read-side contract (`read`/
  `read_with_execution` returning the event history for replay) only if the
  projection is regenerable bit-for-bit from the sealed history — i.e. the
  projection may be a cache, never the source of truth. Native replay
  semantics (sealed version + immutable method) are strictly stronger than
  duroxide's event-sourced replay; the equivalence is PROPOSED as falsifier F4.
- PROPOSED: provider `read(instance)` maintains an incrementally rebased
  resident projection per active instance; on worker restart the projection is
  rebuilt by one replay pass (rebase), not by re-executing business logic.

## 5. Conformance suite as oracle (requirements 3–4)

- OBSERVED: duroxide ships a generic conformance corpus
  (src/provider_validation/, 22 modules) parameterized by `ProviderFactory`,
  instantiated for SQLite (234 tests, executed green) and Postgres (207
  executed green). It is a candidate independent behavioral oracle.
- Reuse paths for native primitives:
  a. **In-process (Rust)**: depend on `duroxide` (MIT) with feature
     `provider-test` and implement `ProviderFactory` over the native adapter
     (requirement 4). Feasible: same language, no upstream change needed.
  b. **Cross-process**: run the suite against a thin gRPC/HTTP shim exposing
     the native binding; weaker (serialization + concurrency semantics cross a
     boundary) — not recommended as primary.
- OBSERVED constraint: the oracle validates the Provider contract only. It
  says nothing about SQL-level `df.*` compatibility (R0), which remains
  UNVERIFIED until the blocked lane runs.
