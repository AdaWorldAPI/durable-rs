# D2R-2 — Revision-pinned capability × obligation matrix and execution boundary

**Scope:** documentation and audit only. Every fact cites an id from `docs/d2r/00-evidence-ledger.md` (the ledger). Pins are the ledger's pins. No grade is raised here. R0 compatibility is not claimed; R0/R1 belong to EXO-553.

**This document proposes NO new `ActionState` variant and NO second lifecycle.** The obligations below are semantic. They name what an execution must be able to show. They do not name new states (A1).

Numbering note: O1..O16 here are new. They are not the provider obligations O1..O10 in `d2-obligation-ledger.md`. Related ideas: duplicate delivery there maps to O3 here, timers there to O9 here.

## Part 1 — Matrix

### Obligations

- **O1 admission:** the invocation is allowed to be considered at all.
- **O2 current authorization at execution:** IAM/RBAC for this actor holds now, at the moment of execution.
- **O3 dispatch exactly-once-or-deduplicated:** one dispatch per invocation, or duplicates are detected and dropped.
- **O4 external effect performed:** the outside action is carried out by some executor.
- **O5 landed version / effect witness:** something names the version or state the effect landed in.
- **O6 acknowledgment to caller:** the caller is told the outcome, after the outcome is known.
- **O7 verification / completion evidence:** a later reader can check that the effect completed.
- **O8 durable progress across crash:** progress survives a restart, as event history or as snapshot.
- **O9 persistent timers:** a timer survives restart.
- **O10 external events / waits with correlation:** a wait is matched to the event meant for it.
- **O11 retryable independent activities:** each activity is retried and recorded on its own.
- **O12 restart-reconstructible references:** handles and method refs still mean the same thing after restart.
- **O13 method identity + version (digest):** the executed method is named by identity and version, not by name.
- **O14 data predicate pushdown (Quack/mask-risc):** row predicates run as folds over masks, not as row loops.
- **O15 partial-output discipline:** output is all-or-nothing, or the partial state is declared.
- **O16 provider placement / data-transfer admissibility:** where work runs and whether data may move there is checked.

### Surfaces (columns)

K1 `commit_via` / ActionState (LG). K2 `dispatch_via` + `GatedOgarHandler` + `RestExecutor` (RGL). K3 `action-ws` daemon (RGL). K4 OGAR `run_capability` (OG). K5 graph-flow core (RGL). K6 graph-flow-lance z8run node (RGL). K7 z8run-lance registry (Z8). K8 DT64 `BindStore` (LG). K9 mailbox-lanes `act` + R2IL (LG). K10 pg-row (LG). K11 Duroxide fork, DX. K12 DTFx (docs).

Grades: SATISFIED needs an OBSERVED row. K11 and K12 cells state what the engines claim (E1-E5). E1, E2, E4 are signature lines and E5 is docs, so no K11 or K12 cell is SATISFIED (note 1).

| Obligation | K1 | K2 | K3 | K4 | K5 | K6 |
|---|---|---|---|---|---|---|
| O1 | PARTIAL A2,A3 | PARTIAL A6,A7 | PARTIAL A11,A12 | PARTIAL A15 | UNVERIFIED — | UNVERIFIED — |
| O2 | PARTIAL A3,A5 | PARTIAL A6 | PARTIAL A14 | MISSING A15 | UNVERIFIED — | UNVERIFIED — |
| O3 | MISSING A4,A17 | MISSING A6,A9 | MISSING A12,A13 | MISSING A15 | MISSING B3 | MISSING B9 |
| O4 | N/A A1 | PARTIAL A8,A10 | PARTIAL A12 | PARTIAL A15,A16 | N/A B4 | N/A — |
| O5 | MISSING A5 | MISSING A5,A10 | MISSING A5,A12 | UNVERIFIED A15 | UNVERIFIED — | UNVERIFIED — |
| O6 | PARTIAL A1 | PARTIAL A9 | PARTIAL A11 | N/A A15 | UNVERIFIED — | UNVERIFIED B9 |
| O7 | MISSING A5 | PARTIAL A9 | MISSING A11,A12 | UNVERIFIED A15 | MISSING B2 | MISSING B8 |
| O8 | N/A A1 | N/A A8 | MISSING A13 | N/A A15 | PARTIAL B2,B3 | PARTIAL B8 |
| O9 | N/A A1 | N/A A8 | MISSING A14 | N/A A15 | MISSING B4 | UNVERIFIED — |
| O10 | N/A A1 | N/A A8 | N/A A13 | N/A A15 | PARTIAL B6 | PARTIAL B9 |
| O11 | N/A A1 | N/A A10 | N/A A13 | N/A A15 | MISSING B5 | UNVERIFIED — |
| O12 | N/A A1 | N/A A8 | N/A A12 | N/A A15 | UNVERIFIED — | MISSING B7,B11 |
| O13 | MISSING A5 | MISSING A7 | MISSING A5,A12 | MISSING A15 | N/A — | N/A — |
| O14 | N/A A1 | N/A A8 | N/A A12 | N/A A15 | N/A — | N/A — |
| O15 | N/A A1 | N/A A8 | N/A A12 | N/A A15 | PARTIAL B5 | UNVERIFIED — |
| O16 | MISSING A5 | UNVERIFIED A5 | UNVERIFIED A5 | UNVERIFIED A5 | UNVERIFIED — | UNVERIFIED — |

| Obligation | K7 | K8 | K9 | K10 | K11 (DX) | K12 (DTFx) |
|---|---|---|---|---|---|---|
| O1 | N/A B10 | SATISFIED C6,C7 | SATISFIED C8 | N/A D7 | PARTIAL E4 | UNVERIFIED E6 |
| O2 | N/A B10 | MISSING C5 | PARTIAL C10 | N/A D7 | UNVERIFIED E1 | UNVERIFIED E5 |
| O3 | N/A B10 | N/A C3 | PARTIAL C9 | N/A D7 | PARTIAL E2 | PARTIAL E5 |
| O4 | N/A B10 | N/A C2 | PARTIAL C8 | N/A D7 | PARTIAL E1 | PARTIAL E5 |
| O5 | MISSING B10 | N/A C2 | PARTIAL C11 | MISSING D7 | UNVERIFIED E2 | UNVERIFIED E5 |
| O6 | N/A B10 | N/A C2 | PARTIAL C11 | N/A D7 | PARTIAL E2 | UNVERIFIED E5 |
| O7 | N/A B10 | N/A C5 | PARTIAL C11 | N/A D7 | UNVERIFIED E2 | UNVERIFIED E5 |
| O8 | MISSING B10,B12 | N/A C3 | MISSING C9 | MISSING D7 | PARTIAL E2 | PARTIAL E5 |
| O9 | N/A B10 | N/A C3 | N/A C8 | N/A D7 | PARTIAL E1,E2 | PARTIAL E5 |
| O10 | N/A B10 | N/A C3 | N/A C8 | N/A D7 | PARTIAL E1 | PARTIAL E5 |
| O11 | N/A B10 | N/A C3 | N/A C8 | N/A D7 | PARTIAL E1,E4 | PARTIAL E5 |
| O12 | MISSING B10,B11 | PARTIAL C6 | PARTIAL C6,C11 | N/A D7 | UNVERIFIED E2 | UNVERIFIED E6 |
| O13 | N/A B10 | SATISFIED C2,C3,C5 | SATISFIED C6,C11 | N/A D7 | PARTIAL E4 | UNVERIFIED E6 |
| O14 | N/A B10 | N/A C2 | SATISFIED C8 | PARTIAL D2,D8 | N/A E1 | N/A E5 |
| O15 | N/A B10 | N/A C2 | UNVERIFIED C11 | MISSING D4 | UNVERIFIED E2 | UNVERIFIED E5 |
| O16 | N/A B10 | UNVERIFIED C12 | UNVERIFIED C12 | N/A D7 | PARTIAL E3,E4 | UNVERIFIED E5 |

### Notes

1. K11 and K12: E1, E2, E4 are signature lines. E5 is docs read as map+spot. Neither shows behaviour at run time, so the best grade used is PARTIAL. E6 and E7 add that DTFx concept docs have no dequeue/append atomicity or versioning text and that Azure Durable Functions pages were unreadable.
2. O1 K8/K9: `admit` checks revision, guard witness, stored digest and issuer; `admit_routed` checks the class at the captured and current `RouteVersion` (C6, C7). This admits a method reference. It does not authorize an actor (C5).
3. O2 K8: the binding digest "detects a different binding; it does not authenticate one" (C5). K9: `ExecPermit` has no issuer and is "a lab permission" (C10).
4. O3 K8: `register` idempotence concerns registration, not dispatch (C3), so N/A. K9: `apply` refuses a stale intent (C9). That is a freshness check, not a dedup of dispatch, hence PARTIAL.
5. O3 K11: lease, ack and abandon signatures exist (E2). Behaviour is not read here. K12: at-least-once, activities must be idempotent (E5).
6. O5 K7: the registry compares the source generation with the envelope generation (B10). That is a staleness check, not an effect witness. K9: `Receipt` carries `FrameRevisions` and "is not a proof" (C11).
7. O6 K11: E2 lists work-item ack. That is an engine-internal ack, not an acknowledgment to a caller.
8. O7 K1: `ActionInvocation` has no landed version or verification field (A5). K5: state is a snapshot (B2). K6: a completed session is deleted (B8).
9. O8 K5: one step per run, then an upsert snapshot (B2). K6: saved only at `WaitingForInput` (B8). K11/K12: history is the durable record (E2, E5).
10. O9 K5: the task timeout is in-process, not persistent (B4). K3: wire `timeout` is parsed and unused (A14).
11. O10 K6: resume carries no wait name or sequence (B9). K5: `WaitForInput` keeps the task, nothing correlates (B6).
12. O11 K5: fan-out children share one Context, any error fails all, children are not individually retryable or recorded (B5).
13. O12 K8: the `MethodRef` stamp holds a process-local issuer. The digest is deterministic across processes (C5, C6). K6/K7: handle numbers come from a process-local counter (B10, B11).
14. O13: K1-K4 carry the predicate and classid only (A5, A7). DT64 carries `ActionDef::predicate` only as `name`, not identity (C2, C12). The two method surfaces are not joined (C12).
15. O14 K9: WHEN lowers through Quack and runs on mask-risc (C8). K10: pg-row builds programs and runs them the same way (D2), but the parity counts were not re-run (D8).
16. O15 K10: a sink may receive early rows and the first cells of a refused row; all-or-nothing is the sink's own job (D4). K5: any child error fails the fan-out (B5), but the state left in Context is not read, so PARTIAL.
17. O16: no ledger row reads placement or data-transfer checks. K1: `ActionInvocation` has no provider field (A5). K11: session and resource admission exist (E3, E4) but are not data-transfer checks.
18. K5/K6 cells marked `—`: no ledger row covers that obligation for that surface; graded UNVERIFIED (or N/A where the obligation does not apply), not absent.

## Part 2 — Existing versus missing: the execution boundary

The lifecycle is admission, authorization, dispatch, external effect, landed version, acknowledgment, verification. Each step lists what native code does today and the gap. State names stay as they are (A1).

### 1. Admission (O1)

- Today: `commit_via` matches the def, then RBAC, guard and MUL (A2, A3). DT64 admits method references by revision, digest and issuer (C6, C7).
- **Sticky Committed re-dispatch.** A terminal state returns before def-match, RBAC, guard and MUL (A2). `dispatch` and `dispatch_via` call `handle` whenever the state is `Committed` (A6). So a `Committed` invocation reaches the handler again on every dispatch. This is OBSERVED code path with INFERRED behaviour (A6).
- Same path: a `Committed` invocation for predicate P, dispatched with a different def Q, can run Q's handler when `capability(Q)` is true (A7, INFERRED).
- Gap: nothing re-checks admission per dispatch. The invocation has no actor or authorization epoch field (A5).

### 2. Authorization (O2)

- Today: RBAC is checked only when `def.required_role` is `Some` (A3).
- **RBAC skip for `required_role` None.** `None` skips RBAC. A unit test says this is intended parity with `commit` (A3).
- Daemon: the actor, MUL decision and clock are fixed at construction (A14).
- Gap: no current-actor check at execution time. OGAR `run_capability` is `pub` and does not call `commit_via` (A15). Whether every caller gates first is UNVERIFIED (A15). Do not read "ungated" as "exploited".
- R2IL: `ExecPermit` has no issuer; `BindStore::admit` is not a substitute (C10). There is no issuer of `ExecPermit` anywhere in the ledger.

### 3. Dispatch (O3)

- Today: `commit_via` reads neither `idempotency_key` nor `trace_id` (A4). The REST call has no idempotency header or request id (A10).
- **Daemon ack is not acceptance, and `idempotency_key=0`.** The daemon builds the ack before parameters are bound and before the gate runs, but sends it with the result after synchronous dispatch; it can accompany a refusal and persists nothing (A11). Every invocation is built with `cycle = 1, idempotency_key = 0, trace_id = 0` (A12).
- **Daemon drops target identity and passes guard None.** It builds `NodeGuid::new(object_class, 0, 0, 0, 0, 0)` and uses the wire `node` only to resolve the class (A12). It passes `guard_field_value = None`, so a guarded action is `Cancelled` (A12).
- A redelivered frame with the same wire id is adjudicated again, because each `submitAction` builds a fresh `Pending` invocation (A13). The duplicate effect is INFERRED (A13).
- Gap: no dedup point exists in the gate today (A17, EXO-506 comment). A dedup point is a semantic need here. It is not a new state.

### 4. External effect (O4)

- Today: `GatedOgarHandler::handle` runs the executor synchronously (A8). `CapabilityExecutor::execute` is synchronous (A16). `RestExecutor` returns `Ok` for any HTTP response, including 4xx and 5xx (A10).
- **Sync executor.** A long effect blocks the dispatching caller (A16). Nothing in the ledger shows a cancellation or timeout on this path: the daemon's wire `timeout` is unused (A14).
- **Committed-before-effect (EXO-506).** `Committed` is documented as "dispatched to the external consumer" (A1) and is reached before the effect runs (A17). EXO-506, EXO-494 and EXO-291 are open with no ruling (A17). This document does not rule on them.
- Gap: a failed effect leaves a sticky `Committed` (A1, A17), and a retry re-dispatches it without adjudication (A6).

### 5. Landed version / effect witness (O5)

- Today: `ActionInvocation` has no landed version, provider or call parameters (A5). R2IL `Receipt` names `FrameRevisions` and is bounded and "not a proof" (C11).
- `take_result().is_some()` proves only that the executor ran in this handler instance. It does not prove the gate adjudicated this dispatch (A9). A routing miss also yields `None` (A8).
- Gap: the LG action path has no version witness. The two method surfaces are not joined, so no code ties an `ActionDef` effect to a DT64 binding digest (C12). EXO-291 asks about the effect class on the binding and is unanswered (A17).

### 6. Acknowledgment (O6)

- Today: `commit_via` returns the state (A1). The daemon sends ack and result together after the gate; nothing is persisted before the ack (A11).
- Gap: an ack to the caller can precede the decision and the effect (A11). An engine-level ack exists in DX (E2), but it is a work-item ack and is not a caller ack.

### 7. Verification and durable progress (O7, O8)

- **Snapshot vs history.** graph-flow keeps a snapshot: one step, then an upsert (B2). Postgres `save` is last-writer-wins with no version or fencing token (B3, INFERRED). The z8run node saves only at `WaitingForInput`, and deletes the session on `Completed` (B8). A crash before the first pause loses progress (B8, INFERRED).
- DX and DTFx claim an event history of every decision (E2, E5). That claim is not read at behaviour level here (note 1).
- **Process-local handles.** `LanceRegistry` keeps sources, plans and results in process-local maps with a counter starting at 1 (B10). A handle stored in a session does not survive restart as a reference (B11, INFERRED). After a republish at the same generation, handle N may resolve to a different plan (B11, INFERRED; generation stability UNVERIFIED).
- **MethodRef vs digest.** A `MethodRef` stamp holds a process-local `Weak<()>` issuer, so it cannot persist as an authority (C6). The digest is deterministic across processes and can persist as a version claim (C5, C6).
- **CellSink partial output.** A sink may see early rows and the first cells of a refused row. A sink that needs all-or-nothing discards its own output on `Err` (D4). pg-row has no write path or transaction (D7).
- Gap: the mailbox keeps no revision, log or copy of read columns (C9). No ledger row shows durable evidence that an effect completed.

### Summary of the boundary

- Exists and OBSERVED: state check and RBAC when a role is set (A2, A3); a synchronous executor (A8, A16); digest-pinned method admission (C5-C7); mask-risc predicate folds (C8).
- Missing or open: per-dispatch re-adjudication (A2, A6); dedup (A4, A13, A17); a landed-version witness (A5); a caller ack after the outcome (A11); restart-survivable references (B11, C6); an issuer for `ExecPermit` (C10).
- UNVERIFIED and left open: callers of `run_capability` (A15); `executions` read-back in z8run-storage (B12); Rig, kanban and storage internals (B13); the EXO-371 parity counts (D8); placement checks (O16).
- Everything above is a semantic obligation on the existing four states. No new variant, no second lifecycle, no D3 approval.
