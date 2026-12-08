# D2R-9: Native semantic closure and minimal integration proposal

Tracking: EXO-552. Related: EXO-553 (R0 baseline, B-05), EXO-554 (benchmark catalog).

This is a **read-only audit with experimental witnesses. D3 is not approved.** No production code changed in any sibling repository. Section 6 is a proposal that stops at the approval boundary.

The proposal keeps three questions apart:

- **Historical resolution** asks which source version an execution reads.
- **Execution identity** asks whether this is the same execution as before.
- **Effect semantics** asks what happened outside the store.

Each has its own owner, its own falsifier and its own acceptance gate.

## 0. Pins and grades

| tree | revision | state |
|---|---|---|
| durable-rs | `019ed29` (main, PRs #5–#8 merged) | this branch |
| lance-graph | `075602c` | clean, read only |
| OGAR | `e1e3734` | clean, read only |
| ndarray | `ff082e1` | clean, read only |

Receipts are in `receipts/d2r9/`:

- `run.log`: 18 passed, 0 failed.
- `disable-through-filter.log`: the A1 disable run.
- `env.txt`.

The probe is `probes/d2r-restart/tests/restart.rs`, which extends the D2-R8 probe.

Grades:

- **OBSERVED**: run here, with a receipt.
- **IN SOURCE**: read at the cited line.
- **INFERRED**: follows from the two above, not run.
- **PROPOSED**: a D3 candidate.

Kimi's independent D2-R8 reproduction remains outstanding. The Microsoft K3 artifacts were recovered and independently receipt-checked in D2-R10; §4.3 now records their supported findings and evidence limits (`10-session-recovery.md`, PR #11).

## 1. Source-pinned capability audit

All rows are IN SOURCE at lance-graph `075602c` unless marked otherwise.

| capability | location | what it guarantees | what it does not |
|---|---|---|---|
| Per-cycle sealed images | `lance-graph-dt64-lance/src/lib.rs:694` (`trait SealedImages`), `:770` (`restore`) | A fresh process rebuilds the route table and lanes from the sealed cycles it is given | Takes no upper bound: it folds **every** sealed cycle, last write wins |
| WAL identity | `lance-graph-planner/src/persist_sink.rs:109, :203, :219`; `content_hash` at `:392-410` (private) | `(cycle, batch_hash)` is the semantic identity of a committed batch. The hash covers the exact frame (`base_version` included) and the canonical landings | Nothing outside the writer can recompute it: `content_hash` is private |
| Commit outcomes | `lance-graph/src/graph/cycle_sink.rs:814` (`commit_cycle_inner`) | Outcomes: `Committed`, `Reconciled` (already durable: lost-ack retry), `NoChange`. Refusals: `HashConflict`, `Fenced`. Uncertainty: `Ambiguous` (resubmit the same frozen batch) | — |
| Fast path | `cycle_sink.rs:855-872` | A cycle above `committed_through` (seeded at open), offered on the cached head, appends with **zero reads** | The cached head is never re-read, so a writer in another process can move the real head unseen (§3, B3) |
| Writer ownership | `cycle_sink.rs:274-289` (`WriterClaim`, process-global `OPEN_WRITERS`) | A second writer **in the same process** is refused: "one logical writer per store" | Nothing is enforced across processes. The module doc (`cycle_sink.rs:44-56`) states that Lance 9+ has no atomic expected-version fence for Append |
| Route claim | `lance-graph-dt64/src/dr.rs:1041` (`claim`), `:1053` (`advance_at`), refusals `NotIssued` / `NotAfterLast` (`:681-686`) | A version can be claimed, then applied once and in order | Nothing binds a claim to an invocation that outlives the process |
| Intake submission | `lance-graph-dt64-lance/src/lib.rs:615-638` (`MapLog::submit`, `cast`) | Cycle = claimed route version (`CycleId(version.0)`) | A re-drive claims the **next** version: a new cycle, a new base, a new hash (G4) |
| Source revision | `FrameRevisions{source, …}` in `dr.rs`, durable in the markers | The source revision of every advance is recorded | Not fenced for monotonicity: D2-R8 D2 re-drove `source = 1` and it was accepted |
| Temporal read pin | `lance-graph-planner/src/temporal.rs:134` (`QueryReference`, `EpistemicMode::Strict`) | Planner policy over **physical** Lance versions | Not wired to dt64-lance `restore`. The WAL's semantic identity is the cycle, not the physical version |
| Effect classes | OGAR `crates/ogar-vocab/src/effect_class.rs:74` | Classifies effects: only `PurePredicateCondition` is F000-admissible, and `ExternalHost` / `TransactionEffect` are named | Records no completion. Gated classes go to `commit_via` as an `ActionInvocation` (OGAR `ogar-action-handler/src/dt64.rs:252-283`) |
| Codegraph effects | `lance-graph-codegraph/src/effects.rs` | Witnesses asserts and writes through dereferenced pointers | `NoneWitnessed` does not mean effect-free. The only `.effects.tsv` is a test fixture |
| thought-git | `thought-git/src/lib.rs:34` | "There is no receipt. Replay is class-governed." | Gives no guidance on effects: by design |

There is no crate named `lance-graph-flow*` and no context crate. XLOG is the codegraph fold cube, and no commit-boundary type exists. `CausalEdge64` plays no identity role on this path.

## 2. A — Historical derivation (G1, G2)

### 2.1 Witnesses

All are OBSERVED with fresh processes; each line was printed by the probe.

| test | setup | result |
|---|---|---|
| **A1** `a1_historical_source_is_resolvable_from_existing_primitives` | v1 and v2 written. Restore through a view that bounds the existing `SealedImages` surface to cycles ≤ 1 (`struct Through`, probe-local, read-only) | `restored_last=1:values=4/636,5/319:matches_key=true:matches_oracle=true` |
| A1, same store, unbounded `restore` | the head | `restored_last=2:values=4/6636,5/3319:matches_key=false` |
| A1 disable run | the view's scan is not bounded | **red**: `refused:restore:Read(WriteFailed("cycle …` (`disable-through-filter.log`) |
| **A2** `a2_pin_past_the_head_is_answered_by_an_older_version` | pin at 5; only cycles 1 and 2 exist | `restored_last=2` and no refusal. Version 2 answers a request for version 5 |
| **A3** `a3_discarded_source_rows_resolve_older_data_silently` | the image rows of lane `b`, cycle 2 are deleted (what a retention policy or compaction that discards history would do) | `restored_last=2:values=4/636,5/319:matches_key=false`. The replay still reports version 2, because its marker survived, while lane `b` silently holds version 1's values |

### 2.2 Classification

- **G1 is an integration gap, not missing semantics.** Lance retains the cycles, and dt64-lance already reads them per cycle (`SealedImages::sealed_image`). `restore` is generic over the sink. A forty-line read-only view composed historical resolution with no change to any owner crate. What is missing is a public bounded entry point.
- **G2 is a small contract extension.** A bounded restore must refuse a pin that names an unsealed cycle (A2). Today only the caller can notice that `restored.last != pin`.
- **A3 separates source identity from physical availability.** The identity `(cycle 2, binding digest)` survived, but the bytes it names did not, and `restore` filled the hole from an older cycle without saying so. `restore` validates markers (`ReplayError::MissingMarker`) but not the completeness of a cycle's image rows. This is a **retention policy gap plus missing integrity semantics**. The integrity half can probably be closed with state that already exists: the WAL's `batch_hash` covers the canonical landings of the cycle, so recomputing it over the read-back landings would detect the hole. That is INFERRED; it is not run, because `content_hash` is private.
- **Retention is by omission.** No production path deletes or compacts the cycle store. Deletes exist only in `#[cfg(test)]` code and in the EXO-511 probe module (`cycle_sink/exo511_probe.rs`, spec `.claude/plans/exo511-compaction-middle-ground-v1.md`). Nothing declares how far back a historical execution may resolve.

### 2.3 Invariant

> A historical execution identity `(source cycle c, binding digest d)` resolves exactly the sealed image of cycle c — the fold of cycles ≤ c, each complete — or refuses explicitly. It never resolves data from a cycle > c, and never silently substitutes an older cycle's rows for missing rows of c.

Falsifiers:

- A1 must stay green through the public API.
- A2 must turn into a refusal.
- A3 must turn into a refusal.

A2 and A3 are written today as gap witnesses: they pin the present behaviour and go red the day the gap closes. That red is the D3 acceptance signal.

## 3. B — Durable execution identity (G3, G4, stale worker)

### 3.1 Trace

The path an invocation takes, IN SOURCE:

1. **Invocation:** the caller holds `(source, relation_map, changes, binding)`.
2. **Intake:** `MapLog::advance_lanes` calls `MapTable::claim()` for route version v, then `submit` freezes casts under `CycleId(v)` (`dt64-lance/src/lib.rs:615-638`).
3. **Commit:** the writer forms `CycleFrame::new(cycle, self.head)` and freezes it with the casts into a `DetachedCycleBatch`, which gets a `batch_hash`. Then `commit_cycle_inner` runs.
4. **Generation fence:** `base_version == cached head` (`cycle_sink.rs:860-866`).
5. **Ack:** the commit outcome goes back to the `MapLog` ticket. `settle_next` then calls `advance_at(v, …)`.
6. **Redelivery:** a new call claims v+1.
7. **Resume:** `MapLog::resume(restored, writer, owner)` continues from `restored.next_position` (`lib.rs:356`).

### 3.2 What the existing identity distinguishes

OBSERVED across two processes (B1) and with two concurrent processes (B3):

| case | outcome | identity that decides | witness |
|---|---|---|---|
| first admission | `Committed(v1,c1)` | `(cycle, hash)` absent | B1 process 1 |
| previously committed, same batch, after a restart | `Reconciled(head1,c1)`, head unchanged | `(cycle, hash)` present | B1 process 2 |
| conflicting: same cycle, different content | `HashConflict(c1)` | cycle present, hash differs | B1 |
| stale base, same process | `Fenced(head1)` | `base_version ≠` cached head | B1 |
| unknown outcome | `Ambiguous`: resubmit the same frozen batch | — | IN SOURCE (`persist_sink.rs:289-320`), not provoked here |
| in flight | not represented in the store. It exists only as the `MapLog` pending queue, in memory | — | IN SOURCE |
| **stale worker, another process** | **appended**: `a=Committed(v3,c2)` after `b=Committed(v2,c2)`. Both frames carry base 1: `cycle2=85af74fa9f52f846@base1,bc0f9838461e6046@base1`. A later redelivery of B's batch reconciles against the first match: `Reconciled(head3,c2)` | none: the fence compares against the head cached at open, the fast path makes no read, and the owner guard is per process | **B3** `b3_stale_worker_in_another_process_is_not_fenced` |

B3 breaks the WAL's own uniqueness premise: two cycle-2 frames with different hashes, both durable. The WAL documents this precondition ("one logical writer per store") and enforces it only inside one process. Its module doc names the reason: Lance 9+ has no atomic expected-version fence for Append. So this is not a violation of the WAL's contract. It is a deployment precondition that nothing checks across processes.

### 3.3 Why G4 occurs although the WAL already deduplicates

The WAL deduplicates on `(cycle, hash)`. A redelivered invocation never arrives with the same `(cycle, hash)`:

- `submit` assigns a fresh route version, hence a new cycle;
- the writer stamps the current head, hence a new base and a new hash.

The dedup works; the invocation never reaches it. The gap is the binding between **invocation identity** and **WAL identity**, which no component owns today. G3 (no persisted execution identity) and G4 (no intake dedup) are **one integration gap**, not two subsystems.

Two existing facts make a binding possible without a second registry:

1. **The source revision is durable in the markers.** A re-drive with an already-applied source revision is detectable from state that is already persisted. D2-R8 D2 shows that it is not checked: `advance` accepts `source = 1` twice.
2. **`claim` / `advance_at` already separate claiming a version from applying it.** If the invocation carried its claimed version, a redelivery would resubmit the same cycle. That works only if the frozen batch, or its exact frame, is reproducible. The frame embeds `base_version`, and the hash covers it (`persist_sink.rs:392-400`: "never re-freeze from a re-derived frame"). So a redelivery after a crash cannot rebuild the batch on a new head and expect `Reconciled`. Option 1 avoids this, because it keys on intake content, not on the frame.

### 3.4 Relation to R1 ack idempotency

The R1 provider contract says: "repeating an acknowledgement with the same token MUST NOT enqueue another completion" (`docs/r0-r1-provider-delta.md` §2.3).

- The native analogue holds at the WAL: B1 shows the same `(cycle, hash)` is `Reconciled`, with no new version.
- It fails one layer up: the redelivered invocation does not carry the token. The WAL plays the role of R1's ack-token dedup, and an intake fence on the source revision would make the invocation carry it.

Kimi's PR #8 review reached the same conclusion ("G4 is exactly the gap the R1 contract closes"). This analysis locates that gap in the dt64 intake, not in the WAL.

### 3.5 Invariant

> Redelivery of an invocation whose intake `(source revision, changes, binding digest)` is already committed creates no new route version, no new cycle and no new committed intake version; it returns the committed identity. The same source revision with different changes is refused. A writer whose base is no longer the store's head is refused, whichever process it runs in.

Falsifiers:

- D2-R8 D2 (re-drive) must stop landing a version 2.
- B3 must refuse A.
- B1 must stay green.

## 4. C — Effect boundary (K3, F30, G6)

### 4.1 Classes and what binds them today

| class | example | binding to durable identity today | needed |
|---|---|---|---|
| pure | the composed plan, polyfill words | none needed: re-derived from `(cycle, digest)`. D2-R8: zero intermediates persisted | nothing |
| native transactional mutation | lane rows written in the same cycle as the intake | **atomic with the WAL commit**: one cycle is one Lance append. OBSERVED: one version per cycle in B1 (v1, v2) | nothing new, but the mutation must be in the **same** batch as the intake. A mutation written in a later cycle is a separate commit and needs execution identity (§3) to be tied back |
| idempotent external | a PUT keyed by a stable key | no native record. Safe to repeat **if** the key is derived from the execution identity (e.g. `(cycle, batch_hash)`), which after §3 is stable across redelivery | §3 only |
| non-idempotent external | send a mail, charge a card (K3's outbox) | **none**. K3 (D2-R8, real SIGKILL) repeated the effect after the re-drive. OGAR classifies it (`ExternalHost`), `commit_via` admits it, and nothing records completion | missing semantics: see below |
| external observation | a fetched rate, a received message | not re-derivable, so it **is** new intake and follows the intake path and its identity (§3) | §3 only |

### 4.2 The non-idempotent case, stated without importing a pattern

Five moments matter:

1. **Intent:** the decision to perform the effect. It is re-derivable, because it is the output of a pure composition over a pinned source.
2. **Execution:** the call itself.
3. **Completion recording:** a durable fact that it happened.
4. **Reconciliation:** after a crash between 2 and 3, asking the external system.
5. **Unknown outcome:** when 4 is not possible.

The existing store can record (3) as **new intake**, an external observation, in a cycle bound to the execution identity. That is the only new persistent fact this case requires, and it fits the ruling "persist only new intake, external observations and irreversible effects".

What cannot be composed from existing parts is the **crash window between 2 and 3**. Without a reconcile query (4), the honest state after a crash is *unknown outcome*. It must be surfaced as such, not retried blindly. The WAL already has the vocabulary for this (`Ambiguous`). The effect path has none.

So no outbox, inbox or saga is proposed. The smallest needs are:

- (a) a completion observation recorded through intake;
- (b) an explicit *unknown outcome* state for `ExternalHost` effects whose completion is absent after recovery;
- (c) per-effect metadata saying whether a reconcile query exists. OGAR `EffectClass` is the natural home: it already classifies, and it is the one registry.

### 4.3 Microsoft K3: recovered evidence and limits (D2-R10)

The original artifacts are preserved in `receipts/k3-microsoft/`; `10-session-recovery.md` is the independent receipt review. Nothing was rerun for this update.

| case | supported by recovered raw artifacts | not independently established |
|---|---|---|
| `k3c-control` | completed; one effect | — |
| `k3b-raw` | the same instance/execution/activity ran on two workers after the postmaster fault; two external rows landed; the orchestration then completed | every other crash boundary; a blanket exactly-once claim is falsified for this unguarded schedule |
| `k3i-idem` | completed; one external row | the claimed second attempt and `ON CONFLICT (run_tag) DO NOTHING` no-op: executed SQL and the second-attempt worker log are absent |
| `k3a-nocontract` | failed; one external row | the claimed uniqueness-violation/`app_error` path: DDL and the replayed database error are absent |

For `k3b`, the tested window is **after the separate-cluster effect was observable and before the interrupted activity returned**. The receipt's two activity-execution lines and matching row timestamps support takeover re-drive and external-effect duplication. The strictly narrower interval after activity SQL return but before provider completion recording remains **UNVERIFIED/BLOCKED**.

Guarantees remain distinct:

- **External effect identity:** a caller/external-system key can make a repeated effect harmless. The recovered `k3i` outcome is consistent with that arrangement but does not independently prove its SQL mechanism.
- **Durable execution completion:** `k3b` recorded completion only after re-drive; the first attempt had no completion that could prevent the second execution.
- **Acknowledgement-token idempotency:** R1's no-second-completion-on-repeated-ack contract is neither external effect identity nor proof that an effect executed once.
- **Native transactional effects:** same-cycle native mutations are atomic with intake, unlike the K3 separate-cluster effect.
- **Unknown external outcomes:** absence of completion after a crash does not prove absence of the effect. Reconciliation must query the external owner by effect identity, or the outcome must remain explicit unknown rather than being silently retried as certainly-not-done.

B-05 remains a different schedule: its insert activity had completed before the later crash. The recovered K3 evidence fills the earlier post-effect/pre-return comparison gap, no more. Both witnessed stacks duplicated an unguarded nontransactional external effect in their respective tested K3 schedules; this is not a claim that all failure boundaries are equivalent.

## 5. D — G1–G8 obligation matrix

Classes:

- **COMP**: composition of existing parts.
- **INT**: integration (the parts exist, a binding is missing).
- **SEM**: missing semantics.
- **POL**: policy.
- **UNRES**: unresolved.

### G1. No past-version lane read

| field | content |
|---|---|
| Observed failure | D2-R8: a key pinned to v1 cannot be served after v2 lands |
| Owning component | lance-graph-dt64-lance, `restore` |
| Invariant | §2.3 |
| Existing capability | `SealedImages::sealed_image(cycle)`; generic `restore` (`lib.rs:694, :770`) |
| Refs | lance-graph `075602c`; probe `restart.rs:1171` (`Through`), `:1286` (A1) |
| Falsifier | A1. The disable run turns it red |
| Class | **INT**. Composed in the probe with zero owner change |
| Smallest change | A public bounded restore: `restore_through(sink, owner, clock, through)` |
| Contract affected | Additive function in dt64-lance; `restore` unchanged |
| Regression surface | dt64-lance restore tests; the D2-R8 probe K2 and M1 suites |

### G2. No pinned-source refusal

| field | content |
|---|---|
| Observed failure | A2: a pin at 5 is answered by version 2. D2-R8 M1: v1 is answered from v2 unless the caller checks |
| Owning component | dt64-lance (bounded restore) |
| Invariant | §2.3, second clause |
| Existing capability | `restored.last` lets a caller check |
| Refs | `restart.rs:1306` |
| Falsifier | A2 (gap witness) |
| Class | **SEM**, small |
| Smallest change | The bounded restore refuses a pin that is not a sealed cycle |
| Contract affected | A new `ReplayError` variant (e.g. `NotSealed{pin, last}`) |
| Regression surface | `ReplayError` exhaustive matches |

### G1b. Physical availability vs identity (new, from A3)

| field | content |
|---|---|
| Observed failure | A3: discarded rows resolve older data silently |
| Owning component | dt64-lance `restore`; the WAL owns the hash |
| Invariant | §2.3, second clause |
| Existing capability | The per-cycle `batch_hash` over the canonical landings (`persist_sink.rs:392-410`) |
| Refs | `restart.rs:1343` |
| Falsifier | A3 (gap witness) |
| Class | **SEM**, likely closable with existing state (INFERRED) |
| Smallest change | Restore recomputes each cycle's hash over its read-back landings and refuses a mismatch. Needs `content_hash` exposed, or a `verify` on the sink |
| Contract affected | A new `ReplayError` (e.g. `IncompleteCycle`). One `pub` or trait method in lance-graph-planner `persist_sink` |
| Regression surface | Restore cost: one hash pass per restored cycle. Measure in µs (cold, out of fold) |

### G-RET. Retention

| field | content |
|---|---|
| Observed failure | None in production today. A3 shows the consequence |
| Owning component | Store operator / EXO-511 maintenance |
| Invariant | A historical identity older than the declared horizon is refused, never approximated |
| Existing capability | None declared; history is retained by omission |
| Refs | `cycle_sink/exo511_probe.rs`; `exo511-compaction-middle-ground-v1.md` |
| Falsifier | A3 with a declared horizon: below it, refuse; above it, exact |
| Class | **POL** |
| Smallest change | A declared oldest-restorable cycle that the bounded restore consults |
| Contract affected | Maintenance spec EXO-511 |
| Regression surface | Compaction must not discard below the horizon |

### G3 + G4. No execution identity, no intake dedup (one gap)

| field | content |
|---|---|
| Observed failure | D2-R8 D2: a re-driven intake lands as version 2 |
| Owning component | lance-graph-dt64 `MapTable` / dt64-lance `MapLog` (intake) |
| Invariant | §3.5, first two clauses |
| Existing capability | WAL `(cycle, hash)` dedup (B1); source revision durable in markers; `claim` / `advance_at` |
| Refs | `dt64-lance/src/lib.rs:615-638`; `dr.rs:1041-1066`; `restart.rs:1452` (B1) |
| Falsifier | D2-R8 D2 must stop producing v2 |
| Class | **INT** |
| Smallest change | Monotonic source-revision fence at `advance`. A source revision already applied with identical changes returns the committed version; with different changes, it is refused (`SourceReplayed`, `SourceConflict`) |
| Contract affected | `AdvanceRefusal` grows variants. Callers that reuse a source revision for different data are now refused (behaviour change) |
| Regression surface | dt64 `dr.rs` tests; every `MapLog` caller; D2-R8 D1 |

### G-STALE. Stale writer in another process (new, from B3)

| field | content |
|---|---|
| Observed failure | B3: two durable cycle-2 frames, both on base 1 |
| Owning component | lance-graph `LanceCycleWriter`; deployment |
| Invariant | §3.5, third clause |
| Existing capability | In-process `WriterClaim`; base fence against the cached head |
| Refs | `cycle_sink.rs:274-289, :855-872`; module doc `:44-56`; `restart.rs:1519` |
| Falsifier | B3 (gap witness) |
| Class | **UNRES**. Depends on whether Lance offers an atomic conditional append (the module doc says Lance 9+ does not) or whether an external lease is acceptable. Re-reading the head before append narrows the window but does not close it |
| Smallest change | Until then, state and check the deployment precondition: one writer process per store, enforced by whatever runs the process |
| Contract affected | Writer contract; deployment |
| Regression surface | Fast-path latency, if a read is added |

### G5. No historical admission evidence

| field | content |
|---|---|
| Observed failure | D2-R8: after a restart, nothing shows that the step was admitted at time T |
| Owning component | OGAR `commit_via` / the gate |
| Invariant | If required: an admitted execution's admission decision is readable for its identity |
| Existing capability | The `ExecPermit` check at run time; refusals are observed (F33) |
| Refs | OGAR `ogar-action-handler/src/dt64.rs:252-283` |
| Falsifier | Not written; depends on the ruling |
| Class | **POL / UNRES**. Is an admission decision an *external observation* (the actor's grant at T) that must be recorded, or is it re-derivable from a versioned grant table? A decision for Jan |
| Smallest change | If recorded: one field in the same cycle as the intake, not a separate store |
| Contract affected | Intake payload |
| Regression surface | — |

### G6. No effect completion

| field | content |
|---|---|
| Observed failure | D2-R8 K3: real SIGKILL, the effect repeats (F30) |
| Owning component | OGAR `EffectClass` (classification); the intake path (recording) |
| Invariant | A non-idempotent external effect is performed at most once per execution identity, or its outcome is reported unknown. It is never silently repeated |
| Existing capability | `EffectClass::ExternalHost`; `commit_via`; intake as the recording path; the WAL `Ambiguous` vocabulary |
| Refs | OGAR `effect_class.rs:74`; §4 |
| Falsifier | K3 must stop repeating, or must report unknown |
| Class | **SEM** |
| Smallest change | §4.2 (a)–(c). Depends on G3+G4 (the identity to key on) |
| Contract affected | OGAR effect metadata; the intake schema for completion observations |
| Regression surface | Every `ExternalHost` action |

### G7. Storage-process and machine crash

| field | content |
|---|---|
| Observed failure | Not run |
| Owning component | Lance / object store / filesystem |
| Invariant | A `Committed` outcome survives power loss |
| Existing capability | Lance's commit protocol, not verified here |
| Refs | D2-R8 §6 |
| Falsifier | A VM-level kill or fsync fault injection |
| Class | **UNRES** (blocked in this sandbox) |
| Smallest change | None; a test environment is needed |
| Contract affected | — |
| Regression surface | — |

### G8. Codegraph effect evidence

| field | content |
|---|---|
| Observed failure | No `.effects.tsv` for these crates |
| Owning component | lance-graph-codegraph |
| Invariant | An effect class is claimed only with evidence; `NoneWitnessed` is not effect-free |
| Existing capability | The assert and deref-write witness |
| Refs | `codegraph/src/effects.rs` |
| Falsifier | Run the harvest over the composed crates and diff against the OGAR classes |
| Class | **UNRES** (research stage) |
| Smallest change | None for D3 |
| Contract affected | — |
| Regression surface | — |

### 5.1 F21–F37 mapping

| F | gap | status after D2-R9 |
|---|---|---|
| F21, F24 (redelivery runs again) | G3 + G4 | Located: the WAL dedups (B1); the intake never presents the same identity (§3.3) |
| F25 (ack is not acceptance) | G3 + G4 | Native analogue: `Committed` / `Reconciled` *is* durable acceptance at the WAL; what is missing is upstream of it |
| F29 (no save before the first boundary) | — | Unchanged (D2-R8 K1). See the note on Kimi's P2 below |
| F30 (effect duplication) | G6 | Real kill in D2-R8 K3; recovered Microsoft `k3b` independently supports the same duplication guarantee gap in its tested post-effect/pre-return schedule (D2-R10) |
| F31 (handle resolves to another plan) | G1, G2, G1b | Composed historical read (A1); silent answers remain (A2, A3) |
| F32, F33 | — | Hold (D2-R8) |
| F36 (resume without wait correlation) | — | Not on this path |
| F22, F23, F26, F27, F28, F34, F35, F37 | — | As in `07` |

**Open note (Kimi, PR #8 review, P2).** D2-R8 K1's "not yet sealed" holds by timing: the hold phase runs on a multi-thread runtime where the writer task can still be polled. Not addressed here. It belongs to a D2-R8 follow-up, not to the D3 proposal.

## 6. E — Minimal durable composition

| partition | holds | today | proposed |
|---|---|---|---|
| 1. Immutable / version-addressable | Sealed cycle images, route markers, the DT64 method (digest) | present | bounded restore (G1, G2); integrity check (G1b) |
| 2. Re-derivable | Plan, answer, intermediates, intent of an effect | present, zero persisted (D2-R8) | nothing. Do not materialize to imitate activity results |
| 3. Newly observed / recorded | Intake (source revision + changes), external observations, completion observations | intake present | source-revision fence (G3 + G4); completion observations through intake (G6) |
| 4. Admission / authorization | The `commit_via` decision | runtime only | ruling needed (G5) |
| 5. Effect completion / reconciliation | Per class (§4.1) | none for externals | unknown-outcome state + reconcile metadata on `EffectClass` (G6) |
| 6. Retention / recovery | How far back identities resolve; writer exclusivity | by omission; per process | declared horizon (G-RET); cross-process writer precondition (G-STALE) |

Nothing in this table adds a second version ledger, a population store, a method registry, an outbox, or a dedup table. Every proposed fact lives in the cycle store or in OGAR's existing classification.

## 7. F — D3 proposal: prepared, NOT executed

The proposal has three independent tracks. Order holds within a track. Across tracks, only G6 waits on track B.

### Track A — Historical resolution

| # | change | owner | extends | gap | acceptance gate | compatibility |
|---|---|---|---|---|---|---|
| A-1 | `restore_through(sink, owner, clock, through)` | lance-graph-dt64-lance | `restore`, `SealedImages` | G1 | A1 green via the public function, with the probe's `Through` view deleted | additive |
| A-2 | Refuse an unsealed pin | dt64-lance | `ReplayError` | G2 | A2 refuses | new error variant |
| A-3 | Per-cycle integrity check against `batch_hash` | dt64-lance + lance-graph-planner `persist_sink` | `content_hash` (private today) | G1b | A3 refuses with `IncompleteCycle`; A1 and D2-R8 K2 stay green | one exposed function; restore cost reported in µs |
| A-4 | Declared retention horizon | EXO-511 maintenance | compaction spec | G-RET | below the horizon refuses; above it, exact | policy; decided by Jan |

Composition alone is not enough here. The probe's `Through` view proves the capability, but it lives outside the owner and carries no refusal semantics. Every caller would re-implement it, and A2 and A3 cannot be closed outside `restore`.

### Track B — Execution identity

| # | change | owner | extends | gap | acceptance gate | compatibility |
|---|---|---|---|---|---|---|
| B-1 | Monotonic source-revision fence at `advance`: reconcile identical, refuse different | lance-graph-dt64 `MapTable` | `AdvanceRefusal`, `FrameRevisions` | G3 + G4 | D2-R8 D2 lands no v2 and returns v1's identity; a changed payload at the same source is refused; B1 and D1 stay green | behaviour change for callers that reuse a source revision |
| B-2 | Cross-process writer exclusivity | lance-graph `LanceCycleWriter` / deployment | `WriterClaim` | G-STALE | B3 refuses A; one cycle-2 frame | **unresolved**: needs an atomic append fence (Lance) or an accepted lease mechanism. Until then, a documented and checked deployment precondition |

Composition alone is not enough here. The WAL's identity is correct and B1 shows it works. The redelivered invocation never reaches it, and only the intake owner can make it do so.

### Track C — Effect semantics (after B-1)

| # | change | owner | extends | gap | acceptance gate | compatibility |
|---|---|---|---|---|---|---|
| C-1 | Completion observation recorded through intake, keyed to the execution identity | dt64 intake + OGAR | intake schema | G6 | K3 re-drive after a kill before completion reports *unknown outcome*; after completion, it does not repeat | additive |
| C-2 | Unknown-outcome state and reconcile-capability metadata for `ExternalHost` | OGAR `EffectClass` | effect_class.rs | G6 | an effect with no reconcile query is never retried blindly | additive classification |
| C-3 | Admission evidence (only if ruled necessary) | OGAR `commit_via` | intake payload | G5 | after a restart, the admission at T is readable for the identity | ruling first |

Composition alone is not enough here. No component records an external effect's completion. That fact is not re-derivable, which is why it is the one new persistent fact the effect track adds.

### Not proposed

- G7 needs a test environment, not code.
- G8 is research.
- The D2-R8 K1 hardening is a probe follow-up.

**Stop: D3 approval boundary.** Nothing in §7 is implemented.

## Reproduce

```bash
cd probes/d2r-restart
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test -- --nocapture --test-threads=1
```

The siblings `lance-graph`, `OGAR` and `ndarray` must be checked out beside `durable-rs` at the pins in §0. `a1_`, `a2_`, `a3_`, `b1_` and `b3_` are the D2-R9 tests. The disable run replaces the `Through` view's scan filter with `|_l| true`; A1 must go red.
