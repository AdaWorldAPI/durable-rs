# D2 Correction — New Falsifiers (F15–F20) and Explicit Remaining Durability Gaps

**Status:** falsifiers PROPOSED; gaps OBSERVED (cited) or UNVERIFIED as marked.
Extends d2-falsifiers.md (F1–F8) and d2-compliance-pushdown.md (F9–F14).

## 1. New falsifiers

### F15 — No parallel execution authority (structural)
A grep over the D3 diff tree must show no second dispatch tree duplicating
`commit_via`'s adjudication (no new def-match/RBAC/guard/MUL chain outside
`lance-graph-contract` + `graph-flow-action`), and no executor invoked outside
an `ActionHandler::handle` reached via `dispatch_via`. Refute by: any code path
from plan/operation to provider execution that does not pass the gate.

### F16 — Forbidden placement refuses, never empties (behavioural)
For a workflow whose placement policy marks provider P inadmissible for
operation O: running the plan must yield a named refusal (plan-time refusal or
`Denied`/`Escalated`), and the provider P must receive **zero** invocations
(counted at the executor seam). An empty result set with P invoked = FAIL.
Survivor-skip-only optimizations must demonstrably operate on plans already
admitted for that provider.

### F17 — Admitted ≠ landed witness (behavioural)
Kill -9 (or executor failure injection) between gate `Committed` and effect
completion: a resumed workflow must NOT report the action as landed. Today's
code has no landed state (EXO-506) — this falsifier currently FAILS by
construction and defines the D3 acceptance gate for the witness piece.
Double-commit of the same invocation must land exactly one version (also
currently unbacked — EXO-506 falsifier, adopted).

### F18 — Generation-checked handles do not survive restart (behavioural)
Serialize a session containing `lance-abi` handles, restart the process,
reload `PostgresSessionStorage`, resume: the handles must fail closed
(generation/source check) rather than resolve against a fresh in-memory
registry. If any claim is made that handles survive, F18 demands a witnessed
rebind through the persisted reference basis (positions + version), not the
raw handle. (Registry persistence itself: UNVERIFIED — `LanceRegistry` lifetime
not audited; do not claim either way.)

### F19 — IAM is checked at execution, not at bind (behavioural)
Per EXO-206's acceptance test, adapted to the durable boundary: revoke the
actor's grant, the gated action is refused, the session/binding is unchanged;
restore, the same session runs. A binding that caches a grant decision across
revocation = FAIL.

### F20 — No new registry/scheduler/queue store (structural + policy)
The D3 diff must not add a native queue, lease table, timer wheel or
registration engine. Durable queues/leases/timers come from the external
provider behind the gate; the native side gains only the witness + placement
admissibility pieces. Refute by: any new persistent state machine for work
distribution outside the provider boundary.

## 2. Explicit remaining durability gaps (unchanged by the correction)

These stay missing after the correction; the correction only removes the
*orchestration-is-absent* error:

1. **Landed witness** — `ActionState::Committed` precedes effect execution;
   nothing distinguishes admitted / ran / landed; no idempotency→version tie
   (EXO-494 S4, EXO-506). The single most important native gap for durable
   execution.
2. **RBAC hole** — `required_role: None` skips authorization entirely
   (`action.rs:343-358`, verified at cf1f1a6). Any DuroxideTarget behind the
   gate inherits this hole unless the def carries a role.
3. **Call-parameter channel** — `ActionInvocation` carries no call parameters;
   17 OGAR ActionDefs refused (EXO-291). Durable activities need payloads.
4. **IAM at execution time** — no read/execution path consults current IAM
   (EXO-206 ruling; HEAD state UNVERIFIED).
5. **Durable crash recovery** — resumable sessions exist; proven recovery from
   kill -9 mid-action (exactly-once effect, replay-safe continuation) does not.
   graph-flow-lance explicitly lists suspension-as-bytes and loco-scheduled
   readiness as not built.
6. **Native queue / lease / timer** — unchanged from D2 matrix; deliberately
   NOT to be built natively before D3 approval (F20).
7. **Cross-boundary provenance carrier** — partial (CE64 bit layout, tick
   lanes); no carrier tying frame+tick+execution-id+provider tag to a landed
   version.
8. **Three-valued WHEN** — blocked on the validity-plane decision (EXO-289);
   affects guard semantics at the boundary.
9. **SQL equivalence** — UNVERIFIED, blocked lane unchanged (F8 stands).
10. **polyfill_family** — withdrawn (#2315 reverted 2026-12-05); do not code
    against it. Bound polyfill lenses in DT64 BindStore are the current basis.

## 3. What the correction does NOT change

- The O1–O10 obligation ledger and the R0/R1 split (D2 core) stand.
- XLOG cannot satisfy O2 (no write path) stands.
- The provider conformance reuse paths stand.
- The A/B/C differential proof plan stands, with C now explicitly routing
  through the existing gate (see d2-correction-external-boundary.md §2–3)
  instead of a new node kind.
- D3 remains NOT approved; D3 scope is now sharper: landed witness + placement
  admissibility + data-transfer authorization + DuroxideTarget-as-executor,
  each behind F15–F20.
