# D2R-5 — Method Polyfill → Durable Functions crosswalk

**Scope:** documentation and audit only. No engine, registry, SQL engine or policy engine is proposed. D3 is not approved.
**Source of facts:** `00-evidence-ledger.md` (ids A, B, C, D, E). DTFx quotes are from `DTFx` docs read in this session, pin `23756797` (`DTFx:docs/concepts/<file>:<line>`). DX lines are the ledger's Duroxide signature lines (E1-E4), not re-read here.
**Operator goal:** expose the existing registered Method Polyfills as Durable Functions wherever the observable durability contract can be demonstrated.
**Grades:** SATISFIED / PARTIAL / MISSING / UNVERIFIED. No grade is raised above the ledger. Where a native counterpart exists only in code that was read, "SATISFIED" means the code path exists, not that the contract was demonstrated.

## 1. Crosswalk

Native counterparts are abbreviated: GF = graph-flow (B2-B9), AD = `ActionDef` + `commit_via` (A1-A16), DT = DT64 `MethodBinding` + digest (C2-C8), MB = mailbox `act` + R2IL `Receipt` (C8-C11), PG = pg-row (D1-D7).

| concept | DTFx statement | Duroxide fork API | native counterpart | status | ledger ids |
|---|---|---|---|---|---|
| orchestration (deterministic, replayed) | "must produce the same sequence of operations every time it runs with the same history" (`deterministic-constraints.md:3`); "DTFx persists every decision as an event in the history" (`replay-and-durability.md:17`) | orchestration context: `schedule_*`, `new_guid`, `utc_now`, `is_replaying` (`DX:src/lib.rs:2578-4140`) | GF stores a session snapshot, not a history (B2, B3). DT is a resident fold with a stable digest, but holds no history (C5, C9). No native replayed orchestrator was read. | MISSING | E1, E5, B2, B3, C5, C9 |
| activity (at-least-once, idempotent) | "Run once per scheduled invocation (with at-least-once guarantees)" (`core-concepts.md:165`); "Activities may be retried, so design them to be idempotent" (`activities.md:176`) | `schedule_activity*`; `ActivityContext` with `activity_id`, `execution_id` (`DX:src/lib.rs:2160-2237`) | AD: `commit_via` has no read of `idempotency_key` (A4); a redelivered frame is executed again (A13); REST executor sends no idempotency header (A10). | PARTIAL | E1, E3, E5, A4, A10, A13 |
| durable timer | "Are **durable** — survive process restarts" (`core-concepts.md:132`; `orchestrations.md:64`) | `schedule_timer` (`DX:src/lib.rs:2990`) | GF task timeout is an in-process `tokio::time::timeout`, not a persistent timer (B4). Loco readiness scheduling is listed "not built" (B7). | MISSING | E1, E5, B4, B7 |
| external event / wait | `RaiseEventAsync(instance, "ApprovalReceived", data)` (`core-concepts.md:117`); `OnEvent` (`orchestrations.md:82`) | `schedule_wait*` (`DX:src/lib.rs:3015-3061`) | GF `WaitForInput` keeps the task (B6). z8run resume has no wait name or sequence, so a duplicate resume lands on whatever wait is current (B9). | PARTIAL | E1, E5, B6, B9 |
| sub-orchestration | `CreateSubOrchestrationInstance` (`orchestrations.md:125`); "Sub-orchestrations for logical groupings (separate history)" (`replay-and-durability.md:241`) | `schedule_sub_orchestration*`, `schedule_orchestration*` (`DX:src/lib.rs:3319-3386`) | GF `FanOutTask` runs children in a `JoinSet` over one shared Context; children are not recorded or retried individually (B5). | PARTIAL | E1, E5, B5 |
| ContinueAsNew | `context.ContinueAsNew(newInput)` (`orchestrations.md:140`); checkpoint when `ContinueAsNew` is called (`replay-and-durability.md:100`) | `continue_as_new(_versioned)` (`DX:src/lib.rs:3765`) | None read. GF snapshot has no history to reset (B2). | MISSING | E1, E5, B2 |
| retry policy | `RetryOptions` on `ScheduleTask` (`activities.md:106`; `orchestrations.md:52`) | typed activity scheduling; admission `Defer` does not retry an executed activity (E4) | None read. Daemon "expects the engine to time out and retry" (A13). Wire `timeout` is parsed and unused (A14). | MISSING | E4, E5, A13, A14 |
| versioning | DTFx concept docs only link to `features/versioning.md` (`replay-and-durability.md:249`; `deterministic-constraints.md:288`); that page was not read. | `register_versioned`, `VersionPolicy::Latest` (E4) | DT: behaviour immutable per classid, override is a derived classid plus a re-route, only routing is versioned (C3). Digest detects a different binding (C5). | UNVERIFIED | E4, E6, C3, C5 |
| instance lifecycle (start / query / terminate) | `CreateOrchestrationInstanceAsync(... instanceId: "order-123" ...)` (`core-concepts.md:108`); `GetOrchestrationStateAsync` (`core-concepts.md:114`); `TerminateInstanceAsync` (`core-concepts.md:123`) | `Provider`: instance and history management (`DX:src/providers/mod.rs:1280-2454`) | GF `FlowRunner::run` loads, runs one step, saves (B2). AD states `Pending/Committed/Failed/Cancelled` are per invocation, not per instance (A1). z8run deletes the session on `Completed` (B8). | PARTIAL | E2, E5, B2, B8, A1 |
| event history | "Complete event history" is saved at checkpoint (`replay-and-durability.md:104`); `GetOrchestrationHistoryAsync` (`replay-and-durability.md:203`) | `Provider::read`, `append_with_execution` (E2) | MB R2IL `Receipt` is "not a trace of rows and not a proof" (C11). Mailbox keeps "No revision counter, log or copy" (C9). z8run `executions.node_logs` is a record; read-back unverified (B12). | MISSING | E2, E5, C9, C11, B12 |
| determinism constraints | No `DateTime.UtcNow` (`replay-and-durability.md:154`), no random (`deterministic-constraints.md:34`), no network calls (`deterministic-constraints.md:89`); use `CurrentUtcDateTime`. | `utc_now`, `new_guid`, `is_replaying` (E1) | DT: a registered method is a resident fold whose binding is deterministic by digest (C5). Whether a fold run is deterministic was not tested here. | PARTIAL | E1, E5, C5 |

## 2. Which polyfills can be exposed now

### 2.1 DT64 registered methods (C2-C8)

**INFERRED, from C2-C9.**

1. A binding is a pure description: `reads`, ordered `effects`, `population`, `truth`, `demand` (C2). Its digest is FNV-1a 128 over those fields and is stable across processes (C5).
2. `act` runs admission, WHEN, operand binding over `reads` only, then DO as R2IL folds (C8). The ledger records no network call in that path; whether any clock or random read occurs was NOT checked (UNVERIFIED). If none does, that matches the DTFx rule that orchestration code must not touch time, random or network (`deterministic-constraints.md:3`, `:89`).
3. A DT method therefore sits closer to an orchestration-side deterministic computation than to an activity. It is a fold over resident columns, repeatable for the same inputs.
4. The match is not complete. An orchestration is replayed from a recorded history (`replay-and-durability.md:17`). DT keeps no history (C9). A DT run cannot be "replayed from history"; it can only be re-run, and a stale intent is refused (C9).
5. DT does write. DO folds write back as owned `Intent`s through `MailboxSoA::write_row` (C8). With writes, the method is not a pure computation, so the activity reading also applies to the write step.
6. A `MethodRef` cannot be persisted as an authority across restart (C6). Only the digest can be stored, as a version claim (C6).

**Gap, marked.** `write_row` carries no write revision, and the mailbox "has no revision that every write moves" (C9). An activity wrapper over a DT write would have no landed-version witness. It could not show that a re-delivered activity landed once. Status: MISSING for the write path; PARTIAL for the read-only fold.

**Permit gap.** `ExecPermit` is "a lab permission, not a production authorization: who issues it is not decided" (C10). Any exposure needs a permit issuer, which is not decided here.

### 2.2 ActionDef with an external effect (A1-A16)

An `ActionDef` with an external effect maps to an activity only through the Duroxide-to-Gate shape described in D2R-3. This document refers to it and does not redesign it.

Facts that bound the mapping, from the ledger only:

- A terminal invocation returns before def-match, RBAC, guard and MUL (A2). A dispatched `Committed` invocation reaches `handle` again (A6).
- `take_result().is_some()` proves the executor ran, not that the gate adjudicated this dispatch (A9).
- Open Linear items EXO-506, EXO-494 and EXO-291 have no ruling (A17).

Status: PARTIAL. The at-least-once half of the activity contract is visible (A13); the idempotent half is not (A4, A10).

### 2.3 pg-row (D1-D7)

pg-row is a read-side polyfill. It has no write path, no transaction and no commit (D7). Reads build Quack programs and run mask-risc folds (D2). A `CellSink` may see partial output before a refusal, and does not roll back (D4).

It can serve as an activity input or read. It can never be a durable effect. Status: PARTIAL, and only as a read. The parity counts were not re-run (D8).

### 2.4 Summary

| polyfill | closest Durable role | status | blocking gap |
|---|---|---|---|
| DT64 read-only fold (C5, C8) | deterministic orchestration-side compute | PARTIAL | no history to replay (C9) |
| DT64 write via `write_row` (C8) | activity | MISSING | no landed-version witness (C9); permit issuer undecided (C10) |
| `ActionDef` external effect (A1-A16) | activity, via D2R-3 | PARTIAL | no idempotency read (A4); no dedup point (A17) |
| pg-row (D1-D7) | activity input or read | PARTIAL | no write path (D7) |

## 3. What cannot be claimed

- No `df.*` SQL surface claim. "Durable Functions in PostgreSQL" (techcommunity) was not read (E7).
- No Azure Durable Functions API claim. The Learn pages were not read (E7). Statements here come from DTFx docs only (ledger header).
- No R0 compatibility claim. R0 is duroxide 0.1.30 / duroxide-pg 0.1.34 under pg_durable 0.2.10. It is owned by Kimi, EXO-553, and is not the `DX` fork read here (ledger pins).
- No versioning claim. The DTFx versioning page was not read (E6).
- No claim about DTFx atomicity between message dequeue and history append. The concept docs state none (E6).
- No claim that any native counterpart replays. B2-B3 show snapshots and last-writer-wins, not histories.
- The ledger found `polyfill_family.rs` absent at `cf1f1a6` (C1). Nothing here relies on it.
- The Duroxide rows rest on signature lines (E1-E4). Behaviour was not executed.
