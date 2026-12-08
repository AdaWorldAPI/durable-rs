# D2R-3 — Minimal composition proposal and remaining durability gaps

**Status:** every statement is graded PROPOSED unless it restates a ledger row.
Ledger rows are cited as ids from `00-evidence-ledger.md` (D2R-0). Pins are the ledger's pins.
**Constraint (operator):** D3 is NOT approved. This proposal adds no orchestration engine, method registry, scheduler, queue store, SQL engine, policy engine or application framework. It makes no registry change and adds no `ActionState` variant. It composes existing parts only.

This document revises `d2-minimal-binding-proposal.md`, `d2-correction-external-boundary.md` and `d2-compliance-pushdown.md`. Where they disagree with it, this one wins. The `ExternalProviderOp` sketch is NOT proposed. Duroxide is investigated through existing contracts first.

---

## 1. The two directions, compared

### 1a. Gate to Duroxide (the earlier proposal)

Earlier text (`d2-correction-external-boundary.md` §2) proposed Duroxide as one more `CapabilityExecutor` target behind `GatedOgarHandler`. Three problems follow from the ledger.

- `CapabilityExecutor::execute` is synchronous and returns `Result<Vec<(String,String)>, String>` (A16). `GatedOgarHandler::handle` runs it inline and keeps the result in a `RefCell` (A8). A Duroxide target would have to return after enqueueing, not after the effect.
- `Committed` would then mean "enqueued". EXO-506 already records that `Committed` is reached before the effect runs (A17). This direction deepens that gap.
- A `Committed` invocation is terminal and sticky. A second dispatch skips def-match, RBAC, guard and MUL (A2), and still reaches `handle` (A6). With a Duroxide target, each such redispatch re-enqueues work with no re-check (A2, A6, A7).

Result: direction (a) is NOT recommended.

### 1b. Duroxide to Gate (recommended, PROPOSED)

A Duroxide activity body builds a fresh `Pending` `ActionInvocation` for each execution attempt. It then calls `dispatch_via`. The gate is called from inside the activity. The gate does not call Duroxide.

PROPOSED consequences, each tied to the ledger:

1. **Fresh adjudication per attempt.** A new `Pending` invocation passes through def-match, RBAC, guard and MUL on every attempt (A2 applies only to an already terminal invocation). A prior `Committed` is never reused, so the sticky path (A2, A6) is not entered.
2. **The RBAC hole stays.** RBAC runs only if `def.required_role` is `Some` (A3). With `required_role: None`, nothing is re-authorized on any attempt. This direction does not fix that. It is a gap (G13 below).
3. **Replay does not re-run completed activities.** Duroxide offers `schedule_activity` and `is_replaying` on the orchestration context (E1). DTFx documents that every decision is persisted as a history event and that orchestrations must not read time, random numbers, network or databases (E5). Completed activity results come from history. The Duroxide fork's own replay behaviour was not read beyond signatures (E1, E2).
4. **Activities are still at-least-once.** DTFx states activities run with at-least-once guarantees and "may be retried, so design them to be idempotent" (E5). The effect side still needs dedup or a landed-version witness. The daemon shows the same hazard today: a redelivered frame builds a fresh `Pending` invocation and runs again (A13).
5. **Idempotency key derivation.** `ActivityContext` exposes `instance_id`, `execution_id` and `activity_id` (E3). PROPOSED: derive the key from `(instance_id, execution_id, activity_id)` and place it in `ActionInvocation.idempotency_key` (A5).
   - `commit_via` does not read `idempotency_key` (A4). The key has no effect inside the gate.
   - `RestExecutor` sends no idempotency header and no request id (A10). The key reaches the target only if a target honours it.
   - So the key is useful only with a target that dedups on it. No such target is observed (A10, A17).
6. **Admission is not authorization.** `register_with_admission` is a nonblocking resource-capacity callback applied to each execution attempt, not to replayed results (E4). It may `Defer` and may leave an activity poison without starting its handler (E4). It answers "is there capacity". It does not answer "is this actor allowed". Keep it separate from `commit_via` RBAC (A3). PROPOSED: no authorization logic goes into the admission callback.

### What direction (b) does not do

- It does not make `commit_via` carry parameters. The call-parameter channel is open (A17, EXO-291). The daemon passes `guard_field_value = None`, so guarded actions are `Cancelled` (A12). An activity must therefore not rely on guarded actions today.
- It does not give a landed-version witness. EXO-506 and EXO-494 remain open (A17).
- It does not change `ActionInvocation`. The struct has no actor, no authorization epoch, no call parameters, no landed version, no provider (A5). The orchestration input must carry what the invocation cannot (see section 2).

---

## 2. Where method identity rides (PROPOSED)

- A `MethodRef` carries `issuer: Weak<()>`, the issuing store's process-local identity. A cloned store mints a fresh one (C6). A `MethodRef` therefore cannot be persisted in orchestration input as an authority.
- The binding digest can be persisted as a version claim. It is deterministic across processes, domain-tagged `dt64.binding.v1`, and "detects a different binding; it does not authenticate one" (C5).
- PROPOSED: the orchestration input carries `(classid, MethodId, digest)`. It never carries a `MethodRef`.
- PROPOSED: at each attempt, the activity re-admits through the live `BindStore`. `admit` checks revision, guard witness, stored digest, then issuer (C6). A digest mismatch is a refusal, not a silent run of a changed method. `admit_routed` also checks the routed class at the captured `RouteVersion` and now (C7).
- Behaviour is immutable per classid (C3). A changed behaviour is a derived classid, so a persisted digest either still matches or the run refuses. Only routing is versioned (C3, C7).
- The two method surfaces are not joined in code. `ActionDef` is gated by `commit_via`. DT64 `MethodBinding` is admitted by `BindStore` (C12). This proposal does not join them. It only runs both checks in sequence inside one activity. How an effectful `ActionDef` and a `MethodBinding` correspond is EXO-291's question and stays open (C12, A17).
- **Open question, not solved here:** who issues `ExecPermit`. The ledger records that the issuer is undecided and that `admit` succeeding "is never a substitute for it" (C10). A DO-fold run needs the permit (C8). An activity that runs a resident fold cannot be specified until this is decided.

---

## 3. Compliance pushdown separation (PROPOSED reference model)

The earlier proposals mixed several checks. Each is separate and has a different owner. A forbidden path must refuse explicitly. It must never return an empty result.

| check | existing mechanism | refusal that carries it | gap |
|---|---|---|---|
| Data predicate (which rows) | Quack `Filter` with three-valued `sql_where`, lowered and run by mask-risc (D2) | none needed; it selects rows, it does not authorize | none observed |
| Method applicability | `BindStore` admit (C6, C7); on the action path a handler routing miss yields `NotApplicable` (A9) | `BindStore` admit errors (`ForeignStore` and the revision, guard and digest checks, C6); `ExecRefusal::{RouteChanged, Binding}` (C11) | `NotApplicable` yields no result and is not a policy refusal (A9) |
| Current IAM authorization | `commit_via` RBAC (A3) | `ActionState::Cancelled` or `Failed` as returned by `commit_via` (A1) | skipped when `required_role` is `None` (A3); no read path calls IAM (A17 EXO-291 context; earlier doc, UNVERIFIED at head) |
| Provider placement admissibility | none read | none | MISSING; UNVERIFIED whether any predicate exists (earlier docs call it a D3 target) |
| Data-transfer authorization | none read | none | MISSING; `PgRows` is the only materialization and has no write path or transaction (D7) |
| Completion evidence | R2IL `Receipt` (bounded, "not a proof", C11); Duroxide history (E5) | none | MISSING beyond those; no landed-version witness (A17, EXO-506) |

Notes.

- The guard half of a refusal: a guarded action with no guard value is `Cancelled` in the daemon today (A12). This is a refusal, but it is an accident of a missing parameter channel, not a designed policy refusal.
- `ExecRefusal` already names `Guards`, `RouteChanged`, `Binding`, `NotPermitted`, `GateRequired` (C11). PROPOSED: placement and transfer refusals reuse this shape if they are ever built. This proposal builds none of them and adds no variant anywhere.
- Survivor skip is an optimization inside one data population (D2). It is not evidence that a method may run on a given provider. PROPOSED: it is never used as a placement check.
- A refusal inside an activity must fail the activity visibly. An activity that swallows a refusal and returns success would record a completed step in history (E5) that never ran. PROPOSED: map `Cancelled`, `Failed` and every `ExecRefusal` to an activity error, not to an empty `Ok`.

---

## 4. Remaining durability gaps

Owner column names the Linear issue that fits, or "unowned". Open Linear issues at 2026-12-08: EXO-506, EXO-494, EXO-291, all Backlog, none ruled (A17). R0 is owned by Kimi under EXO-553 (ledger header).

| # | gap | ledger ids | owner |
|---|---|---|---|
| G1 | Sticky re-dispatch: a `Committed` invocation reaches `handle` again with no re-check, and may run a different `ActionDef`'s handler | A2, A6, A7 | EXO-506 / EXO-494 (fit, not stated) |
| G2 | Committed before effect; no landed witness; no dedup point in the gate; admitted ≠ ran ≠ landed | A1, A17 | EXO-506, EXO-494 |
| G3 | Daemon ack is not durable acceptance (sent with the result, can accompany a refusal, nothing persisted), and the daemon builds `idempotency_key = 0`, so redelivery re-executes | A11, A12, A13 | unowned |
| G4 | Daemon drops target identity (`NodeGuid::new(class,0,0,0,0,0)`), fixes actor, clock and MUL at construction, parses `timeout` and ignores it | A12, A14 | unowned |
| G5 | `run_capability` is `pub` and not gated in its body; callers UNVERIFIED | A15 | unowned |
| G6 | Session state is a snapshot upsert, last writer wins, no fencing token; no event history | B2, B3 | unowned |
| G7 | Task timeout is in-process, not a persistent timer; fan-out children are not individually recorded or retryable | B4, B5 | unowned |
| G8 | z8run saves a session only at `WaitingForInput`; a crash before the first pause loses progress; completion deletes the session | B8 | unowned |
| G9 | Resume carries no wait name or sequence, so a duplicate resume lands on whichever wait is current | B9 | unowned |
| G10 | Handle aliasing after restart: process-local registry, counter from 1; same-generation republish may reuse a number | B10, B11 | unowned |
| G11 | `MethodRef` is not persistable (process-local issuer); only the digest can persist | C6 | unowned |
| G12 | `ExecPermit` issuer undecided; lab permission only | C10 | unowned |
| G13 | `required_role: None` skips RBAC; no call-parameter channel | A3, A17 | EXO-291 (call-parameter channel); RBAC-None hole unowned in the ledger |
| G14 | `CellSink` can hold partial output before a refusal; no flush or rollback | D4 | unowned |
| G15 | `pg_gate` prints `SKIP` and passes when PostgreSQL is unreachable unless `PG_ROW_REQUIRE_PG` is set; SKIP is not PASS | D6 | unowned |
| G16 | EXO-371 parity counts (276 / 139 / 82 / 276) were not re-run | D8 | unowned |
| G17 | Learn and techcommunity statements about Azure Durable Functions are UNVERIFIED; only DTFx docs were read (concept docs; no versioning content) | E6, E7 | unowned |
| G18 | R0 compatibility (duroxide 0.1.30, duroxide-pg 0.1.34, pg_durable 0.2.10) is UNVERIFIED; the read fork is 0.2.1 | ledger header (`DX`) | EXO-553 (Kimi) |
| G19 | Rig, `graph-flow-kanban` internals, `storage_kanban.rs`, `template-task` and `episodic-arc-task` were not read in full; no absence is claimed for them | B13 | unowned |

Reading the table.

- Direction (b) closes none of G1 to G5 by itself. It avoids G1 on the Duroxide path because every attempt builds a fresh `Pending` invocation (section 1b, point 1). The gate itself is unchanged.
- G3 matters for any caller that retries. A Duroxide activity that calls `dispatch_via` directly bypasses the daemon, so G3 and G4 do not apply to that path. They still apply to the `action-ws` path.
- G2 is the central gap. At-least-once activities (E5) plus a gate with no dedup point (A17) means a duplicate effect is possible. Only an effect target that honours an idempotency key, or a landed-version witness, closes it. Neither is observed (A4, A10).
- G10 and G11 limit what may be stored in orchestration input. Store the digest and the classid. Do not store handles or `MethodRef`s (B11, C6).
- The `polyfill_family` removal (C1) means no polyfill surface is assumed. Nothing here recreates it.

---

## 5. Proposed next gate

Before any D3 decision, run the falsifiers in `04-falsifiers.md` against current heads of `LG`, `RGL`, `Z8`, `OG` and `DX`, re-reading each pin first (ledger pins). Run them as written, record each result as OBSERVED or UNVERIFIED, and do not widen scope. The EXO-371 counts (D8) and the `pg_gate` run with `PG_ROW_REQUIRE_PG` set (D6) belong in that run. R0 results stay with EXO-553 (ledger header). Jan decides whether any D3 slice is opened; nothing in this document opens one.
