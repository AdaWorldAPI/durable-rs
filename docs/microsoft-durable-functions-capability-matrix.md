# Microsoft Durable Functions / Duroxide Capability Matrix vs Native DR Derivation Basis

Frame: Jan's immutability ruling — compare **observable durability guarantees**, not implementation mechanisms. The ruling's sharpened question:

> What must Microsoft record during execution that we already possess as an immutable, version-addressable derivation basis?

## 1. What Microsoft (DTF/Durable Task / Duroxide) must persist

Evidence base: duroxide 0.1.30 provider contract + conformance suites (OBSERVED in sandbox), pg_durable 0.2.10 E2E SQL catalog (OBSERVED), Azure DTF documentation semantics (background knowledge, UNVERIFIED here).

| Execution information | Microsoft mechanism | Must persist? |
|---|---|---|
| Orchestration/activity input (new intake) | History event `ExecutionStarted`, activity input payloads | **Yes — irreducible** |
| External observations | History events: `TaskScheduled`→`TaskCompleted` results, timers (`TimerCreated`/`Fired`), external events (`EventRaised`) | **Yes — irreducible** |
| Effect completion | Activity completion events; ack-idempotency contract (R1) | **Yes — irreducible** |
| Orchestration local state / position | **Re-executed** by replaying the deterministic orchestration code — Microsoft does NOT persist it | Re-derived in both models; not a differentiator (correction per Ada's review, see below) |
| Completed activity results | Served from execution history instead of re-executing the activity; large payloads may be passed by reference | The boundary Microsoft buys with history; in our model re-derived where the composition is resident and the basis is pinned |
| Authorization decisions at time T | Not part of DTF history; the provider trusts callers | Native stack records them implicitly via commit_via admission (RBAC∧StateGuard∧MUL) in the versioned route log — **we possess what Microsoft does not record** |
| Method identity across restart | Language-runtime object identity | Native equivalent: DT64 binding digest (FNV-1a 128), never `MethodRef` (Weak issuer refused ForeignStore after restart — OBSERVED per Claude's D2R ledger) |

Answer to the sharpened question, from the empirical side: **Microsoft must record intake, external observations/timers/events, and effect completion — three categories that are irreducible for anyone, including us.** Orchestration local state is *not* in that list: Microsoft re-executes the deterministic orchestration code on replay to reconstruct it, exactly as our model re-derives. The genuine difference is narrower and stronger (Ada review, EXO-552): Microsoft's **recorded activity inputs/outputs and serialized activity boundaries** exist because activities are the unit of distribution and recovery; our potential advantage is **eliminating unnecessary activity boundaries, serialization, and duplicated intermediate results** through resident composition over immutable methods and pinned version bases — not eliminating replay itself. The native stack additionally records admission/evidence (commit_via, versioned route log, #1993's per-advance Lance commit) that Microsoft's history does not capture — that is our surplus, not our gap.

**Caveat per the ruling:** logical immutability ≠ proven physical crash persistence. The conformance evidence (replay/dedup/crash modules PASS) proves the *reference* provider's crash semantics; the native stack's physical persistence is separately graded in the #1993 line and remains the native side's obligation.

## 2. Capability matrix (R0 reference vs native derivation basis)

| Durable capability (Azure DTF vocabulary) | R0 (pg_durable 0.2.10 + duroxide-pg 0.1.34) | Native DR basis | Grade |
|---|---|---|---|
| Orchestration function (workflow) | `df.run` / `df.start` DSL compositions | Function = composition over immutable methods via CodeGraph/Ruff | OBSERVED (R0), PROPOSED (native semantics) |
| Activity (unit of work, retry) | `df.sql`, `df.http` activities with retry policies | Method polyfills (immutable) behind commit_via | OBSERVED / OBSERVED |
| Deterministic replay | Orchestration code re-executed; completed activity results served from history (large payloads by reference) | Replay against original version basis (DR route log + #1993 LanceCycleWriter) — same replay principle, fewer forced activity boundaries | OBSERVED (R0 suite PASS) / INFERRED (native, needs next-gate evidence) |
| Fan-out / fan-in | `df.join`, `df.join3` | FanOutTask / MaskSet fan-out-in | OBSERVED (R0 e2e) / OBSERVED (census) |
| Sub-orchestrations | `df.seq`, nested compositions | Compositions as values | OBSERVED / INFERRED |
| Timers | `df.sleep`, `df.wait_for_schedule` | None native (explicitly out of scope per ruling's gap list) | OBSERVED / MISSING (documented) |
| External events | `df.signal`, `df.race`, `df.wait_for_signal` | New-intake category → persist independently verifiable evidence | OBSERVED / PROPOSED |
| Durable entities (stateful) | not in pg_durable 0.2.10 surface | DR MapTable via #1993 fire-and-forget cycle writer | N/A / OBSERVED (#1993 merged b34d195c) |
| Termination / cancellation | `df.cancel`, cancel-status consistency e2e | Sticky terminal state before checks (action.rs:337-340) | OBSERVED / OBSERVED |
| Effect dedup / at-least-once + ack idempotency | Conformance dedup/replay modules (207 PASS on PG 16.2) | commit_before_effect at F000 (fold-only); effect class via commit_via; landed witness = D3 gap | OBSERVED (R0) / PARTIAL (native — EXO-506, D3 deferred) |
| Crash recovery | replay from persisted history — kill -9 postmaster mid-activity → recovered `completed`, effect exactly once (B-05, receipts/r0/crash-baseline-b05.txt) | Replay from version basis; physical crash persistence NOT proven for native | OBSERVED (R0) / UNVERIFIED (native) |
| Exactly-once | not claimed by Microsoft (at-least-once + idempotent activities is the documented posture) | Same posture required; PR #3 language corrected accordingly | OBSERVED |

## 3. Conformance evidence for R0

- duroxide 0.1.30: 48/48 suites PASS (sqlite_provider_validations 219, replay_engine 192).
- duroxide-pg 0.1.34: 38 unit PASS; **207/207 provider conformance PASS** vs embedded PostgreSQL 16.2 (receipts/r0/).
- pg_durable 0.2.10: build + install + worker startup + `df.validate_installation()` on PostgreSQL 17.6 (source build); full SQL E2E catalog executed — results in receipts/r0/e2e-results.txt.

## 4. Deliberate non-goals (per ruling)

No second version ledger, no duplicate population store, no competing method registry, no native queue/lease store. **Also per the Thought-git principle (lance-graph-thought-git, cf1f1a6 L34-48): "There is no receipt. Replay is class-governed: the input is a sealed Lance version, the computation an admitted, immutable DT64 method."** The deliberately removed `VersionStore`/`CommitWitness`/`MetadataTable` must not be resurrected under a Durable Functions name. Where the matrix says "MISSING" (timers), the ruling classifies it as out-of-model unless a durable need is demonstrated — recording it here is capability inventory, not an implementation proposal. Where the matrix says "MISSING" (timers), the ruling classifies it as out-of-model unless a durable need is demonstrated — recording it here is capability inventory, not an implementation proposal.
