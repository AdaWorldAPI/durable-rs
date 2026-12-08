# D2R-8: Composed native function, real kill, independent re-derivation

**Status:** experimental witness. D3 is NOT approved. No sibling repository was changed: every sibling `git status` was empty after the runs (`receipts/d2r8/env.txt`).

**The question.** Can a composed native function over a version-addressable source survive a real process kill and be re-derived in a fresh process, without persisting its intermediate results? And which guarantees does that leave open?

**Short answer.**
- **Deterministic re-derivation after a real SIGKILL works.** It needs only the source version and the binding digest. No intermediate result and no answer has to be persisted.
- **Committed progress survives a worker kill. Uncommitted progress is not reported as committed.**
- **Three guarantees are not provided by the primitives:**
  - **Pinning.** A key pinned to an older version cannot be served, and nothing in the primitives refuses it. Only a check in the probe does.
  - **External effects.** An effect is repeated after a kill between the effect and its acknowledgement.
  - **Duplicate intake.** A re-drive of committed intake lands again as a new version.

## 1. What was composed

The smallest existing composition that runs a multi-step method over versioned lane data. Every primitive is used through its public API as it stands at the pinned revision.

| primitive | location (lance-graph `b5cf25d`) | contract it is used for |
|---|---|---|
| intake `Table` binding | `crates/lance-graph-intake` | the owner's field → lane binding the lanes land under |
| `MapLog::create` / `resume` / `advance_lanes` / `settle_next` | `crates/lance-graph-dt64-lance/src/lib.rs:331, 356, 421, 565` | land lane tiles as one advance, one cycle, one Lance version; applied only after the seal resolves |
| `restore` | same file `:770` | rebuild the table and every lane tile as of its last write from sealed landings |
| `LanceCycleWriter` + `cycle_writer` | `crates/lance-graph/src/graph/cycle_sink.rs:329`; `crates/lance-graph-supervisor` | the durable boundary: one Lance commit per sealed cycle |
| `BindStore`, `MethodRef`, binding digest | `crates/lance-graph-dt64` | immutable method registration; digest is the cross-process identity (F32) |
| R2IL `prepare` / `run`, `ExecPermit`, `FoldDialect` | `crates/lance-graph-r2il/src/binding.rs:376`; `crates/lance-graph-mask-risc` | resolve, admit and execute the composition; the receipt names plan id, method and frame |
| `R2ILVocabulary` arities | OGAR `e1e3734` `crates/ogar-r2il`, `crates/ogar-loco` | word labels → opcodes |

**The composed method** is lance-graph-r2il's `ORDER_A` fixture (`tests/integration/binding.rs`). It is four polyfill words over one immutable DT64 method:

- `m = a < 5`
- `s = SUM(b) where m`
- `t = s + 1`
- `s = s * 2`

The answer is `[(4, 2s), (5, s + 1)]`. The intermediate `m` is never an answer (`Receipt.output.intermediates = [3]`).

**Inspected and not used:**
- **No crate directory named `lance-graph-flow*` or `*context*`** exists under `lance-graph/crates` at `b5cf25d`. The graph-flow runtime lives in rs-graph-llm, and its durability behaviour is in `07` (F29, F36).
- **`CausalEdge64`** (`crates/causal-edge/src/edge.rs:175`): this derivation carries no causal edge.
- **XLOG** (`crates/lance-graph-xlog`) is the codegraph fold cube. A search for a commit-boundary type found no hit. The durable boundary in this composition is the cycle writer's seal.
- **Temporal `QueryReference`** (planner): it is not wired to dt64-lance `restore`. That is gap G1 below.
- **thought-git** (`crates/lance-graph-thought-git/src/lib.rs:34`) states the principle this witness tests: *"There is no receipt. Replay is class-governed: the input is a sealed Lance version, the computation an admitted, immutable DT64 method."* Its `land` path writes through the same cycle writer. It was not exercised.

## 2. Independent oracle

- **Scalar oracle.** `oracle(a, b)` computes `s = Σ b where a < 5` directly from the method's meaning, without R2IL or mask-risc. It runs twice:
  1. in the supervisor process, over the generator's values, never read from Lance;
  2. in the restarted process, over the raw lane values `restore` returned.
- **Pinned identities.**
  - Source: dt64-lance version 1 = Lance head 2 (genesis plus the advance).
  - Binding digest: `93f8c192c46a320411dfac8bd70db101`.
  - Plan id: `b8700cd797fbb422`.
  - Route version: 1 at position 3.
  - Composition: method 1 of class `0x7F0B_0001`.
  - Permit: an `ExecPermit` naming that method.
- **Expected v1 answer:** `[(4, 636), (5, 319)]`. Version 2 adds 100 to every `b`, giving `[(4, 6636), (5, 3319)]`.

## 3. Fault schedules: external supervisor, SIGKILL, explicit sync points

The supervisor is the parent test. Each worker is a separate OS process: the same test binary, run with one `#[ignore]`d phase. A worker that reaches a named point prints `@@HOLD=<point>@@` and blocks on its stdin, which the supervisor holds open. The supervisor reads that line, sends SIGKILL and waits; the receipts record `signal Some(9)`. No sleep places a fault.

| id | kill point | what a fresh process observes | test |
|---|---|---|---|
| K0 | dataset open, no cycle submitted | `restore` → `Replay(Empty)`, head 0. The re-derivation of v1 is refused | `k0_…` PASS |
| K1 | genesis and the advance submitted to the writer, writer not polled again (it shares the worker's task), so nothing has sealed | `Replay(Empty)`, head 0. **Nothing is reported as committed** | `k1_…` PASS |
| K2 | the advance has sealed (`Settled::Applied`), the replay key not yet handed back (the acknowledgement) | `last=1; tiles=3; head=2`. A fresh process re-derives `[(4,636),(5,319)]`, with the same plan id, equal to the key and to both oracles | `k2_…` PASS |
| K3 | the effect is done (one line appended and fsynced to an outbox file), no completion record | re-drive appends again: **2 effects** | `k3_…` passes **by asserting the duplicate** |
| K3c | control: no kill | 1 effect | `k3_control_…` PASS |

**Fault placement is verified, not assumed.** Moving K1's hold to after the seal turns `k1_…` red: the advance survives and re-derives (`receipts/d2r8/disable-k1-hold-after-seal.log`). Before the move, K1 is killed while the advance is submitted but not yet sealed, not after.

**Failure domain.** The killed worker is also the process that owns the Lance writer: Lance is embedded, with no separate storage server. So K0–K3 kill the writer process, while the operating system and filesystem survive. This is **not** equivalent to B-05's postmaster kill: there the storage server died and its client workers were orphaned. A machine or power-loss crash was not run, and fsync durability of the Lance commit is **UNVERIFIED** (BLOCKED here: no VM-level fault injection).

**"Immediately before commit"** is approximated by K1: submitted, not sealed. A kill inside `LanceCycleWriter::commit_cycle`, between its file writes and the manifest swap, cannot be placed without a hook in production code, so that point is **UNVERIFIED**.

## 4. Negative controls (fresh process after restart)

| control | observed | verdict |
|---|---|---|
| advance the source (v2 lands) and re-derive the v1 key | `refused:source-moved:pinned=1:restored=2`. **The refusal is the probe's own check:** with it removed, the v1 key is answered from v2's lanes (`matches_key=false`) | refusal PASS **only through the probe's check**. The primitives rebind silently (G1, G2) |
| change the method binding (threshold 5 → 6) | `refused:digest:pinned=93f8…01:now=7904…a2`. Without the check: a different answer, `700/351` | PASS. The digest is load-bearing |
| `MethodRef` from another store | `refused:prepare:Binding(ForeignStore)` | PASS (F32) |
| empty `ExecPermit` | `refused:run:NotPermitted` | PASS (F33) |
| route version never issued | `refused:prepare:Binding(FutureVersion { asked: 2, current: 1 })` | PASS |
| actor revocation | this composition has no actor. `run` takes a permit, not an actor | not executable here. Same path in rs-graph-llm: F27 FIRES (`07`) |
| duplicate invocation (D1: a second `create` on the same store) | `HashConflict` on cycle 0 → the advance settles `OutcomeUnknown`; store unchanged (`last=1; head=2`) | no duplicate commit (PASS); reported as `OutcomeUnknown`, not as a duplicate |
| re-drive after a lost ack (D2: `resume`, then land the committed v1 intake again) | lands as **version 2**, one more Lance version, same answer | nothing dedups intake (FIRES) |
| duplicate resume | the composition has no wait | not executable here. F36 FIRES in graph-flow (`07`) |

**Disable runs.** `--features disable-lane-kind` is a dt64-lance ablation: the i32 tiles restore as u64. Under it, `m1_restart…` and `k2_…` turn red, and the worker refuses (`refused:lane-shape`) rather than computing over the widened values (`receipts/d2r8/disable-lane-kind.log`). The changed-method, source-moved and K1 controls each carry their own disabled variant (above).

## 5. Verdicts

| axis | verdict | basis |
|---|---|---|
| computation | **PASS** | three fresh-process re-derivations (`m1_restart…`, `k2_…`, the v2 key in `m1_new_intake…`): each equal to its key, to the scalar oracle over the restored raw lanes, and to the plan id |
| durability (worker-kill domain) | **PARTIAL** | committed progress survives (K2); nothing uncommitted is reported as committed (K0, K1). Missing: no execution identity is recorded (G3); a re-drive duplicates intake (G4); machine crash and fsync are UNVERIFIED |
| provenance | **PARTIAL** | the receipt names plan id, method (digest) and frame source; digest, store and route refusals hold. Missing: a pinned older version cannot be read (G1), and the primitives do not refuse a moved source (G2) |
| authorization | **PARTIAL** | permit, foreign store and route skew are refused after restart. Missing: no actor on this path, and no record of historical admission (G5) |
| effect semantics | **FAIL** | K3: the effect ran twice. No effect-completion receipt exists in this composition (G6) |

## 6. Gaps, classified

| id | gap | class | falsifier |
|---|---|---|---|
| G1 | `restore` returns each tile only as of its last write. A source version older than the head cannot be read, although Lance keeps every version immutable | **COMPOSITION GAP** (the data exists; no reader is composed onto it) | `m1_new_intake…`: `pinned=1:restored=2` |
| G2 | nothing in `restore` or `prepare` takes the pinned source version, so a stale key re-derives silently from newer data unless the caller checks `restored.last` | **MISSING SEMANTICS** | same test, `D2R_NO_SOURCE_CHECK` arm: `matches_key=false` |
| G3 | no execution identity is persisted. After K2 the store says only "v1 sealed", not which invocation sealed it or whether its acknowledgement was sent | **MISSING SEMANTICS** | `k2_…` (recovery needed the supervisor to know the intent) |
| G4 | a committed intake re-driven after a lost acknowledgement lands again | **MISSING SEMANTICS** | `d2_…` |
| G5 | admission is an in-memory `ExecPermit`, rebuilt after restart. Historical admission evidence and authorization for a new execution are not distinguished on this path | **MISSING SEMANTICS** | `m1_missing_permit…` shows only the present-tense check |
| G6 | no completion record for an external effect | **MISSING SEMANTICS** | `k3_…` (F30, now with a real kill) |
| G7 | storage-process and machine-crash domains | **BLOCKED** / **UNVERIFIED** | none run |
| G8 | Codegraph effect evidence for the composition's crates: the only `*.effects.tsv` in the tree is a test fixture, and effects rows cover panicking asserts and deref writes, not I/O. A missing row is not proof of no effects (`lance-graph-codegraph/src/effects.rs:10-13`) | **UNVERIFIED** | none |
| — | digest-stable method identity, store and permit refusal, durable seal-then-apply, the no-false-commit order | **EXISTING CAPABILITY** | `m1_changed…`, `m1_foreign…`, `m1_missing_permit…`, `k0`, `k1`, `k2` |

## 7. Minimal durable state

| category | in this witness | persisted by the system? |
|---|---|---|
| immutable source | lane tiles (3 × 64 values + presence) per sealed cycle | yes (Lance, via the cycle writer) |
| reconstructible by composition | `m`, `s`, `t`, the answer, the plan id | **no, and not needed**: re-derived equal in every run |
| durable execution metadata | the pin `(source version, binding digest, route version, composition id)` plus an execution identity | **no**: the probe's supervisor held the key (G2, G3) |
| external observations | none: every input is landed intake | n/a |
| effect-completion receipts | needed for K3 | **no** (G6) |
| admission / authorization evidence | permit, issued in memory | **no** (G5) |

**A smaller representation is demonstrated.** The supervisor's key carried an answer and a plan id, and both were only used for checking. What re-derivation needed was the source version and the binding digest (plus the route version and composition id, which are constants here). As binary that is 40 bytes (8 + 16 + 8 + 8), against the full answer and every intermediate.

## 8. Exploratory measurements

These come from a debug build (`CARGO_PROFILE_DEV_DEBUG=0`, unoptimized), on one machine, with no matched workload. They are not benchmark claims.

| quantity | value |
|---|---|
| durable writes for genesis + one advance | 2 Lance versions (head 0 → 2); +1 per further advance |
| physical bytes on disk after genesis + v1 | 16,725 B in 7 files |
| logical lane bytes per advance | 768 B of values + 24 B of presence |
| replay key (what the supervisor held) | 98 B of text; the necessary part is 40 B as binary |
| intermediate results persisted | 0 |
| serialization boundaries | one per advance: lane values into Lance rows. The answer is never serialized by the system |
| `restore` latency, fresh process (open + replay) | 60–76 ms (5 runs in `run.log`, debug) |
| composition latency (prepare + run) | 137–213 µs (same 5 runs, debug) |
| peak RSS of a re-derivation worker | 162–165 MB `VmHWM` (debug test binary, Lance stack linked) |
| observable effects | K3: 2 for one intended effect; K3c: 1 |

## 9. Against Microsoft B-05

B-05 (`receipts/r0/crash-baseline-b05.txt`, pg_durable 0.2.10 on PG 17.6):
- **Schedule:** `seq(INSERT, sleep 60)`; the postmaster was SIGKILLed about 10 s in, with the INSERT committed and the sleep in flight.
- **After restart:** the instance replayed to `COMPLETED`; the result was 30 bytes; `crash_probe` held exactly 1 row.

| | B-05 (observed) | this witness (observed) |
|---|---|---|
| killed process | PostgreSQL postmaster (storage server); workers orphaned | the worker, which embeds the Lance writer |
| kill point | after a completed effect activity, during a timer | four sync points: K0–K3 |
| recovery | automatic replay to completion | none automatic: a fresh worker re-derives on request from (version, digest) |
| completed effect re-executed? | no (1 row) | K3: **yes** (2 effects). The schedules differ: B-05's kill was not placed between the INSERT and its completion record |
| what replay reads | orchestration history (completed activity results) | the sealed source version plus the immutable method; nothing per step |
| intermediate results persisted | per activity, as history events | 0 |

**What both must persist:**
- new intake;
- external observations (timers, events);
- effect completion.

B-05 shows Microsoft persisting effect completion. This witness shows that our composition does not (G6).

**What Microsoft materializes that we re-derive:** completed activity results. In this witness the three intermediate steps and the answer were re-derived, equal, from (version, digest).

**What our side adds:**
- the binding digest as the method identity;
- refusal of foreign stores, unissued routes and missing permits after a restart.

**What our side lacks:**
- an execution identity (G3);
- intake deduplication (G4);
- historical admission evidence (G5);
- effect completion (G6);
- a pinned past-version read (G1).

**Not established:**
- **Byte counts for B-05.** Kimi's receipt gives the result size (30 B) but not the history size.
- **The B-05 analogue of K3**, a kill between the INSERT commit and its completion event.
- **Whether pg_durable's INSERT and its completion record commit atomically**, given they share one PostgreSQL. That would explain the single row, but it is INFERRED and not checked.
- **Whether Microsoft persists references instead of payloads** for this workload. Not examined; nothing here assumes it is absent.

No superiority claim follows: the workloads, failure domains and durability settings are not matched.

## 10. F21–F37 applicability

| id | here |
|---|---|
| F21, F24 (redelivery runs again) | D2: a re-driven intake lands again (G4). D1: a re-created log is refused by hash conflict |
| F27 (revocation) | not on this path (no actor). See `07` |
| F29 (no save before the first boundary) | K1: progress submitted but not sealed is lost, and correctly not reported as committed |
| F30 (crash between effect and completion) | **reproduced with a real SIGKILL**: K3 |
| F31 (handle resolves to another plan) | analogue: a stale source key re-derives from newer data unless the caller checks (G2). Route skew and digest drift are refused |
| F32 (MethodRef across stores) | holds after a real restart; the digest is equal across the write, extend and re-derive processes |
| F33 (no permit, no step) | holds after a real restart |
| F36 (duplicate resume) | not executable: the composition has no wait |
| F22, F23, F25, F26, F28, F34, F35, F37 | not on this path; results stand as in `07` |

## Reproduce

Run with checkouts side by side (durable-rs, lance-graph, OGAR, ndarray), toolchain 1.100.1:

```bash
cd probes/d2r-restart && CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 cargo test -- --nocapture --test-threads=1
```

Disable run (dt64-lance lane-kind ablation; `m1_restart…` and `k2_…` must fail):

```bash
cd probes/d2r-restart && CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --features disable-lane-kind -- --test-threads=1 m1_restart k2_
```

Raw receipts: `receipts/d2r8/run.log`, `disable-lane-kind.log`, `disable-k1-hold-after-seal.log`, `env.txt`.
