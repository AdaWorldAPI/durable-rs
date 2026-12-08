# D2R-1 — Corrected cross-repository census

## 1. Scope

This file is documentation and audit only. D3 is not approved, and nothing here proposes code.
Revision pins are those of the ledger (`00-evidence-ledger.md`), by key: `LG`, `RGL`, `Z8`, `OG`, `DX`, `DTFx`, `DR`.
Every fact below is a ledger row. Grades are carried from the ledger and never raised.
The delta between the R0 and R1 engines is out of scope here; it is owned by EXO-553.
`DX` is not the R0 source (ledger pin table).

Grades: OBSERVED, INFERRED, PROPOSED, UNVERIFIED. `map+spot` rows are listed as in the ledger.

## 2. Census tables

### 2.1 lance-graph (`LG`)

| surface | what it provides for durability | what it does not | grade | ledger ids |
|---|---|---|---|---|
| `contract::action` (`ActionState`, `commit`, `commit_via`) | Four states with sticky terminals. A gate that checks def-match, RBAC, guard and MUL for a non-terminal invocation. | A terminal state returns before every check. RBAC is skipped when `required_role` is `None`. `commit_via` does not read `idempotency_key` or `trace_id`. | OBSERVED | A1, A2, A3, A4 |
| `ActionInvocation` carrier | Class, predicate, instance, state, cycle, idempotency key, trace id, emission time. | Not found in `action.rs:184-209`: actor, authorization epoch, call parameters, landed version, provider. | OBSERVED | A5 |
| Open Linear decisions on the gate | Three open issues name the gaps (Committed before effect, invocation contract, call-parameter channel). | No ruling exists on any of the three. | OBSERVED (Linear) | A17 |
| `lance-graph-dt64` `BindStore`, `MethodBinding` | Per-class method registration. Behaviour is immutable per classid. A deterministic binding digest. | The digest detects a different binding; it does not authenticate one. A `MethodRef` carries a process-local issuer. | OBSERVED; restart consequence INFERRED | C2, C3, C5, C6, C7 |
| DT64 polyfill lens words | Field positions of a bound lens classid, bound by `declare_algebra`. | The store decides nothing about what a word does. | OBSERVED | C4 |
| `mailbox-lanes::act` (ON/WHEN/DO executor) | Admission, WHEN guard, bound operands, DO folds under an `ExecPermit`, write-back as owned intents. | No revision counter, no log, no copy of the read columns. A stale intent is refused. | OBSERVED | C8, C9 |
| `r2il` `binding.rs` (`ExecPermit`, `Prepared`, `Receipt`) | A plan id, a bounded receipt, named refusals. | `ExecPermit` is a lab permission; its issuer is undecided. A receipt is not a trace and not a proof. | OBSERVED | C10, C11 |
| `pg-row` reader and `CellSink` | One borrow per open. Quack-lowered predicates run by mask-risc. Virtual tuple bags. | No write path, no transaction, no commit. A sink may see rows before a refusal and has no rollback. | map+spot | D1, D2, D3, D4, D7 |
| `contract::pg_row` `write_cell` | Eight admitted types. Others are refused as `NotAdmitted`. | numeric, floating point, time zones, arrays and json are not admitted. | map+spot | D5 |
| `pg_gate` test | Fails when `PG_ROW_REQUIRE_PG` is set and the server is unreachable. | Without the variable it prints `SKIP` and returns. Parity counts were not re-run in this pass. | map+spot; counts UNVERIFIED | D6, D8 |
| `polyfill_family` | Not applicable. | Not found at `LG` head. It existed at the #2315 merge and was reverted. | OBSERVED | C1 |
| PR #2327 (admitted view terminal) | Open work next to this topic. | Not merged at the read. | OBSERVED (GitHub API) | B14 |

Two method surfaces coexist in `LG`: `ActionDef` (effectful, gated) and DT64 `MethodBinding` (resident folds, admitted by `BindStore`).
They are not joined in the closed read of A1-A16 and C2-C11. EXO-291 asks the question and is unanswered (C12, A17).

### 2.2 rs-graph-llm (`RGL`)

| surface | what it provides for durability | what it does not | grade | ledger ids |
|---|---|---|---|---|
| `graph-flow` `FlowRunner` | Load a session, run one step, save the session. | The state is a snapshot, not an event history. | OBSERVED | B2 |
| `PostgresSessionStorage::save` | An upsert of graph id, current task, status and a JSONB context. | No version or fencing token. In practice the last writer wins. | OBSERVED (SQL); last-writer-wins INFERRED | B3 |
| `graph-flow` task timeout | A per-task timeout, default 300 s. | It is in-process. It is not a persistent timer. | OBSERVED | B4 |
| `FanOutTask` | Concurrent children over one shared Context. | One child error fails the whole fan-out. Children are not individually retryable or recorded. | OBSERVED | B5 |
| `NextAction::WaitForInput`, `GoBack` | A wait keeps the current task. | `GoBack` is a no-op stay. | OBSERVED | B6 |
| `graph-flow-action` `dispatch`, `dispatch_via` | Routes to a handler after the cold floor. | A `Committed` invocation reaches `handle` on every further dispatch without re-checks. The def-match is also skipped for a terminal invocation. | OBSERVED (path); behaviour INFERRED | A6, A7 |
| `graph-flow-action-ogar` `GatedOgarHandler` | Runs the executor synchronously and keeps the result in a `RefCell`. | `take_result()` is `None` for a gate refusal and for a routing miss. `Some` proves the executor ran in this handler instance. | OBSERVED; reading INFERRED | A8, A9 |
| `graph-flow-action-ogar` `RestExecutor` | POSTs bound parameters. | Any HTTP response, including 4xx and 5xx, is `Ok`. No idempotency header, no request id. | OBSERVED | A10 |
| `graph-flow-action-ogar` `action-ws` daemon | A routed, id-valid frame is acknowledged. | It builds the ack before binding and before the gate, but sends it only after synchronous dispatch, together with the result; the ack can accompany a refusal and is not durable acceptance. Each frame builds a fresh `Pending` invocation with `idempotency_key = 0` and `trace_id = 0`. A redelivered frame is adjudicated again. The wire `timeout` is parsed and unused. | OBSERVED; duplicate effect INFERRED | A11, A12, A13, A14 |
| `graph-flow-lance` (handles) | Handles, not populations, in the Context. Handles fail closed on a newer source generation. | Suspension as bytes, loco readiness scheduling and model output as evidence are listed as not built. | OBSERVED | B7 |
| Workspace layout | `graph-flow-lance` is excluded from the workspace. | The stated reason does not hold: three members also path-depend on sibling checkouts. | OBSERVED | B1 |
| Rig | Not read in this pass; no absence claimed. | Not read in this pass; no absence claimed. | UNVERIFIED | B13 |
| `graph-flow-kanban` internals | Not read in this pass; no absence claimed. | Not read in this pass; no absence claimed. | UNVERIFIED | B13 |
| `storage_kanban.rs` | Not read in this pass; no absence claimed. | Not read in this pass; no absence claimed. | UNVERIFIED | B13 |
| `template-task` | Not read in this pass; no absence claimed. | Not read in this pass; no absence claimed. | UNVERIFIED | B13 |
| `episodic-arc-task` | Not read in this pass; no absence claimed. | Not read in this pass; no absence claimed. | UNVERIFIED | B13 |

### 2.3 z8run (`Z8`) and the z8run node in `RGL`

| surface | what it provides for durability | what it does not | grade | ledger ids |
|---|---|---|---|---|
| `graph-flow` z8run node (lives in `RGL:crates/graph-flow-lance/src/z8run.rs`) | Saves a session when the graph reaches `WaitingForInput`. | `Paused` steps are not saved. A completed session is deleted. A crash before the first pause loses progress. | OBSERVED; crash consequence INFERRED | B8 |
| Resume message | Resumes from a session handle plus `input`. | It carries no wait name or wait sequence, so a duplicate resume lands on whatever wait is current. | OBSERVED; duplicate consequence INFERRED | B9 |
| `LanceRegistry` (`z8run-lance`) | Process-local handles with a source-generation check. | Handle numbers restart at 1. A persisted handle is not a reference after a restart. Generation stability across restarts is not read. | OBSERVED; consequence INFERRED | B10, B11 |
| `z8run-storage` `executions` table | An execution record with status, times, error and node logs. | Whether it is read back to resume a flow is not read. | map+spot (schema OBSERVED); read-back UNVERIFIED | B12 |

### 2.4 OGAR (`OG`)

| surface | what it provides for durability | what it does not | grade | ledger ids |
|---|---|---|---|---|
| `session::run_capability` | A public function that binds parameters and calls the executor. | The body has no `commit_via`. Whether every caller gates it first was not read. | OBSERVED (body); callers UNVERIFIED | A15 |
| `CapabilityExecutor::execute` | A single execution seam. | The signature is synchronous and returns `Result<Vec<(String,String)>, String>`. | OBSERVED | A16 |

### 2.5 duroxide fork (`DX`) and DTFx docs (`DTFx`)

| surface | what it provides for durability | what it does not | grade | ledger ids |
|---|---|---|---|---|
| Orchestration context (`DX`) | Activities, timers, waits, sub-orchestrations, continue-as-new, replay flag. | Not compared with the R0 engine here (EXO-553). | OBSERVED (signature lines) | E1 |
| `Provider` trait (`DX`) | Fetch, ack, abandon, renew, append, read, enqueue and session-lock calls. | Provider backends were not read. | OBSERVED (signature lines) | E2 |
| `ActivityContext` (`DX`) | Instance, execution, activity and worker identifiers; cancellation token. | It carries no caller authorization data in the listed fields. | OBSERVED | E3 |
| Registration and admission (`DX`) | Versioned orchestrations. Resource admission with `Defer`. | An activity may become poison without starting its handler. Admission applies per attempt. | OBSERVED | E4 |
| DTFx concept docs | History as events. Activities at least once. Idempotent activities advised. Replay constraints. | No statement on dequeue and history-append atomicity. Versioning content not read. | map+spot; atomicity gap map | E5, E6 |
| Azure Durable Functions pages | Not read; the host was blocked. | Any claim about them is unverified here. | UNVERIFIED | E7 |

## 3. Absence claims and the closed read behind each

Rule: no sentence says a thing does not exist anywhere. Each says "not found in" a named read.

| absence statement | closed read it rests on | ledger id |
|---|---|---|
| `polyfill_family` is not found at `LG` head | The file path and the `lib.rs` module list at that head, plus the commit history of that path. | C1 |
| `commit_via` does not read `idempotency_key` or `trace_id` | Closed read of the whole function, `action.rs:328-382`. | A4 |
| `ActionInvocation` has no actor, epoch, parameters, landed version or provider field | The struct at `action.rs:184-209`. | A5 |
| The daemon has no dedup on the wire id | `daemon.rs:180-182` and `daemon.rs:241-275`. | A13 |
| No dedup point exists in the gate | A comment on EXO-506 says so; this is a Linear statement, not a source read of mine. | A17 |
| `pg-row` has no write path to a store | Map `pgrow.md` section 8 and `lib.rs:27-28`. | D7 |
| `z8run-lance` has no Lance dataset write and no step log | Map `z8run.md` F2 and F3, with schema lines in `migration.rs:7-35`. | B12 |
| The act module keeps no revision counter, log or copy | The module's own text at `act.rs:28-47`. | C9 |
| The two method surfaces are not joined in code | Closed read of A1-A16 and C2-C11 only. Nothing wider. | C12 |
| DTFx concept docs have no dequeue and append atomicity statement | The five concept files only. | E6 |
| Rig, kanban internals, `storage_kanban`, `template-task`, `episodic-arc-task` | None. Not read in this pass; no absence claimed. | B13 |

## 4. Corrections to PR #3 docs

### 4.1 "None iff the gate refused"

- Earlier claim: `d2-correction-external-boundary.md:27-28`: "`take_result()` returns `None` iff the hard gate refused — the executor never ran; tests assert this."
- Corrected claim: `None` also results from a routing miss (`NotApplicable`). `Some` results from a sticky `Committed` invocation with no new adjudication. `Some` proves only that the executor ran in this handler instance. (A8, A9, A6; reading INFERRED)

### 4.2 "Hot path reached only post-commit"

- Earlier claim: `d2-correction-external-boundary.md:18`: "`GatedOgarHandler::handle    (hot path — reached ONLY post-commit)`".
- Corrected claim: `handle` is reached whenever the returned state is `Committed`. A terminal state returns before the checks, so a re-dispatched `Committed` invocation reaches `handle` again. (A2, A6; behaviour INFERRED)

### 4.3 RBAC "checked at execution time"

- Earlier claim: `d2-correction-external-boundary.md:82`: "`commit_via` RBAC (`ClassRbac`) — **checked at execution time**".
- Corrected claim: RBAC is not consulted on re-dispatch of a `Committed` invocation, because the terminal return comes first. RBAC is skipped entirely when `required_role` is `None`. (A2, A3, A6)

### 4.4 "Escalated, not silently dropped"

- Earlier claim: `d2-correction-external-boundary.md:31-32`: "Post-commit executor failure is **escalated, not silently dropped**."
- Corrected claim: for the REST executor, any HTTP response including 4xx and 5xx returns `Ok`. Only a transport failure is `Err`. An HTTP error status is therefore not an executor failure in that sense. (A10)

### 4.5 "Session persistence EXISTS"

- Earlier claim: `d2-correction-external-boundary.md:105`: "`Session persistence | EXISTS (postgres/in-mem/surreal)`".
- Corrected claim: the Postgres save is a snapshot upsert. In practice the last writer wins, and there is no version or fencing token. The z8run node saves only at `WaitingForInput`, and deletes the session on completion. (B2, B3, B8; last-writer-wins and crash consequence INFERRED)

### 4.6 Duroxide as a `CapabilityExecutor` target

- Earlier claim: `d2-correction-external-boundary.md:52-54`: "Duroxide ... should be investigated as **one more CapabilityExecutor target behind the existing gate**". The diagram at line 24 repeats it.
- Corrected claim: the direction is to be revised. Facts that bear on it: the executor trait is synchronous (A16), the activity context has its own identifiers and cancellation (E3), and activities are registered by name with per-attempt admission (E4). See D2R-3 (`03-composition-proposal.md`). No design is given here.

### 4.7 `polyfill_family`

- Earlier claim: `d2-correction-cross-repo-census.md:109-114`: it "was withdrawn" and "was **reverted 2026-12-05**".
- Corrected claim: the earlier text is consistent with the ledger and is kept. The ledger adds the order of events. The file was added, merged at #2315, then reverted. It existed at the #2315 merge and is absent at `LG` head. Both earlier reviews were right about what each one saw. Nothing here recreates or renames it. (C1)

### 4.8 Workspace exclusion rationale

- Earlier claim: `d2-correction-cross-repo-census.md:26-29`: `graph-flow-lance` is excluded "because it path-depends on the sibling" checkouts, and an inventory limited to the workspace misses it.
- Corrected claim: the exclusion is real, but the stated reason is inconsistent. `graph-flow-action`, `graph-flow-action-ogar` and `graph-flow-kanban` are workspace members and also path-depend on sibling checkouts. (B1)

## 5. Not covered

- The R0/R1 comparison is owned by EXO-553.
- Unread surfaces are listed in section 2.2 as UNVERIFIED (B13).
- Azure Durable Functions behaviour is unverified (E7).
